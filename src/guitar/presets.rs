// src/guitar/presets.rs
//
// The instruments' published physical data: string sets and neck setup
// (owned with string.rs). Body data lives in body.rs.
//
// Sources (see docs/guitar-model.md):
//   D'Addario tension charts: EJ16 phosphor bronze light 12-53 and EJ45
//     normal-tension nylon (gauges and unit weights).
//   Woodhouse, Manuel, Smith, Wheble & Fritz 2012, "Perceptual thresholds
//     for acoustical guitar models", Acta Acustica 98 455, Table I: bending
//     stiffness EI and the three-term loss model (eta_F, eta_A, eta_B)
//     measured on new Martin 80/20 steel strings and hard-tension nylon.
//   Martin service setup (steel action and relief); classical setup ranges.

use std::f64::consts::PI;

/// A built-in guitar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    /// steel-string dreadnought, phosphor-bronze light strings (12-53)
    Steel,
    /// classical, nylon trebles and silver-wound basses, normal tension
    Nylon,
}

impl Preset {
    pub fn from_name(s: &str) -> Option<Preset> {
        match s {
            "steel" | "acoustic" | "dreadnought" => Some(Preset::Steel),
            "nylon" | "classical" => Some(Preset::Nylon),
            _ => None,
        }
    }
    pub const NAMES: &'static str = "steel nylon";

    /// The six strings, index 0 = string 1 (high e).
    pub fn strings(&self) -> [StringPhys; 6] {
        match self {
            Preset::Steel => steel_ej16(),
            Preset::Nylon => nylon_ej45(),
        }
    }

    /// The six strings with the low string `g` (`gauge6=`).
    pub fn strings_with(&self, g: Gauge6) -> [StringPhys; 6] {
        let mut s = self.strings();
        if g == Gauge6::Pb070 {
            assert_eq!(*self, Preset::Steel, "gauge6=pb070 is a steel string");
            s[5] = steel_pb070(&s[5]);
        }
        s
    }

    /// The neck and its setup.
    pub fn neck(&self) -> Neck {
        match self {
            // Martin D-28: 645.16 mm scale (25.4"), 20 frets. Martin's
            // service spec puts the 12th-fret action at 1.40-1.65 mm (treble)
            // and 2.03-2.29 mm (bass) with 0.08-0.13 mm relief: the middles.
            // The first-fret clearance is not in that spec; 0.25 / 0.40 mm
            // is a usual luthier setup (an assumption).
            Preset::Steel => Neck {
                scale: 0.64516,
                nut_action: (0.40e-3, 0.25e-3),
                action12: (2.16e-3, 1.52e-3),
                relief: 0.10e-3,
                frets: 20,
                // half the height of Martin's ~1.1 mm fret wire (an
                // assumption: a firm press, short of the board). With the
                // saddle intonated at the 12th fret (string.rs) it gives
                // the usual compensated saddle: 2.4 mm (e) .. 4.7 mm (E)
                // with the B string 2 mm further back than the e
                press: 0.5e-3,
            },
            // classical: 650 mm, 19 frets; 12th-fret action 2.8-4.0 mm, relief
            // 0.2-0.5 mm, nut gap ~0.2 mm (treble; the bass 0.1 mm more, an
            // assumption): a usual 3 / 4 mm setup
            Preset::Nylon => Neck {
                scale: 0.650,
                nut_action: (0.30e-3, 0.20e-3),
                action12: (4.0e-3, 3.0e-3),
                relief: 0.30e-3,
                frets: 19,
                // the same press (an assumption)
                press: 0.5e-3,
            },
        }
    }
}

/// The low (6th) string: the set's own, or a heavier one strung for a
/// lowered tuning (`gauge6=`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gauge6 {
    /// the preset's set
    #[default]
    Set,
    /// D'Addario phosphor bronze .070 wound, the low B of their baritone
    /// set XTAPB1670 (16 22 29w 48w 60w 70w, B to B): for open B, B
    /// standard or other tunings that drop string 6 to B1 on a 25.4" scale
    Pb070,
}

impl Gauge6 {
    pub fn from_name(s: &str) -> Option<Gauge6> {
        match s {
            "set" => Some(Gauge6::Set),
            "pb070" | "70" | "baritone" => Some(Gauge6::Pb070),
            _ => None,
        }
    }
    pub const NAMES: &'static str = "set pb070";
}

