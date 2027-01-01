// From the lines of a `synth` block to a flat list of steps.
//
// 1. Every line is parsed by the lanes' parser (gen.rs) and worked out into
//    steps, one operation each, in the order they have to happen. The same
//    step asked for twice is one step.
// 2. Each step gets the slowest clock that will do: a number is folded away
//    here, what depends only on the note is worked out when it starts, what
//    only a spectrum reads once a block, the rest for every sample.
// 3. Steps that need a block to write in share a few of them.
//
// What comes out (`Code`) has no names, no trees and nothing to look up;
// play.rs runs it.

use crate::gen::{self, Func, Node, Op as Sign, Var};
use std::collections::HashMap;
use std::rc::Rc;

/// More steps than this is a mistake (or a `sum` in a `sum`).
const MOST_STEPS: usize = 3000;
/// Copies one `sum` may make.
const MOST_COPIES: f64 = 32.0;
/// The longest a synth's own delay holds, s: as a number, and when it moves.
pub(super) const LONGEST_DELAY: f32 = 0.25;
const MOVING_DELAY: f32 = 0.06;

/// Words with a meaning of their own, which no line can be called.
const WORDS: &[&str] = &[
    "t", "b", "s", "p", "v", "e", "pi", "tau", "k", "f", "i", "pitch", "note", "vel", "gate", "side", "beat",
    "idle", "table",
];

/// Functions that are written in the language itself. A block may write its
/// own under the same name.
const LIBRARY: &str = "
drive(x, g) = tanh(g*x)/tanh(max(g, 0.01))
fold(x, g) = sin(g*x*pi/2)
clip(x, g) = clamp(g*x, -1, 1)
mono(x) = (x + swap(x))/2
pan(x, to) = x*sqrt(1 + side*clamp(to, -1, 1))
wide(x, much, above) = x - much*side*delay(swap(highpass(x, above)), 7ms)
";

/// What someone may have meant by a word this language doesn't have.
fn hint(name: &str) -> &'static str {
    match name {
        "lpf" | "lp" | "low_pass" | "lowpass24" => ": the filter is lowpass(sound, 800hz, 0.3)",
        "hpf" | "hp" | "high_pass" => ": the filter is highpass(sound, 800hz)",
        "bpf" | "bp" | "band_pass" => ": the filter is bandpass(sound, 800hz, 4)",
        "white" | "hiss" | "whitenoise" => ": noise you can hear is hiss()",
        "adsr" | "envelope" => ": an envelope is env(5ms, 200ms, 0.5, 300ms)",
        "lfo" | "wobble" => ": a wobble is sine(b*3), three times a beat, or sine(5hz)",
        "osc" | "oscillator" | "vco" => ": an oscillator is saw(pitch), square(pitch), tri(pitch) or sine(pitch)",
        "distort" | "distortion" | "saturate" => ": distortion is drive(sound, 3), fold(sound, 2) or clip(sound, 4)",
        "reverb" | "echo" | "chorus" => ": rooms and echoes belong to the track (reverb_send=0.3)",
        "table" | "wavetable" => ": wavetables can't be played from a synth block yet; harmonics(pitch, 1/k) makes a wave",
        "ott" => ": the track does that, on its own line (ott=0.5)",
        "compress" => ": the track squeezes its sound (comp=)",
        "freq" | "hz" | "frequency" => ": the note's frequency is `pitch`",
        "velocity" => ": the velocity is `vel`",
        "time" => ": the seconds since the note began are `t`",
        "unison" => ": copies are sum(7, saw(pitch*(1 + 0.01*(i - 4))))",
        "attack" | "release" | "glide" => ": that is a setting of the whole synth; write the time itself here",
        _ => "",
    }
}

/// One operation. What it reads and how often it runs is the step's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Op {
    /// A number, left and right (as bits).
    Number([u32; 2]),
    // told by the note
    Vel,
    Key,
    Luck,
    BeatLength,
    // told by the clock and the hands
    Time,
    Beat,
    Since,
    /// Since the last key of the whole track.
    Idle,
    Progress,
    Gate,
    Pitch,
    Knob(u8),
    /// 1, 2, 3 .. along spectrum n.
    K(u16),
    // arithmetic
    Neg,
    Not,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Less,
    LessEqual,
    Equal,
    Min,
    Max,
    Pick,
    Sine,
    Tri,
    Saw,
    Square,
    Exp2,
    Log2,
    Sqrt,
    Tanh,
    Floor,
    Abs,
    /// `noise` and `rand` as the lanes have them, one value at a time.
    Slow(Func),
    // machines: they remember
    Osc(Wave),
    Hiss,
    Harmonics(u16),
    Metal,
    Drops,
    Filter(Pass),
    Ladder,
    Smooth,
    Delay,
    Env,
    Swap,
    Strokes,
    Creak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Wave {
    Sine,
    Tri,
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Pass {
    Low,
    High,
    Band,
}

impl Op {
    fn is_machine(self) -> bool {
        use Op::*;
        matches!(self, Osc(_) | Hiss | Harmonics(_) | Metal | Drops | Filter(_) | Ladder | Smooth | Delay | Env | Swap | Strokes | Creak)
    }

    /// Numbers a machine keeps for each ear.
    pub fn cells(self) -> usize {
        match self {
            Op::Osc(_) | Op::Hiss | Op::Harmonics(_) | Op::Smooth | Op::Delay => 1,
            Op::Filter(_) | Op::Env | Op::Strokes => 2,
            Op::Ladder => 4,
            Op::Creak => 7,
            _ => 0,
        }
    }

    /// What one value of it costs, in nanoseconds: rough, from what
    /// `synth_cost` measured on an ordinary server. (Noise and harmonics are
    /// made at the song's rate: for them, a sample of the song.)
    fn price(self) -> f32 {
        use Op::*;
        match self {
            Number(_) | Vel | Key | Luck | BeatLength | K(_) => 0.0,
            Time | Beat | Since | Idle | Progress | Gate | Pitch | Knob(_) => 1.0,
            Sine | Exp2 | Log2 | Tanh => 2.0,
            Slow(Func::Noise) => 4.0,
            Slow(_) => 15.0,
            Osc(_) => 10.0,
            Filter(_) => 6.0,
            Ladder => 40.0,
            Smooth => 4.0,
            Delay | Env | Strokes => 5.0,
            Creak => 15.0,
            Hiss => 25.0,
            Harmonics(_) => 270.0,
            // (for each ear; it is always two)
            Metal => 250.0,
            Drops => 60.0,
            _ => 0.5,
        }
    }

    /// Whether a machine reads argument `i` sample by sample (else once a
    /// block).
    fn listens(self, i: usize) -> bool {
        match self {
            Op::Osc(_) | Op::Ladder | Op::Swap => true,
            Op::Filter(_) | Op::Delay | Op::Strokes => i < 2,
            Op::Harmonics(_) | Op::Smooth | Op::Creak => i == 0,
            _ => false,
        }
    }
}

/// How often a step has to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Clock {
    Never,
    Note,
    Sound,
    Spectrum(u16),
}

