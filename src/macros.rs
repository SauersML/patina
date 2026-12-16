// Macros: one knob that moves the whole sound. A patch (or a song, with the
// track's name in front) says what it moves, from where to where:
//
//   macro growl=0.4 cutoff=200..6000@exp shaper=0..24 resonance=0.5..0.1
//
// The number is where the macro starts, 0 if there is none; a range holds the
// knob's places at 0 and at 1, and a curve word is a lane's (without one, the
// knob's own taper). `macro growl=0.4 wheel ...` puts it on the mod wheel as
// well, which takes it from where it is turned to 1, and which then no longer
// does vibrato.
//
// A macro doesn't take its knobs away. It moves them from where they stand,
// and they can still be turned, by hand or by a lane: what is heard is where
// a knob stands plus how far the macro has gone from its start, in the knob's
// own travel (octaves on a knob in Hz or seconds), held inside its range. That
// depends on where things stand and not on what was turned last, so a project
// that saves the knobs, the macros and these lines comes back as it was.
//
// `Wiring` is what the lines say: plain data that travels with a patch's
// values (`ParamValues`). `Gang` is a channel's macros at work: they glide to
// where they are turned, and their knobs follow, on the cards every sample, on
// the desk every sixteenth. Drums, strings and tapes get theirs at once: a note
// may come with it. A channel without macros has no `Gang`.

use crate::drums::DRUM_CHANNEL;
use crate::physical::INSTRUMENT_CHANNEL_BASE;
use crate::sampler::SAMPLER_CHANNEL_BASE;
use crate::song::{strip_comment, Curve, Param, ParseFinite, Shape};
use crate::voice_manager::ParamValues;

/// Macros in one patch: `macro1` to `macro8` in the parameter table.
pub const MACROS: usize = 8;
/// Knobs they can move, all together.
const WIRES: usize = 24;

/// How long a macro takes to follow the hand, s: no stairs from a controller's
/// 128 steps, and an eight-a-second wobble in a lane keeps its depth.
const GLIDE_S: f32 = 0.004;

/// Samples between two turns of a knob on the desk.
const DESK_EVERY: u32 = 16;

/// The table's rows for the macros, by slot.
pub static PARAMS: [Param; MACROS] = [
    Param::Macro1,
    Param::Macro2,
    Param::Macro3,
    Param::Macro4,
    Param::Macro5,
    Param::Macro6,
    Param::Macro7,
    Param::Macro8,
];

/// Whether a patch line is a macro and not `knob value`.
pub fn is_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("macro")
}

/// The name in a macro's line.
pub fn name_in(line: &str) -> &str {
    let head = line.split_whitespace().nth(1).unwrap_or("");
    head.split('=').next().unwrap_or("")
}

/// A list of fixed size: a patch is copied on the audio thread.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Few<T, const N: usize> {
    items: [T; N],
    len: usize,
}

/// Behind its end a list keeps what was taken out of it.
impl<T: Copy + PartialEq, const N: usize> PartialEq for Few<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl<T: Copy, const N: usize> Few<T, N> {
    const fn new(blank: T) -> Self {
        Self { items: [blank; N], len: 0 }
    }

    fn push(&mut self, item: T, what: &str) -> Result<(), String> {
        self.add(item).then_some(()).ok_or_else(|| format!("at most {N} {what}"))
    }

    /// False if the list is full.
    fn add(&mut self, item: T) -> bool {
        let Some(place) = self.items.get_mut(self.len) else { return false };
        *place = item;
        self.len += 1;
        true
    }
}

impl<T, const N: usize> std::ops::Deref for Few<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.items[..self.len]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Name([u8; 16]);

impl Name {
    fn new(text: &str) -> Result<Self, String> {
        let letters = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
        let starts_well = text.as_bytes().first().is_some_and(u8::is_ascii_lowercase);
        if text.len() > 16 || !starts_well || !text.bytes().all(letters) {
            return Err(format!("'{text}' can't be a name: small letters, digits and _, 16 at most"));
        }
        let mut name = [0; 16];
        name[..text.len()].copy_from_slice(text.as_bytes());
        Ok(Name(name))
    }

    pub fn as_str(&self) -> &str {
        let len = self.0.iter().position(|&b| b == 0).unwrap_or(16);
        std::str::from_utf8(&self.0[..len]).unwrap_or("")
    }

