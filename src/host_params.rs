// The host-facing parameter surface, shared by every plugin front end:
// CLAP/VST3 (src/plugin.rs), the Audio Unit (src/au/), and the custom editor
// panel (src/editor.rs). Each front end derives its host parameter list,
// defaults, state save/restore, and per-block application from this module,
// so the formats cannot drift from one another.
//
// SINGLE SOURCE OF TRUTH FOR THE ENGINE: the parameter's range, taper, and
// the VoiceManager setter it drives all come from `song::Param` — the SAME
// canonical table the standalone app, the song player, and MIDI CCs use
// (song.rs). A host parameter is nothing but a `Param` plus the cosmetics a
// host needs that the engine table does not carry: a human display name, a
// unit/formatting hint and a default value. Because every host parameter APPLIES
// through `Param::apply`, the old class of bug — a host selector that never
// reached the engine, or a hand-copied range that disagreed with the real
// clamp — is unrepresentable: if the engine can set it, the host sets it the
// exact same way.
//
// COMPLETENESS IS ENFORCED: every `Param` in `song::PARAM_DEFS` is either in
// the presentation table below or in `EXCLUDED` (the MIDI/performance events
// and song-desk lanes that are not host-automation knobs). A parameter that
// is neither fails `every_param_is_accounted_for`, so a new engine knob
// cannot silently go missing from Logic.
//
// ORDER is the Audio Unit parameter-ID order (the AU uses each entry's index
// as its AudioUnitParameterID) and the CLAP/VST3 display order. Saved projects
// depend on it, and on the ids, ranges, switch positions and defaults:
// `host_params_shipped.txt` lists them, and a test compares.

use crate::macros::Wiring;
use crate::oscillator::Waveform;
use crate::song::Param;
use crate::voice_manager::VoiceManager;

/// Voice count every plugin front end allocates.
pub const NUM_VOICES: usize = 8;

/// The engine every plugin plays, warmed up as a bounce's is. A cold one
/// starts 4 cents flat and its filters low, and hosts start a new one with
/// every play, so it never got warm.
pub fn engine(sample_rate: f32) -> VoiceManager {
    let mut vm = VoiceManager::new(sample_rate, NUM_VOICES);
    vm.warm_up();
    vm
}
/// How far the pitch wheel bends until a controller sends another range, in semitones each direction.
const PITCH_BEND_SEMITONES: f32 = 2.0;

/// How a value should be presented to the user; front ends map this to
/// their own formatter/unit vocabulary. `Seconds` and `Hertz` are
/// perceptually logarithmic and get a skewed/log control mapping.
#[derive(Clone, Copy, PartialEq)]
pub enum Display {
    /// 0..1 shown as a percentage.
    Percent,
    /// 0..1 shown as a bare panel rotation, exactly like the hardware.
    Fraction,
    Seconds,
    Hertz,
    /// Linear, with a fixed unit suffix (" ct", " oct", ...).
    Plain(&'static str),
}

impl Display {
    /// The unit `text` writes, the same for a small value and a large one.
    pub fn unit(self) -> &'static str {
        match self {
            Display::Percent => "%",
            Display::Hertz => "Hz",
            Display::Seconds => "s",
            Display::Plain(unit) => unit.trim(),
            Display::Fraction => "",
        }
    }

    /// `v` as every host and the plugin panel read it out.
    pub fn text(self, v: f32) -> String {
        // The next unit starts where the value rounds up to it: a typed 1 kHz can come back as 999.99 Hz
        let text = match self {
            Display::Percent => format!("{:.0}%", v * 100.0),
            Display::Fraction | Display::Plain("") => format!("{v:.2}"),
            Display::Seconds | Display::Plain(" s") if v < 0.00995 => format!("{:.1} ms", v * 1e3),
            Display::Seconds | Display::Plain(" s") if v < 0.9995 => format!("{:.0} ms", v * 1e3),
            Display::Seconds => format!("{v:.2} s"),
            Display::Hertz if v < 9.995 => format!("{v:.2} Hz"),
            Display::Hertz if v < 999.5 => format!("{v:.0} Hz"),
            Display::Hertz => format!("{:.1} kHz", v / 1e3),
            Display::Plain(unit) => format!("{v:.1}{unit}"),
        };
        match text.strip_prefix('-') {
            // ("-0.0 st")
            Some(zero) if !zero.contains(|c: char| matches!(c, '1'..='9')) => zero.to_string(),
            _ => text,
        }
    }

    /// The value a typed text means, on a knob from `min` to `max`. A bare
    /// number the knob cannot reach is in the other unit it reads in: 300 is
    /// milliseconds on a 10 s knob, and 2.5 is kHz on the cutoff. None if there
    /// is no number, or a unit that is not the knob's.
    pub fn parse(self, text: &str, min: f32, max: f32) -> Option<f32> {
        let text = text.trim().replace(',', ".");
        let digits = |c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.');
        let end = text.find(|c| !digits(c)).unwrap_or(text.len());
        let number: f32 = text[..end].parse().ok()?;
        let unit = text[end..].trim().to_ascii_lowercase();
        let reaches = |v: f32| (min..=max).contains(&v);
        let bare = |other: f32| if !reaches(number) && reaches(other) { other } else { number };
        Some(match (self, unit.as_str()) {
            (Display::Percent, "" | "%") | (Display::Fraction, "%") => number / 100.0,
            (Display::Seconds | Display::Plain(" s"), "ms") => number / 1e3,
            (Display::Seconds | Display::Plain(" s"), "") => bare(number / 1e3),
            (Display::Hertz, "k" | "khz") => number * 1e3,
            (Display::Hertz, "") => bare(number * 1e3),
            (Display::Seconds, "s") | (Display::Hertz, "hz") | (Display::Fraction, "") => number,
            (Display::Plain(own), unit) if unit.is_empty() || own.trim().eq_ignore_ascii_case(unit) => number,
            _ => return None,
        })
    }
}

pub struct FloatDef {
    pub id: &'static str,
    pub name: &'static str,
    /// The engine parameter this drives; its range/taper/setter are canonical.
    pub param: Param,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub display: Display,
}

/// A selector parameter: a small set of named positions.
pub struct ChoiceDef {
    pub id: &'static str,
    pub name: &'static str,
    pub param: Param,
    pub variants: &'static [&'static str],
    pub default: usize,
}

pub enum ParamDef {
    Float(FloatDef),
    Choice(ChoiceDef),
}

impl ParamDef {
    pub fn id(&self) -> &'static str {
        match self {
            ParamDef::Float(f) => f.id,
            ParamDef::Choice(c) => c.id,
        }
    }

    pub fn param(&self) -> Param {
        match self {
            ParamDef::Float(f) => f.param,
            ParamDef::Choice(c) => c.param,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            ParamDef::Float(f) => f.name,
            ParamDef::Choice(c) => c.name,
        }
    }

    pub fn default_value(&self) -> f32 {
        match self {
            ParamDef::Float(f) => f.default,
            ParamDef::Choice(c) => c.default as f32,
        }
    }

    /// Where this knob stood in everything that was saved before it existed:
    /// where a new sound has it, too. But there are several 909s only since
    /// there is a knob for them, and what is older was made with the first.
    pub fn unsaid(&self) -> f32 {
        match self.param() {
            Param::Drum909 => crate::drums::SAVED_909,
            _ => self.default_value(),
        }
    }

    /// A host value as text, and the value a typed text means.
    pub fn text(&self, value: f32) -> String {
        match self {
            ParamDef::Float(f) => f.display.text(value),
            ParamDef::Choice(c) => {
                let at = (value.round().max(0.0) as usize).min(c.variants.len() - 1);
                c.variants[at].to_string()
            }
        }
    }

    pub fn parse(&self, text: &str) -> Option<f32> {
        match self {
            ParamDef::Float(f) => f.display.parse(text, f.min, f.max).map(|v| v.clamp(f.min, f.max)),
            ParamDef::Choice(c) => c.variants.iter().position(|v| *v == text).map(|i| i as f32),
        }
    }

    /// Apply a host value to the engine through the canonical setter path.
    /// Floats pass their native value; selectors pass the index as an f32,
    /// which `Param::apply` maps to the enum position (the ratio switch's
    /// positions are ratios: `Param::switch_value`).
    pub fn apply(&self, vm: &mut VoiceManager, value: f32) {
        match self {
            ParamDef::Float(f) => f.param.apply(vm, value),
            ParamDef::Choice(c) => c.param.apply(vm, c.param.switch_value(value)),
        }
    }
}

/// Whether a jump of this knob is heard as a click or a stair: the engine
/// multiplies the sound by it, or tunes by it, as it stands. A macro may move
/// such a knob, and the engine's own glide for it is shorter than most blocks.
/// The other knobs are smoothed in the engine, or take hold at the next note.
fn glides(param: Param) -> bool {
    use Param::*;
    matches!(
        param,
        SubLevel | Osc1Level | Osc2Level | Osc3Level | MixSaw | MixPulse | MixTri | MixSine
            | PulseWidth | RingAmount | OscFm | Detune | Osc2Pitch | Osc3Pitch
            | Supersaw | SupersawDetune | SupersawMix | NoiseOsc | NoiseCutoff | NoiseRes
            | KeyTrack | FilterEnvAmount | VelAmp | LfoPitch | LfoFilter | LfoPwm
            | EchoWet | EchoFeedback | EchoPingPong | EchoTone | ReverbWet | ReverbDecay | ReverbTone
            | BdDrive | BdLevel | SdLevel | RsLevel | CpLevel | HhLevel | TomLevel | CrashLevel | RideLevel
    ) || param.macro_slot().is_some()
}

/// Oscillator 1 plays its wave switch while these four are 0, and the mixer
/// alone as soon as one is not. No level glides across that: just above 0 the
/// note would be all but silent.
fn in_the_mixer(param: Param) -> bool {
    matches!(param, Param::MixSaw | Param::MixPulse | Param::MixTri | Param::MixSine)
}

/// The shortest glide, in seconds.
const GLIDE_S: f32 = 0.01;
/// Samples between two steps of a glide.
const GLIDE_STRIDE: u32 = 8;

/// A front end's knobs, as its engine last heard them. A value is sent when it
/// moves and only then: some setters swap voice banks, re-roll the chorus's
/// detune or recalibrate the tape.
///
/// Hosts move a knob once a block at best, so automation arrives as stairs.
/// The knobs that would let them be heard glide (`glides`).
pub struct Knobs {
    /// Where the engine has each table entry; NaN if it has not heard any.
    now: Vec<f32>,
    /// Where the host has it.
    to: Vec<f32>,
    /// The entries on their way, each with the steps it has left.
    moving: Vec<(usize, u32)>,
    /// Samples since the last step.
    waited: u32,
    /// The four levels of oscillator 1's mixer.
    mixer: Vec<usize>,
}

impl Knobs {
    pub fn new(defs: &[ParamDef]) -> Self {
        Self {
            now: vec![f32::NAN; defs.len()],
            to: vec![f32::NAN; defs.len()],
            // (room for all of them: the audio thread must not allocate)
            moving: Vec::with_capacity(defs.len()),
            waited: 0,
            mixer: (0..defs.len()).filter(|&i| in_the_mixer(defs[i].param())).collect(),
        }
    }

    /// A new engine has heard nothing yet, and starts with every knob in place.
    pub fn engine_changed(&mut self) {
        self.now.fill(f32::NAN);
        self.to.fill(f32::NAN);
        self.moving.clear();
    }

    /// Give `vm` the macros of the patch the host chose or its project saved.
    /// It hears again of the knobs they move or moved, and of no others. One
    /// that glides stays where it is heard, and `turn` takes it on from there:
    /// a note may be held.
    pub fn wire(&mut self, defs: &[ParamDef], vm: &mut VoiceManager, wiring: &Wiring) {
        let old = vm.params.wiring;
        if old == *wiring {
            return;
        }
        // (a macro has moved it on from where the host was told it is)
        for (i, def) in defs.iter().enumerate().filter(|(_, d)| old.has(d.param())) {
            if let Some(heard) = vm.macros_have(def.param()).filter(|_| !self.now[i].is_nan()) {
                self.now[i] = heard;
            }
        }
        vm.set_macros(0, *wiring);
        vm.macros_come_in();
        for (i, def) in defs.iter().enumerate() {
            let param = def.param();
            let is_macro = param.macro_slot().is_some();
            if !(is_macro || old.has(param) || wiring.has(param)) {
                continue;
            }
            self.moving.retain(|m| m.0 != i);
            if is_macro || !glides(param) {
                self.now[i] = f32::NAN;
            } else if !self.now[i].is_nan() {
                def.apply(vm, self.now[i]);
            }
            self.to[i] = self.now[i];
        }
    }

