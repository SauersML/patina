// src/physical.rs
//
// Physical models as song instruments: a digital-waveguide string and a
// modal resonator bank. Each `track NAME string` / `track NAME modal=bell`
// line owns one polyphonic instrument on a reserved channel block, with
// its own desk strip and stem like a tape-deck slot. Notes strike, pluck
// or bow it; `excite=TRACK` routes another track's audio into it, so a
// drum loop can ring a plate or a voice can bow a wire.
//
// The string (Karplus-Strong grown into a two-segment waveguide, after
// Smith's bowed-string model in the STK):
//
//   junction (pluck, hammer or bow point, `str_pos` of the way from the bridge)
//     -> bridge segment (integer delay) -> loss filter -> dispersion allpasses -> x(-1)
//     -> nut segment (Lagrange-interpolated delay) -> x(-1) -> junction
//
// Every number that sets the pitch and the decay is solved, not tuned by
// ear: the nut segment's fractional length is chosen so the whole loop's
// phase delay at the fundamental is exactly one period (the loss filter's,
// the allpasses' and the interpolator's own phase delays included), and the
// loss filter's gain is chosen so the fundamental falls 60 dB in exactly
// `str_decay` seconds. `str_stiff` is the inharmonicity coefficient B of a
// stiff string (partial k at k f0 sqrt(1 + B k^2)); a cascade of identical
// first-order allpasses is fitted to it at note-on.
//
// The modal bank is Hypha's reference (compute/specs/modal.py), ported
// line for line: a sum of two-pole resonators, one per mode, every mode's
// frequency, T60 and gain from the preset (or a `modes` line), the shapes
// (decay, damp, stretch, bright, spread) applied on top. The tests compare
// it against the reference's own renders.

use crate::oscillator::PROGRAM_V;
use crate::rng::Rng;
use crate::song::Param;
use std::f64::consts::PI;

/// Instruments live on a reserved channel block just below the extra kit
/// boards: instrument i is channel INSTRUMENT_CHANNEL_BASE + i.
pub const MAX_INSTRUMENTS: usize = 32;
pub const INSTRUMENT_CHANNEL_BASE: u16 =
    crate::drums::KIT_CHANNEL_BASE - MAX_INSTRUMENTS as u16;

/// Map a song channel to an instrument slot, if it is one.
pub fn instrument_for_channel(channel: u16) -> Option<usize> {
    let base = INSTRUMENT_CHANNEL_BASE;
    if (base..base + MAX_INSTRUMENTS as u16).contains(&channel) {
        Some((channel - base) as usize)
    } else {
        None
    }
}

/// The waveguide string's own knobs.
pub fn is_string_param(p: Param) -> bool {
    matches!(
        p,
        Param::StrExcite
            | Param::StrDecay
            | Param::StrDamp
            | Param::StrStiff
            | Param::StrPos
            | Param::StrHard
            | Param::StrPressure
            | Param::StrMute
    )
}

/// The modal bank's own knobs.
pub fn is_modal_param(p: Param) -> bool {
    matches!(
        p,
        Param::ModalExcite
            | Param::ModalDecay
            | Param::ModalDamp
            | Param::ModalStretch
            | Param::ModalBright
            | Param::ModalSpread
            | Param::ModalModes
            | Param::ModalHard
            | Param::ModalBurst
            | Param::ModalMute
            | Param::ModalSeed
            | Param::ModalDiffuse
    )
}

/// Every knob an instrument owns (the parser checks the family against
/// the track's kind; `excite_gain` belongs to both excitable bodies).
pub fn is_instrument_param(p: Param) -> bool {
    is_string_param(p)
        || is_modal_param(p)
        || crate::additive::is_additive_param(p)
        || crate::growl::is_growl_param(p)
        || crate::guitar::is_guitar_param(p)
        || crate::strings::violin::is_violin_param(p)
        || crate::piano::is_piano_param(p)
        || crate::plate::is_plate_param(p)
        || matches!(p, Param::ExciteGain | Param::Knob(_))
}

/// The track option of the body a knob belongs to, for errors.
pub fn param_owner(p: Param) -> &'static str {
    if is_string_param(p) {
        "string"
    } else if is_modal_param(p) {
        "modal="
    } else if crate::additive::is_additive_param(p) {
        "additive"
    } else if crate::growl::is_growl_param(p) {
        "growl"
    } else if crate::guitar::is_guitar_param(p) {
        "guitar"
    } else if crate::strings::violin::is_violin_param(p) {
        "violin"
    } else if crate::piano::is_piano_param(p) {
        "piano"
    } else if crate::plate::is_plate_param(p) {
        "plate"
    } else if matches!(p, Param::Knob(_)) {
        "synth="
    } else {
        "string or modal="
    }
}

/// The volts a struck or plucked body puts on the bus at full velocity:
/// the same order as one oscillator (PROGRAM_V), so an instrument sits
/// beside the synth tracks without trimming.
const STRING_V: f32 = 0.6 * PROGRAM_V;
const MODAL_V: f32 = 14.0 * PROGRAM_V;

/// The lowest fundamental a voice's delay lines are sized for: below the
/// piano's A0 with room for bends.
const MIN_STRING_HZ: f64 = 16.0;

/// First-order allpass sections in the dispersion cascade.
const DISPERSION_SECTIONS: usize = 32;

/// Voices per instrument: a struck string or bar rings for seconds, so
/// polyphony is the ring-out, not the held notes.
const STRING_VOICES: usize = 16;
const MODAL_VOICES: usize = 8;

/// How hard an excite track drives a body at `excite_gain=1`: a drum
/// track exciting a plate or a string comes out about as loud as the
/// drums. (A pitched source on a body tuned to it resonates louder: the
/// matched modes ring up; turn `excite_gain` down.)
const STRING_EXCITE: f32 = 0.45;
const MODAL_EXCITE: f32 = 0.18;

/// The noise bow's level (unit-variance noise times this): eight times
/// the reference's 0.02, so a bowed bank sits level with a struck one
const NOISE_BOW: f64 = 0.16;

/// Mode cap of one bank voice.
pub const MAX_MODES: usize = 512;

/// Below this the voice is silent and stops computing (-120 dB on the
/// internal 1.0 scale).
const SILENCE: f64 = 1e-6;

// ---------------------------------------------------------------------------
// Mode sets
// ---------------------------------------------------------------------------

/// One modal body: every mode's frequency ratio, base T60 (seconds) and
/// gain. A preset's gains are None: the bank's `modal_bright` shape gives
/// them (ratio^(-1 + bright)), as in the reference.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeSet {
    pub ratios: Vec<f64>,
    pub t60: Vec<f64>,
    pub gains: Vec<Option<f64>>,
}

/// The built-in bodies. The first five are the reference's (bars, plates
/// and bowls from the classic physics); gong and cymbal are dense circular
/// plates after Chladni's law (f ~ (m + 2n)^p), a few hundred modes each.
pub const MODAL_PRESETS: &[&str] = &["bar", "glass", "plate", "bell", "string", "gong", "cymbal"];

impl ModeSet {
    fn uniform(ratios: Vec<f64>, t60: f64) -> Self {
        let n = ratios.len();
        ModeSet {
            ratios,
            t60: vec![t60; n],
            gains: vec![None; n],
        }
    }

    /// A built-in body by name.
    pub fn preset(name: &str) -> Option<ModeSet> {
        Some(match name {
            // free-free bar, asymptotic ((2k+1)/3)^2 after the fundamental
            "bar" => {
                let mut r = vec![1.0];
                r.extend((2..13).map(|k| ((2 * k + 1) as f64 / 3.0).powi(2)));
                ModeSet::uniform(r, 2.5)
            }
            "glass" => ModeSet::uniform(vec![1.0, 2.32, 4.25, 6.63, 9.38, 12.5, 16.0, 19.9], 6.0),
            // square plate: sqrt(m^2 + n^2), normalised to the (1,1) mode
            "plate" => {
                let mut sums: Vec<u32> = (1..8u32)
                    .flat_map(|m| (1..8u32).map(move |n| m * m + n * n))
                    .collect();
                sums.sort_unstable();
                sums.dedup();
                let r = sums
                    .iter()
                    .take(40)
                    .map(|&s| (s as f64).sqrt() / 2f64.sqrt())
                    .collect();
                ModeSet::uniform(r, 3.0)
            }
            // church bell: hum, prime, minor third, fifth, nominal ...
            "bell" => ModeSet::uniform(
                vec![0.5, 1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.33, 6.67, 8.0],
                5.0,
            ),
            "string" => ModeSet::uniform((1..41).map(|k| k as f64).collect(), 3.0),
            "gong" => chladni(1.75, 0.004, 60.0, 8.0),
            "cymbal" => chladni(1.4, 0.011, 120.0, 4.0),
            _ => return None,
        })
    }

    /// One `modes` token: `ratio`, `ratio:t60` or `ratio:t60:gain`.
    pub fn parse_mode(tok: &str) -> Result<(f64, f64, Option<f64>), String> {
        let mut it = tok.split(':');
        let num = |s: Option<&str>, what: &str| -> Result<Option<f64>, String> {
            match s {
                None | Some("") => Ok(None),
                Some(s) => s
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(Some)
                    .ok_or_else(|| format!("invalid mode {} '{}' in '{}'", what, s, tok)),
            }
        };
        let ratio = num(it.next(), "ratio")?.ok_or_else(|| format!("empty mode '{}'", tok))?;
        let t60 = num(it.next(), "t60")?.unwrap_or(3.0);
        let gain = num(it.next(), "gain")?;
        if it.next().is_some() {
            return Err(format!("a mode is ratio[:t60[:gain]], got '{}'", tok));
        }
        if !(ratio > 0.0 && ratio <= 1000.0) {
            return Err(format!("mode ratio {} must be in (0, 1000]", ratio));
        }
        if !(t60 > 0.0 && t60 <= 600.0) {
            return Err(format!("mode t60 {} must be in (0, 600] seconds", t60));
        }
        if let Some(g) = gain {
            if !(0.0..=1000.0).contains(&g) {
                return Err(format!("mode gain {} must be in 0..1000", g));
            }
        }
        Ok((ratio, t60, gain))
    }

    pub fn len(&self) -> usize {
        self.ratios.len()
    }
}

/// A dense circular plate: modes (m diameters, n circles) at
/// ((m + 2n) / 2)^p, the degenerate pairs split by `split` so they beat,
/// up to `top` times the lowest mode.
fn chladni(p: f64, split: f64, top: f64, t60: f64) -> ModeSet {
    let mut r = Vec::new();
    for s in 2..200u32 {
        let base = (s as f64 / 2.0).powf(p);
        if base > top {
            break;
        }
        // every (m, n) with m + 2n = s; m > 0 modes come in sin/cos pairs
        let mut j = 0.0;
        for n in 0..=s / 2 {
            let m = s - 2 * n;
            let copies = if m == 0 { 1 } else { 2 };
            for _ in 0..copies {
                r.push(base * (1.0 + split * j));
                j += 1.0;
            }
        }
    }
    r.sort_by(|a, b| a.partial_cmp(b).unwrap());
    r.truncate(MAX_MODES);
    let lowest = r[0];
    for x in &mut r {
        *x /= lowest;
    }
    ModeSet::uniform(r, t60)
}

// ---------------------------------------------------------------------------
// Instrument specs (what a song track asks for)
// ---------------------------------------------------------------------------

/// The body a track plays.
#[derive(Clone, Debug, PartialEq)]
pub enum InstrumentKind {
    String,
    Modal(ModeSet),
    Additive(crate::additive::PartialSet),
    Growl(crate::growl::GrowlSpec),
    Guitar(crate::guitar::GuitarSpec),
    Violin(crate::strings::violin::ViolinSpec),
    Piano(crate::piano::PianoSpec),
    /// A viola, cello or contrabass, or any number of violins (strings/section.rs).
    Section(crate::strings::section::SectionSpec),
    Plate(crate::plate::PlateSpec),
    /// A sound the song describes itself (synth/).
    Synth(std::sync::Arc<crate::synth::Synth>),
}

impl InstrumentKind {
    /// Whether a knob (an instrument's) belongs to this body.
    pub fn takes(&self, p: Param) -> bool {
        match self {
            InstrumentKind::String => is_string_param(p) || p == Param::ExciteGain,
            InstrumentKind::Modal(_) => is_modal_param(p) || p == Param::ExciteGain,
            InstrumentKind::Additive(_) => crate::additive::is_additive_param(p),
            InstrumentKind::Growl(_) => crate::growl::is_growl_param(p),
            InstrumentKind::Guitar(_) => crate::guitar::is_guitar_param(p),
            InstrumentKind::Violin(_) | InstrumentKind::Section(_) => crate::strings::violin::is_violin_param(p),
            InstrumentKind::Piano(_) => crate::piano::is_piano_param(p),
            InstrumentKind::Plate(_) => crate::plate::is_plate_param(p) || p == Param::ExciteGain,
            InstrumentKind::Synth(s) => matches!(p, Param::Knob(i) if (i as usize) < s.knobs.len()),
        }
    }