/// One string as made (SI units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringPhys {
    /// the open pitch it is strung for, MIDI note (standard tuning)
    pub note: f32,
    /// linear density, kg/m
    pub mu: f64,
    /// outer diameter (air drag), m
    pub d_out: f64,
    /// load-bearing core diameter (bending and axial stiffness), m
    pub d_core: f64,
    /// Young's modulus of the core, Pa
    pub e: f64,
    /// Woodhouse 2012 eq. 4 loss model: the frequency-independent
    /// (internal friction) loss factor
    pub eta_f: f64,
    /// ... the air-damping term, 1/s (its loss factor is eta_a / omega)
    pub eta_a: f64,
    /// ... the loss factor of bending (applies to the EI share of the
    /// restoring force)
    pub eta_b: f64,
    /// winding pitch (wire diameter of the wrap), m; 0 for a plain string
    pub winding: f64,
}

impl StringPhys {
    /// Bending stiffness E I of the core, N m^2.
    pub fn ei(&self) -> f64 {
        self.e * PI * self.d_core.powi(4) / 64.0
    }
    /// Axial stiffness E A of the core, N (tension modulation).
    pub fn ea(&self) -> f64 {
        self.e * PI * self.d_core * self.d_core / 4.0
    }
}

/// The core diameter whose bending stiffness is `ei` at modulus `e`
/// (I = pi d^4 / 64): the published EI fixes the core.
fn core_for_ei(ei: f64, e: f64) -> f64 {
    (64.0 * ei / (PI * e)).powf(0.25)
}

const INCH: f64 = 0.0254;
const E_STEEL: f64 = 2.0e11;

/// D'Addario EJ16 (phosphor bronze light, 12 16 24w 32 42 53). Unit weights
/// from the tension chart. Plain strings: the core is the wire, EI from the
/// gauge (Woodhouse's measured 108 and 336 e-6 N m^2 for the heavier 13 and
/// 17 match this rule within 8%). Wound strings: EI is Woodhouse 2012
/// Table I's measured value (Martin 80/20), the core fitted to it. Losses:
/// Woodhouse 2012 Table I, steel, new.
///
/// Tuned to recordings (CC0, the A/B in .github/workflows/guitar.yml),
/// inside the range Woodhouse measured across his strings:
/// - air damping eta_A: every string at 1.0 s^-1, his lowest (he measured
///   1.0 to 2.5). Six recordings of four notes (steel and nylon) all ring
///   about twice as long in their fundamentals as the model did with his
///   per-string values (low E 16.5-33 s against 7.3).
/// - low E stiffness: EI 255e-6 N m^2 (his D string's; he measured 234 to
///   667e-6 on the wound strings) for B about 5.5e-5: three low E
///   recordings on two guitars give B 3.0e-5, 5.6e-5 and 1.03e-4, where
///   his own low E (667e-6, B 1.06e-4) sat at the stiff end.
fn steel_ej16() -> [StringPhys; 6] {
    let notes = [64.0, 59.0, 55.0, 50.0, 45.0, 40.0];
    let mu = [5.70e-4, 1.014e-3, 2.074e-3, 3.683e-3, 6.343e-3, 9.747e-3];
    let gauge = [0.012, 0.016, 0.024, 0.032, 0.042, 0.053];
    // None = plain (core = gauge); Some = measured EI of the wound string
    let ei: [Option<f64>; 6] = [None, None, Some(234e-6), Some(255e-6), Some(327e-6), Some(255e-6)];
    let eta_f = [7e-5, 6e-5, 11e-5, 9e-5, 11e-5, 5e-5];
    let eta_b = [0.7e-2, 1.1e-2, 1.8e-2, 1.1e-2, 0.4e-2, 0.3e-2];
    // Woodhouse's per-string values were 2.5 1.0 1.2 1.3 1.2 1.7 (see above)
    let eta_a = [1.0; 6];
    std::array::from_fn(|i| {
        let d_out = gauge[i] * INCH;
        let d_core = ei[i].map_or(d_out, |v| core_for_ei(v, E_STEEL));
        StringPhys {
            note: notes[i],
            mu: mu[i],
            d_out,
            d_core,
            e: E_STEEL,
            eta_f: eta_f[i],
            eta_a: eta_a[i],
            eta_b: eta_b[i],
            winding: if ei[i].is_some() { 0.5 * (d_out - d_core) } else { 0.0 },
        }
    })
}

/// D'Addario PB070, built from the set's low E (`low_e`, the PB053) by the
/// published data, nothing fitted to a recording:
/// - unit weight: the PB070 / PB053 ratio of D'Addario's phosphor-bronze
///   chart (17.29 / 10.17 g/m as converted at wirestrungharp.com, table 3)
///   applied to the PB053 weight this set uses, so both come from one
///   chart basis: 1.70 x 9.747 = 16.57 g/m;
/// - bending stiffness: the core scaled with the gauge (70/53) from the
///   low E's, so EI grows as its fourth power (255 -> 776 e-6 N m^2);
/// - losses: the low E's.
/// Strung to B1 +33 c (62.9 Hz) on the 645 mm scale this makes 109 N (the
/// low E at E2: 110 N) and B = 1.69e-4.
fn steel_pb070(low_e: &StringPhys) -> StringPhys {
    let ratio = 0.070 / 0.053;
    let d_core = low_e.d_core * ratio;
    let d_out = 0.070 * INCH;
    StringPhys {
        note: 35.0,
        mu: low_e.mu * 17.29 / 10.17,
        d_out,
        d_core,
        winding: 0.5 * (d_out - d_core),
        ..*low_e
    }
}