    /// Send `vm` every entry of `defs` whose `value` moved, at the start of a
    /// block of `frames` samples. A glide lasts the block, so that it meets the
    /// next one, or `GLIDE_S` if that is longer.
    pub fn turn(
        &mut self,
        defs: &[ParamDef],
        vm: &mut VoiceManager,
        frames: usize,
        value: impl Fn(usize) -> f32,
    ) {
        let shortest = (GLIDE_S * vm.sample_rate()) as u32;
        let steps = (shortest.max(frames as u32) / GLIDE_STRIDE).max(1);
        // The mixer comes on, or goes off
        let on = self.mixer.iter().any(|&i| self.now[i] > 0.0);
        let switched = on != self.mixer.iter().any(|&i| value(i) > 0.0);
        let mut all_waves = false;
        for (i, def) in defs.iter().enumerate() {
            let v = value(i);
            let at_once = switched && self.mixer.contains(&i);
            // The engine's `waveform` turns all three oscillators. A host has a
            // knob for each, so 2 and 3 are put back where theirs stand.
            let undone = all_waves && matches!(def.param(), Param::Osc2Wave | Param::Osc3Wave);
            if v == self.to[i] && !undone && !at_once {
                continue;
            }
            self.to[i] = v;
            if at_once {
                self.moving.retain(|m| m.0 != i);
            }
            if self.now[i].is_nan() || at_once || !glides(def.param()) {
                def.apply(vm, v);
                self.now[i] = v;
                all_waves |= def.param() == Param::WaveformSel;
            } else if let Some(glide) = self.moving.iter_mut().find(|m| m.0 == i) {
                glide.1 = steps;
            } else {
                self.moving.push((i, steps));
            }
        }
    }

    /// Before every sample: move the gliding knobs on.
    #[inline]
    pub fn glide(&mut self, defs: &[ParamDef], vm: &mut VoiceManager) {
        if self.moving.is_empty() {
            return;
        }
        self.waited += 1;
        if self.waited < GLIDE_STRIDE {
            return;
        }
        self.waited = 0;
        let (now, to) = (&mut self.now, &self.to);
        self.moving.retain_mut(|(i, left)| {
            let i = *i;
            now[i] = if *left > 1 { now[i] + (to[i] - now[i]) / *left as f32 } else { to[i] };
            defs[i].apply(vm, now[i]);
            *left -= 1;
            *left > 0
        });
    }
}

/// Seconds from a note to its sound, as `value` has the knobs set. A host that
/// is told plays the track that much earlier, in time with the others.
pub fn latency_seconds(value: impl Fn(Param) -> f32) -> f32 {
    use Param::{TapeAge, TapeAzimuth, TapeDrive, TapeFlutter, TapeWow};
    let knobs = [TapeWow, TapeFlutter, TapeDrive, TapeAge, TapeAzimuth];
    crate::tape::Tape::delay_s(knobs.map(|knob| value(knob).abs()).iter().sum())
}

/// The host's song position and tempo, for the engine's beat clock.
#[derive(Default)]
pub struct HostClock {
    beat: Option<f64>,
}

impl HostClock {
    /// At the start of every block: where the host says its song is, and whether
    /// it is `playing`. Stopped, it keeps naming one beat, and the engine's own
    /// count runs on, so what follows the beat goes on moving under notes
    /// played by hand. A host that does not say it plays shows it by moving.
    pub fn follow(
        &mut self,
        vm: &mut VoiceManager,
        playing: bool,
        beat: Option<f64>,
        bpm: Option<f64>,
    ) {
        let Some(bpm) = bpm else { return };
        match beat {
            Some(at) if playing || beat != self.beat => vm.set_song_clock(at, bpm),
            _ => vm.set_tempo(bpm),
        }
        self.beat = beat;
    }
}

/// Seconds until the sound is 60 dB down after the last key is up, as `value`
/// has the knobs set and at the tempo `bpm`: the note rings out, then its
/// echoes, then the room after the last of those. A host that asks keeps the
/// plugin running, or a bounce open, this long.
pub fn tail_seconds(value: impl Fn(Param) -> f32, bpm: f64) -> f32 {
    // The envelope alone is 60 dB down after 1.73 release times, but a whole
    // voice was only 58 down after 1.75. (7 s: a drum or a cymbal rings on by
    // itself, however short the release is, and a full crash for 6, up to
    // three times as long with its decay all the way up.)
    let ring = 9.0f32.powf(value(Param::CrashDecay).max(value(Param::RideDecay)) - 0.5).max(1.0);
    let mut tail = (2.0 * value(Param::Release)).max(7.0 * ring);
    if value(Param::SpringWet) > 0.0 {
        tail += 2.0;
    }
    if value(Param::EchoWet) > 0.0 {
        let lost_each_time = -value(Param::EchoFeedback).max(1e-3).log10();
        let delay = crate::echo::delay_s(value(Param::EchoTime), value(Param::EchoBeats), bpm);
        tail += delay * (1.0 + 3.0 / lost_each_time);
    }
    if value(Param::ReverbWet) > 0.0 {
        tail += value(Param::ReverbPre) + crate::reverb::Reverb::t60(value(Param::ReverbDecay));
    }
    tail
}

/// Engine order for the waveform selector — the order of `Waveform as u8`,
/// which is also the order `song::waveform_from_value` inverts. A host
/// selector index is therefore the exact value `Param::apply` expects, and
/// the variant NAMES below sit in this same order. Nothing maps between two
/// orderings, so a "picked Triangle, got Square" mismatch cannot occur.
pub const WAVEFORM_VARIANTS: [Waveform; 4] = [
    Waveform::Sine,
    Waveform::Square,
    Waveform::Sawtooth,
    Waveform::Triangle,
];

const WAVE_NAMES: &[&str] = &["Sine", "Square", "Sawtooth", "Triangle"];
const CIRCUIT_NAMES: &[&str] = &["Moog", "ARP", "Digital"];
const SYNC_NAMES: &[&str] = &["Off", "On"];
const MONO_NAMES: &[&str] = &["Poly", "Mono"];
const CHORUS_NAMES: &[&str] = &["Off", "I", "II", "III", "IV"];
/// The bus compressor's IN switch and its three stepped switches, named
/// as the card's legends read (positions in `buscomp`'s own order).
pub const COMP_IN_NAMES: &[&str] = &["Out", "In"];
pub const COMP_RATIO_NAMES: &[&str] = &["2:1", "4:1", "10:1"];
pub const COMP_ATTACK_NAMES: &[&str] = &["0.1 ms", "0.3 ms", "1 ms", "3 ms", "10 ms", "30 ms"];
pub const COMP_RELEASE_NAMES: &[&str] = &["0.1 s", "0.3 s", "0.6 s", "1.2 s", "Auto"];
/// The echo's note lengths, `echo::SYNC_BEATS` by name.
pub const ECHO_SYNC_NAMES: &[&str] = &[
    "Off", "1/32 triplet", "1/32", "1/16 triplet", "1/32 dotted", "1/16", "1/8 triplet", "1/16 dotted", "1/8",
    "1/4 triplet", "1/8 dotted", "1/4", "1/2 triplet", "1/4 dotted", "1/2", "1/1 triplet", "1/2 dotted", "1/1",
];
const KEY_SYNC_NAMES: &[&str] = &["Free", "Sync"];
const SHAPER_NAMES: &[&str] = &["Tanh", "Clip", "Fold"];
const NOISE_MODE_NAMES: &[&str] = &["Lowpass", "Bandpass", "Highpass"];
const SPREAD_MODE_NAMES: &[&str] = &["Rotate", "Fan"];
const DRUM_KIT_NAMES: &[&str] = &["909", "Break"];
const KEYS_PLAY_NAMES: &[&str] = &["Synth", "Drums"];
/// As a song calls them
pub(crate) const DRUM_909_NAMES: &[&str] = &["909", "909-first-kick", "909-first"];

/// One presentation row: an engine parameter plus its host cosmetics.
struct Row {
    param: Param,
    name: &'static str,
    kind: Kind,
}

enum Kind {
    Float { display: Display },
    Choice { variants: &'static [&'static str] },
}

const fn flt(param: Param, name: &'static str, display: Display) -> Row {
    Row {
        param,
        name,
        kind: Kind::Float { display },
    }
}

