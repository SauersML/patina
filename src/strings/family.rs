// src/strings/family.rs
//
// The violin family: what makes a viola a viola and not a slow violin.
// Tunings, scale lengths, string sets and ranges, shared by the full model of
// one player (violin.rs) and by the section (section.rs).
//
// Tunings and scale lengths are the standard ones. The viola, cello and bass
// string tensions are typical catalogue values for medium orchestral sets,
// from general knowledge rather than one checked data sheet; linear density
// follows from tension, scale and pitch (mu = T / (2 L f)^2).

use super::{core_for_ei, midi_to_hz, violin_dominant_strings, StringPhys};

/// A member of the violin family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Family {
    #[default]
    Violin,
    Viola,
    Cello,
    Bass,
}

impl Family {
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "violin" => Some(Family::Violin),
            "viola" => Some(Family::Viola),
            "cello" => Some(Family::Cello),
            "bass" | "contrabass" | "doublebass" => Some(Family::Bass),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        ["violin", "viola", "cello", "contrabass"][self as usize]
    }

    /// Open strings, string 1 (highest) first, MIDI.
    pub fn tuning(self) -> [f32; 4] {
        match self {
            Family::Violin => [76.0, 69.0, 62.0, 55.0], // E5 A4 D4 G3
            Family::Viola => [69.0, 62.0, 55.0, 48.0],  // A4 D4 G3 C3
            Family::Cello => [57.0, 50.0, 43.0, 36.0],  // A3 D3 G2 C2
            Family::Bass => [43.0, 38.0, 33.0, 28.0],   // G2 D2 A1 E1
        }
    }

    /// Nut to bridge, m.
    pub fn scale(self) -> f64 {
        match self {
            Family::Violin => 0.328,
            Family::Viola => 0.375,
            Family::Cello => 0.690,
            Family::Bass => 1.060,
        }
    }

    /// Most semitones above an open string the left hand goes.
    pub fn max_semi(self) -> f32 {
        28.0
    }

    /// The four strings, highest first.
    pub fn strings(self) -> [StringPhys; 4] {
        // (tension N, bending stiffness N m^2, outer diameter m, wound)
        let set: [(f64, f64, f64); 4] = match self {
            Family::Violin => return violin_dominant_strings(),
            Family::Viola => [
                (72.0, 6.0e-6, 0.72e-3),
                (58.0, 9.0e-6, 0.90e-3),
                (56.0, 12.0e-6, 0.92e-3),
                (55.0, 18.0e-6, 1.12e-3),
            ],
            Family::Cello => [
                (172.0, 2.4e-4, 0.96e-3),
                (138.0, 2.6e-4, 1.20e-3),
                (130.0, 2.4e-4, 1.42e-3),
                (128.0, 3.2e-4, 1.90e-3),
            ],
            Family::Bass => [
                (290.0, 2.2e-3, 1.40e-3),
                (290.0, 2.8e-3, 1.75e-3),
                (290.0, 3.6e-3, 2.20e-3),
                (290.0, 5.5e-3, 2.75e-3),
            ],
        };
        let (tune, l) = (self.tuning(), self.scale());
        std::array::from_fn(|i| {
            let (t, ei, d) = set[i];
            let f = midi_to_hz(tune[i] as f64);
            let e = if self == Family::Viola { 4.5e9 } else { 2.0e11 };
            StringPhys {
                note: tune[i],
                mu: t / (2.0 * l * f).powi(2),
                d_out: d,
                d_core: core_for_ei(ei, e),
                e,
                eta_f: 1.7e-4 + 0.2e-4 * i as f64,
                eta_a: 1.2,
                eta_b: 2.0e-2,
                winding: 0.14e-3,
            }
        })
    }
}
