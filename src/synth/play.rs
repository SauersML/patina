// The player: runs a compiled synth block (code.rs), a voice at a time and
// a block at a time.
//
// A block is 32 samples of the song (0.7 ms). If anything in the synth
// makes new overtones (an oscillator, a drive), its steps run on four times
// as many and the result comes down through two half-band filters once, at
// the end of the voice, so nothing folds back and no two parts of a sound
// are late against each other. What has no overtones of its own to lose
// (`harmonics`, `hiss`, `metal`) is made at the song's rate and brought up.
//
// `harmonics` is a stack of sines k = 1, 2, 3 .. on one phase: harmonic k is
// the k-th power of e^(i phase), so each costs one complex multiplication a
// sample, follows any bend of the pitch exactly and ends below the top of
// what can be heard. Its loudness curve is worked out once a block and
// glides across it.
//
// Everything is made in `new`; from then on nothing is allocated.

use super::code::{Arg, Code, Line, Op, Pass, Run, Wave};
use super::drops::{Pool, Rain};
use super::math::{self, pick, sine};
use super::metal::Metal;
use super::{Gesture, Synth};
use crate::gen::{Func, NoiseWalk};
use crate::oscillator::PROGRAM_V;
use crate::physical::{Bend, Gate};
use crate::rng;
use crate::smoothing::flush;
use std::sync::Arc;

pub(super) const BLOCK: usize = 32;
/// The most samples a block has at the fast rate.
const FAST: usize = 4 * BLOCK;
pub(super) const MOST_HARMONICS: usize = 512;
/// As far as one voice goes, whatever its lines do: a little over full scale.
const CEILING: f32 = 4.0;
/// Volts for a sound of 1, so a saw sits beside a synth card's.
const LEVEL_V: f32 = 0.4 * PROGRAM_V;
/// How long a voice takes to leave when its place is needed, s.
const LEAVE_S: f64 = 0.003;
/// A knob's way to where a lane puts it (one pole), s.
const KNOB_S: f64 = 0.008;

/// An argument: one number for the whole block, or one a sample.
#[derive(Clone, Copy)]
enum In<'a> {
    One(f32),
    Many(&'a [f32]),
}

impl In<'_> {
    #[inline(always)]
    fn at(self, i: usize) -> f32 {
        match self {
            In::One(x) => x,
            In::Many(x) => x[i],
        }
    }

    fn last(self) -> f32 {
        match self {
            In::One(x) => x,
            In::Many(x) => x[x.len() - 1],
        }
    }
}

#[inline(always)]
fn map(out: &mut [f32], a: In, f: impl Fn(f32) -> f32) {
    match a {
        In::One(a) => out.fill(f(a)),
        In::Many(a) => out.iter_mut().zip(a).for_each(|(o, &a)| *o = f(a)),
    }
}

#[inline(always)]
fn map2(out: &mut [f32], a: In, b: In, f: impl Fn(f32, f32) -> f32) {
    match (a, b) {
        (a, In::One(b)) => map(out, a, |a| f(a, b)),
        (In::One(a), b) => map(out, b, |b| f(a, b)),
        (In::Many(a), In::Many(b)) => {
            out.iter_mut().zip(a).zip(b).for_each(|((o, &a), &b)| *o = f(a, b));
        }
    }
}

/// One operation of arithmetic over a block.
fn pure(op: Op, out: &mut [f32], a: In, b: In, c: In) {
    let yes = |on: bool| pick(on, 1.0, 0.0);
    match op {
        Op::Neg => map(out, a, |a| -a),
        Op::Not => map(out, a, |a| yes(a == 0.0)),
        Op::Add => map2(out, a, b, |a, b| a + b),
        Op::Sub => map2(out, a, b, |a, b| a - b),
        Op::Mul => map2(out, a, b, |a, b| a * b),
        Op::Div => map2(out, a, b, math::div),
        Op::Mod => map2(out, a, b, math::modulo),
        Op::Less => map2(out, a, b, |a, b| yes(a < b)),
        Op::LessEqual => map2(out, a, b, |a, b| yes(a <= b)),
        Op::Equal => map2(out, a, b, |a, b| yes(a == b)),
        Op::Min => map2(out, a, b, |a, b| pick(b < a, b, a)),
        Op::Max => map2(out, a, b, |a, b| pick(b > a, b, a)),
        Op::Pick => match a {
            In::One(on) => map(out, if on != 0.0 { b } else { c }, |x| x),
            In::Many(on) => {
                map2(out, b, a, |b, on| pick(on != 0.0, b, 0.0));
                let rest = out.iter_mut().zip(on);
                match c {
                    In::One(c) => rest.for_each(|(o, &on)| *o = pick(on != 0.0, *o, c)),
                    In::Many(c) => rest.zip(c).for_each(|((o, &on), &c)| *o = pick(on != 0.0, *o, c)),
                }
            }
        },
        Op::Sine => map(out, a, sine),
        Op::Tri => map(out, a, |a| 1.0 - 4.0 * (math::fract(a) - 0.5).abs()),
        Op::Saw => map(out, a, |a| 2.0 * math::fract(a) - 1.0),
        Op::Square => map2(out, a, b, |a, b| pick(math::fract(a) < b, 1.0, -1.0)),
        Op::Exp2 => map(out, a, math::exp2),
        Op::Log2 => map(out, a, math::log2),
        Op::Sqrt => map(out, a, math::sqrt),
        Op::Tanh => map(out, a, math::tanh),
        Op::Floor => map(out, a, math::floor),
        Op::Abs => map(out, a, f32::abs),
        Op::Slow(Func::Noise) => {
            let mut walk = NoiseWalk::new();
            for (i, o) in out.iter_mut().enumerate() {
                let y = walk.step(a.at(i) as f64, b.at(i) as f64);
                *o = if y.is_finite() { y as f32 } else { 0.0 };
            }
        }
        Op::Slow(f) => map2(out, a, b, |a, b| {
            let v = [a as f64, b as f64, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            // (none of these can fail: only the chaotic systems do)
            let y = crate::gen::call(f, &v, &[], &|i, _| v[i], None).unwrap_or(0.0);
            if y.is_finite() { y as f32 } else { 0.0 }
        }),
        _ => unreachable!("{op:?} is not arithmetic"),
    }
}

/// One operation of arithmetic on numbers.
pub(super) fn once(op: Op, x: [f32; 3]) -> f32 {
    let mut out = [0.0];
    pure(op, &mut out, In::One(x[0]), In::One(x[1]), In::One(x[2]));
    out[0]
}

/// The tape deck's half-band filter (tape::Halfband), both ears and both
/// branches abreast.
#[derive(Clone, Copy, Default)]
struct Half {
    x: [[f32; 4]; 2],
    y: [[f32; 4]; 2],
}

impl Half {
    const C: [[f32; 4]; 2] = [
        [0.079_866_43, 0.283_829_34, 0.079_866_43, 0.283_829_34],
        [0.545_353_65, 0.834_411_89, 0.545_353_65, 0.834_411_89],
    ];

    #[inline(always)]
    fn run(&mut self, mut v: [f32; 4]) -> [f32; 4] {
        for s in 0..2 {
            let mut o = [0.0; 4];
            for l in 0..4 {
                o[l] = Self::C[s][l] * (v[l] - self.y[s][l]) + self.x[s][l];
            }
            self.x[s] = v;
            self.y[s] = o;
            v = o;
        }
        v
    }

    #[inline(always)]
    fn down(&mut self, first: [f32; 2], then: [f32; 2]) -> [f32; 2] {
        let v = self.run([then[0], first[0], then[1], first[1]]);
        [0.5 * (v[0] + v[1]), 0.5 * (v[2] + v[3])]
    }

    #[inline(always)]
    fn up(&mut self, x: [f32; 2]) -> [[f32; 2]; 2] {
        let v = self.run([x[0], x[0], x[1], x[1]]);
        [[v[0], v[2]], [v[1], v[3]]]
    }
}

/// The rates a synth runs at.
#[derive(Clone, Copy)]
struct Rates {
    song: f64,
    /// 1, 2 or 4.
    times: usize,
    fast: f64,
    /// The pole of the output's own high-pass, 5 Hz.
    dc: f32,
    /// What brings the block to the level all of them have.
    level: f32,
    /// What is left of a slide after a block.
    glide: f64,
    /// A sample's share of the way out for a voice whose place is taken, and
    /// what a sample leaves of the last value of one that had no time for it.
    leave: f64,
    tail: f32,
}

/// What a block's first and last moment look like.
#[derive(Clone, Copy)]
struct Now<'a> {
    /// Samples in it.
    n: usize,
    t: f64,
    dt: f64,
    beat: f64,
    since: f64,
    idle: f64,
    /// Beats a (fast) sample.
    step: f64,
    length: f64,
    gate: f32,
    hz: [f64; 2],
    knobs: [&'a [f32]; 2],
    /// The note's very first block, and its own random number.
    first: bool,
    luck: f32,
}

impl Now<'_> {
    /// A moving word's value `i` samples into the block.
    #[inline(always)]
    fn read(&self, op: Op, i: usize) -> f32 {
        let i = i as f64;
        let way = |a: f64, b: f64| a + (b - a) * i / self.n as f64;
        (match op {
            Op::Time => self.t + i * self.dt,
            Op::Beat => self.beat + i * self.step,
            Op::Since => self.since + i * self.step,
            Op::Idle => self.idle + i * self.dt,
            Op::Progress => ((self.t + i * self.dt) / self.length).min(1.0),
            Op::Gate => self.gate as f64,
            Op::Pitch => way(self.hz[0], self.hz[1]),
            Op::Knob(k) => way(self.knobs[0][k as usize] as f64, self.knobs[1][k as usize] as f64),
            _ => unreachable!("{op:?} is not a moving word"),
        }) as f32
    }
}