    /// As a host or the window writes it: `hi_mid` is "Hi mid".
    pub fn title(&self) -> String {
        let mut title = self.as_str().replace('_', " ");
        if let Some(first) = title.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        title
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Macro {
    name: Name,
    start: f32,
    /// The mod wheel turns it too.
    wheel: bool,
}

/// `cutoff 200..6000 exp`: one knob on one macro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    slot: u8,
    pub param: Param,
    /// The knob's places with the macro at 0 and at 1.
    pub from: f32,
    pub to: f32,
    /// As written; None is the knob's own taper.
    curve: Option<Shape>,
    /// A drum, a string or a tape reads this knob when it is struck, so the
    /// knob doesn't wait for the glide.
    struck: bool,
}

impl Wire {
    fn reach(&self) -> Reach {
        let log = is_log(self.param);
        let own = if log { Shape::Exp } else { Shape::Lin };
        let (from, to, shape) = (self.from, self.to, self.curve.unwrap_or(own));
        Reach { from, to, shape, log, limits: self.param.accepts() }
    }

    /// Where a macro at `at` has the knob.
    pub fn place(&self, at: f32) -> f32 {
        self.reach().place(at)
    }

    /// How far the knob goes when its macro goes from `start` to `at`.
    fn way(&self, start: f32, at: f32) -> f32 {
        let reach = self.reach();
        if at == start { 0.0 } else { reach.way(reach.place(start), reach.place(at)) }
    }

    /// Where the knob is, standing at `stands` and moved by `way`.
    fn moved(&self, stands: f32, way: f32) -> f32 {
        self.reach().moved(stands, way)
    }
}

/// A wire with what the parameter table says about its knob: a moving macro
/// needs that for each sample.
#[derive(Clone, Copy)]
struct Reach {
    from: f32,
    to: f32,
    shape: Shape,
    log: bool,
    limits: (f32, f32),
}

impl Reach {
    fn place(&self, at: f32) -> f32 {
        if at >= 1.0 {
            return self.to; // (to the last bit)
        }
        self.shape.interpolate(self.from, self.to, at)
    }

    /// From one place to another: octaves on a knob in Hz or seconds, else its
    /// own unit.
    fn way(&self, then: f32, now: f32) -> f32 {
        if self.log {
            (now / then).log2()
        } else {
            now - then
        }
    }

