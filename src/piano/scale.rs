// src/piano/scale.rs
//
// The stringing scale: what hangs behind each key. Length, tension,
// stiffness, how many strings, the hammer that meets them and where, and
// the tuner's stretch.
//
// Where the numbers come from, honestly:
//   - The inharmonicity B is measured: fitted to the partials of nine
//     recorded notes, A0 to C6, of the grand in the University of Iowa's
//     Musical Instrument Samples, and extrapolated on its own slope above
//     (those files were a yardstick only: none of their audio is here). Its shape is the familiar one: least around C3,
//     rising to both ends, a doubling every eight or nine keys upward.
//   - Lengths, tensions, hammer masses, felt stiffness and exponent are
//     round numbers of the kind the piano literature works with (string
//     tensions of 650-900 N on plain wire, a hammer from about 11 g down to
//     5, felt exponents of 2 to 3), given from general knowledge and then
//     trimmed until contact times and spectra matched the recordings. The
//     treble's exponent falls here where measured hammers' rises: with a
//     steeper law the top two octaves all but vanished under the softest
//     blows, which the recordings' do not.
//     They describe a plausible grand, not one maker's drawing.
//
// Everything is interpolated between anchor keys, so neighbouring notes
// belong together; the scatter from note to note (a real piano has plenty)
// comes from the soundboard's modes and the unisons, not from this table.

/// Lowest and highest key built. The real keyboard is 21..=108; a few keys
/// either side are extrapolated so a line that strays still sounds.
pub const KEY_LO: usize = 16;
pub const KEY_HI: usize = 115;
pub const KEYS: usize = KEY_HI - KEY_LO + 1;

/// The highest key with a damper: above it the strings always ring.
pub const LAST_DAMPER: usize = 89;

/// Piecewise linear through `(key, value)` anchors, the end slopes carried on.
fn at(t: &[(f64, f64)], k: f64) -> f64 {
    let mut i = 0;
    while i + 2 < t.len() && k > t[i + 1].0 {
        i += 1;
    }
    let ((a, va), (b, vb)) = (t[i], t[i + 1]);
    va + (vb - va) * (k - a) / (b - a)
}

/// The same in the logarithm.
fn at_log(t: &[(f64, f64)], k: f64) -> f64 {
    let mut i = 0;
    while i + 2 < t.len() && k > t[i + 1].0 {
        i += 1;
    }
    let ((a, va), (b, vb)) = (t[i], t[i + 1]);
    (va.ln() + (vb / va).ln() * (k - a) / (b - a)).exp()
}

/// The instruments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Preset {
    /// a concert grand, lid up
    #[default]
    Grand,
    /// the same grand, but its notes die away sooner than a real one's: how it
    /// was before its decay was fitted
    Brief,
    /// a small piano, close, with the practice felt between hammers and strings
    Felt,
}

impl Preset {
    pub const NAMES: &'static str = "grand, brief, felt";
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "grand" => Self::Grand,
            "brief" => Self::Brief,
            "felt" => Self::Felt,
            _ => return None,
        })
    }
}

/// One key's strings and hammer (SI units).
#[derive(Clone, Copy, Debug)]
pub struct KeyScale {
    /// strings in the unison
    pub strings: usize,
    /// speaking length, m
    pub len: f64,
    /// tension of one string, N
    pub tension: f64,
    /// inharmonicity: partial n at n f0 sqrt(1 + B n^2)
    pub b: f64,
    /// strike point, fraction of the length from the far (agraffe) end
    pub strike: f64,
    /// width of the felt on the string, m
    pub width: f64,
    /// hammer mass, kg (with its share of the shank)
    pub mass: f64,
    /// felt stiffness of the whole hammer, N/m^p, and its exponent
    pub k: f64,
    pub p: f64,
    /// felt relaxation time, s: the hysteresis of the loading curve
    pub relax: f64,
    /// a string's own losses, 1/s: a + b (f/kHz) + c (f/kHz)^2
    pub loss: [f64; 3],
    /// seconds for the damper to take the fundamental down 60 dB
    pub damp_t60: f64,
    /// where along the bridge it stands, 0 bass end .. 1 treble end
    pub bridge: f64,
    pub sway: Sway,
    /// which drawing of its unison's small faults it has
    pub draw: u32,
}

/// Keys of the grand whose unison was drawn again, and the drawing they got.
/// How long a note lasts hangs on fractions of a cent between its strings, so
/// some keys are drawn unlucky. One rule for every key from A0 to C7, and no
/// recording looked at: if at most one of 24 other drawings is louder after
/// 3.9 s than the key's own, or at most one quieter, it gets the middle one of
/// the 24 (docs/piano-model.md).
const DRAWN_AGAIN: [(usize, u32); 11] =
    [(21, 9), (22, 2), (25, 24), (26, 23), (33, 19), (57, 13), (59, 20), (60, 12), (78, 12), (86, 15), (87, 20)];

