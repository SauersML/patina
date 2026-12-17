// The growl (`track NAME growl`): a throat with nobody around it. Air goes
// through three things in a row, as it does in a singer who growls:
//
//   glottis        a pulse of air for every period of the note
//   upper folds    a second pair above it, slack and heavy, that the pulses
//                  knock about: it opens and shuts at a rate of its own
//   throat, mouth  a tube whose resonances walk from vowel to vowel, and lips
//                  that let more or less of it out
//
// The rough edge is made in the middle one, by a multiplication; nothing is
// distorted afterwards, and nothing folds back: the pulse is read from tables
// that hold only the partials there is room for, and the folds move slowly.
//
// The upper folds are what keeps it alive. Singers who growl swing them in step
// with the voice, often at half its rate, and sometimes they lose the step
// (Sakakibara, Fuks, Imagawa and Tayama 2004, "Growl voice in ethnic and pop
// styles"). Here they are a phase that turns at a rate of its own, and once a
// period, as the glottis snaps shut, the pulse from below knocks it towards
// open, by how far it is from there just then:
//
//   turn' = turn + own rate / note - K / 2 pi * sin(2 pi turn)
//
// That is the circle map, the textbook case of one thing knocked about by
// another. It falls into step at simple ratios (1/2, 1/3, 2/3), drifts between
// them, and a bend takes it from one to the next. (At 1 it would be in step with
// every period, and no growl: see KEEP_UP.) Far below the note it stops,
// open: high notes come out clean, as they do from a throat.
//
// Where every number comes from is said beside it. Nothing in here was fitted
// to a recording or taken from another synthesizer's patch.

use std::f64::consts::{PI, SQRT_2, TAU};
use std::sync::OnceLock;

use crate::oscillator::PROGRAM_V;
use crate::physical::{Bend, Gate};
use crate::rng::{seed, Rng};
use crate::song::Param;
use crate::vox::{Phoneme, B4, F4};

/// As many as the additive voice has.
const VOICES: usize = 8;
/// Samples between two looks at the knobs, the tongue and the bend: a third
/// of a millisecond at 48 kHz. The filters ramp from one to the next.
const BLOCK: usize = 16;

/// Volts on the bus per unit of the pulse's height, set so that a held low
/// note sits with a synth card's saw at the same velocity (measured: with half
/// of this it was 5.9 dB under it; song/tests.rs holds it there).
const GROWL_V: f32 = 0.6 * PROGRAM_V;

// -- The glottis ------------------------------------------------------------

/// The share of a period that the glottis is open: half, the usual start for a
/// man's voice in the synthesizer the pulse comes from (Klatt and Klatt 1990,
/// "Analysis, synthesis, and perception of voice quality variations", JASA 87).
const OPEN_SHARE: f64 = 0.5;
/// The slow unsteadiness of any voice, from the same paper: three sines at
/// these rates (Hz), and their depth, a share of the pitch, at the setting it
/// finds quite realistic (FL = 25).
const FLUTTER_HZ: [f64; 3] = [12.7, 7.1, 4.7];
const FLUTTER: f64 = 0.005;
/// How far a period may be off its length. Evenly spread, 1.5 % either way
/// makes neighbours differ by 1 % on average, which is where the voice clinic
/// draws its line between a healthy voice and a rough one.
const JITTER: f64 = 0.015;

/// Points in a table, and the partials in each: two steps to an octave. More
/// than 512 would lie above hearing on every note down to the piano's lowest.
const POINTS: usize = 4096;
const COUNTS: [usize; 18] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512];
/// The highest partial, as a share of the sample rate. The twentieth that is
/// left takes what the folds put beside it: they swing only under notes below
/// about 440 Hz, and spread each partial by a few times the note.
const TOP: f64 = 0.45;

/// The change of flow through the glottis over one period, U' of the paper's
/// U = t^2 - t^3 while it is open and nothing while it is shut: a slow swell,
/// then a snap to -1 as it closes. One table for each of COUNTS, with a point
/// before and two behind for the interpolation.
fn pulses() -> &'static [Vec<f32>; COUNTS.len()] {
    static PULSES: OnceLock<[Vec<f32>; COUNTS.len()]> = OnceLock::new();
    PULSES.get_or_init(|| {
        let circle: Vec<(f64, f64)> = (0..POINTS).map(|i| (TAU * i as f64 / POINTS as f64).sin_cos()).collect();
        let mut wave = vec![0.0f64; POINTS];
        let mut done = 0;
        COUNTS.map(|count| {
            for k in done + 1..=count {
                let (re, im) = partial(k);
                for (i, x) in wave.iter_mut().enumerate() {
                    let (sin, cos) = circle[k * i % POINTS];
                    *x += re * cos - im * sin;
                }
            }
            done = count;
            (0..POINTS + 3).map(|i| wave[(i + POINTS - 1) % POINTS] as f32).collect()
        })
    })
}