    /// Whether another track's audio can drive it (`excite=`).
    pub fn excitable(&self) -> bool {
        !matches!(
            self,
            InstrumentKind::Additive(_) | InstrumentKind::Growl(_) | InstrumentKind::Guitar(_) | InstrumentKind::Violin(_) | InstrumentKind::Piano(_) | InstrumentKind::Section(_) | InstrumentKind::Synth(_)
        )
    }
}

/// One instrument track: its body and the channel whose audio excites it.
#[derive(Clone, Debug, PartialEq)]
pub struct InstrumentSpec {
    pub kind: InstrumentKind,
    pub excite: Option<u16>,
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// The waveguide's knobs, in song units.
#[derive(Clone, Copy, Debug)]
pub struct StringParams {
    /// 0 pluck, 1 strike, 2 bow, 3 none (only the excite input)
    pub excite: u8,
    /// T60 of the fundamental, seconds
    pub decay: f32,
    /// high partials decay faster: T60(f) = decay / (1 + damp (f/f1 - 1))
    pub damp: f32,
    /// inharmonicity coefficient B
    pub stiff: f32,
    /// pluck / hammer / bow point, fraction of the length from the bridge
    pub pos: f32,
    /// plectrum and hammer hardness (0 felt .. 1 steel)
    pub hard: f32,
    /// bow pressure
    pub pressure: f32,
    /// how hard a note-off damps the string (0 rings on, 1 stops it)
    pub mute: f32,
}

impl Default for StringParams {
    fn default() -> Self {
        StringParams {
            excite: 0,
            decay: 4.0,
            damp: 0.5,
            stiff: 0.0,
            pos: 0.13,
            hard: 0.5,
            pressure: 0.5,
            mute: 0.0,
        }
    }
}

/// The modal bank's knobs (the reference's names, `modal_` dropped).
#[derive(Clone, Copy, Debug)]
pub struct ModalParams {
    /// 0 strike, 1 noise burst, 2 bow, 3 none (only the excite input)
    pub excite: u8,
    pub decay: f32,
    pub damp: f32,
    pub stretch: f32,
    pub bright: f32,
    pub spread: f32,
    pub modes: usize,
    pub hard: f32,
    pub burst: f32,
    /// Fraction of a noise strike radiated as diffuse contact instead of discrete modes.
    pub diffuse: f32,
    pub mute: f32,
    /// 0 = free-running per-voice RNG; >0 = reset RNG to this seed on each attack
    pub seed: u32,
}

impl Default for ModalParams {
    fn default() -> Self {
        ModalParams {
            excite: 0,
            decay: 1.0,
            damp: 0.5,
            stretch: 0.0,
            bright: 0.0,
            spread: 0.0,
            modes: MAX_MODES,
            hard: 0.7,
            burst: 0.05,
            diffuse: 0.0,
            mute: 0.0,
            seed: 0,
        }
    }
}

/// The envelope a bow, a noise bow or the excite input's gate follows,
/// from the track's own `attack` and `release` (seconds).
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub attack: f32,
    pub release: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Gate {
            attack: 0.1,
            release: 0.2,
        }
    }
}

impl Gate {
    /// Per-sample linear steps up and down.
    pub(crate) fn steps(&self, sr: f64) -> (f64, f64) {
        (
            1.0 / (self.attack.max(0.002) as f64 * sr),
            1.0 / (self.release.max(0.005) as f64 * sr),
        )
    }
}

pub(crate) fn note_hz(note: u8, cents: f32) -> f64 {
    440.0 * ((note as f64 - 69.0 + cents as f64 / 100.0) / 12.0).exp2()
}

// ---------------------------------------------------------------------------
// The waveguide string
// ---------------------------------------------------------------------------

/// Phase delay (samples) of the first-order allpass (a + z^-1)/(1 + a z^-1).
/// The dispersion cascade: `n` identical first-order allpasses of
/// coefficient `a` (n = 0: no cascade).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Disp {
    n: usize,
    a: f64,
}

/// Phase delay of the dispersion cascade at `w`.
fn disp_delay(w: f64, d: &Disp) -> f64 {
    if d.n == 0 {
        0.0
    } else {
        d.n as f64 * allpass_delay(w, d.a)
    }
}

fn allpass_delay(w: f64, a: f64) -> f64 {
    2.0 / w * ((1.0 - a) / (1.0 + a) * (w / 2.0).tan()).atan()
}

/// Phase delay of the loss filter b/(1 - p z^-1).
fn onepole_delay(w: f64, p: f64) -> f64 {
    (p * w.sin()).atan2(1.0 - p * w.cos()) / w
}

/// |1 - p e^{-jw}|, the loss filter's denominator magnitude.
fn onepole_den(w: f64, p: f64) -> f64 {
    (1.0 - 2.0 * p * w.cos() + p * p).sqrt()
}

/// A DC blocker's coefficient, (1 - z^-1)/(1 - R z^-1) at `hz`. The loop
/// itself has none (its phase lead would flatten the low overtones); what
/// goes into the loop is DC-free instead, see `StringVoice::start`.
fn dc_coef(sr: f64, hz: f64) -> f64 {
    1.0 - 2.0 * PI * hz / sr
}

/// The four Lagrange weights for a read `d` samples back (d >= 2): taps at
/// delays floor(d)-1 .. floor(d)+2, the fraction centred between the middle two.
fn lagrange(d: f64) -> (usize, [f64; 4]) {
    let i = d.floor();
    let x = d - i + 1.0;
    let h = [
        -(x - 1.0) * (x - 2.0) * (x - 3.0) / 6.0,
        x * (x - 2.0) * (x - 3.0) / 2.0,
        -x * (x - 1.0) * (x - 3.0) / 2.0,
        x * (x - 1.0) * (x - 2.0) / 6.0,
    ];
    (i as usize - 1, h)
}

/// The interpolated read's response at `w`: (phase delay in samples, gain).
fn lagrange_response(d: f64, w: f64) -> (f64, f64) {
    let (first, h) = lagrange(d);
    let (mut re, mut im) = (0.0, 0.0);
    for (k, hk) in h.iter().enumerate() {
        let ph = -w * k as f64;
        re += hk * ph.cos();
        im += hk * ph.sin();
    }
    (first as f64 - im.atan2(re) / w, (re * re + im * im).sqrt())
}

/// What a voice's loop is built from, solved for one pitch.
#[derive(Clone, Copy, Debug)]
struct LoopDesign {
    /// bridge segment, whole samples
    na: usize,
    /// nut segment, fractional samples (Lagrange read)
    nb: f64,
    /// loss filter: y = g (1 - p) x + p y
    g: f64,
    p: f64,
    /// dispersion: the allpass cascade (`n` sections of coefficient `a`)
    a: Disp,
}

/// Solve a loop for fundamental `f1`: the loss filter for the decay, the
/// dispersion cascade for the stiffness, then the two delay lengths so the
/// loop's total phase delay at f1 is exactly one period.
fn design_loop(sr: f64, f1: f64, sp: &StringParams, cached_a: Option<Disp>) -> LoopDesign {
    let w1 = 2.0 * PI * f1 / sr;
    let period = sr / f1;
    let (p, g1) = design_loss(sr, f1, sp.decay as f64, sp.damp as f64);
    let a = cached_a.unwrap_or_else(|| fit_dispersion(sr, f1, sp.stiff as f64, p));
    let disp = disp_delay(w1, &a);
    let pure = (period - disp - onepole_delay(w1, p)).max(3.0);
    let pos = (sp.pos as f64).clamp(0.01, 0.5);
    // the excitation point: the bridge side's round trip, filters and all,
    // is `pos` of the loop (as near as a stiff string's cascade allows)
    let na = ((pos * period - disp - onepole_delay(w1, p)).round().max(1.0) as usize)
        .clamp(1, (pure - 2.0).floor().max(1.0) as usize);
    let (nb, lag_gain) = solve_nut(pure - na as f64, w1);
    // the interpolator's droop at f1 is part of the loop gain
    let g = (g1 * onepole_den(w1, p) / (1.0 - p) / lag_gain).min(0.99995);
    LoopDesign { na, nb, g, p, a }
}

/// The nut segment's read position whose phase delay at `w1` is `want`
/// samples (Newton on the interpolator's own response), and its gain there.
fn solve_nut(want: f64, w1: f64) -> (f64, f64) {
    let want = want.max(2.0);
    let mut d = want;
    for _ in 0..4 {
        let (pd, _) = lagrange_response(d, w1);
        d = (d + want - pd).max(2.0);
    }
    (d, lagrange_response(d, w1).1)
}

