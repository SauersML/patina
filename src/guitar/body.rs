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
// Sound: two microphones at places in front of (or around) the body, each
// hearing every radiating part of the body as a monopole at its own
// place: p = rho/(4 pi R) d^2(volume)/dt^2, delayed by R/c, R the distance
// from that part to that microphone. The parts: the three pistons of the
// low model (the top's breathing area, centred near the bridge; the back,
// behind it; the air plug in the soundhole), each with its exact volume
// in each coupled mode; and the higher modes, each radiating from one
// ~10 cm cell of the top (its net, uncancelled volume sits somewhere on
// the plate; which cell is drawn at random, fixed per body). So the width
// is geometry: two microphones far away hear the pistons alike (mono bass)
// and the cells with path differences that decorrelate the top end; two
// near ones hear the soundhole and the top in different proportions, and
// the low end opens too. Coordinates (`Mics`): x along the body from the
// tail end toward the neck, y across it (toward the bass side +), z out
// of the top, m. The default pair sits 1 m from the bridge, 30 degrees
// either side of the top's normal.
// The higher modes' volume size is an ASSUMPTION, not a measurement:
// chosen so the mean radiated pressure per unit bridge force 1 m away
// continues the low model's own high-frequency level (the top piston's
// mass line, rho/(4 pi r) A/M) flat to 4 kHz and falls 6 dB/octave above
// (a plate radiating below / near coincidence).

use super::presets::Preset;
use super::{pairwise, STRINGS};
use crate::rng::Rng;
use std::f64::consts::PI;

/// Air density, kg/m^3, and speed of sound, m/s (Hess 2013's values).
const RHO_AIR: f64 = 1.205;
const C_AIR: f64 = 343.0;
/// The reference distance the modes' `rad` weights are given at, m.
const MIC_R: f64 = 1.0;
/// The longest path a microphone may be from any part of the body, m
/// (sets the delay lines).
const MAX_MIC_M: f64 = 3.0;
/// The highest body mode, Hz.
const TOP_HZ: f64 = 12_000.0;
/// Statistical modes: mean gap below `STAT_KNEE_HZ`, Hz (Woodhouse 2004b).
const STAT_GAP_HZ: f64 = 38.0;
const STAT_KNEE_HZ: f64 = 2_500.0;
/// Above the knee the mean gap grows as (f / knee)^this (fewer, broader
/// modes where they overlap anyway; keeps the bank under ~250 modes).
const STAT_GAP_GROWTH: f64 = 0.6;

/// `body_size=`: the range of body sizes, as a scale of the preset's body.
///
/// A body `s` times the size is the same design scaled in every length,
/// plate thicknesses and bracing included, same woods (the similarity
/// scaling of the violin family's design studies, Schelleng 1963, Science
/// 140 3562; Hutchins 1967): every mode frequency goes as 1/s (a plate's
/// as thickness / width^2, the Helmholtz air mode as
/// sqrt(hole area / (volume x neck length))), every mass as s^3, every
/// area as s^2, the cavity as s^3, so the modes per hertz go as s and the
/// bridge's admittance at a scaled frequency as s^-2 (n / 4M). The
/// saddles, strings and neck are not scaled: a bigger box under the same
/// strings. 1 is the preset's own body. Bigger than about 1.1 is a jumbo
/// or baritone box (A0 near 90 Hz for the steel body at 1.13).
pub const BODY_SIZE: (f64, f64) = (0.8, 1.3);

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
#[derive(Clone, Debug)]
pub struct BodyMode {
    pub hz: f64,
    pub q: f64,
    /// effective mass at unit participation, kg
    pub mass: f64,
    /// vertical participation at each string's saddle (0 = string 1)
    pub phi: [f64; STRINGS],
    /// in-plane (horizontal, across the top) participation: tan(theta) phi
    pub psi: [f64; STRINGS],
    /// pressure 1 m away per unit modal acceleration, Pa s^2/m (rho/(4 pi
    /// r) times the mode's net volume displacement per unit q), both
    /// entries alike: the far-field reference (`pressure_response`)
    pub rad: [f64; 2],
    pub kind: ModeKind,
    /// where it radiates from: (source index, volume per unit q) in
    /// `Geometry::sources` order (top, back, soundhole, then the 2D top cells)
    pub src: Vec<(usize, f64)>,
}

/// Two microphones' positions, m, in the body's frame (see the header).
pub type Mics = [[f64; 3]; 2];

/// Where the body's radiating parts are, m (x from the tail end along the
/// body, y across, z out of the top).
#[derive(Clone, Copy)]
struct Geometry {
    /// the bridge (saddle) centre
    bridge: [f64; 3],
    /// the top piston's centre (its breathing area around the bridge)
    top: [f64; 3],
    /// the back piston's centre (behind the top by the body's depth)
    back: [f64; 3],
    /// the soundhole's centre and radius
    hole: [f64; 3],
    hole_r: f64,
    /// the top's outline: lower and upper bout circles (x, radius)
    bouts: [(f64, f64); 2],
    /// body_size scale factor (1.0 for the preset itself)
    scale: f64,
}

impl Geometry {
    /// The same body `s` times the size (see `BODY_SIZE`), grown about the
    /// saddle: the bridge stays where it is in the frame, so microphones
    /// placed for the preset's body (`mics=`) keep their place relative to
    /// the bridge and the soundhole's side of it; the tail end moves out.
    fn scaled(&self, s: f64) -> Geometry {
        if s == 1.0 {
            return *self;
        }
        let b = self.bridge;
        let p = |v: [f64; 3]| [b[0] + (v[0] - b[0]) * s, b[1] + (v[1] - b[1]) * s, b[2] + (v[2] - b[2]) * s];
        let x = |v: f64| b[0] + (v - b[0]) * s;
        Geometry {
            bridge: b,
            top: p(self.top),
            back: p(self.back),
            hole: p(self.hole),
            hole_r: self.hole_r * s,
            bouts: [(x(self.bouts[0].0), self.bouts[0].1 * s), (x(self.bouts[1].0), self.bouts[1].1 * s)],
            scale: self.scale * s,
        }
    }
    /// The pistons, then the ~9 cm cells of the top (centres on a grid
    /// scaled with `body_size` inside the outline, off the soundhole).
    fn sources(&self) -> Vec<[f64; 3]> {
        let mut v = vec![self.top, self.back, self.hole];
        let s = self.scale;
        let step = 0.09 * s;
        let mut x = self.bouts[0].0 - self.bouts[0].1 + 0.05 * s;
        while x < self.bouts[1].0 + self.bouts[1].1 {
            let mut y = -self.bouts[0].1 + 0.05 * s;
            while y <= self.bouts[0].1 - 0.05 * s + 1e-9 * s {
                let inside = self.bouts.iter().any(|&(bx, r)| (x - bx).hypot(y) < r);
                let off_hole = (x - self.hole[0]).hypot(y) > self.hole_r;
                if inside && off_hole {
                    v.push([x, y, 0.0]);
                }
                y += step;
            }
            x += step;
        }
        v
    }
    /// The default pair: 1 m from the bridge, 30 degrees either side.
    fn default_mics(&self) -> Mics {
        let b = self.bridge;
        [[b[0], b[1] - 0.5, b[2] + 0.866], [b[0], b[1] + 0.5, b[2] + 0.866]]
    }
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
    geo: Geometry,
    /// published higher modes: Hz, Q, shape, optional (m_y, n_x) nodal indices
    published: &'static [(f64, f64, Shape, Option<(u8, u8)>)],
    /// frequency bands the statistical modes fill, Hz
    stat_bands: &'static [(f64, f64)],
    /// saddle spacing, m
    spacing: f64,
    seed: u32,
    /// the bridge admittance's strongest low peak, dB re 1 m/s/N, measured
    /// with the Qs in `low` (they go together: mass = Q / (peak omega))
    top_peak_db: f64,
    /// top plate radiating area (m^2), perimeter (m), length of all its
    /// braces (m), braced top mass (kg),
    /// coupled structural (back/ribs/neck) mass below `loc_hz` (kg),
    /// plate-localization crossover frequency (Hz), and along-grain acoustic
    /// coincidence frequency f_{c,L} (Hz) at body_size = 1: of the bare plate
    /// between its braces, `c^2 sqrt(12 (1 - nu_LT nu_TL)) / (2 pi c_L h)`
    plate_area: f64,
    plate_perim: f64,
    brace_len: f64,
    plate_mass_top: f64,
    plate_mass_struct: f64,
    loc_hz: f64,
    coinc_hz: f64,
}