    fn moved(&self, stands: f32, way: f32) -> f32 {
        if way == 0.0 {
            return stands;
        }
        let moved = if self.log { stands * way.exp2() } else { stands + way };
        moved.clamp(self.limits.0, self.limits.1)
    }
}

fn is_log(param: Param) -> bool {
    param.range().2 == Curve::Log
}

/// Whether a patch's macro can move `param`: what a patch holds, and the fader,
/// the pan and the sends of the strip it plays through. The rest of a strip is
/// built when it is first used, and a plug-in is handed its patches on the
/// audio thread. A song's macros come before the song plays, and move that too.
/// (So with the compressor: the panel's is there, a track's is on its strip.)
pub(crate) fn in_a_patch(param: Param) -> bool {
    on_card(param)
        || (param.read(&ParamValues::default()).is_some() && !param.is_strip_comp_knob())
        || at_rest(param).is_some()
}

/// Where a knob rests that a patch's macro can move, though no patch names it,
/// Init neither: of the strip the panel plays through, and the pitch shift.
fn at_rest(param: Param) -> Option<f32> {
    use Param as P;
    match param {
        P::TrackGain => Some(1.0),
        P::TrackPan | P::ReverbSend | P::SpringSend | P::ChorusSend | P::EchoSend | P::PitchShift => Some(0.0),
        _ => None,
    }
}

/// Where `param` stands in `p`. (A saved patch doesn't hold the pitch shift, so
/// `read` doesn't know it.)
fn stands(param: Param, p: &ParamValues) -> Option<f32> {
    match param {
        Param::PitchShift => Some(p.pitch_shift),
        _ => param.read(p),
    }
}

/// Whether `param` belongs to the drums, the instruments or the tapes.
fn struck(param: Param) -> bool {
    let kinds = [DRUM_CHANNEL, SAMPLER_CHANNEL_BASE, INSTRUMENT_CHANNEL_BASE];
    !param.reaches_track(1) && kinds.iter().any(|&channel| param.reaches_track(channel))
}

/// The knobs each card has for itself: `Voice::turn` turns them.
pub(crate) fn on_card(param: Param) -> bool {
    use Param as P;
    matches!(
        param,
        P::Cutoff
            | P::Resonance
            | P::Drive
            | P::Saturation
            | P::HpfCutoff
            | P::PitchShift
            | P::Detune
            | P::Osc1Level
            | P::Osc2Level
            | P::Osc3Level
            | P::Osc2Pitch
            | P::Osc3Pitch
            | P::SubLevel
            | P::PulseWidth
            | P::OscFm
            | P::RingAmount
            | P::KeyTrack
            | P::Attack
            | P::Decay
            | P::Sustain
            | P::Release
            | P::FilterEnvAmount
            | P::FilterAttack
            | P::FilterDecay
            | P::FilterSustain
            | P::FilterRelease
            | P::VelAmp
            | P::VelFilter
            | P::VelEnv
            | P::PitchEnv
            | P::PitchEnvTime
            | P::ShaperDrive
            | P::Supersaw
            | P::SupersawDetune
            | P::SupersawMix
            | P::NoiseOsc
            | P::NoiseCutoff
            | P::NoiseRes
    )
}

/// Why a macro can't move `param`, if it can't.
fn fixed(param: Param) -> Option<&'static str> {
    use Param as P;
    Some(match param {
        _ if on_card(param) => return None,
        _ if param.macro_slot().is_some() => "is a macro itself",
        P::Unison | P::UnisonDetune | P::Spread | P::SpreadCard | P::Glide | P::BendCurve | P::PitchEnvCurve => {
            "is only read when a note starts"
        }
        P::MixSaw | P::MixPulse | P::MixTri | P::MixSine => {
            "can't move; osc1_level, osc2_level and osc3_level can"
        }
        P::LfoRate | P::LfoPerBeat | P::LfoShape | P::LfoPitch | P::LfoFilter | P::LfoPwm => "can't be moved yet",
        P::Volume | P::Output | P::Width | P::NoiseLevel => {
            "belongs to the whole instrument; gain, pan and noise_osc can move"
        }
        P::PitchBendSemis | P::ModWheel | P::SustainPedal | P::UiOctave => "belongs to the player's hands",
        P::Clip | P::Limit | P::LimitCeiling | P::LimitRelease => "belongs to the finished mix",
        P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve => {
            "starts something that lasts for beats: give it a lane"
        }
        P::EchoBeats => "jumps from one note length to the next: give it a lane",
        _ if param.range().2 == Curve::Step => "is a switch, and a macro turns only what turns smoothly",
        _ => return None,
    })
}

/// What a patch's `macro` lines say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wiring {
    macros: Few<Macro, MACROS>,
    wires: Few<Wire, WIRES>,
}

impl Default for Wiring {
    fn default() -> Self {
        let wire = Wire { slot: 0, param: Param::Cutoff, from: 0.0, to: 0.0, curve: None, struck: false };
        Self {
            macros: Few::new(Macro { name: Name([0; 16]), start: 0.0, wheel: false }),
            wires: Few::new(wire),
        }
    }
}

impl Wiring {
    /// The macros in a patch's text.
    pub fn of_patch(text: &str) -> Result<Self, String> {
        Self::read(text, false)
    }

    /// The macros in what a plug-in saved. One may have no knobs there: in the
    /// song it comes from it moved what no plug-in has, and it keeps its place
    /// in the list.
    pub fn of_state(text: &str) -> Result<Self, String> {
        Self::read(text, true)
    }

    fn read(text: &str, bare: bool) -> Result<Self, String> {
        let mut wiring = Self::default();
        for (no, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if is_line(line) {
                let read = wiring.take(line, bare).and_then(|()| wiring.fits_a_patch());
                read.map_err(|e| format!("line {}: {e}", no + 1))?;
            }
        }
        Ok(wiring)
    }

    fn fits_a_patch(&self) -> Result<(), String> {
        match self.wires.iter().find(|w| !in_a_patch(w.param)) {
            Some(wire) => Err(format!(
                "a patch's macro can't move {}, a song's can: `macro bass.growl {0}={}..{}`",
                wire.param.name(),
                wire.from,
                wire.to
            )),
            None => Ok(()),
        }
    }

    /// Where every macro starts.
    pub fn starts(&self) -> [f32; MACROS] {
        let mut starts = [0.0; MACROS];
        for (start, m) in starts.iter_mut().zip(self.macros.iter()) {
            *start = m.start;
        }
        starts
    }

    pub fn is_empty(&self) -> bool {
        self.macros.is_empty()
    }