/// The loss filter: per-pass gain at the fundamental for exactly `t60`
/// seconds, and a pole that makes the partial at 8 f1 (or 0.4 Nyquist)
/// decay as T60(f) = t60 / (1 + damp (f/f1 - 1)) says. Returns (p, G1).
fn design_loss(sr: f64, f1: f64, t60: f64, damp: f64) -> (f64, f64) {
    let per_pass = |f: f64| -> f64 {
        let t = t60 / (1.0 + damp * (f / f1 - 1.0)).max(1e-3);
        10f64.powf(-3.0 / (t * f1))
    };
    let g1 = per_pass(f1);
    let w1 = 2.0 * PI * f1 / sr;
    let w2 = (8.0 * w1).min(0.4 * PI);
    if damp <= 0.0 || w2 < 1.5 * w1 {
        return (0.0, g1);
    }
    let f2 = w2 * sr / (2.0 * PI);
    let want = per_pass(f2) / g1;
    let ratio = |p: f64| onepole_den(w1, p) / onepole_den(w2, p);
    let (mut lo, mut hi) = (0.0, 0.999);
    if ratio(hi) > want {
        return (hi, g1);
    }
    for _ in 0..50 {
        let mid = 0.5 * (lo + hi);
        if ratio(mid) > want {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (0.5 * (lo + hi), g1)
}

/// The dispersion cascade for inharmonicity `b`: the partials of a stiff
/// string sit at k f0 sqrt(1 + b k^2) (f0 the flexible string's pitch, so
/// the first partial is the note). For 8, 16 and 32 identical first-order
/// allpasses, the coefficient that puts the loop's phase at 2 pi k at those
/// partials (k = 2..16, below 0.45 pi; the error weighted in cents) is
/// found by a scan over each section's DC delay and a golden-section
/// refinement; the cascade with the least error wins. More, smaller
/// sections follow the stiff string's gently falling delay further up;
/// the cascade may take 85% of the loop, so very stiff high strings run
/// out of room and stretch less than asked.
fn fit_dispersion(sr: f64, f1: f64, b: f64, p: f64) -> Disp {
    if b <= 1e-8 {
        return Disp::default();
    }
    let w1 = 2.0 * PI * f1 / sr;
    let period = sr / f1;
    let f0 = f1 / (1.0 + b).sqrt();
    let targets: Vec<(f64, f64)> = (2..=16)
        .map(|k| {
            let k = k as f64;
            (k, 2.0 * PI * f0 * k * (1.0 + b * k * k).sqrt() / sr)
        })
        .filter(|&(_, w)| w < 0.45 * PI)
        .collect();
    if targets.is_empty() {
        return Disp::default();
    }
    let fixed = |w: f64| onepole_delay(w, p);
    let room = (0.85 * period).min(period - 6.0);
    let mut best = (f64::INFINITY, Disp::default());
    for n in [8usize, 16, 32] {
        let m = n as f64;
        // each section's DC delay t (a = (1 - t)/(1 + t)), from one sample
        // up to its share of the room
        let t_max = room / m;
        if t_max <= 1.05 {
            continue;
        }
        let cost = |lt: f64| -> f64 {
            let t = lt.exp();
            let a = (1.0 - t) / (1.0 + t);
            let at_f1 = m * allpass_delay(w1, a);
            if at_f1 > room {
                return f64::INFINITY;
            }
            let pure = period - at_f1 - fixed(w1);
            targets
                .iter()
                .map(|&(k, w)| {
                    let e = (w * (pure + m * allpass_delay(w, a) + fixed(w)) - 2.0 * PI * k) / k;
                    e * e
                })
                .sum()
        };
        let (lo, hi) = (0.0, t_max.ln());
        let steps = 48;
        let mut at = (0, f64::INFINITY);
        for i in 0..=steps {
            let c = cost(lo + (hi - lo) * i as f64 / steps as f64);
            if c < at.1 {
                at = (i, c);
            }
        }
        let h = (hi - lo) / steps as f64;
        let (mut x0, mut x3) = (lo + h * (at.0 as f64 - 1.0), lo + h * (at.0 as f64 + 1.0));
        x0 = x0.max(lo);
        x3 = x3.min(hi);
        let gr = 0.5 * (5f64.sqrt() - 1.0);
        let mut x1 = x3 - gr * (x3 - x0);
        let mut x2 = x0 + gr * (x3 - x0);
        let (mut c1, mut c2) = (cost(x1), cost(x2));
        for _ in 0..40 {
            if c1 < c2 {
                x3 = x2;
                x2 = x1;
                c2 = c1;
                x1 = x3 - gr * (x3 - x0);
                c1 = cost(x1);
            } else {
                x0 = x1;
                x1 = x2;
                c1 = c2;
                x2 = x0 + gr * (x3 - x0);
                c2 = cost(x2);
            }
        }
        let lt = 0.5 * (x0 + x3);
        let c = cost(lt);
        if c < best.0 {
            let t = lt.exp();
            best = (c, Disp { n, a: (1.0 - t) / (1.0 + t) });
        }
    }
    best.1
}

/// A circular delay line read at integer or fractional delays (delay 1 is
/// the newest sample).
struct Line {
    buf: Vec<f32>,
    w: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Line {
            buf: vec![0.0; len.max(8)],
            w: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w += 1;
        if self.w == self.buf.len() {
            self.w = 0;
        }
    }

    #[inline]
    fn at(&self, delay: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.w + n - delay) % n]
    }

    #[inline]
    fn frac(&self, first: usize, h: &[f32; 4]) -> f32 {
        self.at(first) * h[0] + self.at(first + 1) * h[1] + self.at(first + 2) * h[2] + self.at(first + 3) * h[3]
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Strike {
    /// a lowpassed noise burst one period long (the plectrum)
    Pluck,
    /// a raised-cosine force pulse (the hammer)
    Hammer,
}

/// A note bend in flight: `oct` octaves, progress `x` stepping `inc` a
/// sample, shaped by the track's bend curve (`power`, see voice.rs).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bend {
    pub(crate) oct: f64,
    pub(crate) x: f64,
    pub(crate) inc: f64,
    pub(crate) power: f64,
}

impl Bend {
    pub(crate) fn offset(&self) -> f64 {
        if self.oct == 0.0 {
            0.0
        } else {
            self.oct * (1.0 - (1.0 - self.x.min(1.0)).powf(self.power))
        }
    }

    fn moving(&self) -> bool {
        self.oct != 0.0 && self.x < 1.0
    }
}

/// One string.
struct StringVoice {
    key: u8,
    held: bool,
    active: bool,
    age: u64,
    /// the note's own pitch and the bend riding on it
    base_hz: f64,
    hz: f64,
    bend: Bend,
    bridge: Line,
    nut: Line,
    design: LoopDesign,
    taps_first: usize,
    taps: [f32; 4],
    lp_b: f32,
    lp_p: f32,
    lp_z: f32,
    /// a DC blocker on the excite input
    dc_r: f32,
    in_x: f32,
    in_y: f32,
    ap_n: usize,
    ap_a: f32,
    ap_z: [f32; DISPERSION_SECTIONS],
    /// extra loss on the nut reflection after a damped note-off
    nut_gain: f32,
    nut_target: f32,
    /// the excitation in flight
    strike: Option<Strike>,
    exc_n: usize,
    exc_len: usize,
    exc_amp: f32,
    exc_c: f32,
    exc_z: f32,
    /// subtracted over the first period: the excitation's own mean, so
    /// nothing reaches the loop's 0 Hz mode (a rectangle one period long
    /// is zero at every harmonic, so the tone is untouched)
    exc_dc: f32,
    exc_dc_len: usize,
    rng: Rng,
    /// the bow and the excite input's gate (0..1), the bow's speed and
    /// its reciprocal
    gate: f64,
    bow_speed: f32,
    bow_inv: f32,
    n_sample: u64,
    /// output peak follower, for sleeping
    level: f64,
    quiet: u32,
}

/// What every string of one instrument reads while it renders.
#[derive(Clone, Copy)]
struct StringCtx {
    sr: f64,
    p: StringParams,
    gate_steps: (f64, f64),
    /// the bow table's slope at unit bow speed, from the pressure
    bow_width: f32,
}

impl StringVoice {
    fn new(sr: f64, index: usize) -> Self {
        let cap = (sr / MIN_STRING_HZ).ceil() as usize + 16;
        StringVoice {
            key: 0,
            held: false,
            active: false,
            age: 0,
            base_hz: 110.0,
            hz: 110.0,
            bend: Bend::default(),
            bridge: Line::new(cap / 2 + 16),
            nut: Line::new(cap),
            design: LoopDesign {
                na: 1,
                nb: 2.0,
                g: 0.0,
                p: 0.0,
                a: Disp::default(),
            },
            taps_first: 1,
            taps: [0.0, 1.0, 0.0, 0.0],
            lp_b: 0.0,
            lp_p: 0.0,
            lp_z: 0.0,
            dc_r: dc_coef(sr, 5.0) as f32,
            in_x: 0.0,
            in_y: 0.0,
            ap_n: 0,
            ap_a: 0.0,
            ap_z: [0.0; DISPERSION_SECTIONS],
            nut_gain: 1.0,
            nut_target: 1.0,
            strike: None,
            exc_n: 0,
            exc_len: 0,
            exc_amp: 0.0,
            exc_c: 0.0,
            exc_z: 0.0,
            exc_dc: 0.0,
            exc_dc_len: 0,
            rng: Rng::new(crate::rng::seed(0x5712 + index as u32)),
            gate: 0.0,
            bow_speed: 0.0,
            bow_inv: 0.0,
            n_sample: 0,
            level: 0.0,
            quiet: 0,
        }
    }

    fn apply_design(&mut self, d: LoopDesign) {
        self.design = d;
        let (first, h) = lagrange(d.nb);
        self.taps_first = first;
        self.taps = [h[0] as f32, h[1] as f32, h[2] as f32, h[3] as f32];
        self.lp_b = (d.g * (1.0 - d.p)) as f32;
        self.lp_p = d.p as f32;
        self.ap_n = d.a.n;
        self.ap_a = d.a.a as f32;
    }

    /// Re-solve the nut segment for the current (bent) pitch, keeping the
    /// bridge segment, the loss filter and the dispersion as they are.
    fn retune(&mut self, sr: f64) {
        let w1 = 2.0 * PI * self.hz / sr;
        let d = self.design;
        let disp = disp_delay(w1, &d.a);
        let want = sr / self.hz - disp - onepole_delay(w1, d.p) - d.na as f64;
        let cap = (self.nut.buf.len() - 4) as f64;
        let (nb, _) = solve_nut(want.min(cap), w1);
        let (first, h) = lagrange(nb);
        self.design.nb = nb;
        self.taps_first = first;
        self.taps = [h[0] as f32, h[1] as f32, h[2] as f32, h[3] as f32];
    }

    fn start(&mut self, ctx: &StringCtx, disp: Disp, key: u8, hz: f64, vel: f32, age: u64) {
        let sr = ctx.sr;
        let fresh = !self.active;
        self.key = key;
        self.held = true;
        self.active = true;
        self.age = age;
        self.base_hz = hz;
        self.hz = hz;
        self.bend = Bend::default();
        if fresh {
            self.bridge.clear();
            self.nut.clear();
            self.lp_z = 0.0;
            self.in_x = 0.0;
            self.in_y = 0.0;
            self.ap_z = [0.0; DISPERSION_SECTIONS];
            self.gate = 0.0;
        }
        self.apply_design(design_loop(sr, hz, &ctx.p, Some(disp)));
        self.nut_gain = 1.0;
        self.nut_target = 1.0;
        self.level = 1.0;
        self.quiet = 0;
        let vel = vel.clamp(0.0, 1.0);
        let hard = ctx.p.hard.clamp(0.0, 1.0);
        self.strike = match ctx.p.excite {
            0 => Some(Strike::Pluck),
            1 => Some(Strike::Hammer),
            _ => None,
        };
        self.exc_n = 0;
        self.exc_z = 0.0;
        match self.strike {
            Some(Strike::Pluck) => {
                // a noise burst one period long through the plectrum's
                // lowpass: harder picks and harder playing are brighter
                self.exc_len = (sr / hz).round().max(2.0) as usize;
                let fc = (hz * (1.5 + 40.0 * (hard * hard) as f64 * (0.3 + 0.7 * vel as f64)))
                    .min(0.45 * sr);
                self.exc_c = (-2.0 * PI * fc / sr).exp() as f32;
                self.exc_amp = vel * 1.6;
                // the burst's mean, from a dry run of the same noise
                let (mut rng, mut z, mut sum) = (self.rng, 0.0f32, 0.0f32);
                for _ in 0..self.exc_len {
                    z = rng.bipolar() * (1.0 - self.exc_c) + self.exc_c * z;
                    sum += z * self.exc_amp;
                }
                self.exc_dc = sum / self.exc_len as f32;
            }
            Some(Strike::Hammer) => {
                // contact time shrinks with a harder felt and a harder
                // blow; the impulse (the pulse's area) follows the velocity
                let tc = (0.0045 - 0.004 * hard as f64) * (1.25 - 0.5 * vel as f64);
                let samples = |t: f64| (t * sr).round().max(2.0) as usize;
                self.exc_amp = vel * 4.0 * (0.0005 * sr) as f32 / samples(tc) as f32;
                // and never reaches a whole period: a pulse of two or more
                // has next to nothing at the note's own pitch, so the string
                // hardly rings and the slow push is what one hears. A high
                // note's hammer pushes as hard and lets go sooner, a soft
                // one still later than a hard one
                let periods = tc * hz;
                self.exc_len = samples(if periods > 0.6 { (1.0 - 0.24 / periods) / hz } else { tc });
                // the pulse's area, spread back out over one period
                self.exc_dc = self.exc_amp * 0.5 * self.exc_len as f32 / (sr / hz) as f32;
            }
            None => self.exc_dc = 0.0,
        }
        self.exc_dc_len = (sr / hz).round() as usize;
        // the bow's speed follows the velocity
        self.bow_speed = 0.015 + 0.115 * vel;
        self.bow_inv = 1.0 / self.bow_speed;
    }

    fn release(&mut self, ctx: &StringCtx) {
        self.held = false;
        let mute = ctx.p.mute.clamp(0.0, 1.0) as f64;
        if mute > 0.0 {
            // per pass: from the string's own T60 toward 60 ms
            let t60 = (ctx.p.decay as f64).max(0.05);
            let t_rel = (t60.ln() + mute * (0.06f64.ln() - t60.ln())).exp();
            let extra = 10f64.powf(-3.0 / (t_rel * self.hz) + 3.0 / (t60 * self.hz));
            self.nut_target = extra as f32;
        }
    }

    /// One sample. `input` is the excite track's audio (already scaled).
    #[inline]
    fn render(&mut self, ctx: &StringCtx, input: f32) -> f32 {
        let (up, down) = ctx.gate_steps;
        if self.held {
            self.gate = (self.gate + up).min(1.0);
        } else {
            self.gate = (self.gate - down).max(0.0);
        }
        self.nut_gain += (self.nut_target - self.nut_gain) * 0.002;

        // the bridge reflection: loss, dispersion, inversion
        let a_out = self.bridge.at(self.design.na);
        let mut x = self.lp_b * a_out + self.lp_p * self.lp_z;
        self.lp_z = x;
        if self.ap_n > 0 {
            let a = self.ap_a;
            for z in self.ap_z[..self.ap_n].iter_mut() {
                let y = a * x + *z;
                *z = x - a * y;
                x = y;
            }
        }
        let br = -x;
        // the nut reflection (and the damper's extra loss)
        let nr = -self.nut.frac(self.taps_first, &self.taps) * self.nut_gain;

        // the excitation at the junction: the excite input (DC-blocked),
        // the pluck or hammer, less their mean over the first period
        let gated = input * self.gate as f32;
        let mut e = gated - self.in_x + self.dc_r * self.in_y;
        self.in_x = gated;
        self.in_y = e;
        if self.exc_dc_len > 0 {
            e -= self.exc_dc;
            self.exc_dc_len -= 1;
        }
        if let Some(kind) = self.strike {
            match kind {
                Strike::Pluck => {
                    let noise = self.rng.bipolar();
                    self.exc_z = noise * (1.0 - self.exc_c) + self.exc_c * self.exc_z;
                    e += self.exc_z * self.exc_amp;
                }
                Strike::Hammer => {
                    let t = (self.exc_n as f32 + 0.5) / self.exc_len as f32;
                    e += self.exc_amp * 0.5 * (1.0 - (std::f32::consts::TAU * t).cos());
                }
            }
            self.exc_n += 1;
            if self.exc_n >= self.exc_len {
                self.strike = None;
            }
        }
        let (into_bridge, into_nut) = if ctx.p.excite == 2 {
            // the bow: friction at the bow point, the STK's bow table with
            // its width scaled to the bow's speed, so the speed (the note's
            // velocity) sets the loudness and pressure alone the motion.
            // The bow leaves the string as the gate closes.
            let contact = self.gate as f32;
            let vb = self.bow_speed * contact;
            let dv = vb - (br + nr);
            let slope = ctx.bow_width * self.bow_inv;
            let f = contact * dv * ((dv * slope).abs() + 0.75).powi(-4).min(1.0);
            (nr + f + e, br + f + e)
        } else {
            (nr + e, br + e)
        };
        self.bridge.push(into_bridge);
        self.nut.push(into_nut);

        // the bend moves the nut end, a finger sliding along the string
        self.n_sample += 1;
        if self.bend.moving() {
            self.bend.x += self.bend.inc;
            if self.n_sample % 16 == 0 || self.bend.x >= 1.0 {
                self.hz = self.base_hz * self.bend.offset().exp2();
                self.retune(ctx.sr);
            }
        }

        let mag = (a_out as f64).abs();
        if mag > self.level {
            self.level = mag;
        } else {
            self.level *= 0.9995;
        }
        if !self.held && self.strike.is_none() && self.gate == 0.0 && self.level < SILENCE {
            self.quiet += 1;
            if self.quiet > 2048 {
                self.active = false;
            }
        } else {
            self.quiet = 0;
        }
        if !a_out.is_finite() {
            // never let a bad input poison the loop for good
            self.active = false;
            self.bridge.clear();
            self.nut.clear();
            return 0.0;
        }
        a_out
    }
}

/// A polyphonic string instrument.
pub struct StringInstrument {
    sr: f64,
    pub p: StringParams,
    gate_steps: (f64, f64),
    voices: Vec<StringVoice>,
    counter: u64,
    /// fitted dispersion coefficients, by (pitch, stiffness, decay, damp)
    disp_cache: Vec<([u32; 4], Disp)>,
    /// the output's DC blocker
    out_r: f32,
    out_x: f32,
    out_y: f32,
}

impl StringInstrument {
    pub fn new(sr: f32) -> Self {
        let sr = sr as f64;
        StringInstrument {
            sr,
            p: StringParams::default(),
            gate_steps: Gate::default().steps(sr),
            voices: (0..STRING_VOICES).map(|i| StringVoice::new(sr, i)).collect(),
            counter: 0,
            disp_cache: Vec::new(),
            out_r: dc_coef(sr, 5.0) as f32,
            out_x: 0.0,
            out_y: 0.0,
        }
    }

    fn ctx(&self) -> StringCtx {
        StringCtx {
            sr: self.sr,
            p: self.p,
            gate_steps: self.gate_steps,
            // pressure 0..1: a light bow (0.6) to a heavy one (0.1); 0.5
            // holds Helmholtz motion near the bridge over every decay
            bow_width: 0.6 * 6f32.powf(-self.p.pressure.clamp(0.0, 1.0)),
        }
    }

    /// The pitch range a string's loop can hold.
    fn clamp_hz(&self, hz: f64) -> f64 {
        hz.clamp(MIN_STRING_HZ * 1.5, self.sr / 6.0)
    }

    fn dispersion_for(&mut self, hz: f64) -> Disp {
        let p = self.p;
        let key = [
            (hz as f32).to_bits(),
            p.stiff.to_bits(),
            p.decay.to_bits(),
            p.damp.to_bits(),
        ];
        if let Some(&(_, a)) = self.disp_cache.iter().find(|(k, _)| *k == key) {
            return a;
        }
        let (pole, _) = design_loss(self.sr, hz, p.decay as f64, p.damp as f64);
        let a = fit_dispersion(self.sr, hz, p.stiff as f64, pole);
        if self.disp_cache.len() >= 128 {
            self.disp_cache.clear();
        }
        self.disp_cache.push((key, a));
        a
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        self.counter += 1;
        let age = self.counter;
        let hz = self.clamp_hz(hz);
        // a key already ringing is struck again where it is; else a free
        // voice, else the quietest released one, else the oldest
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.key == key)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.held)
                    .min_by(|a, b| a.1.level.total_cmp(&b.1.level))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                (0..self.voices.len())
                    .min_by_key(|&i| self.voices[i].age)
                    .unwrap()
            });
        let disp = self.dispersion_for(hz);
        let ctx = self.ctx();
        self.voices[idx].start(&ctx, disp, key, hz, vel, age);
    }

    pub fn note_off(&mut self, key: u8) {
        let ctx = self.ctx();
        for v in self.voices.iter_mut().filter(|v| v.held && v.key == key) {
            v.release(&ctx);
        }
    }

    /// Every key up, and a hand on what rings, whatever `str_mute` says.
    pub fn stop(&mut self) {
        let mut ctx = self.ctx();
        ctx.p.mute = 1.0;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.release(&ctx);
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        let sr = self.sr;
        for v in self.voices.iter_mut().filter(|v| v.held && v.key == key) {
            v.base_hz = v.hz;
            v.bend = Bend {
                oct: semitones as f64 / 12.0,
                x: 0.0,
                inc: 1.0 / (seconds.max(1e-3) as f64 * sr),
                power: power as f64,
            };
        }
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.gate_steps = gate.steps(self.sr);
    }

    /// The decay or damping moved: sounding strings re-solve their loss
    /// filters (and the nut segment for the new filter's phase) at once.
    pub fn changed(&mut self) {
        let ctx = self.ctx();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let na = v.design.na;
            let mut d = design_loop(ctx.sr, v.hz, &ctx.p, Some(v.design.a));
            d.na = na;
            v.apply_design(d);
            v.retune(ctx.sr);
        }
    }

    pub fn render(&mut self, input: f32) -> f32 {
        let ctx = self.ctx();
        let mut out = 0.0;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            out += v.render(&ctx, input);
        }
        // the bow's steady drag leaves the loop an offset: block it at the
        // output, where it cannot touch the string's own motion
        let y = out - self.out_x + self.out_r * self.out_y;
        self.out_x = out;
        self.out_y = y;
        y * STRING_V
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