fn is_moving_word(op: Op) -> bool {
    use Op::*;
    matches!(op, Time | Beat | Since | Idle | Progress | Gate | Pitch | Knob(_))
}

/// Where arguments are read from.
#[derive(Clone, Copy)]
struct Shelf<'a> {
    note: &'a [[f32; 2]],
    end: &'a [[f32; 2]],
    blocks: &'a [Vec<f32>],
    n: usize,
}

impl<'a> Shelf<'a> {
    #[inline(always)]
    fn get(&self, a: Arg, ear: usize) -> In<'a> {
        match a {
            Arg::Number(v) => In::One(v[ear]),
            Arg::Note(i) => In::One(self.note[i as usize][ear]),
            Arg::End(i) => In::One(self.end[i as usize][ear]),
            Arg::Block(b) => In::Many(&self.blocks[b[ear] as usize][..self.n]),
        }
    }
}

/// What one `harmonics` knows from block to block.
struct Loudness {
    /// Each harmonic's loudness per ear, at the block's start and its end.
    from: [Vec<f32>; 2],
    to: [Vec<f32>; 2],
    /// Optional cosine coefficients at both ends of the block. With phase
    /// enabled, `from` and `to` above carry the corresponding sine weights.
    quadrature: Option<[[Vec<f32>; 2]; 2]>,
    /// Harmonics above these are silent.
    n: [usize; 2],
    /// What the curve was worked out from.
    seen: Vec<f32>,
    fresh: bool,
    /// Where each harmonic starts on its circle (cos, sin), for `scatter`.
    start: Vec<[f32; 2]>,
    scatter: f32,
}

/// The working blocks every voice of a synth shares.
struct Desk {
    blocks: Vec<Vec<f32>>,
    /// As long as a spectrum; the first counts 1, 2, 3 ..
    long: Vec<Vec<f32>>,
    end: Vec<[f32; 2]>,
    a: Vec<f32>,
    b: Vec<f32>,
    seen: Vec<f32>,
    /// How many strokes rain at the moment (`drops`).
    crowd: f32,
}

/// A slurred key has its own clock without restarting the synth's `t`.
#[derive(Clone)]
struct Stroke {
    gesture: Arc<Gesture>,
    start: f64,
    length: f64,
}

struct Voice {
    key: u8,
    vel: f32,
    luck: f32,
    held: bool,
    on: bool,
    /// Its place is taken: gone in 3 ms.
    leaving: bool,
    age: u64,
    /// Seconds and beats since the note began, and the song's beat then.
    t: f64,
    since: f64,
    beat: f64,
    length: f64,
    /// The key's pitch, the octaves it still has to slide, a bend, and the
    /// pitch at the end of the last block.
    base: f64,
    slide: f64,
    bend: Bend,
    hz: f64,
    /// The lane alone, so gestures never feed back into its smoothing.
    knobs: [Vec<f32>; 2],
    stroke: Option<Stroke>,
    played: [Vec<f32>; 2],
    note: Vec<[f32; 2]>,
    cells: Vec<f64>,
    tanks: Vec<Vec<f32>>,
    risers: Vec<[Half; 2]>,
    loud: Vec<Loudness>,
    metals: Vec<Metal>,
    pools: Vec<Pool>,
    down: [Half; 2],
    /// The output's own high-pass (5 Hz): last in, last out.
    dc: [[f32; 2]; 2],
    gate: f64,
    /// Every `env` in it has died away.
    rung_out: bool,
    out: [[f32; 2]; BLOCK],
    at: usize,
    /// What it last added to the sound.
    last: [f32; 2],
}

impl Voice {
    fn new(synth: &Synth, r: &Rates) -> Self {
        let code = &synth.code;
        let curve = || std::array::from_fn(|_| vec![0.0; MOST_HARMONICS]);
        Voice {
            key: 0,
            vel: 0.0,
            luck: 0.0,
            held: false,
            on: false,
            leaving: false,
            age: 0,
            t: 0.0,
            since: 0.0,
            beat: 0.0,
            length: 1.0,
            base: 440.0,
            slide: 0.0,
            bend: Bend::default(),
            hz: 440.0,
            knobs: std::array::from_fn(|_| vec![0.0; synth.knobs.len()]),
            stroke: None,
            played: std::array::from_fn(|_| vec![0.0; synth.knobs.len()]),
            note: vec![[0.0; 2]; code.note_slots],
            cells: vec![0.0; code.cells],
            tanks: code.delays.iter().map(|s| vec![0.0; 2 * tank_length(*s, r)]).collect(),
            risers: vec![Default::default(); code.risers],
            loud: code
                .spectra
                .iter()
                .map(|s| Loudness {
                    from: curve(),
                    to: curve(),
                    quadrature: s.phased.then(|| [curve(), curve()]),
                    n: [0; 2],
                    seen: vec![0.0; 2 * s.reads.len() + 2],
                    fresh: true,
                    start: vec![[1.0, 0.0]; MOST_HARMONICS],
                    scatter: 0.0,
                })
                .collect(),
            metals: (0..code.metals).map(|_| Metal::new(r.song)).collect(),
            pools: (0..code.pools).map(|_| Pool::new()).collect(),
            down: Default::default(),
            dc: [[0.0; 2]; 2],
            gate: 0.0,
            rung_out: false,
            out: [[0.0; 2]; BLOCK],
            at: BLOCK,
            last: [0.0; 2],
        }
    }

    /// Begin a note: everything it remembers is forgotten.
    fn start(&mut self, code: &Code, luck: f32, beat_s: f64) {
        self.luck = luck;
        self.held = true;
        self.on = true;
        self.leaving = false;
        self.rung_out = false;
        self.t = 0.0;
        self.since = 0.0;
        self.gate = 0.0;
        self.last = [0.0; 2];
        self.at = BLOCK;
        self.cells.fill(0.0);
        self.risers.fill(Default::default());
        self.down = Default::default();
        self.dc = [[0.0; 2]; 2];
        self.loud.iter_mut().for_each(|l| l.fresh = true);
        for line in &code.note {
            let v: [f32; 2] = std::array::from_fn(|ear| match line.op {
                Op::Vel => self.vel,
                Op::Key => self.key as f32,
                Op::Luck => luck,
                Op::BeatLength => beat_s as f32,
                op => {
                    let shelf = Shelf { note: &self.note, end: &[], blocks: &[], n: 0 };
                    once(op, std::array::from_fn(|i| shelf.get(line.args[i], ear).last()))
                }
            });
            self.note[line.out[0] as usize] = v;
        }
    }

