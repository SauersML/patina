// The rhythm section: a TR-909 voice board, circuit-modeled, living INSIDE
// the instrument — same volt conventions, same output bus, same effects,
// same power supply as the keyboard voices.
//
// What the 909's analog voices actually are (service notes, sheets 2-4):
//
//   BASS DRUM   An oscillator reset by the trigger, its pitch falling with
//               a cap over the first tens of milliseconds, through diodes
//               that clip the first cycles hardest (the "knock") and a VCA
//               that holds and then lets go. ATTACK adds the trigger pulse
//               and a burst of low-passed noise.
//   SNARE       TWO triangle-core oscillators tuned a fixed ~1.47 apart
//               (~180 Hz and ~265 Hz — the cap ratio C69 0.01µF : C71
//               0.0068µF, a deliberate non-harmonic pair) plus noise in
//               two bands under a longer envelope: the wires. TUNE moves
//               both shells, TONE darkens the wires, SNAPPY is their level.
//   RIM SHOT    A stack of bridged-T resonators rung hard for milliseconds
//               and clipped — all attack, no body.
//   HAND CLAP   Noise in two bands, the hollow of the hands and the slap,
//               under three or four palms that land a little differently
//               each time, into a room whose highs die first.
//   HI-HATS     On the hardware these are 6-bit recordings of real hats.
//               No recordings here: a modelled pair of cymbals instead
//               (cymbal.rs, hats.rs), with one pedal between closed and
//               open. METAL goes from a wash to ringing lines.
//   TOMS        On the hardware three oscillators apiece. Not here: a
//               modelled drum skin (tom.rs).
//   (The sequencer is deliberately omitted; songs and MIDI are the
//   sequencer.)
//
// Modern extensions, added AFTER the stock circuit at each point where a
// techno engineer actually mods or gains-stages the machine:
//   - per-voice DRIVE on the kick (clean sine-wave sub through stock knock
//     into full transistor overdrive — the 909's narrow middle ground
//     widened in both directions)
//   - SWEEP depth control on the kick's pitch envelope (stock at center)
//   - DECAY ranges extended past the panel stops (rumble-length kicks,
//     gated-short snares)
//   - a second kit, BREAK (`dr_kit 1`, breaks.rs): a small acoustic kit in a
//     room, for breaks
//   - the snare, clap and hats of Patina's first 909 (first.rs), for songs
//     mixed on them
//   - a bus DRIVE (the "mixer channel slammed into the red" that half of
//     techno is built on), ADAA-antialiased
//
// Triggering: velocity IS the accent bus. On the hardware the accent line
// adds voltage to the trigger pulse, which both raises the VCA peak and
// excites the resonators harder (hotter first cycles -> more waveshaper
// bite). Both effects are modeled. A continuous performance VCA extends
// this beyond the original panel, so a quiet hit can be a ghost note.
//
// Epistemic status: topologies and signal flows are SCHEMATIC (TR-909
// service notes); the resonator center frequencies, envelope time
// constants, and sweep depths are the documented/measured values for the
// circuit blocks, trimmed by ear inside their service tolerances; knob
// range extensions are labeled CHOICE.

mod break_cymbals;
mod break_hats;
mod break_room;
mod breaks;
mod bronze;
mod clap;
mod cymbal;
mod first;
mod hats;
mod kick;
mod overheads;
mod rim;
mod snare;
#[cfg(test)]
mod tests;
mod tom;

use breaks::BreakKit;
use clap::Clap;
use first::FirstKit;
use hats::Hats;
use kick::Kick;
use overheads::{Overhead, CRASH, RIDE};
use rim::Rim;
use snare::Snare;
use tom::Tom;

use crate::adaa::AdaaTanh;

/// The reserved song/MIDI channel that routes notes to the drum board.
/// It is board 0: the live board (panel pads, MIDI channel 10, the low
/// sliver, the plugin) and the first `kit=` track in a song.
pub const DRUM_CHANNEL: u16 = u16::MAX;

/// Every `kit=909` track in a song gets a 909 board of its own, with its
/// own knobs, its own desk strip and its own stem. Board 0 sits on
/// DRUM_CHANNEL; boards 1.. sit on a reserved block just below the tape
/// deck's (`kit_channel`).
pub const MAX_KITS: usize = 16;
pub const KIT_CHANNEL_BASE: u16 = crate::sampler::SAMPLER_CHANNEL_BASE - (MAX_KITS as u16 - 1);

/// The channel kit board `index` plays on (0 = DRUM_CHANNEL).
pub fn kit_channel(index: usize) -> u16 {
    assert!(index < MAX_KITS, "kit board {index} out of range");
    if index == 0 {
        DRUM_CHANNEL
    } else {
        KIT_CHANNEL_BASE + (index - 1) as u16
    }
}