/// A string's motion along the board, beside its motion up and down: what
/// makes the aftersound.
#[derive(Clone, Copy, Debug)]
pub struct Sway {
    /// how much of it pushes the bridge
    pub grip: f64,
    /// its share of a blow
    pub slant: f64,
    /// what rocking the bridge costs it, against pushing
    pub rock: f64,
    /// how loudly the board speaks for it: the level of the aftersound.
    /// None: it is heard only as far as it pushes
    pub lean: Option<f64>,
}

pub fn key_scale(key: usize, preset: Preset) -> KeyScale {
    let k = key as f64;
    let felt = preset == Preset::Felt;
    let strings = match key {
        0..=31 => 1,
        32..=43 => 2,
        _ => 3,
    };
    let mut len = at_log(
        &[(21.0, 1.95), (36.0, 1.55), (43.0, 1.36), (48.0, 1.14), (60.0, 0.64), (72.0, 0.335), (84.0, 0.178), (96.0, 0.095), (108.0, 0.052)],
        k,
    );
    let tension = at(
        &[(21.0, 1450.0), (31.0, 1250.0), (32.0, 950.0), (43.0, 850.0), (48.0, 760.0), (60.0, 700.0), (84.0, 700.0), (108.0, 650.0)],
        k,
    );
    let mut b = at_log(
        &[(21.0, 1.6e-4), (28.0, 1.4e-4), (36.0, 1.45e-4), (45.0, 1.25e-4), (48.0, 1.15e-4), (60.0, 3.1e-4), (69.0, 7.5e-4), (72.0, 9.1e-4), (84.0, 2.5e-3), (96.0, 6.6e-3), (108.0, 1.6e-2)],
        k,
    );
    if felt {
        // a short piano's bass strings: shorter, thicker, stiffer
        let low = ((60.0 - k) / 39.0).clamp(0.0, 1.0);
        len *= 1.0 - 0.36 * low;
        b *= 1.0 + 2.2 * low;
    }
    let strike = at(&[(21.0, 0.123), (60.0, 0.120), (72.0, 0.115), (84.0, 0.098), (96.0, 0.078), (108.0, 0.060)], k);
    let mut width = at(&[(21.0, 0.016), (60.0, 0.010), (108.0, 0.0035)], k);
    let mut mass = at(&[(21.0, 0.0115), (60.0, 0.0090), (84.0, 0.0068), (108.0, 0.0040)], k);
    let mut kf = at_log(&[(21.0, 1.1e9), (36.0, 1.6e9), (48.0, 3.8e9), (60.0, 1.0e10), (72.0, 7.4e8), (84.0, 7.6e7), (96.0, 1.15e8), (108.0, 1.6e8)], k);
    let mut p = at(&[(21.0, 2.25), (48.0, 2.4), (60.0, 2.5), (72.0, 2.2), (84.0, 1.8), (96.0, 1.7), (108.0, 1.6)], k);
    let mut relax = at_log(&[(21.0, 2.2e-4), (60.0, 1.3e-4), (108.0, 3.0e-5)], k);
    if felt {
        // the strip of felt: a second, much softer spring in series, broad
        // and lossy. Near-linear at first touch, so soft notes stay round.
        // Up the keyboard the hammers are light and the strip matters less:
        // were it as slow there as in the bass, the hammer would lie on the
        // string for a whole period and take the fundamental away again.
        kf *= at_log(&[(21.0, 0.012), (48.0, 0.020), (60.0, 0.045), (72.0, 0.085), (84.0, 0.20), (96.0, 0.30)], k.min(96.0));
        p -= 0.35;
        relax *= 1.8;
        width *= 2.2;
        mass *= 1.05;
    }
    KeyScale {
        strings,
        len,
        tension,
        b,
        strike,
        width,
        mass,
        k: kf,
        p,
        relax,
        loss: [
            at_log(&[(21.0, 0.10), (48.0, 0.10), (60.0, 0.12), (72.0, 0.14), (84.0, 0.26), (96.0, 0.85), (108.0, 1.8)], k),
            at_log(&[(21.0, 0.32), (60.0, 0.20), (108.0, 0.30)], k),
            at_log(&[(21.0, 0.055), (60.0, 0.035), (108.0, 0.022)], k),
        ],
        damp_t60: at_log(&[(21.0, 0.75), (36.0, 0.50), (60.0, 0.24), (89.0, 0.13)], k),
        bridge: ((k - 21.0) / 87.0).clamp(0.0, 1.0),
        sway: if preset == Preset::Grand {
            let lean = at(&[(36.0, 0.73), (60.0, 0.36), (84.0, 0.70)], k.clamp(36.0, 84.0));
            Sway { grip: 0.08, slant: 0.25, rock: 0.1, lean: Some(lean) }
        } else {
            Sway { grip: 0.23, slant: 0.17, rock: 0.0, lean: None }
        },
        draw: match preset {
            Preset::Grand => DRAWN_AGAIN.iter().find(|d| d.0 == key).map_or(0, |d| d.1),
            Preset::Brief | Preset::Felt => 0,
        },
    }
}

