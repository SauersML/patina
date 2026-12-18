// src/strings/family.rs
//
// The violin family: who is in it and how each is tuned (the standard tunings).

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

    /// Open strings, string 1 (highest) first, MIDI.
    pub fn tuning(self) -> [f32; 4] {
        match self {
            Family::Violin => [76.0, 69.0, 62.0, 55.0], // E5 A4 D4 G3
            Family::Viola => [69.0, 62.0, 55.0, 48.0],  // A4 D4 G3 C3
            Family::Cello => [57.0, 50.0, 43.0, 36.0],  // A3 D3 G2 C2
            Family::Bass => [43.0, 38.0, 33.0, 28.0],   // G2 D2 A1 E1
        }
    }
}
