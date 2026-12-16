// src/guitar/mod.rs
//
// A physically modelled acoustic guitar (`track NAME guitar`, or
// `guitar=steel|nylon`). Six modal strings, each in two polarizations,
// stand on one bridge; the bridge is the driving point of a modal body
// (a coupled top-plate / back / cavity-air model for the low modes, the
// published modes above it, and a statistical set above those). Every
// string feels the bridge move, so open strings ring in sympathy. Plucks
// are force pulses at a point (plectrum or finger), frets are unilateral
// obstacles the string can buzz against, the fretting hand and the palm
// are local dampers, and tension rises with the string's stretch
// (Kirchhoff-Carrier), so a hard pluck starts sharp. docs/guitar-model.md
// gives the model choice and its sources.
//
//   string.rs  one string: modes, damping, plucks, frets, touches
//   body.rs    the body's modes, the bridge, the radiated sound
//   presets.rs strings, necks and bodies (published data)
//   score.rs   the song syntax of a guitar track (chords, strums,
//              fingerpicking, hammer-ons, slides, bends, harmonics)
//
// One sample of the whole instrument (explicit, in this order):
//   1. every string's force on the bridge from its state at n
//   2. the body steps under those forces: bridge displacement at n+1 and
//      the bridge's acceleration at n at every string
//   3. every string steps, its end driven by that acceleration

pub mod body;
pub mod check;
pub mod hands;
pub mod presets;
pub mod score;
pub mod string;

use crate::song::Param;

/// Strings on the instrument (string 1 is the high e, string 6 the low E,
/// as guitarists number them; arrays here are indexed 0 = string 1).
pub const STRINGS: usize = 6;

/// How the fretting hand moves a string to a new fret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FretMove {
    /// put down (or lift) quietly: the string is re-terminated, nothing struck
    Place,
    /// hammer-on: the finger strikes the string onto the fret
    Hammer,
    /// pull-off: the finger leaves the old fret plucking the string sideways
    Pull,
    /// Hammer or pull with an explicit force multiplier, independent of the pick.
    HammerForce(f32),
    PullForce(f32),
}

/// How a damping touch on the string is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DampHow {
    /// the fretting finger eases off and rests on the string (a note ends)
    Lift,
    /// the picking hand's palm across the strings (a stop)
    Palm,
    /// a fingertip of the fretting hand leaning lightly on the ringing
    /// string a quarter of its vibrating length from the fret or nut, a
    /// dashpot of `a` times the string's wave impedance (a light graze is
    /// ~0.005; 3 stops it); it stays until the string is next played, and
    /// `Lean(0.0)` lifts it
    Lean(f32),
}

/// One way of plucking a string: a song's `stroke NAME ...` line, played by
/// the notes marked `'NAME`. What it leaves out follows the track's `gtr_*`
/// knobs. Set per note, so thumb and fingers share one guitar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stroke {
    pub finger: Option<f32>,
    pub edge: Option<f32>,
    pub pos: Option<f32>,
    pub angle: Option<f32>,
    pub push: Option<f32>,
}

impl Stroke {
    /// Letters, digits and `_`, a letter first: what a stroke may be called.
    pub fn is_name(s: &str) -> bool {
        s.starts_with(char::is_alphabetic) && s.chars().all(|c| c.is_alphanumeric() || c == '_')
    }

    /// The field that stands in for a track's knob, if a stroke has it.
    pub fn field(&mut self, knob: Param) -> Option<&mut Option<f32>> {
        Some(match knob {
            Param::GtrFinger => &mut self.finger,
            Param::GtrEdge => &mut self.edge,
            Param::GtrPos => &mut self.pos,
            Param::GtrAngle => &mut self.angle,
            Param::GtrPush => &mut self.push,
            _ => return None,
        })
    }
}