/// Partial `k` of that pulse: twice its Fourier integral, which has a closed
/// form because the pulse is a parabola, 2x - 3x^2 over the open share.
fn partial(k: usize) -> (f64, f64) {
    let w = TAU * k as f64 * OPEN_SHARE;
    let (sin, cos) = w.sin_cos();
    let (a, b) = (-4.0 / (w * w), 6.0 / (w * w * w) - 1.0 / w);
    let re = cos * a + sin * b - 2.0 / (w * w);
    let im = cos * b - sin * a - 6.0 / (w * w * w);
    (2.0 * OPEN_SHARE * re, 2.0 * OPEN_SHARE * im)
}

/// A table at `phase` (0..1), a cubic through the four points around it.
#[inline]
fn read(wave: &[f32], phase: f64) -> f64 {
    let x = phase * POINTS as f64;
    let i = (x as usize).min(POINTS - 1);
    let t = x - i as f64;
    let [a, b, c, d] = [wave[i], wave[i + 1], wave[i + 2], wave[i + 3]].map(f64::from);
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// The two tables a note at `hz` is read from, and how much of the fuller one:
/// its last partials fade out before they come too close to the top.
fn tables(hz: f64, sr: f64) -> (usize, usize, f64) {
    let room = TOP * sr / hz;
    let i = COUNTS.iter().rposition(|&n| n as f64 <= room).unwrap_or(0);
    let share = match COUNTS.get(i + 1) {
        Some(&next) => ((room - COUNTS[i] as f64) / (next - COUNTS[i]) as f64).clamp(0.0, 1.0),
        None => 1.0,
    };
    (i.saturating_sub(1), i, share)
}

// -- The upper folds ----------------------------------------------------------

/// K of the circle map: 1, the edge. Below it the folds can drift past every
/// ratio, above it they can turn chaotic; at 1 they are about to do either.
const PUSH: f64 = 1.0;
/// How far one swing of the folds may be off their own rate: a tenth, a round
/// number. They are slack skin in a draught, not a tuned string.
const SLACK: f64 = 0.1;
/// Folds that heavy can't keep up with a voice as fast as they are: while their
/// own rate is over this share of the note's, they take every second pulse, and
/// it is halved. Else they would fall into step with every single one, which
/// the kick does to them within K / 2 pi = 16 % of the note, and then nothing
/// growls. So: (1 - 0.16) less their slack, 0.76, and a round number under it.
const KEEP_UP: f64 = 0.75;

/// How far one pulse knocks the folds, in swings, when it finds them at `fold`.
fn kick(fold: f64) -> f64 {
    -PUSH / TAU * (TAU * fold).sin()
}

// -- The throat and the mouth -------------------------------------------------

/// The speed of sound in a warm, damp throat, cm/s, and the length of a man's
/// throat, cm: the textbook pair, a tube that resonates at 500, 1500, 2500 Hz.
const SOUND: f64 = 35_000.0;
const THROAT: f64 = 17.5;
/// The two ears hear throats a fiftieth longer and shorter: no head is the
/// same on both sides. Far from a resonance both hear the same, so the bottom
/// stays in the middle.
const EARS: [f64; 2] = [0.98, 1.02];
/// The lips' low-pass wide open, Hz: the end of hearing. Shut, it stands at
/// the first resonance of an `m`.
const WIDE: f64 = 20_000.0;
/// How long the tongue takes, seconds: as long as for the fastest thing it
/// does in vox.rs, the start of a t or a k.
const TONGUE: f64 = 0.008;
/// The breath's noise at `grl_breath=1` against the pulse's height, and how
/// much of it comes in time with the pulse: a fifth, a round number, and half,
/// as in Klatt 1980 ("Software for a cascade/parallel formant synthesizer",
/// JASA 67), though round here where it is square there.
const BREATH: f64 = 0.2;
const BREATH_BEAT: f64 = 0.5;
/// Below this nobody hears anything, and the folds leave a little there, Hz.
const FLOOR_HZ: f64 = 10.0;

/// The letters and what they sound like. Where the tube resonates for each is
/// vox.rs's business (Peterson and Barney 1952, Klatt 1980).
const LETTERS: [(char, Phoneme); 9] = [
    ('a', Phoneme::AA),
    ('e', Phoneme::EH),
    ('i', Phoneme::IY),
    ('o', Phoneme::AO),
    ('u', Phoneme::UW),
    ('r', Phoneme::ER),
    ('l', Phoneme::L),
    ('w', Phoneme::W),
    ('m', Phoneme::M),
];
const LETTERS_MAX: usize = 16;

/// Three resonances: the logs of their frequencies and of their widths, Hz.
type Mouth = [f64; 6];

fn mouth(sound: Phoneme) -> Mouth {
    let (f, b) = sound.formants();
    std::array::from_fn(|i| f64::from(if i < 3 { f[i] } else { b[i - 3] }).ln())
}

fn between(a: &Mouth, b: &Mouth, t: f64) -> Mouth {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Letters to walk by, `roar`.
#[derive(Clone, Debug, PartialEq)]
struct Path(Vec<Mouth>);

impl Path {
    fn parse(word: &str) -> Result<Self, String> {
        let find = |c: char| LETTERS.iter().find(|l| l.0 == c).map(|l| mouth(l.1));
        let path: Option<Vec<_>> = word.chars().map(find).collect();
        path.filter(|p| (1..=LETTERS_MAX).contains(&p.len())).map(Path).ok_or_else(|| {
            let letters: String = LETTERS.iter().map(|l| l.0).collect();
            format!("'{word}': a growl walks by 1 to {LETTERS_MAX} of the letters {letters}")
        })
    }

    /// The mouth at `pos` of the way, 0..1.
    fn at(&self, pos: f64) -> Mouth {
        let last = self.0.len() - 1;
        let q = pos.clamp(0.0, 1.0) * last as f64;
        let i = q as usize;
        between(&self.0[i], &self.0[(i + 1).min(last)], q - i as f64)
    }
}

/// Where a walk is after `walked` of them: once and then still (0 a beat),
/// there and back, or (below 0) from the first letter each time.
fn position(walk: f64, walked: f64) -> f64 {
    if walk == 0.0 {
        walked.min(1.0)
    } else if walk > 0.0 {
        1.0 - (2.0 * walked.fract() - 1.0).abs()
    } else {
        walked.fract()
    }
}

/// What a track line says: the paths its notes can take.
#[derive(Clone, Debug, PartialEq)]
pub struct GrowlSpec {
    paths: Vec<Path>,
}

impl GrowlSpec {
    /// `growl` alone says what it does.
    pub const WORD: &'static str = "roar";

    pub fn parse(words: &str) -> Result<Self, String> {
        Ok(GrowlSpec { paths: words.split(',').map(Path::parse).collect::<Result<_, _>>()? })
    }

    /// What stands after a note's `=`: `roar`, once over the note, `roar*3`
    /// three times a beat there and back, `roar*-5` five times from the first
    /// letter. Gives grl_path (a new path joins the track's) and grl_walk.
    pub fn walk(&mut self, word: &str) -> Result<(f32, f32), String> {
        let (letters, rate) = word.split_once('*').unwrap_or((word, "0"));
        let (fewest, most, _) = Param::GrlWalk.range();
        let walk = rate.parse::<f32>().ok().filter(|w| (fewest..=most).contains(w));
        let walk = walk.ok_or_else(|| format!("'*{rate}' is not a number of walks a beat, {fewest} to {most}"))?;
        let path = Path::parse(letters)?;
        let at = self.paths.iter().position(|p| *p == path).unwrap_or_else(|| {
            self.paths.push(path);
            self.paths.len() - 1
        });
        let most = Param::GrlPath.range().1;
        if at as f32 >= most {
            return Err(format!("that is path {}, and a track has {most} at most", at + 1));
        }
        Ok((at as f32 + 1.0, walk))
    }
}

pub fn is_growl_param(p: Param) -> bool {
    matches!(
        p,
        Param::GrlOpen
            | Param::GrlRough
            | Param::GrlFold
            | Param::GrlSize
            | Param::GrlBreath
            | Param::GrlPath
            | Param::GrlWalk
    )
}

/// The knobs, in song units.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Knobs {
    /// the mouth: 0 an `m`, 1 the vowels as they are
    open: f64,
    /// how far the upper folds shut, and how unsteady the lower ones are
    rough: f64,
    /// the upper folds' own rate, Hz
    fold: f64,
    /// the throat's length, cm
    size: f64,
    breath: f64,
    path: f64,
    walk: f64,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            // (more open than shut, and room for the wheel to open it)
            open: 0.7,
            // (halfway)
            rough: 0.5,
            // (where beating sounds roughest to the ear: Zwicker and Fastl,
            // "Psychoacoustics", 70 a second)
            fold: 70.0,
            size: THROAT,
            // (a tenth)
            breath: 0.1,
            path: 1.0,
            walk: 0.0,
        }
    }
}