#[derive(Clone, Copy, Debug)]
struct Step {
    op: Op,
    args: [usize; 4],
    n: usize,
    clock: Clock,
    /// Different in each ear.
    wide: bool,
    /// The power of seconds: 1 a time, -1 a frequency, 0 a plain number.
    power: i8,
    /// Something to hear (made by an oscillator, noise or harmonics).
    sound: bool,
    /// Goes on moving by itself while a note is held.
    moves: bool,
}

/// Where a step finds an argument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Arg {
    /// A number, left and right.
    Number([f32; 2]),
    /// Worked out when the note began.
    Note(u16),
    /// The value at the block's end.
    End(u16),
    /// A block per ear (the same one twice if both hear the same).
    Block([u16; 2]),
}

/// How a line of the main list runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Run {
    /// For every sample, into a block.
    Block,
    /// Once, for the block's end.
    End,
    /// The last sample of a block another line has just filled.
    LastOf(Arg),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    pub op: Op,
    pub args: [Arg; 4],
    pub run: Run,
    /// A block per ear, or a slot.
    pub out: [u16; 2],
    pub wide: bool,
    /// Its first memory cell (its pool, for `drops`); its delay line, or its
    /// way up to the fast rate.
    pub cell: usize,
    pub extra: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Spectrum {
    pub lines: Vec<Line>,
    pub phased: bool,
    /// The end values it reads: while they rest, so does the spectrum.
    pub reads: Vec<u16>,
}

#[derive(Clone, Debug)]
pub(super) struct Code {
    pub note: Vec<Line>,
    pub main: Vec<Line>,
    pub spectra: Vec<Spectrum>,
    pub out: Arg,
    pub note_slots: usize,
    pub end_slots: usize,
    pub blocks: usize,
    /// Blocks as long as a spectrum; number 0 counts 1, 2, 3 ..
    pub long_blocks: usize,
    pub cells: usize,
    /// Every delay line's length, s.
    pub delays: Vec<f32>,
    pub risers: usize,
    pub metals: usize,
    /// How many `drops` it has. (With one, a key struck again leaves its last
    /// stroke in the air.)
    pub pools: usize,
    /// Something in it makes new overtones: run it at the fast rate.
    pub folds: bool,
    /// It has an `env`, which decides how long the note rings.
    pub env: bool,
    /// It says `vel` itself; else the player turns soft notes down.
    pub vel: bool,
    /// About what a voice costs, in nanoseconds for a sample of the song.
    pub price: f32,
}

impl Code {
    fn estimate(&self) -> f32 {
        let block = super::play::BLOCK as f32;
        let ears = |l: &Line| l.op.price() * if l.wide { 2.0 } else { 1.0 };
        let main = self.main.iter().map(|l| {
            let phase_cost = match l.op {
                Op::Harmonics(j) if self.spectra[j as usize].phased => 1.75,
                _ => 1.0,
            };
            ears(l) * phase_cost
                * match (l.run, l.op) {
                    (Run::Block, Op::Hiss | Op::Harmonics(_) | Op::Metal | Op::Drops) => 1.0,
                    (Run::Block, _) if self.folds => 4.0,
                    (Run::Block, _) => 1.0,
                    _ => 1.0 / block,
                }
        });
        let spectra = self.spectra.iter().flat_map(|s| &s.lines).map(|l| ears(l) * super::play::MOST_HARMONICS as f32 / block);
        // (the way down to the song's rate comes on top)
        40.0 + main.sum::<f32>() + spectra.sum::<f32>()
    }
}

/// An error, and its line if that is known yet.
pub(super) struct Fault(Option<usize>, String);

impl From<String> for Fault {
    fn from(text: String) -> Self {
        Fault(None, text)
    }
}

impl From<&str> for Fault {
    fn from(text: &str) -> Self {
        Fault(None, text.to_string())
    }
}

impl Fault {
    fn at(mut self, line: Option<usize>) -> Self {
        self.0 = self.0.or(line);
        self
    }

    pub fn text(self) -> String {
        self.1
    }
}

enum Body {
    Knob(u8, i8),
    Value(Rc<Node>),
    Function(Rc<Vec<String>>, Rc<Node>),
}

struct Def {
    name: String,
    /// Its line in the file (None: the library's).
    line: Option<usize>,
    body: Body,
    /// It says `k` or `f`, so it lives inside `harmonics`.
    spectral: bool,
    used: bool,
}

/// What names mean where a piece of a line is worked out.
#[derive(Clone)]
struct Scope {
    names: Vec<(String, usize)>,
    /// Definitions before this one can be seen.
    upto: usize,
    /// Inside `harmonics`: its number, and the steps of `k` and `f`.
    spectrum: Option<(u16, usize, usize)>,
}

#[derive(Default)]
pub(super) struct Maker {
    steps: Vec<Step>,
    same: HashMap<(Op, [usize; 4], i8), usize>,
    defs: Vec<Def>,
    done: HashMap<(usize, Option<u16>), usize>,
    /// Amplitude and optional phase of each `harmonics`.
    spectra: Vec<(usize, Option<usize>)>,
    looked_at: usize,
    folds: bool,
}

type Made = Result<usize, Fault>;

impl Maker {
    pub fn new() -> Self {
        let mut m = Maker::default();
        for line in LIBRARY.lines().filter(|l| !l.is_empty()) {
            let (head, body) = line.split_once(" = ").expect("a library line");
            let (name, params) = head.split_once('(').expect("a library function");
            let params = params.trim_end_matches(')').split(", ").map(String::from).collect();
            m.function(name, params, body, None).unwrap_or_else(|f| panic!("{line}: {}", f.1));
        }
        m
    }

    fn define(&mut self, name: &str, body: Body, spectral: bool, line: Option<usize>) -> Result<(), Fault> {
        if WORDS.contains(&name) || crate::gen::Func::table().iter().any(|(n, ..)| *n == name) {
            return Err(format!("`{name}` has a meaning of its own here: pick another name").into());
        }
        if self.defs.iter().any(|d| d.name == name && matches!(d.body, Body::Knob(..))) {
            return Err(format!("`{name}` is a knob already: pick another name").into());
        }
        self.defs.push(Def { name: name.to_string(), line, body, spectral, used: false });
        Ok(())
    }

    pub fn knob(&mut self, name: &str, index: u8, power: i8, line: usize) -> Result<(), String> {
        self.define(name, Body::Knob(index, power), false, Some(line)).map_err(|f| f.1)
    }