/// One thing a guitar track does, at its beat. `secs` fields hold the END
/// BEAT while parsing and are turned into seconds once the tempo is known
/// (see `GtrEvent::span_mut`).
#[derive(Clone, Debug, PartialEq)]
pub enum GtrEvent {
    /// Nothing (a cancelled event).
    Nop,
    /// The fretting hand moves string `s` (0 = high e) to `fret` (0 open,
    /// fractional allowed; negative = muted: a finger lies on it).
    Fret { s: u8, fret: f32, how: FretMove },
    /// Slide string `s` to `fret`, arriving after `secs`.
    Slide { s: u8, fret: f32, secs: f64 },
    /// Pluck string `s`. `up`: an upstroke. `dead`: fretting hand muting
    /// (a ghost thud). `harm`: a touching finger at this fret (a harmonic,
    /// lifted just after the pluck). `palm`: palm-muted.
    Pluck { s: u8, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stroke: Stroke },
    /// A strum across the strings: `frets[i]` is string i's fret (None =
    /// muted by the hand, still hit by the pick), `up` the direction,
    /// `top` how many strings from the edge the pick reaches (6 = all),
    /// `chuck` = every string muted (percussive).
    Strum { frets: [Option<f32>; STRINGS], vel: f32, up: bool, top: u8, chuck: bool, stroke: Stroke },
    /// Bend string `s` to `semis` above its fret, reaching it after `secs`.
    Bend { s: u8, semis: f32, secs: f64 },
    /// Vibrato on string `s`, `depth` semitones (0 stops it).
    Vibrato { s: u8, depth: f32 },
    /// Damp string `s` (255 = every string).
    Damp { s: u8, how: DampHow },
}

impl GtrEvent {
    /// A plain downstroke on string `s`, as the track's knobs have it.
    pub fn pluck(s: u8, vel: f32) -> Self {
        GtrEvent::Pluck { s, vel, up: false, dead: false, harm: None, palm: 0.0, stroke: Stroke::default() }
    }

    /// The time span this event carries (an end beat while parsing).
    pub fn span_mut(&mut self) -> Option<&mut f64> {
        match self {
            GtrEvent::Slide { secs, .. } | GtrEvent::Bend { secs, .. } => Some(secs),
            _ => None,
        }
    }
}

/// The knobs a guitar track takes (track options and lanes).
pub fn is_guitar_param(p: Param) -> bool {
    matches!(
        p,
        Param::GtrPos
            | Param::GtrFinger
            | Param::GtrEdge
            | Param::GtrPalm
            | Param::GtrAction
            | Param::GtrStrum
            | Param::GtrHuman
            | Param::GtrVibRate
            | Param::GtrAngle
            | Param::GtrLoss
            | Param::GtrPush
            | Param::GtrSlide
    )
}

/// The knobs' live values.
#[derive(Clone, Copy, Debug)]
pub struct GtrParams {
    /// where the picking hand plays, metres from the saddle as a fraction
    /// of the scale length
    pub pos: f32,
    /// 0 plectrum .. 1 fingertip flesh
    pub finger: f32,
    /// the edge the string slips off, 0 hard (a plectrum's, a nail's) ..
    /// 1 soft (a fingertip's flesh); the hand (`finger`: the push, its
    /// angle, the resting pad, the force) is set apart from it. Until a
    /// song sets it, the edge follows the hand.
    pub edge: f32,
    /// palm mute, 0 off .. 1 heavy
    pub palm: f32,
    /// string height over the frets, times the preset's setup (low buzzes)
    pub action: f32,
    /// seconds a strum takes across six strings
    pub strum: f32,
    /// timing and force scatter of the hands (0 machine, 1 a player)
    pub human: f32,
    /// vibrato rate, Hz
    pub vib_rate: f32,
    /// the stroke's direction, degrees from the top's plane (+ away from
    /// it); None: from `finger`
    pub angle: Option<f32>,
    /// seconds the picking hand holds and loads the string before it
    /// lets go; 0 = from `finger` (1.5 ms plectrum .. 100 ms fingertip)
    pub push: f32,
    /// the longest a slide takes to arrive, s (a slide arrives after half
    /// its segment, or this, whichever is sooner)
    pub slide: f32,
}

impl Default for GtrParams {
    fn default() -> Self {
        GtrParams {
            pos: 0.18,
            finger: 0.0,
            edge: 0.0,
            palm: 0.0,
            action: 1.0,
            strum: 0.025,
            human: 1.0,
            vib_rate: 5.5,
            angle: None,
            push: 0.0,
            slide: 0.12,
        }
    }
}

