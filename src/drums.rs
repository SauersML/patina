// The rhythm section: a TR-909 voice board, circuit-modeled, living INSIDE
// the instrument — same volt conventions, same output bus, same effects,
// same power supply as the keyboard voices.
//
// What the 909's analog voices actually are (service notes, sheets 2-4):
//
//   BASS DRUM   A bridged-T resonator (the "shell") kicked by the trigger
//               pulse, with a transistor pulling the bridge to sweep the
//               pitch down over the first tens of milliseconds, a separate
//               ATTACK click path, and a diode/transistor waveshaper that
//               clips the hottest early cycles into the "knock".
//   SNARE       TWO triangle-core oscillators tuned a fixed ~1.47 apart
//               (~180 Hz and ~265 Hz — the cap ratio C69 0.01µF : C71
//               0.0068µF, a deliberate non-harmonic pair) plus a noise path
//               with its own filter and envelope; TUNE moves both shells,
//               SNAPPY is the noise VCA.
//   RIM SHOT    A stack of bridged-T resonators rung hard for milliseconds
//               and clipped — all attack, no body.
//   HAND CLAP   Noise through a ~1 kHz band-pass, gated by a multi-pulse
//               retrigger envelope (the "flam" of many palms) into a longer
//               reverb-tail envelope.
//   HI-HATS     On the hardware these are 6-bit ROM samples — the one part
//               of the 909 everyone agrees sounds "mid". Per the brief we
//               DON'T sample: the hats here are a six-oscillator metal bank
//               (the 808/606 lineage) pushed through the 909's own analog
//               post-processing — steep high-pass, VCA, and the shared
//               choke between closed and open — with a METAL knob to blend
//               the clangy bank against pure filtered noise.
//   (Toms and the sequencer are deliberately omitted; songs and MIDI are
//   the sequencer.)
//
// Modern extensions, added AFTER the stock circuit at each point where a
// techno engineer actually mods or gains-stages the machine:
//   - per-voice DRIVE on the kick (clean sine-wave sub through stock knock
//     into full transistor overdrive — the 909's narrow middle ground
//     widened in both directions)
//   - SWEEP depth control on the kick's pitch envelope (stock at center)
//   - DECAY ranges extended past the panel stops (rumble-length kicks,
//     gated-short snares)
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
// range extensions and the hat metal bank are labeled CHOICE.

use crate::adaa::AdaaTanh;
use crate::hpf::HighPassLadder;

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

/// The six voices on the board.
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
}

impl DrumVoice {
    /// Panel order: the LED row, and the index of `activity()`.
    pub const ALL: [DrumVoice; 6] = [
        DrumVoice::Kick,
        DrumVoice::Snare,
        DrumVoice::Rim,
        DrumVoice::Clap,
        DrumVoice::ClosedHat,
        DrumVoice::OpenHat,
    ];

    /// The reserved bottom sliver, chromatically from C-2 (note 0). NOT
    /// the panel order — the sliver runs kick, rim, snare so the two
    /// hands fall where a player expects. `LOW_DRUM_LAST` and the low
    /// half of `for_note` are both read off this array.
    const LOW_SLIVER: [DrumVoice; 6] = [
        DrumVoice::Kick,
        DrumVoice::Rim,
        DrumVoice::Snare,
        DrumVoice::Clap,
        DrumVoice::ClosedHat,
        DrumVoice::OpenHat,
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
            42 | 44 => DrumVoice::ClosedHat,
            46 => DrumVoice::OpenHat,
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
            DrumVoice::ClosedHat => 42, // F#1 (44 pedal hat accepted too)
            DrumVoice::OpenHat => 46,   // A#1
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
        }
    }
}

/// The board also owns a sliver at the very bottom of MIDI: six semitones
/// from C-2 (note 0) up. Hosts aimed at software instruments — Logic above
/// all — hide MIDI channel selection entirely, so "put the drums on channel
/// 10" is not something a user can actually do there. These notes sit below
/// anything playable, so the board stays reachable on ANY channel without
/// costing the keyboard a single usable key.
///     C-2 kick · C#-2 rim · D-2 snare · D#-2 clap · E-2 closed · F-2 open
pub const LOW_DRUM_LAST: u8 = (DrumVoice::LOW_SLIVER.len() - 1) as u8;

/// Is this one of the reserved bottom-of-range drum notes?
pub fn is_low_drum_note(note: u8) -> bool {
    note <= LOW_DRUM_LAST
}

/// Drum names for the song DSL (`track beat kit=909`): BD SD RS CP CH OH.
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
/// Zero selects the stock 909 dual-RC discharge (4 ms / 45 ms).
pub const SWEEP_TIME_MAX: f32 = 2.0;

/// A voice LEVEL knob: a linear gain from silence to LEVEL_MAX. The panel
/// level of 1 is the stock board's full level; the range above it (to
/// +12 dB) is the desk channel's trim, there so a rim or clap can be
/// brought up against the kick. Same NaN rule as `knob`.
pub const LEVEL_MAX: f32 = 4.0;

/// The hats' level reaches four times further: +24 dB over the panel's
/// full level of 1. A closed hat is a 20-50 ms burst above 6 kHz, so
/// matching the kick's PEAK leaves it far quieter to the ear: at
/// LEVEL_MAX it peaked 1 dB under a default kick but its hit carried
/// 13 dB less K-weighted energy (the loudness measure, over the hit's
/// first 100 ms). At 16 the closed hat is within about 1 dB of the kick
/// and the open hat has room above it.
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

// ---------------------------------------------------------------------------
// Bass drum
// ---------------------------------------------------------------------------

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

/// The 909 kick: a swept, kicked resonator into a waveshaper into a VCA.
///
/// The shell is modeled as the ringing mode of the bridged-T (a damped
/// sinusoid whose instantaneous frequency follows the pitch-envelope
/// transistor). Two RC discharges shape the sweep, as on the board: a fast
/// one (the "impact", ~4 ms) and a slower settling one (~45 ms). The
/// waveshaper AFTER the resonator is what turns the hottest early cycles
/// into the knock — by the tail the level has fallen out of the diode
/// knee and the sub ring is nearly pure. DRIVE moves the operating point:
/// below stock the shaper barely engages (clean deep sub the hardware
/// can't quite do), above stock every cycle folds (distorted techno kick).
struct Kick {
    sample_rate: f32,
    phase: f32,
    amp: f32, // shell envelope, 0..1
    amp_coef: f32,
    sweep_fast: f32, // pitch-envelope caps, 0..1 each
    sweep_slow: f32,
    sweep_x: f32, // continuous glide progress, 0..1 (1 = landed)
    click: f32, // click resonator envelope
    beater: [Ring; 3],
    felt_lp: f32,
    felt_seed: u32,
    accent: f32,  // trigger voltage this hit, 0..1
    t_since: f32, // seconds since trigger (for the short anti-thump ramp)
    shaper: AdaaTanh,
    // Panel
    level: f32,
    tune: f32,
    attack: f32,
    decay: f32,
    sweep: f32,
    sweep_time: f32,  // seconds; 0 = stock 909 dual-RC (4 ms / 45 ms)
    sweep_curve: f32, // -1..1; 0 = linear in octaves
    sweep_power: f32, // cached curve_power(sweep_curve)
    drive: f32,
}