/// Which kit board a song/MIDI channel plays, if it is one.
pub fn kit_for_channel(channel: u16) -> Option<usize> {
    if channel == DRUM_CHANNEL {
        Some(0)
    } else if (KIT_CHANNEL_BASE..crate::sampler::SAMPLER_CHANNEL_BASE).contains(&channel) {
        Some((channel - KIT_CHANNEL_BASE) as usize + 1)
    } else {
        None
    }
}

/// The kits a board can play: `kit=` in a song, `dr_kit` as a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kit {
    Tr909,
    Break,
    /// Patina's first 909 (`kit=909-first`).
    First,
    /// The 909 with the first one's kick (`kit=909-first-kick`).
    FirstKick,
}

impl Kit {
    /// By their numbers in `dr_kit`.
    pub const ALL: [Kit; 2] = [Kit::Tr909, Kit::Break];
    /// By their numbers in `dr_909`.
    pub const ALL_909: [Kit; 3] = [Kit::Tr909, Kit::FirstKick, Kit::First];

    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "909" => Kit::Tr909,
            "break" => Kit::Break,
            "909-first" => Kit::First,
            "909-first-kick" => Kit::FirstKick,
            _ => return None,
        })
    }

    /// Whether this kit has the drum. A song that asks for one it hasn't
    /// gets an error, a MIDI note stays silent.
    pub fn has(self, voice: DrumVoice) -> bool {
        use DrumVoice::*;
        match self {
            Kit::Tr909 | Kit::FirstKick => true,
            Kit::Break => !matches!(voice, LowTom | MidTom | HighTom | RideBell | CrashChoke),
            Kit::First => voice != PedalHat,
        }
    }
}

/// Where `dr_909` stands in what was saved before there was such a knob: at the
/// first 909, which was the only one.
pub const SAVED_909: f32 = 2.0;

/// Where the break kit's two knobs rest.
pub const BR_ROOM: f32 = 0.35;
pub const BR_DUST: f32 = 0.25;

/// The voices on the board.
///
/// EVERYTHING that has to know which voice a note, a name, or a panel pad
/// refers to answers through this enum. It exists because the board is
/// reachable by three different routes — the GM map, the reserved bottom
/// sliver, and the DSL names — and anything downstream that special-cases
/// one voice (the sidechain listens for the kick; the pad LEDs read one
/// envelope each) used to re-derive that mapping for itself. It got it
/// wrong: the duck fired on GM notes 35/36 but not on the sliver's note 0,
/// so the same kick ducked or didn't depending on how it was played.
/// Route through `for_note` / `from_name` / `pad_index` and the two
/// answers cannot drift apart again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrumVoice {
    Kick,
    Snare,
    Rim,
    Clap,
    ClosedHat,
    OpenHat,
    LowTom,
    MidTom,
    HighTom,
    Crash,
    Ride,
    RideBell,
    /// A hand on the crash: no sound of its own.
    CrashChoke,
    PedalHat,
}

impl DrumVoice {
    pub const COUNT: usize = 14;

    /// Panel order: the LED row, and the index of `activity()`. The panel
    /// shows the first six; new voices go at the end.
    pub const ALL: [DrumVoice; Self::COUNT] = [
        DrumVoice::Kick,
        DrumVoice::Snare,
        DrumVoice::Rim,
        DrumVoice::Clap,
        DrumVoice::ClosedHat,
        DrumVoice::OpenHat,
        DrumVoice::LowTom,
        DrumVoice::MidTom,
        DrumVoice::HighTom,
        DrumVoice::Crash,
        DrumVoice::Ride,
        DrumVoice::RideBell,
        DrumVoice::CrashChoke,
        DrumVoice::PedalHat,
    ];

    /// The reserved bottom sliver, chromatically from C-2 (note 0). NOT
    /// the panel order — the sliver runs kick, rim, snare so the two
    /// hands fall where a player expects. `LOW_DRUM_LAST` and the low
    /// half of `for_note` are both read off this array.
    const LOW_SLIVER: [DrumVoice; Self::COUNT] = [
        DrumVoice::Kick,
        DrumVoice::Rim,
        DrumVoice::Snare,
        DrumVoice::Clap,
        DrumVoice::ClosedHat,
        DrumVoice::OpenHat,
        DrumVoice::LowTom,
        DrumVoice::MidTom,
        DrumVoice::HighTom,
        DrumVoice::Crash,
        DrumVoice::Ride,
        DrumVoice::RideBell,
        DrumVoice::CrashChoke,
        DrumVoice::PedalHat,
    ];