    /// Follow the lane even under an absolute gesture. Only a gestured voice
    /// copies the endpoints; `Now` interpolates them as usual, through release.
    fn turn_knobs(&mut self, goals: &[f32], r: &Rates) {
        let follow = math::fall(BLOCK as f64 / (KNOB_S * r.song)) as f32;
        let [now, next] = &mut self.knobs;
        for ((now, next), &goal) in now.iter_mut().zip(next.iter_mut()).zip(goals) {
            *now = *next;
            *next += (goal - *next) * follow;
            // (the last bit is for a knob on its way to 0)
            if (goal - *next).abs() <= 1e-5 * goal.abs() + 1e-9 {
                *next = goal;
            }
        }
        if let Some(stroke) = &self.stroke {
            let [from, to] = &mut self.played;
            from.copy_from_slice(now);
            to.copy_from_slice(next);
            let t = self.t - stroke.start;
            stroke.gesture.apply(t, stroke.length, from);
            stroke.gesture.apply(t + BLOCK as f64 / r.song, stroke.length, to);
        }
    }

    /// The next block, into `out`.
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, code: &Code, desk: &mut Desk, r: &Rates, goals: &[f32], wheel: f64, step: f64, idle: f64) {
        let n = BLOCK * r.times;
        // where the pitch and the knobs are at the block's end
        let (first, start) = (self.t == 0.0, self.hz);
        self.slide *= r.glide;
        if self.slide.abs() < 1e-6 {
            self.slide = 0.0;
        }
        if self.bend.oct != 0.0 {
            self.bend.x += self.bend.inc * BLOCK as f64;
        }
        self.hz = self.base * octaves(self.slide + self.bend.offset()) * wheel;
        self.turn_knobs(goals, r);
        let knobs = if self.stroke.is_some() { &self.played } else { &self.knobs };
        let now = Now {
            n,
            t: self.t,
            dt: 1.0 / r.fast,
            beat: self.beat + self.since,
            since: self.since,
            idle,
            step: step / r.times as f64,
            length: self.length,
            gate: if self.held { 1.0 } else { 0.0 },
            hz: [if first { self.hz } else { start }, self.hz],
            knobs: [&knobs[0], &knobs[1]],
            first,
            luck: self.luck,
        };
        let mut memory = Memory {
            cells: &mut self.cells,
            tanks: &mut self.tanks,
            risers: &mut self.risers,
            loud: &mut self.loud,
            metals: &mut self.metals,
            pools: &mut self.pools,
        };
        let mut ringing = false;
        for line in &code.main {
            run(line, code, desk, &self.note, &now, r, &mut memory);
            if line.op == Op::Env {
                let ears = if line.wide { 2 } else { 1 };
                ringing |= (0..ears).any(|ear| memory.cells[line.cell + ear * line.op.cells()] > 3e-5);
            }
        }
        self.rung_out = !self.held && !ringing;

        // down to the song's rate, without the standing part
        let shelf = Shelf { note: &self.note, end: &desk.end, blocks: &desk.blocks, n };
        let (left, right) = (shelf.get(code.out, 0), shelf.get(code.out, 1));
        // (a whisper at -360 dB keeps the filters out of the slow numbers)
        let ear = |i: usize| [left.at(i) + 1e-18, right.at(i) + 1e-18];
        let mut sum = 0.0;
        for (i, out) in self.out.iter_mut().enumerate() {
            let x = match r.times {
                4 => {
                    let a = self.down[0].down(ear(4 * i), ear(4 * i + 1));
                    let b = self.down[0].down(ear(4 * i + 2), ear(4 * i + 3));
                    self.down[1].down(a, b)
                }
                2 => self.down[0].down(ear(2 * i), ear(2 * i + 1)),
                _ => ear(i),
            };
            for e in 0..2 {
                // (a sound that has died away ends here at nothing)
                let y = flush(x[e] - self.dc[0][e] + r.dc * self.dc[1][e]);
                self.dc[0][e] = x[e];
                self.dc[1][e] = y;
                out[e] = (y * r.level).clamp(-CEILING, CEILING);
                sum += y;
            }
        }
        // a formula that ran away ends its note, not the song
        if !sum.is_finite() {
            self.out = [[0.0; 2]; BLOCK];
            self.on = false;
        }
        self.t += BLOCK as f64 / r.song;
        self.since += BLOCK as f64 * step;
        self.at = 0;
    }
}

/// What the machines of one voice remember.
struct Memory<'a> {
    cells: &'a mut [f64],
    tanks: &'a mut [Vec<f32>],
    risers: &'a mut [[Half; 2]],
    loud: &'a mut [Loudness],
    metals: &'a mut [Metal],
    pools: &'a mut [Pool],
}

fn tank_length(seconds: f32, r: &Rates) -> usize {
    (seconds as f64 * r.fast) as usize + 3
}

/// One line of the main list.
fn run(line: &Line, code: &Code, desk: &mut Desk, note: &[[f32; 2]], now: &Now, r: &Rates, m: &mut Memory) {
    let ears = if line.wide { 2 } else { 1 };
    if line.run != Run::Block {
        let mut v = [0.0; 2];
        let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
        for ear in 0..ears {
            v[ear] = match line.run {
                Run::LastOf(a) => shelf.get(a, ear).last(),
                _ if is_moving_word(line.op) => now.read(line.op, now.n),
                _ => once(line.op, std::array::from_fn(|i| shelf.get(line.args[i], ear).last())),
            };
        }
        if ears == 1 {
            v[1] = v[0];
        }
        desk.end[line.out[0] as usize] = v;
        return;
    }
    if let Op::Harmonics(_) | Op::Hiss | Op::Metal | Op::Drops = line.op {
        let mut slow = [[0.0; BLOCK]; 2];
        if line.op == Op::Hiss {
            let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
            for ear in 0..ears {
                let which = shelf.get(line.args[0], ear).last();
                hiss(&mut m.cells[line.cell + ear], which, now, line.extra, &mut slow[ear]);
            }
        } else if line.op == Op::Metal {
            let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
            let [hz, lock, hit, _] = line.args.map(|a| shelf.get(a, 0).last());
            let first = now.first.then(|| now.luck.to_bits() ^ line.cell as u32);
            m.metals[line.cell].block(first, hz, lock, hit, &mut slow);
        } else if line.op == Op::Drops {
            let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
            let [hz, burst, rain, top] = line.args.map(|a| shelf.get(a, 0).last());
            let (k, pool) = (Rain { hz, burst, rain, top, crowd: desk.crowd }, &mut m.pools[line.cell]);
            if now.first {
                pool.strike(now.luck, line.extra, k, r.song as f32);
            }
            pool.fill(now.t as f32, k, r.song as f32, &mut slow);
        } else {
            harmonics(line, code, desk, note, now, r, m, &mut slow);
        }
        if ears == 1 {
            slow[1] = slow[0];
        }
        rise(&slow, &mut m.risers[line.extra], r.times, &mut desk.blocks, line.out);
        return;
    }
    for ear in 0..ears {
        // (taken off the shelf while it is written, so the others can be read)
        let mut block = std::mem::take(&mut desk.blocks[line.out[ear] as usize]);
        let out = &mut block[..now.n];
        let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
        let [x, y, z, w] = line.args.map(|a| shelf.get(a, ear));
        let cell = line.cell + ear * line.op.cells();
        match line.op {
            op if is_moving_word(op) => {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = now.read(op, i);
                }
            }
            Op::Osc(wave) => {
                let (phase, step) = (&mut desk.a[..now.n], &mut desk.b[..now.n]);
                oscillator(wave, &mut m.cells[cell], x, y, z, now.dt, phase, step, out);
            }
            Op::Filter(pass) => {
                let (g, a1) = (&mut desk.a[..now.n], &mut desk.b[..now.n]);
                filter(pass, &mut m.cells[cell..cell + 2], x, y, z.last(), now.dt, g, a1, out);
            }
            Op::Ladder => ladder(&mut m.cells[cell..cell + 4], x, y, z, now.dt, &mut desk.a[..now.n], out),
            Op::Smooth => {
                let k = math::fall(now.dt / y.last().max(1e-6) as f64);
                let mut s = if now.first { x.at(0) as f64 } else { m.cells[cell] };
                for (i, o) in out.iter_mut().enumerate() {
                    s += (x.at(i) as f64 + 1e-20 - s) * k;
                    *o = s as f32;
                }
                m.cells[cell] = s;
            }
            Op::Delay => {
                let tank = &mut m.tanks[line.extra];
                let half = tank.len() / 2;
                delay(&mut m.cells[cell], &mut tank[ear * half..(ear + 1) * half], x, y, z.last(), now, out);
            }
            Op::Env => {
                let times = [x.last(), y.last(), z.last(), w.last()].map(|v| v as f64);
                envelope(&mut m.cells[cell..cell + 2], times, now, out);
            }
            Op::Strokes => strokes(&mut m.cells[cell..cell + 2], x, y, now, out),
            Op::Creak => creak(&mut m.cells[cell..cell + 7], x, y.last(), z.last(), now, out),
            Op::Swap => map(out, shelf.get(line.args[0], 1 - ear), |x| x),
            op => pure(op, out, x, y, z),
        }
        desk.blocks[line.out[ear] as usize] = block;
    }
}