impl Kick {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phase: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            sweep_fast: 0.0,
            sweep_slow: 0.0,
            sweep_x: 1.0,
            click: 0.0,
            beater: [Ring::default(); 3],
            felt_lp: 0.0,
            felt_seed: 0x4daf_7183,
            accent: 0.0,
            t_since: 1.0,
            shaper: AdaaTanh::new(),
            level: 0.8,
            tune: 0.35,
            attack: 0.5,
            decay: 0.45,
            sweep: 0.5,
            sweep_time: 0.0,
            sweep_curve: 0.0,
            sweep_power: 1.0,
            drive: 0.25,
        }
    }

    fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        // The trigger pulse dumps into the bridged-T: the ring restarts
        // from a defined phase every hit — the 909's machine-tight attack
        // (unlike an 808 rung mid-swing)
        self.phase = 0.0;
        self.amp = 0.55 + 0.45 * self.accent;
        // Decay: stock panel spans ~0.1 s to ~0.5 s of T60; the top half
        // of our extended knob stretches to 2.5 s (CHOICE: rumble kicks)
        let t60 = 0.10 * 25.0f32.powf(self.decay);
        self.amp_coef = rc_coef(t60 / 6.91, self.sample_rate);
        self.sweep_fast = 1.0;
        self.sweep_slow = 1.0;
        self.sweep_x = 0.0;
        // Click path: the attack knob's transient burst. Quadratic in the
        // accent so ghost kicks are nearly clickless — low stick energy
        // excites the shell, not the beater snap. This is what lets a
        // velocity-ramped kick figure read as a player easing off.
        self.click = self.attack * (0.12 + 0.88 * self.accent * self.accent);
        // Drum head flexure, shell knock, then a much shorter beater mode.
        // These and the wire modes below are voicing choices, not claims
        // about the circuit. Low orders scale with the shell tuning.
        let base = 42.0 * (88.0f32 / 42.0).powf(self.tune);
        self.beater = [
            Ring::new(self.sample_rate, base * 2.14, 0.081),
            Ring::new(self.sample_rate, base * 4.23, 0.041),
            Ring::new(self.sample_rate, 840.0 + 320.0 * self.accent, 0.014),
        ];
        for mode in &mut self.beater {
            mode.step(self.click);
        }
        self.felt_lp = 0.0;
        self.t_since = 0.0;
    }

    #[inline]
    fn render(&mut self) -> f32 {
        if self.amp < 1e-5 && self.click < 1e-5 {
            return 0.0;
        }
        self.t_since += 1.0 / self.sample_rate;

        // Shell frequency. On the board the resonator is a twin-T tank
        // (C1 0.068 µF) whose charge current is set by TUNE (VR2 100 kΩ(A))
        // through C9 0.33 µF — the cap Roland enlarged from 0.22 µF after
        // S/N 381500 "for expanding the TUNE range" (SCHEMATIC, Change
        // Information). No absolute Hz is printed, so the ~42–88 Hz span is
        // DERIVED (measured 909 fundamental, trimmed by ear). The two
        // pitch-envelope discharges ride on top; SWEEP scales their depth
        // (0.5 = stock). The 4 ms / 45 ms pair is DERIVED, bracketed by the
        // documented accent/trigger envelope shapes F1–F3 (2–4.5 ms attack,
        // 5–25 ms total, service notes sheet 3).
        let f0 = 42.0 * (88.0f32 / 42.0).powf(self.tune);
        let f = if self.sweep_time <= 0.0 {
            let depth = self.sweep * 2.0; // 0.5 -> 1.0 = stock depths
            self.sweep_fast *= rc_coef(0.004, self.sample_rate);
            self.sweep_slow *= rc_coef(0.045, self.sample_rate);
            f0 * (1.0 + depth * (2.2 * self.sweep_fast + 0.55 * self.sweep_slow))
        } else if self.sweep_x < 1.0 {
            // Continuous octave-space pitch glide (CHOICE): starts 4 * sweep
            // octaves above f0 (0..4 octaves = 1x..16x; 0.5 = 2 oct = 4x,
            // matching stock 3.75x within a semitone) and lands cleanly on f0
            // after sweep_time seconds along (1 - x)^power, then holds f0.
            let off = 4.0 * self.sweep * (1.0 - self.sweep_x).powf(self.sweep_power);
            let inc = 1.0 / (self.sweep_time.max(1e-4) * self.sample_rate);
            self.sweep_x = (self.sweep_x + inc).min(1.0);
            (f0 * off.exp2()).min(0.45 * self.sample_rate)
        } else {
            f0
        };

        self.phase += f / self.sample_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.amp *= self.amp_coef;
        // A ~0.4 ms rise so the VCA doesn't step (the hardware trigger
        // shaping does the same); the audible snap comes from the click
        let ramp = (self.t_since / 0.0004).min(1.0);
        let shell = (self.phase * std::f32::consts::TAU).sin() * self.amp * ramp;

        // The beater is a short, filtered scrape on the head, not the
        // same 1.7 kHz sine ping every time. A hard hit reveals more edge.
        self.click *= rc_coef(0.0021, self.sample_rate);
        let knock = 0.39 * self.beater[0].step(0.0)
            + 0.32 * self.beater[1].step(0.0)
            + 0.22 * self.beater[2].step(0.0);
        let felt = white(&mut self.felt_seed);
        self.felt_lp += (1.0 - rc_coef(0.00009, self.sample_rate)) * (felt - self.felt_lp);
        let click = (knock + self.felt_lp * self.click * (0.6 + self.accent)) * ramp;

        // Waveshaper: DRIVE sets how far into the diode/transistor curve
        // the shell swings. Accent-hot hits push deeper (SCHEMATIC: the
        // accent voltage raises the level INTO the shaper, not after it).
        // Slight positive bias -> even harmonics, like the single-ended
        // stage; the bias is removed after so no DC reaches the VCA.
        let gain = 0.55 * 16.0f32.powf(self.drive) * (0.8 + 0.4 * self.accent);
        let x = (shell + click * 0.7) * gain + 0.06 * gain.min(3.0);
        let shaped = self.shaper.process(x) - (0.06 * gain.min(3.0)).tanh();

        // Back to volts; makeup keeps DRIVE about character, not loudness
        let v = shaped * 8.0 / gain.max(1.0).sqrt() / gain.min(1.0).max(0.25);
        v * self.level * performance_gain(self.accent)
    }
}

// ---------------------------------------------------------------------------
// Snare drum
// ---------------------------------------------------------------------------

/// Snare shell frequency ratio. The two triangle-core VCOs (IC37/IC38 on
/// the voicing board) run at f2/f1 = C69/C71 = 0.01 µF / 0.0068 µF = 1.47,
/// with equal 100 kΩ integrator resistors (R269/R273) so oscillation
/// frequency tracks 1/C (SCHEMATIC, TR-909 service notes sheet 3 /
/// voicing board PCB 2291084903). VCO-1 (larger cap) is the lower tone.
const SNARE_SHELL_RATIO: f32 = 0.01 / 0.0068; // = 1.4706…

/// Lower-shell frequency at panel-center TUNE (DERIVED: within the service
/// tolerance of the documented ~180 Hz VCO-1 fundamental; the upper shell
/// then lands at ~265 Hz via SNARE_SHELL_RATIO).
const SNARE_SHELL_BASE_HZ: f32 = 150.0;

/// Two detuned shells plus a filtered, enveloped noise path.
struct Snare {
    sample_rate: f32,
    phase1: f32,
    phase2: f32,
    head: [Ring; 3],
    wires: [Ring; 3],
    wire_rise: f32,
    amp: f32,
    amp_coef: f32,
    rise: f32,
    stroke: usize,
    bend: f32, // onset pitch bend cap
    noise_env: f32,
    noise_coef: f32,
    noise_lp: f32,
    noise_hp: f32,
    accent: f32,
    shaper: AdaaTanh,
    level: f32,
    tune: f32,
    tone: f32,
    snappy: f32,
    decay: f32,
}

impl Snare {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phase1: 0.0,
            rise: 0.0,
            stroke: 0,
            phase2: 0.31,
            head: [Ring::default(); 3],
            wires: [Ring::default(); 3],
            wire_rise: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            bend: 0.0,
            noise_env: 0.0,
            noise_coef: 0.0,
            noise_lp: 0.0,
            noise_hp: 0.0,
            accent: 0.0,
            shaper: AdaaTanh::new(),
            level: 0.75,
            tune: 0.4,
            tone: 0.5,
            snappy: 0.6,
            decay: 0.5,
        }
    }

    fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        self.phase1 = 0.0;
        // Small, repeatable strike-position differences on rolls; keep
        // the shell frequencies fixed and the first hit at nominal phase.
        self.phase2 = [0.31, 0.277, 0.339, 0.294, 0.322][self.stroke];
        self.stroke = (self.stroke + 1) % 5;
        self.rise = 0.0;
        self.wire_rise = 0.0;
        let sr = self.sample_rate;
        let f0 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * self.tune);
        let decay = 0.75 + 0.50 * self.decay;
        self.head = [
            Ring::new(sr, 2.14 * f0, 0.087 * decay),
            Ring::new(sr, 2.65 * f0, 0.060 * decay),
            Ring::new(sr, 3.60 * f0, 0.038 * decay),
        ];
        let contact = self.phase2 - 0.31;
        for (mode, weight) in self.head.iter_mut().zip([0.40 + contact, 0.31, 0.24 - contact]) {
            mode.step(weight * (0.36 + self.accent * 0.64));
        }
        self.wires = [
            Ring::new(sr, 1180.0, 0.011),
            Ring::new(sr, 2190.0, 0.007),
            Ring::new(sr, 3670.0, 0.005),
        ];
        self.amp = 0.55 + 0.45 * self.accent;
        // Shell T60 ~60..180 ms across the extended decay knob
        let t60 = 0.06 + 0.12 * self.decay;
        self.amp_coef = rc_coef(t60 / 6.91, self.sample_rate);
        self.bend = 0.50 + 0.50 * self.accent;
        self.noise_env = (0.5 + 0.5 * self.accent) * self.snappy;
        // Noise T60 ~90..420 ms
        let noise_t60 = 0.09 + 0.33 * self.decay;
        self.noise_coef = rc_coef(noise_t60 / 6.91, self.sample_rate);
    }

    #[inline]
    fn render(&mut self, noise: f32) -> f32 {
        if self.amp < 1e-5 && self.noise_env < 1e-5 {
            return 0.0;
        }
        // Shells: two triangle-core VCOs whose ratio is fixed by the timing
        // caps (SNARE_SHELL_RATIO = C69/C71 = 1.47, SCHEMATIC). Lower shell
        // ~180 Hz at panel center, upper ~265 Hz; TUNE (VR6 10 kΩ(B)) moves
        // both together. The CV generator (IC35/IC36) bends the charge rate
        // of C69 for ~20 ms after the trigger — the IC36 pitch pulse is a
        // 2 ms spike decaying over ~20 ms (SCHEMATIC, sheet 3) — which is
        // the 909 snare's onset "doip".
        self.bend *= rc_coef(0.006, self.sample_rate); // τ≈6 ms -> ~20 ms bend
        let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * self.tune) * (1.0 + 0.34 * self.bend);
        let f2 = f1 * SNARE_SHELL_RATIO;
        self.phase1 += f1 / self.sample_rate;
        self.phase1 -= self.phase1.floor();
        self.phase2 += f2 / self.sample_rate;
        self.phase2 -= self.phase2.floor();
        self.amp *= self.amp_coef;
        let shell = ((self.phase1 * std::f32::consts::TAU).sin()
            + 0.6 * (self.phase2 * std::f32::consts::TAU).sin())
            * self.amp;

        // Noise path: fixed ~400 Hz high-pass, TONE sets the low-pass
        // (dark 1.8 kHz .. open 10 kHz, log taper like the pot).
        // The accent rides the effective tone: a ghost hit carries less
        // stick energy, so its crack is darker as well as quieter. This
        // velocity->brightness coupling is what makes fading rolls and
        // ghost notes read as a drummer instead of a level knob.
        self.noise_env *= self.noise_coef;
        let tone_eff = self.tone * (0.5 + 0.5 * self.accent);
        let lp_fc = 1800.0 * (10000.0f32 / 1800.0).powf(tone_eff);
        let lp_k = 1.0 - (-std::f32::consts::TAU * lp_fc / self.sample_rate).exp();
        self.noise_lp += lp_k * (noise - self.noise_lp);
        let hp_k = 1.0 - (-std::f32::consts::TAU * 400.0 / self.sample_rate).exp();
        self.noise_hp += hp_k * (self.noise_lp - self.noise_hp);
        // The loose wires respond to head motion after the initial wood
        // attack. Weight their ringing separately from broadband rattle.
        self.wire_rise += (1.0 - self.wire_rise) * (1.0 - rc_coef(0.0018, self.sample_rate));
        let body = self.head[0].step(0.0) + self.head[1].step(0.0) + self.head[2].step(0.0);
        let brush = self.noise_lp - self.noise_hp;
        let feed = brush * (0.38 + 0.62 * shell.abs().min(1.0)) * (48000.0 / self.sample_rate).sqrt();
        let shimmer = self.wires[0].step(feed) + self.wires[1].step(feed) + self.wires[2].step(feed);
        let snap = (brush * 0.82 + shimmer * 0.092) * self.noise_env * self.wire_rise;

        // TONE also sets how hard the shells hit the shaper (the knob
        // feeds both dividers on the board): dark = round, up = crack.
        // Uses the accent-scaled tone so soft hits stay round.
        let gain = 0.91 + 1.12 * tone_eff + 0.30 * self.accent;
        // The upper shell starts off phase. A finite stick contact avoids
        // stepping straight to that displacement, particularly on flams.
        let contact = 0.0011 - 0.00065 * self.accent;
        self.rise = (self.rise + 1.0 / (contact * self.sample_rate)).min(1.0);
        let shaped = self.shaper.process((shell * 0.72 + body + snap * 1.35) * gain * self.rise);
        shaped * 6.0 / gain.sqrt() * self.level * performance_gain(self.accent)
    }
}