    /// Which voice a note strikes, by either route. `None` = not ours.
    pub fn for_note(note: u8) -> Option<Self> {
        if let Some(v) = Self::LOW_SLIVER.get(note as usize) {
            return Some(*v);
        }
        // The GM map, for drum-mode controllers and channel-10 tracks
        Some(match note {
            35 | 36 => DrumVoice::Kick,
            37 => DrumVoice::Rim,
            38 | 40 => DrumVoice::Snare,
            39 => DrumVoice::Clap,
            42 => DrumVoice::ClosedHat,
            44 => DrumVoice::PedalHat,
            46 => DrumVoice::OpenHat,
            41 | 43 => DrumVoice::LowTom,
            45 | 47 => DrumVoice::MidTom,
            48 | 50 => DrumVoice::HighTom,
            // with the nearest thing to GM's china and splash
            49 | 52 | 55 | 57 => DrumVoice::Crash,
            51 | 59 => DrumVoice::Ride,
            53 => DrumVoice::RideBell,
            34 => DrumVoice::CrashChoke,
            _ => return None,
        })
    }

    /// Drum names for the song DSL (`track beat kit=909`) and the UI pads.
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s.to_ascii_uppercase().as_str() {
            "BD" | "KICK" => DrumVoice::Kick,
            "SD" | "SNARE" => DrumVoice::Snare,
            "RS" | "RIM" => DrumVoice::Rim,
            "CP" | "CLAP" => DrumVoice::Clap,
            "CH" | "HH" => DrumVoice::ClosedHat,
            "OH" => DrumVoice::OpenHat,
            "LT" | "LOWTOM" => DrumVoice::LowTom,
            "MT" | "MIDTOM" => DrumVoice::MidTom,
            "HT" | "HIGHTOM" => DrumVoice::HighTom,
            "CR" | "CC" | "CRASH" => DrumVoice::Crash,
            "RD" | "RIDE" => DrumVoice::Ride,
            "RB" | "BELL" => DrumVoice::RideBell,
            "CX" | "CHOKE" => DrumVoice::CrashChoke,
            "PH" | "PEDAL" => DrumVoice::PedalHat,
            _ => return None,
        })
    }

    /// The GM note this voice answers to — what a name resolves to when
    /// something needs a note number to put on the trigger bus.
    pub fn gm_note(self) -> u8 {
        match self {
            DrumVoice::Kick => 36,      // C1  (35 accepted too)
            DrumVoice::Snare => 38,     // D1  (40 accepted too)
            DrumVoice::Rim => 37,       // C#1
            DrumVoice::Clap => 39,      // D#1
            DrumVoice::ClosedHat => 42, // F#1
            DrumVoice::PedalHat => 44,  // G#1
            DrumVoice::OpenHat => 46,   // A#1
            DrumVoice::LowTom => 43,    // G1  (41 accepted too)
            DrumVoice::MidTom => 47,    // B1  (45 accepted too)
            DrumVoice::HighTom => 50,   // D2  (48 accepted too)
            DrumVoice::Crash => 49,     // C#2 (52, 55, 57 accepted too)
            DrumVoice::Ride => 51,      // D#2 (59 accepted too)
            DrumVoice::RideBell => 53,  // F2
            DrumVoice::CrashChoke => 34, // A#0, which GM 1 leaves free
        }
    }

    /// This voice's slot in `activity()` — what a panel pad reads to glow
    /// with its own VCA rather than whichever one it was hand-numbered to.
    pub fn pad_index(self) -> usize {
        match self {
            DrumVoice::Kick => 0,
            DrumVoice::Snare => 1,
            DrumVoice::Rim => 2,
            DrumVoice::Clap => 3,
            DrumVoice::ClosedHat => 4,
            DrumVoice::OpenHat => 5,
            DrumVoice::LowTom => 6,
            DrumVoice::MidTom => 7,
            DrumVoice::HighTom => 8,
            DrumVoice::Crash => 9,
            DrumVoice::Ride => 10,
            DrumVoice::RideBell => 11,
            DrumVoice::CrashChoke => 12,
            DrumVoice::PedalHat => 13,
        }
    }
}

/// The board also owns a sliver at the very bottom of MIDI: fourteen semitones
/// from C-2 (note 0) up. Hosts aimed at software instruments — Logic above
/// all — hide MIDI channel selection entirely, so "put the drums on channel
/// 10" is not something a user can actually do there. These notes sit below
/// anything playable, so the board stays reachable on ANY channel without
/// costing the keyboard a single usable key.
///     C-2 kick · C#-2 rim · D-2 snare · D#-2 clap · E-2 closed · F-2 open
///     F#-2 low tom · G-2 mid tom · G#-2 high tom · A-2 crash · A#-2 ride
///     B-2 ride bell · C-1 crash choke · C#-1 pedal hat
pub const LOW_DRUM_LAST: u8 = (DrumVoice::LOW_SLIVER.len() - 1) as u8;

/// Is this one of the reserved bottom-of-range drum notes?
pub fn is_low_drum_note(note: u8) -> bool {
    note <= LOW_DRUM_LAST
}