const fn sel(param: Param, name: &'static str, variants: &'static [&'static str]) -> Row {
    Row {
        param,
        name,
        kind: Kind::Choice { variants },
    }
}

use Display::{Fraction, Hertz, Percent, Plain, Seconds};

/// THE host presentation table. Range/taper/setter for each row come from
/// `Param`; only the human name and formatting live here. There is
/// no default column: every default is the Init patch's value (see
/// `init_value`), so the plugin a host instantiates and the app that powers
/// on are the same sound by construction.
/// Order is the host display order (and the AU parameter-ID order).
///
/// NAMES are fully spelled out: Logic shows this list flat, with no section
/// headers to lend context, so every name must stand alone. That means no
/// bare "Drive"/"Attack"/"Level" (which drive? which envelope? which drum) —
/// each is qualified ("Filter Drive", "Amp Attack", "Kick Level"), and the
/// 909 shorthand is expanded to the instrument's real name.
#[rustfmt::skip]
const PRESENTATION: &[Row] = &[
    // ORDER IS AN ABI. A parameter's position here IS its
    // AudioUnitParameterID, and hosts record automation against that number,
    // so reordering silently re-points every automation curve in every saved
    // project. Anything new goes on the END, never in the middle, and gets a
    // line in host_params_shipped.txt.

    sel (Param::WaveformSel, "Waveform",   WAVE_NAMES),
    flt (Param::Volume,     "Volume",      Percent),
    flt (Param::Detune,     "Detune",      Plain(" ct")),
    flt (Param::PulseWidth, "Pulse Width", Fraction),
    flt (Param::NoiseLevel, "Noise",       Percent),
    flt (Param::LfoRate,    "LFO Rate",           Hertz),
    flt (Param::LfoShape,   "LFO Shape",          Percent),
    flt (Param::LfoPitch,   "LFO to Pitch",       Plain(" ct")),
    flt (Param::LfoFilter,  "LFO to Filter",      Plain(" oct")),
    flt (Param::LfoPwm,     "LFO to Pulse Width", Plain("")),
    flt (Param::Attack,     "Amp Attack",  Seconds),
    flt (Param::Decay,      "Amp Decay",   Seconds),
    flt (Param::Sustain,    "Amp Sustain", Percent),
    flt (Param::Release,    "Amp Release", Seconds),
    flt (Param::Cutoff,     "Filter Cutoff",     Hertz),
    flt (Param::Resonance,  "Filter Resonance",  Plain("")),
    flt (Param::Drive,      "Filter Drive",      Plain("")),
    flt (Param::Saturation, "Filter Saturation", Plain("")),
    flt (Param::HpfCutoff,  "High-Pass Filter",  Hertz),
    flt (Param::FilterEnvAmount, "Filter Envelope Amount", Plain(" oct")),
    flt (Param::FilterAttack,    "Filter Attack",  Seconds),
    flt (Param::FilterDecay,     "Filter Decay",   Seconds),
    flt (Param::FilterSustain,   "Filter Sustain", Percent),
    flt (Param::FilterRelease,   "Filter Release", Seconds),
    flt (Param::FuzzAmount,  "Fuzz",            Percent),
    flt (Param::SpringWet,   "Spring Reverb",   Percent),
    flt (Param::ReverbDecay, "Reverb Decay",    Fraction),
    flt (Param::ReverbWet,   "Reverb Mix",      Percent),
    sel (Param::ChorusModeSel, "Chorus Mode",   CHORUS_NAMES),
    flt (Param::ChorusRate,  "Chorus Rate",     Hertz),
    flt (Param::ChorusDepth, "Chorus Depth",    Percent),
    flt (Param::TapeWow,     "Tape Wow",        Percent),
    flt (Param::TapeFlutter, "Tape Flutter",    Percent),
    flt (Param::TapeDrive,   "Tape Drive",      Percent),
    flt (Param::TapeAge,     "Tape Age",        Percent),
    flt (Param::BdLevel,   "Kick Level",      Percent),
    flt (Param::BdTune,    "Kick Tune",       Fraction),
    flt (Param::BdAttack,  "Kick Attack",     Fraction),
    flt (Param::BdDecay,   "Kick Decay",      Fraction),
    flt (Param::BdSweep,   "Kick Sweep",      Fraction),
    flt (Param::BdDrive,   "Kick Drive",      Fraction),
    flt (Param::SdLevel,   "Snare Level",     Percent),
    flt (Param::SdTune,    "Snare Tune",      Fraction),
    flt (Param::SdTone,    "Snare Tone",      Fraction),
    flt (Param::SdSnappy,  "Snare Snappy",    Fraction),
    flt (Param::SdDecay,   "Snare Decay",     Fraction),
    flt (Param::RsLevel,   "Rim Shot Level",  Percent),
    flt (Param::RsTune,    "Rim Shot Tune",   Fraction),
    flt (Param::CpLevel,   "Clap Level",      Percent),
    flt (Param::CpDecay,   "Clap Decay",      Fraction),
    flt (Param::HhLevel,   "Hi-Hat Level",    Percent),
    flt (Param::HhTune,    "Hi-Hat Tune",     Fraction),
    flt (Param::HhMetal,   "Hi-Hat Metal",    Fraction),
    flt (Param::ChDecay,   "Closed Hat Decay", Fraction),
    flt (Param::OhDecay,   "Open Hat Decay",  Fraction),
    flt (Param::DrumDrive, "Drum Bus Drive",  Percent),

    // --- Appended later --------------------------------------------------
    sel (Param::CircuitSel, "Circuit",     CIRCUIT_NAMES),
    flt (Param::SubLevel,   "Sub Oscillator", Percent),
    flt (Param::Glide,      "Glide",       Plain(" s")),
    sel (Param::Osc2Wave,   "Oscillator 2 Waveform", WAVE_NAMES),
    flt (Param::Osc2Pitch,  "Oscillator 2 Pitch",    Plain(" st")),
    flt (Param::Osc2Level,  "Oscillator 2 Level",    Percent),
    sel (Param::Osc3Wave,   "Oscillator 3 Waveform", WAVE_NAMES),
    flt (Param::Osc3Pitch,  "Oscillator 3 Pitch",    Plain(" st")),
    flt (Param::Osc3Level,  "Oscillator 3 Level",    Percent),
    sel (Param::SyncSel,    "Oscillator Sync", SYNC_NAMES),
    flt (Param::RingAmount, "Ring Modulation", Percent),
    flt (Param::OscFm,      "Oscillator FM",   Percent),
    flt (Param::KeyTrack,   "Key Tracking",    Percent),
    flt (Param::MixSaw,     "Oscillator 1 Mix Sawtooth", Percent),
    flt (Param::MixPulse,   "Oscillator 1 Mix Pulse",    Percent),
    flt (Param::MixTri,     "Oscillator 1 Mix Triangle", Percent),
    flt (Param::MixSine,    "Oscillator 1 Mix Sine",     Percent),
    flt (Param::Unison,        "Unison Voices", Plain("")),
    flt (Param::UnisonDetune,  "Unison Detune", Plain(" ct")),
    flt (Param::ReverbTone,  "Reverb Tone",     Hertz),
    flt (Param::ReverbPre,   "Reverb Predelay", Plain(" s")),
    flt (Param::ReverbLowcut, "Reverb Low Cut", Hertz),
    flt (Param::DrumTone,  "Drum Bus Tone",   Fraction),
    flt (Param::Spread,    "Stereo Spread",   Percent),
    flt (Param::Width,     "Stereo Width",    Percent),
    flt (Param::VelAmp,    "Velocity to Level",  Percent),
    flt (Param::VelFilter, "Velocity to Filter", Plain(" oct")),
    sel (Param::MonoSel,   "Voice Mode", MONO_NAMES),
    flt (Param::ChorusHiss,  "Chorus Hiss",     Percent),
    sel (Param::CompIn,        "Bus Compressor",           COMP_IN_NAMES),
    flt (Param::CompThreshold, "Bus Compressor Threshold", Plain(" dB")),
    sel (Param::CompRatio,     "Bus Compressor Ratio",     COMP_RATIO_NAMES),
    sel (Param::CompAttack,    "Bus Compressor Attack",    COMP_ATTACK_NAMES),
    sel (Param::CompRelease,   "Bus Compressor Release",   COMP_RELEASE_NAMES),
    flt (Param::CompMakeup,    "Bus Compressor Make-Up",   Plain(" dB")),
    flt (Param::CompMix,       "Bus Compressor Mix",       Percent),
    flt (Param::CompScHpf,     "Bus Compressor Sidechain High-Pass", Hertz),
    flt (Param::EchoWet,       "Echo Mix",       Percent),
    flt (Param::EchoTime,      "Echo Time",      Seconds),
    flt (Param::EchoFeedback,  "Echo Feedback",  Percent),
    flt (Param::EchoTone,      "Echo Tone",      Hertz),
    flt (Param::EchoPingPong,  "Echo Ping-Pong", Percent),
    flt (Param::PitchEnv,       "Pitch Envelope Amount", Plain(" st")),
    flt (Param::PitchEnvTime,   "Pitch Envelope Time",   Seconds),
    flt (Param::PitchEnvCurve,  "Pitch Envelope Curve",  Plain("")),
    sel (Param::KeySync,        "Oscillator Key Sync",   KEY_SYNC_NAMES),
    flt (Param::ShaperDrive,    "Drive Stage",           Plain(" dB")),
    sel (Param::ShaperModeSel,  "Drive Stage Curve",     SHAPER_NAMES),
    flt (Param::Osc1Level,      "Oscillator 1 Level",    Percent),
    flt (Param::Supersaw,       "Supersaw",              Percent),
    flt (Param::SupersawDetune, "Supersaw Detune",       Percent),
    flt (Param::SupersawMix,    "Supersaw Mix",          Percent),
    flt (Param::NoiseOsc,       "Noise Oscillator",      Percent),
    flt (Param::NoiseCutoff,    "Noise Filter Cutoff",   Hertz),
    flt (Param::NoiseRes,       "Noise Filter Resonance", Percent),
    sel (Param::NoiseModeSel,   "Noise Filter Mode",     NOISE_MODE_NAMES),
    sel (Param::SpreadMode,     "Stereo Spread Mode",    SPREAD_MODE_NAMES),
    flt (Param::BdSweepTime,    "Kick Sweep Time",       Plain(" s")),
    flt (Param::BdSweepCurve,   "Kick Sweep Curve",      Plain("")),
    flt (Param::VelEnv,         "Velocity to Filter Envelope", Plain(" oct")),
    flt (Param::LfoPerBeat,     "LFO Cycles per Beat",   Plain("")),
    flt (Param::TomLevel,       "Tom Level",             Percent),
    flt (Param::TomDecay,       "Tom Decay",             Fraction),
    flt (Param::LowTomTune,     "Low Tom Tune",          Plain(" st")),
    flt (Param::MidTomTune,     "Mid Tom Tune",          Plain(" st")),
    flt (Param::HighTomTune,    "High Tom Tune",         Plain(" st")),
    sel (Param::DrumKit,        "Drum Kit",              DRUM_KIT_NAMES),
    flt (Param::BreakRoom,      "Break Kit Room",        Fraction),
    flt (Param::BreakDust,      "Break Kit Dust",        Fraction),
    sel (Param::DrumKeys,       "Keys Play",             KEYS_PLAY_NAMES),
    flt (Param::CrashLevel,     "Crash Level",           Percent),
    flt (Param::CrashTune,      "Crash Tune",            Plain(" st")),
    flt (Param::CrashDecay,     "Crash Decay",           Fraction),
    flt (Param::RideLevel,      "Ride Level",            Percent),
    flt (Param::RideTune,       "Ride Tune",             Plain(" st")),
    flt (Param::RideDecay,      "Ride Decay",            Fraction),
    flt (Param::Macro1,         "Macro 1",               Percent),
    flt (Param::Macro2,         "Macro 2",               Percent),
    flt (Param::Macro3,         "Macro 3",               Percent),
    flt (Param::Macro4,         "Macro 4",               Percent),
    flt (Param::Macro5,         "Macro 5",               Percent),
    flt (Param::Macro6,         "Macro 6",               Percent),
    flt (Param::Macro7,         "Macro 7",               Percent),
    flt (Param::Macro8,         "Macro 8",               Percent),
    sel (Param::EchoBeats,      "Echo Sync",             ECHO_SYNC_NAMES),
    flt (Param::TapeAzimuth,    "Tape Azimuth",          Plain(" us")),
    sel (Param::Drum909,        "909 Version",           DRUM_909_NAMES),
];

/// Parameters that are NOT host-automation knobs and are deliberately kept
/// off the surface. They still exist in the engine and reach it by their own
/// route; exposing them as static Logic knobs would be meaningless.
///
///  - MIDI / performance events: they arrive as note/CC/pitch-bend messages
///    or as the UI's keyboard register, not as automation.
///  - The voice box (vocoder): inert without a modulator source (lyrics or a
///    recording), which the plugin instrument has no way to feed.
///  - The tape deck (sampler): routes to sampler slots; the plugin has no
///    loaded reel.
///  - The mixer desk: per-track, channel-scoped strip controls addressed as
///    `track.param` inside a song — no single global meaning in a plugin.
///
/// Referenced only by the completeness test; it documents intent for readers
/// and is the backstop that keeps the surface honest.
#[cfg_attr(not(test), allow(dead_code))]
const EXCLUDED: &[Param] = &[
    // MIDI / performance
    Param::UiOctave,
    Param::PitchBendSemis,
    Param::ModWheel,
    Param::SustainPedal,
    // Voice box
    Param::VoxLevel,
    Param::VoxDry,
    Param::VoxBreath,
    Param::VoxClarity,
    Param::VoxVibrato,
    Param::VoxModeSel,
    Param::VoxIntonation,
    // Tape deck (sampler slots)
    Param::SmpPitch,
    Param::SmpStart,
    Param::SmpGain,
    Param::SmpPan,
    Param::SmpAttack,
    Param::SmpRelease,
    Param::SmpCutoff,
    Param::SmpRes,
    Param::SmpFormant,
    Param::SmpFormantKeep,
    Param::VoxFormant,
    Param::Stutter,
    Param::Reverse,
    Param::TapeStop,
    Param::Gran,
    Param::GranSize,
    Param::GranDensity,
    Param::GranPos,
    Param::GranSpray,
    Param::GranPitch,
    Param::GranPitchScatter,
    Param::GranPanScatter,
    Param::GranReverse,
    Param::GranFreeze,
    Param::GranJitter,
    Param::GranSend,
    Param::SpecFreeze,
    Param::SpecBlur,
    Param::SpecShift,
    Param::SpecPitch,
    Param::SpecMorph,
    Param::SpecGate,
    Param::SpecTilt,
    Param::SpecMix,
    Param::Azimuth,
    Param::Elevation,
    Param::Distance,
    Param::Orbit,
    Param::PosX,
    Param::PosY,
    Param::PosZ,
    Param::Doppler,
    Param::BodyMix,
    Param::BodyMorph,
    Param::StutterHalve,
    Param::TapeStopCurve,
    // Mixer desk (per-track strips, the song's post-effects arrangement
    // trim, a track's own pitch CV) + the song-only chorus insert override
    Param::Output,
    Param::PitchShift,
    Param::TrackGain,
    Param::TrackPan,
    Param::TrackStereo,
    Param::StereoFrom,
    Param::MonoBelow,
    // a song part's first slot on the voice cards' fan
    Param::SpreadCard,
    Param::ReverbSend,
    Param::SpringSend,
    Param::ChorusSend,
    Param::EchoSend,
    Param::DuckAmount,
    Param::DuckRelease,
    Param::DuckAttack,
    Param::DuckHold,
    Param::DuckLevel,
    Param::TrackComp,
    Param::ShapeDepth,
    Param::ShapeSmooth,
    Param::Dist,
    Param::DistMode,
    Param::DistMix,
    Param::Ott,
    Param::DeEss,
    Param::EqLow,
    Param::EqLowFreq,
    Param::EqMid,
    Param::EqMidFreq,
    Param::EqMidQ,
    Param::EqHigh,
    Param::EqHighFreq,
    Param::FltMode,
    Param::FltCutoff,
    Param::FltQ,
    Param::FltDrive,
    Param::FltMix,
    // (a track's own worn tape; the plug-in's is the TAPE section's)
    Param::TrackWow,
    Param::TrackFlutter,
    Param::TrackAge,
    Param::TrackHiss,
    // Cross-track routes need a second track to listen to
    Param::XFm,
    Param::XFilterFm,
    Param::XRing,
    Param::Feed,
    Param::FeedTime,
    Param::FeedTone,
    Param::FeedLimit,
    Param::ChorusMix,
    // Note bends are written on song notes (`C4:2>G3`); their curve has
    // nothing to shape in a plugin
    Param::BendCurve,
    // The song's master peak control (a clipper and a look-ahead limiter
    // before the arrangement trim): a mastering stage for bounces, not an
    // instrument knob — a host has its own on the master bus
    Param::Clip,
    Param::Limit,
    Param::LimitCeiling,
    Param::LimitRelease,
    // Physical-model instruments live on song tracks (`track NAME string`,
    // `modal=`), each its own body; the plugin's voices are the synth's
    Param::StrExcite,
    Param::StrDecay,
    Param::GtrPos,
    Param::GtrFinger,
    Param::GtrEdge,
    Param::GtrPalm,
    Param::GtrAction,
    Param::GtrStrum,
    Param::GtrHuman,
    Param::GtrVibRate,
    Param::GtrAngle,
    Param::GtrPush,
    Param::GtrLoss,
    Param::GtrSlide,
    Param::GtrSqueak,
    Param::VlnBow,
    Param::VlnForce,
    Param::VlnPos,
    Param::VlnVib,
    Param::VlnVibRate,
    Param::VlnMute,
    Param::VlnLoss,
    Param::VlnHuman,
    Param::PnoTone,
    Param::PnoLid,
    Param::PnoDetune,
    Param::PnoPedal,
    Param::PnoCorda,
    Param::PnoRes,
    Param::PnoNoise,
    Param::PnoWidth,
    Param::PnoMic,
    Param::PnoDecay,
    Param::PnoStretch,
    Param::VlnDyn,
    Param::VlnPort,
    // the metal plate
    Param::PltExcite,
    Param::PltX,
    Param::PltY,
    Param::PltHard,
    Param::PltForce,
    Param::PltSpeed,
    Param::PltMode,
    Param::PltTune,
    Param::PltAim,
    Param::PltTouch,
    Param::PltTouchX,
    Param::PltTouchY,
    Param::PltHold,
    Param::PltDecay,
    Param::PltDamp,
    Param::PltBloom,
    Param::PltBright,
    Param::PltSpread,
    Param::PltSplit,
    Param::PltMute,
    Param::StrDamp,
    Param::StrStiff,
    Param::StrPos,
    Param::StrHard,
    Param::StrPressure,
    Param::StrMute,
    Param::ModalExcite,
    Param::ModalDecay,
    Param::ModalDamp,
    Param::ModalStretch,
    Param::ModalBright,
    Param::ModalSpread,
    Param::ModalModes,
    Param::ModalHard,
    Param::ModalBurst,
    Param::ModalMute,
    Param::ModalSeed,
    Param::ModalDiffuse,
    Param::ExciteGain,
    Param::AddPartials,
    Param::AddTilt,
    Param::AddOdd,
    Param::AddStretch,
    Param::AddSpread,
    Param::AddCombDepth,
    Param::AddCombFreq,
    Param::AddCombPhase,
    Param::AddWidth,
    Param::GrlOpen,
    Param::GrlRough,
    Param::GrlFold,
    Param::GrlSize,
    Param::GrlBreath,
    Param::GrlPath,
    Param::GrlWalk,
];

/// THE host parameter table, built from the presentation rows above with
/// each row's range/taper read straight from `Param::knob_range` (the
/// table range, except the 909 voice levels' stock 0..1). Order here is
/// the order hosts display parameters in, and the index is the Audio Unit
/// parameter ID.
pub fn param_defs() -> Vec<ParamDef> {
    PRESENTATION
        .iter()
        .map(|row| {
            let (min, max, _curve) = row.param.knob_range();
            let id = row.param.name();
            let default = init_value(row.param);
            match row.kind {
                Kind::Float { display } => ParamDef::Float(FloatDef {
                    id,
                    name: row.name,
                    param: row.param,
                    min,
                    max,
                    default,
                    display,
                }),
                Kind::Choice { variants } => ParamDef::Choice(ChoiceDef {
                    id,
                    name: row.name,
                    param: row.param,
                    variants,
                    // the switch position Init's value sits on (the ratio
                    // switch's 4:1 is position 1)
                    default: row.param.switch_index(default) as usize,
                }),
            }
        })
        .collect()
}

/// The Init patch's setting for `param`: THE default of every host
/// parameter. A power-on state is a patch like any other (the Polymoog comes
/// on in Preset 8, Patina in Init), so the defaults are read out of that
/// patch rather than kept in a second list that could disagree with it.
/// `init_patch_sets_every_host_parameter` pins that none is missing.
fn init_value(param: Param) -> f32 {
    crate::patch::init_value(param)
        .unwrap_or_else(|| panic!("the Init patch does not set `{}`", param.name()))
}

/// What `patch` sets every entry of the table to. It is loaded into an engine
/// and read back, so it means here what it means in the app.
pub fn patch_values(defs: &[ParamDef], patch: &str) -> Result<Vec<f32>, String> {
    let mut vm = VoiceManager::new(48000.0, 1);
    crate::patch::load(&mut vm, patch)?;
    let value = |def: &ParamDef| {
        let p = def.param();
        p.read(&vm.params).map_or(def.default_value(), |v| p.switch_index(v))
    };
    Ok(defs.iter().map(value).collect())
}

/// The knobs as the Audio Unit saves them: one line for each, `<id> <value>`.
/// `{:?}` on f32 round-trips exactly through str::parse. Then the `macro`
/// lines, which an older Patina skips.
pub fn state_text(defs: &[ParamDef], value: impl Fn(usize) -> f32, wiring: &Wiring) -> String {
    let knobs: String = defs.iter().enumerate().map(|(i, def)| format!("{} {:?}\n", def.id(), value(i))).collect();
    knobs + &wiring.text(&wiring.starts())
}

/// Where every knob stands in a saved sound. One without a line is where it was
/// before it existed (`unsaid`). A line for no knob of ours, or without a number,
/// says nothing.
pub fn state_values(defs: &[ParamDef], text: &str) -> Vec<f32> {
    let mut values: Vec<f32> = defs.iter().map(ParamDef::unsaid).collect();
    for (id, value) in text.lines().filter_map(|line| line.split_once(' ')) {
        let knob = defs.iter().position(|def| def.id() == id);
        if let (Some(i), Ok(value)) = (knob, value.trim().parse()) {
            values[i] = value;
        }
    }
    values
}

/// The lines of a saved sound that this Patina can't read, as they stand there: a
/// newer one wrote them. The Audio Unit saves them again, so that a project loses
/// nothing on its way through an older Patina.
pub fn unread_lines(defs: &[ParamDef], text: &str) -> String {
    let macros_read = Wiring::of_state(text).is_ok();
    let unread = |line: &&str| match line.split_once(' ') {
        Some(("macro", _)) => !macros_read,
        Some((id, _)) => !id.is_empty() && defs.iter().all(|def| def.id() != id),
        None => false,
    };
    text.lines().filter(unread).map(|line| format!("{line}\n")).collect()
}

/// What a host calls entry `i` of `defs`: a macro goes by the name its patch
/// gives it. (One that is called like a knob says what it is, because people
/// and `--export-logic` find a knob by its name.)
pub fn title(defs: &[ParamDef], i: usize, wiring: &Wiring) -> String {
    let Some((_, name, _)) = wiring.macros().find(|m| m.0 == defs[i].param()) else {
        return defs[i].name().to_string();
    };
    let title = name.title();
    match defs.iter().any(|def| def.name().eq_ignore_ascii_case(&title)) {
        true => format!("{title} (macro)"),
        false => title,
    }
}

/// Route one MIDI note-on to the keyboard voices or, on GM channel 10
/// (0-indexed 9), the live 909 board (board 0; a song's further kit
/// tracks have boards of their own). Velocity is 0..1.
/// Channel 10 is the GM drum convention, but hosts built around software
/// instruments (Logic) give the user no way to choose a MIDI channel — so
/// the board also always answers the reserved sliver at the bottom of the
/// range, on every channel. Those notes are below anything playable, so the
/// keyboard voices lose nothing. With "Keys Play" on Drums every note is the
/// board's, on every channel (`VoiceManager::note_on`).
pub fn note_on(vm: &mut VoiceManager, channel: u8, note: u8, velocity: f32) {
    if channel == 9 || crate::drums::is_low_drum_note(note) {
        vm.note_on_channel(note, velocity, crate::drums::DRUM_CHANNEL);
    } else {
        vm.note_on(note, velocity);
    }
}

pub fn note_off(vm: &mut VoiceManager, channel: u8, note: u8) {
    // Drum hits are one-shots — they ring out on their own envelopes, so a
    // note-off must not chase them (and must not stop a keyboard voice that
    // never started).
    if channel != 9 && !crate::drums::is_low_drum_note(note) {
        vm.note_off(note);
    }
}

/// The pitch wheel and the controllers of a front end. The engine takes a bend in semitones and is replaced at every
/// reset; how far the wheel bends is kept here.
pub struct Wheels {
    /// Where the pitch wheel stands, -1..1.
    bend: f32,
    /// Semitones it bends at either end.
    range: f32,
    /// The registered parameter (CC 101, 100) that data entry (CC 6, 38) sets now.
    entry: [u8; 2],
}

/// The registered parameter for the pitch wheel's range.
const BEND_RANGE: [u8; 2] = [0, 0];
const NO_ENTRY: [u8; 2] = [127, 127];

impl Default for Wheels {
    fn default() -> Self {
        Self { bend: 0.0, range: PITCH_BEND_SEMITONES, entry: NO_ENTRY }
    }
}

impl Wheels {
    /// A new engine starts with the wheel in the middle.
    pub fn engine_changed(&mut self) {
        self.bend = 0.0;
    }

    /// Move the pitch wheel to `to`, -1..1.
    pub fn bend(&mut self, vm: &mut VoiceManager, to: f32) {
        self.bend = to;
        vm.set_pitch_bend(to * self.range);
    }

    /// A MIDI controller, `value` 0..1.
    pub fn control(&mut self, vm: &mut VoiceManager, cc: u8, value: f32) {
        let number = (value * 127.0).round() as u8;
        match cc {
            1 => vm.set_mod_wheel(value),
            64 => vm.set_sustain_pedal(value >= 0.5),
            120 => vm.panic(),
            123 => vm.all_notes_off(),
            // Reset all controllers: hosts send it at a stop, so that nothing stays bent or held
            121 => {
                vm.set_mod_wheel(0.0);
                vm.set_sustain_pedal(false);
                self.bend(vm, 0.0);
                self.entry = NO_ENTRY;
            }
            101 => self.entry[0] = number,
            100 => self.entry[1] = number,
            // (another maker's parameter: the next data entry is not for the wheel)
            98 | 99 => self.entry = NO_ENTRY,
            // Semitones, then cents
            6 | 38 if self.entry == BEND_RANGE => {
                self.range = match cc {
                    6 => number as f32,
                    _ => self.range.floor() + number.min(99) as f32 / 100.0,
                };
                self.bend(vm, self.bend);
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {

    /// Logic gives software-instrument tracks no MIDI-channel control, so
    /// the reserved bottom sliver has to reach the 909 on ANY channel or the
    /// drums are unplayable there. Notes above the sliver must still be
    /// keyboard voices on non-drum channels.
    #[test]
    fn bottom_sliver_always_reaches_the_drums() {
        for note in 0..=crate::drums::LOW_DRUM_LAST {
            assert!(
                crate::drums::is_low_drum_note(note),
                "note {note} should be a drum"
            );
        }
        assert!(!crate::drums::is_low_drum_note(
            crate::drums::LOW_DRUM_LAST + 1
        ));
        // The sliver sits below any playable key, so nothing musical is lost.
        assert!(
            crate::drums::LOW_DRUM_LAST < 21,
            "sliver must stay below A0"
        );
    }

    /// The kit patches: the usual drum notes on a track that is not on channel
    /// 10, as none is in Logic. A key that was down before still comes up, and
    /// the next patch gives the keyboard back.
    #[test]
    fn the_keys_play_the_drums_when_asked() {
        use crate::drums::DrumVoice;
        let held = |vm: &VoiceManager| vm.voices.iter().filter(|v| v.is_held()).count();
        let hit = |vm: &VoiceManager| vm.drum_activity().iter().any(|&level| level > 0.0);
        let mut vm = VoiceManager::new(48_000.0, 2);
        note_on(&mut vm, 0, 36, 1.0);
        assert!(held(&vm) > 0 && !hit(&vm), "a kick nobody asked for");
        Param::DrumKeys.apply(&mut vm, 1.0);
        note_off(&mut vm, 0, 36);
        assert_eq!(held(&vm), 0, "the key from before hangs");
        note_on(&mut vm, 0, 60, 1.0);
        assert!(held(&vm) == 0 && !hit(&vm), "no drum has this note");
        // (a hand on the crash makes no sound)
        for voice in DrumVoice::ALL.into_iter().filter(|&v| v != DrumVoice::CrashChoke) {
            let mut vm = VoiceManager::new(48_000.0, 2);
            Param::DrumKeys.apply(&mut vm, 1.0);
            note_on(&mut vm, 0, voice.gm_note(), 1.0);
            for _ in 0..64 {
                vm.render_next();
            }
            assert!(vm.drum_activity()[voice.pad_index()] > 0.0 && held(&vm) == 0, "{voice:?}");
        }
        crate::patch::load(&mut vm, crate::patch::FACTORY[1].1).unwrap();
        note_on(&mut vm, 0, 36, 1.0);
        assert!(held(&vm) > 0 && !hit(&vm), "the next patch still plays drums");
    }

    /// A kit from the bank, picked in a host, plays the drums on General MIDI's keys on an ordinary channel. Middle C,
    /// which is no drum, changes nothing: the synth is not behind it. With the next sound the keys are the synth's again.
    #[test]
    fn a_kit_from_the_bank_plays_on_the_usual_drum_keys() {
        const SR: f32 = 48000.0;
        let defs = param_defs();
        // How much a fifth of a second holds after a key, or after none
        let heard = |patch: &str, key: Option<u8>| -> f32 {
            let mut vm = engine(SR);
            let values = patch_values(&defs, patch).unwrap();
            Knobs::new(&defs).turn(&defs, &mut vm, 0, |i| values[i]);
            if let Some(note) = key {
                note_on(&mut vm, 0, note, 0.9);
            }
            (0..9600).map(|_| vm.render_next()).map(|(l, r)| l * l + r * r).sum()
        };
        let kits: Vec<_> = crate::patch::FACTORY.iter().filter(|(name, _)| name.ends_with("Kit")).collect();
        assert_eq!(kits.len(), 4);
        for (name, patch) in kits {
            let rest = heard(patch, None);
            for note in [36, 38, 42, 46, 49, 51, 0] {
                assert!(heard(patch, Some(note)) > rest + 1e-3, "{name}: note {note} is silent");
            }
            assert_eq!(heard(patch, Some(60)), rest, "{name}: middle C plays");
        }
        let (_, ember) = crate::patch::FACTORY[1];
        assert!(heard(ember, Some(60)) > heard(ember, None) + 1e-3, "Ember's middle C is silent");
    }

    /// Saved projects hold on to all of this. Settings are stored by id (a
    /// switch by its position), automation by the position in the table (Audio
    /// Unit) or as a fraction of the range (CLAP, VST3). A sound that leaves a
    /// knob out has it at its default. Change a line that has shipped, and old
    /// projects play something else.
    #[test]
    fn saved_projects_find_their_knobs() {
        let line = |def: &ParamDef| match def {
            ParamDef::Float(f) => {
                let log = if matches!(f.display, Display::Seconds | Display::Hertz) { " log" } else { "" };
                format!("{} {} to {}{log} (default {})", f.id, f.min, f.max, f.default)
            }
            ParamDef::Choice(c) => format!("{}: {} (default {})", c.id, c.variants.join(", "), c.variants[c.default]),
        };
        let table: Vec<String> = param_defs().iter().map(line).collect();
        let shipped: Vec<&str> = include_str!("host_params_shipped.txt").lines().collect();
        for (i, (now, then)) in table.iter().zip(&shipped).enumerate() {
            assert_eq!(now, then, "parameter {i} changed: saved projects would play something else");
        }
        assert_eq!(
            table.len(),
            shipped.len(),
            "a new parameter goes at the end of PRESENTATION and of host_params_shipped.txt"
        );
    }

    /// A sound may say little, or things nobody understands.
    #[test]
    fn a_short_sound_has_the_rest_as_it_was() {
        let defs = param_defs();
        let at = |id: &str| defs.iter().position(|d| d.id() == id).unwrap();
        let values = state_values(&defs, "cutoff 02500.\n\nresonance much\nwarble 0.3\nalone\nwaveform 3\n");
        for (i, def) in defs.iter().enumerate() {
            let want = match i {
                _ if i == at("cutoff") => 2500.0,
                _ if i == at("waveform") => 3.0,
                _ if i == at("dr_909") => crate::drums::SAVED_909,
                _ => def.default_value(),
            };
            assert_eq!(values[i], want, "`{}`", def.id());
        }
    }

    /// The 909s are called what a song calls them, and `kit=` puts the knob there.
    #[test]
    fn a_909_has_one_name() {
        for (at, name) in DRUM_909_NAMES.iter().enumerate() {
            let song = crate::song::parse_song_text(&format!("track a kit={name}\nBD\n")).unwrap();
            let mut vm = VoiceManager::new(48000.0, 1);
            let mut player = crate::song::Player::new(&mut vm, song);
            // (a song begins a little after its player)
            (0..96000).for_each(|_| player.step(&mut vm));
            assert_eq!(vm.params.dr_909, at as f32, "{name}");
        }
    }

    /// The 909 Kit as Patina 0.1.1 saved it with a project, and how a build from
    /// before 0.1.0 saved its 115 knobs where they start. All drums are what they
    /// were: the energy of four hits of each, as those two played them. (To the bit
    /// it is only on the same machine: a Mac's sine isn't Linux's.)
    #[test]
    fn a_saved_909_has_the_drums_it_had() {
        const WAS: [(&str, &[(u8, f64)]); 2] = [
            (include_str!("../tests/data/909_kit_saved_by_0_1_1.txt"), &[
                (36, 316.60396), (37, 12.057553), (38, 39.985866), (39, 12.30662), (42, 0.63062411),
                (44, 0.63062411), (46, 9.7479612), (43, 123.66366), (47, 85.377313), (50, 53.918922),
                (49, 24.142937), (51, 1.3876101), (53, 4.7609446),
            ]),
            (include_str!("../tests/data/start_saved_before_0_1_0.txt"), &[
                (0, 414.90255), (1, 6.0473094), (2, 58.142287), (3, 4.0565033), (4, 0.11420356),
                (5, 1.3546769),
            ]),
        ];
        let defs = param_defs();
        let play = |text: &str, note: u8| {
            let mut vm = engine(48000.0);
            for (def, value) in defs.iter().zip(state_values(&defs, text)) {
                def.apply(&mut vm, value);
            }
            let mut energy = 0.0f64;
            for velocity in [1.0, 0.3, 0.7, 0.5] {
                note_on(&mut vm, 0, note, velocity);
                for _ in 0..12000 {
                    energy += (vm.render_next().0 as f64).powi(2);
                }
            }
            energy
        };
        for (case, (saved, drums)) in WAS.iter().enumerate() {
            for &(note, was) in *drums {
                let is = play(saved, note);
                assert!((is / was - 1.0).abs() < 1e-4, "case {case}, note {note}: {is}, and it was {was}");
            }
            let (note, was) = drums[0];
            let todays = play(&format!("{saved}dr_909 0.0\n"), note);
            assert!((todays / was - 1.0).abs() > 0.01, "case {case}: today's kick is the first one's");
        }
    }

    /// A sound from a later Patina: the knob and the macro that this one doesn't
    /// know are kept, and of our own lines none.
    #[test]
    fn the_lines_of_a_newer_patina_are_kept() {
        let defs = param_defs();
        let ours = "cutoff 900.0\nresonance much\nmacro growl=0.4 cutoff=200..6000\n\nalone\n";
        assert_eq!(unread_lines(&defs, ours), "");
        let newer = "cutoff 900.0\nwarble 0.3\nmacro growl=0.4 warble=0..1\n";
        assert_eq!(unread_lines(&defs, newer), "warble 0.3\nmacro growl=0.4 warble=0..1\n");
    }

    /// The same for the way in between. In an Audio Unit a time or a frequency
    /// is its knob's place, 0 to 1, and lanes are drawn on that. (The CLAP and
    /// the VST3 have a curve of their own: `plugin::tests`.)
    #[test]
    fn a_place_on_a_knob_means_the_same() {
        for def in param_defs() {
            let ParamDef::Float(f) = def else { continue };
            if !matches!(f.display, Display::Seconds | Display::Hertz) {
                continue;
            }
            for place in [0.0f32, 0.1, 0.25, 0.5, 0.75, 1.0] {
                let (then, now) = (f.min * (f.max / f.min).powf(place), f.param.midi_value(place));
                assert!((now / then - 1.0).abs() < 1e-5, "`{}` at {place} was {then} and is {now}", f.id);
            }
        }
    }

    use super::*;
    use crate::song::PARAM_DEFS;

    /// Structural completeness: every engine parameter is either presented
    /// to hosts or explicitly excluded — never silently dropped, never both.
    #[test]
    fn every_param_is_accounted_for() {
        for def in PARAM_DEFS {
            let p = def.param;
            let presented = PRESENTATION.iter().any(|r| r.param == p);
            let excluded = EXCLUDED.contains(&p);
            assert!(
                presented ^ excluded,
                "{} must be in exactly one of PRESENTATION / EXCLUDED (presented={presented}, excluded={excluded})",
                def.name
            );
        }
    }

    /// The engine holds what the host shows, whichever knob was turned last.
    /// Where it does not, a project sounds different after it is reopened,
    /// because that sends every value again. (Waveform used to turn
    /// oscillators 2 and 3 along behind the host's back.)
    #[test]
    fn a_reopened_project_sounds_like_the_one_saved() {
        let defs = param_defs();
        // Two settings for every knob, away from its default
        let setting = |def: &ParamDef, second: bool| match def {
            ParamDef::Float(f) => f.min + (f.max - f.min) * if second { 0.6 } else { 0.3 },
            ParamDef::Choice(c) => ((c.default + 1 + second as usize) % c.variants.len()) as f32,
        };
        let mut vm = VoiceManager::new(44100.0, 1);
        let mut knobs = Knobs::new(&defs);
        for turned in 0..defs.len() {
            knobs.turn(&defs, &mut vm, 0, |i| setting(&defs[i], false));
            knobs.turn(&defs, &mut vm, 0, |i| setting(&defs[i], i == turned));
            for _ in 0..441 {
                knobs.glide(&defs, &mut vm);
            }
            for (i, def) in defs.iter().enumerate() {
                let shown = setting(def, i == turned);
                let shown = match def {
                    ParamDef::Float(_) => shown,
                    ParamDef::Choice(c) => c.param.switch_value(shown),
                };
                let held = def.param().read(&vm.params).expect("the engine can be read back");
                assert!(
                    (held - shown).abs() <= 1e-4 * shown.abs().max(1.0),
                    "after `{}` was turned, `{}` shows {shown} and plays {held}",
                    defs[turned].id(),
                    def.id()
                );
            }
        }
    }

    /// A preset that takes the drive off a ringing kick: no sample is far from the one before. How far depends on where
    /// the kick is in its swing just then, so it is struck at ten moments, over the length of one swing.
    #[test]
    fn a_ringing_kick_loses_its_drive_without_a_click() {
        let defs = param_defs();
        let at = |id: &str| defs.iter().position(|d| d.id() == id).unwrap();
        let (drive, level, decay) = (at("bd_drive"), at("bd_level"), at("bd_decay"));
        const BLOCK: usize = 512;
        const SWITCH: usize = 12 * BLOCK;
        let (mut peak, mut step) = (0.0f32, 0.0f32);
        for strike in (0..10).map(|n| SWITCH - 4800 + 100 * n) {
            let (mut vm, mut knobs) = (engine(48000.0), Knobs::new(&defs));
            let mut last = 0.0f32;
            for i in 0..2 * SWITCH {
                if i % BLOCK == 0 {
                    knobs.turn(&defs, &mut vm, BLOCK, |k| match k {
                        _ if k == drive => f32::from(i < SWITCH),
                        _ if k == level || k == decay => 1.0,
                        _ => defs[k].default_value(),
                    });
                }
                if i == strike {
                    note_on(&mut vm, 9, 36, 0.8);
                }
                knobs.glide(&defs, &mut vm);
                let heard = vm.render_next().0;
                if i >= SWITCH {
                    (peak, step) = (peak.max(heard.abs()), step.max((heard - last).abs()));
                }
                last = heard;
            }
        }
        assert!(peak > 0.05, "the kick doesn't ring any more: {peak}");
        assert!(step < 0.05, "a step of {step} at a peak of {peak}");
    }

    /// A sine from the wave switch, then the same sine from the mixer, then from the switch again: nobody hears a
    /// change. (The mixer's level used to glide up from 0, and the note was all but silent for a block.)
    #[test]
    fn the_mixer_takes_over_in_one_step() {
        let defs = param_defs();
        let at = |id: &str| defs.iter().position(|d| d.id() == id).unwrap();
        let (wave, sine) = (at("waveform"), at("mix_sine"));
        const BLOCK: usize = 512;
        let play = |mixer: std::ops::Range<usize>| {
            let (mut vm, mut knobs) = (engine(48000.0), Knobs::new(&defs));
            let mut heard = Vec::new();
            for block in 0..60 {
                let on = mixer.contains(&block);
                knobs.turn(&defs, &mut vm, BLOCK, |i| match i {
                    _ if i == wave => 0.0,
                    _ if i == sine => f32::from(on),
                    _ => defs[i].default_value(),
                });
                if block == 0 {
                    note_on(&mut vm, 0, 69, 0.8);
                }
                for _ in 0..BLOCK {
                    knobs.glide(&defs, &mut vm);
                    heard.push(vm.render_next().0);
                }
            }
            heard
        };
        let (switch, both) = (play(0..0), play(20..40));
        let loud = |x: &[f32]| x.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        let peak = loud(&switch[20 * BLOCK..40 * BLOCK]);
        assert!(peak > 0.01, "nothing plays: {peak}");
        let off: Vec<f32> = switch.iter().zip(&both).map(|(a, b)| a - b).collect();
        assert!(loud(&off) < peak * 0.01, "{} off at a peak of {peak}", loud(&off));
    }

    /// A knob the host moves in stairs reaches the engine as a ramp as long as
    /// the block, in steps too small to hear, and ends where the host has it.
    /// A new engine starts with its knobs in place.
    #[test]
    fn automation_glides() {
        let defs = param_defs();
        const BLOCK: usize = 1024;
        for (turned, def) in defs.iter().enumerate().filter(|(_, d)| glides(d.param())) {
            let ParamDef::Float(f) = def else { panic!("`{}` has no in-between", def.id()) };
            let (from, to) = (f.min + (f.max - f.min) * 0.25, f.min + (f.max - f.min) * 0.75);
            let mut vm = VoiceManager::new(44100.0, 1);
            let mut knobs = Knobs::new(&defs);
            let set = |v: f32| {
                let defs = &defs;
                move |i: usize| if i == turned { v } else { defs[i].default_value() }
            };
            let held = |vm: &VoiceManager| def.param().read(&vm.params).unwrap();
            knobs.turn(&defs, &mut vm, BLOCK, set(from));
            assert_eq!(held(&vm), from, "`{}` starts elsewhere", def.id());

            knobs.turn(&defs, &mut vm, BLOCK, set(to));
            let mut last = from;
            for _ in 0..BLOCK {
                knobs.glide(&defs, &mut vm);
                let v = held(&vm);
                let step = (v - last) / (to - from);
                assert!((-1e-4..0.01).contains(&step), "`{}` jumps from {last} to {v}", def.id());
                last = v;
            }
            assert_eq!(last, to, "`{}` never arrives", def.id());
        }
    }

    /// Whichever tape knob is up, a pulse comes out as late as hosts are told.
    #[test]
    fn the_tape_is_as_late_as_hosts_are_told() {
        const SR: f32 = 48000.0;
        const PULSE: usize = 24;
        type Turn = fn(&mut crate::tape::Tape, f32);
        let knobs: [(Param, Turn); 5] = [
            (Param::TapeWow, |t, v| t.set_wow(v)),
            (Param::TapeFlutter, |t, v| t.set_flutter(v)),
            (Param::TapeDrive, |t, v| t.set_drive(v)),
            (Param::TapeAge, |t, v| t.set_age(v)),
            (Param::TapeAzimuth, |t, v| t.set_azimuth(v)),
        ];
        assert_eq!(latency_seconds(|_| 0.0), 0.0);
        for (knob, turn) in knobs {
            let mut tape = crate::tape::Tape::new(SR);
            turn(&mut tape, 0.2);
            for _ in 0..9600 {
                tape.process(0.0, 0.0);
            }
            let mut loudest = (0, 0.0f32);
            for n in 0..960 {
                let phase = (n as f32 + 0.5) / PULSE as f32;
                let x = if n < PULSE { 0.5 * (std::f32::consts::PI * phase).sin() } else { 0.0 };
                let y = tape.process(x, x).0.abs();
                if y > loudest.1 {
                    loudest = (n, y);
                }
            }
            let late = (loudest.0 as f32 - PULSE as f32 / 2.0) / SR;
            let told = latency_seconds(|p| if p == knob { 0.2 } else { 0.0 });
            assert!((late - told).abs() < 5e-4, "{}: {late} s late, told {told} s", knob.name());
        }
    }

    /// The engine is on the host's beat while the song plays, from the first
    /// block after play on, and keeps the host's tempo while it stands still.
    #[test]
    fn the_engine_follows_the_hosts_song() {
        let mut vm = VoiceManager::new(48000.0, 1);
        let mut clock = HostClock::default();
        let mut block = |playing: bool, beat: Option<f64>, bpm: f64| {
            clock.follow(&mut vm, playing, beat, Some(bpm));
            for _ in 0..4800 {
                vm.render_next();
            }
            vm.song_clock()
        };
        let near = |got: (f64, f64), beat: f64, bpm: f64| {
            assert!((got.0 - beat).abs() < 1e-6 && (got.1 - bpm).abs() < 1e-6, "{got:?}");
        };
        near(block(true, Some(16.0), 90.0), 16.15, 90.0);
        near(block(true, Some(16.15), 90.0), 16.3, 90.0);
        // back to 4 and stopped there, at another tempo
        near(block(false, Some(4.0), 90.0), 4.15, 90.0);
        near(block(false, Some(4.0), 60.0), 4.25, 60.0);
        // play, from where it stands
        near(block(true, Some(4.0), 60.0), 4.1, 60.0);
        // a host that never says it plays, and one without a song
        near(block(false, Some(4.1), 60.0), 4.2, 60.0);
        near(block(false, None, 60.0), 4.3, 60.0);
    }

    /// The pitch of what is held, in Hz: a second of a sine's waves, counted.
    pub(crate) fn pitch(vm: &mut VoiceManager) -> f32 {
        let rate = vm.sample_rate() as usize;
        // (the wheel is slewed)
        for _ in 0..rate / 10 {
            vm.render_next();
        }
        let (mut below, mut waves) = (false, 0);
        for _ in 0..rate {
            let x = vm.render_next().0;
            waves += (below && x > 0.01) as u32;
            below = if below { x <= 0.01 } else { x < -0.01 };
        }
        waves as f32
    }

    /// An engine with a pure sine and one key down
    pub(crate) fn whistle(note: u8) -> VoiceManager {
        let mut vm = VoiceManager::new(48000.0, 1);
        for def in param_defs() {
            def.apply(&mut vm, def.default_value());
        }
        for (knob, at) in [
            (Param::WaveformSel, 0.0),
            (Param::Sustain, 1.0),
            (Param::SubLevel, 0.0),
            (Param::NoiseLevel, 0.0),
            (Param::LfoPitch, 0.0),
            (Param::Cutoff, 12000.0),
            (Param::FilterEnvAmount, 0.0),
        ] {
            knob.apply(&mut vm, at);
        }
        note_on(&mut vm, 0, note, 0.8);
        vm
    }

    /// All sound off (120) ends a long release too. All notes off (123) only lifts the keys, and the release rings.
    #[test]
    fn all_sound_off_ends_a_long_release() {
        let left = |cc: u8| {
            let mut vm = whistle(69);
            for (knob, at) in
                [(Param::Release, 3.0), (Param::ReverbWet, 0.0), (Param::EchoWet, 0.0), (Param::SpringWet, 0.0)]
            {
                knob.apply(&mut vm, at);
            }
            let peak = |vm: &mut VoiceManager| (0..14_400).fold(0.0f32, |top, _| top.max(vm.render_next().0.abs()));
            let loud = peak(&mut vm);
            Wheels::default().control(&mut vm, cc, 0.0);
            peak(&mut vm);
            peak(&mut vm) / loud
        };
        let (sound, notes) = (left(120), left(123));
        assert!(sound < 0.01 && notes > 0.3, "120 leaves {sound}, 123 leaves {notes}");
    }

    /// Hosts reset the controllers at a stop. A wheel or a pedal that was up then must not stay up.
    #[test]
    fn a_reset_leaves_nothing_bent_or_held() {
        let mut vm = whistle(69);
        let straight = pitch(&mut vm);
        assert!((straight - 440.0).abs() < 10.0, "{straight} Hz");
        let mut wheels = Wheels::default();
        wheels.bend(&mut vm, 1.0);
        wheels.control(&mut vm, 1, 1.0);
        wheels.control(&mut vm, 64, 1.0);
        let bent = pitch(&mut vm);
        assert!((bent / straight - 1.122).abs() < 0.02, "{bent} Hz");

        wheels.control(&mut vm, 121, 0.0);
        let back = pitch(&mut vm);
        assert!((back - straight).abs() < 3.0, "{back} Hz, not {straight}");
        note_off(&mut vm, 0, 69);
        assert!(!vm.held_note_states()[69], "the pedal still holds the key");
    }

    /// A reset is the player's: their wheels go home, and what a playing song has bent stays bent.
    #[test]
    fn a_reset_leaves_the_songs_wheels_alone() {
        use crate::song::{dispatch, parse_song_text, EventKind, Player};
        let hear = |on_keys: bool, turned: bool, reset: bool| {
            let mut vm = VoiceManager::new(48000.0, 4);
            let _song = Player::new(&mut vm, parse_song_text("track lead\n  A3:1\n").unwrap());
            if turned {
                for param in [Param::PitchBendSemis, Param::ModWheel] {
                    param.apply(&mut vm, 1.0);
                    dispatch(&mut vm, &EventKind::Param { param, value: 1.0, channel: 0 });
                }
            }
            if reset {
                Wheels::default().control(&mut vm, 121, 0.0);
            }
            match on_keys {
                true => vm.note_on(57, 0.8),
                false => vm.note_on_channel(57, 0.8, 1),
            }
            (0..14_400).map(|_| vm.render_next()).collect::<Vec<_>>()
        };
        for on_keys in [true, false] {
            let (still, turned, back) = (hear(on_keys, false, false), hear(on_keys, true, false), hear(on_keys, true, true));
            assert!(turned != still, "nothing turned, keys {on_keys}");
            assert!(back == if on_keys { still } else { turned }, "after the reset, keys {on_keys}");
        }
    }

    /// A controller says how far its wheel bends (RPN 0): a guitar controller an octave, others 7 or 12 semitones.
    #[test]
    fn the_wheel_bends_as_far_as_the_controller_says() {
        let mut vm = whistle(69);
        let mut wheels = Wheels::default();
        let straight = pitch(&mut vm);
        let mut bent = |wheels: &mut Wheels, sent: &[(u8, u8)]| {
            for &(cc, number) in sent {
                wheels.control(&mut vm, cc, number as f32 / 127.0);
            }
            (pitch(&mut vm) / straight).log2() * 12.0
        };
        let near = |semitones: f32, want: f32| assert!((semitones - want).abs() < 0.15, "{semitones}, not {want}");
        near(bent(&mut wheels, &[]), 0.0);
        wheels.bend = 1.0;
        // the wheel is up already, and follows its new range at once
        near(bent(&mut wheels, &[(101, 0), (100, 0), (6, 12)]), 12.0);
        near(bent(&mut wheels, &[(38, 50)]), 12.5);
        near(bent(&mut wheels, &[(6, 7)]), 7.0);
        // data entry for something else (fine tuning, another maker's parameter, nothing) leaves it alone
        near(bent(&mut wheels, &[(100, 1), (6, 3)]), 7.0);
        near(bent(&mut wheels, &[(100, 0), (99, 1), (98, 8), (6, 3)]), 7.0);
        near(bent(&mut wheels, &[(101, 0), (100, 0), (101, 127), (100, 127), (6, 3)]), 7.0);
        // a reset centers the wheel and keeps the range
        near(bent(&mut wheels, &[(121, 0)]), 0.0);
        assert_eq!(wheels.range, 7.0);
    }

    /// Nothing is still sounding when the tail is over, so a host that stops
    /// there cuts nothing off.
    #[test]
    fn the_tail_outlasts_the_sound() {
        let settings: [&[(Param, f32)]; 6] = [
            &[],
            &[(Param::Release, 4.0)],
            &[(Param::EchoWet, 0.6), (Param::EchoTime, 0.5), (Param::EchoFeedback, 0.6)],
            &[(Param::ReverbWet, 0.8), (Param::ReverbDecay, 0.99), (Param::SpringWet, 0.8)],
            &[(Param::EchoWet, 1.0), (Param::EchoFeedback, 0.0), (Param::EchoTime, 2.5)],
            &[(Param::EchoWet, 1.0), (Param::EchoFeedback, 0.0), (Param::EchoTime, 0.02), (Param::EchoBeats, 4.0)],
        ];
        const SR: f32 = 44100.0;
        for knobs in settings {
            let mut vm = VoiceManager::new(SR, 1);
            for def in param_defs() {
                def.apply(&mut vm, def.default_value());
            }
            for &(param, value) in knobs {
                param.apply(&mut vm, value);
            }
            let tail = tail_seconds(|p| p.read(&vm.params).unwrap(), vm.song_clock().1);
            let peak = |vm: &mut VoiceManager, seconds: f32| {
                (0..(seconds * SR) as usize).fold(0.0f32, |peak, _| {
                    let (l, r) = vm.render_next();
                    peak.max(l.abs()).max(r.abs())
                })
            };
            vm.note_on(57, 1.0);
            let loud = peak(&mut vm, 0.3);
            vm.note_off(57);
            peak(&mut vm, tail);
            let left = peak(&mut vm, 3.0);
            let names: Vec<_> = knobs.iter().map(|(p, _)| p.name()).collect();
            assert!(left < loud * 1e-3, "{names:?}: {left} of {loud} left after {tail} s");
        }
    }

    /// A full crash rings on for some six seconds.
    #[test]
    fn the_tail_outlasts_a_crash() {
        const SR: f32 = 44100.0;
        let mut vm = VoiceManager::new(SR, 1);
        for def in param_defs() {
            def.apply(&mut vm, def.default_value());
        }
        let tail = tail_seconds(|p| p.read(&vm.params).unwrap(), vm.song_clock().1);
        note_on(&mut vm, 9, crate::drums::DrumVoice::Crash.gm_note(), 1.0);
        let mut peak = |seconds: f32| {
            (0..(seconds * SR) as usize).fold(0.0f32, |peak, _| {
                let (l, r) = vm.render_next();
                peak.max(l.abs()).max(r.abs())
            })
        };
        let loud = peak(tail);
        let left = peak(1.0);
        assert!(loud > 0.0 && left < loud * 1e-3, "{left} of {loud} left after {tail} s");
    }

    /// The waveform selector's NAMES sit in the same order as the engine's
    /// value mapping, so a host index applies as itself.
    #[test]
    fn waveform_names_match_engine_order() {
        for (i, name) in WAVE_NAMES.iter().enumerate() {
            let expected = match WAVEFORM_VARIANTS[i] {
                Waveform::Sine => "Sine",
                Waveform::Square => "Square",
                Waveform::Sawtooth => "Sawtooth",
                Waveform::Triangle => "Triangle",
            };
            assert_eq!(*name, expected, "waveform variant {i}");
        }
    }

    /// The 909 voice levels reach 4 from a song, but the plugin's knobs
    /// keep the stock panel's 0..1, so a saved session holds its levels.
    #[test]
    fn drum_level_knobs_keep_the_panel_range() {
        for def in param_defs() {
            if let ParamDef::Float(f) = def {
                if matches!(
                    f.param,
                    Param::BdLevel | Param::SdLevel | Param::RsLevel | Param::CpLevel | Param::HhLevel | Param::TomLevel
                        | Param::CrashLevel | Param::RideLevel
                ) {
                    assert_eq!((f.min, f.max), (0.0, 1.0), "{}", f.id);
                }
            }
        }
    }

    /// Selector ranges and their variant lists agree: max index == len-1
    /// (the span a host switch turns: the ratio switch's three positions,
    /// though a song writes the ratio itself).
    #[test]
    fn selector_ranges_match_variant_counts() {
        for def in param_defs() {
            if let ParamDef::Choice(c) = def {
                let (min, max, _) = c.param.knob_range();
                assert_eq!(min, 0.0, "{} min", c.id);
                assert_eq!(max as usize, c.variants.len() - 1, "{} max", c.id);
            }
        }
    }

    /// Every host default is read out of the Init patch, so the patch must
    /// set each presented parameter (a missing one would panic at plugin
    /// construction) — and the bank's first slot must really be Init.
    #[test]
    fn init_patch_sets_every_host_parameter() {
        assert_eq!(crate::patch::FACTORY[0].0, "Init");
        for row in PRESENTATION {
            assert!(
                crate::patch::init_value(row.param).is_some(),
                "the Init patch does not set `{}`",
                row.param.name()
            );
        }
    }

    /// A factory patch sounds the same through the table as in the app: all it
    /// sets that a host cannot is the panel keyboard's octave.
    #[test]
    fn factory_patches_survive_the_table() {
        let defs = param_defs();
        let panel = |vm: &VoiceManager| -> Vec<String> {
            let all = crate::patch::serialize(&vm.params);
            all.lines().filter(|l| !l.starts_with("octave ")).map(String::from).collect()
        };
        for (name, text) in crate::patch::FACTORY {
            let mut app = VoiceManager::new(48000.0, 1);
            crate::patch::load(&mut app, text).unwrap();
            let mut plugin = VoiceManager::new(48000.0, 1);
            Knobs::new(&defs).wire(&defs, &mut plugin, &Wiring::of_patch(text).unwrap());
            for (def, value) in defs.iter().zip(patch_values(&defs, text).unwrap()) {
                def.apply(&mut plugin, value);
            }
            assert_eq!(panel(&plugin), panel(&app), "{name}");
        }
    }

    /// Another patch's macros send the engine the knobs they move, not all.
    #[test]
    fn new_macros_leave_the_other_knobs_alone() {
        let defs = param_defs();
        let (mut vm, mut knobs) = (engine(48000.0), Knobs::new(&defs));
        knobs.turn(&defs, &mut vm, 0, |i| defs[i].default_value());
        let mut again = |patch: &str| -> Vec<&'static str> {
            knobs.wire(&defs, &mut vm, &Wiring::of_patch(patch).unwrap());
            let sent: Vec<&'static str> = (0..defs.len()).filter(|&i| knobs.to[i].is_nan()).map(|i| defs[i].id()).collect();
            knobs.turn(&defs, &mut vm, 0, |i| defs[i].default_value());
            sent.into_iter().filter(|id| !id.starts_with("macro")).collect()
        };
        assert_eq!(again("macro a cutoff=200..900\n"), ["cutoff"]);
        assert!(again("macro a cutoff=200..900\n").is_empty());
        assert_eq!(again("macro b resonance=0..1\n"), ["cutoff", "resonance"]);
        assert_eq!(again(""), ["resonance"]);
    }

    /// No two entries of a host's list have one name, whatever a patch calls its
    /// macros.
    #[test]
    fn a_macro_called_like_a_knob_says_so() {
        let defs = param_defs();
        let wiring = Wiring::of_patch("macro filter_cutoff cutoff=200..900\nmacro hi_mid resonance=0..1\n").unwrap();
        let at = |param: Param| defs.iter().position(|d| d.param() == param).unwrap();
        let titles = [Param::Macro1, Param::Macro2, Param::Macro3, Param::Cutoff].map(|p| title(&defs, at(p), &wiring));
        assert_eq!(titles, ["Filter cutoff (macro)", "Hi mid", defs[at(Param::Macro3)].name(), "Filter Cutoff"]);
    }

    /// Under a held note a sound with a macro comes in, and goes, as one does
    /// that has the same knobs in the same places and no macro. The mod wheel
    /// may be up.
    #[test]
    fn a_macro_comes_in_without_a_click() {
        let defs = param_defs();
        const BLOCK: usize = 512;
        let play = |sounds: [&str; 2], wheel: f32| -> Vec<f32> {
            let (mut vm, mut knobs) = (engine(48000.0), Knobs::new(&defs));
            vm.set_mod_wheel(wheel);
            let mut heard = Vec::new();
            for (n, text) in sounds.iter().enumerate() {
                let (values, wiring) = (patch_values(&defs, text).unwrap(), Wiring::of_patch(text).unwrap());
                for block in 0..12 {
                    knobs.wire(&defs, &mut vm, &wiring);
                    knobs.turn(&defs, &mut vm, BLOCK, |i| values[i]);
                    if n + block == 0 {
                        vm.note_on(69, 0.8);
                    }
                    for _ in 0..BLOCK {
                        knobs.glide(&defs, &mut vm);
                        heard.push(vm.render_next().0);
                    }
                }
            }
            heard
        };
        let step = |a: &[f32]| a.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        for (knob, low, high) in [("osc1_level", 0.2, 1.0), ("noise_osc", 0.0, 1.0), ("reverb_wet", 0.0, 0.8)] {
            // the noise has to be a dull one, or it hides the click
            let base = "waveform 0\nsustain 1\nfilter_env 0\nlfo_pitch 0\nnoise_cutoff 200\n";
            let plain = |at: f32| format!("{base}{knob} {at}\n");
            let with = |macros: &str, at: f32| format!("{base}{knob} {at}\nmacro {macros}\n");
            let low_up = with(&format!("a {knob}={low}..{high}"), low);
            let high_up = with(&format!("b=1 {knob}={low}..{high}"), high);
            for (what, sounds, same) in [
                ("comes", [plain(low), high_up.clone()], [plain(low), plain(high)]),
                ("goes", [high_up.clone(), plain(low)], [plain(high), plain(low)]),
                ("changes", [low_up, high_up], [plain(low), plain(high)]),
            ] {
                let [a, b] = [&sounds, &same].map(|s| play([&s[0], &s[1]], 0.0));
                let off = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                let loud = b.iter().fold(0.0f32, |top, s| top.max(s.abs()));
                assert!(off < 1e-3 * loud, "{knob} {what}: {off} off, of {loud}");
            }
            // With the wheel up the macro is on its way at once: from its start
            let wheel = with(&format!("c wheel {knob}={low}..{high}"), low);
            for (what, sounds) in [("comes", [plain(low), wheel.clone()]), ("goes", [wheel, plain(low)])] {
                let top = step(&play([&plain(high), &plain(high)], 0.0)).max(step(&play([&plain(low), &plain(low)], 0.0)));
                let turned = step(&play([&sounds[0], &sounds[1]], 1.0));
                assert!(turned < 1.5 * top, "{knob} {what} with the wheel up: a step of {turned}, the note has {top}");
            }
        }
    }

    /// A project from before its patch had macros holds no such lines. Its
    /// knobs stay where it has them, also in a plugin that has just played a
    /// patch with macros.
    #[test]
    fn a_project_without_macros_stays_without() {
        let defs = param_defs();
        let growler = crate::patch::FACTORY.iter().find(|(name, _)| *name == "Growler").unwrap().1;
        // the patch as it was: the same knobs, no macro lines
        let before: String = growler.lines().filter(|l| !crate::macros::is_line(l)).map(|l| format!("{l}\n")).collect();
        let values = patch_values(&defs, &before).unwrap();
        let play = |vm: &mut VoiceManager| -> Vec<(f32, f32)> {
            vm.note_on(36, 0.8);
            (0..4000).map(|_| vm.render_next()).collect()
        };
        let mut app = engine(48000.0);
        for (def, &value) in defs.iter().zip(&values) {
            def.apply(&mut app, value);
        }
        let mut host = engine(48000.0);
        let mut knobs = Knobs::new(&defs);
        knobs.wire(&defs, &mut host, &Wiring::default());
        knobs.turn(&defs, &mut host, 0, |i| values[i]);
        assert!(play(&mut app) == play(&mut host));

        let (mut used, mut knobs) = (engine(48000.0), Knobs::new(&defs));
        let with = patch_values(&defs, growler).unwrap();
        knobs.wire(&defs, &mut used, &Wiring::of_patch(growler).unwrap());
        knobs.turn(&defs, &mut used, 0, |i| with[i]);
        knobs.wire(&defs, &mut used, &Wiring::default());
        knobs.turn(&defs, &mut used, 0, |i| values[i]);
        // (what a macro has moved glides to its new place: a note may be held)
        (0..4800).for_each(|_| knobs.glide(&defs, &mut used));
        assert!(used.params == host.params);
    }

    /// A macro moves what a host has no knob for as it does in the app, and the
    /// next patch finds all that at rest.
    #[test]
    fn a_macro_moves_what_a_host_has_no_knob_for() {
        let defs = param_defs();
        let seven = "macro far=0.5 gain=1..0.2 pan=0..0.8 reverb_send=0..1 spring_send=0..1 \
                     chorus_send=0..1 echo_send=0..1 pitch_shift=0..12\n";
        let play = |vm: &mut VoiceManager| -> Vec<(f32, f32)> {
            vm.note_on(52, 0.8);
            (0..12_000).map(|_| vm.render_next()).collect()
        };
        let app = |text: &str| {
            let mut vm = engine(48000.0);
            crate::patch::load(&mut vm, text).unwrap();
            play(&mut vm)
        };
        let host = |texts: &[&str]| {
            let (mut vm, mut knobs) = (engine(48000.0), Knobs::new(&defs));
            for text in texts {
                let values = patch_values(&defs, text).unwrap();
                knobs.wire(&defs, &mut vm, &Wiring::of_patch(text).unwrap());
                knobs.turn(&defs, &mut vm, 0, |i| values[i]);
            }
            play(&mut vm)
        };
        let far = |a: &[(f32, f32)], b: &[(f32, f32)]| {
            a.iter().zip(b).map(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs())).fold(0.0, f32::max)
        };
        let plain = app("");
        let loud = plain.iter().fold(0.0f32, |top, s| top.max(s.0.abs()));
        let moved = app(seven);
        assert!(far(&moved, &plain) > 0.1 * loud, "the macro does nothing");
        for (what, a, b) in [("host and app", host(&[seven]), moved), ("the next patch", host(&[seven, ""]), host(&[""]))] {
            let off = far(&a, &b);
            assert!(off < 1e-3 * loud, "{what}: {off} off, of {loud}");
        }
    }

    /// A project keeps its knobs, its macros and what they move. Opened again,
    /// it plays what it played, with a macro and one of its knobs turned.
    #[test]
    fn a_project_brings_its_macros_back() {
        let defs = param_defs();
        let (_, patch) = crate::patch::FACTORY.iter().find(|(name, _)| *name == "Growler").unwrap();
        let wiring = Wiring::of_patch(patch).unwrap();
        let mut values = patch_values(&defs, patch).unwrap();
        let at = |param: Param| defs.iter().position(|d| d.param() == param).unwrap();
        let play = |vm: &mut VoiceManager| -> Vec<(f32, f32)> {
            vm.note_on(36, 0.8);
            (0..4000).map(|_| vm.render_next()).collect()
        };

        let mut vm = engine(48000.0);
        let mut knobs = Knobs::new(&defs);
        knobs.wire(&defs, &mut vm, &wiring);
        knobs.turn(&defs, &mut vm, 0, |i| values[i]);
        values[at(wiring.find("growl").unwrap())] = 0.8;
        knobs.turn(&defs, &mut vm, 0, |i| values[i]);
        values[at(Param::Cutoff)] = 500.0;
        knobs.turn(&defs, &mut vm, 0, |i| values[i]);
        // (the macro glides to where the host has it)
        for _ in 0..1024 {
            knobs.glide(&defs, &mut vm);
        }

        let mut again = engine(48000.0);
        let mut knobs = Knobs::new(&defs);
        knobs.wire(&defs, &mut again, &Wiring::of_patch(&wiring.text(&wiring.starts())).unwrap());
        knobs.turn(&defs, &mut again, 0, |i| values[i]);
        let played = play(&mut vm);
        assert!(played.iter().any(|s| s.0.abs() > 1e-3));
        assert!(played == play(&mut again));
    }

    /// Bocuma reaches a host as narrow as its file says. Stereo Width once could
    /// not be read back from the engine, and the comparison above cannot see that.
    #[test]
    fn bocuma_is_narrow_in_a_host() {
        let defs = param_defs();
        let (_, bocuma) = crate::patch::FACTORY.iter().find(|(name, _)| *name == "Bocuma").unwrap();
        let width = defs.iter().position(|d| d.param() == Param::Width).unwrap();
        assert_eq!(patch_values(&defs, bocuma).unwrap()[width], 0.45);
    }

    /// Init is a dry voice: every effect in the chain is out, so what a
    /// fresh plugin instance or a freshly launched app plays is the
    /// oscillator and filter alone.
    #[test]
    fn init_is_dry() {
        for p in [
            Param::ReverbWet,
            Param::EchoWet,
            Param::SpringWet,
            Param::FuzzAmount,
            Param::ChorusModeSel,
            Param::TapeWow,
            Param::TapeFlutter,
            Param::TapeDrive,
            Param::TapeAge,
            Param::TapeAzimuth,
            Param::CompIn,
            Param::Saturation,
            Param::Osc2Level,
            Param::Osc3Level,
            Param::Detune,
            Param::LfoPitch,
            Param::LfoFilter,
            Param::LfoPwm,
            Param::LfoPerBeat,
        ] {
            assert_eq!(init_value(p), 0.0, "Init sets `{}` on", p.name());
        }
    }

    /// The compressor's switch legends name the engine's own positions, in
    /// the engine's order — a host picking "4:1" gets 4:1.
    #[test]
    fn compressor_switch_legends_match_the_engine() {
        use crate::buscomp::{ATTACKS_S, RATIOS, RELEASES_S, RELEASE_AUTO};
        let number =
            |name: &str, unit: &str| -> f32 { name.trim_end_matches(unit).parse().unwrap() };
        assert_eq!(COMP_RATIO_NAMES.len(), RATIOS.len());
        for (name, ratio) in COMP_RATIO_NAMES.iter().zip(RATIOS) {
            assert_eq!(number(name, ":1"), ratio, "{name}");
        }
        assert_eq!(COMP_ATTACK_NAMES.len(), ATTACKS_S.len());
        for (name, seconds) in COMP_ATTACK_NAMES.iter().zip(ATTACKS_S) {
            assert!((number(name, " ms") - seconds * 1e3).abs() < 1e-4, "{name}");
        }
        assert_eq!(COMP_RELEASE_NAMES.len(), RELEASE_AUTO + 1);
        for (name, seconds) in COMP_RELEASE_NAMES.iter().zip(RELEASES_S) {
            assert_eq!(number(name, " s"), seconds, "{name}");
        }
        assert_eq!(COMP_RELEASE_NAMES[RELEASE_AUTO], "Auto");
    }

    /// Defaults land inside the engine's own range for every host parameter.
    #[test]
    fn defaults_within_range() {
        for def in param_defs() {
            if let ParamDef::Float(f) = def {
                assert!(
                    f.default >= f.min && f.default <= f.max,
                    "{} default {} out of [{}, {}]",
                    f.id,
                    f.default,
                    f.min,
                    f.max
                );
            }
        }
    }

    /// Hosts show the text and let the player type one. It names the setting
    /// closely enough to tell neighbours apart, and typing it back gives it.
    #[test]
    fn every_setting_can_be_read_and_typed_back() {
        for def in param_defs() {
            let (lo, hi, _) = def.param().knob_range();
            for step in 0..=20 {
                let v = lo + (hi - lo) * step as f32 / 20.0;
                let v = if matches!(def, ParamDef::Choice(_)) { v.round() } else { v };
                let text = def.text(v);
                let back = def.parse(&text).unwrap_or_else(|| panic!("`{}`: {text}", def.id()));
                assert!((back - v).abs() <= 0.02 * (hi - lo), "`{}`: {v} -> {text} -> {back}", def.id());
                assert_eq!(def.text(back), text, "`{}`", def.id());
            }
        }
        let by_id = |id: &str| param_defs().into_iter().find(|d| d.id() == id).unwrap();
        for (id, value, text) in [
            ("volume", 0.5, "50%"),
            ("lfo_rate", 0.3, "0.30 Hz"), // (once "0 Hz")
            ("reverb_pre", 0.02, "20 ms"), // (once "0.0 s")
            ("cutoff", 2500.0, "2.5 kHz"),
            ("attack", 0.0015, "1.5 ms"),
            ("osc2_pitch", -7.0, "-7.0 st"),
            ("waveform", 1.0, "Square"),
        ] {
            assert_eq!(by_id(id).text(value), text);
        }
        assert_eq!(by_id("cutoff").parse("440"), Some(440.0));
        assert_eq!(by_id("release").parse("250ms"), Some(0.25));
        assert_eq!(by_id("volume").parse("120 %"), Some(1.0));
        assert_eq!(by_id("volume").parse("loud"), None);
        // (typed where the knob reads 250 ms, 2.0 kHz and 0.10 Hz)
        assert_eq!(by_id("release").parse("300"), Some(0.3));
        assert_eq!(by_id("release").parse("3"), Some(3.0));
        assert_eq!(by_id("cutoff").parse("2.5"), Some(2500.0));
        assert_eq!(by_id("cutoff").parse("2,5 kHz"), Some(2500.0));
        assert_eq!(by_id("lfo_rate").parse("0.05"), Some(0.1));
        assert_eq!(by_id("cutoff").parse("3 st"), None);
    }

    /// `Seconds` and `Hertz` mean "map this control logarithmically", and
    /// every front end acts on that: the editor knob converts with
    /// `(v/min).ln() / (max/min).ln()`, the AU hands the host that same place
    /// (`Param::knob_place`), and the CLAP/VST3 build uses a skewed range. A minimum of zero turns the knob's conversion
    /// into inf/inf = NaN, and that NaN is written straight back to the host
    /// as the parameter's new value — which then reaches the engine. Pin the
    /// precondition here so a future log-displayed parameter cannot open
    /// that hole.
    #[test]
    fn logarithmic_displays_have_a_positive_minimum() {
        for def in param_defs() {
            if let ParamDef::Float(f) = def {
                if matches!(f.display, Display::Seconds | Display::Hertz) {
                    assert!(
                        f.min > 0.0 && f.max > f.min,
                        "`{}` is displayed logarithmically but spans [{}, {}]",
                        f.id,
                        f.min,
                        f.max
                    );
                }
            }
        }
    }

    /// A host may keep such a knob in thousandths of its way, as Logic's own
    /// list does. That has to be fine enough: half a thousandth of the longest
    /// one, 0.1 ms to 10 s, is 0.6 %.
    #[test]
    fn a_time_or_a_frequency_survives_a_thousandth_of_its_way() {
        let mut seen = 0;
        for def in param_defs() {
            let ParamDef::Float(f) = &def else { continue };
            if !matches!(f.display, Display::Seconds | Display::Hertz) {
                continue;
            }
            seen += 1;
            assert_eq!((f.param.knob_place(f.min), f.param.knob_place(f.max)), (0.0, 1.0), "{}", f.id);
            for place in (0..=1000).map(|n| n as f32 / 1000.0) {
                let there = f.param.knob_place(f.param.midi_value(place));
                assert!((there - place).abs() < 1e-5, "{}: {place} comes back as {there}", f.id);
            }
            let kept = f.param.midi_value((f.param.knob_place(f.default) * 1000.0).round() / 1000.0);
            assert!((kept / f.default).ln().abs() < 0.006, "{}: {} becomes {kept}", f.id, f.default);
        }
        assert!(seen > 10, "only {seen}");
    }

    /// Single-frequency magnitude via Goertzel — enough to weigh a partial.
    fn goertzel(samples: &[f32], sr: f32, freq: f32) -> f32 {
        let w = 2.0 * std::f32::consts::PI * freq / sr;
        let coeff = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &x in samples {
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt()
    }

    /// Configure a fresh engine from the table defaults, override the
    /// waveform selector, play A4, and weigh the fundamental against the
    /// harmonic series in the sustained tail.
    fn harmonic_ratio(waveform_index: f32) -> f32 {
        const SR: f32 = 44100.0;
        let defs = param_defs();
        let mut vm = VoiceManager::new(SR, NUM_VOICES);
        for d in &defs {
            d.apply(&mut vm, d.default_value());
        }
        let wf = defs.iter().find(|d| d.id() == "waveform").unwrap();
        wf.apply(&mut vm, waveform_index);
        // Note-on drives the channel-0 path that reconfigures the voice from
        // the live params — the exact route that used to drop oscs 2 & 3.
        vm.note_on(69, 1.0);
        let mut buf = Vec::with_capacity(12000);
        for _ in 0..12000 {
            let (l, r) = vm.render_next();
            buf.push(0.5 * (l + r));
        }
        let seg = &buf[3000..];
        let f0 = 440.0;
        let fund = goertzel(seg, SR, f0);
        let mut harm = 0.0;
        for k in 2..=6 {
            harm += goertzel(seg, SR, f0 * k as f32);
        }
        harm / (fund + 1e-9)
    }

    /// The end-to-end proof that a host selector change reaches the audio:
    /// picking Sine must turn the WHOLE voice (all three oscillators) sine,
    /// so its harmonic content collapses far below the sawtooth's. Before
    /// the fix, a note-on reverted oscs 2 & 3 to sawtooth and the "Sine"
    /// selection was inaudible — this ratio would stay high.
    #[test]
    fn waveform_selector_actually_changes_the_sound() {
        let sine = harmonic_ratio(0.0); // WAVEFORM_VARIANTS[0] == Sine
        let saw = harmonic_ratio(2.0); // WAVEFORM_VARIANTS[2] == Sawtooth
        assert!(
            sine < 0.5,
            "Sine voice still harmonically rich (ratio {sine}) — selector not applying"
        );
        assert!(
            sine < 0.4 * saw,
            "Sine (ratio {sine}) not markedly cleaner than Sawtooth (ratio {saw})"
        );
    }

    /// A sound's high-pass takes as much away in a host as on the panel, whatever channel the host plays on. (On a
    /// song's track it once took nothing: a voice card that came from another channel kept the filter it had.)
    #[test]
    fn the_high_pass_comes_along_into_a_host() {
        const SR: f32 = 44100.0;
        // How loud the lowest tone of a held A2 is, in dB
        let level = |vm: &mut VoiceManager| {
            let heard: Vec<f32> = (0..17640).map(|_| vm.render_next().0).collect();
            20.0 * goertzel(&heard[8820..], SR, 110.0).log10()
        };
        let on_the_panel = |patch: &str| {
            let mut vm = engine(SR);
            crate::patch::load(&mut vm, patch).unwrap();
            vm.note_on(45, 1.0);
            level(&mut vm)
        };
        let defs = param_defs();
        let in_a_host = |patch: &str, channel: u8| {
            let values = patch_values(&defs, patch).unwrap();
            let mut vm = engine(SR);
            Knobs::new(&defs).turn(&defs, &mut vm, 0, |i| values[i]);
            note_on(&mut vm, channel, 45, 1.0);
            level(&mut vm)
        };
        let panel = on_the_panel("hpf 16") - on_the_panel("hpf 110");
        // (four poles take 12 dB at their own number, and 0.4 at 110 Hz from 16 Hz on)
        assert!((panel - 11.7).abs() < 2.0, "the panel's takes {panel} dB");
        for channel in [0, 4] {
            let host = in_a_host("hpf 16", channel) - in_a_host("hpf 110", channel);
            assert!(
                (host - panel).abs() < 0.5,
                "on channel {channel} a host's takes {host} dB, the panel's {panel}"
            );
        }
    }

    /// The ratio switch keeps its three positions for a host and the
    /// panel, while the engine and a song speak the ratio: position 1
    /// (Init) is 4:1, position 2 is 10:1, and the nearest position shows a
    /// ratio set between them.
    #[test]
    fn the_ratio_switch_positions_are_ratios() {
        let defs = param_defs();
        let def = defs
            .iter()
            .find(|d| d.param() == Param::CompRatio)
            .expect("the ratio switch is a host parameter");
        let ParamDef::Choice(c) = def else {
            panic!("the ratio is a switch for a host");
        };
        assert_eq!(c.default, 1, "Init's 4:1 is the middle position");
        let mut vm = VoiceManager::new(48000.0, NUM_VOICES);
        def.apply(&mut vm, 2.0);
        assert_eq!(vm.params.comp_ratio, 10.0);
        def.apply(&mut vm, 0.0);
        assert_eq!(vm.params.comp_ratio, 2.0);
        let nearest = [(1.0, 0.0), (3.0, 1.0), (4.0, 1.0), (6.0, 1.0), (7.0, 2.0), (20.0, 2.0)];
        for (ratio, position) in nearest {
            assert_eq!(Param::CompRatio.switch_index(ratio), position, "{ratio}:1");
        }
        // every other switch's positions are its values
        assert_eq!(Param::CompAttack.switch_value(3.0), 3.0);
    }

    /// The echo's switch holds the note lengths its names say, and shows the
    /// nearest of them for any number of beats a song sets.
    #[test]
    fn the_echo_switch_holds_what_it_says() {
        use crate::echo::SYNC_BEATS;
        assert_eq!(ECHO_SYNC_NAMES.len(), SYNC_BEATS.len());
        assert!(SYNC_BEATS.windows(2).all(|w| w[0] < w[1]), "shortest first");
        assert_eq!((ECHO_SYNC_NAMES[0], SYNC_BEATS[0]), ("Off", 0.0));
        for (name, beats) in ECHO_SYNC_NAMES.iter().zip(SYNC_BEATS).skip(1) {
            let (note, kind) = name.split_once(' ').unwrap_or((*name, ""));
            let part: f32 = note.strip_prefix("1/").unwrap().parse().unwrap();
            let longer = match kind {
                "" => 1.0,
                "dotted" => 1.5,
                "triplet" => 2.0 / 3.0,
                _ => panic!("{name}"),
            };
            assert!((beats - 4.0 / part * longer).abs() < 1e-6, "{name} is {beats} beats");
        }
        let at = |beats| ECHO_SYNC_NAMES[Param::EchoBeats.switch_index(beats) as usize];
        for (beats, name) in [(0.0, "Off"), (0.01, "1/32 triplet"), (0.75, "1/8 dotted"), (0.8, "1/8 dotted"), (4.0, "1/1")] {
            assert_eq!(at(beats), name, "{beats}");
        }
        for i in 0..SYNC_BEATS.len() {
            let i = i as f32;
            assert_eq!(Param::EchoBeats.switch_index(Param::EchoBeats.switch_value(i)), i);
        }
    }
}

#[cfg(test)]
mod kick_probe {
    use super::*;
    const NOTES: [u8; 6] = [0, 1, 2, 3, 4, 5];
    const AT: &str = "/tmp/kick_probe_115";
    /// Every drum by itself, on a fresh engine, at four strengths.
    fn play(values: &[f32], note: u8) -> Vec<f32> {
        let (defs, mut vm) = (param_defs(), engine(48000.0));
        for (def, &value) in defs.iter().zip(values) {
            def.apply(&mut vm, value);
        }
        let mut heard = Vec::new();
        for velocity in [1.0, 0.3, 0.7, 0.5] {
            note_on(&mut vm, 0, note, velocity);
            for _ in 0..12000 {
                let (l, r) = vm.render_next();
                heard.extend([l, r]);
            }
        }
        heard
    }
    fn energy(heard: &[f32]) -> f64 {
        heard.iter().step_by(2).map(|&x| (x as f64).powi(2)).sum()
    }

    #[test]
    fn probe() {
        let defs = param_defs();
        for kit in ["start", "turned"] {
            let values = state_values(&defs, &std::fs::read_to_string(format!("{AT}/{kit}.txt")).unwrap());
            for note in NOTES {
                let raw = std::fs::read(format!("{AT}/{kit}-{note}.raw")).unwrap();
                let then: Vec<f32> = raw.chunks(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
                let now = play(&values, note);
                let differ = then.iter().zip(&now).filter(|(a, b)| a.to_bits() != b.to_bits()).count();
                let most = then.iter().zip(&now).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                let first = then.iter().zip(&now).position(|(a, b)| a.to_bits() != b.to_bits());
                let peak = then.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                let said = if differ == 0 { "THE SAME" } else { "DIFFERENT" };
                println!("NOW {kit} {note}: {said}, {differ} of {} samples, at most {most:e} of a peak of {peak}, first {first:?}, energy {:?} then {:?}", then.len(), energy(&now), energy(&then));
            }
        }
    }
}