// ---------------------------------------------------------------------------
// Rim shot
// ---------------------------------------------------------------------------

/// Three bridged-T resonators rung for milliseconds and clipped hard.
struct Rim {
    sample_rate: f32,
    phases: [f32; 3],
    amps: [f32; 3],
    coefs: [f32; 3],
    accent: f32,
    shaper: AdaaTanh,
    level: f32,
    tune: f32,
}

/// Rim modes: (frequency Hz, relative level, T60 s). On the board the rim
/// is three multiple-feedback band-passes (IC48b/IC49a/IC49b), each rung by
/// the trigger, diode-clipped (D91/D92), then high-passed. Centers derived
/// from their timing caps via f0 = 1/(2π·C·√(Rin·Rfb)) (SCHEMATIC, voicing
/// board PCB 2291084903):
///   F2  C=0.027 µF, Rin=2.2 k, Rfb=330 k -> ~219 Hz
///   F1  C=0.010 µF, Rin=2.2 k, Rfb=470 k -> ~496 Hz
///   F3  C=0.0047 µF, Rin=2.2 k, Rfb=470 k -> ~1054 Hz
/// Relative levels and the (short, all-transient) T60s are DERIVED.
const RIM_MODES: [(f32, f32, f32); 3] = [
    (220.0, 1.0, 0.040),
    (500.0, 0.85, 0.032),
    (1020.0, 0.5, 0.022),
];

impl Rim {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phases: [0.0; 3],
            amps: [0.0; 3],
            coefs: [0.0; 3],
            accent: 0.0,
            shaper: AdaaTanh::new(),
            level: 0.7,
            tune: 0.5,
        }
    }

    fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        for (i, (_, lvl, t60)) in RIM_MODES.iter().enumerate() {
            self.phases[i] = 0.0;
            self.amps[i] = lvl * (0.6 + 0.4 * self.accent) * [0.68, 1.0, 0.82][i];
            self.coefs[i] = rc_coef(t60 * [1.26, 1.3, 0.76][i] / 6.91, self.sample_rate);
        }
    }

    #[inline]
    fn render(&mut self) -> f32 {
        if self.amps[0] < 1e-5 {
            return 0.0;
        }
        let tune_mult = 0.8 + 0.4 * self.tune;
        let mut sum = 0.0;
        for (i, (f, _, _)) in RIM_MODES.iter().enumerate() {
            self.phases[i] += f * tune_mult / self.sample_rate;
            self.phases[i] -= self.phases[i].floor();
            self.amps[i] *= self.coefs[i];
            sum += (self.phases[i] * std::f32::consts::TAU).sin() * self.amps[i];
        }
        // Only dig into the diodes for accents; a tap has a hollow center.
        let shaped = self.shaper.process(sum * (0.68 + 0.73 * self.accent));
        shaped * 5.0 * self.level * performance_gain(self.accent)
    }
}

// ---------------------------------------------------------------------------
// Hand clap
// ---------------------------------------------------------------------------

/// Band-passed noise through the flam envelope. On the board an AN6912
/// quad comparator (IC29) wired as an RC relaxation oscillator emits a
/// short burst of pulses that gate a BA662 OTA (IC30); a separate longer
/// RC (C65 0.47 µF / R225 1 M) supplies the reverb tail (SCHEMATIC, sheet
/// 3). Here: a burst generator retriggers the fast discharge every ~10 ms
/// (three palms, DERIVED from the documented ~8–10 ms pulse spacing), then
/// hands off to the longer "room" tail.
struct Clap {
    sample_rate: f32,
    t: f32, // seconds since trigger
    burst: f32,
    tail: f32,
    tail_coef: f32,
    bursts_left: u32,
    next_burst: f32,
    // Two-pole resonant band-pass state (Chamberlin SVF at ~1.1 kHz)
    svf_band: f32,
    svf_low: f32,
    air: Ring,
    accent: f32,
    level: f32,
    decay: f32,
}

impl Clap {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            t: 1.0,
            burst: 0.0,
            tail: 0.0,
            tail_coef: 0.0,
            bursts_left: 0,
            next_burst: 0.0,
            svf_band: 0.0,
            svf_low: 0.0,
            air: Ring::new(sample_rate, 2260.0, 0.0035),
            accent: 0.0,
            level: 0.75,
            decay: 0.5,
        }
    }

    fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        self.t = 0.0;
        self.burst = 0.7 + 0.3 * self.accent;
        self.bursts_left = 2; // two RETRIGGERS after the first palm (3 total)
        self.next_burst = 0.010;
        self.tail = 0.0;
        // Tail T60 ~90..500 ms across the knob (stock sits mid)
        let t60 = 0.09 + 0.41 * self.decay;
        self.tail_coef = rc_coef(t60 / 6.91, self.sample_rate);
    }

    #[inline]
    fn render(&mut self, noise: f32) -> f32 {
        if self.burst < 1e-5 && self.tail < 1e-5 && self.bursts_left == 0 {
            return 0.0;
        }
        self.t += 1.0 / self.sample_rate;

        // The retrigger sawtooth: every ~10 ms the fast discharge restarts
        if self.bursts_left > 0 && self.t >= self.next_burst {
            self.burst = 0.7 + 0.3 * self.accent;
            self.bursts_left -= 1;
            self.next_burst += 0.010;
            if self.bursts_left == 0 {
                // Hand-off: the room tail begins where the flam ends
                self.tail = 0.55 * (0.7 + 0.3 * self.accent);
            }
        }
        self.burst *= rc_coef(0.007, self.sample_rate);
        self.tail *= self.tail_coef;
        // The third palm excites the room; it need not be the loudest.
        let env = self.burst * (if self.bursts_left == 0 { 0.72 } else { 1.0 }) + self.tail;

        // Band-pass ~1.1 kHz, Q ~ 2 (Chamberlin SVF, stable at this fc)
        let f = 2.0 * (std::f32::consts::PI * 1100.0 / self.sample_rate).sin();
        let q = 0.5; // 1/Q
        self.svf_low += f * self.svf_band;
        let high = noise - self.svf_low - q * self.svf_band;
        self.svf_band += f * high;

        let air = self.air.step(noise) * (48000.0 / self.sample_rate).sqrt();
        (self.svf_band * 0.82 + air * 0.054) * env * 6.3 * self.level * performance_gain(self.accent)
    }
}

// ---------------------------------------------------------------------------
// Hi-hats (the creative section: metal bank, 909 post-processing)
// ---------------------------------------------------------------------------

/// Six-oscillator metal bank -> steep high-pass -> two VCAs (closed/open)
/// with the hardware's choke: a closed hit slams the open VCA shut.
///
/// The bank frequencies are inharmonic on purpose (no two share a small
/// integer ratio), so their sum beats into the dense clangy spectrum that
/// reads as "cymbal" once everything below ~5 kHz is thrown away. METAL
/// blends the bank against plain white noise: 1.0 is all bank (606-like
/// ping), 0.0 is all noise (softer, tape-ish), the default sits mostly
/// metal. All CHOICE by design — this replaces the 909's ROMs.
struct Hats {
    sample_rate: f32,
    phases: [f32; 6],
    rng: u32,
    hpf: HighPassLadder,
    /// Post one-pole high-pass (~2.5 kHz): the board's coupling caps into
    /// the VCA add another corner on top of the swept ladder, and the
    /// bank's fundamentals must be gone-gone, not just -60 dB.
    post_hp: f32,
    lp: f32, // gentle top rolloff so the bank doesn't saw at the ear
    ch_env: f32,
    ch_coef: f32,
    oh_env: f32,
    oh_coef: f32,
    oh_fast: f32, // the open hat's initial transient stage
    accent_ch: f32,
    accent_oh: f32,
    level: f32,
    tune: f32,
    metal: f32,
    ch_decay: f32,
    oh_decay: f32,
}