/// Drum names for the song DSL (`track beat kit=909`): BD SD RS CP CH OH
/// LT MT HT CR (or CC) RD RB CX PH.
pub fn note_from_name(s: &str) -> Option<u8> {
    DrumVoice::from_name(s).map(DrumVoice::gm_note)
}

/// White noise in -1..1, full bandwidth. The 909's own noise generator is
/// digital — cascaded 4006 shift registers XOR-clocked (IC31-33) — so a
/// modern PRNG is the same instrument, not an approximation of one.
#[inline]
fn white(state: &mut u32) -> f32 {
    crate::rng::bipolar(state)
}

/// The trigger pulse's accent voltage, 0..1. Velocity arrives unvalidated
/// — the song parser accepts any float after `@`, and hosts are hosts —
/// and `f32::clamp` returns NaN unchanged. A NaN accent LATCHES a voice:
/// its envelope becomes NaN, the render early-out (`amp < 1e-5`) is false
/// forever, `is_active` (`amp > 1e-4`) is false forever, and the board
/// pours NaN onto the bus while reporting silence. One conversion, used
/// by every trigger, so no voice can grow its own version of this.
#[inline]
fn accent_of(velocity: f32) -> f32 {
    if velocity.is_nan() {
        0.0
    } else {
        velocity.clamp(0.0, 1.0)
    }
}

/// Split the dynamics between excitation and output. With accent alone,
/// the old 55–70% minimum trigger and saturated stages made a 22% strike
/// only 2–4 dB below full on the shells, rim and clap. Keep the accent
/// coloration but give even a saturated hit room to retreat. Unity at 1.
#[inline]
fn performance_gain(accent: f32) -> f32 {
    accent * (1.15 - 0.15 * accent)
}

/// A panel-knob write, 0..1. Every knob is also an automation lane, and
/// automation values are parsed floats — `automate bd_tune NaN` is a
/// song the parser accepts. `f32::clamp` returns NaN unchanged, and a NaN
/// knob is permanent: it either poisons its voice (a NaN oscillator phase
/// never comes back, and the voice's `amp < 1e-5` early-out is false
/// forever) or silently kills a bus stage (NaN fails every `if`, so the
/// drive and tone stages just stop existing). A non-finite write is
/// dropped and the knob keeps the position it had; infinities still clamp
/// to the stop, as they always did.
#[inline]
fn knob(current: f32, v: f32) -> f32 {
    knob_in(current, v, 0.0, 1.0)
}

#[inline]
fn knob_in(current: f32, v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() {
        current
    } else {
        v.clamp(lo, hi)
    }
}

/// Maximum duration of the kick's continuous pitch glide, in seconds.
/// Zero selects the stock fall (kick.rs, `SWEEP_S`).
pub const SWEEP_TIME_MAX: f32 = 2.0;

/// A voice LEVEL knob: a linear gain from silence to LEVEL_MAX. The panel
/// level of 1 is the stock board's full level; the range above it (to
/// +12 dB) is the desk channel's trim, there so a rim or clap can be
/// brought up against the kick. Same NaN rule as `knob`.
pub const LEVEL_MAX: f32 = 4.0;

/// The hats' level reaches four times further, to +24 dB: old songs were
/// written against a much quieter hat.
pub const HH_LEVEL_MAX: f32 = 16.0;

#[inline]
fn level_knob(current: f32, v: f32) -> f32 {
    level_knob_to(current, v, LEVEL_MAX)
}

#[inline]
fn level_knob_to(current: f32, v: f32, max: f32) -> f32 {
    if v.is_nan() {
        current
    } else {
        v.clamp(0.0, max)
    }
}

/// Per-sample decay coefficient for an RC discharge with time constant
/// `tau` seconds. T60 = 6.91 * tau.
#[inline]
fn rc_coef(tau: f32, sample_rate: f32) -> f32 {
    (-1.0 / (tau.max(1e-4) * sample_rate)).exp()
}

/// One sample of that discharge, landing on zero at -120 dB: left alone, a
/// millisecond envelope is denormal (and slow) long before the drum stops.
#[inline]
fn fade(v: &mut f32, coef: f32) {
    *v = if v.abs() > 1e-6 { *v * coef } else { 0.0 };
}

/// Short damped modes excited by a strike (or the changing wire contact).
/// The poles are set once per hit, not per sample. Output of a unit impulse
/// is r^n sin((n+1) omega). Coefficients are bounded for all supported rates.
#[derive(Clone, Copy, Default)]
struct Ring {
    a: f32,
    b: f32,
    g: f32,
    y: f32,
    old: f32,
}

impl Ring {
    fn new(sr: f32, hz: f32, t60: f32) -> Self {
        let r = rc_coef(t60 / 6.91, sr);
        let w = std::f32::consts::TAU * (hz / sr).min(0.43);
        Self { a: 2.0 * r * w.cos(), b: -r * r, g: w.sin(), ..Self::default() }
    }