    /// Every macro: its parameter, its name and where it starts.
    pub fn macros(&self) -> impl Iterator<Item = (Param, Name, f32)> + '_ {
        PARAMS.iter().zip(self.macros.iter()).map(|(&param, m)| (param, m.name, m.start))
    }

    /// What `param`, a macro, moves.
    pub fn moves(&self, param: Param) -> impl Iterator<Item = &Wire> {
        let slot = param.macro_slot();
        self.wires.iter().filter(move |w| Some(w.slot as usize) == slot)
    }

    /// Whether a macro moves `param`.
    pub fn has(&self, param: Param) -> bool {
        self.wires.iter().any(|w| w.param == param)
    }

    /// The parameter behind the macro called `name`.
    pub fn find(&self, name: &str) -> Option<Param> {
        self.macros().find(|(_, n, _)| n.as_str() == name).map(|(param, ..)| param)
    }

    /// Whether the mod wheel turns a macro, and so does no vibrato.
    pub fn takes_wheel(&self) -> bool {
        self.macros.iter().any(|m| m.wheel)
    }

    /// Whether the mod wheel turns `param`, a macro.
    pub fn on_wheel(&self, param: Param) -> bool {
        param.macro_slot().and_then(|slot| self.macros.get(slot)).is_some_and(|m| m.wheel)
    }

    /// Read `macro NAME[=START] [wheel] KNOB=FROM..TO[@CURVE] ...`.
    pub fn add(&mut self, line: &str) -> Result<(), String> {
        self.take(line, false)
    }

    /// `bare`: the line may name no knob.
    fn take(&mut self, line: &str, bare: bool) -> Result<(), String> {
        let usage = "a macro reads `macro growl=0.4 cutoff=200..6000 shaper=0..24`";
        let mut words = line.split_whitespace().skip(1);
        let head = words.next().ok_or(usage)?;
        let (name, start) = head.split_once('=').unwrap_or((head, "0"));
        let start = number(start)
            .filter(|x| (0.0..=1.0).contains(x))
            .ok_or_else(|| format!("{head}: a macro starts at a number from 0 to 1"))?;
        let (wheel, knobs): (Vec<&str>, Vec<&str>) = words.partition(|&w| w == "wheel");
        let wheel = !wheel.is_empty();
        if knobs.is_empty() && !bare {
            return Err(usage.into());
        }
        if self.find(name).is_some() {
            return Err(format!("there is a macro '{name}' already"));
        }
        if Param::from_name(name).is_some() {
            return Err(format!("'{name}' is the name of a knob"));
        }
        let slot = self.macros.len() as u8;
        self.macros.push(Macro { name: Name::new(name)?, start, wheel }, "macros in one patch")?;
        for item in knobs {
            let wire = read_wire(slot, item).map_err(|e| format!("macro {name}, `{item}`: {e}"))?;
            if self.wires.iter().any(|w| w.param == wire.param) {
                return Err(format!("macro {name}: {} is on a macro already", wire.param.name()));
            }
            self.wires.push(wire, "knobs on the macros of one patch")?;
        }
        Ok(())
    }

    /// `param`, a macro of `from`, as one more of these, with those of its
    /// knobs that `keep`: its place here. None if no knob is left, or if there
    /// is one of that name already.
    pub(crate) fn adopt(&mut self, from: &Wiring, param: Param, keep: impl Fn(Param) -> bool) -> Result<Option<Param>, String> {
        let Some(m) = param.macro_slot().and_then(|slot| from.macros.get(slot)) else { return Ok(None) };
        let mut wires = from.moves(param).filter(|w| keep(w.param)).peekable();
        if wires.peek().is_none() || self.find(m.name.as_str()).is_some() {
            return Ok(None);
        }
        let slot = self.macros.len();
        self.macros.push(*m, "macros on one track")?;
        for wire in wires {
            self.wires.push(Wire { slot: slot as u8, ..*wire }, "knobs on the macros of one track")?;
        }
        Ok(Some(PARAMS[slot]))
    }

    /// What reading `line` sets: its macro to the start, and its knobs to the
    /// places they have there. (A line for a knob further down moves the knob,
    /// and its range with it.)
    pub fn settings<'a>(&'a self, line: &str) -> impl Iterator<Item = (Param, f32)> + 'a {
        let found = self.macros().find(|(_, n, _)| n.as_str() == name_in(line));
        found.into_iter().flat_map(move |(param, _, start)| {
            let knobs = self.moves(param).map(move |w| (w.param, w.place(start)));
            std::iter::once((param, start)).chain(knobs)
        })
    }

    /// Only the wires that `keep`, for an engine that renders a part of a
    /// song.
    pub(crate) fn only(mut self, keep: impl Fn(Param) -> bool) -> Self {
        let mut wires = self.wires;
        wires.len = 0;
        for &wire in self.wires.iter().filter(|w| keep(w.param)) {
            wires.items[wires.len] = wire;
            wires.len += 1;
        }
        self.wires = wires;
        self
    }

    /// The lines again, with the macros starting where they are: at `at`.
    pub fn text(&self, at: &[f32; MACROS]) -> String {
        let mut text = String::new();
        for (((param, name, _), m), at) in self.macros().zip(self.macros.iter()).zip(at) {
            let wheel = if m.wheel { " wheel" } else { "" };
            let knobs: Vec<String> = self
                .moves(param)
                .map(|w| {
                    let curve = w.curve.map_or(String::new(), |c| format!("@{}", c.name()));
                    format!("{}={}..{}{curve}", w.param.name(), w.from, w.to)
                })
                .collect();
            text.push_str(&format!("macro {}={at}{wheel} {}\n", name.as_str(), knobs.join(" ")));
        }
        text
    }

    /// Where `param`, standing at `stands`, is with the macros at `at`.
    pub fn carry(&self, param: Param, stands: f32, at: &[f32; MACROS]) -> f32 {
        let wire = self.wires.iter().find(|w| w.param == param);
        wire.map_or(stands, |w| w.moved(stands, w.way(self.start(w), at[w.slot as usize])))
    }

    /// Where a macro has `param` when it starts, if one moves it.
    pub(crate) fn begins(&self, param: Param) -> Option<f32> {
        let wire = self.wires.iter().find(|w| w.param == param)?;
        Some(wire.place(self.start(wire)))
    }

    /// The highest place a macro can take `param` to, if it stands no higher
    /// than `stands`.
    pub(crate) fn highest(&self, param: Param, stands: f32) -> f32 {
        let reach = |w: &Wire| {
            let end = |at: f32| w.moved(stands, w.way(self.start(w), at));
            end(0.0).max(end(1.0)).max(stands)
        };
        self.wires.iter().find(|w| w.param == param).map_or(stands, reach)
    }

    fn start(&self, wire: &Wire) -> f32 {
        self.macros[wire.slot as usize].start
    }

    /// Where macro `slot`, turned to `set`, is with the mod wheel at `wheel`.
    pub(crate) fn with_wheel(&self, slot: usize, set: f32, wheel: f32) -> f32 {
        let wheel = if self.macros[slot].wheel { wheel } else { 0.0 };
        set + (1.0 - set) * wheel
    }
}