/// The wire of a nylon bass string's winding, m, from the string's weight:
/// a silver-plated copper wire (8960 kg/m^3) wound close, turn on turn, over
/// a nylon core (1140 kg/m^3) that fills what is left of the gauge. (The
/// core fitted to the bending stiffness won't do: a bundle of threads bends
/// far more easily than a solid core, so it comes out much too thick.)
///
/// Never inlined: with this loop inside `nylon_ej45` the optimiser rounds
/// other numbers there differently. E of strings 1 and 2 changes in its last
/// bit, and nylon songs with it.
#[inline(never)]
fn wrap_of_weight(mu: f64, d_out: f64) -> f64 {
    let weight = |w: f64| 8960.0 * PI * PI * w * (d_out - w) / 4.0 + 1140.0 * PI * (d_out - 2.0 * w).powi(2) / 4.0;
    let (mut thin, mut thick) = (0.0, 0.4 * d_out);
    for _ in 0..40 {
        let w = 0.5 * (thin + thick);
        if weight(w) < mu {
            thin = w;
        } else {
            thick = w;
        }
    }
    0.5 * (thin + thick)
}

/// D'Addario EJ45 (normal tension: 28.5 32.7 41.0 nylon, 29w 35w 43w).
/// Unit weights from the chart. EI from Woodhouse 2012 Table I (nylon,
/// measured on hard tension, the nearest published set). Nylon's modulus
/// is 4 to over 10 GPa and stress dependent (Lynch-Aird & Woodhouse 2017):
/// the trebles' monofilament is the core, so E is fitted to the measured
/// EI at the gauge (9.6, 6.8, 5.4 GPa: inside that range); the basses'
/// multifilament core is taken at 5 GPa and its diameter fitted to EI.
/// Losses: Woodhouse 2012 Table I, nylon.
fn nylon_ej45() -> [StringPhys; 6] {
    let notes = [64.0, 59.0, 55.0, 50.0, 45.0, 40.0];
    let mu = [3.96e-4, 5.24e-4, 8.20e-4, 1.92e-3, 3.48e-3, 5.54e-3];
    let gauge = [0.0285, 0.0327, 0.0410, 0.0290, 0.0350, 0.0430];
    let ei = [130e-6, 160e-6, 310e-6, 51e-6, 40e-6, 57e-6];
    let eta_f = [40e-5, 40e-5, 14e-5, 5e-5, 7e-5, 2e-5];
    let eta_b = [2.4e-2, 2.0e-2, 2.0e-2, 2.0e-2, 2.5e-2, 2.0e-2];
    // air damping: every string at Woodhouse's lowest nylon value (his
    // 1.5 1.2 1.7 1.2 0.9 1.2), as for the steel set: the recordings'
    // fundamentals ring about twice as long as his per-string values gave
    let eta_a = [0.9; 6];
    const E_NYLON_CORE: f64 = 5.0e9;
    std::array::from_fn(|i| {
        let d_out = gauge[i] * INCH;
        let wound = i >= 3;
        let (d_core, e) = if wound {
            (core_for_ei(ei[i], E_NYLON_CORE), E_NYLON_CORE)
        } else {
            (d_out, ei[i] * 64.0 / (PI * d_out.powi(4)))
        };
        StringPhys {
            note: notes[i],
            mu: mu[i],
            d_out,
            d_core,
            e,
            eta_f: eta_f[i],
            eta_a: eta_a[i],
            eta_b: eta_b[i],
            winding: if wound { wrap_of_weight(mu[i], d_out) } else { 0.0 },
        }
    })
}

/// The neck and its setup, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neck {
    /// scale length, nut to saddle
    pub scale: f64,
    /// string height over the first fret's crown (bass, treble)
    pub nut_action: (f64, f64),
    /// string height over the 12th fret's crown (bass, treble)
    pub action12: (f64, f64),
    /// neck relief: the fret plane's bow, deepest near the 7th fret
    pub relief: f64,
    /// frets on the board
    pub frets: u8,
    /// how far a normal fretting press pushes the string below the fret's
    /// crown just behind the fret, m: the string runs nut -> fingertip ->
    /// crown -> saddle, longer than its rest line, so its tension rises
    /// and fretted notes play sharp (most at the low frets)
    pub press: f64,
}