    #[inline]
    fn step(&mut self, input: f32) -> f32 {
        let y = self.a * self.y + self.b * self.old + input * self.g;
        self.old = self.y;
        self.y = y;
        y
    }
}

/// The board's VCA: a transistor in saturation. It is wide open while its
/// control cap (0..1) is full, then closes fast as the cap nears the
/// base-emitter drop, so a drum holds and then lets go.
#[inline]
fn vca(cap: f32) -> f32 {
    let base = 4.5 * cap * cap / (cap + 0.08);
    base / (1.0 + base * base).sqrt()
}

/// What a voice was still playing when a new hit reset it. It fades within
/// a millisecond under the new hit instead of stepping to zero.
struct Carry {
    last: f32,
    rest: f32,
    coef: f32,
}

impl Carry {
    fn new(sample_rate: f32) -> Self {
        Self { last: 0.0, rest: 0.0, coef: rc_coef(0.0005, sample_rate) }
    }

    fn catch(&mut self) {
        self.rest = self.last;
    }

    #[inline]
    fn step(&mut self, x: f32) -> f32 {
        fade(&mut self.rest, self.coef);
        self.last = x + self.rest;
        self.last
    }
}

/// A two-pole filter with resonance, as an op-amp and two caps make it
/// (trapezoidal state-variable form, stable at every rate).
struct TwoPole {
    g: f32,
    k: f32,
    a: f32,
    band: f32,
    low: f32,
}

impl TwoPole {
    fn new(sample_rate: f32, hz: f32, q: f32) -> Self {
        let g = (std::f32::consts::PI * (hz / sample_rate).min(0.45)).tan();
        let k = 1.0 / q;
        Self { g, k, a: 1.0 / (1.0 + g * (g + k)), band: 0.0, low: 0.0 }
    }

    /// The low-pass and the high-pass output.
    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let high = (x - self.low - (self.g + self.k) * self.band) * self.a;
        let band = self.band + self.g * high;
        let low = self.low + self.g * band;
        self.band = band + self.g * high;
        self.low = low + self.g * band;
        (low, high)
    }
}

// ---------------------------------------------------------------------------
// The board
// ---------------------------------------------------------------------------

pub struct DrumMachine {
    sample_rate: f32,
    kick: Kick,
    snare: Snare,
    rim: Rim,
    clap: Clap,
    hats: Hats,
    /// Low, mid, high.
    toms: [Tom; 3],
    ride: Overhead,
    crash: Overhead,
    /// The break kit's voices, and whose the next hit is. A board that never
    /// plays them never runs them.
    breaks: BreakKit,
    kit: Kit,
    first: FirstKit,
    br_room: f32,
    br_dust: f32,
    /// The 909's noise generator is DIGITAL: two 4006 18-bit shift
    /// registers cascaded (IC32+IC33), clocked by 4070 XORs (IC31) —
    /// flat, bright pseudo-random noise, one source shared by snare and
    /// clap (SCHEMATIC, docs/tr909-circuit-reference.md §1). Modeled as
    /// a xorshift PRNG: same class of generator, four decades on.
    noise_rng: u32,
    /// Bus drive: the modern stage. 0 = wire. Smoothed so automation
    /// can't zipper the gain.
    drive: f32,
    drive_target: f32,
    /// Bus drive/tone de-zipper coefficient, derived from the rate so the
    /// ride lasts the same time at every sample rate.
    bus_smooth_k: f32,
    bus_shaper_l: AdaaTanh,
    bus_shaper_r: AdaaTanh,
    /// Bus tone: a one-pole lowpass over the whole board — the "blanket
    /// over the kit" a dusty mix needs, which no per-voice knob can do
    /// (they shape sources; this darkens the summed kit like a desk EQ
    /// or a worn cassette). 1.0 = wire (~18 kHz), 0.0 = ~900 Hz felt.
    tone: f32,
    tone_target: f32,
    tone_lp_l: f32,
    tone_lp_r: f32,
}

impl DrumMachine {
    pub fn new(sample_rate: f32) -> Self {
        Self::board(sample_rate, 0)
    }