// ---------------------------------------------------------------------------
// The modal bank
// ---------------------------------------------------------------------------

/// The reference's strike: a one-sample impulse through a one-pole lowpass
/// for 64 samples (a soft mallet to a hard one), scaled to a sum of 40.
pub fn strike_shape(sr: f64, hardness: f64) -> [f64; 64] {
    let a = (-2.0 * PI * (500.0 + 15000.0 * hardness) / sr).exp();
    let mut x = [0.0; 64];
    x[0] = 1.0;
    for i in 1..64 {
        x[i] = x[i - 1] * a;
    }
    let norm = (1.0 - a) / (1.0 - a.powi(64)) * 40.0;
    for v in &mut x {
        *v *= norm;
    }
    x
}

/// One bank of two-pole resonators, one per mode.
struct ModalVoice {
    key: u8,
    held: bool,
    active: bool,
    age: u64,
    base_hz: f64,
    hz: f64,
    bend: Bend,
    vel: f64,
    n: usize,
    a1: Vec<f64>,
    a2: Vec<f64>,
    gin: Vec<f64>,
    /// which side a mode sits on: gl 1 for the kept-even modes (panned
    /// left by the spread), gr 1 for the kept-odd ones (right)
    gl: Vec<f64>,
    gr: Vec<f64>,
    y1: Vec<f64>,
    y2: Vec<f64>,
    /// how many modes sound, and until when modes beyond them (or pushed
    /// past Nyquist) are still dying away rather than cut off
    count: usize,
    fade_until: u64,
    /// the spread the pan gains are at, gliding to the knob's
    spread: f64,
    /// the excitation in flight
    strike: Option<[f64; 64]>,
    burst_n: usize,
    burst_len: usize,
    burst_c: f64,
    burst_z: f64,
    // Direct contact uses the same random stream as the resonators. Sample
    // its colour and mix at note-on so automation cannot step a ringing hit.
    diffuse: f64,
    contact_hp: f64,
    contact_lp: f64,
    contact_z: [f64; 4],
    rng: Rng,
    gate: f64,
    /// how far the damper has shortened every T60 (1 = not at all)
    damper: f64,
    n_sample: u64,
    energy: f64,
}

impl ModalVoice {
    fn new(index: usize) -> Self {
        ModalVoice {
            key: 0,
            held: false,
            active: false,
            age: 0,
            base_hz: 220.0,
            hz: 220.0,
            bend: Bend::default(),
            vel: 0.0,
            n: 0,
            a1: vec![0.0; MAX_MODES],
            a2: vec![0.0; MAX_MODES],
            gin: vec![0.0; MAX_MODES],
            gl: vec![0.0; MAX_MODES],
            gr: vec![0.0; MAX_MODES],
            y1: vec![0.0; MAX_MODES],
            y2: vec![0.0; MAX_MODES],
            count: 0,
            fade_until: 0,
            spread: 0.0,
            strike: None,
            burst_n: 0,
            burst_len: 0,
            burst_c: 0.0,
            burst_z: 0.0,
            diffuse: 0.0,
            contact_hp: 0.0,
            contact_lp: 0.0,
            contact_z: [0.0; 4],
            rng: Rng::new(crate::rng::seed(0x40da1 + index as u32)),
            gate: 0.0,
            damper: 1.0,
            n_sample: 0,
            energy: 0.0,
        }
    }

    /// The reference's coefficient pass: every mode's pole and gain for
    /// the voice's pitch, the bank's shapes and the damper.
    fn configure(&mut self, set: &ModeSet, p: &ModalParams, sr: f64) {
        let count = set.len().min(p.modes.max(1)).min(MAX_MODES);
        let stretch = p.stretch as f64;
        let mut kept = 0usize;
        let mut norm = 0.0;
        let mut live = [false; MAX_MODES];
        // A mode leaving (past the count, or stretched or bent past
        // Nyquist) stops taking input and dies away over ~20 ms on its own
        // pitch instead of being cut, which would click
        let fast = 10f64.powf(-3.0 / (0.02 * sr));
        let mut fading = false;
        let mut fade = |a1: &mut f64, a2: &mut f64, gin: &mut f64| {
            if *a2 != 0.0 && *gin != 0.0 {
                let cosw = *a1 / (2.0 * (-*a2).sqrt());
                *a1 = 2.0 * fast * cosw;
                *a2 = -fast * fast;
                *gin = 0.0;
                fading = true;
            }
        };
        for m in 0..count {
            let r0 = set.ratios[m];
            let r = r0 * (1.0 + stretch * (r0 - 1.0));
            let f = self.hz * r;
            if !(f > 0.0 && f < sr / 2.0 * 0.95) {
                // (it keeps its side while it dies)
                fade(&mut self.a1[m], &mut self.a2[m], &mut self.gin[m]);
                continue;
            }
            live[m] = true;
            let t60 = p.decay as f64 * set.t60[m] / (1.0 + p.damp as f64 * (r - 1.0)).max(0.05)
                * self.damper;
            let rr = 10f64.powf(-3.0 / (t60 * sr));
            let w = 2.0 * PI * f / sr;
            let g = set.gains[m].unwrap_or(1.0 / r) * r.powf(p.bright as f64);
            self.a1[m] = 2.0 * rr * w.cos();
            self.a2[m] = -rr * rr;
            // gin holds g for now; (1 - r) and the normalisation below
            // gin holds g times (1 - r) until the normalisation below
            self.gin[m] = g * (1.0 - rr);
            norm += g * g;
            let even = kept % 2 == 0;
            self.gl[m] = if even { 1.0 } else { 0.0 };
            self.gr[m] = if even { 0.0 } else { 1.0 };
            kept += 1;
        }
        let norm = if norm > 0.0 { 1.0 / norm.sqrt() } else { 0.0 };
        for m in 0..count {
            if live[m] {
                self.gin[m] *= norm;
            }
        }
        for m in count..self.n {
            fade(&mut self.a1[m], &mut self.a2[m], &mut self.gin[m]);
        }
        if fading {
            self.fade_until = self.n_sample + (0.1 * sr) as u64;
        }
        // the dying modes stay in the loop until they have gone
        self.n = if self.n_sample < self.fade_until {
            count.max(self.n)
        } else {
            count
        };
        self.count = count;
    }