// Martin D-28, steel strings.
//   Coupled modes A0 102, T(1,1)2 193, T(1,1)3 204 Hz: Fletcher & Rossing
//   1998 sec 9.7 (Figs 9.14-9.21). Q: not published for the D-28. Six
//   steel-string guitars of its size (Carcagno et al. 2018, JASA 144 3533,
//   Table I) have 33-42 for A0 and 17-28 for T(1,1)2: their means, 37 and
//   23. (Hess's small guitar has 17 and 11, and notes near its modes die
//   twice as fast as recorded ones.) The bridge peak, -19.3 dB re 1 m/s/N,
//   is Hess 2013's (his Fig. 1b: 15 g/N at 219 Hz). T(1,1)3 keeps the
//   classical guitar's measured 49 (Woodhouse 2004b).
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
// Geometry (Martin D-28, 14-fret dreadnought): body 508 mm long, bouts
// 397 / 292 mm wide, depth ~120 mm at the back's centre; the 14th fret at
// the body joint puts the saddle 288 mm from it, 220 mm from the tail;
// the 4 in soundhole's centre ~150 mm from the joint.
const STEEL: BodyData = BodyData {
    geo: Geometry {
        bridge: [0.22, 0.0, 0.0],
        top: [0.20, 0.0, 0.0],
        back: [0.25, 0.0, -0.115],
        hole: [0.36, 0.0, 0.0],
        hole_r: 0.051,
        bouts: [(0.15, 0.199), (0.40, 0.146)],
        scale: 1.0,
    },
    low: LowModel {
        target: [102.0, 193.0, 204.0],
        q: [37.0, 23.0, 49.0],
        m_top: 0.092,
        m_back: 0.110,
        back_area: 0.2,
        a_hole: 0.00811,
        vol: 0.018,
        f_helm: 121.0,
    },
    published: &[
        (376.0, 50.0, Shape::Odd, Some((1, 0))),
        (436.0, 50.0, Shape::Even, Some((0, 1))),
        (480.0, 50.0, Shape::Even, Some((0, 2))),
        (509.0, 50.0, Shape::Odd, Some((1, 1))),
        (643.0, 50.0, Shape::Odd, Some((1, 2))),
        (678.0, 50.0, Shape::Even, Some((2, 0))),
        (693.0, 50.0, Shape::Odd, Some((1, 2))),
        (733.0, 50.0, Shape::Even, Some((0, 3))),
        (756.0, 50.0, Shape::Even, Some((2, 1))),
    ],
    stat_bands: &[(800.0, TOP_HZ)],
    // Martin service data: 54.8 mm saddle spacing
    spacing: 0.0548,
    seed: 0x0d28,
    top_peak_db: -19.3,
    plate_area: 0.125,
    plate_perim: 1.45,
    // an X of two 0.49 m, a transverse 0.29, two tone bars 0.48 together,
    // four finger braces 0.4, two beside the hole 0.15 (estimates)
    brace_len: 2.3,
    plate_mass_top: 0.62,
    plate_mass_struct: 0.78,
    loc_hz: 1_500.0,
    // 2.8 mm of Sitka spruce, c_L 5150 m/s
    coinc_hz: 4_450.0,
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
// Geometry (classical, 12-fret): body ~485 mm, bouts ~365 / 280 mm,
// depth ~100 mm; the 12th fret at the joint puts the saddle 325 mm from
// it, 160 mm from the tail; the 88 mm soundhole's centre ~150 mm from it.
const NYLON: BodyData = BodyData {
    geo: Geometry {
        bridge: [0.16, 0.0, 0.0],
        top: [0.15, 0.0, 0.0],
        back: [0.20, 0.0, -0.10],
        hole: [0.335, 0.0, 0.0],
        hole_r: 0.044,
        bouts: [(0.14, 0.183), (0.38, 0.14)],
        scale: 1.0,
    },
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
        (873.0, 75.0, Shape::Tilted, None),
        (980.0, 48.0, Shape::Tilted, None),
        (1010.0, 80.0, Shape::Tilted, None),
        (1174.0, 58.0, Shape::Tilted, None),
        (1194.0, 39.0, Shape::Tilted, None),
    ],
    stat_bands: &[(260.0, 840.0), (1230.0, TOP_HZ)],
    // classical saddle spacing ~58 mm
    spacing: 0.058,
    seed: 0x0c1a,
    top_peak_db: -17.0,
    plate_area: 0.105,
    plate_perim: 1.32,
    // seven fans 1.7 m together, two closing bars 0.3, two transverse 0.5
    // (estimates)
    brace_len: 2.5,
    plate_mass_top: 0.52,
    plate_mass_struct: 0.65,
    loc_hz: 1_600.0,
    // 2.5 mm of European spruce, c_L 5300 m/s
    coinc_hz: 4_850.0,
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
    /// per mode, the participations as the bridge sums them: phi at each
    /// string, then psi at each string
    pp: Vec<[f64; 2 * STRINGS]>,
    /// the same by string (`phis[s][j]`), so the modal forces run as SIMD
    phis: [Vec<f64>; STRINGS],
    psis: [Vec<f64>; STRINGS],
    /// scratch: each mode's acceleration this sample
    qdd: Vec<f64>,
    /// When every mode's shape across the saddles is a line,
    /// phi_s = a + b xi_s, psi_s = t phi_s (xi_s the saddle's place, -1..1;
    /// the shapes `build_modes` makes): per mode (a, b, t a, t b), so a
    /// mode's force and its bridge sums take four products, not twelve.
    /// The force's columns carry 1/mass.
    line: Option<LineShapes>,
    /// per mode: (source, volume per unit q), flattened; `src_at[j]..src_at[j+1]`
    src: Vec<(usize, f64)>,
    src_at: Vec<usize>,
    /// the same by source: (mode, volume per unit q), modes in order
    by_src: crate::lanes::SparseSums,
    /// each source's volume acceleration this sample, m^3/s^2
    vacc: Vec<f64>,
    /// each source's recent volume accelerations (ring, `ring` long)
    hist: Vec<Vec<f64>>,
    ring: usize,
    pos: usize,
    /// per microphone, per source: rho/(4 pi R) and the delay R/c in samples
    mic_gain: [Vec<f64>; 2],
    mic_delay: [Vec<f64>; 2],
    /// per microphone, per source: whole samples of delay and the four
    /// Lagrange weights of its fraction (fixed, so made once)
    mic_tap: [Vec<(usize, [f64; 4])>; 2],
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
    /// The body heard by the default pair (1 m from the bridge, 30 degrees
    /// either side).
    pub fn new(preset: Preset, sr: f64) -> Self {
        Self::with_mics(preset, sr, None)
    }

    /// The default microphone pair of `preset`'s body.
    pub fn default_mics(preset: Preset) -> Mics {
        data_of(preset).geo.default_mics()
    }

    /// Whether `mics` can hear `preset`'s body: every radiating part
    /// 0.02-3 m from each microphone.
    pub fn check_mics(preset: Preset, mics: &Mics) -> Result<(), String> {
        Self::check_mics_sized(preset, mics, 1.0)
    }

    /// `check_mics` for the body `size` times the preset's (`body_size=`).
    pub fn check_mics_sized(preset: Preset, mics: &Mics, size: f64) -> Result<(), String> {
        for (i, m) in mics.iter().enumerate() {
            for p in data_of(preset).geo.scaled(size).sources() {
                let r = ((m[0] - p[0]).powi(2) + (m[1] - p[1]).powi(2) + (m[2] - p[2]).powi(2)).sqrt();
                if !(0.02..=MAX_MIC_M).contains(&r) {
                    return Err(format!(
                        "mics=: microphone {} at {:?} m is {r:.3} m from a part of the body at {:?} (keep 0.02-{MAX_MIC_M} m)",
                        i + 1,
                        m,
                        p
                    ));
                }
            }
        }
        Ok(())
    }

    /// The body heard by microphones at `mics` (None: the default pair).
    pub fn with_mics(preset: Preset, sr: f64, mics: Option<Mics>) -> Self {
        Self::with_size(preset, sr, mics, 1.0)
    }

    /// The preset's body made `size` times as big (`body_size=`, see
    /// `BODY_SIZE`), heard by microphones at `mics` (None: its default pair).
    pub fn with_size(preset: Preset, sr: f64, mics: Option<Mics>, size: f64) -> Self {
        assert!(
            (BODY_SIZE.0..=BODY_SIZE.1).contains(&size),
            "body_size={size}: {}-{}",
            BODY_SIZE.0,
            BODY_SIZE.1
        );
        let data = data_of(preset);
        let (modes, low) = build_modes(data, sr, size);
        let n = modes.len();
        let dt = 1.0 / sr;
        let geo = data.geo.scaled(size);
        let sources = geo.sources();
        let mics = mics.unwrap_or_else(|| geo.default_mics());
        if let Err(e) = Self::check_mics_sized(preset, &mics, size) {
            panic!("{e}");
        }
        let mut mic_gain = [Vec::new(), Vec::new()];
        let mut mic_delay = [Vec::new(), Vec::new()];
        for (i, m) in mics.iter().enumerate() {
            for p in &sources {
                let r = ((m[0] - p[0]).powi(2) + (m[1] - p[1]).powi(2) + (m[2] - p[2]).powi(2)).sqrt();
                mic_gain[i].push(RHO_AIR / (4.0 * PI * r));
                mic_delay[i].push(r / C_AIR * sr);
            }
        }
        // the travel time all paths share comes off (a recording lines up
        // with its playing; what is left are the differences between paths,
        // the nearest arriving one sample late, as the interpolation needs)
        let nearest = mic_delay.iter().flatten().fold(f64::INFINITY, |a, &d| a.min(d));
        for d in mic_delay.iter_mut().flatten() {
            *d += 1.0 - nearest;
        }
        let ring = ((MAX_MIC_M / C_AIR * sr) as usize + 8).next_power_of_two();
        let mut b = GuitarBody {
            modes,
            low,
            dt,
            a1: Vec::with_capacity(n),
            a2: Vec::with_capacity(n),
            b0: Vec::with_capacity(n),
            b1: Vec::with_capacity(n),
            inv_m: Vec::with_capacity(n),
            pp: Vec::with_capacity(n),
            phis: std::array::from_fn(|_| Vec::with_capacity(n)),
            psis: std::array::from_fn(|_| Vec::with_capacity(n)),
            qdd: vec![0.0; n],
            line: None,
            src: Vec::new(),
            src_at: vec![0],
            by_src: Default::default(),
            vacc: vec![0.0; sources.len()],
            hist: vec![vec![0.0; ring]; sources.len()],
            ring,
            pos: 0,
            mic_gain,
            mic_delay,
            mic_tap: [Vec::new(), Vec::new()],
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
            let mut pp = [0.0; 2 * STRINGS];
            pp[..STRINGS].copy_from_slice(&m.phi);
            pp[STRINGS..].copy_from_slice(&m.psi);
            b.pp.push(pp);
            for s in 0..STRINGS {
                b.phis[s].push(m.phi[s]);
                b.psis[s].push(m.psi[s]);
            }
            b.src.extend(m.src.iter().filter(|e| e.1 != 0.0));
            b.src_at.push(b.src.len());
        }
        let (mut by_src, mut by_src_at) = (Vec::new(), vec![0usize]);
        for k in 0..b.vacc.len() {
            for j in 0..n {
                for &(kk, vol) in &b.src[b.src_at[j]..b.src_at[j + 1]] {
                    if kk == k {
                        by_src.push((j as u32, vol));
                    }
                }
            }
            by_src_at.push(by_src.len());
        }
        b.by_src = crate::lanes::SparseSums::new(&by_src_at, &by_src);
        b.make_taps();
        b.line = LineShapes::fit(&b.modes);
        b
    }

    /// Each microphone's taps from its delays: d = n + f samples, the
    /// 4-point Lagrange weights of f.
    fn make_taps(&mut self) {
        for i in 0..2 {
            self.mic_tap[i] = self.mic_delay[i]
                .iter()
                .map(|&d| {
                    let n = d.floor();
                    let f = d - n;
                    let c0 = -f * (f - 1.0) * (f - 2.0) / 6.0;
                    let c1 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
                    let c2 = -(f + 1.0) * f * (f - 2.0) / 2.0;
                    let c3 = (f + 1.0) * f * (f - 1.0) / 6.0;
                    (n as usize, [c0, c1, c2, c3])
                })
                .collect();
        }
    }

    /// The bridge's displacement at string s (vertical z, horizontal y), m, now (sample n).
    pub fn bridge(&self, s: usize) -> (f64, f64) {
        (self.w[s][0], self.w[s][1])
    }

    /// Step the body under the strings' bridge forces (Fz, Fy) at sample n.
    /// Afterwards `bridge` reads n+1 and `accel` the acceleration at n.
    /// Fz pushes the bridge outward (away from the cavity), the same sense
    /// as positive z displacement.
    pub fn step(&mut self, f: &[(f64, f64); STRINGS]) {
        let inv_dt2 = 1.0 / (self.dt * self.dt);
        let n = self.q.len();
        if let Some(line) = &self.line {
            // the forces' four moments across the saddles
            let (mut fa, mut fb, mut ga, mut gb) = (0.0, 0.0, 0.0, 0.0);
            for s in 0..STRINGS {
                let x = saddle_xi(s);
                fa += f[s].0;
                fb += x * f[s].0;
                ga += f[s].1;
                gb += x * f[s].1;
            }
            let (a1, a2, b0, b1) = (&self.a1[..n], &self.a2[..n], &self.b0[..n], &self.b1[..n]);
            let (q, q1, u1, qdd) = (&mut self.q[..n], &mut self.q1[..n], &mut self.u1[..n], &mut self.qdd[..n]);
            let (ua, ub, uta, utb) = (&line.ua[..n], &line.ub[..n], &line.uta[..n], &line.utb[..n]);
            let (ca, cb, cta, ctb) = (&line.a[..n], &line.b[..n], &line.ta[..n], &line.tb[..n]);
            // every mode one step (elementwise: SIMD)
            for j in 0..n {
                let u = ua[j] * fa + ub[j] * fb + uta[j] * ga + utb[j] * gb;
                let (qj, q1j) = (q[j], q1[j]);
                let qn = a1[j] * qj - a2[j] * q1j + b0[j] * u + b1[j] * u1[j];
                qdd[j] = (qn - 2.0 * qj + q1j) * inv_dt2;
                q1[j] = qj;
                q[j] = qn;
                u1[j] = u;
            }
            // the bridge's four moments, in LANES interleaved partial sums
            // (a fixed order)
            let q = &*q;
            let mut acc = [[0.0f64; LANES]; 4];
            let whole = n - n % LANES;
            for ((((q4, a4), b4), ta4), tb4) in q[..whole]
                .chunks_exact(LANES)
                .zip(ca.chunks_exact(LANES))
                .zip(cb.chunks_exact(LANES))
                .zip(cta.chunks_exact(LANES))
                .zip(ctb.chunks_exact(LANES))
            {
                for l in 0..LANES {
                    acc[0][l] += a4[l] * q4[l];
                    acc[1][l] += b4[l] * q4[l];
                    acc[2][l] += ta4[l] * q4[l];
                    acc[3][l] += tb4[l] * q4[l];
                }
            }
            let mut m = pairwise(&acc);
            for j in whole..n {
                m[0] += ca[j] * q[j];
                m[1] += cb[j] * q[j];
                m[2] += cta[j] * q[j];
                m[3] += ctb[j] * q[j];
            }
            self.w2 = self.w1;
            self.w1 = self.w;
            for s in 0..STRINGS {
                let x = saddle_xi(s);
                self.w[s] = [m[0] + x * m[1], m[2] + x * m[3]];
            }
            self.gather_sources();
        } else {
            self.step_general(f, inv_dt2);
        }
        // each source into its delay line, then each microphone hears every
        // source R/c ago (4-point Lagrange interpolation), scaled 1/(4 pi R)
        let mask = self.ring - 1;
        self.pos = (self.pos + 1) & mask;
        for (h, v) in self.hist.iter_mut().zip(&self.vacc) {
            h[self.pos] = *v;
        }
        let mut p = [0.0; 2];
        for (i, pi) in p.iter_mut().enumerate() {
            for (k, (&(n, [c0, c1, c2, c3]), &gain)) in self.mic_tap[i].iter().zip(&self.mic_gain[i]).enumerate() {
                let h = &self.hist[k];
                let at = |o: usize| h[(self.pos + self.ring * 2 - n - o + 1) & mask];
                // samples at delays n-1, n, n+1, n+2: Lagrange weights for d = n + f
                let (ym1, y0, y1, y2) = (at(0), at(1), at(2), at(3));
                *pi += gain * (c0 * ym1 + c1 * y0 + c2 * y1 + c3 * y2);
            }
        }
        self.p = (p[0], p[1]);
    }

    /// Each source's volume acceleration: its modes' shares, in mode
    /// order (the same sums a scatter over the modes makes, one running
    /// sum a source, no store between the adds).
    fn gather_sources(&mut self) {
        self.by_src.run(&self.qdd, &mut self.vacc);
    }

    /// `step`'s modes for any shapes: twelve participations a mode.
    fn step_general(&mut self, f: &[(f64, f64); STRINGS], inv_dt2: f64) {
        // every mode one step under its share of the strings' forces: no
        // sums across modes here, so it runs as SIMD (each mode's
        // arithmetic as written per mode, bit for bit)
        let n = self.q.len();
        {
            let (a1, a2, b0, b1, inv_m) = (&self.a1[..n], &self.a2[..n], &self.b0[..n], &self.b1[..n], &self.inv_m[..n]);
            let (q, q1, u1, qdd) = (&mut self.q[..n], &mut self.q1[..n], &mut self.u1[..n], &mut self.qdd[..n]);
            let ph: [&[f64]; STRINGS] = std::array::from_fn(|s| &self.phis[s][..n]);
            let ps: [&[f64]; STRINGS] = std::array::from_fn(|s| &self.psis[s][..n]);
            for j in 0..n {
                let mut g = 0.0;
                for s in 0..STRINGS {
                    g += ph[s][j] * f[s].0 + ps[s][j] * f[s].1;
                }
                let u = g * inv_m[j];
                let (qj, q1j) = (q[j], q1[j]);
                let qn = a1[j] * qj - a2[j] * q1j + b0[j] * u + b1[j] * u1[j];
                qdd[j] = (qn - 2.0 * qj + q1j) * inv_dt2;
                q1[j] = qj;
                q[j] = qn;
                u1[j] = u;
            }
        }
        // the sums across modes, in mode order: the sources' volume
        // accelerations, and the bridge at each string (SIMD across the
        // strings)
        let mut wn = [0.0f64; 2 * STRINGS];
        for j in 0..n {
            let (pp, qn) = (&self.pp[j], self.q[j]);
            for l in 0..2 * STRINGS {
                wn[l] += pp[l] * qn;
            }
        }
        self.w2 = self.w1;
        self.w1 = self.w;
        for s in 0..STRINGS {
            self.w[s] = [wn[s], wn[STRINGS + s]];
        }
        self.gather_sources();
    }

    /// Bridge acceleration (z, y) at string s for the sample just stepped, m/s^2.
    pub fn accel(&self, s: usize) -> (f64, f64) {
        let k = 1.0 / (self.dt * self.dt);
        (
            (self.w[s][0] - 2.0 * self.w1[s][0] + self.w2[s][0]) * k,
            (self.w[s][1] - 2.0 * self.w1[s][1] + self.w2[s][1]) * k,
        )
    }

    /// Sound pressure at the two microphones for the sample just stepped, Pa.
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

/// Lanes of the partial sums across modes in `step`.
const LANES: usize = 4;

/// Saddle s's place across the bridge, -1 (high e) .. +1 (low E).
fn saddle_xi(s: usize) -> f64 {
    (s as f64 - 2.5) / 2.5
}

/// The modes' shapes as lines across the saddles (see `GuitarBody::line`).
struct LineShapes {
    /// the bridge's moments: a, b, t a, t b
    a: Vec<f64>,
    b: Vec<f64>,
    ta: Vec<f64>,
    tb: Vec<f64>,
    /// the same over the mode's mass (the force's columns)
    ua: Vec<f64>,
    ub: Vec<f64>,
    uta: Vec<f64>,
    utb: Vec<f64>,
}

impl LineShapes {
    /// The lines through every mode's shape, or None if one is not a line
    /// (to 1e-12 of its size).
    fn fit(modes: &[BodyMode]) -> Option<Self> {
        let n = modes.len();
        let mut l = LineShapes {
            a: Vec::with_capacity(n),
            b: Vec::with_capacity(n),
            ta: Vec::with_capacity(n),
            tb: Vec::with_capacity(n),
            ua: Vec::with_capacity(n),
            ub: Vec::with_capacity(n),
            uta: Vec::with_capacity(n),
            utb: Vec::with_capacity(n),
        };
        for m in modes {
            // least squares over the six saddles (sum xi = 0)
            let (mut sp, mut sxp, mut sxx, mut spp, mut sqp) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for s in 0..STRINGS {
                let x = saddle_xi(s);
                sp += m.phi[s];
                sxp += x * m.phi[s];
                sxx += x * x;
                spp += m.phi[s] * m.phi[s];
                sqp += m.psi[s] * m.phi[s];
            }
            let a = sp / STRINGS as f64;
            let b = sxp / sxx;
            let t = if spp > 0.0 { sqp / spp } else { 0.0 };
            let size = m.phi.iter().chain(&m.psi).fold(0.0f64, |z, v| z.max(v.abs()));
            for s in 0..STRINGS {
                let p = a + b * saddle_xi(s);
                if (m.phi[s] - p).abs() > 1e-12 * size || (m.psi[s] - t * m.phi[s]).abs() > 1e-12 * size {
                    return None;
                }
            }
            let im = 1.0 / m.mass;
            l.a.push(a);
            l.b.push(b);
            l.ta.push(t * a);
            l.tb.push(t * b);
            l.ua.push(a * im);
            l.ub.push(b * im);
            l.uta.push(t * a * im);
            l.utb.push(t * b * im);
        }
        Some(l)
    }
}

fn data_of(preset: Preset) -> &'static BodyData {
    match preset {
        Preset::Steel => &STEEL,
        Preset::Nylon => &NYLON,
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
fn solve_low(lm: &LowModel) -> ([(f64, f64, f64); 3], [[f64; 3]; 3], LowSolved) {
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
    let mut parts = [[0.0; 3]; 3];
    for i in 0..3 {
        let v = vecs[i];
        let x = [1.0, v[1] / v[0], v[2] / v[0]];
        let m: f64 = (0..3).map(|k| masses[k] * x[k] * x[k]).sum();
        let s: f64 = (0..3).map(|k| a[k] * x[k]).sum();
        out[i] = (w2[i].sqrt() / tp, m, s);
        parts[i] = [a[0] * x[0], a[1] * x[1], a[2] * x[2]];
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
    (out, parts, solved)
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

/// Baffled finite-plate radiation efficiency sigma(f) (Maidanik 1962 / Fahy
/// eq. 2.54): corner and edge radiation below coincidence, peak near fc,
/// and approaching unity above coincidence. Invariant under Schelleng
/// similarity scaling (f -> f/s, fc -> fc/s, A -> A s^2, P -> P s).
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
        ((lam_c * lam_c / a_p) * g1 + (p_p * lam_c / a_p) * g2).min(1.1)
    } else if alpha <= 1.05 {
        (0.45 * (p_p / lam_c).sqrt()).min(1.1)
    } else {
        (1.0 / (1.0 - 1.0 / alpha).sqrt()).min(1.1)
    }
}

/// Finite-baffle radiation efficiency, averaged over the modes near `f`, of an
/// orthotropic spruce soundboard (Sitka/European spruce D_T/D_L = 1/12, H/D_L = 0.16;
/// Haines 1979 / Fletcher & Rossing Table 2.2), multiplied by the finite-box
/// rim diffraction factor (k a_eff)^2 / (1 + (k a_eff)^2) with
/// a_eff = sqrt(A_p / pi). The plate has more modes across the grain, where
/// it is softest: their number per angle goes as k^2, so as D(angle)^-1/2.
/// Strictly invariant under Schelleng body_size=s.
fn finite_baffle_ortho_sigma(f: f64, fc_l: f64, a_p: f64, p_p: f64) -> f64 {
    const N_ANG: usize = 16;
    let (mut sum, mut count) = (0.0, 0.0);
    for i in 0..N_ANG {
        let th = 0.04 + (0.5 * PI - 0.08) * (i as f64 + 0.5) / N_ANG as f64;
        let (sn, cs) = th.sin_cos();
        let d_rel = cs.powi(4) + 0.32 * cs * cs * sn * sn + (1.0 / 12.0) * sn.powi(4);
        let modes = 1.0 / d_rel.sqrt();
        sum += modes * maidanik_sigma(f, fc_l * modes, a_p, p_p);
        count += modes;
    }
    let sigma_ortho = sum / count;
    let a_eff = (a_p / PI).sqrt();
    let ka = 2.0 * PI * f * a_eff / C_AIR;
    let ka2 = ka * ka;
    sigma_ortho * (ka2 / (1.0 + ka2))
}

/// The body's modes at `s` times the preset's size (`BODY_SIZE`; 1 is the
/// preset itself, and at 1 every number below is the unscaled one exactly).
fn build_modes(data: &BodyData, sr: f64, s: f64) -> (Vec<BodyMode>, LowSolved) {
    let top = TOP_HZ.min(0.45 * sr);
    let mut rng = Rng::new(crate::rng::seed(data.seed));
    // saddle positions across the bridge, -1 (high e) .. +1 (low E)
    let mut xi = [0.0; STRINGS];
    for si in 0..STRINGS {
        xi[si] = (si as f64 - 2.5) / 2.5;
    }
    let _ = data.spacing; // shapes are linear in xi, so the width cancels
    let c0 = RHO_AIR / (4.0 * PI * MIC_R);

    // 1. the coupled modes (scaled: frequencies 1/s, masses s^3, areas s^2,
    // the cavity s^3)
    let l = &data.low;
    let lm = LowModel {
        target: [l.target[0] / s, l.target[1] / s, l.target[2] / s],
        q: l.q,
        m_top: l.m_top * s * s * s,
        m_back: l.m_back * s * s * s,
        back_area: l.back_area,
        a_hole: l.a_hole * s * s,
        vol: l.vol * s * s * s,
        f_helm: l.f_helm / s,
    };
    let (low, parts, solved) = solve_low(&lm);

    // 2D top-plate cell geometry (scaled with body_size for exact similarity)
    let geo = data.geo.scaled(s);
    let sources = geo.sources();
    let cells = &sources[3..];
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
    let x0 = x_min - 0.045 * s;
    let lx = (x_max + 0.045 * s) - x0;
    let ly = (y_max + 0.045 * s) - (y_min - 0.045 * s);

    // Compact lower-bout breathing bell (0.55 * R_bout around geo.top) for
    // distributing the low-3 top piston: exact total volume at low f, smooth
    // off-axis roll-off above ~1.2 kHz without a 2 kHz comb notch.
    let r_bell = 0.55 * geo.bouts[0].1;
    let mut t11_w: Vec<f64> = cells
        .iter()
        .map(|c| {
            let rho = ((c[0] - geo.top[0]).hypot(c[1]) / r_bell).min(1.0);
            (0.5 * PI * rho).cos().max(0.0).powf(1.5)
        })
        .collect();
    let t11_sum: f64 = t11_w.iter().sum();
    for w in &mut t11_w {
        *w /= t11_sum;
    }

    // Spatial mode-shape draws use their own stream so every mode keeps the
    // frequency, Q, and bridge admittance draws from `rng`.
    let mut cell_rng = Rng::new(crate::rng::seed(data.seed ^ 0x5eed_ce11));
    let mut modes = Vec::new();
    for i in 0..3 {
        let (hz, mass, vol) = low[i];
        let mut phi = [1.0; STRINGS];
        let mut psi = [0.0; STRINGS];
        // low breathing modes move the bridge almost straight up and down
        let tilt = (5.0 * (2.0 * uni(&mut rng) - 1.0)).to_radians().tan();
        for si in 0..STRINGS {
            phi[si] = 1.0;
            psi[si] = tilt;
        }
        let mut src = Vec::with_capacity(n_cells + 2);
        src.push((1, parts[i][1]));
        src.push((2, parts[i][2]));
        for (ci, &w) in t11_w.iter().enumerate() {
            if w > 1e-6 {
                src.push((3 + ci, parts[i][0] * w));
            }
        }
        modes.push(BodyMode {
            hz,
            q: data.low.q[i],
            mass,
            phi,
            psi,
            rad: [c0 * vol, c0 * vol],
            kind: ModeKind::Coupled,
            src,
        });
    }
    // Scale coupled bridge masses so their summed admittance peaks at the
    // published level (s^-2 under body_size=s).
    let strongest = low_peak(&modes);
    let heavier = strongest / 10f64.powf((data.top_peak_db - 40.0 * s.log10()) / 20.0);
    for m in modes.iter_mut() {
        m.mass *= heavier;
    }

    // 2. + 3. published and statistical modes: frequency, Q, shape, kind, optional (m_y, n_x)
    let mut upper: Vec<(f64, f64, Shape, ModeKind, Option<(u8, u8)>)> = data
        .published
        .iter()
        .filter(|m| m.0 / s < top)
        .map(|&(f, q, sh, mn)| (f / s, q, sh, ModeKind::Published, mn))
        .collect();
    // Rayleigh gaps with unit mean: sigma sqrt(-2 ln u), sigma = sqrt(2/pi)
    let rayleigh_sigma = (2.0 / PI).sqrt();
    // (scaled: the bands' edges as 1/s, except the top of the bank; the mean
    // gap at f is the unscaled one at f s, over s)
    let gap_at = |f: f64| stat_gap(f * s) / s;
    for &(lo, hi) in data.stat_bands {
        let hi = if hi >= TOP_HZ { hi } else { hi / s };
        let mut f = lo / s;
        loop {
            let u = (1.0 - uni(&mut rng)).max(1e-12);
            f += gap_at(f) * rayleigh_sigma * (-2.0 * u.ln()).sqrt();
            if f >= hi.min(top) {
                break;
            }
            let q = 30.0 + 50.0 * uni(&mut rng);
            upper.push((f, q, Shape::Tilted, ModeKind::Statistical, None));
        }
    }
    upper.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

    // Scaled plate constants for finite-baffle orthotropic radiation and
    // structural mass partition (exact Schelleng similarity under body_size=s)
    let a_plate = data.plate_area * s * s;
    // a brace is an edge on either side (Maidanik 1962, ribbed panels): below
    // coincidence the sound comes from the edges, so the braces carry most of it
    let p_plate = (data.plate_perim + 2.0 * data.brace_len) * s;
    let m_top = data.plate_mass_top * s * s * s;
    let m_struct = data.plate_mass_struct * s * s * s;
    let f_loc = data.loc_hz / s;
    let fc = data.coinc_hz / s;
    let offs = [-0.03 * s, 0.0, 0.03 * s];
    let ell_b = 0.09 * s;

    let n = upper.len();
    for j in 0..n {
        let (hz, q, shape, kind, mn) = upper[j];
        // local spacing: half the distance between the neighbours
        // (the statistical modes use their mean gap: the density is what
        // sets the mean, the random gaps only scatter the peaks)
        let gap = if kind == ModeKind::Statistical {
            gap_at(hz)
        } else {
            let below = if j > 0 { upper[j - 1].0 } else { hz - gap_at(hz) };
            let above = if j + 1 < n { upper[j + 1].0 } else { hz + gap_at(hz) };
            0.5 * (above - below)
        };
        let mut phi = [0.0; STRINGS];
        let mut kappa = 0.0;
        match shape {
            Shape::Even => phi = [1.0; STRINGS],
            Shape::Odd => {
                for si in 0..STRINGS {
                    phi[si] = xi[si];
                }
            }
            Shape::Tilted => {
                kappa = 1.5 * (2.0 * uni(&mut rng) - 1.0);
                for si in 0..STRINGS {
                    phi[si] = 1.0 + kappa * xi[si];
                }
            }
        }
        // Unit-norm bridge tilt vector (cos theta, sin theta) so steep
        // in-plane modes (Woodhouse 2004b up to +-80 deg) keep physical
        // modal mass instead of diverging as tan^2(theta) in Y_yy and p/F_y.
        // MEAN_COS2 = E[cos^2(theta)] for modal_angle (Laplace 18 deg, +-80 deg)
        // keeps the band-averaged vertical conductance G_z equal to target.
        const MEAN_COS2: f64 = 0.8677;
        let phi2 = phi.iter().map(|x| x * x).sum::<f64>() / STRINGS as f64;
        // (scaled: the conductance at f is the unscaled one at f s, times s^-2)
        let mass = (phi2 * MEAN_COS2) / (4.0 * (mean_conductance(hz * s) / (s * s)) * gap);
        let (st, ct) = modal_angle(&mut rng).sin_cos();
        let mut psi_b = [0.0; STRINGS];
        for si in 0..STRINGS {
            let base = phi[si];
            phi[si] = ct * base;
            psi_b[si] = st * base;
        }
        let sign0 = if uni(&mut rng) < 0.5 { -1.0 } else { 1.0 };
        // preserve rng stream alignment
        let _ = uni(&mut rng);

        // First-principles finite-baffle orthotropic modal radiating volume
        // S_eff (m^2) with whole-body -> top-plate mass partition M_eff(f)
        // and consistent radiation damping Q_tot = Q / (1 + Q * eta_rad).
        // Strictly invariant under Schelleng body_size=s scaling (|p/F| ~ s^-1).
        let w0 = 2.0 * PI * hz;
        let sig = finite_baffle_ortho_sigma(hz, fc, a_plate, p_plate);
        let m_eff = m_top + m_struct / (1.0 + (hz / f_loc).powi(2));
        // Only the normal-to-soundboard component (cos theta) radiates;
        // steep in-plane bridge/rib modes couple weakly to acoustic pressure.
        let eta_rad = (RHO_AIR * C_AIR * a_plate * sig * ct * ct) / (w0 * m_eff);
        let q_tot = q / (1.0 + q * eta_rad);
        let s_eff = (C_AIR / (PI.sqrt() * hz)) * ct.abs() * (a_plate * sig * (mass / m_eff)).sqrt();

        // Signed 2D plate mode shape over top cells, self-consistent with
        // bridge parity (Even/Odd/Tilted), 3x3 sub-cell averaged.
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
                        Shape::Odd => (ny * PI * py / (0.5 * ly)).sin(),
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
        // For non-Odd modes, orient bridge cell positive and add forced
        // localized bridge-patch radiation growing with sqrt(f).
        if shape != Shape::Odd {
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
        }
        // Keep the top K = 6 cells by |psi_c| and normalize by exact
        // spherical sinc(k_j d_ab) so isotropic radiated power matches S_eff^2.
        let mut order: Vec<usize> = (0..n_cells).collect();
        order.sort_by(|&a, &b| psi_c[b].abs().partial_cmp(&psi_c[a].abs()).unwrap());
        let k_keep = 6.min(n_cells);
        let top_idx = &order[..k_keep];
        let mut w_sub: Vec<f64> = top_idx.iter().map(|&ci| psi_c[ci]).collect();
        if shape == Shape::Odd {
            let mean = w_sub.iter().sum::<f64>() / k_keep as f64;
            for w in &mut w_sub {
                *w -= mean;
            }
        }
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
        // Bound individual cell amplitudes by l2_norm so sub-coincidence
        // multipole modes cannot blow up in the near field while preserving
        // exact isotropic radiation power at and above coincidence.
        let scale_w = (s_eff / rad_norm.max(l2_norm)) * sign0;
        let src: Vec<(usize, f64)> = top_idx
            .iter()
            .zip(&w_sub)
            .map(|(&ci, &w)| (3 + ci, w * scale_w))
            .collect();

        modes.push(BodyMode {
            hz,
            q: q_tot,
            mass,
            phi,
            psi: psi_b,
            rad: [c0 * s_eff * sign0, c0 * s_eff * sign0],
            kind,
            src,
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

    /// body_size=: at 1 the body is the preset's to the bit; at s every
    /// coupled and published mode sits at 1/s of its frequency, the bank
    /// has more modes per hertz, and the low modes' admittance peak is s^-2
    /// of the preset's.
    #[test]
    fn body_size_scales_every_mode() {
        for preset in [Preset::Steel, Preset::Nylon] {
            let a = GuitarBody::new(preset, SR);
            let one = GuitarBody::with_size(preset, SR, None, 1.0);
            assert_eq!(a.modes().len(), one.modes().len());
            for (x, y) in a.modes().iter().zip(one.modes()) {
                assert_eq!(x.hz.to_bits(), y.hz.to_bits());
                assert_eq!(x.mass.to_bits(), y.mass.to_bits());
                assert_eq!(x.rad[0].to_bits(), y.rad[0].to_bits());
            }
            let s = 1.13;
            let c = GuitarBody::with_size(preset, SR, None, s);
            for i in 0..3 {
                let r = c.modes()[i].hz * s / a.modes()[i].hz;
                assert!((r - 1.0).abs() < 1e-6, "{preset:?} coupled mode {i}: ratio {r}");
            }
            let publ = |b: &GuitarBody| -> Vec<f64> {
                b.modes().iter().filter(|m| m.kind == ModeKind::Published).map(|m| m.hz).collect()
            };
            let (pa, pc) = (publ(&a), publ(&c));
            assert_eq!(pa.len(), pc.len());
            for (x, y) in pa.iter().zip(&pc) {
                assert!((y * s / x - 1.0).abs() < 1e-12);
            }
            assert!(c.modes().len() > a.modes().len(), "{preset:?}: {} modes at 1.13, {} at 1", c.modes().len(), a.modes().len());
            let db = 20.0 * (low_peak(&c.modes()[..3]) / low_peak(&a.modes()[..3])).log10();
            assert!((db + 40.0 * s.log10()).abs() < 0.05, "{preset:?}: peak {db:.2} dB, want {:.2}", -40.0 * s.log10());
            println!("{preset:?} at {s}: A0 {:.1} Hz, {} modes, peak {db:+.2} dB", c.modes()[0].hz, c.modes().len());
        }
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

    /// The two microphones' response to a 1 N s vertical impulse midway
    /// between strings 3 and 4, by octave band from 62.5 Hz: (side/mid dB,
    /// L-R dB, cross-phase deg of the band's summed cross-spectrum), from
    /// 16 log-spaced DFT bins per band over 0.5 s.
    fn mic_bands(mut b: GuitarBody) -> Vec<(f64, f64, f64)> {
        let n = (0.5 * SR) as usize;
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        let mut f = [(0.0, 0.0); STRINGS];
        for i in 0..n {
            let g = if i == 0 { 0.5 * SR } else { 0.0 };
            f[2].0 = g;
            f[3].0 = g;
            b.step(&f);
            let (p0, p1) = b.out();
            l.push(p0);
            r.push(p1);
        }
        let dft = |x: &[f64], hz: f64| {
            let w = 2.0 * PI * hz / SR;
            x.iter().enumerate().fold((0.0, 0.0), |a, (i, v)| (a.0 + v * (w * i as f64).cos(), a.1 - v * (w * i as f64).sin()))
        };
        let mut out = Vec::new();
        let mut lo = 62.5;
        while lo < 16_000.0 {
            let (mut ll, mut rr, mut cr, mut ci, mut ss, mut mm) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            for k in 0..16 {
                let hz = lo * 2f64.powf((k as f64 + 0.5) / 16.0);
                let (a, bb) = (dft(&l, hz), dft(&r, hz));
                ll += a.0 * a.0 + a.1 * a.1;
                rr += bb.0 * bb.0 + bb.1 * bb.1;
                cr += a.0 * bb.0 + a.1 * bb.1;
                ci += a.1 * bb.0 - a.0 * bb.1;
                ss += (a.0 - bb.0).powi(2) + (a.1 - bb.1).powi(2);
                mm += (a.0 + bb.0).powi(2) + (a.1 + bb.1).powi(2);
            }
            out.push((10.0 * (ss / mm).log10(), 10.0 * (ll / rr).log10(), ci.atan2(cr).to_degrees()));
            lo *= 2.0;
        }
        out
    }

    /// Two microphones at one point hear exactly the same.
    #[test]
    fn mics_at_one_point_hear_alike() {
        let m = [0.3, 0.1, 0.4];
        let mut b = GuitarBody::with_mics(Preset::Steel, SR, Some([m, m]));
        let mut f = [(0.0, 0.0); STRINGS];
        for i in 0..4800 {
            f[2].0 = if i == 0 { 1.0 } else { 0.0 };
            b.step(&f);
            let (p0, p1) = b.out();
            assert_eq!(p0, p1);
        }
    }

    /// The default pair, 1 m from the bridge 30 degrees either side: the
    /// low coupled modes reach both alike (mono bass, side/mid < -25 dB),
    /// while the 2D signed plate modes above 1 kHz radiate directional lobes
    /// across the 60-degree span, opening the top-end image well above bass.
    #[test]
    fn default_pair_is_mono_low_and_wide_high() {
        for p in [Preset::Steel, Preset::Nylon] {
            let bands = mic_bands(GuitarBody::new(p, SR));
            eprintln!("{p:?} default pair (side/mid, L-R, phase): {bands:.1?}");
            assert!(bands[0].0 < -25.0 && bands[1].0 < -25.0, "{p:?}: bass side/mid {:.1} {:.1} dB", bands[0].0, bands[1].0);
            for b in &bands[5..8] {
                assert!((-25.0..8.0).contains(&b.0), "{p:?}: top-end side/mid {:.1} dB", b.0);
            }
        }
    }

    /// Finite-baffle orthotropic plate radiation efficiency and structural
    /// mass partition are strictly Schelleng-invariant under body_size=s,
    /// preserve the 400-550 Hz dip relative to 2.5-6 kHz coincidence
    /// radiation, and keep radiation damping consistent (Q_tot < Q).
    #[test]
    fn plate_radiation_efficiency_and_scaling() {
        for p in [Preset::Steel, Preset::Nylon] {
            let d = data_of(p);
            let s = 1.2;
            for f in [400.0, 1000.0, 2000.0, 4000.0, 8000.0] {
                let s1 = finite_baffle_ortho_sigma(f, d.coinc_hz, d.plate_area, d.plate_perim);
                let s2 = finite_baffle_ortho_sigma(f / s, d.coinc_hz / s, d.plate_area * s * s, d.plate_perim * s);
                assert!((s1 - s2).abs() < 1e-12, "{p:?} sigma_eff not Schelleng-invariant at {f} Hz");
                let m1 = d.plate_mass_top + d.plate_mass_struct / (1.0 + (f / d.loc_hz).powi(2));
                let m2 = d.plate_mass_top * s.powi(3)
                    + (d.plate_mass_struct * s.powi(3)) / (1.0 + ((f / s) / (d.loc_hz / s)).powi(2));
                assert!((m2 / (m1 * s.powi(3)) - 1.0).abs() < 1e-12, "{p:?} M_eff not Schelleng-invariant at {f} Hz");
            }
            let b = GuitarBody::new(p, SR);
            let b_big = GuitarBody::with_size(p, SR, None, s);
            for (m1, m2) in b.modes().iter().filter(|m| m.kind == ModeKind::Published)
                .zip(b_big.modes().iter().filter(|m| m.kind == ModeKind::Published))
            {
                // Strip the random modal-angle factor cos(theta) so scaling is exact
                // even when a shifted statistical band draws different angles (Nylon).
                let ct1 = m1.phi[2].hypot(m1.phi[3])
                    / (m1.phi[2].hypot(m1.psi[2]).hypot(m1.phi[3].hypot(m1.psi[3]))).max(1e-18);
                let ct2 = m2.phi[2].hypot(m2.phi[3])
                    / (m2.phi[2].hypot(m2.psi[2]).hypot(m2.phi[3].hypot(m2.psi[3]))).max(1e-18);
                let rad_ratio = (m2.rad[0].abs() / (ct2 * m2.mass.sqrt()))
                    / (m1.rad[0].abs() / (ct1 * m1.mass.sqrt()))
                    / s.sqrt();
                assert!((rad_ratio - 1.0).abs() < 1e-12, "{p:?} published rad/(ct*sqrt(mass)) not sqrt(s): {rad_ratio}");
                assert!(m1.q > 0.0 && m2.q > 0.0);
            }
            let lvl = |lo: f64, hi: f64| {
                let (mut sum, mut n) = (0.0, 0.0);
                let mut hz = lo;
                while hz <= hi {
                    sum += mag(b.pressure_response(hz)).powi(2);
                    n += 1.0;
                    hz *= 1.002;
                }
                10.0 * (sum / n).log10()
            };
            let dip = lvl(400.0, 550.0);
            let coinc = lvl(2500.0, 6000.0);
            assert!(coinc > dip + 1.0, "{p:?}: 2.5-6 kHz ({coinc:.1} dB) should rise above 400-550 Hz dip ({dip:.1} dB)");
        }
    }

    /// Sound at 1 m per newton at the bridge, 500 Hz to 6 kHz, against 18
    /// steel-string guitars (Freour et al., ISMA 2014, Fig. 3b: microphone at
    /// the height of the neck joint, hammer between the low strings, levels in
    /// a 500 Hz window). The shape is compared, not the level: their guitars
    /// have ripples of their own, but no rise toward 5 kHz.
    #[test]
    fn sounds_per_newton_like_measured_guitars() {
        const MEASURED: [(f64, f64); 15] = [
            (550.0, -15.0), (700.0, -13.3), (850.0, -12.4), (1000.0, -12.6), (1250.0, -15.2),
            (1600.0, -16.9), (2000.0, -11.6), (2300.0, -9.2), (2800.0, -12.3), (3150.0, -14.7),
            (3600.0, -13.6), (4000.0, -13.4), (4500.0, -17.8), (5000.0, -15.7), (5600.0, -18.5),
        ];
        let mic = [0.508, 0.0, 1.0];
        let mut b = GuitarBody::with_mics(Preset::Steel, SR, Some([mic, mic]));
        let mut f = [(0.0, 0.0); STRINGS];
        let p: Vec<f64> = (0..12_000)
            .map(|i| {
                let g = if i == 0 { 0.5 * SR } else { 0.0 };
                (f[4].0, f[5].0) = (g, g);
                b.step(&f);
                b.out().0 / SR
            })
            .collect();
        let level = |hz: f64| {
            let power = |hz: f64| {
                let w = 2.0 * PI * hz / SR;
                let (c, s) = p.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, x)| {
                    let (sn, cs) = (w * i as f64).sin_cos();
                    (c + x * cs, s + x * sn)
                });
                c * c + s * s
            };
            10.0 * ((0..25).map(|i| power(hz + 20.0 * (i as f64 - 12.0))).sum::<f64>() / 25.0).log10()
        };
        let off: Vec<(f64, f64)> = MEASURED.iter().map(|&(hz, db)| (hz.log2(), level(hz) - db)).collect();
        let n = off.len() as f64;
        let (mx, my) = off.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
        let (sxy, sxx) = off.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + (x - mx) * (y - my), b + (x - mx).powi(2)));
        let slope = sxy / sxx;
        let shape: Vec<f64> = off.iter().map(|(_, y)| y - my).collect();
        eprintln!("ours minus measured: level {my:.1} dB, slope {slope:.1} dB/octave, shape {shape:.1?}");
        assert!(slope.abs() < 2.5, "{slope:.1} dB per octave");
    }

    /// A spaced pair (one ~10 cm past the tail end, 35 cm out; one ~4 cm
    /// past the neck joint, 10 cm out) opens the bass: the low top/back/air
    /// sources sit at different distances from each microphone, so side/mid
    /// rises from below -25 dB to about -8 dB at 62 Hz with a few tens of
    /// degrees between the channels. This is the pair fitted on three clean
    /// notes of a stereo acoustic recording and checked on four others.
    #[test]
    fn a_spaced_pair_opens_the_bass() {
        let mics = [[-0.1, -0.1, 0.35], [0.55, -0.3, 0.1]];
        GuitarBody::check_mics(Preset::Steel, &mics).unwrap();
        let bands = mic_bands(GuitarBody::with_mics(Preset::Steel, SR, Some(mics)));
        eprintln!("spaced pair (side/mid, L-R, phase): {bands:.1?}");
        assert!((-14.0..-3.0).contains(&bands[0].0), "62 Hz side/mid {:.1} dB", bands[0].0);
        assert!((-20.0..-6.0).contains(&bands[1].0), "125 Hz side/mid {:.1} dB", bands[1].0);
        assert!((15.0..60.0).contains(&bands[0].2.abs()), "62 Hz phase {:.1} deg", bands[0].2);
    }

    /// Distance and travel time: of two microphones on the top's normal at
    /// 0.5 and 1 m, the nearer hears the low modes ~6 dB louder and
    /// 0.5/343 s earlier (52 degrees ahead at 100 Hz).
    #[test]
    fn mics_hear_distance_and_delay() {
        let g = STEEL.geo.bridge;
        let mics = [[g[0], 0.0, 0.5], [g[0], 0.0, 1.0]];
        let mut b = GuitarBody::with_mics(Preset::Steel, SR, Some(mics));
        let mut f = [(0.0, 0.0); STRINGS];
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for i in 0..(SR as usize) {
            f[2].0 = if i == 0 { 1.0 } else { 0.0 };
            b.step(&f);
            let (p0, p1) = b.out();
            l.push(p0);
            r.push(p1);
        }
        let dft = |x: &[f64], hz: f64| {
            let w = 2.0 * PI * hz / SR;
            x.iter().enumerate().fold((0.0, 0.0), |a, (i, v)| (a.0 + v * (w * i as f64).cos(), a.1 - v * (w * i as f64).sin()))
        };
        let (a, c) = (dft(&l, 100.0), dft(&r, 100.0));
        let level = 10.0 * ((a.0 * a.0 + a.1 * a.1) / (c.0 * c.0 + c.1 * c.1)).log10();
        let lead = (a.1 * c.0 - a.0 * c.1).atan2(a.0 * c.0 + a.1 * c.1).to_degrees();
        eprintln!("0.5 m vs 1 m at 100 Hz: {level:+.2} dB, near one {lead:+.1} deg");
        assert!((level - 6.0).abs() < 1.5, "level {level:+.2} dB, want ~+6");
        let want = 360.0 * 100.0 * 0.5 / C_AIR;
        assert!((lead - want).abs() < 8.0, "phase {lead:+.1} deg, want +{want:.1}");
    }

    /// Microphones too near (or inside) the body are refused.
    #[test]
    fn mics_must_be_outside_the_body() {
        assert!(GuitarBody::check_mics(Preset::Steel, &[STEEL.geo.hole, [0.2, 0.0, 1.0]]).is_err());
        assert!(GuitarBody::check_mics(Preset::Steel, &GuitarBody::default_mics(Preset::Steel)).is_ok());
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