    pub fn value(&mut self, name: &str, text: &str, line: usize) -> Result<(), String> {
        let node = gen::parse_synth(text)?;
        let spectral = self.is_spectral(&node);
        self.define(name, Body::Value(Rc::new(node)), spectral, Some(line)).map_err(|f| f.1)
    }

    pub fn function(&mut self, name: &str, params: Vec<String>, text: &str, line: Option<usize>) -> Result<(), Fault> {
        if let Some(p) = params.iter().find(|p| WORDS.contains(&p.as_str())) {
            return Err(format!("`{p}` has a meaning of its own here: call it something else").into());
        }
        let node = gen::parse_synth(text)?;
        let spectral = self.is_spectral(&node);
        self.define(name, Body::Function(Rc::new(params), Rc::new(node)), spectral, line)
    }

    /// Whether a line says `k` or `f`, itself or through a name.
    fn is_spectral(&self, n: &Node) -> bool {
        let named = |name: &str| self.defs.iter().rev().find(|d| d.name == name).is_some_and(|d| d.spectral);
        match n {
            Node::Num(_) | Node::Unit(..) | Node::Var(_) => false,
            Node::Neg(a) | Node::Not(a) => self.is_spectral(a),
            Node::Bin(_, a, b) => self.is_spectral(a) || self.is_spectral(b),
            Node::Cond(c, a, b) => self.is_spectral(c) || self.is_spectral(a) || self.is_spectral(b),
            Node::Call(_, args, _) => args.iter().any(|a| self.is_spectral(a)),
            Node::Name(n) => n == "k" || n == "f" || named(n),
            // (what harmonics is given stays inside it)
            Node::Apply(n, args) if n == "harmonics" => args.first().is_some_and(|a| self.is_spectral(a)),
            Node::Apply(n, args) => named(n) || args.iter().any(|a| self.is_spectral(a)),
        }
    }

    // --- steps ----------------------------------------------------------

    fn number(&mut self, v: f64, power: i8) -> usize {
        self.pair([v as f32; 2], power)
    }

    fn pair(&mut self, v: [f32; 2], power: i8) -> usize {
        self.step(Op::Number(v.map(f32::to_bits)), &[], power)
    }

    /// The number a step is, if it is one, and the same in both ears.
    fn known(&self, id: usize) -> Option<f32> {
        match self.steps[id].op {
            Op::Number([l, r]) if l == r => Some(f32::from_bits(l)),
            _ => None,
        }
    }

    fn step(&mut self, op: Op, args: &[usize], power: i8) -> usize {
        let mut key = [0; 4];
        key[..args.len()].copy_from_slice(args);
        if let Some(&id) = self.same.get(&(op, key, power)) {
            return id;
        }
        let given: Vec<Step> = args.iter().map(|&a| self.steps[a]).collect();
        let any = |what: fn(&Step) -> bool| given.iter().any(what);
        let own = match op {
            Op::Number(_) => Clock::Never,
            Op::Vel | Op::Key | Op::Luck | Op::BeatLength => Clock::Note,
            Op::Time | Op::Beat | Op::Since | Op::Idle | Op::Progress | Op::Gate | Op::Pitch | Op::Knob(_) => Clock::Sound,
            Op::K(n) => Clock::Spectrum(n),
            _ if op.is_machine() => Clock::Sound,
            _ => Clock::Never,
        };
        let clock = match op {
            Op::Harmonics(_) => Clock::Sound,
            _ => given.iter().map(|s| s.clock).fold(own, Clock::max),
        };
        if clock == Clock::Never && !matches!(op, Op::Number(_)) {
            // numbers only: work it out now
            let v = [0, 1].map(|ear| {
                let read = |i: usize| match given.get(i).map(|s| s.op) {
                    Some(Op::Number(v)) => f32::from_bits(v[ear]),
                    _ => 0.0,
                };
                super::play::once(op, [read(0), read(1), read(2)])
            });
            return self.pair(v, power);
        }
        // does it make overtones of what it hears?
        let bends = match op {
            Op::Add | Op::Sub | Op::Neg => false,
            Op::Mul => given[0].sound && given[1].sound,
            Op::Div => given[1].sound,
            Op::Pick => given[0].sound,
            Op::Osc(_) | Op::Ladder => true,
            _ if op.is_machine() => false,
            _ => any(|s| s.sound),
        };
        self.folds |= bends;
        let wide = match op {
            Op::Number([l, r]) => l != r,
            Op::Metal => true,
            Op::Drops => true,
            _ => any(|s| s.wide),
        };
        let step = Step {
            op,
            args: key,
            n: args.len(),
            clock,
            wide,
            power,
            sound: matches!(op, Op::Osc(_) | Op::Hiss | Op::Harmonics(_) | Op::Metal | Op::Drops | Op::Strokes | Op::Creak) || any(|s| s.sound),
            moves: matches!(op, Op::Time | Op::Beat | Op::Since | Op::Idle | Op::Progress)
                || op.is_machine()
                || any(|s| s.moves),
        };
        self.steps.push(step);
        self.same.insert((op, key, power), self.steps.len() - 1);
        self.steps.len() - 1
    }

    /// The power things share when they are added, compared or mixed.
    fn alike(&self, a: usize, b: usize) -> Result<i8, Fault> {
        let what = |p: i8| match p {
            1 => "a time",
            -1 => "a frequency",
            _ => "a plain number",
        };
        match (self.steps[a].power, self.steps[b].power) {
            (x, y) if x == y => Ok(x),
            (x, 0) | (0, x) => Ok(x),
            (x, y) => Err(format!("this puts {} and {} together", what(x), what(y)).into()),
        }
    }

    fn add(&mut self, a: usize, b: usize) -> Made {
        let power = self.alike(a, b)?;
        Ok(match (self.known(a), self.known(b)) {
            (Some(x), _) if x == 0.0 && self.steps[b].power == power => b,
            (_, Some(x)) if x == 0.0 && self.steps[a].power == power => a,
            _ => self.step(Op::Add, &[a, b], power),
        })
    }

    fn sub(&mut self, a: usize, b: usize) -> Made {
        let power = self.alike(a, b)?;
        Ok(self.step(Op::Sub, &[a, b], power))
    }

    fn mul(&mut self, a: usize, b: usize) -> usize {
        let power = self.steps[a].power.saturating_add(self.steps[b].power);
        match (self.known(a), self.known(b)) {
            (Some(x), _) if x == 1.0 && self.steps[b].power == power => b,
            (_, Some(x)) if x == 1.0 && self.steps[a].power == power => a,
            _ => self.step(Op::Mul, &[a, b], power),
        }
    }

    fn times(&mut self, a: usize, x: f64) -> usize {
        let x = self.number(x, 0);
        self.mul(a, x)
    }

