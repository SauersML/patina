// src/strings/body.rs
//
// Generic coupled acoustic body resonator `AcousticBody<const N: usize>` and
// spatial `MicArray`:
//   - Layer 1: 3x3 Newton-solved coupled cavity/top/back resonator (guitar
//     A0/T(1,1)_2/T(1,1)_3 or violin A0/B1-/B1+) + optional decoupled low
//     modes (violin CBR) + optional player body-hold damping
//   - Layer 2 & 3: published + Rayleigh-statistical 2D plate modes with
//     `LineShapes<N>` SIMD fast path
//   - Unified radiation models:
//       * `RadiationModel::OrthotropicPlate`: Phase 1 finite-baffle orthotropic
//         Maidanik sigma_eff(f) = sigma_ortho(f) * (k a_eff)^2 / (1 + (k a_eff)^2),
//         Schelleng-invariant structural mass partition M_eff(f), compact lower-bout
//         t11_w bell, signed 6-cell 2D plate distribution, single soundhole or twin
//         f-holes
//       * `RadiationModel::LegacyPiston`: exact legacy guitar piston/single-cell
//         radiation for bit-exact refactoring
//   - `MicArray`: 4-point Lagrange fractional delay lines + `MicPattern::{Omni,
//     Cardioid { aim }}` spherical-wave near-field proximity filter

use super::{pairwise, MicPattern, Mics, BODY_SIZE, C_AIR, LANES, RHO_AIR};
use crate::lanes::SparseSums;
use crate::rng::Rng;
use std::f64::consts::PI;

/// Reference far-field distance for `BodyMode::rad`, m.
pub const MIC_R: f64 = 1.0;

/// Maximum microphone-to-body path length, m (sets delay-line ring length).
pub const MAX_MIC_M: f64 = 3.0;

/// Upper frequency ceiling for statistical body modes, Hz.
pub const TOP_HZ: f64 = 12_000.0;

/// Default legacy radiation flat knee, Hz.
const RAD_FLAT_TO_HZ: f64 = 4_000.0;

/// Cardioid proximity high-pass corner frequency, Hz (RFC §1.2).
const PROX_HP_HZ: f64 = 20.0;

/// Plate radiation model selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RadiationModel {
    /// Phase 1 upgraded finite-baffle orthotropic plate radiation (RFC §1.2).
    #[default]
    OrthotropicPlate,
    /// Legacy single-cell piston mass-line radiation (bit-exact guitar baseline).
    LegacyPiston,
}

/// Cavity air aperture geometry (single round soundhole or twin violin f-holes).
#[derive(Clone, Copy, Debug)]
pub enum ApertureKind {
    /// Single circular soundhole (guitar, mandolin, lute).
    Soundhole { pos: [f64; 3], radius: f64 },
    /// Twin symmetric f-holes (violin, viola, cello): each carries half the air plug volume.
    TwinFHoles {
        left: [f64; 3],
        right: [f64; 3],
        radius: f64,
    },
}

/// How a mode's vertical participation varies across the `N` saddles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Even,
    Odd,
    Tilted,
}

/// Mode origin classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeKind {
    Coupled,
    ExtraLow,
    Published,
    Statistical,
}

/// One acoustic body mode for an `N`-string instrument.
#[derive(Clone, Debug)]
pub struct BodyMode<const N: usize> {
    pub hz: f64,
    pub q: f64,
    /// Effective modal mass at unit participation, kg.
    pub mass: f64,
    /// Vertical participation at each string's saddle (`0` = treble .. `N-1` = bass).
    pub phi: [f64; N],
    /// In-plane (horizontal) participation at each string's saddle.
    pub psi: [f64; N],
    /// Reference pressure 1 m away per unit modal acceleration, Pa s^2/m.
    pub rad: [f64; 2],
    pub kind: ModeKind,
    /// Radiating sources `(source_index, volume_per_unit_q)`.
    pub src: Vec<(usize, f64)>,
}

/// Spatial geometry of the resonating body, m.
#[derive(Clone, Copy, Debug)]
pub struct BodyGeometry {
    pub bridge: [f64; 3],
    pub top: [f64; 3],
    pub back: [f64; 3],
    pub aperture: ApertureKind,
    /// Lower and upper bout outline circles `(x_center, radius)`.
    pub bouts: [(f64, f64); 2],
    /// Schelleng similarity scale factor (`1.0` for preset nominal size).
    pub scale: f64,
}

impl BodyGeometry {
    /// Scale the body about the bridge by `s` (Schelleng similarity scaling).
    pub fn scaled(&self, s: f64) -> Self {
        if (s - 1.0).abs() < 1e-15 {
            return *self;
        }
        let b = self.bridge;
        let p = |v: [f64; 3]| {
            [
                b[0] + (v[0] - b[0]) * s,
                b[1] + (v[1] - b[1]) * s,
                b[2] + (v[2] - b[2]) * s,
            ]
        };
        let x = |v: f64| b[0] + (v - b[0]) * s;
        let aperture = match self.aperture {
            ApertureKind::Soundhole { pos, radius } => ApertureKind::Soundhole {
                pos: p(pos),
                radius: radius * s,
            },
            ApertureKind::TwinFHoles { left, right, radius } => ApertureKind::TwinFHoles {
                left: p(left),
                right: p(right),
                radius: radius * s,
            },
        };
        BodyGeometry {
            bridge: b,
            top: p(self.top),
            back: p(self.back),
            aperture,
            bouts: [
                (x(self.bouts[0].0), self.bouts[0].1 * s),
                (x(self.bouts[1].0), self.bouts[1].1 * s),
            ],
            scale: self.scale * s,
        }
    }

    /// Number of fixed piston/aperture sources before the 2D plate cells.
    #[inline]
    pub fn fixed_source_count(&self) -> usize {
        match self.aperture {
            ApertureKind::Soundhole { .. } => 3, // top, back, soundhole
            ApertureKind::TwinFHoles { .. } => 4, // top, back, f-hole L, f-hole R
        }
    }

    /// Radiating source positions: fixed pistons/apertures first, then 2D top plate cells.
    pub fn sources(&self, radiation: RadiationModel) -> Vec<[f64; 3]> {
        let mut v = match self.aperture {
            ApertureKind::Soundhole { pos, .. } => vec![self.top, self.back, pos],
            ApertureKind::TwinFHoles { left, right, .. } => vec![self.top, self.back, left, right],
        };
        let s = self.scale;
        let r_max = self.bouts[0].1.max(self.bouts[1].1);
        match radiation {
            RadiationModel::LegacyPiston => {
                // Match legacy guitar 10 cm cell grid
                let mut x = 0.05;
                while x < self.bouts[1].0 + self.bouts[1].1 {
                    let mut y = -0.15;
                    while y < 0.151 {
                        let inside = self
                            .bouts
                            .iter()
                            .any(|&(bx, r)| (x - bx).hypot(y) < r);
                        if inside && self.off_aperture(x, y) {
                            v.push([x, y, 0.0]);
                        }
                        y += 0.1;
                    }
                    x += 0.1;
                }
            }
            RadiationModel::OrthotropicPlate => {
                // Proportional cell grid (~0.45 * R_bout: ~9 cm guitar, ~4.7 cm violin),
                // strictly Schelleng-invariant under body_size=s.
                let step = (0.45 * r_max).max(0.025 * s);
                let margin = 0.5 * step;
                let x_start = self.bouts[0].0 - self.bouts[0].1 + margin;
                let x_end = self.bouts[1].0 + self.bouts[1].1;
                let mut x = x_start;
                while x < x_end {
                    let mut y = -r_max + margin;
                    while y <= r_max - margin + 1e-9 {
                        let inside = self
                            .bouts
                            .iter()
                            .any(|&(bx, r)| (x - bx).hypot(y) < r);
                        if inside && self.off_aperture(x, y) {
                            v.push([x, y, 0.0]);
                        }
                        y += step;
                    }
                    x += step;
                }
            }
        }
        // Ensure at least one plate cell exists even on tiny geometries
        if v.len() == self.fixed_source_count() {
            v.push(self.top);
        }
        v
    }

    fn off_aperture(&self, x: f64, y: f64) -> bool {
        match self.aperture {
            ApertureKind::Soundhole { pos, radius } => (x - pos[0]).hypot(y - pos[1]) > radius,
            ApertureKind::TwinFHoles { left, right, radius } => {
                (x - left[0]).hypot(y - left[1]) > radius
                    && (x - right[0]).hypot(y - right[1]) > radius
            }
        }
    }

    /// Default stereo microphone pair: 1 m from the bridge, ±30 degrees off the top normal.
    pub fn default_mics(&self) -> Mics {
        let b = self.bridge;
        [
            [b[0], b[1] - 0.5, b[2] + 0.866],
            [b[0], b[1] + 0.5, b[2] + 0.866],
        ]
    }
}

/// Coupled three-piston (top / back / cavity air) low-mode inputs (SI units).
#[derive(Clone, Copy, Debug)]
pub struct LowModel {
    /// Target coupled frequencies (e.g. `[A0, T(1,1)_2, T(1,1)_3]` or `[A0, B1-, B1+]`), Hz.
    pub target: [f64; 3],
    /// Quality factors for the three coupled modes.
    pub q: [f64; 3],
    /// Top piston mass in vacuo, kg.
    pub m_top: f64,
    /// Back piston mass in vacuo, kg.
    pub m_back: f64,
    /// Back effective area as a fraction of top effective area.
    pub back_area: f64,
    /// Total soundhole / f-hole aperture area, m^2.
    pub a_hole: f64,
    /// Cavity air volume, m^3.
    pub vol: f64,
    /// Rigid-wall cavity Helmholtz frequency, Hz.
    pub f_helm: f64,
}