/// Bring a block made at the song's rate up to the fast one.
fn rise(slow: &[[f32; BLOCK]; 2], half: &mut [Half; 2], times: usize, blocks: &mut [Vec<f32>], out: [u16; 2]) {
    let mut put = |i: usize, v: [f32; 2]| {
        blocks[out[0] as usize][i] = v[0];
        if out[1] != out[0] {
            blocks[out[1] as usize][i] = v[1];
        }
    };
    for i in 0..BLOCK {
        // (as on the way down: silence must not leave the filters among the
        // denormal numbers)
        let x = [slow[0][i] + 1e-20, slow[1][i] + 1e-20];
        match times {
            1 => put(i, x),
            2 => {
                let [a, b] = half[0].up(x);
                put(2 * i, a);
                put(2 * i + 1, b);
            }
            _ => {
                for (j, y) in half[0].up(x).into_iter().enumerate() {
                    let [a, b] = half[1].up(y);
                    put(4 * i + 2 * j, a);
                    put(4 * i + 2 * j + 1, b);
                }
            }
        }
    }
}

/// White noise, -1 to 1. Each note, each number given and each ear has its
/// own.
fn hiss(cell: &mut f64, which: f32, now: &Now, place: usize, out: &mut [f32]) {
    let mut state = *cell as u32;
    if now.first {
        state = rng::seed(which.to_bits() ^ now.luck.to_bits().rotate_left(9) ^ ((place as u32) << 3));
    }
    for o in out.iter_mut() {
        *o = rng::bipolar(&mut state);
    }
    *cell = state as f64;
}

#[allow(clippy::too_many_arguments)]
fn oscillator(
    wave: Wave,
    cell: &mut f64,
    hz: In,
    push: In,
    duty: In,
    dt: f64,
    phase: &mut [f32],
    step: &mut [f32],
    out: &mut [f32],
) {
    // the phase, kept in -0.5..0.5 turns
    const WHOLE: f64 = 6_755_399_441_055_744.0; // 1.5 * 2^52
    let mut p = *cell;
    for (i, o) in phase.iter_mut().enumerate() {
        *o = p as f32;
        p += hz.at(i) as f64 * dt;
        p -= (p + WHOLE) - WHOLE;
    }
    *cell = p;
    match push {
        In::One(x) if x == 0.0 => {}
        In::One(x) => phase.iter_mut().for_each(|p| *p += x),
        In::Many(x) => phase.iter_mut().zip(x).for_each(|(p, &x)| *p += x),
    }
    let phase = In::Many(phase);
    if wave == Wave::Sine {
        return map(out, phase, sine);
    }
    if wave == Wave::Tri {
        // (its corners fall off fast enough at this rate)
        return map(out, phase, |p| 1.0 - 4.0 * (math::fract(p + 0.25) - 0.5).abs());
    }
    // A step of 2 smeared over the sample before and the one after it
    // (polyBLEP): what `x`, the way through the period, has just passed or
    // is about to.
    let edge = |x: f32, d: f32| {
        let (after, before) = (1.0 - x / d, 1.0 - (1.0 - x) / d);
        let (after, before) = (pick(after > 0.0, after, 0.0), pick(before > 0.0, before, 0.0));
        after * after - before * before
    };
    map(step, hz, |hz| {
        let d = hz.abs() * dt as f32;
        pick(d > 1e-7, d, 1e-7)
    });
    let step = In::Many(step);
    match (wave, duty) {
        (Wave::Saw, _) => map2(out, phase, step, |p, d| {
            let x = math::fract(p + 0.5);
            2.0 * x - 1.0 + edge(x, d)
        }),
        (_, duty) => {
            map2(out, phase, step, |p, d| -edge(math::fract(p), d));
            // the falling edge and the flat parts
            let n = out.len();
            let mut fall = |i: usize, w: f32| {
                let w = w.clamp(0.02, 0.98);
                let x = math::fract(phase.at(i));
                out[i] += pick(x < w, 1.0, -1.0) + edge(math::fract(x + 1.0 - w), step.at(i));
            };
            for i in 0..n {
                fall(i, duty.at(i));
            }
        }
    }
}

/// tan(pi hz / rate) for a filter's cutoff.
#[inline(always)]
fn warp(hz: f32, dt: f32) -> f32 {
    let x = hz * dt;
    let x = 0.5 * pick(x > 0.49, 0.49, pick(x > 1e-5, x, 1e-5));
    sine(x) / sine(x + 0.25)
}

/// Simper's trapezoidal state-variable filter: 12 dB an octave, steady under
/// any sweep. Resonance 0 is flat, 1 whistles; a band's third word is its Q.
#[allow(clippy::too_many_arguments)]
fn filter(pass: Pass, s: &mut [f64], x: In, hz: In, res: f32, dt: f64, g: &mut [f32], a1: &mut [f32], out: &mut [f32]) {
    let k = match pass {
        Pass::Band => 1.0 / res.clamp(0.3, 200.0),
        _ => 1.414 - 1.374 * res.clamp(0.0, 1.0),
    };
    map(g, hz, |hz| warp(hz, dt as f32));
    map(a1, In::Many(g), |g| 1.0 / (1.0 + g * (g + k)));
    let (k, mut s1, mut s2) = (k as f64, s[0], s[1]);
    for (i, o) in out.iter_mut().enumerate() {
        let (g, a1, x) = (g[i] as f64, a1[i] as f64, x.at(i) as f64 + 1e-20);
        let a2 = g * a1;
        let v3 = x - s2;
        let v1 = a1 * s1 + a2 * v3;
        let v2 = s2 + a2 * s1 + g * a2 * v3;
        s1 = 2.0 * v1 - s1;
        s2 = 2.0 * v2 - s2;
        *o = (match pass {
            Pass::Low => v2,
            Pass::Band => k * v1,
            Pass::High => x - k * v1 - v2,
        } + 1e-20) as f32;
    }
    (s[0], s[1]) = (s1, s2);
}

/// Four one-pole stages in a ring, 24 dB an octave, with a soft limit on
/// what goes in: at resonance 1 it sings by itself.
fn ladder(s: &mut [f64], x: In, hz: In, res: In, dt: f64, g: &mut [f32], out: &mut [f32]) {
    map(g, hz, |hz| warp(hz, dt as f32));
    for (i, o) in out.iter_mut().enumerate() {
        let g = g[i] as f64;
        let r = 4.0 * res.at(i).clamp(0.0, 1.05) as f64;
        let open = 1.0 / (1.0 + g);
        let a = g * open;
        // what the four stages would put out of what they hold
        let held = open * (((s[0] * a + s[1]) * a + s[2]) * a + s[3]);
        let u = (x.at(i) as f64 * (1.0 + 0.5 * r) - r * held) / (1.0 + r * a * a * a * a);
        let mut u = 3.0 * math::tanh(u as f32 / 3.0) as f64 + 1e-20;
        for s in s.iter_mut() {
            let v = (u - *s) * a;
            u = v + *s;
            *s = u + v;
        }
        *o = u as f32;
    }
}

/// Strokes a second below which they keep time, and above which each waits
/// the same number of swings, so that together they are a tone.
const IN_TIME_HZ: f64 = 16.0;