    fn div(&mut self, a: usize, b: usize) -> usize {
        let power = self.steps[a].power.saturating_sub(self.steps[b].power);
        match self.known(b) {
            Some(x) if x == 1.0 && self.steps[a].power == power => a,
            // (a multiplication is quicker)
            Some(x) if x != 0.0 && (1.0 / x).is_finite() => {
                let inverse = self.number(1.0 / x as f64, -self.steps[b].power);
                self.mul(a, inverse)
            }
            _ => self.step(Op::Div, &[a, b], power),
        }
    }

    /// A function of one plain value.
    fn plain(&mut self, op: Op, a: usize) -> usize {
        self.step(op, &[a], 0)
    }

    fn pow(&mut self, x: usize, n: usize) -> usize {
        if let Some(e) = self.known(n) {
            if e == e.trunc() && e.abs() <= 8.0 {
                let one = self.number(1.0, 0);
                let mut y = one;
                for _ in 0..e.abs() as usize {
                    y = self.mul(y, x);
                }
                return if e < 0.0 { self.div(one, y) } else { y };
            }
            if e == 0.5 {
                return self.plain(Op::Sqrt, x);
            }
        }
        let log = self.plain(Op::Log2, x);
        let y = self.step(Op::Mul, &[log, n], 0);
        self.plain(Op::Exp2, y)
    }

    fn fract(&mut self, x: usize) -> usize {
        let whole = self.plain(Op::Floor, x);
        self.step(Op::Sub, &[x, whole], 0)
    }

    fn pick(&mut self, on: usize, a: usize, b: usize) -> Made {
        let power = self.alike(a, b)?;
        Ok(match self.known(on) {
            Some(x) if x != 0.0 => a,
            Some(_) => b,
            None => self.step(Op::Pick, &[on, a, b], power),
        })
    }

    fn clamp(&mut self, x: usize, lo: usize, hi: usize) -> Made {
        let power = self.alike(x, lo)?;
        let y = self.step(Op::Max, &[x, lo], power);
        let power = self.alike(y, hi)?;
        Ok(self.step(Op::Min, &[y, hi], power))
    }

    // --- words ----------------------------------------------------------

    fn node(&mut self, n: &Node, at: &Scope) -> Made {
        self.looked_at += 1;
        if self.steps.len() > MOST_STEPS || self.looked_at > 100 * MOST_STEPS {
            return Err(format!("this synth is too big (over {MOST_STEPS} steps): use fewer copies in sum()").into());
        }
        Ok(match n {
            Node::Num(v) => self.number(*v, 0),
            Node::Unit(v, power) => self.number(*v, *power),
            Node::Var(Var::T) => self.step(Op::Time, &[], 1),
            Node::Var(Var::B) => self.step(Op::Beat, &[], 0),
            Node::Var(Var::S) => self.step(Op::Since, &[], 0),
            Node::Var(Var::P) => self.step(Op::Progress, &[], 0),
            Node::Var(Var::V) => {
                return Err("v is where a lane's segment starts; a note's velocity is `vel`".into());
            }
            Node::Neg(a) => {
                let a = self.node(a, at)?;
                self.step(Op::Neg, &[a], self.steps[a].power)
            }
            Node::Not(a) => {
                let a = self.node(a, at)?;
                self.plain(Op::Not, a)
            }
            Node::Bin(sign, a, b) => {
                let (a, b) = (self.node(a, at)?, self.node(b, at)?);
                self.sign(*sign, a, b)?
            }
            Node::Cond(c, a, b) => {
                let (c, a, b) = (self.node(c, at)?, self.node(a, at)?, self.node(b, at)?);
                self.pick(c, a, b)?
            }
            Node::Call(f, args, _) => {
                let args = args.iter().map(|a| self.node(a, at)).collect::<Result<Vec<_>, _>>()?;
                self.shared(*f, &args)?
            }
            Node::Name(name) => self.name(name, at)?,
            Node::Apply(name, args) => self.apply(name, args, at)?,
        })
    }

    fn sign(&mut self, sign: Sign, a: usize, b: usize) -> Made {
        let compare = |m: &mut Self, op: Op, a: usize, b: usize| -> Made {
            m.alike(a, b)?;
            Ok(m.step(op, &[a, b], 0))
        };
        match sign {
            Sign::Add => self.add(a, b),
            Sign::Sub => self.sub(a, b),
            Sign::Mul => Ok(self.mul(a, b)),
            Sign::Div => Ok(self.div(a, b)),
            Sign::Mod => {
                let power = self.alike(a, b)?;
                Ok(self.step(Op::Mod, &[a, b], power))
            }
            Sign::Pow => Ok(self.pow(a, b)),
            Sign::Lt => compare(self, Op::Less, a, b),
            Sign::Le => compare(self, Op::LessEqual, a, b),
            Sign::Gt => compare(self, Op::Less, b, a),
            Sign::Ge => compare(self, Op::LessEqual, b, a),
            Sign::Eq => compare(self, Op::Equal, a, b),
            Sign::Ne => {
                let same = compare(self, Op::Equal, a, b)?;
                Ok(self.plain(Op::Not, same))
            }
            Sign::And | Sign::Or => {
                // of two answers, 1 or 0 each
                let (a, b) = (self.plain(Op::Not, a), self.plain(Op::Not, b));
                let (a, b) = (self.plain(Op::Not, a), self.plain(Op::Not, b));
                Ok(self.step(if sign == Sign::And { Op::Min } else { Op::Max }, &[a, b], 0))
            }
        }
    }