/// One two-pole filter for both ears (Simper's trapezoidal state-variable
/// form, which stays put while its frequency runs), ramping over a block.
#[derive(Clone, Copy, Default)]
struct Pole {
    /// the two loop gains and how much of the band is added, per ear: now, and
    /// the step to the next sample
    now: [[f64; 2]; 4],
    step: [[f64; 2]; 4],
    s1: [f64; 2],
    s2: [f64; 2],
}

impl Pole {
    /// Be at `hz`, `width` Hz wide, with `add` of the band on top, in a block.
    fn aim(&mut self, hz: f64, width: f64, add: f64, sr: f64, fresh: bool) {
        for ear in 0..2 {
            let hz = (hz * EARS[ear]).min(TOP * sr);
            let g = (PI * hz / sr).tan();
            let k = width / hz;
            let a = 1.0 / (1.0 + g * (g + k));
            let to = [a, g * a, g * g * a, add * k];
            for (i, to) in to.into_iter().enumerate() {
                if fresh {
                    self.now[i][ear] = to;
                }
                self.step[i][ear] = (to - self.now[i][ear]) / BLOCK as f64;
            }
        }
    }

    /// The input with the resonance on it, and what a low-pass leaves of it.
    #[inline]
    fn tick(&mut self, x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let (mut bell, mut low) = ([0.0; 2], [0.0; 2]);
        for ear in 0..2 {
            for i in 0..4 {
                self.now[i][ear] += self.step[i][ear];
            }
            let [a1, a2, a3, add] = [0, 1, 2, 3].map(|i| self.now[i][ear]);
            let v3 = x[ear] - self.s2[ear];
            let v1 = a1 * self.s1[ear] + a2 * v3;
            let v2 = self.s2[ear] + a2 * self.s1[ear] + a3 * v3;
            self.s1[ear] = 2.0 * v1 - self.s1[ear];
            self.s2[ear] = 2.0 * v2 - self.s2[ear];
            bell[ear] = x[ear] + add * v1;
            low[ear] = v2;
        }
        (bell, low)
    }
}