/// A beat whose every stroke falls where a swing of `pitch` begins: how many
/// swings ago the last one was. What is made of it (`sine` of it is a drum in
/// tune) starts each stroke where the one before crosses zero, so strokes
/// add up however close they come, and as fast as the pitch they are a note.
fn strokes(s: &mut [f64], rate: In, hz: In, now: &Now, out: &mut [f32]) {
    if now.first {
        s.fill(0.0);
    }
    // swings since the last stroke, and how much of the way to the next is done
    let (mut swings, mut way) = (s[0], s[1]);
    for (i, o) in out.iter_mut().enumerate() {
        *o = swings as f32;
        let (rate, hz) = (rate.at(i).max(0.0) as f64, hz.at(i).max(0.0) as f64);
        let before = swings.floor();
        swings += hz * now.dt;
        way += rate * now.dt;
        // (the swing that begins nearest to the stroke's own moment)
        if swings.floor() > before && way * hz >= hz - 0.5 * rate {
            swings -= swings.floor();
            way = if rate < IN_TIME_HZ { (way - 1.0).clamp(-0.5, 0.5) } else { 0.0 };
        }
    }
    (s[0], s[1]) = (swings, way);
}

/// The longest two plates stick before they slip, s, and how long a slip
/// takes, in seconds and at most in periods.
const STICK_S: f32 = 1.0;
const SLIP_S: f64 = 0.0004;
const SLIP_PERIODS: f64 = 0.2;

/// Two heavy plates that rub. Load comes in evenly, one a period of `hz`,
/// and each slip lets go of all that has come. How much that takes differs
/// from slip to slip: at `lean` 0 as the sizes of earthquakes do, nearly all
/// too small to notice and a few that carry everything; the harder one leans
/// the more alike they are, and at 1 they are equal, one a period: a note.
/// So there are as many slips a second at both ends, nothing speeds up, and
/// what was stored lets go at once when one leans.
fn creak(s: &mut [f64], hz: In, lean: f32, which: f32, now: &Now, out: &mut [f32]) {
    let mut state = s[4] as u32;
    let uneven = 2.0 * power((1.0 - lean).clamp(0.0, 1.0), 2.2) + 0.002;
    // a slip is as large as `draw` (0 to 1) to the power of -uneven, over
    // the mean of that, for draws from `least` up
    let least = 1.0 / (STICK_S * hz.last().abs()).max(4.0);
    let mean = match (1.0 - uneven).abs() {
        x if x > 1e-3 => (1.0 - power(least, 1.0 - uneven)) / ((1.0 - uneven) * (1.0 - least)),
        _ => -std::f32::consts::LN_2 * math::log2(least) / (1.0 - least),
    };
    let size = |draw: f64| (power(least + (1.0 - least) * draw as f32, -uneven) / mean) as f64;
    // iron gives: sixty times the load is eight times the force
    let force = |load: f64| {
        let give = (1.0 + load / 3.0).sqrt();
        2.0 * load / (give * give.sqrt())
    };
    if now.first {
        state = rng::seed(which.to_bits() ^ now.luck.to_bits().rotate_left(11));
        // (a note begins with a slip, the heavier the less one leans)
        let stored = 1.0 + 5.0 * uneven as f64;
        s.copy_from_slice(&[stored, rng::unipolar(&mut state) as f64, 0.0, 1.0, 0.0, 0.0, force(stored)]);
    }
    let [mut load, mut draw, mut slip, mut gone, _, mut ahead, mut rest] = *<&[f64; 7]>::try_from(&*s).unwrap();
    // nearly even, a slip makes up for the ones before, so the count is exact
    let owes = |ahead: f64| if uneven < 0.5 { (0.5 * ahead).clamp(-0.4, 0.4) } else { 0.0 };
    let mut goal = if now.first { 0.0 } else { size(draw) - owes(ahead) };
    // what is left of a slip: it starts and ends gently, so that nothing folds
    let left = |gone: f64| (1.0 - gone) * (1.0 - gone) * (1.0 + 2.0 * gone);
    // under 20 Hz it is only air
    let air = std::f64::consts::TAU * 20.0 * now.dt;
    for (i, o) in out.iter_mut().enumerate() {
        let step = hz.at(i).abs() as f64 * now.dt;
        let fall = (now.dt / SLIP_S).max(step / SLIP_PERIODS);
        load += step;
        gone = (gone + fall).min(1.0);
        if load >= goal {
            // (it began between this sample and the one before)
            let since = (load - goal).min(step);
            load -= since;
            slip = slip * left(gone) + force(load);
            gone = if step > 0.0 { (fall * since / step).min(1.0) } else { 0.0 };
            ahead = if uneven < 0.5 && load < 3.0 { ahead + load - 1.0 } else { 0.0 };
            load = since;
            // (never far from the last one: slips of a kind come together)
            draw = (draw + 0.9 * (rng::unipolar(&mut state) as f64 - 0.5)).abs();
            draw = draw.min(2.0 - draw);
            goal = size(draw) - owes(ahead);
        }
        let x = force(load) + slip * left(gone);
        rest += (x - rest) * air;
        *o = (x - rest) as f32;
    }
    s.copy_from_slice(&[load, draw, slip, gone, state as f64, ahead, rest]);
}

/// x to the power of y, for x over 0.
fn power(x: f32, y: f32) -> f32 {
    if x > 0.0 { math::exp2(math::log2(x) * y) } else { 0.0 }
}

fn delay(cell: &mut f64, tank: &mut [f32], x: In, time: In, back: f32, now: &Now, out: &mut [f32]) {
    let back = back.clamp(-0.999, 0.999);
    let mut w = *cell as usize;
    // (what was written before this note doesn't count)
    let age = (now.t / now.dt).round() as f32;
    let most = (tank.len() - 2) as f32;
    let rate = (1.0 / now.dt) as f32;
    for (i, o) in out.iter_mut().enumerate() {
        let d = time.at(i) * rate;
        let d = pick(d > most, most, pick(d > 1.0, d, 1.0));
        let whole = d as usize;
        let part = d - whole as f32;
        let read = |back: usize| {
            let at = if w >= back { w - back } else { w + tank.len() - back };
            pick(back as f32 <= age + i as f32, tank[at], 0.0)
        };
        let y = read(whole) + (read(whole + 1) - read(whole)) * part;
        tank[w] = x.at(i) + back * y + 1e-20;
        w = if w + 1 == tank.len() { 0 } else { w + 1 };
        *o = y;
    }
    *cell = w as f64;
}

/// Attack in a straight line; decay and release are 1 % away from where they
/// go after their time.
fn envelope(s: &mut [f64], [attack, decay, sustain, release]: [f64; 4], now: &Now, out: &mut [f32]) {
    let toward = |time: f64| math::fall(4.6 * now.dt / time.max(1e-4));
    let release = release.min(super::LONGEST_RELEASE as f64);
    let (up, down, off) = (now.dt / attack.max(1e-4), toward(decay), toward(release));
    let sustain = sustain.clamp(0.0, 1.0);
    let (mut level, mut fell) = (s[0], s[1] != 0.0);
    for o in out.iter_mut() {
        *o = level as f32;
        if now.gate == 0.0 {
            level -= level * off;
        } else if fell {
            level += (sustain - level) * down;
        } else {
            level += up;
            if level >= 1.0 {
                (level, fell) = (1.0, true);
            }
        }
    }
    (s[0], s[1]) = (if level < 1e-9 { 0.0 } else { level }, fell as u8 as f64);
}

const RAMP: [f32; BLOCK] = {
    let mut r = [0.0; BLOCK];
    let mut i = 0;
    while i < BLOCK {
        r[i] = (i + 1) as f32 / BLOCK as f32;
        i += 1;
    }
    r
};