    /// The functions of the lanes (gen.rs), and the four shapes, which are
    /// oscillators when they are given a frequency.
    fn shared(&mut self, f: Func, args: &[usize]) -> Made {
        use std::f64::consts::{LN_2, LOG10_2, LOG2_E, TAU};
        let x = args[0];
        Ok(match f {
            Func::Sine => self.shape(Wave::Sine, "sine", args)?,
            Func::Tri => self.shape(Wave::Tri, "tri", args)?,
            Func::Saw => self.shape(Wave::Saw, "saw", args)?,
            Func::Square => self.shape(Wave::Square, "square", args)?,
            Func::Sin | Func::Cos => {
                let mut turns = self.times(x, 1.0 / TAU);
                if f == Func::Cos {
                    let quarter = self.number(0.25, 0);
                    turns = self.step(Op::Add, &[turns, quarter], 0);
                }
                self.plain(Op::Sine, turns)
            }
            Func::Tanh => self.plain(Op::Tanh, x),
            Func::Exp => {
                let y = self.times(x, LOG2_E);
                self.plain(Op::Exp2, y)
            }
            Func::Exp2 => self.plain(Op::Exp2, x),
            Func::Log | Func::Log2 | Func::Log10 => {
                let y = self.plain(Op::Log2, x);
                self.times(y, if f == Func::Log { LN_2 } else if f == Func::Log2 { 1.0 } else { LOG10_2 })
            }
            Func::Sqrt => self.plain(Op::Sqrt, x),
            Func::Abs => self.step(Op::Abs, &[x], self.steps[x].power),
            Func::Sign => {
                let zero = self.number(0.0, 0);
                let (up, down) = (self.step(Op::Less, &[zero, x], 0), self.step(Op::Less, &[x, zero], 0));
                self.sub(up, down)?
            }
            Func::Floor => self.plain(Op::Floor, x),
            Func::Ceil => {
                let y = self.plain(Op::Neg, x);
                let y = self.plain(Op::Floor, y);
                self.plain(Op::Neg, y)
            }
            Func::Round => {
                let half = self.number(0.5, 0);
                let y = self.step(Op::Add, &[x, half], 0);
                self.plain(Op::Floor, y)
            }
            Func::Fract => self.fract(x),
            Func::Min | Func::Max => {
                let op = if f == Func::Min { Op::Min } else { Op::Max };
                let mut y = x;
                for &a in &args[1..] {
                    let power = self.alike(y, a)?;
                    y = self.step(op, &[y, a], power);
                }
                y
            }
            Func::Clamp => self.clamp(x, args[1], args[2])?,
            Func::Mix => {
                let way = self.sub(args[1], x)?;
                let part = self.mul(way, args[2]);
                self.add(x, part)?
            }
            Func::Pow => self.pow(x, args[1]),
            Func::Smoothstep => {
                let (from, to) = (self.sub(args[2], x)?, self.sub(args[1], x)?);
                let u = self.div(from, to);
                let (zero, one) = (self.number(0.0, 0), self.number(1.0, 0));
                let u = self.clamp(u, zero, one)?;
                let twice = self.times(u, -2.0);
                let three = self.number(3.0, 0);
                let rest = self.add(three, twice)?;
                let square = self.mul(u, u);
                self.mul(square, rest)
            }
            Func::Snap => {
                let steps = self.div(x, args[1]);
                let near = self.shared(Func::Round, &[steps])?;
                self.mul(near, args[1])
            }
            Func::Mtof => {
                let a4 = self.number(-69.0, 0);
                let up = self.add(x, a4)?;
                let octaves = self.times(up, 1.0 / 12.0);
                let ratio = self.plain(Op::Exp2, octaves);
                let a = self.number(440.0, -1);
                self.mul(ratio, a)
            }
            Func::Db => {
                let y = self.times(x, 1.0 / (20.0 * LOG10_2));
                self.plain(Op::Exp2, y)
            }
            Func::Step => {
                let zero = self.number(0.0, 0);
                self.step(Op::LessEqual, &[zero, x], 0)
            }
            Func::Seq => {
                let items = &args[1..];
                let many = self.number(items.len() as f64, 0);
                let whole = self.plain(Op::Floor, x);
                let at = self.step(Op::Mod, &[whole, many], 0);
                let mut y = *items.last().unwrap();
                for (i, &item) in items.iter().enumerate().rev().skip(1) {
                    let edge = self.number(i as f64 + 0.5, 0);
                    let here = self.step(Op::Less, &[at, edge], 0);
                    y = self.pick(here, item, y)?;
                }
                y
            }
            Func::Noise | Func::Rand => {
                // every note draws its own
                let luck = self.step(Op::Luck, &[], 0);
                let seed = match args.get(1) {
                    Some(&s) => self.step(Op::Add, &[s, luck], 0),
                    None => luck,
                };
                self.step(Op::Slow(f), &[x, seed], 0)
            }
            Func::Tan | Func::Asin | Func::Acos | Func::Atan | Func::Atan2 | Func::Sinh | Func::Cosh => {
                return Err("tan, atan, sinh and their like work in lanes only: here drive(sound, 3), \
                            fold(sound, 2) and clip(sound, 4) bend a sound"
                    .into());
            }
            Func::Lorenz | Func::Rossler | Func::Logistic | Func::Henon | Func::Kuramoto | Func::Pendulum => {
                return Err("the chaotic systems run in lanes: make a knob here (`chaos = 0`) and move it with \
                            `automate TRACK.chaos` and an {expression}"
                    .into());
            }
        })
    }

    fn shape(&mut self, wave: Wave, name: &str, args: &[usize]) -> Made {
        let x = self.steps[args[0]];
        let most = if wave == Wave::Square { 3 } else { 2 };
        if args.len() > most {
            return Err(format!("{name}() takes at most {most} arguments").into());
        }
        if x.power == -1 && !matches!(x.clock, Clock::Spectrum(_)) {
            let zero = self.number(0.0, 0);
            let half = self.number(0.5, 0);
            let more = |i: usize, other: usize| args.get(i).copied().unwrap_or(other);
            let (push, duty) = match wave {
                Wave::Square => (more(2, zero), more(1, half)),
                _ => (more(1, zero), half),
            };
            // pushed along in radians, as an FM index is
            let push = self.times(push, 1.0 / std::f64::consts::TAU);
            self.only_sound(&[push, duty], name)?;
            return Ok(self.step(Op::Osc(wave), &[args[0], push, duty], 0));
        }
        if x.power != 0 {
            return Err(match x.clock {
                Clock::Spectrum(_) => format!("inside harmonics() {name} counts turns: {name}(f*1ms)"),
                _ if x.power == 1 => {
                    format!("{name}() wants a frequency and this is a time: three times a second is {name}(3hz)")
                }
                _ => format!("{name}() wants a frequency: {name}(pitch), {name}(3hz)"),
            }
            .into());
        }
        if !x.moves && !matches!(x.clock, Clock::Spectrum(_)) {
            return Err(format!(
                "this {name}() stands still. Three times a second is {name}(3hz), three times a beat {name}(b*3), \
                 and a tone is {name}(pitch)"
            )
            .into());
        }
        if args.len() > 1 && wave != Wave::Square {
            return Err(format!("only an oscillator can be pushed: {name}(pitch, how far)").into());
        }
        Ok(match wave {
            Wave::Sine => self.plain(Op::Sine, args[0]),
            Wave::Tri => self.plain(Op::Tri, args[0]),
            Wave::Saw => self.plain(Op::Saw, args[0]),
            Wave::Square => {
                let duty = args.get(1).copied().unwrap_or_else(|| self.number(0.5, 0));
                self.step(Op::Square, &[args[0], duty], 0)
            }
        })
    }

    fn only_sound(&self, args: &[usize], name: &str) -> Result<(), Fault> {
        match args.iter().any(|&a| matches!(self.steps[a].clock, Clock::Spectrum(_))) {
            true => Err(format!("{name}() works on sound: it can't stand inside harmonics()").into()),
            false => Ok(()),
        }
    }