    #[inline]
    fn render(&mut self, set: &ModeSet, p: &ModalParams, sr: f64, steps: (f64, f64), input: f64) -> (f64, f64) {
        let (up, down) = steps;
        if self.held {
            self.gate = (self.gate + up).min(1.0);
        } else {
            self.gate = (self.gate - down).max(0.0);
        }
        let mut x = input * self.gate;
        let mut direct = 0.0;
        if let Some(s) = &self.strike {
            x += s[self.burst_n] * self.vel;
            self.burst_n += 1;
            if self.burst_n == 64 {
                self.strike = None;
            }
        } else if self.burst_n < self.burst_len {
            // a noise burst, fading out over its length
            let t = self.burst_n as f64 / self.burst_len as f64;
            let noise = self.rng.bipolar() as f64;
            self.burst_z = noise * (1.0 - self.burst_c) + self.burst_c * self.burst_z;
            let strike = self.burst_z * (1.0 - t) * (1.0 - t) * self.vel * 6.0;
            if self.diffuse == 0.0 {
                x += strike;
            } else {
                // Scrape, wires and air radiate over a continuum between the
                // poles. Two high-pass and two low-pass sections keep that
                // component clear of the fundamental and the Nyquist edge.
                let mut contact = noise;
                for z in &mut self.contact_z[..2] {
                    *z += self.contact_hp * (contact - *z);
                    contact -= *z;
                }
                for z in &mut self.contact_z[2..] {
                    *z += self.contact_lp * (contact - *z);
                    contact = *z;
                }
                // The contacts separate progressively. Unlike the quadratic
                // blow driving the body, they persist into the back of a hit.
                let env = (1.0 - t * t) * (1.0 - t * t);
                direct = 0.62 * self.vel * self.diffuse * contact * env;
                x += strike * (1.0 - self.diffuse);
            }
            self.burst_n += 1;
        }
        if p.excite == 2 {
            // the noise bow: sustained for as long as the gate is open
            x += self.rng.bipolar() as f64 * 1.7320508 * NOISE_BOW * self.vel * self.gate;
        }
        // four modes abreast with a running sum each (one sum would chain
        // every mode behind the last and keep the loop from vectorising)
        let n = self.n;
        let (mut al, mut ar) = ([0.0f64; 4], [0.0f64; 4]);
        let modes = self.a1[..n]
            .chunks_exact(4)
            .zip(self.a2[..n].chunks_exact(4))
            .zip(self.gin[..n].chunks_exact(4))
            .zip(self.gl[..n].chunks_exact(4))
            .zip(self.gr[..n].chunks_exact(4))
            .zip(self.y1[..n].chunks_exact_mut(4))
            .zip(self.y2[..n].chunks_exact_mut(4));
        for ((((((a1, a2), gin), gl), gr), y1), y2) in modes {
            for j in 0..4 {
                let y = a1[j] * y1[j] + a2[j] * y2[j] + gin[j] * x;
                y2[j] = y1[j];
                y1[j] = y;
                al[j] += y * gl[j];
                ar[j] += y * gr[j];
            }
        }
        for m in n / 4 * 4..n {
            let y = self.a1[m] * self.y1[m] + self.a2[m] * self.y2[m] + self.gin[m] * x;
            self.y2[m] = self.y1[m];
            self.y1[m] = y;
            al[0] += y * self.gl[m];
            ar[0] += y * self.gr[m];
        }
        // the two sides through the pan law, the spread gliding (~5 ms)
        // so a fast lane never steps the gains
        let target = p.spread as f64;
        if self.spread != target {
            self.spread += (target - self.spread) * (1.0 - (-1.0 / (0.005 * sr)).exp());
            if (self.spread - target).abs() < 1e-9 {
                self.spread = target;
            }
        }
        let (near, far) = (((1.0 + self.spread) / 2.0).sqrt(), ((1.0 - self.spread) / 2.0).sqrt());
        let even = (al[0] + al[1]) + (al[2] + al[3]);
        let odd = (ar[0] + ar[1]) + (ar[2] + ar[3]);
        let l = even * near + odd * far + direct;
        let r = even * far + odd * near + direct;
        self.n_sample += 1;
        if self.n > self.count && self.n_sample >= self.fade_until {
            for m in self.count..self.n {
                self.a1[m] = 0.0;
                self.a2[m] = 0.0;
                self.gin[m] = 0.0;
                self.y1[m] = 0.0;
                self.y2[m] = 0.0;
            }
            self.n = self.count;
        }
        if self.bend.moving() {
            self.bend.x += self.bend.inc;
            if self.n_sample % 32 == 0 || self.bend.x >= 1.0 {
                self.hz = self.base_hz * self.bend.offset().exp2();
                self.configure(set, p, sr);
            }
        }
        // sleep once the bank has rung down and nothing drives it
        if self.n_sample % 256 == 0 {
            self.energy = self.y1[..n].iter().map(|y| y * y).sum();
            if !self.held
                && self.strike.is_none()
                && self.burst_n >= self.burst_len
                && self.gate == 0.0
                && self.energy < SILENCE * SILENCE
            {
                self.active = false;
            }
        }
        (l, r)
    }
}

/// A polyphonic modal instrument.
pub struct ModalInstrument {
    sr: f64,
    /// the knobs as set
    pub p: ModalParams,
    /// decay, damp, stretch and bright as the sounding banks have them,
    /// gliding to `p` (~10 ms) so a lane never steps the coefficients
    cur: ModalParams,
    tick: u32,
    pub modes: ModeSet,
    gate_steps: (f64, f64),
    voices: Vec<ModalVoice>,
    counter: u64,
}

impl ModalInstrument {
    pub fn new(sr: f32, modes: ModeSet) -> Self {
        let sr = sr as f64;
        ModalInstrument {
            sr,
            p: ModalParams::default(),
            cur: ModalParams::default(),
            tick: 0,
            modes,
            gate_steps: Gate::default().steps(sr),
            voices: (0..MODAL_VOICES).map(ModalVoice::new).collect(),
            counter: 0,
        }
    }

    /// The knobs a bank is configured with: the gliding ones where they
    /// are now, the rest as set.
    fn knobs(&self) -> ModalParams {
        ModalParams {
            decay: self.cur.decay,
            damp: self.cur.damp,
            stretch: self.cur.stretch,
            bright: self.cur.bright,
            ..self.p
        }
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        if self.active_voices() == 0 {
            // nothing sounding: no glide to make
            self.cur = self.p;
        }
        self.counter += 1;
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.key == key)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.held)
                    .min_by(|a, b| a.1.energy.total_cmp(&b.1.energy))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap()
            });
        let (sr, p) = (self.sr, self.knobs());
        let v = &mut self.voices[idx];
        if !v.active {
            v.y1.iter_mut().for_each(|y| *y = 0.0);
            v.y2.iter_mut().for_each(|y| *y = 0.0);
            v.gate = 0.0;
            v.fade_until = 0;
            v.spread = p.spread as f64;
            v.n = 0;
        }
        v.key = key;
        v.held = true;
        v.active = true;
        v.age = self.counter;
        v.base_hz = hz;
        v.hz = hz;
        v.bend = Bend::default();
        v.vel = vel.clamp(0.0, 1.0) as f64;
        v.damper = 1.0;
        v.energy = 1.0;
        v.configure(&self.modes, &p, sr);
        v.strike = None;
        v.burst_n = 0;
        v.burst_len = 0;
        match p.excite {
            0 => {
                let hard = (p.hard as f64 * (0.6 + 0.4 * v.vel)).clamp(0.0, 1.0);
                v.strike = Some(strike_shape(sr, hard));
            }
            1 => {
                v.burst_len = ((p.burst as f64) * sr).round().max(1.0) as usize;
                let fc = (500.0 + 15000.0 * p.hard as f64).min(0.45 * sr);
                v.burst_c = (-2.0 * PI * fc / sr).exp();
                v.burst_z = 0.0;
                v.diffuse = p.diffuse.clamp(0.0, 1.0) as f64;
                if v.diffuse > 0.0 {
                    let pole = |hz: f64| 1.0 - (-2.0 * PI * hz.min(0.45 * sr) / sr).exp();
                    v.contact_hp = pole(0.19 * fc);
                    v.contact_lp = pole(0.55 * fc);
                    v.contact_z = [0.0; 4];
                }
                if p.seed > 0 {
                    v.rng = Rng::new(crate::rng::seed(p.seed));
                }
            }
            2 => {
                if p.seed > 0 {
                    v.rng = Rng::new(crate::rng::seed(p.seed));
                }
            }
            _ => {}
        }
    }

    pub fn note_off(&mut self, key: u8) {
        let (sr, p) = (self.sr, self.knobs());
        let mute = p.mute.clamp(0.0, 1.0) as f64;
        for i in 0..self.voices.len() {
            if !(self.voices[i].held && self.voices[i].key == key) {
                continue;
            }
            let v = &mut self.voices[i];
            v.held = false;
            if mute > 0.0 {
                v.damper = 1.0 - 0.99 * mute;
                v.configure(&self.modes, &p, sr);
            }
        }
    }

    /// Every key up, and a hand on what rings, whatever `modal_mute` says.
    pub fn stop(&mut self) {
        let (sr, p) = (self.sr, self.knobs());
        // (once: every mode is worked out again for it)
        for v in self.voices.iter_mut().filter(|v| v.active && v.damper != 0.01) {
            v.held = false;
            v.damper = 0.01;
            v.configure(&self.modes, &p, sr);
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        let sr = self.sr;
        for v in self.voices.iter_mut().filter(|v| v.held && v.key == key) {
            v.base_hz = v.hz;
            v.bend = Bend {
                oct: semitones as f64 / 12.0,
                x: 0.0,
                inc: 1.0 / (seconds.max(1e-3) as f64 * sr),
                power: power as f64,
            };
        }
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.gate_steps = gate.steps(self.sr);
    }

    /// A knob moved. With nothing sounding the banks just take it; while
    /// they sound, the mode count applies now (leaving modes die away) and
    /// decay, damp, stretch and bright glide there in render_raw.
    pub fn changed(&mut self) {
        if self.active_voices() == 0 {
            self.cur = self.p;
            return;
        }
        let (sr, p) = (self.sr, self.knobs());
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.configure(&self.modes, &p, sr);
        }
    }

    /// One step of the knob glide, every 32 samples: ~10 ms to settle
    /// (the decay in ratio, the rest linearly), then every bank retuned.
    fn glide(&mut self) {
        let k = 1.0 - (-32.0 / (0.01 * self.sr as f32)).exp();
        let (c, p) = (&mut self.cur, &self.p);
        let lin = |c: &mut f32, t: f32, eps: f32| {
            *c += (t - *c) * k;
            if (t - *c).abs() < eps {
                *c = t;
            }
        };
        lin(&mut c.damp, p.damp, 1e-4);
        lin(&mut c.stretch, p.stretch, 1e-6);
        lin(&mut c.bright, p.bright, 1e-4);
        let ratio = (p.decay / c.decay).ln();
        c.decay *= (ratio * k).exp();
        if (p.decay / c.decay).ln().abs() < 1e-4 {
            c.decay = p.decay;
        }
        let (sr, knobs) = (self.sr, self.knobs());
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.configure(&self.modes, &knobs, sr);
        }
    }

    /// One sample in the reference's own units (before the bus scale).
    pub fn render_raw(&mut self, input: f64) -> (f64, f64) {
        let c = &self.cur;
        let p = &self.p;
        if c.decay != p.decay || c.damp != p.damp || c.stretch != p.stretch || c.bright != p.bright {
            self.tick = self.tick.wrapping_add(1);
            if self.tick % 32 == 0 {
                self.glide();
            }
        }
        let (mut l, mut r) = (0.0, 0.0);
        let (sr, steps, knobs) = (self.sr, self.gate_steps, self.knobs());
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let (vl, vr) = v.render(&self.modes, &knobs, sr, steps, input);
            l += vl;
            r += vr;
        }
        (l, r)
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

// ---------------------------------------------------------------------------
// The instrument a track owns
// ---------------------------------------------------------------------------

/// The ceiling an instrument's output bends toward, in volts: 16 x a
/// note's level (24 dB over it), reached only by a long-ringing body
/// driven hard through excite=. Below 70% of it the output is untouched;
/// above, a tanh knee holds it under the ceiling. What isn't a number is
/// silence: the filters behind it would keep it to the end of the song.
const GUARD_V: f32 = 16.0 * PROGRAM_V;

fn guard(v: f32) -> f32 {
    const KNEE: f32 = 0.7 * GUARD_V;
    let a = v.abs();
    if a <= KNEE {
        v
    } else if a.is_nan() {
        0.0
    } else {
        v.signum() * (KNEE + (GUARD_V - KNEE) * ((a - KNEE) / (GUARD_V - KNEE)).tanh())
    }
}

pub enum Body {
    String(StringInstrument),
    Modal(ModalInstrument),
    Additive(crate::additive::AdditiveInstrument),
    Growl(Box<crate::growl::GrowlInstrument>),
    Guitar(Box<crate::guitar::GuitarInstrument>),
    Violin(Box<crate::strings::violin::ViolinInstrument>),
    Piano(Box<crate::piano::PianoInstrument>),
    Section(Box<crate::strings::section::Section>),
    Plate(Box<crate::plate::PlateInstrument>),
    Synth(Box<crate::synth::SynthInstrument>),
}

pub struct Instrument {
    pub body: Body,
    /// the channel whose audio excites the body, and how hard
    pub excite: Option<u16>,
    pub excite_gain: f32,
}

impl Instrument {
    pub fn new(spec: &InstrumentSpec, sr: f32) -> Self {
        let body = match &spec.kind {
            InstrumentKind::String => Body::String(StringInstrument::new(sr)),
            InstrumentKind::Modal(set) => Body::Modal(ModalInstrument::new(sr, set.clone())),
            InstrumentKind::Additive(set) => {
                Body::Additive(crate::additive::AdditiveInstrument::new(sr, set.clone()))
            }
            InstrumentKind::Growl(spec) => {
                Body::Growl(Box::new(crate::growl::GrowlInstrument::new(sr, spec.clone())))
            }
            InstrumentKind::Guitar(spec) => {
                Body::Guitar(Box::new(crate::guitar::GuitarInstrument::new(spec, sr)))
            }
            InstrumentKind::Violin(spec) => {
                Body::Violin(Box::new(crate::strings::violin::ViolinInstrument::new(spec, sr)))
            }
            InstrumentKind::Piano(spec) => {
                Body::Piano(Box::new(crate::piano::PianoInstrument::new(spec, sr)))
            }
            InstrumentKind::Section(spec) => {
                Body::Section(Box::new(crate::strings::section::Section::new(spec, sr)))
            }
            InstrumentKind::Plate(spec) => Body::Plate(Box::new(crate::plate::PlateInstrument::new(spec, sr))),
            InstrumentKind::Synth(s) => Body::Synth(Box::new(crate::synth::SynthInstrument::new(s.clone(), sr))),
        };
        let mut inst = Instrument {
            body,
            excite: spec.excite,
            excite_gain: 1.0,
        };
        // an excited body listens only, unless the track asks for strikes too
        if spec.excite.is_some() {
            match &mut inst.body {
                Body::String(s) => s.p.excite = 3,
                Body::Modal(m) => m.p.excite = 3,
                Body::Plate(p) => p.p.excite = 2,
                Body::Additive(_) | Body::Growl(_) | Body::Guitar(_) | Body::Violin(_) | Body::Piano(_) | Body::Section(_) | Body::Synth(_) => {}
            }
        }
        inst
    }