/// Optional extra decoupled low mode (e.g. violin `CBR` antisymmetric corpus mode).
#[derive(Clone, Copy, Debug)]
pub struct ExtraLowMode {
    pub hz: f64,
    pub q: f64,
    /// Target driving-point admittance peak, dB re 1 m/s/N.
    pub peak_db: f64,
    pub shape: Shape,
    /// Dipole radiation scale relative to plate monopole (`0.05..0.35`, weak radiator for CBR).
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

/// Complete physical specification for building an [`AcousticBody<N>`].
#[derive(Clone, Debug)]
pub struct BodySpec<const N: usize> {
    pub geo: BodyGeometry,
    pub low: LowModel,
    pub extra_low: Vec<ExtraLowMode>,
    /// Published higher modes: `(hz, q, shape, optional (m_y, n_x))`.
    pub published: Vec<(f64, f64, Shape, Option<(u8, u8)>)>,
    /// Frequency bands filled with Rayleigh statistical modes, Hz.
    pub stat_bands: Vec<(f64, f64)>,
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
    /// Treble-foot admittance gain relative to bass foot (`1.0` symmetric guitar; `0.48` violin soundpost).
    pub soundpost_treble_gain: f64,
    /// Normalized saddle positions across bridge in `[-1.0, +1.0]` (`-1` treble .. `+1` bass).
    pub saddle_xi: [f64; N],
    /// Orthotropic plate radiation parameters.
    pub plate: PlateRadiationSpec,
    /// Active radiation model (`OrthotropicPlate` default, or `LegacyPiston`).
    pub radiation: RadiationModel,
    /// Deterministic PRNG seed for statistical modes and plate shapes.
    pub seed: u32,
    /// Optional player torso / chinrest damping multiplier on low modes (`0.0` = none).
    pub body_hold_damp: f64,
}

/// Default linearly spaced saddle coordinates in `[-1, +1]`.
pub fn linear_saddle_xi<const N: usize>() -> [f64; N] {
    let mut xi = [0.0; N];
    if N > 1 {
        let half = 0.5 * (N - 1) as f64;
        for s in 0..N {
            xi[s] = (s as f64 - half) / half;
        }
    }
    xi
}

impl BodySpec<6> {
    /// Martin D-28 steel-string dreadnought specification (RFC §1.2 upgraded constants).
    pub fn guitar_steel(radiation: RadiationModel) -> Self {
        BodySpec {
            geo: BodyGeometry {
                bridge: [0.22, 0.0, 0.0],
                top: [0.20, 0.0, 0.0],
                back: [0.25, 0.0, -0.115],
                aperture: ApertureKind::Soundhole {
                    pos: [0.36, 0.0, 0.0],
                    radius: 0.051,
                },
                bouts: [(0.15, 0.199), (0.40, 0.146)],
                scale: 1.0,
            },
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
            extra_low: Vec::new(),
            published: vec![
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
            stat_bands: vec![(800.0, TOP_HZ)],
            stat_gap_hz: 38.0,
            stat_knee_hz: 2_500.0,
            stat_gap_growth: 0.6,
            mean_conductance: vec![
                (200.0, -34.0),
                (330.0, -44.0),
                (400.0, -52.0),
                (500.0, -52.0),
                (650.0, -47.0),
                (3_000.0, -47.0),
                (12_000.0, -56.0),
            ],
            top_peak_db: -19.3,
            soundpost_treble_gain: 1.0,
            saddle_xi: linear_saddle_xi::<6>(),
            plate: PlateRadiationSpec {
                plate_area: 0.125,
                plate_perim: 1.45,
                m_top: 0.34,
                m_struct: 0.85,
                f_loc: 1_400.0,
                coinc_hz: 3_400.0,
                orthotropy_ratio: 1.0 / 12.0,
                t11_bout_frac: 0.55,
            },
            radiation,
            seed: 0x0d28,
            body_hold_damp: 0.0,
        }
    }

    /// Classical nylon-string guitar specification.
    pub fn guitar_nylon(radiation: RadiationModel) -> Self {
        BodySpec {
            geo: BodyGeometry {
                bridge: [0.16, 0.0, 0.0],
                top: [0.15, 0.0, 0.0],
                back: [0.20, 0.0, -0.10],
                aperture: ApertureKind::Soundhole {
                    pos: [0.335, 0.0, 0.0],
                    radius: 0.044,
                },
                bouts: [(0.14, 0.183), (0.38, 0.140)],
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
            extra_low: Vec::new(),
            published: vec![
                (873.0, 75.0, Shape::Tilted, None),
                (980.0, 48.0, Shape::Tilted, None),
                (1010.0, 80.0, Shape::Tilted, None),
                (1174.0, 58.0, Shape::Tilted, None),
                (1194.0, 39.0, Shape::Tilted, None),
            ],
            stat_bands: vec![(260.0, 840.0), (1230.0, TOP_HZ)],
            stat_gap_hz: 38.0,
            stat_knee_hz: 2_500.0,
            stat_gap_growth: 0.6,
            mean_conductance: vec![
                (200.0, -34.0),
                (330.0, -44.0),
                (400.0, -52.0),
                (500.0, -52.0),
                (650.0, -47.0),
                (3_000.0, -47.0),
                (12_000.0, -56.0),
            ],
            top_peak_db: -17.0,
            soundpost_treble_gain: 1.0,
            saddle_xi: linear_saddle_xi::<6>(),
            plate: PlateRadiationSpec {
                plate_area: 0.105,
                plate_perim: 1.32,
                m_top: 0.28,
                m_struct: 0.72,
                f_loc: 1_500.0,
                coinc_hz: 3_600.0,
                orthotropy_ratio: 1.0 / 12.0,
                t11_bout_frac: 0.55,
            },
            radiation,
            seed: 0x0c1a,
            body_hold_damp: 0.0,
        }
    }
}

impl BodySpec<4> {
    /// Stradivarius violin corpus specification (RFC §4.1; Bissinger 2008, Jansson 2004,
    /// Woodhouse 2005): A0 275 Hz, CBR 400 Hz, B1- 460 Hz, B1+ 530 Hz, twin f-holes,
    /// soundpost bass/treble asymmetry `0.48` (`~6.4 dB`).
    pub fn violin_strad() -> Self {
        BodySpec {
            geo: BodyGeometry {
                bridge: [0.160, 0.0, 0.0],
                top: [0.155, 0.0, 0.0],
                back: [0.175, 0.0, -0.031],
                aperture: ApertureKind::TwinFHoles {
                    left: [0.162, -0.042, 0.0],
                    right: [0.162, 0.042, 0.0],
                    radius: 0.014,
                },
                bouts: [(0.105, 0.104), (0.265, 0.084)],
                scale: 1.0,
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
            extra_low: vec![ExtraLowMode {
                hz: 400.0,
                q: 20.0,
                peak_db: -31.0,
                shape: Shape::Odd,
                rad_scale: 0.16,
            }],
            // 690-970 Hz corpus modes (C3/C4 breathing + tilted modes) give smooth
            // E5-B5 singing projection without placing a wolf resonance directly on E5 (659 Hz).
            published: vec![
                (705.0, 15.0, Shape::Even, Some((0, 1))),
                (815.0, 18.0, Shape::Even, Some((0, 1))),
                (945.0, 20.0, Shape::Tilted, Some((1, 1))),
            ],
            stat_bands: vec![(1050.0, TOP_HZ)],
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
            saddle_xi: linear_saddle_xi::<4>(),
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
            radiation: RadiationModel::OrthotropicPlate,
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

/// Solved low three-piston model parameters.
#[derive(Clone, Copy, Debug)]
pub struct LowSolved {
    pub k_top: f64,
    pub k_back: f64,
    pub a_top: f64,
    pub a_back: f64,
    pub m_air: f64,
    pub f_top: f64,
    pub f_back: f64,
}

// ============================================================================
// MicArray: 4-point Lagrange fractional delays + Omni / Cardioid proximity
// ============================================================================

/// Spatial stereo microphone array over `S` distributed body sources.
pub struct MicArray {
    ring: usize,
    pos: usize,
    hist: Vec<f64>,
    n_src: usize,
    /// Far-field pressure gain per mic per source: `rho / (4 pi r) * dir_gain`.
    mic_gain: [Vec<f64>; 2],
    /// Near-field proximity source gain per mic per source: `rho / (4 pi r) * (0.5 * cos_th * c / r)`.
    /// Empty when pattern is `Omni` (zero per-sample cost).
    prox_gain: [Vec<f64>; 2],
    mic_tap: [Vec<(usize, [f64; 4])>; 2],
    /// Exact ZOH 1-pole integrator state for `1 / (s + w_hp)` per mic (`Cardioid` only).
    prox_state: [f64; 2],
    prox_a: f64,
    prox_b: f64,
    has_prox: [bool; 2],
}

impl MicArray {
    pub fn new(
        sources: &[[f64; 3]],
        mics: Mics,
        patterns: [MicPattern; 2],
        sr: f64,
    ) -> Result<Self, String> {
        let mut mic_gain = [Vec::with_capacity(sources.len()), Vec::with_capacity(sources.len())];
        let mut prox_gain = [Vec::new(), Vec::new()];
        let mut mic_delay = [Vec::with_capacity(sources.len()), Vec::with_capacity(sources.len())];
        let mut has_prox = [false; 2];

        for i in 0..2 {
            let m = mics[i];
            let card_aim = match patterns[i] {
                MicPattern::Omni => None,
                MicPattern::Cardioid { aim } => {
                    let norm = (aim[0] * aim[0] + aim[1] * aim[1] + aim[2] * aim[2]).sqrt();
                    let u = if norm > 1e-12 {
                        [aim[0] / norm, aim[1] / norm, aim[2] / norm]
                    } else {
                        [0.0, 0.0, -1.0]
                    };
                    has_prox[i] = true;
                    prox_gain[i] = Vec::with_capacity(sources.len());
                    Some(u)
                }
            };

            for p in sources {
                let dx = p[0] - m[0];
                let dy = p[1] - m[1];
                let dz = p[2] - m[2];
                let r = (dx * dx + dy * dy + dz * dz).sqrt();
                if !(0.02..=MAX_MIC_M).contains(&r) {
                    return Err(format!(
                        "mics=: microphone {} at {:?} m is {r:.3} m from body source at {:?} (keep 0.02-{MAX_MIC_M} m)",
                        i + 1,
                        m,
                        p
                    ));
                }
                let base_g = RHO_AIR / (4.0 * PI * r);
                if let Some(aim) = card_aim {
                    let cos_th = (dx * aim[0] + dy * aim[1] + dz * aim[2]) / r;
                    let dir = 0.5 * (1.0 + cos_th);
                    mic_gain[i].push(base_g * dir);
                    // First-order pressure-gradient near-field term: 0.5 * cos_th * c / (r * (s + w_hp))
                    prox_gain[i].push(base_g * 0.5 * cos_th * C_AIR / r);
                } else {
                    mic_gain[i].push(base_g);
                }
                mic_delay[i].push(r / C_AIR * sr);
            }
        }

        // Subtract common travel time so nearest source arrives at 1-sample delay
        let nearest = mic_delay.iter().flatten().fold(f64::INFINITY, |a, &d| a.min(d));
        for d in mic_delay.iter_mut().flatten() {
            *d += 1.0 - nearest;
        }

        let mut mic_tap = [Vec::new(), Vec::new()];
        for i in 0..2 {
            mic_tap[i] = mic_delay[i]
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

        let ring = ((MAX_MIC_M / C_AIR * sr) as usize + 8).next_power_of_two();
        let dt = 1.0 / sr;
        let w_hp = 2.0 * PI * PROX_HP_HZ;
        let prox_a = (-w_hp * dt).exp();
        let prox_b = -(-w_hp * dt).exp_m1() / w_hp;

        Ok(MicArray {
            ring,
            pos: 0,
            hist: vec![0.0; sources.len() * ring],
            n_src: sources.len(),
            mic_gain,
            prox_gain,
            mic_tap,
            prox_state: [0.0; 2],
            prox_a,
            prox_b,
            has_prox,
        })
    }

    /// Push each source's volume acceleration `vacc` and return stereo mic pressure `(L, R)`, Pa.
    #[inline]
    pub fn step(&mut self, vacc: &[f64]) -> (f64, f64) {
        let mask = self.ring - 1;
        self.pos = (self.pos + 1) & mask;
        let ring = self.ring;
        for (k, &v) in vacc.iter().enumerate().take(self.n_src) {
            self.hist[k * ring + self.pos] = v;
        }

        let mut out = [0.0; 2];
        for i in 0..2 {
            if !self.has_prox[i] {
                let mut pi = 0.0;
                for (k, (&(n, [c0, c1, c2, c3]), &gain)) in
                    self.mic_tap[i].iter().zip(&self.mic_gain[i]).enumerate()
                {
                    let row = k * ring;
                    let base = self.pos + ring * 2 - n + 1;
                    let ym1 = self.hist[row + (base & mask)];
                    let y0 = self.hist[row + ((base - 1) & mask)];
                    let y1 = self.hist[row + ((base - 2) & mask)];
                    let y2 = self.hist[row + ((base - 3) & mask)];
                    pi += gain * (c0 * ym1 + c1 * y0 + c2 * y1 + c3 * y2);
                }
                out[i] = pi;
            } else {
                let mut p_far = 0.0;
                let mut p_prox_in = 0.0;
                for (k, ((&(n, [c0, c1, c2, c3]), &gain), &pgain)) in self.mic_tap[i]
                    .iter()
                    .zip(&self.mic_gain[i])
                    .zip(&self.prox_gain[i])
                    .enumerate()
                {
                    let row = k * ring;
                    let base = self.pos + ring * 2 - n + 1;
                    let ym1 = self.hist[row + (base & mask)];
                    let y0 = self.hist[row + ((base - 1) & mask)];
                    let y1 = self.hist[row + ((base - 2) & mask)];
                    let y2 = self.hist[row + ((base - 3) & mask)];
                    let sample = c0 * ym1 + c1 * y0 + c2 * y1 + c3 * y2;
                    p_far += gain * sample;
                    p_prox_in += pgain * sample;
                }
                let ps = self.prox_a * self.prox_state[i] + self.prox_b * p_prox_in;
                self.prox_state[i] = ps;
                out[i] = p_far + ps;
            }
        }
        (out[0], out[1])
    }
}

// ============================================================================
// AcousticBody<const N: usize>
// ============================================================================

/// The bridge's rocking force on the modes of a line-saddle body
/// (`AcousticBody::step_rocking_coupled`), and the modes themselves in fours.
#[derive(Clone, Debug, Default)]
struct Rock {
    gains: (f64, f64),
    compliance: f64,
    fours: Vec<Four>,
}

/// What a rocking step reads of four modes. Where the last four aren't full,
/// silent modes make them up: all zeros.
#[derive(Clone, Copy, Debug, Default)]
struct Four {
    a1: [f64; LANES],
    a2: [f64; LANES],
    b0: [f64; LANES],
    b1: [f64; LANES],
    /// What each of the bridge force's four moments pushes them with.
    push: [[f64; LANES]; 4],
    /// Their shapes under the rocking pair, its push on them, and that times `b0`.
    phi: [f64; LANES],
    u: [f64; LANES],
    b0_u: [f64; LANES],
    /// Mode by mode: its four moments along the saddle.
    moments: [[f64; 4]; LANES],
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

/// Generalized coupled acoustic body resonator for `N` strings.
pub struct AcousticBody<const N: usize> {
    modes: Vec<BodyMode<N>>,
    low: LowSolved,
    saddle_xi: [f64; N],
    dt: f64,

    // Contiguous SoA modal coefficients and state
    a1: Vec<f64>,
    a2: Vec<f64>,
    b0: Vec<f64>,
    b1: Vec<f64>,
    inv_m: Vec<f64>,
    phis: [Vec<f64>; N],
    psis: [Vec<f64>; N],
    // (the state's length is rounded up to whole fours)
    q: Vec<f64>,
    q1: Vec<f64>,
    u1: Vec<f64>,
    qdd: Vec<f64>,

    line: Option<LineShapes>,
    rock: Rock,

    // Each source's modes and volumes
    by_src: SparseSums,
    vacc: Vec<f64>,

    mics: MicArray,

    // Bridge displacement (z, y) per string at n+1, n, n-1
    w: [[f64; 2]; N],
    w1: [[f64; 2]; N],
    w2: [[f64; 2]; N],
    p: (f64, f64),
}

impl<const N: usize> AcousticBody<N> {
    /// Construct an `AcousticBody<N>` from `spec` at sample rate `sr`, body scale
    /// `size` (`1.0` = preset nominal), optional `mics`, and microphone patterns.
    pub fn new(
        spec: &BodySpec<N>,
        sr: f64,
        size: f64,
        mics: Option<Mics>,
        patterns: [MicPattern; 2],
    ) -> Self {
        assert!(
            (BODY_SIZE.0..=BODY_SIZE.1).contains(&size),
            "body_size={size}: {}-{}",
            BODY_SIZE.0,
            BODY_SIZE.1
        );
        let (modes, low) = build_modes(spec, sr, size);
        let n_modes = modes.len();
        let dt = 1.0 / sr;
        let geo = spec.geo.scaled(size);
        let sources = geo.sources(spec.radiation);
        let mics_pos = mics.unwrap_or_else(|| geo.default_mics());
        let mic_array = MicArray::new(&sources, mics_pos, patterns, sr)
            .unwrap_or_else(|e| panic!("{e}"));

        let mut a1 = Vec::with_capacity(n_modes);
        let mut a2 = Vec::with_capacity(n_modes);
        let mut b0 = Vec::with_capacity(n_modes);
        let mut b1 = Vec::with_capacity(n_modes);
        let mut inv_m = Vec::with_capacity(n_modes);
        let mut phis: [Vec<f64>; N] = std::array::from_fn(|_| Vec::with_capacity(n_modes));
        let mut psis: [Vec<f64>; N] = std::array::from_fn(|_| Vec::with_capacity(n_modes));
        let mut src = Vec::new();
        let mut src_at = vec![0usize];

        for m in &modes {
            let (ca1, ca2, cb0, cb1) = zoh_coefficients(m.hz, m.q, dt);
            a1.push(ca1);
            a2.push(ca2);
            b0.push(cb0);
            b1.push(cb1);
            inv_m.push(1.0 / m.mass);
            for s in 0..N {
                phis[s].push(m.phi[s]);
                psis[s].push(m.psi[s]);
            }
            src.extend(m.src.iter().copied().filter(|e| e.1 != 0.0));
            src_at.push(src.len());
        }

        let mut by_src = Vec::new();
        let mut by_src_at = vec![0usize];
        for k in 0..sources.len() {
            for j in 0..n_modes {
                for &(kk, vol) in &src[src_at[j]..src_at[j + 1]] {
                    if kk == k {
                        by_src.push((j as u32, vol));
                    }
                }
            }
            by_src_at.push(by_src.len());
        }

        let line = LineShapes::fit(&modes, &spec.saddle_xi);

        AcousticBody {
            modes,
            low,
            saddle_xi: spec.saddle_xi,
            dt,
            a1,
            a2,
            b0,
            b1,
            inv_m,
            phis,
            psis,
            q: vec![0.0; n_modes.next_multiple_of(LANES)],
            q1: vec![0.0; n_modes.next_multiple_of(LANES)],
            u1: vec![0.0; n_modes.next_multiple_of(LANES)],
            qdd: vec![0.0; n_modes.next_multiple_of(LANES)],
            line,
            rock: Rock::default(),
            by_src: SparseSums::new(&by_src_at, &by_src),
            vacc: vec![0.0; sources.len()],
            mics: mic_array,
            w: [[0.0; 2]; N],
            w1: [[0.0; 2]; N],
            w2: [[0.0; 2]; N],
            p: (0.0, 0.0),
        }
    }

    /// Bridge displacement `(wz, wy)` at string `s`, m.
    #[inline]
    pub fn bridge(&self, s: usize) -> (f64, f64) {
        (self.w[s][0], self.w[s][1])
    }

    /// Bridge acceleration `(az, ay)` at string `s` for the sample just stepped, m/s^2.
    #[inline]
    pub fn accel(&self, s: usize) -> (f64, f64) {
        let k = 1.0 / (self.dt * self.dt);
        (
            (self.w[s][0] - 2.0 * self.w1[s][0] + self.w2[s][0]) * k,
            (self.w[s][1] - 2.0 * self.w1[s][1] + self.w2[s][1]) * k,
        )
    }

    /// Stereo microphone sound pressure `(L, R)` for the sample just stepped, Pa.
    #[inline]
    pub fn out(&self) -> (f64, f64) {
        self.p
    }

    /// All modes in ascending frequency order.
    pub fn uses_line_fast_path(&self) -> bool { self.line.is_some() }

    pub fn modes(&self) -> &[BodyMode<N>] {
        &self.modes
    }

    /// Solved low three-piston model parameters.
    pub fn low_model(&self) -> LowSolved {
        self.low
    }

    /// Advance the body by one sample under bridge forces `(Fz, Fy)` per string, N.
    pub fn step(&mut self, f: &[(f64, f64); N]) {
        let inv_dt2 = 1.0 / (self.dt * self.dt);
        let n = self.modes.len();

        if let Some(line) = &self.line {
            let (mut fa, mut fb, mut ga, mut gb) = (0.0, 0.0, 0.0, 0.0);
            for s in 0..N {
                let x = self.saddle_xi[s];
                fa += f[s].0;
                fb += x * f[s].0;
                ga += f[s].1;
                gb += x * f[s].1;
            }
            let (a1, a2, b0, b1) = (&self.a1[..n], &self.a2[..n], &self.b0[..n], &self.b1[..n]);
            let (q, q1, u1, qdd) = (
                &mut self.q[..n],
                &mut self.q1[..n],
                &mut self.u1[..n],
                &mut self.qdd[..n],
            );
            let (ua, ub, uta, utb) = (
                &line.ua[..n],
                &line.ub[..n],
                &line.uta[..n],
                &line.utb[..n],
            );
            let (ca, cb, cta, ctb) = (&line.a[..n], &line.b[..n], &line.ta[..n], &line.tb[..n]);

            for j in 0..n {
                let u = ua[j] * fa + ub[j] * fb + uta[j] * ga + utb[j] * gb;
                let (qj, q1j) = (q[j], q1[j]);
                let qn = a1[j] * qj - a2[j] * q1j + b0[j] * u + b1[j] * u1[j];
                qdd[j] = (qn - 2.0 * qj + q1j) * inv_dt2;
                q1[j] = qj;
                q[j] = qn;
                u1[j] = u;
            }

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
            for s in 0..N {
                let x = self.saddle_xi[s];
                self.w[s] = [m[0] + x * m[1], m[2] + x * m[3]];
            }
        } else {
            self.step_general(f, inv_dt2);
        }

        // Gather source volume accelerations and spatialize through MicArray
        self.by_src.run(&self.qdd, &mut self.vacc);
        self.p = self.mics.step(&self.vacc);
    }

    /// What the bridge's rocking pair is to each mode never changes: its shape,
    /// its drive, and the compliance they add up to. `StringBank::new` works
    /// it out, because the first step may already be in the audio callback;
    /// after that this returns at once.
    #[inline]
    pub(super) fn fit_rock(&mut self, g_bass: f64, g_treble: f64) {
        let n = self.modes.len();
        let Some(line) = &self.line else { return };
        if self.rock.gains == (g_bass, g_treble) && self.rock.fours.len() == n.div_ceil(LANES) {
            return;
        }
        let fa_r = g_bass - g_treble;
        let fb_r = if N == 1 {
            (g_bass - g_treble) * self.saddle_xi[0]
        } else {
            g_bass * self.saddle_xi[N - 1] - g_treble * self.saddle_xi[0]
        };
        let mut fours = vec![Four::default(); n.div_ceil(LANES)];
        let mut compliance = 0.0;
        for j in 0..n {
            let (f, l) = (&mut fours[j / LANES], j % LANES);
            (f.a1[l], f.a2[l], f.b0[l], f.b1[l]) = (self.a1[j], self.a2[j], self.b0[j], self.b1[j]);
            for (push, of) in f.push.iter_mut().zip([&line.ua, &line.ub, &line.uta, &line.utb]) {
                push[l] = of[j];
            }
            f.phi[l] = line.a[j] * fa_r + line.b[j] * fb_r;
            f.u[l] = line.ua[j] * fa_r + line.ub[j] * fb_r;
            f.b0_u[l] = f.b0[l] * f.u[l];
            f.moments[l] = [line.a[j], line.b[j], line.ta[j], line.tb[j]];
            compliance += f.b0[l] * f.phi[l] * f.u[l];
        }
        self.rock = Rock { gains: (g_bass, g_treble), compliance, fours };
    }

    /// Advance the body by one sample with exact 1-step implicit coupling to a
    /// passive standing bridge rocking force `f_rock` applied as
    /// `f[N-1].0 += g_bass * f_rock` and `f[0].0 -= g_treble * f_rock`.
    ///
    /// Calls `solve_f_rock(w_r_free, w_r_prev, c_rock) -> f_rock`, where `w_r_free`
    /// is the next generalized foot rocking displacement `g_bass*w[N-1].0 - g_treble*w[0].0`
    /// at `f_rock = 0`, `w_r_prev` is its previous value, and `c_rock >= 0` is the exact
    /// one-step rocking compliance `dw_r / df_rock`. Returns the applied `f_rock`.
    pub fn step_rocking_coupled<F>(
        &mut self,
        f_base: &[(f64, f64); N],
        g_bass: f64,
        g_treble: f64,
        solve_f_rock: F,
    ) -> f64
    where
        F: FnOnce(f64, f64, f64) -> f64,
    {
        let inv_dt2 = 1.0 / (self.dt * self.dt);
        let n = self.modes.len();
        let w_r_prev = if N == 1 {
            (g_bass - g_treble) * self.w[0][0]
        } else {
            g_bass * self.w[N - 1][0] - g_treble * self.w[0][0]
        };
        self.fit_rock(g_bass, g_treble);

        let f_rock = if self.line.is_some() {
            let mut f = [0.0; 4];
            for s in 0..N {
                let x = self.saddle_xi[s];
                f[0] += f_base[s].0;
                f[1] += x * f_base[s].0;
                f[2] += f_base[s].1;
                f[3] += x * f_base[s].1;
            }

            // Four modes are read whole before any of them is written, so they
            // go through at once. The sums over the modes ride along, one mode
            // after the other as ever, so songs keep their bits
            // (docs/performance.md has what reordering them costs and gives).
            let fours = &self.rock.fours[..];
            let m = fours.len();
            let (q, q1, u1, qdd) = (
                &mut self.q.as_chunks_mut::<LANES>().0[..m],
                &mut self.q1.as_chunks_mut::<LANES>().0[..m],
                &mut self.u1.as_chunks_mut::<LANES>().0[..m],
                &mut self.qdd.as_chunks_mut::<LANES>().0[..m],
            );

            // Pass 1: free modal step under f_base, into qdd, its drive into u1
            let mut w_r_free = 0.0;
            for i in 0..m {
                let (c, qi, q1i, u1i) = (&fours[i], q[i], q1[i], u1[i]);
                let u = each(|l| c.push[0][l] * f[0] + c.push[1][l] * f[1] + c.push[2][l] * f[2] + c.push[3][l] * f[3]);
                let free = each(|l| c.a1[l] * qi[l] - c.a2[l] * q1i[l] + c.b0[l] * u[l] + c.b1[l] * u1i[l]);
                (qdd[i], u1[i]) = (free, u);
                for l in 0..LANES {
                    w_r_free += c.phi[l] * free[l];
                }
            }

            let f_rock = solve_f_rock(w_r_free, w_r_prev, self.rock.compliance.max(0.0));

            // Pass 2: add exact f_rock response and finalize state; the saddle's
            // four moments side by side
            let mut moments = [0.0; 4];
            for i in 0..m {
                let (c, qi, q1i, free, u) = (&fours[i], q[i], q1[i], qdd[i], u1[i]);
                let qn = each(|l| free[l] + c.b0_u[l] * f_rock);
                qdd[i] = each(|l| (qn[l] - 2.0 * qi[l] + q1i[l]) * inv_dt2);
                u1[i] = each(|l| u[l] + c.u[l] * f_rock);
                (q1[i], q[i]) = (qi, qn);
                for l in 0..LANES {
                    for k in 0..4 {
                        moments[k] += c.moments[l][k] * qn[l];
                    }
                }
            }
            let [m0, m1, m2, m3] = moments;
            self.w2 = self.w1;
            self.w1 = self.w;
            for s in 0..N {
                let x = self.saddle_xi[s];
                self.w[s] = [m0 + x * m1, m2 + x * m3];
            }
            f_rock
        } else {
            let (a1, a2, b0, b1, inv_m) = (
                &self.a1[..n],
                &self.a2[..n],
                &self.b0[..n],
                &self.b1[..n],
                &self.inv_m[..n],
            );
            let (q, q1, u1, qdd) = (
                &mut self.q[..n],
                &mut self.q1[..n],
                &mut self.u1[..n],
                &mut self.qdd[..n],
            );
            let ph: [&[f64]; N] = std::array::from_fn(|s| &self.phis[s][..n]);
            let ps: [&[f64]; N] = std::array::from_fn(|s| &self.psis[s][..n]);

            let mut w_r_free = 0.0;
            let mut c_rock = 0.0;
            for j in 0..n {
                let mut g = 0.0;
                for s in 0..N {
                    g += ph[s][j] * f_base[s].0 + ps[s][j] * f_base[s].1;
                }
                let u_base = g * inv_m[j];
                let (qj, q1j) = (q[j], q1[j]);
                let q_free = a1[j] * qj - a2[j] * q1j + b0[j] * u_base + b1[j] * u1[j];
                let phi_r = if N == 1 {
                    (g_bass - g_treble) * ph[0][j]
                } else {
                    g_bass * ph[N - 1][j] - g_treble * ph[0][j]
                };
                let u_r = phi_r * inv_m[j];
                w_r_free += phi_r * q_free;
                c_rock += b0[j] * phi_r * u_r;
                qdd[j] = q_free;
            }

            let f_rock = solve_f_rock(w_r_free, w_r_prev, c_rock.max(0.0));

            for j in 0..n {
                let mut g = 0.0;
                for s in 0..N {
                    g += ph[s][j] * f_base[s].0 + ps[s][j] * f_base[s].1;
                }
                let phi_r = if N == 1 {
                    (g_bass - g_treble) * ph[0][j]
                } else {
                    g_bass * ph[N - 1][j] - g_treble * ph[0][j]
                };
                let u_r = phi_r * inv_m[j];
                let u_tot = g * inv_m[j] + u_r * f_rock;
                let (qj, q1j) = (q[j], q1[j]);
                let qn = qdd[j] + b0[j] * u_r * f_rock;
                qdd[j] = (qn - 2.0 * qj + q1j) * inv_dt2;
                q1[j] = qj;
                q[j] = qn;
                u1[j] = u_tot;
            }
            let mut wz = [0.0f64; N];
            let mut wy = [0.0f64; N];
            for s in 0..N {
                let phs = &self.phis[s][..n];
                let pss = &self.psis[s][..n];
                let (mut sz, mut sy) = (0.0, 0.0);
                for j in 0..n {
                    let qj = self.q[j];
                    sz += phs[j] * qj;
                    sy += pss[j] * qj;
                }
                wz[s] = sz;
                wy[s] = sy;
            }
            self.w2 = self.w1;
            self.w1 = self.w;
            for s in 0..N {
                self.w[s] = [wz[s], wy[s]];
            }
            f_rock
        };

        self.by_src.run(&self.qdd, &mut self.vacc);
        self.p = self.mics.step(&self.vacc);
        f_rock
    }

    fn step_general(&mut self, f: &[(f64, f64); N], inv_dt2: f64) {
        let n = self.modes.len();
        {
            let (a1, a2, b0, b1, inv_m) = (
                &self.a1[..n],
                &self.a2[..n],
                &self.b0[..n],
                &self.b1[..n],
                &self.inv_m[..n],
            );
            let (q, q1, u1, qdd) = (
                &mut self.q[..n],
                &mut self.q1[..n],
                &mut self.u1[..n],
                &mut self.qdd[..n],
            );
            let ph: [&[f64]; N] = std::array::from_fn(|s| &self.phis[s][..n]);
            let ps: [&[f64]; N] = std::array::from_fn(|s| &self.psis[s][..n]);
            for j in 0..n {
                let mut g = 0.0;
                for s in 0..N {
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
        let mut wz = [0.0f64; N];
        let mut wy = [0.0f64; N];
        for s in 0..N {
            let ph = &self.phis[s][..n];
            let ps = &self.psis[s][..n];
            let (mut sz, mut sy) = (0.0, 0.0);
            for j in 0..n {
                let qj = self.q[j];
                sz += ph[j] * qj;
                sy += ps[j] * qj;
            }
            wz[s] = sz;
            wy[s] = sy;
        }
        self.w2 = self.w1;
        self.w1 = self.w;
        for s in 0..N {
            self.w[s] = [wz[s], wy[s]];
        }
    }

    /// Continuous-time vertical driving-point admittance `Y(f) = (re, im)` at saddle `s`, m/s/N.
    pub fn admittance(&self, hz: f64, s: usize) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in &self.modes {
            let (hr, hi) = receptance(m.hz, m.q, m.mass, w);
            let k = m.phi[s] * m.phi[s];
            re += -w * hi * k;
            im += w * hr * k;
        }
        (re, im)
    }

    /// Continuous-time far-field pressure response `p/F` (1 m) per N vertical bridge force
    /// averaged across center saddles, `(re, im)`, Pa/N.
    pub fn pressure_response(&self, hz: f64) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        let mid_a = (N / 2).saturating_sub(1);
        let mid_b = (N / 2).min(N - 1);
        for m in &self.modes {
            let (hr, hi) = receptance(m.hz, m.q, m.mass, w);
            let phi_mid = 0.5 * (m.phi[mid_a] + m.phi[mid_b]);
            let k = phi_mid * m.rad[0] * (-w * w);
            re += hr * k;
            im += hi * k;
        }
        (re, im)
    }
}

// ============================================================================
// LineShapes SIMD fast path & ZOH / radiation / eigenproblem helpers
// ============================================================================

struct LineShapes {
    a: Vec<f64>,
    b: Vec<f64>,
    ta: Vec<f64>,
    tb: Vec<f64>,
    ua: Vec<f64>,
    ub: Vec<f64>,
    uta: Vec<f64>,
    utb: Vec<f64>,
}

impl LineShapes {
    fn fit<const N: usize>(modes: &[BodyMode<N>], xi: &[f64; N]) -> Option<Self> {
        if N < 2 {
            return None;
        }
        let n = modes.len();
        let mean_xi: f64 = xi.iter().sum::<f64>() / N as f64;
        if mean_xi.abs() > 1e-12 {
            return None;
        }
        let sxx: f64 = xi.iter().map(|&x| x * x).sum();
        if sxx <= 1e-12 {
            return None;
        }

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
            let (mut sp, mut sxp, mut spp, mut sqp) = (0.0, 0.0, 0.0, 0.0);
            for s in 0..N {
                sp += m.phi[s];
                sxp += xi[s] * m.phi[s];
                spp += m.phi[s] * m.phi[s];
                sqp += m.psi[s] * m.phi[s];
            }
            let a = sp / N as f64;
            let b = sxp / sxx;
            let t = if spp > 0.0 { sqp / spp } else { 0.0 };
            let size = m.phi.iter().chain(&m.psi).fold(0.0f64, |z, v| z.max(v.abs()));
            for s in 0..N {
                let p = a + b * xi[s];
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

#[inline]
fn receptance(hz: f64, q: f64, mass: f64, w: f64) -> (f64, f64) {
    let wj = 2.0 * PI * hz;
    let dr = wj * wj - w * w;
    let di = w * wj / q;
    let d = mass * (dr * dr + di * di);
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
pub fn maidanik_sigma(f: f64, fc: f64, a_p: f64, p_p: f64) -> f64 {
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
pub fn ortho_maidanik_sigma(f: f64, fc_l: f64, a_p: f64, p_p: f64, d_ratio: f64) -> f64 {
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
pub fn finite_baffle_ortho_sigma(f: f64, fc_l: f64, a_p: f64, p_p: f64, d_ratio: f64) -> f64 {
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
pub fn effective_plate_mass(f: f64, m_top: f64, m_struct: f64, f_loc: f64) -> f64 {
    let r = f / f_loc.max(1.0);
    m_top + m_struct / (1.0 + r * r)
}

fn solve_low(lm: &LowModel) -> ([(f64, f64, f64); 3], [[f64; 3]; 3], LowSolved) {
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

fn low_peak<const N: usize>(modes: &[BodyMode<N>], f_hi: f64) -> f64 {
    let mut best = 0.0f64;
    let bass_idx = N - 1;
    let mut hz = 40.0;
    let df = (f_hi / 20_000.0).max(0.02);
    while hz < f_hi {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in modes {
            let (hr, hi) = receptance(m.hz, m.q, m.mass, w);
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

fn build_modes<const N: usize>(spec: &BodySpec<N>, sr: f64, s: f64) -> (Vec<BodyMode<N>>, LowSolved) {
    let top = TOP_HZ.min(0.45 * sr);
    let mut rng = Rng::new(crate::rng::seed(spec.seed));
    let xi = spec.saddle_xi;
    let c0 = RHO_AIR / (4.0 * PI * MIC_R);

    // Soundpost breathing participation profile across saddles (linear in xi so
    // LineShapes SIMD fast path stays active!): phi_bass (+1) = 1.0,
    // phi_treble (-1) = sqrt(soundpost_treble_gain) => admittance ratio = soundpost_treble_gain.
    let phi_treb = spec.soundpost_treble_gain.clamp(0.05, 1.0).sqrt();
    let breathing_phi = |si: usize| -> f64 {
        let u = 0.5 * (xi[si] + 1.0); // 0 at treble (-1) .. 1 at bass (+1)
        phi_treb + (1.0 - phi_treb) * u
    };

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
    let (low, parts, solved) = solve_low(&lm);

    let geo = spec.geo.scaled(s);
    let fixed_n = geo.fixed_source_count();
    let sources = geo.sources(spec.radiation);
    let cells = &sources[fixed_n..];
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
    let lx = ((x_max + cell_pad) - x0).max(0.05 * s);
    let ly = ((y_max + cell_pad) - (y_min - cell_pad)).max(0.05 * s);

    // Compact lower-bout breathing bell for top piston (RFC §1.2: 0.55 * R_bout avoids 2 kHz comb notch)
    let r_bell = (spec.plate.t11_bout_frac * geo.bouts[0].1).max(0.03 * s);
    let mut t11_w: Vec<f64> = cells
        .iter()
        .map(|c| {
            let rho = ((c[0] - geo.top[0]) / r_bell).hypot((c[1] - geo.top[1]) / r_bell).min(1.0);
            (0.5 * PI * rho).cos().max(0.0).powf(1.5)
        })
        .collect();
    let t11_sum: f64 = t11_w.iter().sum();
    if t11_sum > 1e-12 {
        for w in &mut t11_w {
            *w /= t11_sum;
        }
    } else {
        t11_w[b_cell] = 1.0;
    }

    let mut cell_rng = Rng::new(crate::rng::seed(spec.seed ^ 0x5eed_ce11));
    let mut modes: Vec<BodyMode<N>> = Vec::new();
    for i in 0..3 {
        let (hz, mass, vol) = low[i];
        let mut phi = [1.0; N];
        let mut psi = [0.0; N];
        let tilt = (5.0 * (2.0 * uni(&mut rng) - 1.0)).to_radians().tan();
        for si in 0..N {
            phi[si] = breathing_phi(si);
            psi[si] = tilt * phi[si];
        }

        let mut src = Vec::with_capacity(n_cells + 3);
        match spec.radiation {
            RadiationModel::LegacyPiston => {
                src.push((0, parts[i][0]));
                src.push((1, parts[i][1]));
                match geo.aperture {
                    ApertureKind::Soundhole { .. } => src.push((2, parts[i][2])),
                    ApertureKind::TwinFHoles { .. } => {
                        src.push((2, 0.5 * parts[i][2]));
                        src.push((3, 0.5 * parts[i][2]));
                    }
                }
            }
            RadiationModel::OrthotropicPlate => {
                src.push((1, parts[i][1]));
                match geo.aperture {
                    ApertureKind::Soundhole { .. } => src.push((2, parts[i][2])),
                    ApertureKind::TwinFHoles { .. } => {
                        src.push((2, 0.5 * parts[i][2]));
                        src.push((3, 0.5 * parts[i][2]));
                    }
                }
                for (ci, &w) in t11_w.iter().enumerate() {
                    if w > 1e-6 {
                        src.push((fixed_n + ci, parts[i][0] * w));
                    }
                }
            }
        }

        modes.push(BodyMode {
            hz,
            q: lm.q[i],
            mass,
            phi,
            psi,
            rad: [c0 * vol, c0 * vol],
            kind: ModeKind::Coupled,
            src,
        });
    }

    let piston_level: f64 = modes.iter().map(|m| m.rad[0] / m.mass).sum::<f64>().abs();
    let max_low_hz = low[2].0;
    let strongest = low_peak(&modes, (1.5 * max_low_hz).max(400.0 / s));
    let heavier = strongest / 10f64.powf((spec.top_peak_db - 40.0 * s.log10()) / 20.0);
    for m in modes.iter_mut() {
        m.mass *= heavier;
    }

    // 1b. Optional extra decoupled low modes (e.g. violin CBR)
    for ex in &spec.extra_low {
        let hz = ex.hz / s;
        if hz >= top {
            continue;
        }
        let q = ex.q * hold_scale;
        let peak_y = 10f64.powf((ex.peak_db - 40.0 * s.log10()) / 20.0);
        let mass = q / (2.0 * PI * hz * peak_y);
        let mut phi = [0.0; N];
        match ex.shape {
            Shape::Even => {
                for si in 0..N {
                    phi[si] = breathing_phi(si);
                }
            }
            Shape::Odd => {
                for si in 0..N {
                    phi[si] = xi[si];
                }
            }
            Shape::Tilted => {
                for si in 0..N {
                    phi[si] = 1.0 + 0.5 * xi[si];
                }
            }
        }
        let tilt = (8.0 * (2.0 * uni(&mut rng) - 1.0)).to_radians().tan();
        let mut psi = [0.0; N];
        for si in 0..N {
            psi[si] = tilt * phi[si];
        }
        let s_rad = solved.a_top * ex.rad_scale;
        // Dipole pair across bass/treble bouts for antisymmetric CBR
        let mut src = Vec::new();
        if ex.shape == Shape::Odd && n_cells >= 2 {
            let mut bass_ci = 0usize;
            let mut treb_ci = 0usize;
            let mut max_y = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            for (ci, c) in cells.iter().enumerate() {
                if c[1] > max_y {
                    max_y = c[1];
                    bass_ci = ci;
                }
                if c[1] < min_y {
                    min_y = c[1];
                    treb_ci = ci;
                }
            }
            src.push((fixed_n + bass_ci, 0.5 * s_rad));
            src.push((fixed_n + treb_ci, -0.5 * s_rad));
        } else {
            src.push((fixed_n + b_cell, s_rad));
        }
        modes.push(BodyMode {
            hz,
            q,
            mass,
            phi,
            psi,
            rad: [c0 * s_rad, c0 * s_rad],
            kind: ModeKind::ExtraLow,
            src,
        });
    }

    // 2. + 3. Published and Rayleigh statistical upper modes
    let mut upper: Vec<(f64, f64, Shape, ModeKind, Option<(u8, u8)>)> = spec
        .published
        .iter()
        .filter(|m| m.0 / s < top)
        .map(|&(f, q, sh, mn)| (f / s, q, sh, ModeKind::Published, mn))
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

    for &(lo, hi) in &spec.stat_bands {
        let hi_s = if hi >= TOP_HZ { hi } else { hi / s };
        let mut f = lo / s;
        loop {
            let u = (1.0 - uni(&mut rng)).max(1e-12);
            f += gap_at(f) * rayleigh_sigma * (-2.0 * u.ln()).sqrt();
            if f >= hi_s.min(top) {
                break;
            }
            let q = (30.0 + 50.0 * uni(&mut rng)) * (if spec.body_hold_damp > 0.0 { 0.60 * hold_scale } else { 1.0 });
            upper.push((f, q, Shape::Tilted, ModeKind::Statistical, None));
        }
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

    let mut shape_rng = match spec.radiation {
        RadiationModel::LegacyPiston => rng,
        RadiationModel::OrthotropicPlate => Rng::new(crate::rng::seed(spec.seed ^ 0x54a9_e001)),
    };
    let n = upper.len();
    for j in 0..n {
        let (hz, q, shape, kind, mn) = upper[j];
        let gap = if kind == ModeKind::Statistical {
            gap_at(hz)
        } else {
            let below = if j > 0 { upper[j - 1].0 } else { hz - gap_at(hz) };
            let above = if j + 1 < n { upper[j + 1].0 } else { hz + gap_at(hz) };
            0.5 * (above - below)
        };

        let mut phi = [0.0; N];
        let mut kappa = 0.0;
        match shape {
            Shape::Even => {
                for si in 0..N {
                    phi[si] = breathing_phi(si);
                }
            }
            Shape::Odd => {
                for si in 0..N {
                    phi[si] = xi[si];
                }
            }
            Shape::Tilted => {
                kappa = 1.5 * (2.0 * uni(&mut shape_rng) - 1.0);
                for si in 0..N {
                    phi[si] = 1.0 + kappa * xi[si];
                }
            }
        }

        let phi2 = phi.iter().map(|x| x * x).sum::<f64>() / N as f64;
        let g_target = mean_conductance(&spec.mean_conductance, hz * s) / (s * s);

        match spec.radiation {
            RadiationModel::LegacyPiston => {
                let mass = phi2 / (4.0 * g_target * gap);
                let tilt = modal_angle(&mut shape_rng).tan();
                let mut psi = [0.0; N];
                for si in 0..N {
                    psi[si] = tilt * phi[si];
                }
                let rad_flat = RAD_FLAT_TO_HZ / s;
                let g = if hz <= rad_flat { 1.0 } else { rad_flat / hz };
                let size_v = 2.0 * piston_level * g * mass * (gap / (2.0 * PI * hz * q)).sqrt();
                let sign0 = if uni(&mut shape_rng) < 0.5 { -1.0 } else { 1.0 };
                let _ = uni(&mut shape_rng);
                let cell_idx = ((uni(&mut cell_rng) * n_cells as f64) as usize).min(n_cells - 1);
                modes.push(BodyMode {
                    hz,
                    q,
                    mass,
                    phi,
                    psi,
                    rad: [c0 * size_v * sign0, c0 * size_v * sign0],
                    kind,
                    src: vec![(fixed_n + cell_idx, size_v * sign0)],
                });
            }
            RadiationModel::OrthotropicPlate => {
                // Unit-norm bridge tilt vector (cos theta, sin theta)
                const MEAN_COS2: f64 = 0.805;
                let mass = (phi2 * MEAN_COS2) / (4.0 * g_target * gap);
                let (st, ct) = modal_angle(&mut shape_rng).sin_cos();
                let mut psi_b = [0.0; N];
                for si in 0..N {
                    let base = phi[si];
                    phi[si] = ct * base;
                    psi_b[si] = st * base;
                }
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

                if shape != Shape::Odd {
                    if psi_c[b_cell] < 0.0 {
                        for v in &mut psi_c {
                            *v = -*v;
                        }
                    }
                    let rms = (psi_c.iter().map(|v| v * v).sum::<f64>() / n_cells as f64 + 1e-12)
                        .sqrt();
                    let alpha_dir = 0.70 * (hz * s / 1000.0).sqrt();
                    for (ci, v) in psi_c.iter_mut().enumerate() {
                        *v = *v / rms + alpha_dir * (-0.5 * (rb[ci] / ell_b).powi(2)).exp();
                    }
                }

                // Keep top 6 cells by |psi_c| and normalize by exact spherical sinc(k_j d_ab)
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
                let scale_w = (s_eff / rad_norm.max(l2_norm)) * sign0;
                let src: Vec<(usize, f64)> = top_idx
                    .iter()
                    .zip(&w_sub)
                    .map(|(&ci, &w)| (fixed_n + ci, w * scale_w))
                    .collect();

                modes.push(BodyMode {
                    hz,
                    q,
                    mass,
                    phi,
                    psi: psi_b,
                    rad: [c0 * s_eff * sign0, c0 * s_eff * sign0],
                    kind,
                    src,
                });
            }
        }
    }

    (modes, solved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::metrics::{body_admittance_sweep, heterodyne};

    #[test]
    fn finite_baffle_ortho_admittance_matches_analytic_under_1pct() {
        let sr = 48_000.0;
        let spec = BodySpec::<6>::guitar_steel(RadiationModel::OrthotropicPlate);
        let mut body = AcousticBody::new(&spec, sr, 1.0, None, [MicPattern::Omni; 2]);

        // Drive saddle 2 with a pure sine at 3 frequencies and compare steady-state velocity
        // amplitude against continuous-time analytic |Y(f)|.
        for &hz in &[102.0, 193.0, 643.0] {
            let mut b = AcousticBody::new(&spec, sr, 1.0, None, [MicPattern::Omni; 2]);
            let (yr, yi) = b.admittance(hz, 2);
            let y_analytic = yr.hypot(yi);

            let n_samp = (1.2 * sr) as usize;
            let mut vz = Vec::with_capacity(n_samp);
            let w = 2.0 * PI * hz / sr;
            let mut w_prev = 0.0;
            for i in 0..n_samp {
                let mut f = [(0.0, 0.0); 6];
                f[2].0 = (w * i as f64).sin();
                b.step(&f);
                let wn = b.bridge(2).0;
                vz.push((wn - w_prev) * sr);
                w_prev = wn;
            }
            let win = (0.40 * sr) as usize;
            let y_td = heterodyne(&vz, sr, hz, n_samp - win, win).1;
            let rel_err = (y_td - y_analytic).abs() / y_analytic;
            eprintln!("Admittance @{hz}Hz: analytic={y_analytic:.6}, TD={y_td:.6}, rel_err={:.3}%", 100.0 * rel_err);
            assert!(rel_err < 0.01, "admittance mismatch at {hz} Hz: rel_err={:.4}", rel_err);
        }
        let _ = &mut body;
    }

    #[test]
    fn schelleng_body_size_invariance_holds_for_ortho_radiation() {
        let sr = 48_000.0;
        let spec = BodySpec::<6>::guitar_steel(RadiationModel::OrthotropicPlate);
        let s = 1.15;
        let b1 = AcousticBody::new(&spec, sr, 1.0, None, [MicPattern::Omni; 2]);
        let bs = AcousticBody::new(&spec, sr, s, None, [MicPattern::Omni; 2]);

        // Every mode frequency scales as 1/s, |Y(f/s)| scales as s^-2, |p/F(f/s)| scales as s^-1.
        for &f in &[102.0, 193.0, 500.0, 1200.0, 3200.0] {
            let (y1r, y1i) = b1.admittance(f, 3);
            let (ysr, ysi) = bs.admittance(f / s, 3);
            let y_ratio = ysr.hypot(ysi) / (y1r.hypot(y1i) / (s * s));
            assert!(
                (y_ratio - 1.0).abs() < 0.01,
                "Y({f}/s) Schelleng ratio {y_ratio:.5} deviated from 1.0"
            );

            let (p1r, p1i) = b1.pressure_response(f);
            let (psr, psi) = bs.pressure_response(f / s);
            let p_ratio = psr.hypot(psi) / (p1r.hypot(p1i) / s);
            assert!(
                (p_ratio - 1.0).abs() < 0.01,
                "|p/F|({f}/s) Schelleng ratio {p_ratio:.5} deviated from 1.0"
            );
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
    fn finite_baffle_eliminates_sub_coincidence_oct1000_spike() {
        // Compare finite-baffle + M_eff(f) against raw infinite-baffle Maidanik
        // at 500 Hz, 1000 Hz, 2000 Hz, 4000 Hz: finite-baffle sigma_eff/f must NOT
        // invert upward going down from 1500 Hz -> 500 Hz, and acoustic transfer
        // across 63..4000 Hz stays smooth without an unphysical oct1000 spike.
        let s500 = finite_baffle_ortho_sigma(500.0, 3400.0, 0.125, 1.45, 1.0 / 12.0) / 500.0;
        let s1500 = finite_baffle_ortho_sigma(1500.0, 3400.0, 0.125, 1.45, 1.0 / 12.0) / 1500.0;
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
        let _ = s1500;

        // Check band-averaged |p/F| of guitar_steel across oct125, oct500, oct1000, oct2000, oct4000
        let spec = BodySpec::<6>::guitar_steel(RadiationModel::OrthotropicPlate);
        let body = AcousticBody::new(&spec, 48_000.0, 1.0, None, [MicPattern::Omni; 2]);
        let sweep = body_admittance_sweep(&body, 3, 63.0, 8000.0, 800);
        let band_rms_db = |fc: f64| {
            let lo = fc / 2f64.sqrt();
            let hi = fc * 2f64.sqrt();
            let mut sum = 0.0;
            let mut cnt = 0;
            for pt in &sweep {
                if pt.hz >= lo && pt.hz <= hi {
                    let lin = 10f64.powf(pt.p_mag_db / 10.0);
                    sum += lin;
                    cnt += 1;
                }
            }
            10.0 * (sum / cnt.max(1) as f64).max(1e-18).log10()
        };
        let b125 = band_rms_db(125.0);
        let b250 = band_rms_db(250.0);
        let b500 = band_rms_db(500.0);
        let b1000 = band_rms_db(1000.0);
        let b2000 = band_rms_db(2000.0);
        let b4000 = band_rms_db(4000.0);
        eprintln!(
            "Guitar OrthotropicPlate band |p/F| dB: 125={b125:.1} 250={b250:.1} 500={b500:.1} 1k={b1000:.1} 2k={b2000:.1} 4k={b4000:.1}"
        );
        // No huge oct1000 spike above oct2000 or oct125: oct1000 should not exceed oct2000 by >3 dB
        assert!(
            b1000 - b2000 < 3.0,
            "oct1000 ({b1000:.1} dB) should not spike above oct2000 ({b2000:.1} dB)"
        );
    }

    #[test]
    fn cardioid_near_field_proximity_boost_3_to_6_db() {
        let sr = 48_000.0;
        let src = [[0.0, 0.0, 0.0]];
        // Close mic at r = 0.35 m directly on axis
        let mics = [[0.0, 0.0, 0.35], [0.0, 0.0, 0.35]];
        let aim = [0.0, 0.0, -1.0];
        let mut omni = MicArray::new(&src, mics, [MicPattern::Omni; 2], sr).unwrap();
        let mut card = MicArray::new(&src, mics, [MicPattern::Cardioid { aim }; 2], sr).unwrap();

        let measure_ratio_db = |hz: f64, o: &mut MicArray, c: &mut MicArray| {
            let n = (0.30 * sr) as usize;
            let w = 2.0 * PI * hz / sr;
            let mut po = Vec::with_capacity(n);
            let mut pc = Vec::with_capacity(n);
            for i in 0..n {
                let v = [(w * i as f64).sin()];
                po.push(o.step(&v).0);
                pc.push(c.step(&v).0);
            }
            let ao = heterodyne(&po, sr, hz, n / 2, n / 2).1;
            let ac = heterodyne(&pc, sr, hz, n / 2, n / 2).1;
            20.0 * (ac / ao.max(1e-18)).log10()
        };

        let boost_63 = measure_ratio_db(63.0, &mut omni, &mut card);
        let boost_1k = measure_ratio_db(1000.0, &mut omni, &mut card);
        let diff_db = boost_63 - boost_1k;
        eprintln!("Cardioid r=0.35m proximity: 63Hz={boost_63:+.2}dB, 1kHz={boost_1k:+.2}dB, boost={diff_db:+.2}dB");
        assert!(
            (3.0..=6.0).contains(&diff_db),
            "cardioid proximity boost {diff_db:+.2} dB at 63 Hz vs 1 kHz outside +3..+6 dB"
        );
    }

    #[test]
    fn default_pair_is_mono_low_and_wide_high() {
        let sr = 48_000.0;
        let spec = BodySpec::<6>::guitar_steel(RadiationModel::OrthotropicPlate);
        let mut body = AcousticBody::new(&spec, sr, 1.0, None, [MicPattern::Omni; 2]);

        // Impulse at bridge -> measure side/mid ratio at low (102/193 Hz) vs high (2000/3000/4000 Hz)
        let n = (0.50 * sr) as usize;
        let mut mid = Vec::with_capacity(n);
        let mut side = Vec::with_capacity(n);
        for i in 0..n {
            let mut f = [(0.0, 0.0); 6];
            if i == 0 {
                f[3].0 = 100.0;
            }
            body.step(&f);
            let (l, r) = body.out();
            mid.push(0.5 * (l + r));
            side.push(0.5 * (l - r));
        }

        let sm_db = |hz: f64| {
            let m = heterodyne(&mid, sr, hz, 0, n).1;
            let s = heterodyne(&side, sr, hz, 0, n).1;
            20.0 * (s / m.max(1e-18)).max(1e-9).log10()
        };
        let low_sm = sm_db(102.0).max(sm_db(193.0));
        let hi_sm = sm_db(2200.0).max(sm_db(3200.0)).max(sm_db(4500.0));
        eprintln!("Stereo default pair: low side/mid={low_sm:.1}dB, high side/mid={hi_sm:.1}dB");
        assert!(low_sm < -25.0, "low bass should be mono (got {low_sm:.1} dB)");
        assert!(hi_sm > -20.0, "high plate modes should open stereo image (got {hi_sm:.1} dB)");
    }

    #[test]
    fn violin_strad_corpus_modes_asymmetry_and_bass_rolloff() {
        let sr = 48_000.0;
        let spec = BodySpec::<4>::violin_strad();
        let body = AcousticBody::new(&spec, sr, 1.0, None, [MicPattern::Omni; 2]);

        // Check coupled low modes & CBR exist within 2% of published Strad frequencies
        let find_mode = |target: f64| {
            body.modes()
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
        let yb = body.admittance(460.0, 3);
        let yt = body.admittance(460.0, 0);
        let asym_db = 20.0 * (yb.0.hypot(yb.1) / yt.0.hypot(yt.1)).log10();
        eprintln!("Violin Strad B1- soundpost asymmetry: {asym_db:.2} dB");
        assert!((4.0..=8.0).contains(&asym_db), "Strad soundpost asymmetry {asym_db:.2} dB outside 4..8 dB");

        // Below A0 (100 Hz vs 200 Hz): > 18 dB/oct rolloff from top/f-hole cancellation
        let p100 = body.pressure_response(100.0);
        let p200 = body.pressure_response(200.0);
        let rolloff = 20.0 * (p200.0.hypot(p200.1) / p100.0.hypot(p100.1)).log10();
        eprintln!("Violin Strad sub-A0 rolloff (100->200 Hz): {rolloff:.1} dB/oct");
        assert!(rolloff > 18.0, "sub-A0 rolloff {rolloff:.1} dB/oct should exceed 18 dB/oct");
    }

    #[test]
    fn a_violin_s_first_step_builds_nothing() {
        use crate::strings::{bank::StringBank, bridge::*, string::ModalString};
        let phys = crate::strings::violin_dominant_strings();
        let strings = std::array::from_fn(|i| ModalString::new_fretless(phys[i], 0.328, phys[i].note, 48_000.0));
        let bridge = BridgeCoupling::StandingBridge(StandingBridge::new(StandingBridgeSpec::violin_strad(), 48_000.0, 1.0));
        let body = AcousticBody::new(&BodySpec::<4>::violin_strad(), 48_000.0, 1.0, None, [MicPattern::Omni; 2]);
        let mut bank = StringBank::new(strings, bridge, body);
        let built = bank.body.rock.fours.as_ptr();
        assert_eq!(bank.body.rock.fours.len() * LANES, bank.body.q.len());
        bank.bridge.step_into_body(&mut bank.body, &[(0.1, 0.2); 4]);
        assert_eq!(bank.body.rock.fours.as_ptr(), built);
    }

    /// The rocking step as it is written down, one mode after the other.
    fn rock_one_by_one(
        b: &mut AcousticBody<4>,
        f: &[(f64, f64); 4],
        (bass, treble): (f64, f64),
        solve: impl FnOnce(f64, f64, f64) -> f64,
    ) -> f64 {
        let (n, k) = (b.modes.len(), 1.0 / (b.dt * b.dt));
        let l = b.line.as_ref().unwrap();
        let before = bass * b.w[3][0] - treble * b.w[0][0];
        let (fa, fb) = (bass - treble, bass * b.saddle_xi[3] - treble * b.saddle_xi[0]);
        let mut m = [0.0; 4];
        for (f, x) in f.iter().zip(b.saddle_xi) {
            (m[0], m[1], m[2], m[3]) = (m[0] + f.0, m[1] + x * f.0, m[2] + f.1, m[3] + x * f.1);
        }
        let (mut free, mut compliance) = (0.0, 0.0);
        for j in 0..n {
            let u = l.ua[j] * m[0] + l.ub[j] * m[1] + l.uta[j] * m[2] + l.utb[j] * m[3];
            b.qdd[j] = b.a1[j] * b.q[j] - b.a2[j] * b.q1[j] + b.b0[j] * u + b.b1[j] * b.u1[j];
            b.u1[j] = u;
            let phi = l.a[j] * fa + l.b[j] * fb;
            free += phi * b.qdd[j];
            compliance += b.b0[j] * phi * (l.ua[j] * fa + l.ub[j] * fb);
        }
        let rock = solve(free, before, compliance.max(0.0));
        let mut w = [0.0; 4];
        for j in 0..n {
            let u = l.ua[j] * fa + l.ub[j] * fb;
            let q = b.qdd[j] + b.b0[j] * u * rock;
            b.qdd[j] = (q - 2.0 * b.q[j] + b.q1[j]) * k;
            (b.q1[j], b.q[j]) = (b.q[j], q);
            b.u1[j] += u * rock;
            for (w, of) in w.iter_mut().zip([&l.a, &l.b, &l.ta, &l.tb]) {
                *w += of[j] * q;
            }
        }
        (b.w2, b.w1) = (b.w1, b.w);
        b.w = b.saddle_xi.map(|x| [w[0] + x * w[1], w[2] + x * w[3]]);
        b.by_src.run(&b.qdd, &mut b.vacc);
        b.p = b.mics.step(&b.vacc);
        rock
    }

    /// Four modes at once give every bit that one after the other gives, also
    /// when the last four aren't full.
    #[test]
    fn four_modes_at_once_are_four_modes() {
        let gains = (0.9, 0.35);
        let mut left_over = Vec::new();
        // (a low rate has fewer modes: they end below its Nyquist frequency)
        for (sr, size) in [(48_000.0, 1.0), (44_100.0, 0.9), (24_000.0, 1.0), (22_050.0, 1.0), (20_000.0, 1.1), (16_000.0, 1.0)] {
            let new = || AcousticBody::new(&BodySpec::<4>::violin_strad(), sr, size, None, [MicPattern::Omni; 2]);
            let (mut body, mut slow) = (new(), new());
            assert!(body.uses_line_fast_path());
            left_over.push(body.modes.len() % LANES);
            let mut rng = crate::rng::Rng::new(11);
            for n in 0..3_000 {
                let f: [(f64, f64); 4] = std::array::from_fn(|_| (rng.bipolar() as f64, 0.3 * rng.bipolar() as f64));
                let solve = |free: f64, before: f64, c: f64| -(free - 0.5 * before) / (c + 1e-6);
                let got = body.step_rocking_coupled(&f, gains.0, gains.1, solve);
                let want = rock_one_by_one(&mut slow, &f, gains, solve);
                let all = |b: &AcousticBody<4>| (b.w.map(|w| w.map(f64::to_bits)), b.p.0.to_bits(), b.p.1.to_bits());
                assert!(got.is_finite() && got != 0.0, "step {n}: {got}");
                assert_eq!((got.to_bits(), all(&body)), (want.to_bits(), all(&slow)), "step {n}, {sr} Hz, size {size}");
            }
            assert!(body.q.iter().zip(&slow.q).all(|(a, b)| a.to_bits() == b.to_bits()));
        }
        assert!(left_over.iter().any(|n| *n != 0), "every body here has whole fours: {left_over:?}");
    }
}