    fn name(&mut self, name: &str, at: &Scope) -> Made {
        if let Some((_, id)) = at.names.iter().rev().find(|(n, _)| n == name) {
            return Ok(*id);
        }
        Ok(match name {
            "pitch" => self.step(Op::Pitch, &[], -1),
            "note" => self.step(Op::Key, &[], 0),
            "vel" => self.step(Op::Vel, &[], 0),
            "gate" => self.step(Op::Gate, &[], 0),
            "idle" => self.step(Op::Idle, &[], 1),
            "beat" => self.step(Op::BeatLength, &[], 1),
            "side" => self.pair([-1.0, 1.0], 0),
            "k" | "f" => match at.spectrum {
                Some((_, k, f)) => if name == "k" { k } else { f },
                None => {
                    return Err(format!(
                        "`{name}` means something inside harmonics() only: harmonics(pitch, 1/k) is a saw"
                    )
                    .into())
                }
            },
            "i" => return Err("`i` counts the copies inside sum(): sum(5, saw(pitch*i))".into()),
            _ => {
                let Some(d) = self.defs[..at.upto].iter().rposition(|d| d.name == name) else {
                    let later = self.defs[at.upto..].iter().find(|d| d.name == name).and_then(|d| d.line);
                    return Err(match later {
                        Some(line) => format!("`{name}` comes further down, on line {}: move that line up", line + 1),
                        None => format!("unknown name '{name}'{}", hint(name)),
                    }
                    .into());
                };
                self.defs[d].used = true;
                match &self.defs[d].body {
                    &Body::Knob(i, power) => self.step(Op::Knob(i), &[], power),
                    Body::Function(params, _) => {
                        return Err(format!("`{name}` is a function: {name}({})", params.join(", ")).into())
                    }
                    Body::Value(_) => self.definition(d, at.spectrum)?,
                }
            }
        })
    }

    /// Line `d`'s value, worked out once (once per spectrum if it says k).
    fn definition(&mut self, d: usize, spectrum: Option<(u16, usize, usize)>) -> Made {
        let (line, spectral) = (self.defs[d].line, self.defs[d].spectral);
        if spectral && spectrum.is_none() {
            let name = &self.defs[d].name;
            return Err(format!("`{name}` is a spectrum (it says k or f): play it with harmonics(pitch, {name})").into());
        }
        let spectrum = spectrum.filter(|_| spectral);
        let key = (d, spectrum.map(|s| s.0));
        if let Some(&id) = self.done.get(&key) {
            return Ok(id);
        }
        let Body::Value(node) = &self.defs[d].body else { unreachable!("a value") };
        let node = node.clone();
        let id = self.node(&node, &Scope { names: Vec::new(), upto: d, spectrum }).map_err(|f| f.at(line))?;
        self.done.insert(key, id);
        Ok(id)
    }

    fn apply(&mut self, name: &str, args: &[Node], at: &Scope) -> Made {
        let count = |lo: usize, hi: usize, how: &str| match args.len() {
            n if (lo..=hi).contains(&n) => Ok(()),
            _ => Err(Fault::from(format!("{name}() is written {how}"))),
        };
        // the two that decide themselves what their arguments mean
        match name {
            "sum" => {
                count(2, 2, "sum(7, a sound with i in it)")?;
                let n = self.node(&args[0], at)?;
                let n = self.known(n).filter(|n| *n == n.trunc() && (1.0..=MOST_COPIES as f32).contains(n));
                let n = n.ok_or_else(|| format!("sum() makes 1 to {MOST_COPIES} copies, as a plain number: sum(7, ...)"))?;
                let mut total = None;
                for i in 1..=n as usize {
                    let mut inside = at.clone();
                    inside.names.push(("i".into(), self.number(i as f64, 0)));
                    let one = self.node(&args[1], &inside)?;
                    total = Some(match total {
                        None => one,
                        Some(t) => self.add(t, one)?,
                    });
                }
                return Ok(total.unwrap());
            }
            "harmonics" => {
                count(2, 4, "harmonics(pitch, loudness, scatter, phase in radians)")?;
                if at.spectrum.is_some() {
                    return Err("harmonics() can't stand inside harmonics()".into());
                }
                let hz = self.node(&args[0], at)?;
                self.wants(hz, -1, "harmonics(pitch, ...)")?;
                let scatter = match args.get(2) {
                    Some(a) => self.node(a, at)?,
                    None => self.number(0.0, 0),
                };
                let n = self.spectra.len() as u16;
                self.spectra.push((0, None));
                let k = self.step(Op::K(n), &[], 0);
                let f = self.mul(k, hz);
                let inside = Scope { spectrum: Some((n, k, f)), ..at.clone() };
                let loud = self.node(&args[1], &inside)?;
                let phase = args.get(3).map(|a| self.node(a, &inside)).transpose()?;
                self.spectra[n as usize] = (loud, phase);
                if let Some(id) = phase {
                    if self.steps[id].power != 0 {
                        return Err("the phase in harmonics() is in radians, not a time or frequency".into());
                    }
                    return Ok(self.step(Op::Harmonics(n), &[hz, loud, scatter, id], 0));
                }
                return Ok(self.step(Op::Harmonics(n), &[hz, loud, scatter], 0));
            }
            _ => {}
        }
        let ids = args.iter().map(|a| self.node(a, at)).collect::<Result<Vec<_>, _>>()?;
        let machine = matches!(
            name,
            "hiss" | "metal" | "drops" | "lowpass" | "highpass" | "bandpass" | "ladder" | "smooth" | "delay" | "env" | "swap" | "strokes" | "creak"
        );
        if machine {
            self.only_sound(&ids, name)?;
        }
        let zero = self.number(0.0, 0);
        let or = |i: usize, other: usize| ids.get(i).copied().unwrap_or(other);
        Ok(match name {
            "hiss" => {
                count(0, 1, "hiss(), or hiss(2) for another one, or hiss(side) for one in each ear")?;
                self.step(Op::Hiss, &[or(0, zero)], 0)
            }
            "metal" => {
                count(2, 3, "metal(pitch, how far it has locked, how hard it is hit)")?;
                self.wants(ids[0], -1, "metal(pitch, ...)")?;
                let hard = self.number(1.0, 0);
                self.step(Op::Metal, &[ids[0], ids[1], or(2, hard)], 0)
            }
            "drops" => {
                let how = "drops(pitch, burst from 0 to 1, how long it rains, how high the drops go)";
                count(4, 4, how)?;
                for (i, power) in [(0, -1), (2, 1), (3, -1)] {
                    self.wants(ids[i], power, "drops(pitch, 0.5, 2s, 2khz)")?;
                }
                self.step(Op::Drops, &ids, 0)
            }
            "lowpass" | "highpass" | "bandpass" => {
                count(2, 3, &format!("{name}(sound, 800hz, resonance)"))?;
                self.wants(ids[1], -1, &format!("{name}(sound, 800hz)"))?;
                let (pass, usual) = match name {
                    "lowpass" => (Pass::Low, zero),
                    "highpass" => (Pass::High, zero),
                    _ => (Pass::Band, self.number(1.0, 0)),
                };
                self.step(Op::Filter(pass), &[ids[0], ids[1], or(2, usual)], self.steps[ids[0]].power)
            }
            "ladder" => {
                count(2, 3, "ladder(sound, 800hz, resonance)")?;
                self.wants(ids[1], -1, "ladder(sound, 800hz)")?;
                self.step(Op::Ladder, &[ids[0], ids[1], or(2, zero)], 0)
            }
            "smooth" => {
                count(2, 2, "smooth(what jumps, 5ms)")?;
                self.wants(ids[1], 1, "smooth(x, 5ms)")?;
                self.step(Op::Smooth, &[ids[0], ids[1]], self.steps[ids[0]].power)
            }
            "delay" => {
                count(2, 3, "delay(sound, 10ms, feedback)")?;
                self.wants(ids[1], 1, "delay(sound, 10ms)")?;
                if let Some(s) = self.known(ids[1]).filter(|s| *s > LONGEST_DELAY) {
                    return Err(format!(
                        "delay() holds up to {LONGEST_DELAY} s and this is {s} s: {s}ms? A longer echo is the \
                         track's (echo_send=)"
                    )
                    .into());
                }
                self.step(Op::Delay, &[ids[0], ids[1], or(2, zero)], 0)
            }
            "env" => {
                count(4, 4, "env(attack, decay, sustain, release): env(5ms, 200ms, 0.5, 300ms)")?;
                for i in [0, 1, 3] {
                    self.wants(ids[i], 1, "env(5ms, 200ms, 0.5, 300ms)")?;
                }
                self.step(Op::Env, &ids, 0)
            }
            "strokes" => {
                count(2, 2, "strokes(4hz, pitch)")?;
                self.wants(ids[0], -1, "strokes(4hz, pitch)")?;
                self.wants(ids[1], -1, "strokes(4hz, pitch)")?;
                self.step(Op::Strokes, &[ids[0], ids[1]], 0)
            }
            "creak" => {
                let how = "creak(pitch, lean), or creak(pitch, lean, 2) for another place that rubs";
                count(2, 3, how)?;
                self.wants(ids[0], -1, how)?;
                self.step(Op::Creak, &[ids[0], ids[1], or(2, zero)], 0)
            }
            "swap" => {
                count(1, 1, "swap(sound)")?;
                match self.steps[ids[0]].wide {
                    true => self.step(Op::Swap, &[ids[0]], 0),
                    false => ids[0],
                }
            }
            "line" | "path" => {
                count(3, 33, &format!("{name}(p, first, next, ...)"))?;
                self.path(name, ids[0], &ids[1..])?
            }
            _ => {
                let Some(d) = self.defs[..at.upto].iter().rposition(|d| d.name == name) else {
                    return Err(format!("unknown function '{name}'{}", hint(name)).into());
                };
                self.defs[d].used = true;
                let Body::Function(params, body) = &self.defs[d].body else {
                    return Err(format!("`{name}` is a value, not a function: write it without (...)").into());
                };
                let (params, body, line) = (params.clone(), body.clone(), self.defs[d].line);
                count(params.len(), params.len(), &format!("{name}({})", params.join(", ")))?;
                let names = params.iter().cloned().zip(ids).collect();
                self.node(&body, &Scope { names, upto: d, spectrum: at.spectrum }).map_err(|f| f.at(line))?
            }
        })
    }