    /// Kit board `index` (one per kit track). Board 0 is exactly `new`;
    /// every further board draws its own noise, as a second machine's
    /// shift registers would, so two kits striking together thicken
    /// rather than stack one sample-identical hit.
    pub fn board(sample_rate: f32, index: usize) -> Self {
        let n = index as u32;
        let mut board = Self {
            sample_rate,
            kick: Kick::new(sample_rate),
            snare: Snare::new(sample_rate),
            rim: Rim::new(sample_rate),
            clap: Clap::new(sample_rate),
            hats: Hats::new(sample_rate, n),
            toms: tom::set(sample_rate, n),
            ride: Overhead::new(sample_rate, &RIDE, n),
            crash: Overhead::new(sample_rate, &CRASH, n),
            breaks: BreakKit::new(sample_rate, n),
            kit: Kit::Tr909,
            first: FirstKit::new(sample_rate, n),
            br_room: BR_ROOM,
            br_dust: BR_DUST,
            noise_rng: 0x6D2B_79F5,
            drive: 0.0,
            drive_target: 0.0,
            bus_smooth_k: crate::smoothing::approach(crate::smoothing::GAIN_SMOOTH_S, sample_rate),
            bus_shaper_l: AdaaTanh::new(),
            bus_shaper_r: AdaaTanh::new(),
            tone: 1.0,
            tone_target: 1.0,
            tone_lp_l: 0.0,
            tone_lp_r: 0.0,
        };
        if n > 0 {
            board.noise_rng = crate::rng::seed(board.noise_rng.wrapping_add(n));
            board.clap.rng = crate::rng::seed(board.clap.rng.wrapping_add(n));
        }
        board
    }

    /// Trigger by note number, either route; velocity is the accent
    /// voltage. Notes the board doesn't own are ignored.
    pub fn trigger_note(&mut self, note: u8, velocity: f32) {
        if let Some(voice) = DrumVoice::for_note(note) {
            self.trigger(voice, velocity);
        }
    }

    /// Trigger a named voice directly — the trigger bus itself.
    pub fn trigger(&mut self, voice: DrumVoice, velocity: f32) {
        // A zero velocity event must not restart a decay or choke a hat.
        if accent_of(velocity) == 0.0 {
            return;
        }
        if !self.kit.has(voice)
            || self.kit == Kit::Break
                && self.breaks.trigger(voice, velocity, &self.kick, &self.snare, &self.hats)
        {
            return;
        }
        let knobs = (&self.kick, &self.snare, &self.clap, &self.hats);
        if self.first.trigger(voice, velocity, knobs) {
            return;
        }
        match voice {
            DrumVoice::Kick => self.kick.trigger(velocity),
            DrumVoice::Snare => self.snare.trigger(velocity),
            DrumVoice::Rim => self.rim.trigger(velocity),
            DrumVoice::Clap => self.clap.trigger(velocity),
            DrumVoice::ClosedHat => self.hats.trigger_closed(velocity),
            DrumVoice::OpenHat => self.hats.trigger_open(velocity),
            DrumVoice::LowTom => self.toms[0].trigger(velocity),
            DrumVoice::MidTom => self.toms[1].trigger(velocity),
            DrumVoice::HighTom => self.toms[2].trigger(velocity),
            DrumVoice::Crash => self.crash.trigger(velocity, 0.0),
            DrumVoice::Ride => self.ride.trigger(velocity, 0.0),
            DrumVoice::RideBell => self.ride.trigger(velocity, 1.0),
            DrumVoice::CrashChoke => self.crash.choke(),
            DrumVoice::PedalHat => self.hats.trigger_pedal(velocity),
        }
    }

    /// This voice's momentary VCA level, 0..1 — the truth behind one pad.
    pub fn voice_env(&self, voice: DrumVoice) -> f32 {
        self.breaks.voice_env(voice).max(self.first.voice_env(voice)).max(match voice {
            DrumVoice::Kick => (self.kick.amp + self.kick.click).min(1.0),
            DrumVoice::Snare => self.snare.amp.max(self.snare.noise_env),
            DrumVoice::Rim => self.rim.amps[0],
            DrumVoice::Clap => (self.clap.burst + self.clap.tail).min(1.0),
            DrumVoice::ClosedHat | DrumVoice::PedalHat => {
                self.hats.plate.level() * (1.0 - self.hats.pedal)
            }
            DrumVoice::OpenHat => self.hats.plate.level() * self.hats.pedal,
            DrumVoice::LowTom => self.toms[0].level_now(),
            DrumVoice::MidTom => self.toms[1].level_now(),
            DrumVoice::HighTom => self.toms[2].level_now(),
            DrumVoice::Crash => self.crash.plate.level(),
            DrumVoice::Ride | DrumVoice::RideBell => self.ride.plate.level(),
            DrumVoice::CrashChoke => 0.0,
        })
    }

    /// Momentary per-voice envelope levels for the panel pads — they glow
    /// with the actual VCA state, the same truth the LEDs on a hardware
    /// panel report. Indexed by `DrumVoice::pad_index`, and BUILT from
    /// `DrumVoice::ALL`, so a caller cannot pair a pad with the wrong
    /// voice's envelope.
    pub fn activity(&self) -> [f32; DrumVoice::COUNT] {
        DrumVoice::ALL.map(|v| self.voice_env(v))
    }