/// The bank (Hz at TUNE center). Chosen inharmonic, dense above 300 Hz;
/// the HPF keeps only their beating upper structure.
const HAT_BANK: [f32; 6] = [325.7, 447.8, 615.6, 812.3, 1214.9, 1618.2];

impl Hats {
    fn new(sample_rate: f32) -> Self {
        let mut hpf = HighPassLadder::new(sample_rate);
        hpf.set_cutoff(5200.0);
        Self {
            sample_rate,
            phases: [0.13, 0.41, 0.71, 0.02, 0.55, 0.87],
            rng: 0x9E37_79B1,
            hpf,
            post_hp: 0.0,
            lp: 0.0,
            ch_env: 0.0,
            ch_coef: 0.0,
            oh_env: 0.0,
            oh_coef: 0.0,
            oh_fast: 0.0,
            accent_ch: 0.0,
            accent_oh: 0.0,
            level: 0.7,
            tune: 0.5,
            metal: 0.65,
            ch_decay: 0.35,
            oh_decay: 0.5,
        }
    }

    fn trigger_closed(&mut self, vel: f32) {
        self.accent_ch = accent_of(vel);
        self.ch_env = (0.6 + 0.4 * self.accent_ch) * performance_gain(self.accent_ch);
        // CH T60 ~25..140 ms
        let t60 = 0.025 + 0.115 * self.ch_decay;
        self.ch_coef = rc_coef(t60 / 6.91, self.sample_rate);
        // THE CHOKE: the closed stick chokes the open hat's VCA (shared
        // envelope hardware on the board) — the disco "tss-t"
        if self.oh_env > 1e-4 {
            self.oh_coef = rc_coef(0.008 / 6.91, self.sample_rate);
        }
    }

    fn trigger_open(&mut self, vel: f32) {
        self.accent_oh = accent_of(vel);
        self.oh_env = (0.55 + 0.45 * self.accent_oh) * performance_gain(self.accent_oh);
        self.oh_fast = 0.5;
        // OH T60 ~0.15..1.0 s
        let t60 = 0.15 + 0.85 * self.oh_decay;
        self.oh_coef = rc_coef(t60 / 6.91, self.sample_rate);
    }

    #[inline]
    fn render(&mut self) -> f32 {
        if self.ch_env < 1e-5 && self.oh_env < 1e-5 {
            return 0.0;
        }
        // Band-limit each edge before the steep hat filter: a digital
        // discontinuity otherwise folds into the very band we keep.
        #[inline]
        fn edge(t: f32, dt: f32) -> f32 {
            if t < dt {
                -(1.0 - t / dt).powi(2)
            } else if t > 1.0 - dt {
                (1.0 + (t - 1.0) / dt).powi(2)
            } else {
                0.0
            }
        }
        let tune_mult = 0.75 + 0.6 * self.tune;
        let mut bank = 0.0;
        for (i, f) in HAT_BANK.iter().enumerate() {
            let dt = f * tune_mult / self.sample_rate;
            let t = (self.phases[i] + dt).fract();
            self.phases[i] = t;
            let square = if t < 0.5 { 1.0 } else { -1.0 };
            bank += square + edge(t, dt) - edge((t + 0.5).fract(), dt);
        }
        bank /= 6.0;
        let noise = white(&mut self.rng);
        let source = bank * self.metal + noise * (1.0 - self.metal);

        // 909 post-processing: steep high-pass (TUNE rides the corner),
        // then the two VCAs off the shared source
        self.hpf.set_cutoff(5200.0 * (0.7 + 0.6 * self.tune));
        let bright = self.hpf.process(source);
        let hp_k = 1.0 - (-std::f32::consts::TAU * 2500.0 / self.sample_rate).exp();
        self.post_hp += hp_k * (bright - self.post_hp);
        let bright = bright - self.post_hp;
        // Top rolloff rides the accent: soft hats are duller, not just
        // quieter — same stick-energy physics as the snare coupling.
        // A dead open hat must not keep a soft closed hat bright forever.
        let acc = (self.ch_env * self.accent_ch + self.oh_env * self.accent_oh)
            / (self.ch_env + self.oh_env).max(1e-9);
        // After the stick transient the diffuse metal wash is darker.
        let glint = (self.ch_env + self.oh_fast * 2.0).min(1.0);
        let lp_fc = (8200.0 + 5000.0 * glint) * (0.43 + 0.57 * acc);
        let lp_k = 1.0 - (-std::f32::consts::TAU * lp_fc / self.sample_rate).exp();
        self.lp += lp_k * (bright - self.lp);

        self.ch_env *= self.ch_coef;
        self.oh_env *= self.oh_coef;
        // The open hat's two-stage decay: a fast sizzle settling into the
        // long ring (audible on every 909 record's off-beat)
        self.oh_fast *= rc_coef(0.030, self.sample_rate);
        let env = self.ch_env + self.oh_env * (1.0 + self.oh_fast);

        self.lp * env * 6.65 * self.level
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
        Self {
            sample_rate,
            kick: Kick::new(sample_rate),
            snare: Snare::new(sample_rate),
            rim: Rim::new(sample_rate),
            clap: Clap::new(sample_rate),
            hats: Hats::new(sample_rate),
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
        }
    }