/// What a `track NAME guitar=...` line builds.
#[derive(Clone, Debug, PartialEq)]
pub struct GuitarSpec {
    pub preset: presets::Preset,
    /// open-string pitches, MIDI note numbers (string 1 first), retuned
    /// from standard by `tune=`
    pub tuning: [f32; STRINGS],
    pub capo: u8,
    /// the low string (`gauge6=`)
    pub gauge6: presets::Gauge6,
    /// the two microphones (`mics=`), m in the body's frame; None: the
    /// body's default pair
    pub mics: Option<body::Mics>,
    /// the body's size as a scale of the preset's (`body_size=`, 1: the
    /// preset's own body; see `body::BODY_SIZE`)
    pub body_size: f64,
    /// where the hands' per-pluck scatter (`gtr_human`) is drawn from
    pub human: HumanSeed,
}

/// Where a guitar's per-pluck scatter (`gtr_human`: each pluck's force and
/// picking point, a strum's sweep and the gaps between its strings) comes
/// from.
///
/// By default each note seeds its own: a hash of the track (its name), the
/// string, the time the note is due (song seconds, to 0.1 ms) and the
/// string's fret as it is plucked; a strum hashes the track, its time and
/// its shape. Editing one note then changes only that note's scatter. Two
/// notes with the same key (one string, one time, one fret) still differ:
/// the k-th of them (in the order they are played) adds k to its hash.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HumanSeed {
    /// the track's identity (a hash of its name; 0 off a song)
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
}

mod instrument;

/// For the tests: how many semitones `x` lies from `note`, up to three, by its
/// lowest four partials: so near, none of them can be taken for another. (The
/// upper ones of a thick string are sharp and loud, and where it repeats best
/// is not always its pitch.)
#[cfg(test)]
pub(crate) fn semitones_off(x: &[f64], sr: f64, note: f64) -> f64 {
    use std::f64::consts::TAU;
    let n = x.len() as f64;
    let x: Vec<f64> = x.iter().enumerate().map(|(i, x)| x * (0.5 - 0.5 * (TAU * i as f64 / n).cos())).collect();
    // (Goertzel's: how loud `x` is at one frequency)
    let power = |hz: f64| -> f64 {
        let turn = 2.0 * (TAU * hz / sr).cos();
        let (a, b) = x.iter().fold((0.0, 0.0), |(a, b), x| (x + turn * a - b, a));
        a * a + b * b - turn * a * b
    };
    let loud = |cents: i32| -> f64 {
        let hz = 440.0 * ((note - 69.0) / 12.0 + cents as f64 / 1200.0).exp2();
        (1..=4).map(|partial| power(partial as f64 * hz)).sum()
    };
    let best = (-60..=60).map(|step| (loud(5 * step), 5 * step)).max_by(|a, b| a.0.total_cmp(&b.0));
    best.unwrap().1 as f64 / 100.0
}
pub use instrument::{GuitarInstrument, LEAD_S};

/// `mics=x,y,z/x,y,z`: two microphones, m, in the body's frame (x from the
/// tail end along the body toward the neck, y across toward the bass
/// side, z out of the top; see body.rs).
pub fn parse_mics(v: &str) -> Result<body::Mics, String> {
    let bad = || format!("mics={v}: two points x,y,z/x,y,z in metres (x along the body from the tail, y across, z out of the top)");
    let pts: Vec<&str> = v.split('/').collect();
    if pts.len() != 2 {
        return Err(bad());
    }
    let mut m = [[0.0; 3]; 2];
    for (i, p) in pts.iter().enumerate() {
        let xs: Vec<f64> = p.split(',').map(|t| t.parse::<f64>()).collect::<Result<_, _>>().map_err(|_| bad())?;
        if xs.len() != 3 || xs.iter().any(|x| !x.is_finite() || x.abs() > 2.5) {
            return Err(bad());
        }
        m[i] = [xs[0], xs[1], xs[2]];
    }
    Ok(m)
}

/// Each row's four lanes added pairwise, (l0 + l1) + (l2 + l3).
#[inline(always)]
pub(crate) fn pairwise<const N: usize>(acc: &[[f64; 4]; N]) -> [f64; N] {
    let mut r = [0.0; N];
    for i in 0..N {
        r[i] = (acc[i][0] + acc[i][1]) + (acc[i][2] + acc[i][3]);
    }
    r
}