    /// True while any voice is still audibly ringing.
    pub fn is_active(&self) -> bool {
        self.kick.amp > 1e-4
            || self.kick.click > 1e-4
            || self.snare.amp > 1e-4
            || self.snare.noise_env > 1e-4
            || self.rim.amps[0] > 1e-4
            || self.clap.is_ringing()
            || self.hats.plate.is_awake()
            || self.toms.iter().any(Tom::is_awake)
            || self.ride.plate.is_awake()
            || self.crash.plate.is_awake()
            || self.breaks.is_active()
            || self.first.is_awake()
    }

    /// One sample of the whole board, in volts, placed on a narrow stereo
    /// image (kick and snare dead center like every techno mix; the small
    /// voices just off-axis, as if the board's individual outs were panned
    /// at the desk).
    pub fn render_next(&mut self) -> (f32, f32) {
        let noise = white(&mut self.noise_rng);

        let mut bd = self.kick.render();
        let mut sd = self.snare.render(noise);
        let rs = self.rim.render();
        let mut cp = self.clap.render(noise);
        let (mut hh_l, mut hh_r) = self.hats.render();
        if self.first.is_awake() {
            let knobs = (&self.kick, &self.snare, &self.clap, &self.hats);
            let [kick, snare, clap, hats] = self.first.render(noise, knobs);
            (bd, sd, cp) = (bd + kick, sd + snare, cp + clap);
            (hh_l, hh_r) = (hh_l + hats * 0.46, hh_r + hats * 0.54);
        }
        let toms: f32 = self.toms.iter_mut().map(Tom::render).sum();
        let (rd_l, rd_r) = self.ride.render();
        let (cr_l, cr_r) = self.crash.render();

        // Equal-power-ish constant pans (CHOICE, desk layout)
        let mut l = bd + sd + rs * 0.62 + cp * 0.44 + hh_l + toms + rd_l + cr_l;
        let mut r = bd + sd + rs * 0.38 + cp * 0.56 + hh_r + toms + rd_r + cr_r;
        if self.breaks.is_active() {
            let (bl, br) = self.breaks.render(&self.kick, &self.snare, &self.hats);
            l += bl;
            r += br;
        }

        // Bus drive: the mixer channel into the red. Unity when off.
        self.drive += (self.drive_target - self.drive) * self.bus_smooth_k;
        if self.drive > 1e-3 {
            let g = 1.0 + 7.0 * self.drive;
            let pv = crate::oscillator::PROGRAM_V;
            let wet_l = pv * self.bus_shaper_l.process(l * g / pv) / g.sqrt();
            let wet_r = pv * self.bus_shaper_r.process(r * g / pv) / g.sqrt();
            let mix = (self.drive * 1.5).min(1.0);
            l = l * (1.0 - mix) + wet_l * mix;
            r = r * (1.0 - mix) + wet_r * mix;
        }

        // Bus tone: one pole over the summed kit, after the drive so a
        // driven kit still darkens like a desk EQ post-insert. At 1.0 the
        // corner sits near 18 kHz — audibly a wire.
        self.tone += (self.tone_target - self.tone) * self.bus_smooth_k;
        if self.tone < 0.999 {
            let fc = 900.0 * (18000.0f32 / 900.0).powf(self.tone);
            let k = 1.0 - (-std::f32::consts::TAU * fc / self.sample_rate).exp();
            self.tone_lp_l += k * (l - self.tone_lp_l);
            self.tone_lp_r += k * (r - self.tone_lp_r);
            l = self.tone_lp_l;
            r = self.tone_lp_r;
        }
        (l, r)
    }

    // --- Panel ---------------------------------------------------------