    pub fn note_on(&mut self, key: u8, cents: f32, vel: f32) {
        let hz = note_hz(key, cents);
        match &mut self.body {
            Body::String(s) => s.note_on(key, hz, vel),
            Body::Modal(m) => m.note_on(key, hz, vel),
            Body::Additive(a) => a.note_on(key, hz, vel),
            Body::Growl(g) => g.note_on(key, hz, vel),
            Body::Guitar(g) => g.note_on(key, hz, vel),
            Body::Violin(v) => v.note_on(key, hz, vel),
            Body::Piano(p) => p.note_on(key, cents, vel),
            Body::Section(v) => v.note_on(key, vel),
            Body::Plate(p) => p.note_on(key, hz, vel),
            Body::Synth(s) => s.note_on(key, hz, vel),
        }
    }

    pub fn note_off(&mut self, key: u8) {
        match &mut self.body {
            Body::String(s) => s.note_off(key),
            Body::Modal(m) => m.note_off(key),
            Body::Additive(a) => a.note_off(key),
            Body::Growl(g) => g.note_off(key),
            Body::Guitar(g) => g.note_off(key),
            Body::Violin(v) => v.note_off(key),
            Body::Piano(p) => p.note_off(key),
            Body::Section(v) => v.note_off(key),
            Body::Plate(p) => p.note_off(key),
            Body::Synth(s) => s.note_off(key),
        }
    }