#[allow(clippy::too_many_arguments)]
fn harmonics(
    line: &Line,
    code: &Code,
    desk: &mut Desk,
    note: &[[f32; 2]],
    now: &Now,
    r: &Rates,
    m: &mut Memory,
    out: &mut [[f32; BLOCK]; 2],
) {
    let Op::Harmonics(j) = line.op else { unreachable!() };
    let (spectrum, l) = (&code.spectra[j as usize], &mut m.loud[j as usize]);
    let ears = if line.wide { 2 } else { 1 };
    let shelf = Shelf { note, end: &desk.end, blocks: &desk.blocks, n: now.n };
    let two_pitches = matches!(line.args[0], Arg::Block([a, b]) if a != b)
        || matches!(line.args[0], Arg::Number([a, b]) if a != b)
        || matches!(line.args[0], Arg::Note(_)) && shelf.get(line.args[0], 0).last() != shelf.get(line.args[0], 1).last();

    // e^(i phase) at every sample of the song's rate
    let mut hz_end = [0.0f32; 2];
    let mut turn = [[[0.0f32; BLOCK]; 2]; 2];
    let pitches = if two_pitches { 2 } else { 1 };
    for ear in 0..pitches {
        let hz = shelf.get(line.args[0], ear);
        let mut p = if now.first { 0.0 } else { m.cells[line.cell + ear] };
        let mut phase = [0.0f32; BLOCK];
        for (i, o) in phase.iter_mut().enumerate() {
            *o = p as f32;
            let hz: f32 = (0..r.times).map(|q| hz.at(i * r.times + q)).sum();
            p += hz as f64 * now.dt;
            p -= p.round();
        }
        m.cells[line.cell + ear] = p;
        map(&mut turn[ear][0], In::Many(&phase), |p| sine(p + 0.25));
        map(&mut turn[ear][1], In::Many(&phase), sine);
        hz_end[ear] = hz.last().abs().max(1.0);
    }
    if !two_pitches {
        hz_end[1] = hz_end[0];
        turn[1] = turn[0];
    }

    // the loudness curve at the block's end, unless nothing it reads moved
    let reads = 2 * spectrum.reads.len();
    for (v, &e) in desk.seen.chunks_mut(2).zip(&spectrum.reads) {
        v.copy_from_slice(&desk.end[e as usize]);
    }
    desk.seen[reads..reads + 2].copy_from_slice(&hz_end);
    let seen = &desk.seen[..reads + 2];
    if !l.fresh && l.seen == seen {
        for ear in 0..ears {
            l.from[ear].copy_from_slice(&l.to[ear]);
            if let Some([from, to]) = &mut l.quadrature {
                from[ear].copy_from_slice(&to[ear]);
            }
        }
        l.n[0] = l.n[1];
    } else {
        l.seen.copy_from_slice(seen);
        std::mem::swap(&mut l.from, &mut l.to);
        l.n[0] = l.n[1];
        // up to where the ear and the song's rate end
        let top = 0.46 * r.song as f32;
        let n = ((top / hz_end[0].min(hz_end[1])) as usize).clamp(1, MOST_HARMONICS);
        for s in &spectrum.lines {
            let both = if s.wide { 2 } else { 1 };
            for ear in 0..both {
                let mut block = std::mem::take(&mut desk.long[s.out[ear] as usize]);
                let shelf = Shelf { note, end: &desk.end, blocks: &desk.long, n };
                let [x, y, z, _] = s.args.map(|a| shelf.get(a, ear));
                pure(s.op, &mut block[..n], x, y, z);
                desk.long[s.out[ear] as usize] = block;
            }
        }
        let shelf = Shelf { note, end: &desk.end, blocks: &desk.long, n };
        let mut power = 0.0;
        for ear in 0..ears {
            let loud = shelf.get(line.args[1], ear);
            let to = &mut l.to[ear];
            // the last of them fade in and out as the pitch moves
            let (hz, fade) = (hz_end[ear], 1.0 / (0.03 * r.song as f32));
            map2(&mut to[..n], loud, In::Many(&desk.long[0][..n]), |a, k| {
                let room = (top - k * hz) * fade;
                a * pick(room > 1.0, 1.0, pick(room > 0.0, room, 0.0))
            });
            to[n..].fill(0.0);
            power += to[..n].iter().map(|a| a * a).sum::<f32>() / ears as f32;
        }
        // as strong as one full sine, whatever the curve
        let scale = if power > 1e-20 { 1.0 / power.sqrt() } else { 0.0 };
        for to in &mut l.to[..ears] {
            // (what nobody can hear is nothing, before it gets among the denormal numbers)
            to[..n].iter_mut().for_each(|a| *a = pick((*a * scale).abs() > 1e-12, *a * scale, 0.0));
        }
        // Normalize amplitude before splitting it into sine and cosine.
        // Interpolating these signed coefficients is continuous through a
        // 2π wrap, a silent partial, or a partial entering at the band edge.
        if let Some(q) = &mut l.quadrature {
            q.swap(0, 1);
            let [previous, next] = q;
            for ear in 0..ears {
                let radians = shelf.get(line.args[3], ear);
                for k in 0..n {
                    let turns = radians.at(k) / std::f32::consts::TAU;
                    let turns = if turns.is_finite() { turns.fract() } else { 0.0 };
                    let a = l.to[ear][k];
                    next[ear][k] = flush(a * sine(turns));
                    l.to[ear][k] = flush(a * sine(turns + 0.25));
                }
                next[ear][n..].fill(0.0);
                if l.fresh {
                    previous[ear].copy_from_slice(&next[ear]);
                }
            }
        }
        l.n[1] = n;
        if l.fresh {
            for ear in 0..ears {
                l.from[ear].copy_from_slice(&l.to[ear]);
            }
            l.n[0] = n;
        }
    }

    // where each harmonic starts on its circle
    let scatter = Shelf { note, end: &desk.end, blocks: &[], n: 0 }.get(line.args[2], 0).last();
    if scatter != l.scatter {
        l.scatter = scatter;
        let mut state = rng::seed(5);
        for s in &mut l.start {
            let p = scatter * rng::unipolar(&mut state);
            *s = [sine(p + 0.25), sine(p)];
        }
    }
    l.fresh = false;
    let n = l.n[0].max(l.n[1]);
    let [left, right] = out;
    let start = &l.start[..n];
    if let Some([previous, next]) = &l.quadrature {
        for (ear, dst) in [left, right].into_iter().take(ears).enumerate() {
            stack_phased(&turn[ear], start, [&l.from[ear], &l.to[ear]], [&previous[ear], &next[ear]], dst);
        }
    } else if ears == 1 {
        stack(&turn[0], start, [(&l.from[0], &l.to[0])], [left]);
    } else if two_pitches {
        stack(&turn[0], start, [(&l.from[0], &l.to[0])], [left]);
        stack(&turn[1], start, [(&l.from[1], &l.to[1])], [right]);
    } else {
        stack(&turn[0], start, [(&l.from[0], &l.to[0]), (&l.from[1], &l.to[1])], [left, right]);
    }
}

/// One complex rotation per partial, independent of its written phase.
/// Rotate the endpoints by the same legacy scatter before the inner loop.
fn stack_phased(
    turn: &[[f32; BLOCK]; 2],
    start: &[[f32; 2]],
    sin: [&[f32]; 2],
    cos: [&[f32]; 2],
    out: &mut [f32; BLOCK],
) {
    let [re, im] = turn;
    let (mut x, mut y) = ([1.0f32; BLOCK], [0.0f32; BLOCK]);
    out.fill(0.0);
    for (k, &[c, s]) in start.iter().enumerate() {
        let [a, b] = [0, 1].map(|i| [sin[i][k] * c - cos[i][k] * s, sin[i][k] * s + cos[i][k] * c]);
        for i in 0..BLOCK {
            let next = x[i] * re[i] - y[i] * im[i];
            y[i] = x[i] * im[i] + y[i] * re[i];
            x[i] = next;
            out[i] += (a[0] + (b[0] - a[0]) * RAMP[i]) * y[i] + (a[1] + (b[1] - a[1]) * RAMP[i]) * x[i];
        }
    }
}