    /// From point to point as `x` goes from 0 to 1: `line` in a straight
    /// line, `path` by equal ratios, as the ear hears frequencies.
    fn path(&mut self, name: &str, x: usize, points: &[usize]) -> Made {
        // (a point with a unit speaks for those without)
        let spoken = *points.iter().find(|&&p| self.steps[p].power != 0).unwrap_or(&points[0]);
        for &p in points {
            self.alike(p, spoken)?;
        }
        let power = self.steps[spoken].power;
        let ratios = name == "path";
        if ratios && points.iter().any(|&p| self.known(p).is_some_and(|v| v <= 0.0)) {
            return Err("path() goes by ratios, so its points are above 0; line() can cross it".into());
        }
        let points: Vec<usize> = match ratios {
            true => points.iter().map(|&p| self.plain(Op::Log2, p)).collect(),
            false => points.to_vec(),
        };
        let at = self.times(x, (points.len() - 1) as f64);
        let (zero, one) = (self.number(0.0, 0), self.number(1.0, 0));
        let mut y = points[0];
        for (i, w) in points.windows(2).enumerate() {
            let start = self.number(-(i as f64), 0);
            let here = self.step(Op::Add, &[at, start], 0);
            let here = self.clamp(here, zero, one)?;
            let step = self.step(Op::Sub, &[w[1], w[0]], 0);
            let part = self.step(Op::Mul, &[here, step], 0);
            y = self.step(Op::Add, &[y, part], if ratios { 0 } else { power });
        }
        Ok(if ratios { self.step(Op::Exp2, &[y], power) } else { y })
    }

    /// A time (power 1) or a frequency (-1) belongs here; a plain number is
    /// taken for one, in seconds or hertz.
    fn wants(&self, id: usize, power: i8, how: &str) -> Result<(), Fault> {
        let what = if power == 1 { "time" } else { "frequency" };
        match self.steps[id].power {
            p if p == power || p == 0 => Ok(()),
            _ => Err(format!("this wants a {what}: {how}").into()),
        }
    }

    // --- the flat list ----------------------------------------------------

    /// Everything `out` needs, laid out to run. Also the names of lines
    /// nothing uses.
    pub fn finish(mut self, name: &str) -> Result<(Code, Vec<(usize, String)>), (Option<usize>, String)> {
        let Some(out) = self.defs.iter().rposition(|d| d.name == "out") else {
            return Err((None, format!("synth {name} has no `out = ...` line, the one you hear")));
        };
        self.defs[out].used = true;
        let line = self.defs[out].line;
        if !matches!(self.defs[out].body, Body::Value(_)) {
            return Err((line, "`out` is the sound you hear: out = saw(pitch)".into()));
        }
        let root = self.definition(out, None).map_err(|f| (f.0.or(line), f.1))?;
        if !self.steps[root].sound {
            return Err((
                line,
                "nothing in `out` makes a tone: start from saw(pitch), sine(pitch), harmonics(pitch, 1/k) or hiss()"
                    .into(),
            ));
        }
        let idle = self
            .defs
            .iter()
            .filter(|d| !d.used)
            .filter_map(|d| Some((d.line?, format!("synth {name} never uses `{}`", d.name))))
            .collect();
        Ok((self.lay_out(root), idle))
    }