    /// Which kit the next hit plays: 0 the 909, 1 the break kit. What rings,
    /// rings on.
    pub fn set_kit(&mut self, v: f32) {
        if !v.is_nan() {
            self.kit = Kit::ALL[v.round().clamp(0.0, 1.0) as usize];
        }
    }
    /// Which 909 the next hit is from: 0 today's, 1 today's with the first one's
    /// kick, 2 the first one. What rings, rings on.
    pub fn set_909(&mut self, v: f32) {
        if !v.is_nan() {
            self.first.kit = Kit::ALL_909[v.round().clamp(0.0, 2.0) as usize];
        }
    }
    /// The break kit's air: 0 only the close microphones, 1 the whole room.
    pub fn set_br_room(&mut self, v: f32) {
        self.br_room = knob(self.br_room, v);
        self.breaks.room.set(self.br_room, self.br_dust);
    }
    /// The break kit's dirt: 0 a wire, 1 an old tape in an old sampler.
    pub fn set_br_dust(&mut self, v: f32) {
        self.br_dust = knob(self.br_dust, v);
        self.breaks.room.set(self.br_room, self.br_dust);
    }
    pub fn set_bd_level(&mut self, v: f32) {
        self.kick.level = level_knob(self.kick.level, v);
    }
    pub fn set_bd_tune(&mut self, v: f32) {
        self.kick.set_tune(v);
    }
    pub fn set_bd_attack(&mut self, v: f32) {
        self.kick.attack = knob(self.kick.attack, v);
    }
    pub fn set_bd_decay(&mut self, v: f32) {
        self.kick.decay = knob(self.kick.decay, v);
    }
    pub fn set_bd_sweep(&mut self, v: f32) {
        self.kick.sweep = knob(self.kick.sweep, v);
    }
    pub fn set_bd_sweep_time(&mut self, v: f32) {
        self.kick.sweep_time = knob_in(self.kick.sweep_time, v, 0.0, SWEEP_TIME_MAX);
    }
    pub fn set_bd_sweep_curve(&mut self, v: f32) {
        self.kick.sweep_curve = knob_in(self.kick.sweep_curve, v, -1.0, 1.0);
        self.kick.sweep_power = crate::voice::curve_power(self.kick.sweep_curve);
    }
    pub fn set_bd_drive(&mut self, v: f32) {
        self.kick.set_drive(v);
    }
    pub fn set_sd_level(&mut self, v: f32) {
        self.snare.level = level_knob(self.snare.level, v);
    }
    pub fn set_sd_tune(&mut self, v: f32) {
        self.snare.set_tune(v);
    }
    pub fn set_sd_tone(&mut self, v: f32) {
        self.snare.set_tone(v);
    }
    pub fn set_sd_snappy(&mut self, v: f32) {
        self.snare.snappy = knob(self.snare.snappy, v);
    }
    pub fn set_sd_decay(&mut self, v: f32) {
        self.snare.decay = knob(self.snare.decay, v);
    }
    pub fn set_rs_level(&mut self, v: f32) {
        self.rim.level = level_knob(self.rim.level, v);
    }
    pub fn set_rs_tune(&mut self, v: f32) {
        self.rim.tune = knob(self.rim.tune, v);
    }
    pub fn set_cp_level(&mut self, v: f32) {
        self.clap.level = level_knob(self.clap.level, v);
    }
    pub fn set_cp_decay(&mut self, v: f32) {
        self.clap.decay = knob(self.clap.decay, v);
    }
    pub fn set_hh_level(&mut self, v: f32) {
        self.hats.level = level_knob_to(self.hats.level, v, HH_LEVEL_MAX);
    }
    pub fn set_hh_tune(&mut self, v: f32) {
        self.hats.tune = knob(self.hats.tune, v);
    }
    pub fn set_hh_metal(&mut self, v: f32) {
        self.hats.metal = knob(self.hats.metal, v);
    }
    pub fn set_ch_decay(&mut self, v: f32) {
        self.hats.ch_decay = knob(self.hats.ch_decay, v);
    }
    pub fn set_oh_decay(&mut self, v: f32) {
        self.hats.oh_decay = knob(self.hats.oh_decay, v);
    }
    pub fn set_tom_level(&mut self, v: f32) {
        for tom in &mut self.toms {
            tom.level = level_knob(tom.level, v);
        }
    }
    pub fn set_tom_decay(&mut self, v: f32) {
        for tom in &mut self.toms {
            tom.set_decay(v);
        }
    }
    /// Semitones from the drum's own note: E2, A2 and D3 for 0, 1 and 2.
    pub fn set_tom_tune(&mut self, tom: usize, v: f32) {
        self.toms[tom].set_tune(v);
    }
    // The crash's and the ride's knobs turn the cymbal of either kit
    pub fn set_crash_level(&mut self, v: f32) {
        for crash in [&mut self.crash, &mut self.breaks.cymbals.crash] {
            crash.set_level(v);
        }
    }
    pub fn set_crash_tune(&mut self, v: f32) {
        for crash in [&mut self.crash, &mut self.breaks.cymbals.crash] {
            crash.set_tune(v);
        }
    }
    pub fn set_crash_decay(&mut self, v: f32) {
        for crash in [&mut self.crash, &mut self.breaks.cymbals.crash] {
            crash.set_decay(v);
        }
    }
    pub fn set_ride_level(&mut self, v: f32) {
        for ride in [&mut self.ride, &mut self.breaks.cymbals.ride] {
            ride.set_level(v);
        }
    }
    pub fn set_ride_tune(&mut self, v: f32) {
        for ride in [&mut self.ride, &mut self.breaks.cymbals.ride] {
            ride.set_tune(v);
        }
    }
    pub fn set_ride_decay(&mut self, v: f32) {
        for ride in [&mut self.ride, &mut self.breaks.cymbals.ride] {
            ride.set_decay(v);
        }
    }
    pub fn set_drive(&mut self, v: f32) {
        self.drive_target = knob(self.drive_target, v);
    }
    pub fn set_tone(&mut self, v: f32) {
        self.tone_target = knob(self.tone_target, v);
    }
}