/// Add up the harmonics of one phase, for one ear or two.
fn stack<const E: usize>(
    turn: &[[f32; BLOCK]; 2],
    start: &[[f32; 2]],
    loud: [(&Vec<f32>, &Vec<f32>); E],
    out: [&mut [f32; BLOCK]; E],
) {
    let [re, im] = turn;
    let (mut x, mut y) = ([1.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut sum = [[0.0f32; BLOCK]; E];
    for (k, &[c, s]) in start.iter().enumerate() {
        let a: [f32; E] = std::array::from_fn(|e| loud[e].0[k]);
        let d: [f32; E] = std::array::from_fn(|e| loud[e].1[k] - a[e]);
        for i in 0..BLOCK {
            let next = x[i] * re[i] - y[i] * im[i];
            y[i] = x[i] * im[i] + y[i] * re[i];
            x[i] = next;
        }
        for e in 0..E {
            for i in 0..BLOCK {
                sum[e][i] += (a[e] + d[e] * RAMP[i]) * (y[i] * c + x[i] * s);
            }
        }
    }
    for (out, sum) in out.into_iter().zip(sum) {
        *out = sum;
    }
}

/// A pitch `x` octaves up, as a factor; and how many octaves a factor is.
fn octaves(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    math::exp2(x as f32) as f64
}

fn octaves_up(ratio: f64) -> f64 {
    math::log2(ratio as f32) as f64
}

/// How strong a freshly made synth is: the loudest twentieth of a second (rms,
/// both ears) of a C2 and a C4 played to nobody, for half a second or for as
/// long as they go on swelling. None if one of them broke off, 0 if there is
/// nothing to hear.
pub(super) fn strength(synth: &Arc<Synth>) -> Option<f32> {
    const RATE: usize = 48_000;
    const MOST: usize = 80; // 4 s
    let mut both = 1.0;
    for (key, hz) in [(36, 65.406), (60, 261.626)] {
        let mut s = SynthInstrument::new(synth.clone(), RATE as f32);
        // (how slowly a note opens belongs to the track, not to the sound)
        s.set_gate(Gate { attack: 0.0, release: 0.1 });
        s.set_length(0.5);
        s.note_on(key, hz, 1.0);
        let mut loudest = [0.0f32; MOST + 1];
        let mut i = 0;
        while i < 10 || (i < MOST && loudest[i] > 1.05 * loudest[i - 5]) {
            let mut power = 0.0;
            for _ in 0..RATE / 20 {
                let (l, r) = s.render();
                power += l * l + r * r;
            }
            loudest[i + 1] = loudest[i].max((power / (RATE / 10) as f32).sqrt());
            i += 1;
        }
        if s.active_voices() == 0 {
            return None;
        }
        both *= loudest[i];
    }
    Some(both.sqrt() / (LEVEL_V * synth.level))
}

/// A `synth NAME` block with a keyboard in front of it.
pub struct SynthInstrument {
    synth: Arc<Synth>,
    rates: Rates,
    voices: Vec<Voice>,
    desk: Desk,
    /// Where the lanes and hands have put the knobs.
    goals: Vec<f32>,
    /// A sample's share of the way up when a note opens, and down when it
    /// closes.
    up: f64,
    down: f64,
    /// The last value of voices that were cut off, dying away.
    tail: [f32; 2],
    /// The song's beat now (as last told), and beats a sample.
    beat: f64,
    step: f64,
    /// The next note's length, s, when the song knows it.
    length: Option<f64>,
    gesture: Option<Arc<Gesture>>,
    last_hz: Option<f64>,
    /// Samples since the last key.
    idle: u64,
    /// The player's pitch wheel, a ratio on every note.
    wheel: f64,
    /// With one voice: the keys held down, the newest last.
    keys: Vec<(u8, f64, Option<Stroke>)>,
    count: u64,
    /// Samples since the strokes that rain were last counted.
    turn: usize,
}

impl SynthInstrument {
    pub fn new(synth: Arc<Synth>, sr: f32) -> Self {
        let song = sr as f64;
        let times = match synth.code.folds {
            true if song < 50_000.0 => 4,
            true if song < 100_000.0 => 2,
            _ => 1,
        };
        let dc = (1.0 - math::fall(std::f64::consts::TAU * 5.0 / song)) as f32;
        let left = |after: f64| 1.0 - math::fall(after);
        let rates = Rates {
            song,
            times,
            fast: song * times as f64,
            dc,
            level: synth.level,
            // (1 % of the way left after `glide` seconds)
            glide: if synth.glide > 0.0 { left(4.6 * BLOCK as f64 / (synth.glide as f64 * song)) } else { 0.0 },
            leave: 1.0 / (LEAVE_S * song),
            tail: left(3.0 / (LEAVE_S * song)) as f32,
        };
        let gate = Gate { attack: synth.attack, release: synth.release };
        let code = &synth.code;
        let most_read = code.spectra.iter().map(|s| 2 * s.reads.len() + 2).max().unwrap_or(0);
        let mut long = vec![vec![0.0; MOST_HARMONICS]; code.long_blocks];
        for (k, x) in long[0].iter_mut().enumerate() {
            *x = (k + 1) as f32;
        }
        let desk = Desk {
            blocks: vec![vec![0.0; FAST]; code.blocks],
            long,
            end: vec![[0.0; 2]; code.end_slots],
            a: vec![0.0; FAST],
            b: vec![0.0; FAST],
            seen: vec![0.0; most_read],
            crowd: 1.0,
        };
        let mut instrument = SynthInstrument {
            // two more than play, for the ones on their way out
            voices: (0..synth.voices + 2).map(|_| Voice::new(&synth, &rates)).collect(),
            goals: synth.knobs.iter().map(|k| k.value).collect(),
            up: 1.0,
            down: 1.0,
            tail: [0.0; 2],
            desk,
            rates,
            beat: 0.0,
            step: 2.0 / song,
            length: None,
            gesture: None,
            last_hz: None,
            idle: 0,
            wheel: 1.0,
            keys: Vec::with_capacity(if synth.voices == 1 { 128 } else { 0 }),
            count: 0,
            turn: 0,
            synth,
        };
        instrument.set_gate(gate);
        instrument
    }

    pub fn synth(&self) -> &Synth {
        &self.synth
    }

    /// Turn knob `i` (a lane, a hand).
    pub fn set_knob(&mut self, i: usize, v: f32) -> bool {
        let (Some(goal), Some(k)) = (self.goals.get_mut(i), self.synth.knobs.get(i)) else {
            return false;
        };
        *goal = v.clamp(k.lo, k.hi);
        true
    }

    /// Where the player's pitch wheel is, as a ratio: 1 at rest.
    pub fn set_wheel(&mut self, ratio: f64) {
        self.wheel = ratio;
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.up = 1.0 / (gate.attack.max(1e-5) as f64 * self.rates.song);
        self.down = 1.0 / (gate.release.max(0.002) as f64 * self.rates.song);
    }

    /// The song's beat at this sample, and beats a sample.
    pub fn set_clock(&mut self, beat: f64, step: f64) {
        self.beat = beat;
        self.step = step;
    }

    /// How long the next note is written, s.
    pub fn set_length(&mut self, seconds: f64) {
        self.length = Some(seconds);
    }

    /// For the next note only. Key-up leaves the gesture on its ringing voice.
    pub(crate) fn set_gesture(&mut self, gesture: Option<Arc<Gesture>>) {
        self.gesture = gesture;
    }

    /// A panic: every key up, and what sounds is gone in 3 ms, however long
    /// it would ring.
    pub fn stop(&mut self) {
        self.keys.clear();
        for v in self.voices.iter_mut().filter(|v| v.on) {
            (v.held, v.leaving) = (false, true);
        }
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        // (rounded, so that every machine means the same pitch)
        let hz = hz as f32 as f64;
        let beat_s = 1.0 / (self.step * self.rates.song);
        let length = self.length.take().unwrap_or(beat_s).max(1e-3);
        let mut stroke = self.gesture.take().map(|gesture| Stroke { gesture, start: 0.0, length });
        self.idle = 0;
        self.keys.retain(|k| k.0 != key);
        if self.synth.voices == 1 {
            // A slur changes pitch and gesture at the next block, not the
            // envelope or `progress`. Keep each held key's original start.
            let held = self.voices.iter_mut().find(|v| v.on && v.held && !v.leaving);
            if let (Some(v), Some(s)) = (&held, &mut stroke) {
                s.start = v.t;
            }
            if self.keys.len() < 128 {
                self.keys.push((key, hz, stroke.clone()));
            }
            if let Some(v) = held {
                v.stroke = stroke;
                v.slide += v.bend.offset() + octaves_up(v.base / hz);
                v.bend = Bend::default();
                (v.key, v.base) = (key, hz);
                self.last_hz = Some(hz);
                return;
            }
        }
        self.count += 1;
        // the same key again takes over from itself (not from its rain); a full
        // house loses its oldest, those already let go first
        let rains = self.synth.code.pools > 0;
        for v in self.voices.iter_mut().filter(|v| v.on && v.key == key && !rains) {
            v.leaving = true;
        }
        let playing = |v: &Voice| v.on && !v.leaving;
        if self.voices.iter().filter(|v| playing(v)).count() >= self.synth.voices {
            if let Some(v) = self.voices.iter_mut().filter(|v| playing(v)).min_by_key(|v| (v.held, v.age)) {
                v.leaving = true;
            }
        }
        let quiet = |v: &Voice| if v.on { v.gate } else { -1.0 };
        let v = self
            .voices
            .iter_mut()
            .filter(|v| !v.on || v.leaving)
            .min_by(|a, b| quiet(a).total_cmp(&quiet(b)))
            .expect("two voices more than play");
        if v.on {
            // cut off in the middle: what it was at dies away without it
            self.tail = [self.tail[0] + v.last[0], self.tail[1] + v.last[1]];
        }
        v.key = key;
        v.vel = vel.clamp(0.0, 1.0);
        v.age = self.count;
        v.base = hz;
        v.bend = Bend::default();
        v.slide = match self.last_hz {
            Some(last) if self.synth.glide > 0.0 => octaves_up(last / hz),
            _ => 0.0,
        };
        v.hz = hz * octaves(v.slide);
        v.beat = self.beat;
        v.length = length;
        v.stroke = stroke;
        for k in &mut v.knobs {
            k.copy_from_slice(&self.goals);
        }
        // (whole numbers small enough to stay exact)
        let luck = (rng::seed(self.count as u32) >> 12) as f32;
        v.start(&self.synth.code, luck, beat_s);
        self.last_hz = Some(hz);
    }

    pub fn note_off(&mut self, key: u8) {
        self.keys.retain(|k| k.0 != key);
        for v in self.voices.iter_mut().filter(|v| v.on && v.held && v.key == key) {
            // Back to the key still down, as if its gesture had kept running.
            match self.keys.last() {
                Some(&(key, hz, ref stroke)) if self.synth.voices == 1 => {
                    v.stroke = stroke.clone();
                    v.slide += v.bend.offset() + octaves_up(v.base / hz);
                    v.bend = Bend::default();
                    (v.key, v.base) = (key, hz);
                    self.last_hz = Some(hz);
                }
                _ => v.held = false,
            }
        }
    }

    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        let sr = self.rates.song;
        for v in self.voices.iter_mut().filter(|v| v.held && !v.leaving && v.key == key) {
            v.base *= octaves(v.bend.offset());
            v.bend = Bend {
                oct: semitones as f64 / 12.0,
                x: 0.0,
                inc: 1.0 / (seconds.max(1e-3) as f64 * sr),
                power: power as f64,
            };
        }
    }

    /// One stereo sample, volts.
    pub fn render(&mut self) -> (f32, f32) {
        let code = &self.synth.code;
        let idle = self.idle as f64 / self.rates.song;
        self.idle += 1;
        if code.pools > 0 {
            if self.turn == 0 {
                let raining = |v: &Voice| v.pools.iter().map(|p| p.falling).sum::<f32>();
                self.desk.crowd = self.voices.iter().filter(|v| v.on).map(raining).sum();
            }
            self.turn = (self.turn + 1) % BLOCK;
        }
        let mut sum = self.tail;
        self.tail = self.tail.map(|x| flush(x * self.rates.tail));
        for v in self.voices.iter_mut().filter(|v| v.on) {
            if v.at == BLOCK {
                v.block(code, &mut self.desk, &self.rates, &self.goals, self.wheel, self.step, idle);
            }
            let x = v.out[v.at];
            v.at += 1;
            if v.leaving {
                v.gate -= self.rates.leave;
            } else if v.held || (code.env && !v.rung_out) {
                v.gate = (v.gate + self.up).min(1.0);
            } else {
                v.gate -= self.down;
            }
            if v.gate <= 0.0 {
                v.gate = 0.0;
                v.on = false;
                continue;
            }
            let g = v.gate as f32 * if code.vel { 1.0 } else { v.vel };
            v.last = [x[0] * g, x[1] * g];
            sum = [sum[0] + v.last[0], sum[1] + v.last[1]];
        }
        (sum[0] * LEVEL_V, sum[1] * LEVEL_V)
    }

    /// Voices that sound; what is left of those cut off counts as one more.
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count() + (self.tail != [0.0; 2]) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(voices: usize) -> SynthInstrument {
        let text = format!("synth it\nvoices = {voices}\nloud = 1 0..1\nout = sine(pitch)*loud\n");
        let found = crate::synth::Blocks::read(&text, &[]).unwrap();
        SynthInstrument::new(found.get("it").unwrap().clone(), 48_000.0)
    }

    #[test]
    fn gesture_stays_on_its_voice_through_release() {
        let (mut s, mut plain) = (player(3), player(3));
        s.set_length(0.01);
        s.set_gesture(Some(Arc::new(Gesture::fixed(0, 0.0))));
        s.note_on(45, 110.0, 1.0);
        for _ in 0..240 {
            assert!(s.render().0.abs() < 1e-12);
        }
        // The next note plays normally, even while the first one rings out.
        s.note_on(52, 165.0, 1.0);
        plain.note_on(52, 165.0, 1.0);
        let mut peak = 0.0f32;
        for i in 0..480 {
            if i == 240 {
                s.note_off(45);
            }
            let x = plain.render().0;
            peak = peak.max(x.abs());
            assert!((s.render().0 - x).abs() < 1e-12);
        }
        assert!(peak > 1e-5);
        assert_eq!(s.active_voices(), 2);
    }

    #[test]
    fn slur_changes_gesture_not_the_lane_or_voice_clock() {
        let mut s = player(1);
        s.set_gesture(Some(Arc::new(Gesture::fixed(0, 0.25))));
        s.note_on(45, 110.0, 1.0);
        s.set_knob(0, 0.0);
        for _ in 0..BLOCK {
            s.render();
        }
        let i = s.voices.iter().position(|v| v.held).unwrap();
        let lane = s.voices[i].knobs[1][0];
        assert!(lane > 0.25 && lane < 1.0);
        s.note_on(52, 165.0, 1.0);
        for _ in 0..BLOCK {
            s.render();
        }
        assert!(s.voices[i].stroke.is_none());
        assert_eq!(s.voices[i].knobs[0][0], lane);
        s.note_off(52);
        s.render();
        let v = &s.voices[i];
        assert_eq!(v.stroke.as_ref().unwrap().start, 0.0);
        assert_eq!(v.played[1][0], 0.25);
        assert!(v.t > 2.0 * BLOCK as f64 / s.rates.song);
    }

    /// A sound that has died away and a knob turned to 0 end at nothing. On
    /// the way there nothing that remembers may stop among the denormal
    /// numbers, which take a processor many times as long.
    #[test]
    fn what_dies_away_is_gone() {
        for lines in [
            "loud = 1 0..1\nout = saw(pitch)*loud*smooth(t < 50ms, 20ms)",
            "out = smooth(saw(pitch)*(t < 50ms), 1ms)",
            // (the drive makes it run fast, so that `harmonics` has a way up)
            "out = harmonics(pitch, (t < 50ms)/k) | drive(2)",
            "out = delay(saw(pitch)*(t < 50ms), 3ms, 0.5) | lowpass(900hz, 0.3)",
            "out = saw(pitch)*(t < 50ms) | ladder(900hz, 0.5)",
        ] {
            let found = crate::synth::Blocks::read(&format!("synth it\n{lines}\n"), &[]).unwrap();
            let mut s = SynthInstrument::new(found.get("it").unwrap().clone(), 48_000.0);
            assert_eq!(s.rates.times, 4, "{lines}");
            s.note_on(45, 110.0, 1.0);
            let slow = |x: &f32| x.is_subnormal();
            for i in 0..4 * 48_000 {
                if i == 4800 {
                    s.set_knob(0, 0.0);
                }
                let (l, r) = s.render();
                assert!(!slow(&l) && !slow(&r), "the sound, {i} samples in: {lines}");
                if i % BLOCK != 0 {
                    continue;
                }
                assert!(!s.desk.blocks.iter().flatten().any(slow), "a step, {i} samples in: {lines}");
                for v in s.voices.iter().filter(|v| v.on) {
                    let mut halves = v.risers.iter().flatten().chain(&v.down);
                    assert!(!v.cells.iter().any(|x| x.is_subnormal()), "a memory, {i} samples in: {lines}");
                    assert!(!v.tanks.iter().flatten().any(slow), "a delay, {i} samples in: {lines}");
                    assert!(
                        !halves.any(|h| h.x.iter().chain(&h.y).flatten().any(slow)),
                        "a half-band filter, {i} samples in: {lines}"
                    );
                    assert!(!v.knobs.iter().flatten().any(slow), "a knob, {i} samples in: {lines}");
                    assert!(!v.dc.iter().flatten().any(slow), "the high-pass, {i} samples in: {lines}");
                }
            }
            assert_eq!(s.render(), (0.0, 0.0), "{lines}");
        }
    }
}