    fn lay_out(&self, root: usize) -> Code {
        // who is read sample by sample, and who once a block
        let n = root + 1;
        let (mut full, mut end) = (vec![false; n], vec![false; n]);
        full[root] = true;
        for id in (0..n).rev() {
            if !full[id] && !end[id] {
                continue;
            }
            let s = self.steps[id];
            let machine = s.op.is_machine();
            full[id] |= machine;
            for (i, &a) in s.args[..s.n].iter().enumerate() {
                let once = match s.clock {
                    Clock::Spectrum(_) => true,
                    _ if machine => !s.op.listens(i),
                    _ => !full[id],
                };
                if once && self.steps[a].clock == Clock::Sound {
                    end[a] = true;
                } else {
                    full[a] = true;
                }
            }
        }
        // until when a block has to be kept
        let mut last = vec![0usize; n];
        for id in 0..n {
            let s = self.steps[id];
            if full[id] {
                for &a in &s.args[..s.n] {
                    last[a] = last[a].max(id);
                }
            }
        }
        last[root] = usize::MAX;
        for &(loud, phase) in &self.spectra {
            for id in [Some(loud), phase].into_iter().flatten().filter(|&id| id < n) {
                last[id] = usize::MAX;
            }
        }

        let mut code = Code {
            note: Vec::new(),
            main: Vec::new(),
            spectra: vec![Spectrum::default(); self.spectra.len()],
            out: Arg::Number([0.0; 2]),
            note_slots: 0,
            end_slots: 0,
            blocks: 0,
            long_blocks: 1,
            cells: 0,
            delays: Vec::new(),
            risers: 0,
            metals: 0,
            pools: 0,
            folds: self.folds,
            env: false,
            vel: false,
            price: 0.0,
        };
        let nowhere = Arg::Number([0.0; 2]);
        // where each step's block (or number) is, and its value at the end
        let mut place = vec![nowhere; n];
        let mut place_end = vec![nowhere; n];
        let mut banks = Banks::new(self.spectra.len());
        for id in 0..n {
            if !full[id] && !end[id] {
                continue;
            }
            let s = self.steps[id];
            let machine = s.op.is_machine();
            let mut args = [nowhere; 4];
            for (i, &a) in s.args[..s.n].iter().enumerate() {
                let once = match s.clock {
                    Clock::Spectrum(_) => true,
                    _ if machine => !s.op.listens(i),
                    _ => !full[id],
                };
                args[i] = if once && self.steps[a].clock == Clock::Sound { place_end[a] } else { place[a] };
            }
            let mut line =
                Line { op: s.op, args, run: Run::Block, out: [0; 2], wide: s.wide, cell: 0, extra: 0 };
            code.vel |= s.op == Op::Vel;
            code.env |= s.op == Op::Env;
            match s.clock {
                Clock::Never => {
                    let Op::Number(v) = s.op else { unreachable!("numbers are folded") };
                    place[id] = Arg::Number(v.map(f32::from_bits));
                }
                Clock::Note => {
                    let slot = code.note_slots as u16;
                    code.note_slots += 1;
                    line.out = [slot; 2];
                    code.note.push(line);
                    place[id] = Arg::Note(slot);
                }
                Clock::Sound => {
                    if full[id] {
                        line.out = banks.sound.take(s.wide);
                        line.cell = code.cells;
                        code.cells += s.op.cells() * if s.wide { 2 } else { 1 };
                        match s.op {
                            Op::Delay => {
                                line.extra = code.delays.len();
                                let long = self.known(s.args[1]).unwrap_or(MOVING_DELAY);
                                code.delays.push(long.clamp(0.0, LONGEST_DELAY));
                            }
                            Op::Hiss | Op::Harmonics(_) | Op::Drops => {
                                line.extra = code.risers;
                                code.risers += 1;
                                if s.op == Op::Drops {
                                    line.cell = code.pools;
                                    code.pools += 1;
                                }
                            }
                            Op::Metal => {
                                line.cell = code.metals;
                                line.extra = code.risers;
                                code.metals += 1;
                                code.risers += 1;
                            }
                            _ => {}
                        }
                        code.main.push(line);
                        place[id] = Arg::Block(line.out);
                    }
                    if end[id] {
                        let slot = code.end_slots as u16;
                        code.end_slots += 1;
                        if full[id] {
                            line.run = Run::LastOf(place[id]);
                        } else {
                            line.run = Run::End;
                        }
                        line.out = [slot; 2];
                        code.main.push(line);
                        place_end[id] = Arg::End(slot);
                    }
                }
                Clock::Spectrum(j) => {
                    if let Op::K(_) = s.op {
                        place[id] = Arg::Block([0; 2]);
                    } else {
                        line.out = banks.spectra[j as usize].take(s.wide);
                        code.spectra[j as usize].lines.push(line);
                        place[id] = Arg::Block(line.out);
                    }
                }
            }
            // blocks nobody reads after this are free again
            for &a in &s.args[..s.n] {
                if last[a] == id {
                    if let (Arg::Block(b), false) = (place[a], matches!(self.steps[a].op, Op::K(_))) {
                        last[a] = usize::MAX; // (once)
                        match self.steps[a].clock {
                            Clock::Spectrum(j) => banks.spectra[j as usize].give(b),
                            _ => banks.sound.give(b),
                        }
                    }
                }
            }
        }
        for (j, &(loud, phase)) in self.spectra.iter().enumerate() {
            if loud >= n || phase.is_some_and(|id| id >= n) {
                continue;
            }
            code.spectra[j].phased = phase.is_some();
            let mut reads: Vec<u16> = Vec::new();
            let lines = code.spectra[j].lines.iter().flat_map(|l| l.args);
            let direct = [Some(loud), phase].into_iter().flatten().flat_map(|i| [place[i], place_end[i]]);
            for a in lines.chain(direct) {
                if let Arg::End(e) = a {
                    if !reads.contains(&e) {
                        reads.push(e);
                    }
                }
            }
            code.spectra[j].reads = reads;
        }
        code.out = place[root];
        code.blocks = banks.sound.made;
        code.long_blocks = banks.spectra.iter().map(|b| b.made).max().unwrap_or(1);
        code.price = code.estimate();
        code
    }
}

/// The blocks steps write in, handed out and taken back.
struct Bank {
    made: usize,
    free: Vec<u16>,
}

impl Bank {
    fn take(&mut self, two: bool) -> [u16; 2] {
        let mut one = || {
            self.free.pop().unwrap_or_else(|| {
                self.made += 1;
                self.made as u16 - 1
            })
        };
        let a = one();
        [a, if two { one() } else { a }]
    }

    fn give(&mut self, b: [u16; 2]) {
        self.free.push(b[0]);
        if b[1] != b[0] {
            self.free.push(b[1]);
        }
    }
}

struct Banks {
    sound: Bank,
    spectra: Vec<Bank>,
}

impl Banks {
    fn new(spectra: usize) -> Self {
        let bank = |made| Bank { made, free: Vec::new() };
        // (a spectrum's block 0 is k)
        Banks { sound: bank(0), spectra: (0..spectra).map(|_| bank(1)).collect() }
    }
}