    /// Kit board `index` (one per kit track). Board 0 is exactly `new`;
    /// every further board draws its own noise, as a second machine's
    /// shift registers would, so two kits striking together thicken
    /// rather than stack one sample-identical hit.
    pub fn board(sample_rate: f32, index: usize) -> Self {
        let mut board = Self::new(sample_rate);
        if index > 0 {
            let n = index as u32;
            board.noise_rng = crate::rng::seed(board.noise_rng.wrapping_add(n));
            board.hats.rng = crate::rng::seed(board.hats.rng.wrapping_add(n));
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
        match voice {
            DrumVoice::Kick => self.kick.trigger(velocity),
            DrumVoice::Snare => self.snare.trigger(velocity),
            DrumVoice::Rim => self.rim.trigger(velocity),
            DrumVoice::Clap => self.clap.trigger(velocity),
            DrumVoice::ClosedHat => self.hats.trigger_closed(velocity),
            DrumVoice::OpenHat => self.hats.trigger_open(velocity),
        }
    }

    /// This voice's momentary VCA level, 0..1 — the truth behind one pad.
    pub fn voice_env(&self, voice: DrumVoice) -> f32 {
        match voice {
            DrumVoice::Kick => (self.kick.amp + self.kick.click).min(1.0),
            DrumVoice::Snare => self.snare.amp.max(self.snare.noise_env),
            DrumVoice::Rim => self.rim.amps[0],
            DrumVoice::Clap => (self.clap.burst + self.clap.tail).min(1.0),
            DrumVoice::ClosedHat => self.hats.ch_env,
            DrumVoice::OpenHat => self.hats.oh_env,
        }
    }

    /// Momentary per-voice envelope levels for the panel pads — they glow
    /// with the actual VCA state, the same truth the LEDs on a hardware
    /// panel report. Indexed by `DrumVoice::pad_index`, and BUILT from
    /// `DrumVoice::ALL`, so a caller cannot pair a pad with the wrong
    /// voice's envelope.
    pub fn activity(&self) -> [f32; 6] {
        DrumVoice::ALL.map(|v| self.voice_env(v))
    }

    /// True while any voice is still audibly ringing.
    pub fn is_active(&self) -> bool {
        self.kick.amp > 1e-4
            || self.kick.click > 1e-4
            || self.snare.amp > 1e-4
            || self.snare.noise_env > 1e-4
            || self.rim.amps[0] > 1e-4
            || self.clap.burst > 1e-4
            || self.clap.tail > 1e-4
            || self.hats.ch_env > 1e-4
            || self.hats.oh_env > 1e-4
    }

    /// One sample of the whole board, in volts, placed on a narrow stereo
    /// image (kick and snare dead center like every techno mix; the small
    /// voices just off-axis, as if the board's individual outs were panned
    /// at the desk).
    pub fn render_next(&mut self) -> (f32, f32) {
        let noise = white(&mut self.noise_rng);

        let bd = self.kick.render();
        let sd = self.snare.render(noise);
        let rs = self.rim.render();
        let cp = self.clap.render(noise);
        let hh = self.hats.render();

        // Equal-power-ish constant pans (CHOICE, desk layout)
        let mut l = bd + sd + rs * 0.62 + cp * 0.44 + hh * 0.46;
        let mut r = bd + sd + rs * 0.38 + cp * 0.56 + hh * 0.54;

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

    pub fn set_bd_level(&mut self, v: f32) {
        self.kick.level = level_knob(self.kick.level, v);
    }
    pub fn set_bd_tune(&mut self, v: f32) {
        self.kick.tune = knob(self.kick.tune, v);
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
        self.kick.drive = knob(self.kick.drive, v);
    }
    pub fn set_sd_level(&mut self, v: f32) {
        self.snare.level = level_knob(self.snare.level, v);
    }
    pub fn set_sd_tune(&mut self, v: f32) {
        self.snare.tune = knob(self.snare.tune, v);
    }
    pub fn set_sd_tone(&mut self, v: f32) {
        self.snare.tone = knob(self.snare.tone, v);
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
    pub fn set_drive(&mut self, v: f32) {
        self.drive_target = knob(self.drive_target, v);
    }
    pub fn set_tone(&mut self, v: f32) {
        self.tone_target = knob(self.tone_target, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn render(dm: &mut DrumMachine, n: usize) -> Vec<f32> {
        (0..n).map(|_| dm.render_next().0).collect()
    }

    /// Energy of a hit as heard: ITU-R BS.1770 K-weighting (the LUFS
    /// filter: a +4 dB shelf above 1.5 kHz and a 38 Hz high-pass, the
    /// published 48 kHz coefficients), summed over the first 100 ms, in dB.
    fn hit_db(x: &[f32]) -> f64 {
        let biquad = |x: &[f64], b: [f64; 3], a: [f64; 3]| {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
            x.iter()
                .map(|&v| {
                    let y = b[0] * v + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
                    (x2, x1, y2, y1) = (x1, v, y1, y);
                    y
                })
                .collect::<Vec<f64>>()
        };
        let x: Vec<f64> = x[..4800].iter().map(|&v| v as f64).collect();
        let s = biquad(&x, [1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585]);
        let k = biquad(&s, [1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621]);
        10.0 * k.iter().map(|v| v * v).sum::<f64>().log10()
    }

    /// The hats' level reaches a default kick to the ear (K-weighted
    /// energy of the hit), where the other voices' +12 dB left a closed
    /// hat 13 dB under it; and the level is a plain gain all the way up.
    #[test]
    fn hats_level_reaches_the_kick() {
        let hit = |voice: DrumVoice, hh: Option<f32>| {
            let mut dm = DrumMachine::new(SR);
            if let Some(l) = hh {
                dm.set_hh_level(l);
            }
            dm.trigger(voice, 1.0);
            render(&mut dm, 4800)
        };
        let kick = hit_db(&hit(DrumVoice::Kick, None));
        let ch_max = hit(DrumVoice::ClosedHat, Some(HH_LEVEL_MAX));
        let ch_four = hit(DrumVoice::ClosedHat, Some(LEVEL_MAX));
        let (top, four) = (hit_db(&ch_max) - kick, hit_db(&ch_four) - kick);
        assert!(top.abs() < 2.0, "closed hat at {HH_LEVEL_MAX} sits {top:.1} dB from the kick");
        assert!(four < -9.0, "closed hat at {LEVEL_MAX} sits {four:.1} dB from the kick");
        let open = hit_db(&hit(DrumVoice::OpenHat, Some(HH_LEVEL_MAX))) - kick;
        assert!(open > top, "open hat at the top {open:.1} dB, closed {top:.1} dB");
        // a gain, not a drive: 16 is the 4 hit times four, sample for sample
        for (a, b) in ch_max.iter().zip(&ch_four) {
            assert_eq!(*a, b * 4.0);
        }
        let mut dm = DrumMachine::new(SR);
        dm.set_hh_level(100.0);
        assert_eq!(dm.hats.level, HH_LEVEL_MAX);
        dm.set_bd_level(100.0);
        assert_eq!(dm.kick.level, LEVEL_MAX);
    }

    /// Each kit board has one channel, the block collides with nothing
    /// else reserved, and board 0 is the live board's channel.
    #[test]
    fn kit_channels_round_trip_inside_their_own_block() {
        assert_eq!(kit_channel(0), DRUM_CHANNEL);
        for i in 0..MAX_KITS {
            let ch = kit_channel(i);
            assert_eq!(kit_for_channel(ch), Some(i));
            assert_eq!(crate::sampler::slot_for_channel(ch), None);
            assert_ne!(ch, crate::vox::VOX_CHANNEL);
        }
        assert_eq!(kit_for_channel(KIT_CHANNEL_BASE - 1), None);
        assert_eq!(kit_for_channel(crate::sampler::SAMPLER_CHANNEL_BASE), None);
        assert_eq!(kit_for_channel(crate::vox::VOX_CHANNEL), None);
        assert_eq!(kit_for_channel(0), None);
    }

    /// Board 0 is the stock board sample for sample; a further board
    /// draws different noise, so the same snare on two boards differs.
    #[test]
    fn extra_boards_draw_their_own_noise() {
        let snare = |index: usize| {
            let mut dm = DrumMachine::board(SR, index);
            dm.trigger(DrumVoice::Snare, 1.0);
            render(&mut dm, 4800)
        };
        let mut stock = DrumMachine::new(SR);
        stock.trigger(DrumVoice::Snare, 1.0);
        assert_eq!(snare(0), render(&mut stock, 4800));
        assert_ne!(snare(1), snare(0));
        assert_ne!(snare(2), snare(1));
    }

    fn goertzel(samples: &[f32], freq: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, &s) in samples.iter().enumerate() {
            let a = std::f32::consts::TAU * freq * i as f32 / SR;
            re += s * a.cos();
            im += s * a.sin();
        }
        (re * re + im * im).sqrt()
    }

    /// Rising zero crossings in a window — a crude frequency probe.
    fn crossings(samples: &[f32]) -> usize {
        let mut count = 0;
        for w in samples.windows(2) {
            if w[0] <= 0.0 && w[1] > 0.0 {
                count += 1;
            }
        }
        count
    }

    #[test]
    fn kick_pitch_sweeps_down_to_the_tuned_fundamental() {
        let mut dm = DrumMachine::new(SR);
        dm.set_bd_tune(0.35);
        dm.set_bd_drive(0.0);
        dm.trigger_note(36, 1.0);
        let out = render(&mut dm, (0.6 * SR) as usize);
        // Early window (first 15 ms) must run much faster than the tail
        let early = crossings(&out[..(0.015 * SR) as usize]);
        let tail = &out[(0.3 * SR) as usize..(0.5 * SR) as usize];
        let tail_hz = crossings(tail) as f32 / 0.2;
        let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
        assert!(
            (tail_hz - f0).abs() < f0 * 0.15,
            "tail should ring near the tuned fundamental {f0:.0} Hz, got {tail_hz:.0}"
        );
        // 15 ms at f0 would give ~1 crossing; the sweep packs in several
        assert!(
            early >= 2,
            "onset should be swept sharply up: {early} crossings"
        );
    }

    #[test]
    fn kick_decay_knob_spans_punch_to_rumble() {
        let tail_energy = |decay: f32| -> f32 {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_decay(decay);
            dm.trigger_note(36, 1.0);
            let out = render(&mut dm, SR as usize);
            out[(0.5 * SR) as usize..].iter().map(|s| s * s).sum()
        };
        let short = tail_energy(0.0);
        let long = tail_energy(1.0);
        assert!(
            long > short * 100.0,
            "decay range should be dramatic: short={short:.4}, long={long:.4}"
        );
    }

    #[test]
    fn kick_drive_moves_from_clean_sub_to_grit() {
        let h3_ratio = |drive: f32| -> f32 {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_drive(drive);
            dm.set_bd_sweep(0.0); // hold pitch still so bins are clean
            dm.set_bd_attack(0.0);
            dm.set_bd_decay(0.8);
            dm.trigger_note(36, 1.0);
            let out = render(&mut dm, SR as usize);
            let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
            let win = &out[(0.1 * SR) as usize..(0.6 * SR) as usize];
            goertzel(win, 3.0 * f0) / goertzel(win, f0).max(1e-9)
        };
        let clean = h3_ratio(0.0);
        let stock = h3_ratio(0.25);
        let hot = h3_ratio(1.0);
        assert!(
            clean < stock && stock < hot,
            "drive should widen clean->grit monotonically: {clean:.4} / {stock:.4} / {hot:.4}"
        );
        assert!(
            hot > 10.0 * clean.max(1e-6),
            "full drive should be properly dirty"
        );
    }

    #[test]
    fn snare_carries_both_shell_modes_and_snappy_noise() {
        let mut dm = DrumMachine::new(SR);
        dm.set_sd_snappy(0.0); // shells only
        dm.set_sd_tune(0.4);
        dm.trigger_note(38, 1.0);
        let out = render(&mut dm, (0.25 * SR) as usize);
        let win = &out[(0.02 * SR) as usize..]; // past the onset bend
        let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * 0.4);
        let m1 = goertzel(win, f1);
        let m2 = goertzel(win, f1 * SNARE_SHELL_RATIO);
        let off = goertzel(win, f1 * 0.7); // below the lower mode
        assert!(
            m1 > 3.0 * off && m2 > 2.0 * off,
            "both shell modes should stand above the floor: m1={m1:.2} m2={m2:.2} off={off:.2}"
        );

        // Snappy adds broadband top the shells don't have
        let hf = |snappy: f32| -> f32 {
            let mut dm = DrumMachine::new(SR);
            dm.set_sd_snappy(snappy);
            dm.trigger_note(38, 1.0);
            let out = render(&mut dm, (0.2 * SR) as usize);
            goertzel(&out, 5000.0)
        };
        assert!(
            hf(1.0) > 4.0 * hf(0.0),
            "snappy should gate the noise path in"
        );
    }

    #[test]
    fn snare_shell_pair_sits_at_the_cap_ratio() {
        // The upper shell must land at the 1.47 cap-ratio (C69/C71), not the
        // old 1.78. Render shells only and compare energy at both ratios.
        assert!((SNARE_SHELL_RATIO - 1.47).abs() < 0.01);
        let mut dm = DrumMachine::new(SR);
        dm.set_sd_snappy(0.0);
        dm.set_sd_tune(0.4);
        dm.trigger_note(38, 1.0);
        let out = render(&mut dm, (0.25 * SR) as usize);
        let win = &out[(0.02 * SR) as usize..]; // past the onset bend
        let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * 0.4);
        let at_ratio = goertzel(win, f1 * SNARE_SHELL_RATIO);
        let at_178 = goertzel(win, f1 * 1.78);
        assert!(
            at_ratio > 3.0 * at_178,
            "upper shell should sit at the 1.47 cap ratio, not 1.78: {at_ratio:.2} vs {at_178:.2}"
        );
    }

    #[test]
    fn clap_flams_then_tails() {
        let mut dm = DrumMachine::new(SR);
        dm.set_cp_decay(0.5);
        dm.trigger_note(39, 1.0);
        let out = render(&mut dm, (0.4 * SR) as usize);
        // Bin the first 32 ms into 2 ms RMS windows: the palms at ~0, 10,
        // and 20 ms stand as separated local maxima (an envelope follower
        // is too sluggish to resolve the 10 ms gaps under flat noise)
        let bin = (0.002 * SR) as usize;
        let rms: Vec<f32> = out[..(0.032 * SR) as usize]
            .chunks(bin)
            .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
            .collect();
        let mut reattacks = 0;
        for i in 1..rms.len() - 1 {
            // A re-attack: this window rises clearly above the previous
            // (the burst envelope decays ~4x over each 10 ms gap)
            if rms[i] > rms[i - 1] * 1.5 && rms[i] > rms[i + 1] {
                reattacks += 1;
            }
        }
        assert!(
            reattacks >= 2,
            "the flam should retrigger, got {reattacks} re-attacks"
        );
        // And the tail must outlive the flam window
        let tail_rms: f32 = out[(0.1 * SR) as usize..(0.2 * SR) as usize]
            .iter()
            .map(|s| s * s)
            .sum::<f32>()
            .sqrt();
        assert!(tail_rms > 1e-3, "the room tail should ring past the flam");
    }

    #[test]
    fn hats_live_above_five_kilohertz_and_choke() {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(46, 1.0); // open
        let out = render(&mut dm, (0.3 * SR) as usize);
        let high = goertzel(&out, 8000.0);
        let low = goertzel(&out, 800.0);
        assert!(
            high > 6.0 * low,
            "hat energy should sit high: 8k={high:.2} 800={low:.2}"
        );

        // Choke: open hat, then closed 100 ms later — the ring must die
        let ring_with = |choke: bool| -> f32 {
            let mut dm = DrumMachine::new(SR);
            dm.set_oh_decay(1.0);
            dm.trigger_note(46, 1.0);
            for _ in 0..(0.1 * SR) as usize {
                dm.render_next();
            }
            if choke {
                dm.trigger_note(42, 0.8);
            }
            // measure 60..160 ms after the (possible) choke
            for _ in 0..(0.06 * SR) as usize {
                dm.render_next();
            }
            let mut e = 0.0;
            for _ in 0..(0.1 * SR) as usize {
                let (l, _) = dm.render_next();
                e += l * l;
            }
            e
        };
        let open_ring = ring_with(false);
        let choked = ring_with(true);
        assert!(
            choked < 0.3 * open_ring,
            "closed hat must choke the open hat: open={open_ring:.4}, choked={choked:.4}"
        );
    }

    #[test]
    fn closed_hat_is_shorter_than_open() {
        let length = |note: u8| -> usize {
            let mut dm = DrumMachine::new(SR);
            dm.trigger_note(note, 1.0);
            let out = render(&mut dm, SR as usize);
            let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
            out.iter().rposition(|s| s.abs() > peak * 0.05).unwrap_or(0)
        };
        let ch = length(42);
        let oh = length(46);
        assert!(
            oh > 2 * ch,
            "open hat should ring far longer: ch={ch}, oh={oh}"
        );
    }

    #[test]
    fn rim_is_a_fast_bright_knock() {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(37, 1.0);
        let out = render(&mut dm, (0.3 * SR) as usize);
        let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(peak > 0.5, "rim should crack, peak={peak}");
        // Gone within 120 ms
        let tail = out[(0.12 * SR) as usize..]
            .iter()
            .fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(tail < peak * 0.02, "rim must be all transient, tail={tail}");
    }

    #[test]
    fn kick_beater_changes_grain_without_moving_the_sub() {
        let mut dm = DrumMachine::new(SR);
        dm.trigger(DrumVoice::Kick, 1.0);
        let first = render(&mut dm, 48000);
        dm.trigger(DrumVoice::Kick, 1.0);
        let second = render(&mut dm, 48000);
        let difference = |a: usize, b: usize| -> f32 {
            (a..b).map(|i| (first[i] - second[i]).abs()).sum::<f32>() / (b - a) as f32
        };
        assert!(difference(0, 240) > 0.01);
        assert!(difference(4800, 9600) < 1e-5);
    }

    #[test]
    fn every_pad_has_a_real_ghost_note() {
        let mut min_gap = f64::INFINITY;
        for voice in DrumVoice::ALL {
            let measure = |vel| {
                let mut dm = DrumMachine::new(SR);
                dm.trigger(voice, vel);
                hit_db(&render(&mut dm, 4800))
            };
            let (ghost, mid, full) = (measure(0.22), measure(0.6), measure(1.0));
            println!("{voice:?} ghost {:+.2} dB, medium {:+.2} dB relative to accent", ghost-full, mid-full);
            assert!(ghost < mid && mid < full);
            min_gap = min_gap.min(full - ghost);
        }
        assert!(min_gap > 10.0, "the flattest pad only spans {min_gap:.2} dB");
    }

    #[test]
    fn zero_velocity_neither_sounds_nor_chokes() {
        let mut dm = DrumMachine::new(SR);
        for voice in DrumVoice::ALL {
            dm.trigger(voice, 0.0);
        }
        assert!(!dm.is_active());
        assert!(render(&mut dm, 4800).iter().all(|&x| x == 0.0));
        dm.trigger(DrumVoice::OpenHat, 1.0);
        let decay = dm.hats.oh_coef;
        dm.trigger(DrumVoice::ClosedHat, 0.0);
        assert_eq!(dm.hats.oh_coef, decay);
    }

    #[test]
    fn spent_open_hat_does_not_brighten_closed_stick() {
        let mut a = DrumMachine::new(SR);
        a.trigger(DrumVoice::OpenHat, 1.0);
        render(&mut a, (2.0 * SR) as usize);
        // Same oscillator/noise state, different remembered velocity.
        a.hats.oh_env = 0.0;
        let mut b = DrumMachine::new(SR);
        b.trigger(DrumVoice::OpenHat, 1.0);
        render(&mut b, (2.0 * SR) as usize);
        b.hats.oh_env = 0.0;
        b.hats.accent_oh = 0.0;
        for kit in [&mut a, &mut b] {
            kit.trigger(DrumVoice::ClosedHat, 0.22);
        }
        assert_eq!(render(&mut a, 4800), render(&mut b, 4800));
    }

    #[test]
    fn accent_hits_harder_and_dirtier() {
        let measure = |vel: f32| -> (f32, f32) {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_sweep(0.0);
            dm.set_bd_attack(0.0);
            dm.trigger_note(36, vel);
            let out = render(&mut dm, (0.5 * SR) as usize);
            let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
            let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
            // Measure while the envelope still holds the shell inside the
            // shaper's knee — that is where the accent bite lives
            let win = &out[(0.01 * SR) as usize..(0.15 * SR) as usize];
            (peak, goertzel(win, 3.0 * f0) / goertzel(win, f0).max(1e-9))
        };
        let (soft_peak, soft_h3) = measure(0.2);
        let (hard_peak, hard_h3) = measure(1.0);
        assert!(
            hard_peak > soft_peak * 1.3,
            "accent should raise the VCA peak"
        );
        assert!(
            hard_h3 > soft_h3,
            "accent should push the shaper harder too: {soft_h3:.4} vs {hard_h3:.4}"
        );
    }

    #[test]
    fn board_goes_quiet_and_reports_it() {
        let mut dm = DrumMachine::new(SR);
        dm.trigger_note(36, 1.0);
        dm.trigger_note(38, 1.0);
        dm.trigger_note(46, 1.0);
        assert!(dm.is_active());
        let mut peak = 0.0f32;
        for _ in 0..(4.0 * SR) as usize {
            let (l, r) = dm.render_next();
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs());
        }
        assert!(peak > 1.0, "the board speaks in volts and should be hot");
        assert!(!dm.is_active(), "everything decays to silence");
    }

    /// Velocity reaches the trigger bus straight off the song parser
    /// (`BD@NaN` is a legal token) and off any host that hands us a bad
    /// float. f32::clamp returns NaN unchanged, so an unguarded accent
    /// latches: the voice's early-out compares NaN < 1e-5 (false) and
    /// renders forever, `is_active` compares NaN > 1e-4 (false) and
    /// reports silence, and the board emits NaN until it is rebuilt.
    #[test]
    fn a_non_finite_velocity_cannot_latch_the_board() {
        for note in [0u8, 1, 2, 3, 4, 5, 36, 38, 37, 39, 42, 46] {
            let mut dm = DrumMachine::new(SR);
            dm.trigger_note(note, f32::NAN);
            for _ in 0..(0.2 * SR) as usize {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite(),
                    "note {note} poisoned the board"
                );
            }
            // And a good hit afterwards must still speak
            dm.trigger_note(note, 1.0);
            let mut peak = 0.0f32;
            for _ in 0..(0.2 * SR) as usize {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite(),
                    "note {note} poisoned the board"
                );
                peak = peak.max(l.abs());
            }
            assert!(peak > 0.01, "note {note} stayed dead after a NaN trigger");
        }
    }

    /// Out-of-range velocities behave like their nearest legal accent
    /// rather than driving the resonators past their trigger voltage.
    #[test]
    fn velocity_outside_zero_to_one_is_bounded() {
        for vel in [-3.0f32, 0.0, 1.0, 9.0, f32::INFINITY, f32::NEG_INFINITY] {
            let mut dm = DrumMachine::new(SR);
            for note in [36u8, 38, 37, 39, 42, 46] {
                dm.trigger_note(note, vel);
            }
            let mut peak = 0.0f32;
            for _ in 0..(1.0 * SR) as usize {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite(),
                    "velocity {vel} broke the board"
                );
                peak = peak.max(l.abs());
            }
            assert!(peak < 60.0, "velocity {vel} blew the rail, peak={peak}");
        }
    }

    /// Every voice level reaches +12 dB over the panel's full level (a
    /// linear 4), the hats +24 dB (16), and the stock 0..1 positions are
    /// where they were.
    #[test]
    fn voice_levels_reach_twelve_db_over_full() {
        type Knob = fn(&mut DrumMachine, f32);
        let voices: [(Knob, u8, f32); 5] = [
            (DrumMachine::set_bd_level, 36, LEVEL_MAX),
            (DrumMachine::set_sd_level, 38, LEVEL_MAX),
            (DrumMachine::set_rs_level, 37, LEVEL_MAX),
            (DrumMachine::set_cp_level, 39, LEVEL_MAX),
            (DrumMachine::set_hh_level, 42, HH_LEVEL_MAX),
        ];
        for (set, note, top) in voices {
            let peak = |level: f32| {
                let mut dm = DrumMachine::new(SR);
                set(&mut dm, level);
                dm.trigger_note(note, 1.0);
                (0..(0.3 * SR) as usize).fold(0f32, |m, _| m.max(dm.render_next().0.abs()))
            };
            let ratio = 20.0 * (peak(4.0) / peak(1.0)).log10();
            assert!((ratio - 12.04).abs() < 0.01, "note {note}: {ratio:.3} dB");
            let ratio = 20.0 * (peak(top) / peak(1.0)).log10();
            let want = 20.0 * top.log10();
            assert!((ratio - want).abs() < 0.01, "note {note}: {ratio:.3} dB at the top, want {want:.2}");
            assert_eq!(peak(top + 5.0), peak(top), "note {note}: the top stops at {top}");
        }
    }

    /// Panel knobs are automation lanes and automation values are parsed
    /// floats — `automate bd_tune NaN` is a song the parser accepts.
    /// clamp() passes NaN through, and a NaN knob is permanent: it either
    /// poisons its voice for the life of the plugin or silently deletes a
    /// bus stage (NaN fails every `if`). Every knob, one hit each.
    #[test]
    fn a_non_finite_knob_cannot_poison_the_board() {
        type Knob = fn(&mut DrumMachine, f32);
        let knobs: [(&str, Knob); 24] = [
            ("bd_level", DrumMachine::set_bd_level),
            ("bd_tune", DrumMachine::set_bd_tune),
            ("bd_attack", DrumMachine::set_bd_attack),
            ("bd_decay", DrumMachine::set_bd_decay),
            ("bd_sweep", DrumMachine::set_bd_sweep),
            ("bd_sweep_time", DrumMachine::set_bd_sweep_time),
            ("bd_sweep_curve", DrumMachine::set_bd_sweep_curve),
            ("bd_drive", DrumMachine::set_bd_drive),
            ("sd_level", DrumMachine::set_sd_level),
            ("sd_tune", DrumMachine::set_sd_tune),
            ("sd_tone", DrumMachine::set_sd_tone),
            ("sd_snappy", DrumMachine::set_sd_snappy),
            ("sd_decay", DrumMachine::set_sd_decay),
            ("rs_level", DrumMachine::set_rs_level),
            ("rs_tune", DrumMachine::set_rs_tune),
            ("cp_level", DrumMachine::set_cp_level),
            ("cp_decay", DrumMachine::set_cp_decay),
            ("hh_level", DrumMachine::set_hh_level),
            ("hh_tune", DrumMachine::set_hh_tune),
            ("hh_metal", DrumMachine::set_hh_metal),
            ("ch_decay", DrumMachine::set_ch_decay),
            ("oh_decay", DrumMachine::set_oh_decay),
            ("drive", DrumMachine::set_drive),
            ("tone", DrumMachine::set_tone),
        ];
        for (name, set) in knobs {
            let mut dm = DrumMachine::new(SR);
            set(&mut dm, f32::NAN);
            for note in [36u8, 38, 37, 39, 42, 46] {
                dm.trigger_note(note, 1.0);
            }
            let mut peak = 0.0f32;
            for _ in 0..(0.5 * SR) as usize {
                let (l, r) = dm.render_next();
                assert!(
                    l.is_finite() && r.is_finite(),
                    "{name} = NaN poisoned the board"
                );
                peak = peak.max(l.abs());
            }
            assert!(peak > 0.01, "{name} = NaN silenced the board");
        }
    }

    /// The board is modeled at fixed frequencies in Hz (the hat bank's
    /// 5.2 kHz high-pass, the clap's 1.1 kHz band-pass). Across the whole
    /// supported rate band every one of them must stay in band and stay
    /// bounded — a resonator above Nyquist diverges rather than detuning.
    #[test]
    fn every_voice_is_stable_across_the_supported_rate_band() {
        for sr in [
            crate::MIN_SAMPLE_RATE as f32,
            11025.0,
            16000.0,
            22050.0,
            44100.0,
            48000.0,
            96000.0,
            192000.0,
        ] {
            for note in [36u8, 38, 37, 39, 42, 46] {
                let mut dm = DrumMachine::new(sr);
                dm.trigger_note(note, 1.0);
                let mut peak = 0.0f32;
                for k in 0..(sr as usize) {
                    let (l, r) = dm.render_next();
                    assert!(
                        l.is_finite() && r.is_finite(),
                        "sr {sr} note {note} non-finite at {k}"
                    );
                    peak = peak.max(l.abs()).max(r.abs());
                }
                assert!(peak < 1e3, "sr {sr} note {note} blew up, peak {peak}");
                assert!(peak > 0.05, "sr {sr} note {note} fell silent, peak {peak}");
            }
        }
    }

    #[test]
    fn drum_names_map() {
        assert_eq!(note_from_name("BD"), Some(36));
        assert_eq!(note_from_name("sd"), Some(38));
        assert_eq!(note_from_name("Oh"), Some(46));
        assert_eq!(note_from_name("C4"), None);
    }

    /// The board is reachable by three routes — the GM map, the reserved
    /// low sliver, and the DSL names — and they must all name the same
    /// six voices. Every derived table is checked against `DrumVoice`,
    /// which is the only place the mapping is written down.
    #[test]
    fn every_route_to_a_voice_agrees() {
        use DrumVoice::*;
        // Both orderings are permutations of the same six voices
        for v in DrumVoice::ALL {
            assert_eq!(
                DrumVoice::ALL.iter().filter(|&&x| x == v).count(),
                1,
                "{v:?} appears more than once in the panel order"
            );
            assert!(
                DrumVoice::LOW_SLIVER.contains(&v),
                "{v:?} has no sliver note"
            );
            assert_eq!(DrumVoice::ALL[v.pad_index()], v, "{v:?} pad index is wrong");
            assert_eq!(DrumVoice::for_note(v.gm_note()), Some(v), "{v:?} GM note");
        }
        // The low sliver: exactly notes 0..=LOW_DRUM_LAST, in its own
        // chromatic order, and the constant is read off the array
        assert_eq!(LOW_DRUM_LAST, 5);
        for (i, v) in DrumVoice::LOW_SLIVER.iter().enumerate() {
            let note = i as u8;
            assert!(is_low_drum_note(note));
            assert_eq!(DrumVoice::for_note(note), Some(*v), "sliver note {note}");
        }
        assert!(!is_low_drum_note(LOW_DRUM_LAST + 1));
        assert_eq!(DrumVoice::for_note(LOW_DRUM_LAST + 1), None);
        // The documented sliver layout, spelled out
        assert_eq!(
            DrumVoice::LOW_SLIVER,
            [Kick, Rim, Snare, Clap, ClosedHat, OpenHat],
            "C-2 kick · C#-2 rim · D-2 snare · D#-2 clap · E-2 closed · F-2 open"
        );
        // Names resolve to notes that resolve back to the same voice
        for (name, want) in [
            ("BD", Kick),
            ("KICK", Kick),
            ("SD", Snare),
            ("SNARE", Snare),
            ("RS", Rim),
            ("RIM", Rim),
            ("CP", Clap),
            ("CLAP", Clap),
            ("CH", ClosedHat),
            ("HH", ClosedHat),
            ("OH", OpenHat),
        ] {
            assert_eq!(DrumVoice::from_name(name), Some(want), "name {name}");
            let note = note_from_name(name).unwrap();
            assert_eq!(DrumVoice::for_note(note), Some(want), "{name} -> {note}");
        }
        // The GM aliases the map accepts but no name emits
        for (note, want) in [(35u8, Kick), (40, Snare), (44, ClosedHat)] {
            assert_eq!(DrumVoice::for_note(note), Some(want), "GM alias {note}");
        }
        // Nothing else on the keyboard belongs to the board
        for note in 6u8..=127 {
            let owned = matches!(note, 35 | 36 | 37 | 38 | 39 | 40 | 42 | 44 | 46);
            assert_eq!(DrumVoice::for_note(note).is_some(), owned, "note {note}");
        }
    }

    /// `activity()` is what the panel pads read, and it must be indexed by
    /// `pad_index` — a pad glowing with another voice's VCA is the same
    /// class of split-brain bug as the duck missing the sliver kick.
    #[test]
    fn activity_is_indexed_by_pad_index() {
        for v in DrumVoice::ALL {
            let mut dm = DrumMachine::new(SR);
            dm.trigger(v, 1.0);
            dm.render_next();
            let act = dm.activity();
            assert!(act[v.pad_index()] > 0.1, "{v:?} pad did not light");
            for other in DrumVoice::ALL {
                // The two hats share one source and one envelope pair
                let hats = |x: DrumVoice| matches!(x, DrumVoice::ClosedHat | DrumVoice::OpenHat);
                if other != v && !(hats(v) && hats(other)) {
                    assert!(
                        act[other.pad_index()] < 0.05,
                        "triggering {v:?} lit {other:?}'s pad"
                    );
                }
            }
        }
    }

    /// Both routes to the kick are the same kick — including for anything
    /// downstream that listens for one (the mixer's sidechain duck).
    #[test]
    fn the_sliver_kick_is_the_gm_kick() {
        for note in [0u8, 35, 36] {
            assert_eq!(
                DrumVoice::for_note(note),
                Some(DrumVoice::Kick),
                "note {note}"
            );
        }
        // and they sound the same
        let render_note = |note: u8| -> Vec<f32> {
            let mut dm = DrumMachine::new(SR);
            dm.trigger_note(note, 0.9);
            render(&mut dm, (0.3 * SR) as usize)
        };
        let sliver = render_note(0);
        let gm = render_note(36);
        assert_eq!(sliver.len(), gm.len());
        for (a, b) in sliver.iter().zip(&gm) {
            assert!((a - b).abs() < 1e-6, "sliver kick differs from GM kick");
        }
    }

    /// Default kick sweep settings (`bd_sweep_time = 0.0`) preserve the legacy
    /// 909 dual-RC pitch envelope bit-for-bit, independent of `bd_sweep_curve`,
    /// and settle rapidly to the tuned fundamental.
    #[test]
    fn kick_default_sweep_matches_legacy_909_bit_for_bit() {
        let render_kick = |sweep_time: f32, sweep_curve: f32| -> Vec<u32> {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_sweep_time(sweep_time);
            dm.set_bd_sweep_curve(sweep_curve);
            dm.trigger(DrumVoice::Kick, 1.0);
            render(&mut dm, (0.5 * SR) as usize)
                .into_iter()
                .map(f32::to_bits)
                .collect()
        };
        let mut stock = DrumMachine::new(SR);
        stock.trigger(DrumVoice::Kick, 1.0);
        let stock_bits: Vec<u32> = render(&mut stock, (0.5 * SR) as usize)
            .into_iter()
            .map(f32::to_bits)
            .collect();
        assert_eq!(stock_bits, render_kick(0.0, 0.0));
        // When sweep_time == 0.0 (stock 909), sweep_curve has no effect.
        assert_eq!(stock_bits, render_kick(0.0, 0.75));
        assert_eq!(stock_bits, render_kick(0.0, -0.5));

        // Verify the stock 909 dual-RC time constants (4 ms / 45 ms): by 150 ms
        // the shell has already settled near f0.
        let mut clean = DrumMachine::new(SR);
        clean.set_bd_attack(0.0);
        clean.set_bd_drive(0.0);
        clean.trigger(DrumVoice::Kick, 1.0);
        let out = render(&mut clean, (0.4 * SR) as usize);
        let f0 = 42.0 * (88.0f32 / 42.0).powf(0.35);
        let mid_hz = crossings(&out[(0.15 * SR) as usize..(0.35 * SR) as usize]) as f32 / 0.2;
        assert!(
            (mid_hz - f0).abs() < f0 * 0.1,
            "legacy 909 should settle near {f0:.1} Hz by 150 ms, got {mid_hz:.1} Hz"
        );
    }

    /// Estimate mean instantaneous frequency in a clean-sine window using
    /// linearly interpolated rising zero crossings.
    fn interp_hz(samples: &[f32], sr: f32) -> f32 {
        let mut xs = Vec::new();
        for (i, w) in samples.windows(2).enumerate() {
            if w[0] <= 0.0 && w[1] > 0.0 {
                let frac = -w[0] / (w[1] - w[0]);
                xs.push(i as f32 + frac);
            }
        }
        assert!(xs.len() >= 2, "need at least 2 rising crossings, got {}", xs.len());
        let cycles = (xs.len() - 1) as f32;
        let span_s = (xs[xs.len() - 1] - xs[0]) / sr;
        cycles / span_s
    }

    /// A long kick pitch glide (~180 ms from ~350 Hz down to ~50 Hz) descends
    /// smoothly and monotonically in instantaneous frequency, responds to
    /// `bd_sweep_curve`, and lands on the tuned fundamental with a clean
    /// low-distortion sine tail (H2 < -30 dB, H3 < -30 dB).
    #[test]
    fn kick_long_glide_descends_smoothly_with_clean_sub_tail() {
        let tune = 0.236f32; // ~50 Hz
        let f0 = 42.0 * (88.0f32 / 42.0).powf(tune);
        let sweep = 0.70f32; // 2.8 octaves -> ~348 Hz start
        let glide_s = 0.18f32;

        let run = |curve: f32| -> Vec<f32> {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_tune(tune);
            dm.set_bd_attack(0.0);
            dm.set_bd_drive(0.0);
            dm.set_bd_decay(0.75);
            dm.set_bd_sweep(sweep);
            dm.set_bd_sweep_time(glide_s);
            dm.set_bd_sweep_curve(curve);
            dm.trigger(DrumVoice::Kick, 1.0);
            render(&mut dm, (0.55 * SR) as usize)
        };

        let linear = run(0.0);
        // Probe consecutive windows across the 180 ms glide and the tail.
        let wins: [(f32, f32); 5] = [
            (0.002, 0.025),
            (0.040, 0.075),
            (0.085, 0.125),
            (0.135, 0.178),
            (0.220, 0.480),
        ];
        let freqs: Vec<f32> = wins
            .iter()
            .map(|&(a, b)| interp_hz(&linear[(a * SR) as usize..(b * SR) as usize], SR))
            .collect();
        // Onset window starts well up near ~350 Hz (mean over 2..25 ms ~270-335 Hz)
        assert!(
            freqs[0] > 240.0 && freqs[0] < 360.0,
            "expected onset near ~300 Hz, got {:?}",
            freqs
        );
        // Strictly descending across the entire glide into the sub tail
        for w in freqs.windows(2) {
            assert!(
                w[0] > w[1] * 1.15,
                "glide should descend monotonically across windows: {:?}",
                freqs
            );
        }
        // Tail locked onto f0
        let tail_hz = freqs[4];
        assert!(
            (tail_hz - f0).abs() < f0 * 0.02,
            "tail should hold f0={f0:.2} Hz within 2%, got {tail_hz:.2} Hz"
        );

        // Clean low-distortion sine tail: H2 < -30 dB and H3 < -30 dB
        let tail = &linear[(0.22 * SR) as usize..(0.48 * SR) as usize];
        let h1 = goertzel(tail, f0);
        let h2 = goertzel(tail, 2.0 * f0);
        let h3 = goertzel(tail, 3.0 * f0);
        let h2_db = 20.0 * (h2 / h1.max(1e-9)).log10();
        let h3_db = 20.0 * (h3 / h1.max(1e-9)).log10();
        assert!(
            h2_db < -30.0 && h3_db < -30.0,
            "tail should be a clean sine: H2={h2_db:.1} dB, H3={h3_db:.1} dB"
        );

        // Curve shapes the midpoint pitch: positive drops faster, negative lingers higher.
        let fast = run(0.4);
        let slow = run(-0.4);
        let mid_a = (0.075 * SR) as usize;
        let mid_b = (0.115 * SR) as usize;
        let f_fast = interp_hz(&fast[mid_a..mid_b], SR);
        let f_lin = interp_hz(&linear[mid_a..mid_b], SR);
        let f_slow = interp_hz(&slow[mid_a..mid_b], SR);
        assert!(
            f_fast < f_lin * 0.75 && f_lin < f_slow * 0.8,
            "curve should shape midpoint pitch: fast={f_fast:.1} < lin={f_lin:.1} < slow={f_slow:.1}"
        );
        // All curves still land cleanly on f0 in the tail.
        for (label, sig) in [("fast", &fast), ("slow", &slow)] {
            let hz = interp_hz(&sig[(0.22 * SR) as usize..(0.48 * SR) as usize], SR);
            assert!(
                (hz - f0).abs() < f0 * 0.02,
                "{label} curve tail should hold f0={f0:.2} Hz, got {hz:.2} Hz"
            );
        }
    }

    /// Extreme glide parameters and sample rates must stay finite and bounded.
    #[test]
    fn kick_glide_extreme_params_stay_finite_and_bounded() {
        let cases = [
            (0.0, 0.0, 0.0, 0.0, 0.0),
            (1.0, 1.0, 1e-9, -1.0, 1.0),
            (1.0, 1.0, 1e-4, 1.0, 1.0),
            (1.0, 1.0, 2.0, -1.0, 1.0),
            (1.0, 1.0, 100.0, 10.0, 1.0),
            (0.0, 1.0, -5.0, -10.0, 0.0),
            (1.0, 1.0, f32::INFINITY, f32::INFINITY, 1.0),
            (1.0, 1.0, f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0),
            (0.5, 0.5, f32::NAN, f32::NAN, 0.5),
        ];
        for sr in [crate::MIN_SAMPLE_RATE as f32, 44100.0, 48000.0, 192000.0] {
            for &(tune, sweep, time, curve, drive) in &cases {
                let mut dm = DrumMachine::new(sr);
                dm.set_bd_tune(tune);
                dm.set_bd_sweep(sweep);
                dm.set_bd_sweep_time(time);
                dm.set_bd_sweep_curve(curve);
                dm.set_bd_drive(drive);
                dm.set_bd_decay(1.0);
                dm.trigger(DrumVoice::Kick, 1.0);
                for n in 0..(0.15 * sr) as usize {
                    let (l, r) = dm.render_next();
                    assert!(
                        l.is_finite() && r.is_finite() && l.abs() < 20.0 && r.abs() < 20.0,
                        "sr={sr} tune={tune} sweep={sweep} time={time} curve={curve} drive={drive} n={n}: ({l}, {r})"
                    );
                }
            }
        }
    }
}