struct Voice {
    key: u8,
    held: bool,
    /// let go by a panic: gone in `PANIC_SECONDS` at most
    stopped: bool,
    active: bool,
    age: u64,
    vel: f64,
    gate: f64,
    base_hz: f64,
    hz: f64,
    bend: Bend,
    /// the path it took at its start, how many walks it has done, and what one
    /// that takes the note's length does in a sample
    path: usize,
    walked: f64,
    once: f64,
    rng: Rng,
    /// the glottis: where in its period, and how far off this period is
    turn: f64,
    off: f64,
    flutter: [f64; 3],
    /// the upper folds: where in their swing (0 open), how far off its rate
    /// this swing is, and what this period's pulse does to them
    fold: f64,
    slack: f64,
    push: f64,
    tongue: Mouth,
    throat: [Pole; 4],
    lips: Pole,
    low: [f64; 2],
    fresh: bool,
    buf: [(f64, f64); BLOCK],
    pos: usize,
}

impl Voice {
    fn new() -> Self {
        Voice {
            key: 0,
            held: false,
            stopped: false,
            active: false,
            age: 0,
            vel: 0.0,
            gate: 0.0,
            base_hz: 0.0,
            hz: 0.0,
            bend: Bend::default(),
            path: 0,
            walked: 0.0,
            once: 0.0,
            rng: Rng::new(1),
            turn: 0.0,
            off: 0.0,
            flutter: [0.0; 3],
            fold: 0.0,
            slack: 0.0,
            push: 0.0,
            tongue: [0.0; 6],
            throat: [Pole::default(); 4],
            lips: Pole::default(),
            low: [0.0; 2],
            fresh: false,
            buf: [(0.0, 0.0); BLOCK],
            pos: BLOCK,
        }
    }

    /// Render the next block: the knobs now are where it ends.
    fn block(&mut self, spec: &GrowlSpec, shut: &Mouth, p: &Knobs, wheel: f64, beat: f64, sr: f64) {
        let span = BLOCK as f64;
        if self.bend.oct != 0.0 {
            self.bend.x += self.bend.inc * span;
            self.hz = self.base_hz * self.bend.offset().exp2();
        }
        let hz = (self.hz * wheel).min(TOP * sr);

        // The tongue goes where the walk is, the lips where the knob is
        self.walked += span * if p.walk == 0.0 { self.once } else { p.walk.abs() * beat };
        let there = spec.paths[self.path].at(position(p.walk, self.walked));
        let near = if self.fresh { 1.0 } else { 1.0 - (-span / (TONGUE * sr)).exp() };
        self.tongue = between(&self.tongue, &there, near);
        let mouth = between(shut, &self.tongue, p.open);
        let size = THROAT / p.size;
        for (i, pole) in self.throat.iter_mut().enumerate() {
            let (f, b) = match i {
                3 => (F4 as f64, B4 as f64),
                _ => (mouth[i].exp(), mouth[i + 3].exp()),
            };
            // (a tube shut at one end rises at each resonance by c / pi L B,
            // and between two of them it lets the sound through as it is)
            let rise = SOUND / (PI * THROAT * b);
            pole.aim(f * size, b * size, rise - 1.0, sr, self.fresh);
        }
        // (a soft note opens the lips half as far as a hard one)
        let part = p.open * (0.5 + 0.5 * self.vel);
        let lips = shut[0].exp() * size;
        let lips = lips * (WIDE / lips).powf(part);
        self.lips.aim(lips, SQRT_2 * lips, 0.0, sr, self.fresh);
        self.fresh = false;

        let mut sway = 0.0;
        for (turn, rate) in self.flutter.iter_mut().zip(FLUTTER_HZ) {
            *turn = (*turn + span * rate / sr).fract();
            sway += (TAU * *turn).sin();
        }
        let sway = 1.0 + p.rough * FLUTTER * sway;
        let waves = pulses();
        let (less, more, share) = tables(hz, sr);
        // (as loud at every sample rate, in the part of it that is heard)
        let breath = BREATH * p.breath * (sr / 48_000.0).sqrt();
        let floor = TAU * FLOOR_HZ / sr;
        let mut own = p.fold;
        while own > KEEP_UP * hz {
            own *= 0.5;
        }
        for out in &mut self.buf {
            let inc = hz / sr * (sway + p.rough * JITTER * self.off);
            let before = self.turn;
            self.turn += inc;
            if self.turn >= 1.0 {
                self.turn = self.turn.fract();
                self.off = self.rng.bipolar() as f64;
            } else if before < OPEN_SHARE && self.turn >= OPEN_SHARE {
                // The glottis snaps shut. That is what rings the throat, so
                // where the folds are just now is what is heard of them
                self.push = kick(self.fold);
            }
            let swell = (TAU * self.turn).cos();
            // The folds turn at their own rate, and the pulse moves them on or
            // back: all of its kick from one snap to the next, which are half
            // a period from where the turn is 0, and most of it in between
            self.fold += own * (1.0 + SLACK * self.slack) / sr;
            self.fold += self.push * (1.0 + swell) * inc;
            if !(0.0..1.0).contains(&self.fold) {
                self.fold = self.fold.rem_euclid(1.0);
                self.slack = self.rng.bipolar() as f64;
            }
            // (squared: they stay open for longer than they are shut)
            let shut = 0.5 - 0.5 * (TAU * self.fold).cos();
            let through = 1.0 - p.rough * shut * shut;

            let pulse = read(&waves[less], self.turn);
            let pulse = pulse + share * (read(&waves[more], self.turn) - pulse);
            let noise = breath * self.rng.bipolar() as f64 * (1.0 - BREATH_BEAT * (0.5 + 0.5 * swell));
            // The fundamental goes round the folds (a choice, for the bass):
            // they roughen everything above it, and the bottom holds
            let chest = read(&waves[0], self.turn);
            let mut x = [chest + (pulse - chest + noise) * through; 2];
            for pole in &mut self.throat {
                x = pole.tick(x).0;
            }
            x = self.lips.tick(x).1;
            for (x, low) in x.iter_mut().zip(&mut self.low) {
                *low += floor * (*x - *low);
                *x -= *low;
            }
            *out = (x[0], x[1]);
        }
        self.pos = 0;
    }
}