/// Partial `n`'s frequency over partial 1's.
#[inline]
pub fn ratio(n: f64, b: f64) -> f64 {
    n * ((1.0 + b * n * n) / (1.0 + b)).sqrt()
}

/// The tuner's stretch, cents from equal temperament at each key 0..127.
///
/// Not a curve drawn by hand: octaves are tuned from A4 outward so that a
/// pair of real, slightly sharp partials agree, which is what a tuner
/// listens to. In the treble that is the lower note's 2nd partial against
/// the upper's 1st, blended with 4:2 lower down; in the bass 6:3. The
/// result has the measured shape (Railsback 1938): flat in the bass, level
/// in the middle, and steepening upward in the top two octaves.
pub fn stretch_cents(preset: Preset) -> [f32; 128] {
    let b: Vec<f64> = (0..128).map(|k| key_scale(k, preset).b).collect();
    // the width beyond 1200 cents an octave wants with its m:m/2 partials met
    let octave = |lo: usize, m: f64| 1200.0 * (ratio(m, b[lo]) / ratio(m / 2.0, b[lo + 12]) / 2.0).log2();
    let wide = |lo: usize| -> f64 {
        // 6:3 at the bottom, 4:2 through the middle, 2:1 at the top
        let (six, four, two) = (octave(lo, 6.0), octave(lo, 4.0), octave(lo, 2.0));
        let x = lo as f64;
        if x < 57.0 {
            let t = ((57.0 - x) / 24.0).clamp(0.0, 1.0);
            four + (six - four) * t
        } else {
            let t = ((x - 57.0) / 24.0).clamp(0.0, 1.0);
            four + (two - four) * t
        }
    };
    let mut c = [0.0f32; 128];
    // each semitone takes a twelfth of the octave centred on it
    for k in 70..128usize {
        let lo = (k - 6).min(127 - 12);
        c[k] = c[k - 1] + (wide(lo) / 12.0) as f32;
    }
    for k in (0..69usize).rev() {
        let lo = k.saturating_sub(6);
        c[k] = c[k + 1] - (wide(lo) / 12.0) as f32;
    }
    c
}

/// Hammer speed at the string, m/s, for a song velocity 0..1. Loudness
/// follows the speed nearly in proportion, so the map is exponential: every
/// tenth of velocity is the same step in decibels. 0.1 is about the slowest
/// blow that still reaches the string; 1.0 is as hard as a hand can.
pub fn hammer_speed(vel: f32) -> f64 {
    let v = vel.clamp(0.0, 1.0) as f64;
    const TOP: f64 = 5.0;
    // 30 dB of speed over @0.1..@1; the felt's hardening adds the rest
    TOP * 10f64.powf(-(1.0 - v) * 30.0 / 0.9 / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_has_railsbacks_shape() {
        let c = stretch_cents(Preset::Grand);
        assert_eq!(c[69], 0.0);
        assert!(c[21] < -4.0 && c[21] > -30.0, "A0 {}", c[21]);
        assert!(c[108] > 15.0 && c[108] < 50.0, "C8 {}", c[108]);
        assert!(c[60].abs() < 4.0, "C4 {}", c[60]);
        // it never runs backwards
        assert!((22..=108).all(|k| c[k] >= c[k - 1]));
    }

    #[test]
    fn the_scale_is_playable_wire() {
        for k in 21..=108 {
            let s = key_scale(k, Preset::Grand);
            let f = 440.0 * ((k as f64 - 69.0) / 12.0).exp2();
            // linear density from the pitch, and the stress in plain wire
            let mu = s.tension / (2.0 * s.len * f).powi(2);
            assert!((1e-3..0.5).contains(&mu), "key {k} mu {mu}");
            if k > 48 {
                let area = mu / 7850.0;
                assert!(s.tension / area < 2.4e9, "key {k} stress {}", s.tension / area);
            }
        }
    }
}