/// The macros of `channel` in `song`: a patch's, or the song's own.
pub(crate) fn of_channel(song: &crate::song::Song, channel: u16) -> Wiring {
    let own = song.mix.macros.iter().find(|m| m.0 == channel).map(|m| m.1);
    let patch = || song.channels.get((channel as usize).wrapping_sub(1)).map(|p| p.wiring);
    own.or_else(patch).unwrap_or_default()
}

fn number(text: &str) -> Option<f32> {
    text.parse_finite::<f32>().ok()
}

fn read_wire(slot: u8, item: &str) -> Result<Wire, String> {
    let (knob, way) = item.split_once('=').ok_or("a knob and its range read `cutoff=200..6000`")?;
    let param = Param::from_name(knob).ok_or_else(|| format!("there is no knob '{knob}'"))?;
    if let Some(why) = fixed(param) {
        return Err(format!("{knob} {why}"));
    }
    let (range, curve) = way.split_once('@').map_or((way, None), |(range, curve)| (range, Some(curve)));
    let (from, to) = range
        .split_once("..")
        .and_then(|(from, to)| Some((number(from)?, number(to)?)))
        .ok_or_else(|| format!("from where to where? `{knob}={}..{}`", param.range().0, param.range().1))?;
    let (lo, hi) = param.accepts();
    if !(lo..=hi).contains(&from) || !(lo..=hi).contains(&to) {
        return Err(format!("{knob} goes from {lo} to {hi}"));
    }
    let curve = match curve {
        Some(word) => {
            let curve = Shape::from_name(word);
            Some(curve.ok_or_else(|| format!("'{word}' is no curve: lin, exp, log, smooth or step"))?)
        }
        None => None,
    };
    Ok(Wire { slot, param, from, to, curve, struck: struck(param) })
}