    /// A panic: every key up, and nothing rings on.
    pub fn stop(&mut self) {
        match &mut self.body {
            Body::String(s) => s.stop(),
            Body::Modal(m) => m.stop(),
            Body::Additive(a) => a.stop(),
            Body::Growl(g) => g.stop(),
            Body::Guitar(g) => g.stop(),
            Body::Violin(v) => v.stop(),
            Body::Piano(p) => p.stop(),
            Body::Section(v) => v.stop(),
            Body::Plate(p) => p.stop(),
            Body::Synth(s) => s.stop(),
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        match &mut self.body {
            Body::String(s) => s.bend(key, semitones, seconds, power),
            Body::Modal(m) => m.bend(key, semitones, seconds, power),
            Body::Additive(a) => a.bend(key, semitones, seconds, power),
            Body::Growl(g) => g.bend(key, semitones, seconds, power),
            Body::Guitar(g) => g.bend_key(key, semitones, seconds),
            Body::Violin(v) => v.bend_key(key, semitones, seconds),
            Body::Piano(p) => p.bend_key(key, semitones, seconds),
            Body::Section(_) => {}
            Body::Plate(p) => p.bend(key, semitones, seconds, power),
            Body::Synth(s) => s.bend(key, semitones, seconds, power),
        }
    }

    /// The track's attack and release (bow, noise bow, excite gate).
    pub fn set_gate(&mut self, gate: Gate) {
        match &mut self.body {
            Body::String(s) => s.set_gate(gate),
            Body::Modal(m) => m.set_gate(gate),
            Body::Additive(a) => a.set_gate(gate),
            Body::Growl(g) => g.set_gate(gate),
            Body::Plate(p) => p.set_gate(gate),
            Body::Synth(s) => s.set_gate(gate),
            Body::Guitar(_) | Body::Violin(_) | Body::Piano(_) | Body::Section(_) => {}
        }
    }

    /// The player's wheels: pitch, a ratio on every note (1 at rest), which
    /// the additive voice, the growl and a synth block follow, and mod, 0..1,
    /// which opens the growl's mouth.
    pub fn set_wheels(&mut self, pitch: f64, modulation: f64) {
        match &mut self.body {
            Body::Additive(a) => a.set_wheel(pitch),
            Body::Growl(g) => g.set_wheels(pitch, modulation),
            Body::Synth(s) => s.set_wheel(pitch),
            _ => {}
        }
    }

    /// Set one of this body's knobs. False when the knob belongs to the
    /// other body (or to no instrument at all).
    pub fn set_param(&mut self, param: Param, value: f32) -> bool {
        if value.is_nan() {
            return true;
        }
        let v = param.clamp(value);
        if param == Param::ExciteGain {
            self.excite_gain = v;
            return true;
        }
        match &mut self.body {
            Body::String(s) => {
                let p = &mut s.p;
                match param {
                    Param::StrExcite => p.excite = v.round() as u8,
                    Param::StrDecay => p.decay = v,
                    Param::StrDamp => p.damp = v,
                    Param::StrStiff => p.stiff = v,
                    Param::StrPos => p.pos = v,
                    Param::StrHard => p.hard = v,
                    Param::StrPressure => p.pressure = v,
                    Param::StrMute => p.mute = v,
                    _ => return false,
                }
                if matches!(param, Param::StrDecay | Param::StrDamp) {
                    s.changed();
                }
                true
            }
            Body::Modal(m) => {
                let p = &mut m.p;
                match param {
                    Param::ModalExcite => p.excite = v.round() as u8,
                    Param::ModalDecay => p.decay = v,
                    Param::ModalDamp => p.damp = v,
                    Param::ModalStretch => p.stretch = v,
                    Param::ModalBright => p.bright = v,
                    Param::ModalSpread => p.spread = v,
                    Param::ModalModes => p.modes = v.round() as usize,
                    Param::ModalHard => p.hard = v,
                    Param::ModalBurst => p.burst = v,
                    Param::ModalDiffuse => p.diffuse = v,
                    Param::ModalMute => p.mute = v,
                    Param::ModalSeed => p.seed = v.round().max(0.0) as u32,
                    _ => return false,
                }
                if !matches!(
                    param,
                    Param::ModalExcite
                        | Param::ModalHard
                        | Param::ModalBurst
                        | Param::ModalMute
                        | Param::ModalSeed
                        | Param::ModalDiffuse
                ) {
                    m.changed();
                }
                true
            }
            Body::Additive(a) => a.set_param(param, v),
            Body::Growl(g) => g.set_param(param, v),
            Body::Guitar(g) => g.set_param(param, v),
            Body::Violin(vln) => vln.set_param(param, v),
            Body::Piano(p) => p.set_param(param, v),
            Body::Section(s) => s.set_param(param, v),
            Body::Plate(p) => p.set_param(param, v),
            Body::Synth(s) => matches!(param, Param::Knob(i) if s.set_knob(i as usize, v)),
        }
    }

    /// One stereo sample in volts. `input` is the excite track's raw
    /// output (volts, mono).
    pub fn render(&mut self, input: f32) -> (f32, f32) {
        let x = input / PROGRAM_V * self.excite_gain;
        let (l, r) = match &mut self.body {
            Body::String(s) => {
                let o = s.render(x * STRING_EXCITE);
                (o, o)
            }
            Body::Modal(m) => {
                let (l, r) = m.render_raw((x * MODAL_EXCITE) as f64);
                (l as f32 * MODAL_V, r as f32 * MODAL_V)
            }
            Body::Additive(a) => a.render(),
            Body::Growl(g) => g.render(),
            Body::Guitar(g) => g.render(),
            Body::Violin(v) => v.render(),
            Body::Piano(p) => p.render(),
            Body::Section(v) => v.render(),
            Body::Plate(p) => p.render(x as f64),
            Body::Synth(s) => s.render(),
        };
        (guard(l), guard(r))
    }

    /// A guitar track's event (song.rs EventKind::Guitar).
    pub fn guitar_event(&mut self, ev: &crate::guitar::GtrEvent, ahead: f64, at: f64) {
        if let Body::Guitar(g) = &mut self.body {
            g.event_song(ev, ahead, at);
        }
    }

    /// A violin track's event (song.rs EventKind::Violin).
    pub fn violin_event(&mut self, ev: &crate::strings::violin::VlnEvent, ahead: f64, at: f64) {
        if let Body::Violin(v) = &mut self.body {
            v.event_song(ev, ahead, at);
        }
        if let Body::Section(v) = &mut self.body {
            v.event_song(ev, ahead, at);
        }
    }

    /// The song's beat at this sample, and how many beats a sample is: what
    /// a synth block's `b`, `s` and `beat` count, and a growl's mouth walks by.
    pub fn set_clock(&mut self, beat: f64, step: f64) {
        match &mut self.body {
            Body::Synth(s) => s.set_clock(beat, step),
            Body::Growl(g) => g.set_clock(step),
            _ => {}
        }
    }

    /// How long the next note is written, s (song.rs EventKind::Length).
    pub fn set_length(&mut self, seconds: f64) {
        match &mut self.body {
            Body::Synth(s) => s.set_length(seconds),
            Body::Growl(g) => g.set_length(seconds),
            _ => {}
        }
    }

    /// A plate track's modes as they ring now (plate/export.rs).
    pub fn plate(&self) -> Option<&crate::plate::PlateInstrument> {
        match &self.body {
            Body::Plate(p) => Some(p),
            _ => None,
        }
    }

    pub fn is_silent(&self) -> bool {
        match &self.body {
            Body::String(s) => s.active_voices() == 0,
            Body::Modal(m) => m.active_voices() == 0,
            Body::Additive(a) => a.active_voices() == 0,
            Body::Growl(g) => g.active_voices() == 0,
            Body::Guitar(g) => g.is_silent(),
            Body::Violin(v) => v.is_silent(),
            Body::Piano(p) => p.is_silent(),
            Body::Section(v) => v.is_silent(),
            Body::Plate(p) => p.is_silent(),
            Body::Synth(s) => s.active_voices() == 0,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    /// The frequency of the partial near `guess` (within 3%) between `t0`
    /// and `t1` seconds: the strongest component on a fine grid, refined
    /// by the phase advance of the heterodyned, Hann-windowed component
    /// (a window of 0.1 s or eight periods) over one window, then t0..t1.
    pub fn measure_hz(x: &[f32], sr: f32, guess: f64, t0: f64, t1: f64) -> f64 {
        // at least eight periods, so the neighbouring partials stay out
        let span = (8.0 / guess).max(0.1);
        let win = ((sr as f64) * span).round() as usize;
        let at = |hz: f64, t: f64| -> (f64, f64) {
            let start = (t * sr as f64) as usize;
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..win {
                let n = start + i;
                let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / win as f64).cos();
                let ph = -2.0 * PI * hz * n as f64 / sr as f64;
                re += x[n] as f64 * w * ph.cos();
                im += x[n] as f64 * w * ph.sin();
            }
            (im.atan2(re), (re * re + im * im).sqrt())
        };
        let mut best = (guess, 0.0);
        let steps = 120;
        for k in 0..=steps {
            let hz = guess * (0.97 + 0.06 * k as f64 / steps as f64);
            let m = at(hz, t0).1;
            if m > best.1 {
                best = (hz, m);
            }
        }
        let refine = |hz: f64, ta: f64, tb: f64| -> f64 {
            let mut d = at(hz, tb).0 - at(hz, ta).0;
            d -= (d / (2.0 * PI)).round() * 2.0 * PI;
            hz + d / (2.0 * PI * (tb - ta))
        };
        let near = refine(best.0, t0, t0 + span);
        refine(near, t0, t1)
    }

    /// The magnitude of the component at `hz` in a 0.1 s Hann window at `t`.
    pub fn level_at(x: &[f32], sr: f32, hz: f64, t: f64) -> f64 {
        let win = ((sr as f64) * 0.1).round() as usize;
        let start = (t * sr as f64) as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for i in 0..win {
            let n = start + i;
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / win as f64).cos();
            let ph = -2.0 * PI * hz * n as f64 / sr as f64;
            re += x[n] as f64 * w * ph.cos();
            im += x[n] as f64 * w * ph.sin();
        }
        (re * re + im * im).sqrt() / win as f64
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    fn string_with(p: StringParams) -> StringInstrument {
        let mut s = StringInstrument::new(SR);
        s.p = p;
        s
    }

    fn play_string(s: &mut StringInstrument, hz: f64, seconds: f64, held: f64) -> Vec<f32> {
        s.note_on(60, hz, 1.0);
        let n = (seconds * SR as f64) as usize;
        let off = (held * SR as f64) as usize;
        (0..n)
            .map(|i| {
                if i == off {
                    s.note_off(60);
                }
                s.render(0.0)
            })
            .collect()
    }

    /// The loop's phase delay is solved for the note: a plucked string
    /// sounds its fundamental within a twentieth of a cent, low to high,
    /// stiff or not (B moves the overtones, never the note).
    #[test]
    fn string_pitch_matches_the_loop_length() {
        for &hz in &[41.2, 110.0, 261.63, 440.0, 1046.5, 2093.0] {
            for &stiff in &[0.0, 0.0004] {
                let mut s = string_with(StringParams {
                    decay: 6.0,
                    stiff,
                    ..Default::default()
                });
                let x = play_string(&mut s, hz, 1.2, 1.2);
                let got = measure_hz(&x, SR, hz, 0.4, 0.9);
                assert!(
                    cents(got, hz).abs() < 0.05,
                    "{hz} Hz (B={stiff}) sounded at {got} ({:.3} cents)",
                    cents(got, hz)
                );
            }
        }
    }

    /// The fundamental falls 60 dB in `str_decay` seconds, and with damping
    /// the eighth partial falls as T60 / (1 + damp * 7) says.
    #[test]
    fn string_decay_matches_the_damping() {
        let hz = 110.0;
        for &(t60, damp) in &[(1.5f32, 0.0f32), (3.0, 0.0), (3.0, 1.0)] {
            let mut s = string_with(StringParams {
                decay: t60,
                damp,
                pos: 0.137,
                ..Default::default()
            });
            let x = play_string(&mut s, hz, 2.5, 2.5);
            for (k, want_t60) in [(1.0, t60 as f64), (8.0, t60 as f64 / (1.0 + damp as f64 * 7.0))] {
                // a span the partial falls about 40 dB over, above the floor
                let (a, b) = (0.3, 0.3 + (0.7 * want_t60).min(1.0));
                let la = level_at(&x, SR, hz * k, a);
                let lb = level_at(&x, SR, hz * k, b);
                let db = 20.0 * (lb / la).log10();
                let want = -60.0 * (b - a) / want_t60;
                assert!(
                    (db - want).abs() < 0.04 * want.abs() + 0.3,
                    "t60 {t60} damp {damp} partial {k}: fell {db:.2} dB in {:.2} s, want {want:.2}",
                    b - a
                );
            }
        }
    }

    /// A stiff string's overtones stretch as k f0 sqrt(1 + B k^2): a piano
    /// bass string, a guitar's low string and a mid piano string, through
    /// the sixteenth partial.
    #[test]
    fn stiff_string_overtones_stretch() {
        for &(hz, b) in &[(41.2, 0.0004f64), (110.0, 0.0006), (440.0, 0.0002)] {
            let mut s = string_with(StringParams {
                decay: 8.0,
                damp: 0.2,
                stiff: b as f32,
                pos: 0.11,
                ..Default::default()
            });
            let x = play_string(&mut s, hz, 1.5, 1.5);
            let f0 = hz / (1.0 + b).sqrt();
            for k in [2.0, 3.0, 5.0, 8.0, 12.0, 16.0] {
                let want = f0 * k * (1.0 + b * k * k).sqrt();
                let got = measure_hz(&x, SR, want, 0.3, 0.8);
                assert!(
                    cents(got, want).abs() < 2.0,
                    "{hz} Hz B {b} partial {k}: {got:.3} Hz vs {want:.3} ({:.2} cents; \
                     harmonic would be {:.1} cents off)",
                    cents(got, want),
                    cents(k * hz, want)
                );
            }
        }
    }

    /// Plucked a quarter of the way along, every fourth harmonic has a node
    /// at the plucking point and stays out.
    #[test]
    fn the_pluck_point_notches_its_harmonics() {
        let hz = 110.0;
        let mut s = string_with(StringParams {
            decay: 4.0,
            damp: 0.0,
            pos: 0.25,
            hard: 1.0,
            ..Default::default()
        });
        let x = play_string(&mut s, hz, 1.0, 1.0);
        let l = |k: f64| level_at(&x, SR, hz * k, 0.2);
        for k in [4.0, 8.0] {
            let notch = l(k);
            let around = 0.5 * (l(k - 1.0) + l(k + 1.0));
            assert!(
                20.0 * (around / notch).log10() > 15.0,
                "harmonic {k} should sit in the pluck point's notch: {notch} vs {around}"
            );
        }
    }

    /// A struck string is a note and not a thud, soft hammer or hard, high
    /// up as in the middle: its fundamental keeps its level, and what a
    /// running mean one period long leaves of it (the note cancels, the push
    /// of the hammer doesn't) stays under the note.
    #[test]
    fn a_struck_string_rings_louder_than_it_thuds() {
        for hard in [0.0, 0.5] {
            let mut middle = 0.0;
            for hz in [261.63, 523.25, 880.0, 1046.5, 1568.0, 2093.0] {
                let mut s = string_with(StringParams { excite: 1, hard, ..Default::default() });
                let x = play_string(&mut s, hz, 0.2, 0.2);
                let note = 20.0 * level_at(&x, SR, hz, 0.05).log10();
                if middle == 0.0 {
                    middle = note;
                }
                assert!((note - middle).abs() < 5.0, "hardness {hard}, {hz} Hz: {:.1} dB from C4", note - middle);
                let period = (SR as f64 / hz).round() as usize;
                let push = x[..(0.08 * SR) as usize].windows(period).map(|w| w.iter().sum::<f32>().abs()).fold(0.0, f32::max)
                    / period as f32;
                let ring = &x[(0.05 * SR) as usize..(0.15 * SR) as usize];
                let ring = (ring.iter().map(|v| v * v).sum::<f32>() / ring.len() as f32).sqrt();
                let thud = 20.0 * (push / ring).log10();
                assert!(thud < -4.0, "hardness {hard}, {hz} Hz: a thud of {thud:.1} dB against the note");
            }
        }
    }

    /// The hammer's hardness is heard high up too: more second partial.
    #[test]
    fn a_harder_hammer_is_brighter_on_high_notes_too() {
        for hz in [880.0, 1046.5, 1318.5] {
            let second = |hard: f32| {
                let mut s = string_with(StringParams { excite: 1, hard, ..Default::default() });
                let x = play_string(&mut s, hz, 0.2, 0.2);
                20.0 * (level_at(&x, SR, 2.0 * hz, 0.05) / level_at(&x, SR, hz, 0.05)).log10()
            };
            let (soft, hard) = (second(0.0), second(0.8));
            assert!(hard > soft + 4.0, "{hz} Hz: second partial {soft:.1} dB soft, {hard:.1} dB hard");
        }
    }

    /// A bowed string sustains at its pitch for as long as the bow moves,
    /// then rings down when it lifts.
    #[test]
    fn a_bowed_string_sustains_at_pitch() {
        let hz = 196.0;
        let mut s = string_with(StringParams {
            excite: 2,
            decay: 3.0,
            ..Default::default()
        });
        s.set_gate(Gate {
            attack: 0.05,
            release: 0.05,
        });
        let x = play_string(&mut s, hz, 2.5, 1.6);
        let got = measure_hz(&x, SR, hz, 0.8, 1.3);
        assert!(cents(got, hz).abs() < 5.0, "bowed at {got} Hz");
        let rms = |a: f64, b: f64| {
            let s = &x[(a * SR as f64) as usize..(b * SR as f64) as usize];
            (s.iter().map(|v| (v * v) as f64).sum::<f64>() / s.len() as f64).sqrt()
        };
        let (early, late) = (rms(0.6, 0.9), rms(1.2, 1.5));
        assert!(early > 1e-3, "the bow speaks: {early}");
        assert!(
            (20.0 * (late / early).log10()).abs() < 3.0,
            "sustained under the bow: {early} then {late}"
        );
        assert!(rms(2.2, 2.5) < 0.5 * late, "rings down after the bow lifts");
    }

    /// A bend slides the nut end: the string lands on the target pitch.
    #[test]
    fn a_bent_string_lands_on_its_target() {
        let hz = 110.0;
        let mut s = string_with(StringParams {
            decay: 8.0,
            ..Default::default()
        });
        s.note_on(60, hz, 1.0);
        let mut x = Vec::new();
        for i in 0..(1.6 * SR) as usize {
            if i == (0.1 * SR) as usize {
                s.bend(60, 7.0, 0.3, 1.0);
            }
            x.push(s.render(0.0));
        }
        let want = hz * (7.0f64 / 12.0).exp2();
        let got = measure_hz(&x, SR, want, 0.8, 1.4);
        assert!(cents(got, want).abs() < 0.2, "bent to {got}, want {want}");
    }

    /// A float32 (n, 2) array from one of Hypha's reference renders
    /// (tests/data/spec, written by the spec scripts beside them).
    pub fn read_npy(bytes: &[u8]) -> Vec<[f32; 2]> {
        assert_eq!(&bytes[..6], b"\x93NUMPY");
        let header_len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        let header = std::str::from_utf8(&bytes[10..10 + header_len]).unwrap();
        assert!(header.contains("'<f4'") && header.contains("False"), "{header}");
        bytes[10 + header_len..]
            .chunks_exact(8)
            .map(|c| {
                [
                    f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                    f32::from_le_bytes([c[4], c[5], c[6], c[7]]),
                ]
            })
            .collect()
    }

    /// The modal bank against the reference (specs/modal.py): the first
    /// 4096 samples of every struck case, sample for sample. (wire_bow is
    /// driven by numpy's Gaussian noise, which no port reproduces; it is
    /// the same bank as these, fed differently.)
    #[test]
    fn modal_bank_matches_the_reference_renders() {
        let cases: [(&str, &[u8], &str, f32, f32, f32, f32, f64); 5] = [
            ("bar_strike", include_bytes!("../tests/data/spec/modal_bar_strike.npy"), "bar", 0.5, 0.0, 0.0, 0.0, 220.0),
            ("glass_strike", include_bytes!("../tests/data/spec/modal_glass_strike.npy"), "glass", 0.5, 0.0, 0.0, 0.0, 660.0),
            ("bell_strike", include_bytes!("../tests/data/spec/modal_bell_strike.npy"), "bell", 0.5, 0.0, 0.3, 0.6, 330.0),
            ("plate_strike", include_bytes!("../tests/data/spec/modal_plate_strike.npy"), "plate", 1.0, 0.0, 0.0, 0.0, 180.0),
            ("bar_stretch", include_bytes!("../tests/data/spec/modal_bar_stretch.npy"), "bar", 0.5, 0.15, 0.0, 0.0, 220.0),
        ];
        for (name, bytes, preset, damp, stretch, bright, spread, f0) in cases {
            let want = read_npy(bytes);
            assert_eq!(want.len(), 4096, "{name}");
            let mut m = ModalInstrument::new(48000.0, ModeSet::preset(preset).unwrap());
            m.p.damp = damp;
            m.p.stretch = stretch;
            m.p.bright = bright;
            m.p.spread = spread;
            m.note_on(69, f0, 1.0);
            let peak = want.iter().fold(0f32, |p, s| p.max(s[0].abs()).max(s[1].abs())) as f64;
            let mut worst = 0f64;
            for (i, w) in want.iter().enumerate() {
                let (l, r) = m.render_raw(0.0);
                worst = worst.max((l - w[0] as f64).abs()).max((r - w[1] as f64).abs());
                assert!(worst < 1e-5 * peak, "{name}: sample {i} off by {worst:e} (peak {peak:e})");
            }
        }
    }

    /// The modal bank rings at its preset's ratios, each mode with the
    /// reference's T60.
    #[test]
    fn modal_peaks_sit_at_the_ratios_and_decay_as_specified() {
        let f0 = 220.0;
        let set = ModeSet::preset("bar").unwrap();
        let mut m = ModalInstrument::new(SR, set.clone());
        m.note_on(57, f0, 1.0);
        let x: Vec<f32> = (0..(2.0 * SR) as usize).map(|_| m.render_raw(0.0).0 as f32).collect();
        let p = ModalParams::default();
        for (i, &r) in set.ratios.iter().enumerate().take(5) {
            let hz = f0 * r;
            let got = measure_hz(&x, SR, hz, 0.2, 0.4);
            assert!(cents(got, hz).abs() < 0.1, "mode {i} at {got}, want {hz}");
            let t60 = p.decay as f64 * set.t60[i] / (1.0 + p.damp as f64 * (r - 1.0));
            let (a, b) = (0.2, 0.2 + 0.25 * t60.min(4.0));
            let db = 20.0 * (level_at(&x, SR, hz, b) / level_at(&x, SR, hz, a)).log10();
            let want = -60.0 * (b - a) / t60;
            assert!((db - want).abs() < 0.03 * want.abs() + 0.3, "mode {i}: {db:.2} dB vs {want:.2}");
            // and nothing in between
            let between = f0 * 0.5 * (r + set.ratios.get(i + 1).copied().unwrap_or(r * 1.3));
            assert!(level_at(&x, SR, between, 0.2) < 0.05 * level_at(&x, SR, hz, 0.2));
        }
    }

    /// The excite input: a sine at a mode's frequency rings the bank far
    /// harder than one between modes.
    #[test]
    fn an_excite_input_rings_the_modes_it_matches() {
        let f0 = 220.0;
        let set = ModeSet::preset("glass").unwrap();
        let drive = |hz: f64| {
            let mut m = ModalInstrument::new(SR, set.clone());
            m.p.excite = 3;
            m.note_on(57, f0, 1.0);
            let mut peak = 0.0f64;
            for i in 0..(1.0 * SR) as usize {
                let x = (2.0 * PI * hz * i as f64 / SR as f64).sin() * 0.1;
                let (l, _) = m.render_raw(x);
                peak = peak.max(l.abs());
            }
            peak
        };
        let on = drive(f0 * 2.32);
        let off = drive(f0 * 3.3);
        assert!(on > 20.0 * off, "on-mode {on} vs off-mode {off}");
    }

    fn spec(kind: InstrumentKind) -> InstrumentSpec {
        InstrumentSpec { kind, excite: None }
    }

    fn instrument(kind: &InstrumentKind, knobs: &[(Param, f32)]) -> Instrument {
        let mut inst = Instrument::new(&spec(kind.clone()), SR);
        for &(p, v) in knobs {
            assert!(inst.set_param(p, v), "{p:?}");
        }
        inst
    }

    /// The largest jump a knob move puts on the output in the 32 samples
    /// after it, against the output's own peak: two identical
    /// instruments, one of them turned.
    fn jump(kind: &InstrumentKind, knobs: &[(Param, f32)], turn: (Param, f32), key: u8) -> f64 {
        let mut a = instrument(kind, knobs);
        let mut b = instrument(kind, knobs);
        for i in [&mut a, &mut b] {
            i.set_gate(Gate { attack: 0.05, release: 0.3 });
            i.note_on(key, 0.0, 0.9);
        }
        let mut peak = 0.0f64;
        for _ in 0..24000 {
            let (l, r) = a.render(0.0);
            b.render(0.0);
            peak = peak.max(l.abs().max(r.abs()) as f64);
        }
        b.set_param(turn.0, turn.1);
        let mut worst = 0.0f64;
        for _ in 0..32 {
            let (la, ra) = a.render(0.0);
            let (lb, rb) = b.render(0.0);
            worst = worst.max(((la - lb).abs().max((ra - rb).abs())) as f64);
        }
        worst / peak
    }

    /// Any knob, turned all the way in one step mid-note, moves the
    /// output smoothly: within 32 samples it has moved less than 6% of
    /// the note's peak (a cut-off mode or a stepped pan gain moved it
    /// by the mode's whole amplitude at once).
    #[test]
    fn knob_jumps_do_not_click() {
        let bell = InstrumentKind::Modal(ModeSet::preset("bell").unwrap());
        let wire = InstrumentKind::Modal(ModeSet::preset("string").unwrap());
        let bowed = [(Param::ModalExcite, 2.0), (Param::ModalSpread, 0.0)];
        let string = InstrumentKind::String;
        let bow = [(Param::StrExcite, 2.0), (Param::StrDecay, 8.0)];
        let add = InstrumentKind::Additive(crate::additive::PartialSet::harmonic());
        let growl = InstrumentKind::Growl(crate::growl::GrowlSpec::parse("a").unwrap());
        let cases: Vec<(&str, &InstrumentKind, &[(Param, f32)], (Param, f32), u8)> = vec![
            ("bell spread", &bell, &bowed, (Param::ModalSpread, 1.0), 60),
            ("bell modes", &bell, &bowed, (Param::ModalModes, 2.0), 60),
            ("bell stretch", &bell, &bowed, (Param::ModalStretch, 0.4), 60),
            ("bell bright", &bell, &bowed, (Param::ModalBright, -1.0), 60),
            ("bell decay", &bell, &bowed, (Param::ModalDecay, 0.01), 60),
            ("bell damp", &bell, &bowed, (Param::ModalDamp, 4.0), 60),
            ("wire modes", &wire, &bowed, (Param::ModalModes, 1.0), 33),
            ("wire stretch past nyquist", &wire, &bowed, (Param::ModalStretch, 0.5), 33),
            ("string decay", &string, &bow, (Param::StrDecay, 0.05), 45),
            ("string damp", &string, &bow, (Param::StrDamp, 4.0), 45),
            ("string pressure", &string, &bow, (Param::StrPressure, 1.0), 45),
            ("additive partials", &add, &[], (Param::AddPartials, 512.0), 45),
            ("additive tilt", &add, &[], (Param::AddTilt, -2.0), 45),
            ("additive comb", &add, &[], (Param::AddCombDepth, 1.0), 45),
            ("additive width", &add, &[], (Param::AddWidth, 1.0), 45),
            ("additive stretch", &add, &[], (Param::AddStretch, 0.05), 45),
            ("growl shut", &growl, &[], (Param::GrlOpen, 0.0), 45),
            ("growl rough", &growl, &[], (Param::GrlRough, 1.0), 45),
            ("growl folds", &growl, &[], (Param::GrlFold, 200.0), 45),
            ("growl size", &growl, &[], (Param::GrlSize, 60.0), 45),
            ("growl breath", &growl, &[], (Param::GrlBreath, 1.0), 45),
        ];
        for (name, kind, knobs, turn, key) in cases {
            let j = jump(kind, knobs, turn, key);
            println!("{name}: {j:.4}");
            assert!(j < 0.06, "{name}: the output jumped {j:.3} of its peak");
        }
    }

    /// What isn't a number ends at the guard, what is far too loud is held
    /// under the ceiling, and everything else passes as it is, to the bit.
    #[test]
    fn the_guard_lets_only_numbers_through() {
        assert_eq!(guard(f32::NAN), 0.0);
        for v in [f32::INFINITY, 1e38, 2.0 * GUARD_V] {
            assert!(guard(v) < 1.001 * GUARD_V && guard(-v) > -1.001 * GUARD_V, "{v}");
        }
        for v in [0.0f32, -0.0, 1e-42, -30.0, 0.69 * GUARD_V] {
            assert_eq!(guard(v).to_bits(), v.to_bits());
        }
    }

    /// Every knob at either end of its range, on the lowest and the
    /// highest key: nothing blows up, nothing goes NaN.
    #[test]
    fn extreme_settings_stay_finite_and_bounded() {
        let kinds = [
            InstrumentKind::String,
            InstrumentKind::Modal(ModeSet::preset("cymbal").unwrap()),
            InstrumentKind::Modal(ModeSet::preset("bar").unwrap()),
            InstrumentKind::Additive(crate::additive::PartialSet::harmonic()),
            InstrumentKind::Growl(crate::growl::GrowlSpec::parse("roar").unwrap()),
        ];
        let params: Vec<Param> = crate::song::PARAM_DEFS
            .iter()
            .map(|d| d.param)
            .filter(|p| is_instrument_param(*p))
            .collect();
        for kind in &kinds {
            for end in [0, 1] {
                for excite in [0.0f32, 1.0, 2.0] {
                    let mut inst = Instrument::new(&spec(kind.clone()), SR);
                    for &p in &params {
                        let (lo, hi, _) = p.range();
                        inst.set_param(p, if end == 0 { lo } else { hi });
                    }
                    inst.set_param(Param::StrExcite, excite);
                    inst.set_param(Param::ModalExcite, excite);
                    inst.set_gate(Gate { attack: 0.0, release: 0.0 });
                    let mut peak = 0.0f32;
                    for (k, key) in [21u8, 108, 60].into_iter().enumerate() {
                        inst.note_on(key, 0.0, 1.0);
                        for i in 0..24000 {
                            // the excite input at full scale too
                            let x = if i % 97 < 48 { 10.0 } else { -10.0 };
                            let (l, r) = inst.render(x);
                            assert!(l.is_finite() && r.is_finite(), "{kind:?} end {end} key {key}");
                            peak = peak.max(l.abs().max(r.abs()));
                        }
                        if k == 1 {
                            inst.note_off(21);
                        }
                    }
                    assert!(peak <= GUARD_V, "{kind:?} end {end} excite {excite}: peak {peak} V");
                }
            }
        }
    }

    #[test]
    fn modal_diffuse_is_seeded_and_latched_only_on_noise_strikes() {
        let kind = InstrumentKind::Modal(ModeSet::preset("plate").unwrap());
        let hit = |excite, mix, seed, change| {
            let mut inst = Instrument::new(&spec(kind.clone()), SR);
            inst.set_param(Param::ModalExcite, excite);
            inst.set_param(Param::ModalBurst, 0.025);
            inst.set_param(Param::ModalSeed, seed);
            inst.set_param(Param::ModalDiffuse, mix);
            inst.note_on(60, 0.0, 0.8);
            (0..2400).map(|i| {
                if change && i == 80 {
                    inst.set_param(Param::ModalDiffuse, 0.0);
                }
                inst.render(0.0).0
            }).collect::<Vec<_>>()
        };
        let wet = hit(1.0, 1.0, 42.0, false);
        assert_eq!(wet, hit(1.0, 1.0, 42.0, true));
        assert_ne!(wet, hit(1.0, 1.0, 43.0, false));
        assert!(wet.iter().all(|v| v.is_finite()));
        assert!(wet[400..800].iter().any(|v| v.abs() > 0.01));
        assert!(wet[1201..].iter().all(|&v| v == 0.0));
        assert_eq!(hit(0.0, 0.0, 42.0, false), hit(0.0, 1.0, 42.0, false));
        let dry = hit(1.0, 0.0, 42.0, false);
        let half = hit(1.0, 0.5, 42.0, false);
        for ((a, b), c) in wet.iter().zip(dry).zip(half) {
            assert!((0.5 * (*a + b) - c).abs() < 1e-5);
        }
    }

    /// modal_seed=0 preserves free-running noise across hits; modal_seed>0
    /// resets the burst RNG on every attack independent of allocated voice.
    #[test]
    fn modal_seed_re_strikes_deterministically_across_voices() {
        let kind = InstrumentKind::Modal(ModeSet::preset("plate").unwrap());
        let render_hit = |inst: &mut Instrument, key: u8, n: usize| -> Vec<(f32, f32)> {
            inst.note_on(key, 0.0, 0.9);
            let out: Vec<(f32, f32)> = (0..n).map(|_| inst.render(0.0)).collect();
            inst.note_off(key);
            out
        };

        // Default seed=0: two sequential hits differ (free-running RNG).
        let mut free_a = Instrument::new(&spec(kind.clone()), SR);
        free_a.set_param(Param::ModalExcite, 1.0);
        free_a.set_param(Param::ModalBurst, 0.015);
        free_a.set_param(Param::ModalDecay, 0.05);
        let h1 = render_hit(&mut free_a, 60, 1024);
        for _ in 0..8000 { free_a.render(0.0); }
        let h2 = render_hit(&mut free_a, 60, 1024);
        let diff_free: f32 = h1.iter().zip(&h2).map(|(a, b)| (a.0 - b.0).abs()).fold(0.0, f32::max);
        assert!(diff_free > 1e-3, "default modal_seed=0 should vary hit-to-hit (diff={diff_free})");

        // Fixed seed=42: identical on sequential hits AND across different allocated voices.
        let mut det = Instrument::new(&spec(kind.clone()), SR);
        det.set_param(Param::ModalExcite, 1.0);
        det.set_param(Param::ModalBurst, 0.015);
        det.set_param(Param::ModalDecay, 0.05);
        det.set_param(Param::ModalSeed, 42.0);
        let d1 = render_hit(&mut det, 60, 1024);
        for _ in 0..24000 { det.render(0.0); }
        let d2 = render_hit(&mut det, 60, 1024);
        assert_eq!(d1, d2, "modal_seed=42 sequential hits must be bit-identical");

        // Allocate voice 1 instead of voice 0 by occupying voice 0 on a fresh instrument.
        let mut det_v1 = Instrument::new(&spec(kind.clone()), SR);
        det_v1.set_param(Param::ModalExcite, 1.0);
        det_v1.set_param(Param::ModalBurst, 0.015);
        det_v1.set_param(Param::ModalDecay, 0.05);
        det_v1.set_param(Param::ModalSeed, 42.0);
        det_v1.note_on(36, 0.0, 0.0); // occupies voice 0 with zero-velocity excitation
        let d_v1 = render_hit(&mut det_v1, 60, 1024);
        assert_eq!(d1, d_v1, "modal_seed=42 must be identical regardless of allocated voice");

        // Different seed produces a different waveform.
        let mut det43 = Instrument::new(&spec(kind), SR);
        det43.set_param(Param::ModalExcite, 1.0);
        det43.set_param(Param::ModalBurst, 0.015);
        det43.set_param(Param::ModalDecay, 0.05);
        det43.set_param(Param::ModalSeed, 43.0);
        let d43 = render_hit(&mut det43, 60, 1024);
        let diff_seed: f32 = d1.iter().zip(&d43).map(|(a, b)| (a.0 - b.0).abs()).fold(0.0, f32::max);
        assert!(diff_seed > 1e-3, "different modal_seed should produce different waveforms");
    }
}