pub struct GrowlInstrument {
    sr: f64,
    spec: GrowlSpec,
    /// an `m`: where the mouth is when it is shut
    shut: Mouth,
    /// the knobs as they glide (one pole, 15 ms, like the additive voice's)
    /// to what the song set
    now: Knobs,
    target: Knobs,
    glide: f64,
    /// the player's wheels: a ratio on the pitch, and how far the mod wheel
    /// opens what the knob leaves shut
    wheel: f64,
    opening: f64,
    /// beats in a sample
    beat: f64,
    /// how long the next note is written, seconds, when the song knows it
    length: Option<f64>,
    gate_steps: (f64, f64),
    voices: Vec<Voice>,
    counter: u64,
}

impl GrowlInstrument {
    pub fn new(sr: f32, spec: GrowlSpec) -> Self {
        // (built here, so that the first note finds them)
        pulses();
        let sr = sr as f64;
        GrowlInstrument {
            sr,
            spec,
            shut: mouth(Phoneme::M),
            now: Knobs::default(),
            target: Knobs::default(),
            glide: 1.0 - (-1.0 / (0.015 * sr)).exp(),
            wheel: 1.0,
            opening: 0.0,
            beat: 120.0 / 60.0 / sr,
            length: None,
            gate_steps: Gate::default().steps(sr),
            voices: (0..VOICES).map(|_| Voice::new()).collect(),
            counter: 0,
        }
    }