/// Where `param` is heard: where it stands in `p`, moved by the macro it is
/// on. What a saved patch writes down and a window draws. (The pitch shift is
/// part of a patch only if a macro moves it.)
pub fn heard(p: &ParamValues, param: Param) -> Option<f32> {
    let at = match param.read(p) {
        None if p.wiring.has(param) => stands(param, p),
        at => at,
    };
    Some(p.wiring.carry(param, at?, &p.macros))
}

/// What stays the same about a wire while its gang is there.
#[derive(Clone, Copy)]
struct Hung {
    reach: Reach,
    /// Where the macro's start has the knob.
    begins: f32,
    /// `on_card`.
    card: bool,
    /// The channel's patch values hold the knob: the panel has all of its own
    /// in there, a track the cards'.
    kept: bool,
}

/// A channel's macros at work.
pub(crate) struct Gang {
    pub channel: u16,
    wiring: Wiring,
    hung: [Hung; WIRES],
    /// Where the macros and the mod wheel are turned to; what comes of both,
    /// and where the macros are on the way there.
    set: [f32; MACROS],
    wheel: f32,
    want: [f32; MACROS],
    now: [f32; MACROS],
    ways: [f32; WIRES],
    /// The place of its macro that each way was worked out for.
    measured: [f32; WIRES],
    /// Where the knobs stand that no patch value holds, and what each was
    /// turned to last.
    stands: [f32; WIRES],
    turned: [f32; WIRES],
    glide: f32,
    /// No sample yet, or none that sounds: everything goes to its place at
    /// once.
    fresh: bool,
    /// Something was turned since the last sample.
    stale: bool,
    gliding: bool,
    count: u32,
}

impl Gang {
    pub fn new(channel: u16, p: &ParamValues, wheel: f32, sample_rate: f32) -> Self {
        let wiring = p.wiring.only(|param| channel == 0 || param.reaches_track(channel));
        let default = ParamValues::default();
        let hung = wiring.wires.items.map(|wire| {
            let start = wiring.macros.get(wire.slot as usize).map_or(0.0, |m| m.start);
            let card = on_card(wire.param);
            let kept = card || (channel == 0 && wire.param.read(&default).is_some());
            Hung { reach: wire.reach(), begins: wire.place(start), card, kept }
        });
        let mut gang = Self {
            channel,
            wiring,
            hung,
            set: p.macros,
            wheel,
            want: p.macros,
            now: p.macros,
            ways: [0.0; WIRES],
            measured: [f32::NAN; WIRES],
            stands: hung.map(|knob| knob.begins),
            turned: [f32::NAN; WIRES],
            glide: crate::smoothing::approach(GLIDE_S, sample_rate),
            fresh: true,
            stale: true,
            gliding: false,
            count: 0,
        };
        gang.aim();
        gang
    }

    /// A macro is turned; `silent` if nothing has sounded on the channel yet.
    pub fn turn(&mut self, slot: usize, value: f32, silent: bool) {
        self.set[slot] = value;
        self.fresh |= silent;
        self.aim();
    }

    /// The macros go from their starts to where the wheel has them, and are not
    /// there at once.
    pub fn come_in(&mut self) {
        self.fresh = false;
        self.now = self.set;
        self.measure();
    }

    pub fn takes_wheel(&self) -> bool {
        self.wiring.takes_wheel()
    }

    pub fn turn_wheel(&mut self, value: f32, silent: bool) {
        self.wheel = value;
        if self.wiring.takes_wheel() {
            self.fresh |= silent;
            self.aim();
        }
    }

    fn aim(&mut self) {
        for i in 0..self.wiring.macros.len() {
            self.want[i] = self.wiring.with_wheel(i, self.set[i], self.wheel);
        }
        self.gliding = true;
        if self.fresh {
            self.now = self.want;
        }
        self.measure();
    }

    /// A knob of this channel is turned: it may be one of ours, and turning
    /// one can set its neighbours again. If it is ours and not on the cards:
    /// where the macro has it now.
    pub fn notice(&mut self, param: Param, value: f32) -> Option<f32> {
        self.forget();
        let i = self.wiring.wires.iter().position(|w| w.param == param && !on_card(param))?;
        self.stands[i] = value;
        self.turned[i] = self.hung[i].reach.moved(value, self.ways[i]);
        Some(self.turned[i])
    }

    /// Every knob is turned again before the next sample.
    pub fn forget(&mut self) {
        self.stale = true;
        self.turned = [f32::NAN; WIRES];
    }

    /// No macro moves anything any more: `knob` puts every knob back where it
    /// stands.
    pub fn rest(&mut self) {
        self.ways = [0.0; WIRES];
        self.measured = [f32::NAN; WIRES];
        self.turned = [f32::NAN; WIRES];
        self.count = 1;
    }

    pub fn is_moving(&self) -> bool {
        self.stale || self.gliding
    }

    /// One sample further.
    pub fn step(&mut self) {
        self.fresh = false;
        if self.stale {
            self.count = 0;
        }
        self.stale = false;
        if self.gliding {
            // (the knobs off the cards get their last turn with the macro at rest)
            let resting = self.now == self.want;
            self.gliding = !(resting && self.count % DESK_EVERY == 0);
            for (now, want) in self.now.iter_mut().zip(self.want) {
                let gap = want - *now;
                *now = if gap.abs() < 1e-5 { want } else { *now + gap * self.glide };
            }
            self.measure();
        }
        self.count = self.count.wrapping_add(1);
    }

    fn measure(&mut self) {
        for (i, wire) in self.wiring.wires.iter().enumerate() {
            let at = if wire.struck { &self.want } else { &self.now };
            let at = at[wire.slot as usize];
            if at != self.measured[i] {
                self.measured[i] = at;
                let Hung { reach, begins, .. } = &self.hung[i];
                let starts = at == self.wiring.start(wire);
                self.ways[i] = if starts { 0.0 } else { reach.way(*begins, reach.place(at)) };
            }
        }
    }

    /// How many knobs hang on these macros.
    pub fn knobs(&self) -> usize {
        self.wiring.wires.len()
    }

    /// Knob `i` and where it rests, if the next patch wouldn't put it back.
    pub fn left_behind(&self, i: usize) -> Option<(Param, f32)> {
        let param = self.wiring.wires[i].param;
        at_rest(param).map(|rest| (param, rest))
    }

    /// Knob `i` and the ends of its way, if a strip builds something for it.
    pub fn ends(&self, i: usize) -> Option<(Param, [f32; 2])> {
        let wire = self.wiring.wires[i];
        let built = !(wire.struck || in_a_patch(wire.param));
        built.then_some((wire.param, [wire.to, wire.from]))
    }

    /// The knobs that have to be turned now, and where to: those on the cards,
    /// and the others. `p` says where the channel's knobs stand.
    pub fn turns(&mut self, p: Option<&ParamValues>) -> [Few<(Param, f32), WIRES>; 2] {
        let mut turns = [Few::new((Param::Cutoff, 0.0)); 2];
        let desk = self.fresh || self.count.wrapping_sub(1) % DESK_EVERY == 0;
        for i in 0..self.knobs() {
            let (wire, card) = (self.wiring.wires[i], self.hung[i].card);
            if !(card || wire.struck || desk) {
                continue;
            }
            let value = self.place(i, p);
            if value != self.turned[i] {
                self.turned[i] = value;
                turns[!card as usize].add((wire.param, value));
            }
        }
        turns
    }

    /// Where the macros have knob `i` at this moment.
    fn place(&self, i: usize, p: Option<&ParamValues>) -> f32 {
        let knob = &self.hung[i];
        let kept = p.filter(|_| knob.kept).and_then(|p| stands(self.wiring.wires[i].param, p));
        knob.reach.moved(kept.unwrap_or(self.stands[i]), self.ways[i])
    }

    /// Where they have `param`, if it is on one of them.
    pub fn place_of(&self, param: Param, p: &ParamValues) -> Option<f32> {
        let i = self.wiring.wires.iter().position(|w| w.param == param)?;
        Some(self.place(i, Some(p)))
    }

    /// `p` with the cards' knobs where the macros have them now, for a note
    /// that starts.
    pub fn heard(&self, p: &ParamValues) -> ParamValues {
        let mut heard = *p;
        for (wire, &way) in self.wiring.wires.iter().zip(&self.ways) {
            if way != 0.0 && on_card(wire.param) {
                if let Some(stands) = stands(wire.param, p) {
                    wire.param.apply_to_params(&mut heard, wire.moved(stands, way));
                }
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests;