    pub fn note_on(&mut self, key: u8, hz: f64, vel: f32) {
        if self.active_voices() == 0 {
            // nothing sounding: no glide to make
            self.now = self.aim();
        }
        self.counter += 1;
        // (a key held by hand doesn't say for how long: it gets a beat)
        let once = self.length.take().map_or(self.beat, |s| 1.0 / (s.max(1e-3) * self.sr));
        // the same key again, a free voice, the quietest of those let go,
        // else the oldest
        let voices = &self.voices;
        let quietest = |a: &usize, b: &usize| voices[*a].gate.total_cmp(&voices[*b].gate);
        let i = voices
            .iter()
            .position(|v| v.active && v.key == key)
            .or_else(|| voices.iter().position(|v| !v.active))
            .or_else(|| (0..VOICES).filter(|&i| !voices[i].held).min_by(quietest))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| voices[i].age).unwrap_or(0));
        let v = &mut self.voices[i];
        if !v.active {
            // A new throat. The glottis starts to open now; the folds and the
            // unsteadiness are wherever they were, so no two notes are alike
            let mut rng = Rng::new(seed(self.counter as u32));
            let flutter = [0; 3].map(|_| rng.unipolar() as f64);
            let fold = rng.unipolar() as f64;
            *v = Voice { rng, flutter, fold, fresh: true, ..Voice::new() };
        }
        v.key = key;
        v.held = true;
        v.stopped = false;
        v.active = true;
        v.age = self.counter;
        v.vel = vel.clamp(0.0, 1.0) as f64;
        v.base_hz = hz;
        v.hz = hz;
        v.bend = Bend::default();
        v.path = (self.target.path.round() as usize).clamp(1, self.spec.paths.len()) - 1;
        v.walked = 0.0;
        v.once = once;
    }

    pub fn note_off(&mut self, key: u8) {
        for v in self.voices.iter_mut().filter(|v| v.held && v.key == key) {
            v.held = false;
        }
    }

    /// Every key up, and no long release.
    pub fn stop(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.stopped = true;
        }
    }

    /// Bend a held note over its length, `seconds`.
    pub fn bend(&mut self, key: u8, semitones: f32, seconds: f32, power: f32) {
        let inc = 1.0 / (seconds.max(1e-3) as f64 * self.sr);
        for v in self.voices.iter_mut().filter(|v| v.held && v.key == key) {
            v.base_hz = v.hz;
            v.bend = Bend { oct: semitones as f64 / 12.0, x: 0.0, inc, power: power as f64 };
        }
    }

    pub fn set_gate(&mut self, gate: Gate) {
        self.gate_steps = gate.steps(self.sr);
    }

    /// How many beats a sample is.
    pub fn set_clock(&mut self, step: f64) {
        self.beat = step;
    }

    /// How long the next note is written, seconds.
    pub fn set_length(&mut self, seconds: f64) {
        self.length = Some(seconds);
    }

    /// The player's wheels: pitch, a ratio (1 at rest), and mod, 0..1, which
    /// opens the mouth from where the knob has it to the end.
    pub fn set_wheels(&mut self, pitch: f64, open: f64) {
        self.wheel = pitch;
        self.opening = open;
    }

    /// Set one knob; false when it is not the growl's.
    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        let v = v as f64;
        let p = &mut self.target;
        match param {
            Param::GrlOpen => p.open = v,
            Param::GrlRough => p.rough = v,
            Param::GrlFold => p.fold = v,
            Param::GrlSize => p.size = v,
            Param::GrlBreath => p.breath = v,
            Param::GrlPath => p.path = v,
            Param::GrlWalk => p.walk = v,
            _ => return false,
        }
        true
    }

    /// Where the knobs are going, the mod wheel among them.
    fn aim(&self) -> Knobs {
        let t = self.target;
        Knobs { open: t.open + (1.0 - t.open) * self.opening, ..t }
    }

    /// The knobs one sample further.
    fn glide(&mut self) {
        let to = self.aim();
        if self.now == to {
            return;
        }
        let k = self.glide;
        let p = &mut self.now;
        (p.path, p.walk) = (to.path, to.walk);
        for (now, to) in [
            (&mut p.open, to.open),
            (&mut p.rough, to.rough),
            (&mut p.fold, to.fold),
            (&mut p.size, to.size),
            (&mut p.breath, to.breath),
        ] {
            *now += (to - *now) * k;
            if (to - *now).abs() <= 1e-9 * to.abs().max(1.0) {
                *now = to;
            }
        }
    }

    /// One stereo sample, the pulse being 1 high.
    fn render_raw(&mut self) -> (f64, f64) {
        self.glide();
        let (up, down) = self.gate_steps;
        let quick = down.max(1.0 / (crate::envelope::PANIC_SECONDS as f64 * self.sr));
        let (mut l, mut r) = (0.0, 0.0);
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if v.pos == BLOCK {
                v.block(&self.spec, &self.shut, &self.now, self.wheel, self.beat, self.sr);
            }
            let (vl, vr) = v.buf[v.pos];
            v.pos += 1;
            if v.held {
                v.gate = (v.gate + up).min(1.0);
            } else {
                v.gate -= if v.stopped { quick } else { down };
                if v.gate <= 0.0 {
                    v.gate = 0.0;
                    v.active = false;
                    continue;
                }
            }
            let g = v.gate * v.vel;
            l += vl * g;
            r += vr * g;
        }
        (l, r)
    }

    /// One stereo sample in volts.
    pub fn render(&mut self) -> (f32, f32) {
        let (l, r) = self.render_raw();
        (l as f32 * GROWL_V, r as f32 * GROWL_V)
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;
    /// Nothing unsteady: no folds, no jitter, no breath.
    const STEADY: [(Param, f32); 2] = [(Param::GrlRough, 0.0), (Param::GrlBreath, 0.0)];

    fn growl(path: &str, knobs: &[(Param, f32)]) -> GrowlInstrument {
        let mut g = GrowlInstrument::new(SR as f32, GrowlSpec::parse(path).unwrap());
        g.set_gate(Gate { attack: 0.0, release: 0.01 });
        for &(p, v) in knobs {
            assert!(is_growl_param(p) && g.set_param(p, v));
        }
        g
    }

    fn run(g: &mut GrowlInstrument, seconds: f64) -> Vec<f64> {
        (0..(seconds * SR) as usize).map(|_| g.render_raw().0).collect()
    }

    /// The left ear for `seconds`, half a second into a note at `hz`.
    fn note(g: &mut GrowlInstrument, hz: f64, seconds: f64) -> Vec<f64> {
        g.note_on(40, hz, 1.0);
        run(g, 0.5);
        run(g, seconds)
    }

    /// How high the partial at `hz` stands, dB (a Blackman-Harris window).
    fn level(x: &[f64], hz: f64) -> f64 {
        let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
        let turn = TAU / x.len() as f64;
        for (i, x) in x.iter().enumerate() {
            let t = turn * i as f64;
            let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            let (sin, cos) = (TAU * hz * i as f64 / SR).sin_cos();
            re += w * x * cos;
            im += w * x * sin;
            sum += w;
        }
        20.0 * (2.0 * re.hypot(im) / sum + 1e-12).log10()
    }

    /// The part of the energy above about `hz`: what two one-pole filters in
    /// a row leave (one alone lets a loud bass through).
    fn above(x: &[f64], hz: f64) -> f64 {
        let k = 1.0 - (-TAU * hz / SR).exp();
        let (mut low, mut high, mut all) = ([0.0; 2], 0.0, 0.0);
        for &x in x {
            let mut y = x;
            for low in &mut low {
                *low += k * (y - *low);
                y -= *low;
            }
            high += y * y;
            all += x * x;
        }
        high / all
    }

    #[test]
    fn the_pulse_swells_and_snaps_shut() {
        let full = &pulses()[COUNTS.len() - 1];
        for (phase, height) in [(OPEN_SHARE / 3.0, 1.0 / 3.0), (OPEN_SHARE * 2.0 / 3.0, 0.0), (0.75, 0.0)] {
            assert!((read(full, phase) - height).abs() < 0.01, "{phase}: {}", read(full, phase));
        }
        let lowest = full.iter().fold(0.0f32, |a, &b| a.min(b));
        assert!((-1.2..-0.8).contains(&lowest), "{lowest}");
    }

    /// Of the partials that would lie above half the sample rate, nothing
    /// comes back below it.
    #[test]
    fn high_notes_fold_nothing_back() {
        for hz in [987.77, 2217.46, 3729.31, 7902.13] {
            let x = note(&mut growl("a", &[STEADY[0], STEADY[1], (Param::GrlOpen, 1.0)]), hz, 0.5);
            let note = level(&x, hz);
            let mut worst = (f64::MIN, 0.0);
            for k in 2..120 {
                let back = (k as f64 * hz + SR / 2.0).rem_euclid(SR) - SR / 2.0;
                if k as f64 * hz > SR / 2.0 {
                    let found = level(&x, back.abs()) - note;
                    assert!(found < -85.0, "{hz} Hz: partial {k} came back at {back}, {found} dB");
                    worst = if found > worst.0 { (found, back.abs()) } else { worst };
                }
            }
            println!("a note at {hz} Hz: the most that comes back is {:.0} dB, at {:.0} Hz", worst.0, worst.1);
        }
    }

    /// However rough and wherever the mouth is, the lowest partial of a low
    /// note stands where the plain pulse has it.
    #[test]
    fn the_bottom_holds() {
        for hz in [41.2, 55.0, 61.7] {
            let plain = level(&note(&mut growl("a", &STEADY), hz, 1.0), hz);
            for path in ["a", "i", "m"] {
                let rough = level(&note(&mut growl(path, &[(Param::GrlRough, 1.0)]), hz, 1.0), hz);
                assert!((rough - plain).abs() < 3.0, "{path} at {hz} Hz: {rough}, plain {plain}");
            }
        }
    }

    /// A loop is a stretch that comes again. The steady pulse is one, the
    /// growl is none: nowhere in two seconds does a tenth of one come again.
    #[test]
    fn it_never_loops() {
        let hz = 50.0;
        let closest = |x: &[f64]| {
            // (a quarter of the rate is enough to see it)
            let x: Vec<f64> = x.chunks(4).map(|c| c.iter().sum()).collect();
            let n = (0.1 * SR / 4.0) as usize;
            let size = |y: &[f64]| y.iter().map(|y| y * y).sum::<f64>().sqrt();
            let first = size(&x[..n]);
            (n..x.len() - n)
                .map(|at| {
                    let y = &x[at..at + n];
                    y.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>() / (size(y) * first)
                })
                .fold(0.0, f64::max)
        };
        let steady = closest(&note(&mut growl("a", &STEADY), hz, 2.1));
        let alive = closest(&note(&mut growl("a", &[(Param::GrlRough, 1.0)]), hz, 2.1));
        println!("closest match: the steady pulse {steady:.5}, the growl {alive:.3}");
        assert!(steady > 0.9999, "{steady}");
        assert!(alive < 0.98, "{alive}");
    }

    /// No two notes are alike, and a render repeats to the bit.
    #[test]
    fn every_note_is_its_own_and_every_render_the_same() {
        let two = || {
            let mut g = growl("oa", &[]);
            let first = note(&mut g, 55.0, 0.2);
            g.note_off(40);
            run(&mut g, 0.1);
            assert_eq!(g.active_voices(), 0);
            (first, note(&mut g, 55.0, 0.2))
        };
        let (a, b) = two();
        assert!(a.iter().zip(&b).any(|(a, b)| (a - b).abs() > 0.01));
        assert!(two() == (a, b));
    }

    /// On every bass note one period is louder than the next, which is what a
    /// growl is. In step with every period the folds would be silent, and so
    /// they would be if two of their places let the same through.
    #[test]
    fn it_growls_on_every_bass_note() {
        // (how far two neighbouring periods are apart above the bass, dB)
        let apart = |hz: f64, rough: f32| {
            let mut g = growl("a", &[(Param::GrlRough, rough)]);
            note(&mut g, hz, 0.0);
            let (mut periods, mut sum, mut last, mut turn) = (Vec::new(), 0.0, 0.0, 0.0);
            for _ in 0..(2.0 * SR) as usize / BLOCK {
                for _ in 0..BLOCK {
                    let x = g.render_raw().0;
                    sum += (x - last) * (x - last);
                    last = x;
                }
                if g.voices[0].turn < turn {
                    periods.push(10.0 * f64::log10(sum));
                    sum = 0.0;
                }
                turn = g.voices[0].turn;
            }
            let steps: f64 = periods.windows(2).skip(1).map(|p| (p[1] - p[0]).abs()).sum();
            steps / (periods.len() - 2) as f64
        };
        let mut silent = Vec::new();
        for key in 24..=48 {
            let hz = 440.0 * ((key as f64 - 69.0) / 12.0).exp2();
            let (steady, rough) = (apart(hz, 0.0), apart(hz, 0.5));
            println!("a note at {hz:.1} Hz: its periods are {rough:.2} dB apart, steady {steady:.2}");
            if rough < steady + 1.0 {
                silent.push(key);
            }
        }
        assert!(silent.is_empty(), "nothing growls on {silent:?}");
    }

    /// The upper folds swing in low notes and stand open in high ones.
    #[test]
    fn high_notes_leave_the_folds_standing() {
        for (hz, swings) in [(55.0, true), (110.0, true), (880.0, false)] {
            let mut g = growl("a", &[]);
            note(&mut g, hz, 0.0);
            let mut far = 0.0f64;
            for _ in 0..(0.5 * SR) as usize {
                g.render_raw();
                far = far.max(0.5 - 0.5 * (TAU * g.voices[0].fold).cos());
            }
            assert_eq!(far > 0.99, swings, "{hz} Hz: {far}");
        }
    }

    /// The mod wheel opens the mouth to the end, wherever the knob is.
    #[test]
    fn the_wheel_opens_it() {
        let open = |knob: f32, wheel: f64| {
            let mut g = growl("a", &[(Param::GrlOpen, knob)]);
            g.set_wheels(1.0, wheel);
            above(&note(&mut g, 55.0, 0.5), 1000.0)
        };
        let (shut, half, wide) = (open(0.0, 0.0), open(0.0, 0.5), open(0.0, 1.0));
        assert!(shut < 0.2 * half && half < 0.8 * wide, "{shut} {half} {wide}");
        assert!((wide / open(1.0, 0.0) - 1.0).abs() < 1e-6);
    }

    /// One walk takes the note's length, or as many a beat as it is told.
    #[test]
    fn the_mouth_walks() {
        let at = |g: &GrowlInstrument, sound| {
            let there = mouth(sound);
            (0..3).all(|i| (g.voices[0].tongue[i] - there[i]).abs() < 0.03)
        };
        let mut g = growl("ai", &[]);
        g.set_length(0.5);
        g.note_on(40, 55.0, 1.0);
        run(&mut g, 0.001);
        assert!(at(&g, Phoneme::AA));
        run(&mut g, 0.6);
        assert!(at(&g, Phoneme::IY) && g.voices[0].hz == 55.0);
        // there and back in a beat of half a second
        let mut g = growl("ai", &[(Param::GrlWalk, 1.0)]);
        g.set_clock(2.0 / SR);
        g.note_on(40, 55.0, 1.0);
        run(&mut g, 0.258);
        assert!(at(&g, Phoneme::IY));
        run(&mut g, 0.25);
        assert!(at(&g, Phoneme::AA));
        assert_eq!([0.0, 0.25, 1.5].map(|x| position(-1.0, x)), [0.0, 0.25, 0.5]);
    }

    #[test]
    fn the_letters_on_a_note_become_a_path() {
        let mut spec = GrowlSpec::parse("roar,ow").unwrap();
        assert_eq!(spec.walk("ow"), Ok((2.0, 0.0)));
        assert_eq!(spec.walk("mew*-2.5"), Ok((3.0, -2.5)));
        assert_eq!(spec.walk("mew*3"), Ok((3.0, 3.0)));
        assert_eq!(spec.paths.len(), 3);
        for bad in ["", "ax", "a*", "a*fast", "a*999", "roarroarroarroar!"] {
            assert!(spec.walk(bad).is_err(), "accepted {bad:?}");
        }
        assert!(GrowlSpec::parse("roar,").is_err());
    }

    /// Every knob thrown from end to end while eight throats are at it.
    #[test]
    fn nothing_blows_up() {
        const ALL: [Param; 7] = [
            Param::GrlOpen,
            Param::GrlRough,
            Param::GrlFold,
            Param::GrlSize,
            Param::GrlBreath,
            Param::GrlPath,
            Param::GrlWalk,
        ];
        for sr in [44_100.0, 192_000.0] {
            let mut g = GrowlInstrument::new(sr, GrowlSpec::parse("roar,mi").unwrap());
            let mut rng = Rng::new(7);
            for i in 0..400u32 {
                let p = ALL[i as usize % ALL.len()];
                let (lo, hi, _) = p.range();
                g.set_param(p, if rng.unipolar() < 0.5 { lo } else { hi });
                g.set_wheels(rng.range(0.25, 4.0) as f64, rng.unipolar() as f64);
                let key = rng.range(0.0, 128.0) as u8;
                g.note_on(key, 440.0 * ((key as f64 - 69.0) / 12.0).exp2(), 1.0);
                for _ in 0..200 {
                    let (l, r) = g.render_raw();
                    assert!(l.abs() < 200.0 && r.abs() < 200.0, "{l} {r} at {i}, {p:?}");
                }
            }
            g.stop();
            (0..(0.1 * sr) as usize).for_each(|_| {
                g.render_raw();
            });
            assert_eq!(g.active_voices(), 0);
        }
    }
}
