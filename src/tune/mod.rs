// src/tune/mod.rs
//
// The vocal tuner: note-level pitch and timing correction of a recorded
// voice, in the manner of Melodyne and Logic's Flex Pitch, written in the
// song text (docs/vocal-tuning.md has the reasoning and the sources).
//
//   track lead vocal=take.wav at=8 scale=A:minor     # tune a take to A minor
//   tune lead 3 pitch=E4 drift=0.3                   # one note, by number
//   tune lead 5..7 vibrato=0.5 transition=80         # a run of them
//   tune lead @1.42s pitch=E4                        # the note sounding 1.42 s into the take
//   tune lead cut @1.42s                             # a border here: one note becomes two
//   tune lead join @1.02s..2.1s                      # what is sung from here to there is one note
//
// Pipeline, all at song load (offline):
//   pyin.rs     pitch track (pYIN: YIN candidates + HMM), 5 ms frames
//   notes.rs    notes: voiced runs cut where the drift line steps; per
//               note a pitch center, drift and vibrato
//   (here)      a plan per note: target center (the scale, the written
//               melody on the track, or an edit), how much of the drift
//               and vibrato to keep, the transition into it, formant,
//               gain, where it starts and ends in the output
//   follow.rs   which written note each sung one is
//   resynth.rs  TD-PSOLA on the take's own periods: new pitch curve and
//               time map, the throat kept
//   check.rs    the result re-tracked and measured against the plan
//
// The new pitch of a note is its old pitch line moved and reshaped, never
// a flat line drawn from scratch: target(t) = C + drift x (slow(t) - c)
// + vibrato x (pitch(t) - slow(t)), with c the sung center and C the new
// one. With drift = vibrato = 1 (the defaults) the note keeps every scoop,
// wobble and vibrato it was sung with, only centered. Between legato
// notes the sung slide is kept and its ends moved to the new centers;
// `transition=MS` replaces it with a smooth glide of that length (0 is
// the hard step of the auto-tune effect, available but never a default).

pub mod check;
pub mod cli;
pub mod follow;
pub mod notes;
pub mod pyin;
pub mod resynth;

use follow::{Found, Part};
use notes::{Curves, Cuts, Note};
use pyin::PitchTrack;
use resynth::{Mark, TimeMap};

/// A musical scale: a root pitch class and the classes in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub name: String,
    /// Pitch classes 0..12 (C = 0) in the scale.
    pub classes: Vec<i32>,
}

const SCALES: &[(&str, &[i32])] = &[
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("harmonic_minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic_minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("pentatonic", &[0, 2, 4, 7, 9]),
    ("minor_pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

fn pitch_class(s: &str) -> Option<i32> {
    let mut ch = s.chars();
    let base: i32 = match ch.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut pc = base;
    for c in ch {
        match c {
            '#' => pc += 1,
            'b' => pc -= 1,
            _ => return None,
        }
    }
    Some(pc.rem_euclid(12))
}

impl Scale {
    /// `A:minor`, `C#:major`, `chromatic`, or a list of notes `C,D,E,G,A`.
    pub fn parse(s: &str) -> Result<Scale, String> {
        let names: Vec<&str> = SCALES.iter().map(|(n, _)| *n).collect();
        if s == "chromatic" {
            return Ok(Scale {
                name: s.into(),
                classes: (0..12).collect(),
            });
        }
        if s.contains(',') {
            let mut classes = Vec::new();
            for p in s.split(',') {
                classes.push(
                    pitch_class(p)
                        .ok_or_else(|| format!("scale={}: '{}' is not a note name", s, p))?,
                );
            }
            classes.sort();
            classes.dedup();
            return Ok(Scale {
                name: s.into(),
                classes,
            });
        }
        let (root, mode) = s.split_once(':').ok_or_else(|| {
            format!(
                "scale={}: write ROOT:MODE (A:minor), chromatic, or notes C,D,E",
                s
            )
        })?;
        let r = pitch_class(root)
            .ok_or_else(|| format!("scale={}: '{}' is not a note name", s, root))?;
        let steps = SCALES
            .iter()
            .find(|(n, _)| *n == mode)
            .map(|(_, st)| *st)
            .ok_or_else(|| format!("scale={}: modes are {}", s, names.join(" ")))?;
        let mut classes: Vec<i32> = steps.iter().map(|st| (r + st).rem_euclid(12)).collect();
        classes.sort();
        Ok(Scale {
            name: s.into(),
            classes,
        })
    }

    /// The nearest scale pitch to `cents` (MIDI x 100).
    pub fn snap(&self, cents: f64) -> f64 {
        let k = (cents / 100.0).round() as i64;
        let mut best = f64::MAX;
        let mut best_c = cents;
        for d in -12..=12 {
            let key = k + d;
            if self.classes.contains(&(key.rem_euclid(12) as i32)) {
                let c = key as f64 * 100.0;
                if (c - cents).abs() < best {
                    best = (c - cents).abs();
                    best_c = c;
                }
            }
        }
        best_c
    }
}

/// Where a note's pitch goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PitchSet {
    /// An absolute pitch, cents (MIDI x 100).
    To(f64),
    /// Moved by cents from where it was sung.
    By(f64),
    /// Left where it was sung.
    Keep,
}

/// Per-note settings; on the track line they are every note's defaults,
/// on a `tune` line they override the notes it names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteSettings {
    pub pitch: Option<PitchSet>,
    /// 0..1: how far the center moves to its target (1 = all the way).
    pub correct: Option<f64>,
    /// How much of the slow drift around the center is kept (1 = all,
    /// 0 = a steady center, -1 = mirrored). -1..2.
    pub drift: Option<f64>,
    /// How much of the vibrato is kept (1 = as sung, 0 = none). 0..3.
    pub vibrato: Option<f64>,
    /// The glide into this note from the one before, ms (Some(None) = as
    /// sung, whatever the track says).
    pub transition: Option<Option<f64>>,
    /// Formant shift, semitones (0 = the singer's own throat).
    pub formant: Option<f64>,
    /// Level change, dB.
    pub gain: Option<f64>,
    /// Move the note, beats (+ later).
    pub shift: Option<f64>,
    /// New length, beats.
    pub len: Option<f64>,
}

impl NoteSettings {
    fn over(&self, base: &NoteSettings) -> NoteSettings {
        NoteSettings {
            pitch: self.pitch.or(base.pitch),
            correct: self.correct.or(base.correct),
            drift: self.drift.or(base.drift),
            vibrato: self.vibrato.or(base.vibrato),
            transition: self.transition.or(base.transition),
            formant: self.formant.or(base.formant),
            gain: self.gain.or(base.gain),
            shift: self.shift.or(base.shift),
            len: self.len.or(base.len),
        }
    }

    /// One `key=value` option. Returns Ok(false) when the key is not a
    /// tuner option (so a track line can try its other options).
    pub fn parse_option(&mut self, opt: &str) -> Result<bool, String> {
        let Some((k, v)) = opt.split_once('=') else {
            return Ok(false);
        };
        let num = |v: &str, lo: f64, hi: f64| -> Result<f64, String> {
            let x: f64 = v
                .parse()
                .map_err(|_| format!("{}: '{}' is not a number", k, v))?;
            if !x.is_finite() || x < lo || x > hi {
                return Err(format!("{}={} is outside {}..{}", k, v, lo, hi));
            }
            Ok(x)
        };
        match k {
            "pitch" => self.pitch = Some(parse_pitch_set(v)?),
            "correct" => self.correct = Some(num(v, 0.0, 1.0)?),
            "drift" => self.drift = Some(num(v, -1.0, 2.0)?),
            "vibrato" => self.vibrato = Some(num(v, 0.0, 3.0)?),
            "transition" => {
                self.transition = Some(if v == "keep" {
                    None
                } else {
                    Some(num(v, 0.0, 2000.0)?)
                })
            }
            "formant" => self.formant = Some(num(v, -12.0, 12.0)?),
            "note_gain" => {
                self.gain = Some(match v {
                    "off" => f64::NEG_INFINITY,
                    _ => num(v, -48.0, 24.0)?,
                })
            }
            "shift" => self.shift = Some(num(v, -64.0, 64.0)?),
            "len" => self.len = Some(num(v, 0.01, 256.0)?),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// `grid=0.5`: beats between the lines onsets move to.
pub fn parse_grid(v: &str) -> Result<f64, String> {
    v.parse::<f64>()
        .ok()
        .filter(|b| (0.0625..=16.0).contains(b))
        .ok_or_else(|| format!("grid={}: beats between grid lines, 0.0625 to 16", v))
}

/// `E4`, `E4+12c`, `220hz`, `+1` (semitones), `-30c`, `keep`.
pub fn parse_pitch_set(v: &str) -> Result<PitchSet, String> {
    if v == "keep" {
        return Ok(PitchSet::Keep);
    }
    if v.starts_with('+') || v.starts_with('-') {
        if let Some(c) = v.strip_suffix('c') {
            let x: f64 = c
                .parse()
                .map_err(|_| format!("pitch={}: not a cent offset", v))?;
            return Ok(PitchSet::By(x));
        }
        let x: f64 = v
            .parse()
            .map_err(|_| format!("pitch={}: not a semitone offset", v))?;
        return Ok(PitchSet::By(100.0 * x));
    }
    if let Some(h) = v.strip_suffix("hz") {
        let f: f64 = h
            .parse()
            .map_err(|_| format!("pitch={}: not a frequency", v))?;
        if f <= 0.0 {
            return Err(format!("pitch={}: not a frequency", v));
        }
        return Ok(PitchSet::To(pyin::cents_of(f)));
    }
    // note name with an optional cents offset
    let (name, cents) = match v.find(|c| c == '+' || c == '-') {
        Some(i) if v.ends_with('c') => {
            let off: f64 = v[i..v.len() - 1]
                .parse()
                .map_err(|_| format!("pitch={}: bad cents", v))?;
            (&v[..i], off)
        }
        _ => (v, 0.0),
    };
    let split = name
        .find(|c: char| c.is_ascii_digit() || c == '-')
        .ok_or_else(|| format!("pitch={}: write a note like E4", v))?;
    let pc =
        pitch_class(&name[..split]).ok_or_else(|| format!("pitch={}: write a note like E4", v))?;
    let oct: i32 = name[split..]
        .parse()
        .map_err(|_| format!("pitch={}: write a note like E4", v))?;
    Ok(PitchSet::To(((oct + 1) * 12 + pc) as f64 * 100.0 + cents))
}

/// Which notes a `tune` line names: `3`, `3..5`, `@1.42s`, `@1.2s..3.4s`,
/// `@1.42s:E3`, a list of those (`2,4,@1.42s`), or `all`.
#[derive(Clone, Debug, PartialEq)]
pub enum Select {
    All,
    Some(Vec<Pick>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// First to last note number, as `patina tune` lists them, from 1.
    /// A number means another note once the take is cut differently.
    Numbers(usize, usize),
    /// What is sung between these seconds of the take, or at one moment
    /// when they are equal (`notes::names`).
    Time(f64, f64),
    /// Of those, the notes sung within a quarter tone of this pitch (cents):
    /// one note of a chord, or every E3 of a phrase.
    Pitch(f64, f64, f64),
}

/// `1.42s`: a moment of the take.
fn take_secs(v: &str) -> Option<f64> {
    let t: f64 = v.strip_suffix('s')?.parse().ok()?;
    (t.is_finite() && t >= 0.0).then_some(t)
}

impl Pick {
    fn parse(s: &str) -> Result<Pick, String> {
        let wrong = || {
            format!("tune: '{}' names no notes (3, 3..5, @1.42s, @1.2s..3.4s, @1.42s:E3, all)", s)
        };
        if let Some(name) = s.strip_prefix('@') {
            let secs = |v: &str| take_secs(v).ok_or_else(wrong);
            let (times, pitch) = match name.split_once(':') {
                Some((times, pitch)) => (times, Some(pitch)),
                None => (name, None),
            };
            let (a, b) = match times.split_once("..") {
                None => (secs(times)?, secs(times)?),
                Some((a, b)) => (secs(a)?, secs(b)?),
            };
            if times.contains("..") && a >= b {
                return Err(format!("tune: '{}': ranges run up", s));
            }
            return match pitch.map(parse_pitch_set) {
                None => Ok(Pick::Time(a, b)),
                Some(Ok(PitchSet::To(cents))) => Ok(Pick::Pitch(a, b, cents)),
                Some(_) => Err(wrong()),
            };
        }
        let (a, b) = s.split_once("..").unwrap_or((s, s));
        let a: usize = a.parse().map_err(|_| wrong())?;
        let b: usize = b.parse().map_err(|_| wrong())?;
        if a == 0 || b < a {
            return Err(format!("tune: '{}': notes count from 1, ranges run up", s));
        }
        Ok(Pick::Numbers(a, b))
    }

    /// Is note number `k` (from 1) named?
    fn has(&self, k: usize, n: &Note) -> bool {
        match *self {
            Pick::Numbers(a, b) => (a..=b).contains(&k),
            Pick::Time(a, b) => notes::names(a, b, n.start, n.end),
            Pick::Pitch(a, b, cents) => {
                notes::names(a, b, n.start, n.end) && (n.center - cents).abs() <= 50.0
            }
        }
    }

    /// What to tell the author when the take has no such note.
    fn missing(&self, notes: &[Note]) -> Option<String> {
        let found = match *self {
            Pick::Numbers(_, b) => b <= notes.len(),
            _ => notes.iter().any(|n| self.has(0, n)),
        };
        if found {
            return None;
        }
        Some(match *self {
            Pick::Numbers(_, b) => format!(
                "tune: note {} named, but the take has {} notes (`patina tune` lists them)",
                b,
                notes.len()
            ),
            Pick::Time(a, b) if a == b => {
                format!("tune: no note sounds at @{}s (`patina tune` lists them)", a)
            }
            Pick::Time(a, b) => {
                format!("tune: no note in @{}s..{}s (`patina tune` lists them)", a, b)
            }
            Pick::Pitch(a, b, cents) => {
                let to = if a == b { String::new() } else { format!("..{}s", b) };
                let name = notes::name_of(cents);
                format!("tune: no {} at @{}s{} (`patina tune` lists the notes)", name, a, to)
            }
        })
    }
}

impl Select {
    pub fn parse(s: &str) -> Result<Select, String> {
        if s == "all" {
            return Ok(Select::All);
        }
        s.split(',').map(Pick::parse).collect::<Result<_, _>>().map(Select::Some)
    }

    /// Is note number `k` (from 1) named?
    pub fn has(&self, k: usize, n: &Note) -> bool {
        match self {
            Select::All => true,
            Select::Some(picks) => picks.iter().any(|p| p.has(k, n)),
        }
    }

    fn missing(&self, notes: &[Note]) -> Vec<String> {
        match self {
            Select::All => Vec::new(),
            Select::Some(picks) => picks.iter().filter_map(|p| p.missing(notes)).collect(),
        }
    }
}

/// A note written on the vocal track's lane: the melody it should sing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Written {
    /// Seconds on the take's clock (0 = the take's first sample).
    pub start: f64,
    pub end: f64,
    pub cents: f64,
}

/// What a song asks of one take.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub scale: Option<Scale>,
    /// 0..1: how far onsets move to the written melody's, and those with no
    /// written note to the grid. Not set: 1 with a grid, else 0.
    pub timing: Option<f64>,
    /// Grid spacing, beats.
    pub grid: Option<f64>,
    /// The grid on the take's clock, seconds (`set_grid`).
    pub grid_lines: Vec<f64>,
    pub defaults: NoteSettings,
    /// `tune` lines, in order (later ones win).
    pub edits: Vec<(Select, NoteSettings)>,
    /// Where `tune` lines cut and join notes, before any note is named.
    pub cuts: Cuts,
    pub melody: Vec<Written>,
}

pub const LINE_USAGE: &str = "tune needs a track, the notes and what to do with them: \
    tune TRACK 3 pitch=E4 (notes: 3, 3..5, 2,4, @1.42s, @1.42s:E3, all), \
    tune TRACK cut @1.42s, tune TRACK join @1.02s..2.1s";

impl Request {
    /// A `tune` line after its track's name: `NOTES key=value...`,
    /// `cut @1.42s,@1.9s` or `join @1.02s..2.1s`.
    pub fn read_line(&mut self, line: &str) -> Result<(), String> {
        let mut words = line.split_whitespace();
        let notes = words.next().ok_or(LINE_USAGE)?;
        if notes == "cut" || notes == "join" {
            let wrong = || format!("tune: '{}': write cut @1.42s or join @1.02s..2.1s", line);
            let Ok(Select::Some(picks)) = Select::parse(words.next().ok_or_else(wrong)?) else {
                return Err(wrong());
            };
            for pick in picks {
                match pick {
                    Pick::Time(a, b) if notes == "cut" && a == b => self.cuts.cut.push(a),
                    Pick::Time(a, b) if notes == "join" && a < b => self.cuts.join.push((a, b)),
                    _ => return Err(wrong()),
                }
            }
            return words.next().map_or(Ok(()), |_| Err(wrong()));
        }
        let select = Select::parse(notes)?;
        let mut set = NoteSettings::default();
        for word in words {
            if !set.parse_option(word)? {
                return Err(format!(
                    "tune: unknown option '{}' (pitch= correct= drift= vibrato= transition= formant= note_gain= shift= len=)",
                    word
                ));
            }
        }
        self.edits.push((select, set));
        Ok(())
    }
}

impl Request {
    /// Lay the grid over a take `secs` long that starts on beat `at`.
    /// `secs_of` is the take's time at a beat of the song.
    pub fn set_grid(&mut self, at: f64, secs: f64, secs_of: &dyn Fn(f64) -> f64) {
        let Some(step) = self.grid else { return };
        let mut k = (at / step).floor();
        self.grid_lines.clear();
        // one line past the end, for a last note that is early
        while self.grid_lines.last().map_or(true, |&t| t < secs) {
            self.grid_lines.push(secs_of(k * step));
            k += 1.0;
        }
    }
}

/// A note's plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The sung center and the new one, cents.
    pub from: f64,
    pub to: f64,
    /// Where the target came from: "scale", "melody", "set", "keep", or
    /// "glide" (a short slurred note riding its neighbours' moves).
    pub why: &'static str,
    pub drift: f64,
    pub vibrato: f64,
    pub transition: Option<f64>,
    pub formant: f64,
    pub gain_db: f64,
    /// Output seconds (on the take's clock, after the time map).
    pub out_start: f64,
    pub out_end: f64,
}

impl Plan {
    /// The pitch stays as it was sung.
    fn still(&self) -> bool {
        self.to == self.from && self.drift == 1.0 && self.vibrato == 1.0
    }
}

/// The take's analysis.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub rate: u32,
    pub track: PitchTrack,
    pub notes: Vec<Note>,
    pub curves: Curves,
    pub runs: Vec<(usize, usize)>,
    /// Hand-set borders that could not be set.
    pub warnings: Vec<String>,
}

impl Analysis {
    /// Cut the take into notes again, with these borders set by hand (the
    /// slow part, the pitch track, is kept).
    pub fn cut(&mut self, cuts: &Cuts) {
        (self.notes, self.curves, self.warnings) = notes::detect(&self.track, cuts);
    }
}

pub fn mono_of(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).map(|(l, r)| 0.5 * (l + r)).collect()
}

pub fn analyze(mono: &[f32], rate: u32) -> Analysis {
    let track = pyin::track(mono, rate as f32);
    let runs = notes::voiced_runs(&track);
    let (notes, curves, warnings) = notes::detect(&track, &Cuts::default());
    Analysis {
        rate,
        track,
        notes,
        curves,
        runs,
        warnings,
    }
}

/// A corrected take.
#[derive(Clone, Debug)]
pub struct Corrected {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// How many samples before the take's first one these start: as many as
    /// a first onset was moved back, so that what is sung before it (an "s")
    /// is kept. Plans and map stay on the take's clock.
    pub lead: usize,
    pub plans: Vec<Plan>,
    pub map: TimeMap,
    /// Per take frame: the target pitch, cents (NaN where unvoiced).
    pub target: Vec<f64>,
    /// Lines worth telling the song's author (moved notes that collided).
    pub warnings: Vec<String>,
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The grid never makes a note longer or shorter than by this factor. With
/// the attack keeping its speed that holds the vowel within the 0.5 to 2 that
/// the re-singing is made for.
const STRETCH: f64 = 1.5;

/// What is sung right before a note keeps its own time, up to this long: its
/// consonant, seconds.
const CONSONANT: f64 = 0.12;
/// No note is planned shorter than this, seconds.
const SHORTEST: f64 = 0.03;

/// Where every note starts and ends with its onset on the grid, `amount` of
/// the way, and the onsets that were left where they were sung.
///
/// Every line takes the note that starts nearest to it, and the notes between
/// two such notes move along, so they keep their order and a fast run is not
/// piled onto one line. A rest takes up the difference (its last 120 ms, the
/// consonant, stay whole); only legato notes stretch, and one that would
/// stretch too far leaves its onset, or the next one, where it was sung.
fn to_grid(notes: &[Note], lines: &[f64], amount: f64) -> (Vec<(f64, f64)>, Vec<f64>) {
    let mut taken: Vec<(usize, f64)> = Vec::new(); // (line, onset)
    for n in notes {
        let off = |i: usize| (lines[i] - n.start).abs();
        let next = lines.partition_point(|&t| t < n.start);
        let near = [next.wrapping_sub(1), next].into_iter().filter(|&i| i < lines.len());
        let Some(line) = near.min_by(|&a, &b| off(a).total_cmp(&off(b))) else {
            continue;
        };
        match taken.last_mut() {
            Some((last, onset)) if *last == line => {
                if off(line) < (lines[line] - *onset).abs() {
                    *onset = n.start;
                }
            }
            _ => taken.push((line, n.start)),
        }
    }
    let mut map = TimeMap {
        knots: taken
            .into_iter()
            .map(|(line, onset)| (onset + amount * (lines[line] - onset), onset))
            .collect(),
    };
    let mut left = Vec::new();
    loop {
        let placed: Vec<(f64, f64)> = notes
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let start = map.to_out(n.start);
                let end = match notes.get(k + 1) {
                    Some(next) if next.joined => map.to_out(next.start),
                    Some(next) => {
                        let consonant = (next.start - n.end).min(CONSONANT);
                        (start + n.len()).min(map.to_out(next.start) - consonant)
                    }
                    None => start + n.len(),
                };
                (start, end)
            })
            .collect();
        let strained = notes.iter().zip(&placed).position(|(n, p)| {
            let ratio = (p.1 - p.0) / n.len();
            !(1.0 / STRETCH..=STRETCH).contains(&ratio)
        });
        let Some(k) = strained else {
            return (placed, left);
        };
        // of the two moved onsets around that note, let the further one go
        let after = map.knots.partition_point(|&(_, t)| t <= notes[k].start);
        let moved = |i: usize| map.knots.get(i).map_or(0.0, |&(o, t)| (o - t).abs());
        let before = after.saturating_sub(1);
        let go = if moved(after) > moved(before) { after } else { before };
        if moved(go) == 0.0 {
            return (placed, left);
        }
        map.knots[go].0 = map.knots[go].1;
        left.push(map.knots[go].1);
    }
}

/// The first few of these notes, for a message.
fn some_of(notes: &[usize]) -> String {
    let named: Vec<String> = notes.iter().take(8).map(|k| k.to_string()).collect();
    match notes.len() {
        0..=8 => named.join(", "),
        n => format!("{} and {} more", named.join(", "), n - 8),
    }
}

/// Say which notes (from 1) have no written one to go to, and which of two
/// reasons it is: nobody wrote it (`nowhere`), or that isn't clear.
fn left_alone(
    what: &str,
    which: &[usize],
    nowhere: impl Fn(usize) -> bool,
    hint: &str,
    warnings: &mut Vec<String>,
) {
    let (new, unclear): (Vec<usize>, Vec<usize>) = which.iter().partition(|&&k| nowhere(k));
    for (notes, why) in [(unclear, "no written note is clearly its own"), (new, "written nowhere")] {
        if !notes.is_empty() {
            warnings.push(format!("tune: {} for {}: {}{}", what, some_of(&notes), why, hint));
        }
    }
}

/// Where every onset goes with a written melody, `amount` of the way, and the
/// notes (from 1) that stay because no written one is clearly theirs.
///
/// A note that begins a written one goes to it. Its further pieces move along
/// between the notes around them, and so does what nobody wrote if it is
/// slurred to them. Any other note stays where it was sung, or goes to its
/// place on the grid (`placed`), unless a neighbour has moved past that.
fn to_melody(
    notes: &[Note],
    found: &[Found],
    melody: &[Written],
    amount: f64,
    placed: Option<&[(f64, f64)]>,
) -> (Vec<f64>, Vec<usize>) {
    // sung in one breath with something written
    let slurred = |k: usize| {
        let from = (1..=k).rev().find(|&i| !notes[i].joined).unwrap_or(0);
        let to = (k + 1..notes.len()).find(|&i| !notes[i].joined).unwrap_or(notes.len());
        found[from..to].iter().any(|f| f.part != Part::Unwritten)
    };
    let mut goes: Vec<Option<f64>> = notes
        .iter()
        .zip(found)
        .map(|(n, f)| match f.part {
            Part::Begins(i) if f.place => Some(n.start + amount * (melody[i].start - n.start)),
            _ => None,
        })
        .collect();
    let mut lost = Vec::new();
    let mut before = f64::NEG_INFINITY;
    for (k, n) in notes.iter().enumerate() {
        // (nobody can sing two written notes that begin together)
        goes[k] = goes[k].filter(|at| before + SHORTEST <= *at);
        let along = found[k].place && (matches!(found[k].part, Part::Goes(_)) || slurred(k));
        if goes[k].is_none() && !along {
            let at = placed.map_or(n.start, |p| p[k].0);
            let after = goes[k + 1..].iter().flatten().next().copied().unwrap_or(f64::INFINITY);
            if before + SHORTEST <= at && at + SHORTEST <= after {
                goes[k] = Some(at);
            }
            if placed.is_none() {
                lost.push(k + 1);
            }
        }
        before = goes[k].unwrap_or(before);
    }
    let knots = goes.iter().zip(notes).filter_map(|(at, n)| at.map(|at| (at, n.start))).collect();
    let map = TimeMap { knots };
    (notes.iter().map(|n| map.to_out(n.start)).collect(), lost)
}

/// Decide every note's plan. `secs_per_beat(take_secs)` is the song's
/// beat length where the take is at that moment.
pub fn plan(
    an: &Analysis,
    req: &Request,
    secs_per_beat: &dyn Fn(f64) -> f64,
) -> (Vec<Plan>, Vec<String>) {
    let mut warnings = an.warnings.clone();
    let notes = &an.notes;
    for (sel, _) in &req.edits {
        warnings.extend(sel.missing(notes));
    }
    let found = follow::follow(notes, &req.melody);
    let timing = req.timing.unwrap_or(if req.grid.is_some() { 1.0 } else { 0.0 });
    let on_grid = (!req.grid_lines.is_empty()).then(|| to_grid(notes, &req.grid_lines, timing));
    if let Some((_, left)) = &on_grid {
        // (a written note goes where it is written all the same)
        let stay = |(n, f): &(&Note, &Found)| f.part == Part::Unwritten && left.contains(&n.start);
        let count = notes.iter().zip(&found).filter(stay).count();
        if count > 0 {
            warnings.push(format!(
                "tune: {} onsets stay where they were sung: the grid would stretch a note too far",
                count
            ));
        }
    }
    let placed = on_grid.map(|(placed, _)| placed);
    let mut onsets = None;
    if timing > 0.0 && !req.melody.is_empty() {
        let (starts, lost) = to_melody(notes, &found, &req.melody, timing, placed.as_deref());
        onsets = Some(starts);
        left_alone("time as sung", &lost, |k| found[k - 1].place, "", &mut warnings);
    }
    let mut plans: Vec<Plan> = Vec::with_capacity(notes.len());
    // what the hand asks of each note's time: later by, and how long, beats
    let mut by_hand = Vec::with_capacity(notes.len());
    // notes whose pitch no written one says
    let mut alone = Vec::with_capacity(notes.len());
    for (k, n) in notes.iter().enumerate() {
        let mut s = req.defaults.clone();
        for (sel, e) in &req.edits {
            if sel.has(k + 1, n) {
                s = e.over(&s);
            }
        }
        // the written note that is its own, or if that isn't clear, the one
        // it is sung over
        let own = if found[k].pitch { found[k].tone } else { found[k].over };
        let (target, why) = match s.pitch {
            Some(PitchSet::To(c)) => (c, "set"),
            Some(PitchSet::By(d)) => (n.center + d, "set"),
            Some(PitchSet::Keep) => (n.center, "keep"),
            None => match (own, &req.scale) {
                (Some(i), _) => (req.melody[i].cents, "melody"),
                (None, Some(sc)) => (sc.snap(n.center), "scale"),
                (None, None) => (n.center, "keep"),
            },
        };
        alone.push(!req.melody.is_empty() && s.pitch.is_none() && own.is_none());
        // an explicit pitch is where the note goes; `correct` scales a
        // snap (scale or melody)
        let amount = match why {
            "scale" | "melody" => s.correct.unwrap_or(1.0),
            _ => 1.0,
        };
        let to = n.center + amount * (target - n.center);
        plans.push(Plan {
            from: n.center,
            to,
            why,
            drift: s.drift.unwrap_or(1.0),
            vibrato: s.vibrato.unwrap_or(1.0),
            transition: s.transition.flatten(),
            formant: s.formant.unwrap_or(0.0),
            gain_db: s.gain.unwrap_or(0.0),
            out_start: n.start,
            out_end: n.end,
        });
        let p = &mut plans[k];
        if let Some(starts) = &onsets {
            (p.out_start, p.out_end) = (starts[k], starts[k] + n.len());
        } else if let Some(placed) = &placed {
            (p.out_start, p.out_end) = placed[k];
        }
        by_hand.push((s.shift, s.len));
    }
    // A note that timing moved on to the next one ends sooner and leaves room
    // for the consonant between them: every onset gets where it is asked to.
    if timing > 0.0 {
        for k in 1..plans.len() {
            if !notes[k].joined {
                let consonant = (notes[k].start - notes[k - 1].end).min(CONSONANT);
                let room = (plans[k].out_start - consonant).max(plans[k - 1].out_start + SHORTEST);
                plans[k - 1].out_end = plans[k - 1].out_end.min(room);
            }
        }
    }
    for ((p, n), (shift, len)) in plans.iter_mut().zip(notes).zip(by_hand) {
        let spb = secs_per_beat(n.start);
        if let Some(b) = shift {
            p.out_start += b * spb;
            p.out_end += b * spb;
        }
        if let Some(l) = len {
            p.out_end = p.out_start + l * spb;
        }
    }
    // A short note slurred between neighbours (under 100 ms) is part of
    // the glide, not a note to land on: unless an edit names its pitch it
    // moves with its neighbours, by the mean of their moves.
    for k in 0..plans.len() {
        let n = &notes[k];
        let snapped = matches!(plans[k].why, "scale" | "melody") || alone[k];
        let next_joined = k + 1 < notes.len() && notes[k + 1].joined;
        if !snapped || n.len() >= 0.1 || !(n.joined || next_joined) {
            continue;
        }
        let mut moves = Vec::new();
        if n.joined && k > 0 && notes[k - 1].len() >= 0.1 {
            moves.push(plans[k - 1].to - plans[k - 1].from);
        }
        if next_joined && notes[k + 1].len() >= 0.1 {
            moves.push(plans[k + 1].to - plans[k + 1].from);
        }
        let d = if moves.is_empty() {
            0.0
        } else {
            moves.iter().sum::<f64>() / moves.len() as f64
        };
        plans[k].to = plans[k].from + d;
        plans[k].why = "glide";
        alone[k] = false;
    }
    let doubt = |&k: &usize| found[k].over.is_some() && plans[k].why == "melody";
    let doubt: Vec<usize> = (0..notes.len()).filter(doubt).map(|k| k + 1).collect();
    left_alone("pitch by what is written there", &doubt, |_| false, "", &mut warnings);
    let alone: Vec<usize> = (0..notes.len()).filter(|&k| alone[k]).map(|k| k + 1).collect();
    let (pitch, hint) = match req.scale {
        Some(_) => ("pitch by the scale", ""),
        None => ("pitch as sung", " (scale= would tune them)"),
    };
    left_alone(pitch, &alone, |k| found[k - 1].pitch, hint, &mut warnings);
    // legato pairs stay joined: a moved onset moves the note before's end
    for k in 1..plans.len() {
        if notes[k].joined {
            plans[k - 1].out_end = plans[k].out_start;
        }
    }
    // keep order: no note too short, none before the end of the one before
    for k in 0..plans.len() {
        if k > 0 && plans[k].out_start < plans[k - 1].out_end - 1e-9 {
            if !notes[k].joined {
                warnings.push(format!(
                    "tune: note {} would start before note {} ends; it starts as {} ends",
                    k + 1,
                    k,
                    k
                ));
            }
            plans[k].out_start = plans[k - 1].out_end;
        }
        plans[k].out_end = plans[k].out_end.max(plans[k].out_start + SHORTEST);
    }
    (plans, warnings)
}

/// (Lab only: `plan` as it is on main with the waiting fix, 81a40ced.)
pub fn mains_plan(
    an: &Analysis,
    req: &Request,
    secs_per_beat: &dyn Fn(f64) -> f64,
) -> (Vec<Plan>, Vec<String>) {
    let mut warnings = an.warnings.clone();
    let notes = &an.notes;
    for (sel, _) in &req.edits {
        warnings.extend(sel.missing(notes));
    }
    // the written note each sung note sings: most overlap, else nearest onset within 250 ms
    let written: Vec<Option<usize>> = notes
        .iter()
        .map(|n| {
            let mut best = None;
            let mut best_ov = 0.0;
            for (i, w) in req.melody.iter().enumerate() {
                let ov = n.end.min(w.end) - n.start.max(w.start);
                if ov > best_ov {
                    best_ov = ov;
                    best = Some(i);
                }
            }
            best.or_else(|| {
                req.melody
                    .iter()
                    .enumerate()
                    .map(|(i, w)| (i, (w.start - n.start).abs()))
                    .filter(|x| x.1 < 0.25)
                    .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
                    .map(|x| x.0)
            })
        })
        .collect();
    let timing = req.timing.unwrap_or(if req.grid.is_some() { 1.0 } else { 0.0 });
    let on_grid = (!req.grid_lines.is_empty()).then(|| to_grid(notes, &req.grid_lines, timing));
    if let Some((_, left)) = &on_grid {
        // (a written note goes where it is written all the same)
        let stay = |(n, w): &(&Note, &Option<usize>)| w.is_none() && left.contains(&n.start);
        let count = notes.iter().zip(&written).filter(stay).count();
        if count > 0 {
            warnings.push(format!(
                "tune: {} onsets stay where they were sung: the grid would stretch a note too far",
                count
            ));
        }
    }
    let mut plans: Vec<Plan> = Vec::with_capacity(notes.len());
    // what the hand asks of each note's time: later by, and how long, beats
    let mut by_hand = Vec::with_capacity(notes.len());
    for (k, n) in notes.iter().enumerate() {
        let mut s = req.defaults.clone();
        for (sel, e) in &req.edits {
            if sel.has(k + 1, n) {
                s = e.over(&s);
            }
        }
        let (target, why) = match s.pitch {
            Some(PitchSet::To(c)) => (c, "set"),
            Some(PitchSet::By(d)) => (n.center + d, "set"),
            Some(PitchSet::Keep) => (n.center, "keep"),
            None => match (written[k], &req.scale) {
                (Some(i), _) => (req.melody[i].cents, "melody"),
                (None, Some(sc)) => (sc.snap(n.center), "scale"),
                (None, None) => (n.center, "keep"),
            },
        };
        // an explicit pitch is where the note goes; `correct` scales a
        // snap (scale or melody)
        let amount = match why {
            "scale" | "melody" => s.correct.unwrap_or(1.0),
            _ => 1.0,
        };
        let to = n.center + amount * (target - n.center);
        plans.push(Plan {
            from: n.center,
            to,
            why,
            drift: s.drift.unwrap_or(1.0),
            vibrato: s.vibrato.unwrap_or(1.0),
            transition: s.transition.flatten(),
            formant: s.formant.unwrap_or(0.0),
            gain_db: s.gain.unwrap_or(0.0),
            out_start: n.start,
            out_end: n.end,
        });
        // timing: onsets toward the written melody (first sung note of a
        // written one), or the grid where nothing is written
        let first_of_written = written[k].is_some() && (k == 0 || written[k - 1] != written[k]);
        let p = plans.last_mut().unwrap();
        if written[k].is_none() {
            if let Some((placed, _)) = &on_grid {
                (p.out_start, p.out_end) = placed[k];
            }
        } else if timing > 0.0 && first_of_written {
            let w = req.melody[written[k].unwrap()];
            let d = timing * (w.start - n.start);
            p.out_start += d;
            p.out_end += d;
        } else if timing > 0.0 && k > 0 {
            // a later piece of the same written note rides with the first
            let d = plans[k - 1].out_start - notes[k - 1].start;
            plans[k].out_start += d;
            plans[k].out_end += d;
        }
        by_hand.push((s.shift, s.len));
    }
    // A note that timing moved on to the next one ends sooner and leaves room
    // for the consonant between them: every onset gets where it is asked to.
    if timing > 0.0 {
        for k in 1..plans.len() {
            if !notes[k].joined {
                let consonant = (notes[k].start - notes[k - 1].end).min(CONSONANT);
                let room = (plans[k].out_start - consonant).max(plans[k - 1].out_start + SHORTEST);
                plans[k - 1].out_end = plans[k - 1].out_end.min(room);
            }
        }
    }
    for ((p, n), (shift, len)) in plans.iter_mut().zip(notes).zip(by_hand) {
        let spb = secs_per_beat(n.start);
        if let Some(b) = shift {
            p.out_start += b * spb;
            p.out_end += b * spb;
        }
        if let Some(l) = len {
            p.out_end = p.out_start + l * spb;
        }
    }
    // A short note slurred between neighbours (under 100 ms) is part of
    // the glide, not a note to land on: unless an edit names its pitch it
    // moves with its neighbours, by the mean of their moves.
    for k in 0..plans.len() {
        let n = &notes[k];
        let snapped = matches!(plans[k].why, "scale" | "melody");
        let next_joined = k + 1 < notes.len() && notes[k + 1].joined;
        if !snapped || n.len() >= 0.1 || !(n.joined || next_joined) {
            continue;
        }
        let mut moves = Vec::new();
        if n.joined && k > 0 && notes[k - 1].len() >= 0.1 {
            moves.push(plans[k - 1].to - plans[k - 1].from);
        }
        if next_joined && notes[k + 1].len() >= 0.1 {
            moves.push(plans[k + 1].to - plans[k + 1].from);
        }
        let d = if moves.is_empty() {
            0.0
        } else {
            moves.iter().sum::<f64>() / moves.len() as f64
        };
        plans[k].to = plans[k].from + d;
        plans[k].why = "glide";
    }
    // legato pairs stay joined: a moved onset moves the note before's end
    for k in 1..plans.len() {
        if notes[k].joined {
            plans[k - 1].out_end = plans[k].out_start;
        }
    }
    // keep order: no note too short, none before the end of the one before
    for k in 0..plans.len() {
        if k > 0 && plans[k].out_start < plans[k - 1].out_end - 1e-9 {
            if !notes[k].joined {
                warnings.push(format!(
                    "tune: note {} would start before note {} ends; it starts as {} ends",
                    k + 1,
                    k,
                    k
                ));
            }
            plans[k].out_start = plans[k - 1].out_end;
        }
        plans[k].out_end = plans[k].out_end.max(plans[k].out_start + SHORTEST);
    }
    (plans, warnings)
}

/// The time map a plan asks for (seconds on both sides), as sample knots.
pub fn time_map(notes: &[Note], plans: &[Plan], rate: f64) -> TimeMap {
    let moved = notes
        .iter()
        .zip(plans)
        .any(|(n, p)| (n.start - p.out_start).abs() > 1e-6 || (n.end - p.out_end).abs() > 1e-6);
    if !moved {
        return TimeMap::identity();
    }
    let mut knots: Vec<(f64, f64)> = Vec::new();
    let push = |o: f64, t: f64, knots: &mut Vec<(f64, f64)>| {
        if let Some(&(lo, lt)) = knots.last() {
            if o <= lo + 1e-6 || t <= lt + 1e-6 {
                return;
            }
        }
        knots.push((o, t));
    };
    for (k, (n, p)) in notes.iter().zip(plans).enumerate() {
        // the consonant before an unjoined note keeps its own time
        if k > 0 && !n.joined {
            let gap_in = n.start - notes[k - 1].end;
            let gap_out = p.out_start - plans[k - 1].out_end;
            let c = CONSONANT.min(gap_in).min(gap_out);
            if c > 0.005 {
                push(p.out_start - c, n.start - c, &mut knots);
            }
        }
        push(p.out_start, n.start, &mut knots);
        let (lin, lout) = (n.end - n.start, p.out_end - p.out_start);
        let attack = 0.04f64.min(lin / 3.0).min(lout / 3.0);
        if attack > 0.005 {
            push(p.out_start + attack, n.start + attack, &mut knots);
        }
        push(p.out_end, n.end, &mut knots);
    }
    TimeMap {
        knots: knots
            .into_iter()
            .map(|(o, t)| (o * rate, t * rate))
            .collect(),
    }
}

/// Build the target pitch line (cents per take frame) for the plans.
pub fn target_curve(an: &Analysis, plans: &[Plan]) -> Vec<f64> {
    let hop = an.track.hop;
    let n = an.track.len();
    let pitch = &an.curves.pitch;
    let slow = &an.curves.slow;
    let mut q = vec![f64::NAN; n];
    // the regular line inside every note
    for (note, p) in an.notes.iter().zip(plans) {
        for j in note.a..note.b.min(n) {
            if pitch[j].is_nan() {
                continue;
            }
            // a note nobody moved is the sung line itself, not a rounding error off it
            q[j] = if p.still() {
                pitch[j]
            } else {
                p.to + p.drift * (slow[j] - note.center) + p.vibrato * (pitch[j] - slow[j])
            };
        }
    }
    // transitions between legato notes, found on the pitch lightly
    // smoothed (35 ms) so vibrato does not hide where a step is
    let light: Vec<f64> = {
        let filled: Vec<f64> = pitch
            .iter()
            .map(|v| if v.is_nan() { 0.0 } else { *v })
            .collect();
        let m = notes::moving_average(&filled, 7);
        m.iter()
            .zip(pitch)
            .map(|(a, p)| if p.is_nan() { f64::NAN } else { *a })
            .collect()
    };
    let ramp = (0.020 / hop).round().max(1.0) as isize;
    let max_side = (0.150 / hop) as usize;
    let min_side = (0.020 / hop).round() as usize;
    for k in 1..an.notes.len() {
        let (na, nb) = (&an.notes[k - 1], &an.notes[k]);
        if !nb.joined {
            continue;
        }
        let (pa, pb) = (&plans[k - 1], &plans[k]);
        let b = nb.a;
        let dc = (nb.center - na.center).abs().max(1.0);
        // where the sung line leaves the note before and settles on this one
        let mut l = b;
        while l > na.a && b - l < max_side && (light[l - 1] - na.center).abs() > 0.3 * dc {
            l -= 1;
        }
        let mut r = b;
        while r < nb.b && r - b < max_side && (light[r] - nb.center).abs() > 0.3 * dc {
            r += 1;
        }
        // The whole transition, its blend ramps included, stays inside
        // the two notes' edges (what `notes::core` trims, 15% a side, at
        // most 60 ms; 40% for an asked `transition=`): a correction never
        // reaches into a note's core from its neighbour, so it cannot add
        // drift there or move a note nobody edited. A neighbour that is
        // not moving takes none of it.
        let edge = |n: &Note, frac: f64| -> usize {
            let len = (n.b - n.a) as f64;
            let t = if pb.transition.is_some() {
                len * frac
            } else {
                (len * 0.15).min(0.060 / hop)
            };
            (t as usize).saturating_sub(ramp as usize)
        };
        let side_a = if pa.still() && pb.transition.is_none() {
            0
        } else {
            edge(na, 0.4)
        };
        let side_b = if pb.still() && pb.transition.is_none() {
            0
        } else {
            edge(nb, 0.4)
        };
        let l = l
            .min(b.saturating_sub(min_side))
            .max(b.saturating_sub(side_a))
            .max(na.a);
        let r = r.max(b + min_side).min(b + side_b).min(nb.b);
        // the line inside the transition
        let alt = |j: usize| -> f64 {
            let fast = pitch[j] - slow[j];
            match pb.transition {
                None => {
                    // As sung, read by each note's own settings and blended:
                    // with drift and vibrato at 1 this is the sung slide with
                    // its ends moved to the new centers; a note asked to hold
                    // flatter keeps its edge as flat as its core, so the
                    // slide never splices the raw sung wobble back in.
                    let u = smoothstep((j as f64 - l as f64) / (r - l).max(1) as f64);
                    let s = if slow[j].is_nan() { pitch[j] } else { slow[j] };
                    let line =
                        |p: &Plan, c: f64| p.to + p.drift * (s - c) + p.vibrato * (pitch[j] - s);
                    line(pa, na.center) * (1.0 - u) + line(pb, nb.center) * u
                }
                Some(ms) => {
                    let h = 0.5 * ms / 1000.0 / hop;
                    let u = if h < 0.5 {
                        if (j as f64) < b as f64 {
                            0.0
                        } else {
                            1.0
                        }
                    } else {
                        smoothstep((j as f64 - (b as f64 - h)) / (2.0 * h))
                    };
                    let v = pa.vibrato * (1.0 - u) + pb.vibrato * u;
                    pa.to + (pb.to - pa.to) * u + v * fast
                }
            }
        };
        let (lo, hi) = match pb.transition {
            Some(ms) => {
                let h = (0.5 * ms / 1000.0 / hop).ceil() as usize;
                (
                    l.min(b.saturating_sub(h))
                        .max(b.saturating_sub(side_a))
                        .max(na.a),
                    r.max(b + h).min(b + side_b).min(nb.b),
                )
            }
            None => (l, r),
        };
        if lo >= hi {
            continue;
        }
        // ramps only on a side that moves
        let lo_i = lo as isize - if side_a > 0 { ramp } else { 0 };
        let hi_i = hi as isize + if side_b > 0 { ramp } else { 0 };
        for ji in lo_i.max(na.a as isize)..hi_i.min(nb.b as isize) {
            let j = ji as usize;
            if pitch[j].is_nan() || q[j].is_nan() {
                continue;
            }
            let w = if ji < lo as isize {
                (ji - lo_i) as f64 / ramp as f64
            } else if ji >= hi as isize {
                (hi_i - ji) as f64 / ramp as f64
            } else {
                1.0
            };
            let w = smoothstep(w);
            q[j] = (1.0 - w) * q[j] + w * alt(j);
        }
    }
    q
}

/// Formant (semitones) and gain (a factor, so that a note can be off) per
/// frame. A note's settings fade out over 20 ms beyond its ends. Where two
/// notes' ramps lie on top of each other they share the frame, so neighbours
/// with the same setting keep it across their border.
fn throat_and_level(
    notes: &[Note],
    plans: &[Plan],
    frames: usize,
    hop: f64,
) -> (Vec<f64>, Vec<f64>) {
    let mut formant = vec![0.0f64; frames];
    let mut gain = vec![0.0f64; frames];
    let mut share = vec![0.0f64; frames];
    let ramp = (0.02 / hop).max(1.0);
    for (note, p) in notes.iter().zip(plans) {
        let a = note.a as f64 - ramp;
        let b = note.b as f64 + ramp;
        for j in (a.max(0.0) as usize)..(b.min(frames as f64) as usize) {
            let jf = j as f64;
            let w = ((jf - a) / ramp).min((b - jf) / ramp).clamp(0.0, 1.0);
            share[j] += w;
            formant[j] += w * p.formant;
            gain[j] += w * (10f64.powf(p.gain_db / 20.0) - 1.0);
        }
    }
    for j in 0..frames {
        let w = share[j].max(1.0);
        formant[j] /= w;
        gain[j] = 1.0 + gain[j] / w;
    }
    (formant, gain)
}

/// Correct a take: plans in, audio out.
pub fn correct(left: &[f32], right: &[f32], an: &Analysis, plans: &[Plan]) -> Corrected {
    let rate = an.rate as f64;
    let hop = an.track.hop;
    let n = an.track.len();
    let target = target_curve(an, plans);
    // shift per frame (cents); frames off any note borrow the nearest note's edge
    let mut shift = vec![f64::NAN; n];
    for j in 0..n {
        if !target[j].is_nan() && !an.curves.pitch[j].is_nan() {
            shift[j] = target[j] - an.curves.pitch[j];
        }
    }
    let reach = (0.05 / hop) as usize;
    let filled = {
        let mut f = shift.clone();
        for j in 0..n {
            if !f[j].is_nan() {
                continue;
            }
            let mut v = 0.0;
            for d in 1..=reach {
                if j >= d && !shift[j - d].is_nan() {
                    v = shift[j - d];
                    break;
                }
                if j + d < n && !shift[j + d].is_nan() {
                    v = shift[j + d];
                    break;
                }
            }
            f[j] = v;
        }
        f
    };
    let frame_val = |v: &[f64], pos: f64| -> f64 {
        let x = pos / rate / hop;
        let j = x.floor().max(0.0) as usize;
        if j + 1 >= v.len() {
            return *v.last().unwrap_or(&0.0);
        }
        let f = x - j as f64;
        v[j] * (1.0 - f) + v[j + 1] * f
    };
    let (formant, gain) = throat_and_level(&an.notes, plans, n, hop);
    // analysis marks over the voiced runs (bridged gaps follow the filled line)
    let runs_s: Vec<(f64, f64)> = an
        .runs
        .iter()
        .map(|&(a, b)| (a as f64 * hop * rate, (b as f64 - 0.5) * hop * rate))
        .collect();
    let pitch = &an.curves.pitch;
    let f0_at = |pos: f64| -> f64 {
        let j = ((pos / rate / hop).round().max(0.0) as usize).min(n.saturating_sub(1));
        if n == 0 || pitch[j].is_nan() {
            0.0
        } else {
            pyin::hz_of(pitch[j])
        }
    };
    let mono = mono_of(left, right);
    let marks: Vec<Mark> = resynth::marks(&mono, an.rate as f32, &f0_at, &runs_s);
    let map = time_map(&an.notes, plans, rate);
    let lead = (-map.to_out(0.0)).round().max(0.0);
    let out_len = (lead + map.to_out(left.len() as f64)).round().max(0.0) as usize;
    let from_lead = TimeMap {
        knots: map.knots.iter().map(|&(o, t)| (o + lead, t)).collect(),
    };
    let ratio = |pos: f64| 2f64.powf(frame_val(&filled, pos) / 1200.0);
    let fmt = |pos: f64| 2f64.powf(frame_val(&formant, pos) / 12.0);
    let gn = |pos: f64| frame_val(&gain, pos);
    let ctl = resynth::Controls {
        ratio: &ratio,
        formant: &fmt,
        gain: &gn,
    };
    let mut outs = resynth::render(&[left, right], &marks, &from_lead, out_len, &ctl);
    let right_out = outs.pop().unwrap_or_default();
    let left_out = outs.pop().unwrap_or_default();
    Corrected {
        left: left_out,
        right: right_out,
        lead: lead as usize,
        plans: plans.to_vec(),
        map,
        target,
        warnings: Vec::new(),
    }
}

/// A `track NAME vocal=take.wav` line and what came of it.
pub struct Vocal {
    pub track: String,
    pub path: String,
    /// The tape-deck slot and channel that play the tuned take.
    pub slot: usize,
    pub channel: u16,
    /// The beat (and song second) the take's first sample lands on.
    pub at_beat: f64,
    pub at_s: f64,
    pub request: Request,
    /// Song seconds at every 1/16 beat from 0: the beat clock the
    /// `shift=`/`len=` edits and the readback speak.
    pub beat_secs: Vec<f64>,
    /// Filled once the song has parsed: the take, its analysis and the
    /// corrected reel.
    pub result: Option<VocalResult>,
}

pub struct VocalResult {
    pub take: std::sync::Arc<crate::sampler::SampleData>,
    pub analysis: Analysis,
    pub corrected: Corrected,
}

impl Vocal {
    /// Song seconds at a beat (linear past the table).
    pub fn secs_of(&self, beat: f64) -> f64 {
        let t = &self.beat_secs;
        if t.len() < 2 {
            return beat * 0.5;
        }
        let x = beat * 16.0;
        let i = (x.floor().max(0.0) as usize).min(t.len() - 2);
        t[i] + (x - i as f64) * (t[i + 1] - t[i])
    }
    /// The beat at a song second.
    pub fn beat_of(&self, secs: f64) -> f64 {
        let t = &self.beat_secs;
        if t.len() < 2 {
            return secs * 2.0;
        }
        let i = t.partition_point(|&v| v <= secs).clamp(1, t.len() - 1) - 1;
        let span = (t[i + 1] - t[i]).max(1e-12);
        (i as f64 + (secs - t[i]) / span) / 16.0
    }
    /// Seconds per beat at a song second.
    pub fn secs_per_beat(&self, secs: f64) -> f64 {
        let b = self.beat_of(secs);
        self.secs_of(b + 1.0 / 16.0) * 16.0 - self.secs_of(b) * 16.0
    }
}

/// Tune every vocal track of a parsed song: read the melody written on
/// its lane (those notes are targets, not sounds), correct the take, put
/// it on its slot and play it once from its `at=` beat.
pub fn resolve(song: &mut crate::song::Song) -> Result<(), String> {
    use crate::song::{EventKind, SongEvent};
    if song.vocals.is_empty() {
        return Ok(());
    }
    let mut vocals = std::mem::take(&mut song.vocals);
    for v in vocals.iter_mut() {
        let ch = v.channel;
        // the written melody: note-ons (with their tuning cents) to note-offs
        let mut open: Vec<(u8, f64, f64)> = Vec::new();
        let mut cents_next: std::collections::HashMap<u8, f32> = std::collections::HashMap::new();
        let mut melody = Vec::new();
        for e in &song.events {
            match e.kind {
                EventKind::Tune {
                    note,
                    channel,
                    cents,
                } if channel == ch => {
                    cents_next.insert(note, cents);
                }
                EventKind::NoteOn { note, channel, .. } if channel == ch => {
                    let c = cents_next.remove(&note).unwrap_or(0.0) as f64;
                    open.push((note, e.time, note as f64 * 100.0 + c));
                }
                EventKind::NoteOff { note, channel } if channel == ch => {
                    if let Some(i) = open.iter().position(|o| o.0 == note) {
                        let (_, t0, c) = open.remove(i);
                        melody.push(Written {
                            start: t0 - v.at_s,
                            end: e.time - v.at_s,
                            cents: c,
                        });
                    }
                }
                _ => {}
            }
        }
        for (_, t0, c) in open {
            melody.push(Written {
                start: t0 - v.at_s,
                end: t0 - v.at_s + 1.0,
                cents: c,
            });
        }
        melody.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
        song.events.retain(|e| {
            !matches!(e.kind,
                EventKind::NoteOn { channel, .. }
                | EventKind::NoteOff { channel, .. }
                | EventKind::Tune { channel, .. }
                | EventKind::Bend { channel, .. } if channel == ch)
        });
        v.request.melody = melody;
        let take = song.samplers[v.slot].data.clone();
        let mono = mono_of(&take.left, &take.right);
        let mut analysis = analyze(&mono, take.rate);
        analysis.cut(&v.request.cuts);
        let at_s = v.at_s;
        let secs = take.frames() as f64 / take.rate.max(1) as f64;
        let mut request = std::mem::take(&mut v.request);
        request.set_grid(v.at_beat, secs, &|beat| v.secs_of(beat) - at_s);
        v.request = request;
        let spb = |t: f64| v.secs_per_beat(at_s + t);
        let (plans, warnings) = plan(&analysis, &v.request, &spb);
        let mut corrected = correct(&take.left, &take.right, &analysis, &plans);
        corrected.warnings = warnings;
        // what a first onset moved back pushes before the take's beat is
        // played before it, but not before the song
        let rate = take.rate.max(1) as f64;
        let early = at_s - corrected.lead as f64 / rate;
        let start = early.max(0.0);
        let cut = (((start - early) * rate).round() as usize).min(corrected.left.len());
        let lost = corrected.left[..cut].iter().chain(&corrected.right[..cut]);
        if lost.fold(0.0f32, |m, x| m.max(x.abs())) > 0.001 {
            corrected.warnings.push(format!(
                "tune: the first {:.0} ms fall before the song starts and are cut off; a later at= keeps them",
                1000.0 * cut as f64 / rate
            ));
        }
        for w in &corrected.warnings {
            song.warnings.push(format!("vocal {}: {}", v.track, w));
        }
        let reel = crate::sampler::SampleData {
            left: corrected.left[cut..].to_vec(),
            right: corrected.right[cut..].to_vec(),
            rate: take.rate,
        };
        let secs = reel.frames() as f64 / reel.rate.max(1) as f64;
        song.samplers[v.slot].data = std::sync::Arc::new(reel);
        let root = song.samplers[v.slot].cfg.root;
        let on = SongEvent {
            time: start,
            kind: EventKind::NoteOn {
                note: root,
                velocity: 1.0,
                channel: ch,
            },
        };
        let off = SongEvent {
            time: start + secs + 0.01,
            kind: EventKind::NoteOff {
                note: root,
                channel: ch,
            },
        };
        for e in [on, off] {
            let i = song.events.partition_point(|x| x.time <= e.time);
            song.events.insert(i, e);
        }
        v.result = Some(VocalResult {
            take,
            analysis,
            corrected,
        });
    }
    song.vocals = vocals;
    Ok(())
}

/// The note table an agent reads: one line per note, each with the name
/// (`@start..end`) that finds it however the take is cut.
pub fn note_table(an: &Analysis, beat_of: Option<&dyn Fn(f64) -> f64>) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "{:>3}  {:<17} {:>6}  {:<10} {:>7} {:>6} {:>12} {:>6}  {}\n",
        "#", "from..to", "beat", "note", "cents", "drift", "vibrato", "dB", "legato"
    ));
    for (k, n) in an.notes.iter().enumerate() {
        let beat = beat_of.map_or("-".to_string(), |f| format!("{:.2}", f(n.start)));
        let vib = n
            .vibrato
            .map_or("-".to_string(), |(r, e)| format!("{:.1}Hz ±{:.0}c", r, e));
        s.push_str(&format!(
            "{:>3}  {:<17} {:>6}  {:<10} {:>7.1} {:>6.0} {:>12} {:>6.1}  {}\n",
            k + 1,
            format!("@{:.2}s..{:.2}s", n.start, n.end),
            beat,
            notes::name_of(n.center),
            n.center / 100.0,
            n.drift,
            vib,
            n.level_db,
            if n.joined { "~" } else { "" }
        ));
    }
    s
}

// (Lab only: open, so that the search can ask the tests.)
pub mod tests {
    use super::*;

    /// A sung-like take: glottal pulses through three formants, along a
    /// pitch line in cents.
    pub(crate) fn sing(line: &dyn Fn(f64) -> f64, secs: f64, rate: f32) -> Vec<f32> {
        let n = (secs * rate as f64) as usize;
        let res = |fc: f64, bw: f64| {
            let r = (-std::f64::consts::PI * bw / rate as f64).exp();
            (
                2.0 * r * (std::f64::consts::TAU * fc / rate as f64).cos(),
                -r * r,
            )
        };
        let fs = [res(650.0, 80.0), res(1100.0, 90.0), res(2600.0, 120.0)];
        let mut st = [[0.0f64; 2]; 3];
        let mut ph = 0.0;
        (0..n)
            .map(|i| {
                let t = i as f64 / rate as f64;
                ph += pyin::hz_of(line(t)) / rate as f64;
                let mut x = if ph >= 1.0 {
                    ph -= 1.0;
                    1.0
                } else {
                    0.0
                };
                for (k, &(c, d)) in fs.iter().enumerate() {
                    let y = x + c * st[k][0] + d * st[k][1];
                    st[k][1] = st[k][0];
                    st[k][0] = y;
                    x = y;
                }
                (x * 0.002) as f32
            })
            .collect()
    }

    #[test]
    fn a_flat_take_lands_on_the_scale_and_keeps_its_vibrato_and_throat() {
        let rate = 44100.0;
        // A3 sung 35 cents flat with a 5.5 Hz +/-40 cent vibrato, a slide,
        // then C4 25 cents sharp, steady
        let line = |t: f64| {
            if t < 0.9 {
                5665.0 + 40.0 * (std::f64::consts::TAU * 5.5 * t).sin()
            } else if t < 0.98 {
                5665.0 + (6025.0 - 5665.0) * (t - 0.9) / 0.08
            } else {
                6025.0
            }
        };
        let x = sing(&line, 1.7, rate);
        let an = analyze(&x, rate as u32);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        let req = Request {
            scale: Some(Scale::parse("A:minor").unwrap()),
            ..Default::default()
        };
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        assert_eq!(plans[0].to, 5700.0);
        assert_eq!(plans[1].to, 6000.0);
        let cor = correct(&x, &x, &an, &plans);
        let c = check::run(&an, &cor, &x, &x);
        for n in &c.notes {
            let a = n.after.as_ref().expect("measured");
            assert!(
                (a.center - n.target).abs() < 6.0,
                "{}",
                check::report(&c, None)
            );
        }
        let (_, before) = c.notes[0].before.vibrato.unwrap();
        let (_, after) = c.notes[0]
            .after
            .as_ref()
            .unwrap()
            .vibrato
            .expect("vibrato kept");
        assert!(
            (after / before - 1.0).abs() < 0.2,
            "vibrato {} -> {}",
            before,
            after
        );
        // four semitones up: the envelope stays where the take had it,
        // where resampling would move it a third up
        let mut up = Request::default();
        up.defaults.pitch = Some(PitchSet::By(400.0));
        let (plans, _) = plan(&an, &up, &|_| 0.5);
        let cor4 = correct(&x, &x, &an, &plans);
        let c4 = check::run(&an, &cor4, &x, &x);
        for n in &c4.notes {
            let a = n.after.as_ref().expect("measured");
            assert!(
                (a.center - n.target).abs() < 8.0,
                "{}",
                check::report(&c4, None)
            );
        }
        let (o, r, _) = c4.formant_big.unwrap();
        assert!(
            o < 0.5 * r,
            "throat kept: {} dB against resampling {} dB",
            o,
            r
        );
        assert!(
            c.transitions
                .iter()
                .all(|t| t.2.map_or(true, |ms| ms >= 15.0)),
            "{}",
            check::report(&c, None)
        );
    }

    /// Two legato notes 64 cents apart (D#4+39c into D#4-25c, as in a
    /// take Hypha tested), a little drift on each, then silence.
    fn close_pair(rate: f32) -> Vec<f32> {
        let line = |t: f64| {
            if t < 0.32 {
                6339.0 + 12.0 * (t / 0.32 - 0.5)
            } else {
                6275.0 - 10.0 * ((t - 0.32) / 0.25 - 0.5)
            }
        };
        let mut x = sing(&line, 0.57, rate);
        x.extend(std::iter::repeat(0.0).take((0.2 * rate) as usize));
        x
    }

    #[test]
    fn correcting_never_adds_drift_to_a_note() {
        // regression: neighbours snapped opposite ways (E4 and D4) once
        // spread their transition over the second note's core: drift
        // 14 -> 81 cents and 26 cents off target
        let rate = 24000.0;
        let x = close_pair(rate);
        let an = analyze(&x, rate as u32);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        let req = Request {
            scale: Some(Scale::parse("D:major").unwrap()),
            ..Default::default()
        };
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        assert_eq!((plans[0].to, plans[1].to), (6400.0, 6200.0));
        let cor = correct(&x, &x, &an, &plans);
        let c = check::run(&an, &cor, &x, &x);
        for n in &c.notes {
            let a = n.after.as_ref().expect("measured");
            assert!(
                a.drift <= n.before.drift + 8.0,
                "drift added:\n{}",
                check::report(&c, None)
            );
            assert!(
                (a.center - n.target).abs() < 6.0,
                "{}",
                check::report(&c, None)
            );
        }
    }

    #[test]
    fn a_flattened_note_keeps_its_edge_as_flat_as_its_core() {
        // regression: a legato step between two notes asked for no drift
        // and no vibrato spliced the raw sung wobble back in at their
        // shared edge, a bump the size of the wobble on a held note
        let rate = 24000.0;
        let line = |t: f64| {
            let base = if t < 0.4 { 6000.0 } else { 6300.0 };
            base + 40.0 * (std::f64::consts::TAU * 6.0 * t).sin()
        };
        let mut x = sing(&line, 0.8, rate);
        x.extend(std::iter::repeat(0.0).take((0.2 * rate) as usize));
        let an = analyze(&x, rate as u32);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        assert!(an.notes[1].joined, "{}", note_table(&an, None));
        let mut set = NoteSettings::default();
        set.drift = Some(0.0);
        set.vibrato = Some(0.0);
        let req = Request {
            edits: vec![(Select::parse("all").unwrap(), set)],
            ..Default::default()
        };
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        let q = target_curve(&an, &plans);
        let (lo, hi) = (plans[0].to.min(plans[1].to), plans[0].to.max(plans[1].to));
        for n in &an.notes {
            for j in n.a..n.b {
                if !q[j].is_nan() {
                    assert!(
                        q[j] > lo - 2.0 && q[j] < hi + 2.0,
                        "frame {}: {:.1} cents outside {:.1}..{:.1}",
                        j,
                        q[j],
                        lo,
                        hi
                    );
                }
            }
        }
    }

    #[test]
    fn an_edit_leaves_its_unedited_neighbour_alone() {
        // regression: moving note 1 moved its legato neighbour 8 cents
        let rate = 24000.0;
        let x = close_pair(rate);
        let an = analyze(&x, rate as u32);
        let mut set = NoteSettings::default();
        set.pitch = Some(PitchSet::To(6200.0));
        let req = Request {
            edits: vec![(Select::parse("1").unwrap(), set)],
            ..Default::default()
        };
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        let cor = correct(&x, &x, &an, &plans);
        for j in an.notes[1].a..an.notes[1].b {
            let sung = an.curves.pitch[j];
            assert!(sung.is_nan() || cor.target[j] == sung, "frame {}", j);
        }
        let c = check::run(&an, &cor, &x, &x);
        let still = &c.notes[1];
        let a = still.after.as_ref().unwrap();
        assert!(
            (a.center - still.before.center).abs() < 1.0,
            "{}",
            check::report(&c, None)
        );
        assert!(
            a.drift <= still.before.drift + 3.0,
            "{}",
            check::report(&c, None)
        );
        // and its pitch line, frame by frame over its core, is the take's
        // (the waveform itself may sit a fraction of a period later: within
        // a phrase the grain clock runs on from the moved note)
        let (ca, cb) = notes::core(an.notes[1].a, an.notes[1].b, an.track.hop);
        for j in ca..cb {
            let (p0, p1) = (an.curves.pitch[j], c.out_curves.pitch[j]);
            if !p0.is_nan() && !p1.is_nan() {
                assert!(
                    (p0 - p1).abs() < 3.0,
                    "frame {}: {:.1} -> {:.1} cents",
                    j,
                    p0,
                    p1
                );
            }
        }
    }

    #[test]
    fn half_a_held_note_can_be_raised() {
        let rate = 24000.0;
        let mut x = sing(&|_| 6000.0, 1.0, rate);
        x.extend(std::iter::repeat(0.0).take((0.2 * rate) as usize));
        let mut req = Request::default();
        req.read_line("cut @0.5s").unwrap();
        req.read_line("@0.75s pitch=+2").unwrap();
        let mut an = analyze(&x, rate as u32);
        an.cut(&req.cuts);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(warnings.is_empty(), "{:?}", warnings);
        let cor = correct(&x, &x, &an, &plans);
        let c = check::run(&an, &cor, &x, &x);
        let sung: Vec<f64> = c.notes.iter().map(|n| n.after.as_ref().unwrap().center).collect();
        assert!((sung[0] - 6000.0).abs() < 3.0, "{}", check::report(&c, None));
        assert!((sung[1] - 6200.0).abs() < 6.0, "{}", check::report(&c, None));
        for bad in [
            "",
            "cut",
            "cut 3",
            "cut @1s..2s",
            "join @1s",
            "join 3..4",
            "cut @1s pitch=E4",
            "3 louder=2",
        ] {
            assert!(Request::default().read_line(bad).is_err(), "{}", bad);
        }
    }

    #[test]
    fn a_short_silenced_note_does_not_report_its_neighbours() {
        let x = sing(&|_| 6000.0, 1.0, 24000.0);
        let mut an = analyze(&x, 24000);
        assert_eq!(an.notes.len(), 1, "{}", note_table(&an, None));
        // 60 ms in the middle become a tied note of their own
        let (a, b) = (an.notes[0].a, an.notes[0].b);
        let (m, e) = ((a + b) / 2, (a + b) / 2 + 12);
        let piece = |a, b, tied| notes::measure(&an.track, &an.curves, a, b, tied);
        let pieces = vec![piece(a, m, false), piece(m, e, true), piece(e, b, true)];
        an.notes = pieces;
        let mut quiet = NoteSettings::default();
        assert!(quiet.parse_option("note_gain=off").unwrap());
        // a semitone up, so that there would be slides to measure
        assert!(quiet.parse_option("pitch=+1").unwrap());
        let req = Request {
            edits: vec![(Select::parse("2").unwrap(), quiet)],
            ..Default::default()
        };
        let cor = correct(&x, &x, &an, &plan(&an, &req, &|_| 0.5).0);
        let c = check::run(&an, &cor, &x, &x);
        assert!(c.notes[1].off && c.notes[1].after.is_none());
        assert!(c.notes[0].after.is_some() && c.notes[2].after.is_some());
        // no slide into it or out of it either
        assert_eq!(c.transitions.len(), 2);
        assert!(c.transitions.iter().all(|t| t.2.is_none()));
    }

    #[test]
    fn tied_notes_with_the_same_setting_keep_it_across_their_border() {
        let x = sing(&|t| if t < 0.5 { 6000.0 } else { 6200.0 }, 1.0, 24000.0);
        let an = analyze(&x, 24000);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        let (first, second) = (&an.notes[0], &an.notes[1]);
        let set = |which: &str| {
            let mut s = NoteSettings::default();
            assert!(s.parse_option("formant=2").unwrap());
            assert!(s.parse_option("note_gain=6").unwrap());
            let req = Request {
                edits: vec![(Select::parse(which).unwrap(), s)],
                ..Default::default()
            };
            let plans = plan(&an, &req, &|_| 0.5).0;
            throat_and_level(&an.notes, &plans, an.track.len(), an.track.hop)
        };
        // the same on both: flat from the first note's start to the second's end
        let (formant, gain) = set("all");
        for j in first.a..second.b {
            assert!((formant[j] - 2.0).abs() < 1e-9, "{}: {} st", j, formant[j]);
            assert!((gain[j] - 1.99526).abs() < 1e-4, "{}: x{}", j, gain[j]);
        }
        // on the second only: no jump, and the first keeps its own up to 20 ms
        // before the border
        let (formant, gain) = set("2");
        for j in first.a + 1..second.b {
            let step = (formant[j] - formant[j - 1]).abs();
            assert!(step < 0.75, "{}: a step of {} st", j, step);
        }
        let away = (0.02 / an.track.hop).ceil() as usize;
        assert_eq!((formant[first.b - away], gain[first.b - away]), (0.0, 1.0));
        assert!((formant[second.a + away] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_note_can_be_off_or_louder_without_its_neighbour() {
        let rate = 24000.0;
        let x = sing(&|t| if t < 0.5 { 6000.0 } else { 6200.0 }, 1.0, rate);
        let an = analyze(&x, rate as u32);
        assert_eq!(an.notes.len(), 2, "{}", note_table(&an, None));
        let with = |gain: &str| {
            let mut second = NoteSettings::default();
            assert!(second.parse_option(gain).unwrap());
            let req = Request {
                edits: vec![(Select::parse("2").unwrap(), second)],
                ..Default::default()
            };
            correct(&x, &x, &an, &plan(&an, &req, &|_| 0.5).0)
        };
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let border = (an.notes[1].start * rate as f64) as usize;
        // clear of the 20 ms ramps and one cycle of the voice
        let (before, inside) = (border - 720, border + 720..x.len() - 1200);
        let (plain, off, loud) = (with("note_gain=0"), with("note_gain=off"), with("note_gain=6"));
        assert_eq!(peak(&off.left[inside.clone()]), 0.0);
        assert_eq!(off.left[..before], plain.left[..before]);
        assert_eq!(loud.left[..before], plain.left[..before]);
        let times = peak(&loud.left[inside.clone()]) / peak(&plain.left[inside]);
        assert!((times - 1.9953).abs() < 1e-3, "{} times as loud", times);
        // the report calls it off, and its silence is no pitch error
        let said = check::report(&check::run(&an, &off, &x, &x), None);
        assert!(said.contains("(off)") && !said.contains("(unvoiced)"), "{}", said);
    }

    #[test]
    fn a_first_note_pulled_ahead_keeps_its_consonant() {
        // a take trimmed to its first sound: 150 ms of "s", then the vowel
        let rate = 24000.0;
        let mut seed = 1u32;
        let mut x: Vec<f32> = (0..3600)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                0.05 * (seed as f32 / u32::MAX as f32 - 0.5)
            })
            .collect();
        x.extend(sing(&|_| 6000.0, 0.6, rate));
        let path = std::env::temp_dir().join("patina-tune-consonant.wav");
        let p = path.to_str().unwrap();
        cli::write_wav(p, &x, &x, rate as u32).unwrap();
        // the note 0.1 s earlier: where the take starts, and its samples
        let played = |at: f64| {
            let text = format!("bpm 120\ntrack lead vocal={} at={}\ntune lead 1 shift=-0.2\n", p, at);
            let song = crate::song::parse_song_text(&text).unwrap();
            let v = &song.vocals[0];
            let on = song.events.iter().find_map(|e| match e.kind {
                crate::song::EventKind::NoteOn { channel, .. } if channel == v.channel => Some(e.time),
                _ => None,
            });
            let r = v.result.as_ref().unwrap();
            let c = check::run(&r.analysis, &r.corrected, &r.take.left, &r.take.right);
            let said: Vec<String> =
                song.warnings.iter().filter(|w| w.starts_with("vocal")).cloned().collect();
            (on.unwrap(), song.samplers[v.slot].data.left.clone(), said, c)
        };
        let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        let (on, reel, warnings, c) = played(4.0);
        assert!((on - 1.9).abs() < 1e-4, "starts at {} s", on);
        assert!(far(&reel[..1920], &x[..1920]) < 1e-3);
        assert!(warnings.is_empty(), "{:?}", warnings);
        // the check measures on the take's clock, the consonant included
        let note = &c.notes[0];
        assert!((note.onset.unwrap() - note.out_start).abs() < 0.02, "{}", check::report(&c, None));
        assert!(c.unvoiced.unwrap().2 > 0.99, "{}", check::report(&c, None));
        // nothing plays before the song: what doesn't fit is cut, and said
        let (on, short, warnings, _) = played(0.0);
        assert_eq!(on, 0.0);
        assert_eq!(reel.len() - short.len(), 2400);
        assert!(far(&short, &reel[2400..]) == 0.0);
        assert!(warnings.len() == 1 && warnings[0].contains("100 ms"), "{:?}", warnings);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg_attr(test, test)]
    pub fn onsets_go_to_the_grid_and_keep_their_order() {
        // notes at these onsets, 100 ms long, against lines every 0.5 s
        let an = pair();
        let sung = |onsets: &[f64]| -> Analysis {
            let mut an = an.clone();
            let mut note = an.notes[0].clone();
            note.joined = false;
            an.notes = onsets.iter().map(|&t| Note { start: t, end: t + 0.1, ..note.clone() }).collect();
            an
        };
        let planned = |an: &Analysis, timing: Option<f64>| -> Vec<(f64, f64)> {
            let mut req = Request { grid: Some(1.0), timing, ..Default::default() };
            req.set_grid(0.0, 2.2, &|beat| 0.5 * beat);
            assert_eq!(req.grid_lines, vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
            let (plans, warnings) = plan(an, &req, &|_| 0.5);
            assert!(warnings.is_empty(), "{:?}", warnings);
            plans.iter().map(|p| (p.out_start, p.out_end)).collect()
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // early and late notes land on their lines
        let an = sung(&[0.03, 0.46, 1.08, 2.2]);
        let starts: Vec<f64> = planned(&an, None).iter().map(|p| p.0).collect();
        for (a, b) in starts.iter().zip([0.0, 0.5, 1.0, 2.0]) {
            assert!(near(*a, b), "{:?}", starts);
        }
        // half the way with timing=0.5, none with timing=0
        assert!(near(planned(&an, Some(0.5))[1].0, 0.48));
        assert!(near(planned(&an, Some(0.0))[2].0, 1.08));
        // a run faster than the grid: one note per line, the others between
        let run = planned(&sung(&[0.02, 0.15, 0.3, 0.45, 0.62]), None);
        assert!(near(run[0].0, 0.0) && near(run[3].0, 0.5), "{:?}", run);
        for w in run.windows(2) {
            assert!(w[0].1 <= w[1].0 + 1e-9, "{:?}", run);
        }
        // the rests took it up: every note kept its length
        assert!(run.iter().all(|p| near(p.1 - p.0, 0.1)), "{:?}", run);
        // a legato note between a late and an early onset would shrink to
        // about half: the further onset stays where it was sung
        let mut held = sung(&[0.28, 1.2]);
        held.notes[0].end = 1.2;
        held.notes[1].joined = true;
        let mut req = Request { grid: Some(1.0), ..Default::default() };
        req.set_grid(0.0, 1.5, &|beat| 0.5 * beat);
        let (plans, warnings) = plan(&held, &req, &|_| 0.5);
        assert!(near(plans[0].out_start, 0.28) && near(plans[1].out_start, 1.0), "{:?}", plans);
        assert_eq!(warnings.len(), 1, "{:?}", warnings);
        // both written: they go there, and no onset stays
        let written = |start, end| Written { start, end, cents: held.notes[0].center };
        req.melody = vec![written(0.0, 1.0), written(1.0, 2.0)];
        let (plans, warnings) = plan(&held, &req, &|_| 0.5);
        assert!(near(plans[0].out_start, 0.0) && near(plans[1].out_start, 1.0), "{:?}", plans);
        assert!(warnings.is_empty(), "{:?}", warnings);
        // in a song: beat 5 is 0.25 s into a take that starts on beat 4.5
        let rate = 24000.0;
        let mut x = vec![0.0; (0.2 * rate) as usize];
        x.extend(sing(&|_| 6000.0, 0.6, rate));
        let path = std::env::temp_dir().join("patina-tune-grid.wav");
        let p = path.to_str().unwrap();
        cli::write_wav(p, &x, &x, rate as u32).unwrap();
        let text = format!("bpm 120\ntrack lead vocal={} at=4.5 grid=1\n", p);
        let song = crate::song::parse_song_text(&text).unwrap();
        let plans = &song.vocals[0].result.as_ref().unwrap().corrected.plans;
        assert!(near(plans[0].out_start, 0.25), "{:?}", plans);
        let _ = std::fs::remove_file(&path);
    }

    /// (Lab only: heard once, not in every test.)
    fn pair() -> Analysis {
        static PAIR: std::sync::OnceLock<Analysis> = std::sync::OnceLock::new();
        PAIR.get_or_init(|| analyze(&close_pair(24000.0), 24000)).clone()
    }

    /// Notes sung from, to, at so many cents; slurred if they touch.
    fn sung(notes: &[(f64, f64, f64)]) -> Analysis {
        let mut an = pair();
        let one = an.notes[0].clone();
        let note = |k: usize| {
            let (start, end, center) = notes[k];
            Note { start, end, center, joined: k > 0 && notes[k - 1].1 == start, ..one.clone() }
        };
        an.notes = (0..notes.len()).map(note).collect();
        an
    }

    fn with_melody(notes: &[(f64, f64, f64)], timing: Option<f64>) -> Request {
        let melody = notes.iter().map(|&(start, end, cents)| Written { start, end, cents }).collect();
        Request { melody, timing, ..Default::default() }
    }

    #[cfg_attr(test, test)]
    pub fn a_late_singer_goes_to_their_own_notes() {
        // 130 ms late, so that each note is sung over the next one's place
        let melody = [(0.0, 0.2, 6000.0), (0.2, 0.4, 6200.0), (0.4, 0.6, 6400.0), (0.6, 0.8, 6500.0)];
        let an = sung(&melody.map(|(from, to, cents)| (from + 0.13, to + 0.13, cents + 20.0)));
        for timing in [None, Some(1.0)] {
            let (plans, warnings) = plan(&an, &with_melody(&melody, timing), &|_| 0.5);
            assert!(warnings.is_empty(), "{:?}", warnings);
            for (p, w) in plans.iter().zip(&melody) {
                assert_eq!(p.to, w.2, "{:?}", plans);
                let start = if timing.is_some() { w.0 } else { w.0 + 0.13 };
                assert!((p.out_start - start).abs() < 1e-9, "{:?}", plans);
            }
        }
    }

    #[cfg_attr(test, test)]
    pub fn a_note_that_could_be_either_stays_and_is_named() {
        // the first is as far from one written note as from the other
        let melody = [(0.0, 0.2, 6000.0), (0.4, 0.6, 6000.0), (1.1, 1.3, 6200.0)];
        let an = sung(&[(0.2, 0.4, 6000.0), (1.0, 1.2, 6200.0)]);
        let (plans, warnings) = plan(&an, &with_melody(&melody, Some(1.0)), &|_| 0.5);
        assert!((plans[0].out_start - 0.2).abs() < 1e-9 && (plans[1].out_start - 1.1).abs() < 1e-9, "{:?}", plans);
        assert_eq!(warnings, ["tune: time as sung for 1: no written note is clearly its own"]);
        assert!(plans[0].to == 6000.0 && plans[1].to == 6200.0, "{:?}", plans);
        // without timing= there is nothing to say
        assert!(plan(&an, &with_melody(&melody, None), &|_| 0.5).1.is_empty());
        // between two pitches it keeps its own, goes to the scale if there is
        // one, and where a hand puts it
        let melody = [(0.0, 0.2, 6000.0), (0.4, 0.6, 6200.0)];
        let an = sung(&[(0.2, 0.4, 6104.0)]);
        let mut req = with_melody(&melody, Some(1.0));
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(plans[0].to == 6104.0 && plans[0].out_start == 0.2, "{:?}", plans);
        let hint = "(scale= would tune them)";
        assert_eq!(warnings[1..], [format!("tune: pitch as sung for 1: no written note is clearly its own {hint}")]);
        req.scale = Some(Scale::parse("chromatic").unwrap());
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(plans[0].to == 6100.0 && plans[0].out_start == 0.2, "{:?}", plans);
        assert_eq!(warnings[1..], ["tune: pitch by the scale for 1: no written note is clearly its own"]);
        req.read_line("1 pitch=D4").unwrap();
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(plans[0].to == 6200.0 && warnings.len() == 1, "{:?} {:?}", plans, warnings);
    }

    #[cfg_attr(test, test)]
    pub fn an_unclear_note_gets_the_pitch_that_is_written_there() {
        // a semitone up in the middle of a written note: meant or missed?
        let an = sung(&[(0.05, 0.4, 6000.0), (0.4, 0.9, 6100.0)]);
        let (plans, warnings) = plan(&an, &with_melody(&[(0.0, 1.0, 6000.0)], None), &|_| 0.5);
        assert_eq!(plans[1].to, 6000.0, "{:?}", plans);
        assert_eq!(warnings, ["tune: pitch by what is written there for 2: no written note is clearly its own"]);
    }

    /// Four written notes; sung 60 ms late and 20 cents flat.
    const PHRASE: [(f64, f64, f64); 4] = [(0.0, 0.5, 6000.0), (0.5, 1.0, 6400.0), (1.0, 1.5, 6700.0), (1.5, 2.0, 6500.0)];

    /// Of `plans`, these sing the written notes: at their pitch and time.
    fn sing_the_phrase(plans: &[Plan], which: &[(usize, usize)]) {
        for &(k, i) in which {
            assert_eq!(plans[k].to, PHRASE[i].2, "note {}: {:?}", k + 1, plans);
            assert!((plans[k].out_start - PHRASE[i].0).abs() < 1e-9, "note {}: {:?}", k + 1, plans);
        }
    }

    #[cfg_attr(test, test)]
    pub fn a_run_that_nobody_wrote_stays_a_run() {
        // from the second note down to the third, slurred
        let an = sung(&[
            (0.06, 0.56, 5980.0),
            (0.56, 0.72, 6380.0),
            (0.72, 0.88, 6180.0),
            (0.88, 1.06, 5880.0),
            (1.06, 1.56, 6680.0),
            (1.56, 2.0, 6480.0),
        ]);
        let mut req = with_melody(&PHRASE, Some(1.0));
        for (scale, run) in [(None, [6180.0, 5880.0]), (Some("C:major"), [6200.0, 5900.0])] {
            req.scale = scale.map(|s| Scale::parse(s).unwrap());
            let (plans, warnings) = plan(&an, &req, &|_| 0.5);
            sing_the_phrase(&plans, &[(0, 0), (1, 1), (4, 2), (5, 3)]);
            assert_eq!([plans[2].to, plans[3].to], run, "{:?}", plans);
            assert!(plans.windows(2).all(|p| p[0].out_start + 0.1 < p[1].out_start), "{:?}", plans);
            assert!(warnings.len() == 1 && warnings[0].contains(" for 3, 4: "), "{:?}", warnings);
        }
    }

    #[cfg_attr(test, test)]
    pub fn a_note_sung_twice_shifts_nobody() {
        // two syllables on the third written note
        let an = sung(&[
            (0.06, 0.56, 5980.0),
            (0.56, 1.06, 6380.0),
            (1.06, 1.25, 6680.0),
            (1.31, 1.5, 6690.0),
            (1.56, 2.0, 6480.0),
        ]);
        let (plans, warnings) = plan(&an, &with_melody(&PHRASE, Some(1.0)), &|_| 0.5);
        sing_the_phrase(&plans, &[(0, 0), (1, 1), (2, 2), (4, 3)]);
        assert!(plans[3].to == 6700.0 && (plans[3].out_start - 1.25).abs() < 1e-9, "{:?}", plans);
        assert!(warnings.is_empty(), "{:?}", warnings);
    }

    #[cfg_attr(test, test)]
    pub fn what_is_left_out_shifts_nobody() {
        // the second note, and then a whole line two seconds later
        let line = |at: f64| PHRASE.map(|(from, to, cents)| (from + at, to + at, cents));
        let melody = [PHRASE, line(2.0), line(4.0)].concat();
        let an = sung(&[
            (0.06, 0.9, 5980.0),
            (1.06, 1.56, 6680.0),
            (1.56, 2.0, 6480.0),
            (4.06, 4.56, 5980.0),
            (4.56, 5.06, 6380.0),
        ]);
        let (plans, warnings) = plan(&an, &with_melody(&melody, Some(1.0)), &|_| 0.5);
        sing_the_phrase(&plans[..3], &[(0, 0), (1, 2), (2, 3)]);
        for (p, w) in plans[3..].iter().zip(&melody[8..]) {
            assert!(p.to == w.2 && (p.out_start - w.0).abs() < 1e-9, "{:?}", plans);
        }
        assert!(warnings.is_empty(), "{:?}", warnings);
    }

    #[cfg_attr(test, test)]
    pub fn pieces_of_a_note_move_along_between_the_notes_around_them() {
        let melody = [(0.1, 0.5, 6000.0), (0.6, 1.0, 6300.0)];
        let an = sung(&[(0.0, 0.4, 6000.0), (0.4, 0.48, 6050.0), (0.48, 0.9, 6300.0)]);
        let (plans, warnings) = plan(&an, &with_melody(&melody, Some(1.0)), &|_| 0.5);
        assert!(warnings.is_empty(), "{:?}", warnings);
        let want = [0.1, 0.1 + 0.4 * 0.5 / 0.48, 0.6];
        for (p, want) in plans.iter().zip(want) {
            assert!((p.out_start - want).abs() < 1e-9, "{:?}", plans);
        }
        // a verse that nobody wrote down stays, whatever happens before it
        let an = sung(&[(0.0, 0.4, 6000.0), (0.5, 0.9, 6300.0), (9.0, 9.3, 6500.0), (9.3, 9.8, 6400.0)]);
        let (plans, warnings) = plan(&an, &with_melody(&melody, Some(1.0)), &|_| 0.5);
        assert!(plans[2].out_start == 9.0 && (plans[3].out_start - 9.3).abs() < 1e-9, "{:?}", plans);
        assert!(plans[2].to == 6500.0 && plans[3].to == 6400.0, "{:?}", plans);
        let time = "tune: time as sung for 3, 4: written nowhere";
        let pitch = "tune: pitch as sung for 3, 4: written nowhere (scale= would tune them)";
        assert_eq!(warnings, [time, pitch]);
    }

    #[cfg_attr(test, test)]
    pub fn a_written_chord_squashes_no_note() {
        let melody = [(0.0, 0.5, 6000.0), (0.0, 0.5, 6400.0), (1.0, 1.5, 6000.0)];
        let an = sung(&[(0.02, 0.4, 6000.0), (0.4, 0.8, 6400.0), (1.0, 1.4, 6000.0)]);
        let (plans, warnings) = plan(&an, &with_melody(&melody, Some(1.0)), &|_| 0.5);
        assert!(warnings.is_empty(), "{:?}", warnings);
        for (p, want) in plans.iter().zip([0.0, 0.38 / 0.98, 1.0]) {
            assert!((p.out_start - want).abs() < 1e-9, "{:?}", plans);
        }
    }

    #[cfg_attr(test, test)]
    pub fn a_note_moved_on_to_the_next_makes_room_for_it() {
        // two notes with a 60 ms consonant between them, written closer
        let mut an = pair();
        let one = Note { joined: false, ..an.notes[0].clone() };
        an.notes = vec![
            Note { start: 0.0, end: 0.5, ..one.clone() },
            Note { start: 0.56, end: 1.0, ..one },
        ];
        let written = |start, end| Written { start, end, cents: 6000.0 };
        let mut req = Request {
            timing: Some(1.0),
            melody: vec![written(0.1, 0.5), written(0.5, 1.0)],
            ..Default::default()
        };
        let times = |req: &Request| -> Vec<(f64, f64)> {
            let (plans, warnings) = plan(&an, req, &|_| 0.5);
            assert!(warnings.is_empty(), "{:?}", warnings);
            plans.iter().map(|p| (p.out_start, p.out_end)).collect()
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let t = times(&req);
        assert!(near(t[0].0, 0.1) && near(t[1].0, 0.5), "{:?}", t);
        assert!(near(t[0].1, 0.44) && near(t[1].1, 0.94), "{:?}", t);
        // half the way there is still room
        req.timing = Some(0.5);
        let t = times(&req);
        assert!(near(t[1].0, 0.53) && near(t[0].1, 0.47), "{:?}", t);
        // without timing nothing is touched
        req.timing = None;
        assert_eq!(times(&req), [(0.0, 0.5), (0.56, 1.0)]);
        // a hand that holds a note into the next one still pushes it, and
        // is told
        req.read_line("1 len=1.4").unwrap();
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(near(plans[1].out_start, 0.7), "{:?}", plans);
        assert_eq!(warnings.len(), 1, "{:?}", warnings);
    }

    #[cfg_attr(test, test)]
    pub fn a_shift_moves_only_the_note_it_names() {
        // one written note, sung in two pieces: the second follows the
        // first to the beat, but not where a hand puts the first
        let mut an = pair();
        let one = Note { joined: false, ..an.notes[0].clone() };
        an.notes = vec![
            Note { start: 0.0, end: 0.5, ..one.clone() },
            Note { start: 0.56, end: 1.0, ..one },
        ];
        let mut req = Request {
            timing: Some(1.0),
            melody: vec![Written { start: 0.1, end: 1.1, cents: 6000.0 }],
            ..Default::default()
        };
        req.read_line("1 shift=0.1").unwrap();
        let (plans, warnings) = plan(&an, &req, &|_| 0.5);
        assert!(warnings.is_empty(), "{:?}", warnings);
        assert!((plans[0].out_start - 0.15).abs() < 1e-9, "{:?}", plans);
        assert!((plans[1].out_start - 0.66).abs() < 1e-9, "{:?}", plans);
    }

    #[cfg_attr(test, test)]
    pub fn a_vocal_track_plays_its_tuned_take_from_its_beat() {
        let rate = 44100.0;
        let x = sing(&|_| 5680.0, 1.0, rate);
        let path = std::env::temp_dir().join("patina-tune-take.wav");
        let p = path.to_str().unwrap().to_string();
        cli::write_wav(&p, &x, &x, rate as u32).unwrap();
        let text = format!(
            "bpm 120\ntrack lead vocal={} at=4\n>4 A3:2\ntune lead 1 vibrato=0.5\n",
            p
        );
        let song = crate::song::parse_song_text(&text).unwrap();
        let v = &song.vocals[0];
        assert!((v.at_s - 2.0).abs() < 1e-9);
        assert_eq!(v.request.melody.len(), 1);
        let r = v.result.as_ref().unwrap();
        assert_eq!(r.corrected.plans[0].why, "melody");
        assert_eq!(r.corrected.plans[0].to, 5700.0);
        // the written note is a target, not a sound: one note-on, at beat 4
        let ons: Vec<f64> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                crate::song::EventKind::NoteOn { channel, .. } if channel == v.channel => {
                    Some(e.time)
                }
                _ => None,
            })
            .collect();
        assert_eq!(ons, vec![2.0]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn scales_snap_to_their_notes() {
        let am = Scale::parse("A:minor").unwrap();
        assert_eq!(am.snap(6040.0), 6000.0); // C4 + 40c -> C4
        assert_eq!(am.snap(6160.0), 6200.0); // C#4 + 60c -> D4
        assert_eq!(am.snap(6130.0), 6200.0); // C#4 (not in A minor) + 30c -> D4
        let list = Scale::parse("C,E,G").unwrap();
        assert_eq!(list.snap(6260.0), 6400.0);
        assert!(Scale::parse("H:minor").is_err());
        assert!(Scale::parse("A:weird").is_err());
    }

    #[test]
    fn pitch_settings_parse() {
        assert_eq!(parse_pitch_set("E4").unwrap(), PitchSet::To(6400.0));
        assert_eq!(parse_pitch_set("Eb4+12c").unwrap(), PitchSet::To(6312.0));
        assert_eq!(parse_pitch_set("+1").unwrap(), PitchSet::By(100.0));
        assert_eq!(parse_pitch_set("-30c").unwrap(), PitchSet::By(-30.0));
        assert_eq!(parse_pitch_set("keep").unwrap(), PitchSet::Keep);
        assert!(
            matches!(parse_pitch_set("440hz").unwrap(), PitchSet::To(c) if (c - 6900.0).abs() < 1e-9)
        );
        let mut s = NoteSettings::default();
        assert!(s.parse_option("drift=0.5").unwrap());
        assert!(!s.parse_option("gain=2").unwrap());
        assert!(s.parse_option("vibrato=9").is_err());
        // one note as sung on a track that glides
        let (mut track, mut note) = (NoteSettings::default(), NoteSettings::default());
        track.parse_option("transition=80").unwrap();
        assert_eq!(note.over(&track).transition.flatten(), Some(80.0));
        note.parse_option("transition=keep").unwrap();
        assert_eq!(note.over(&track).transition.flatten(), None);
        assert_eq!(
            Select::parse("3..5,@1.42s,@1.2s..3.4s").unwrap(),
            Select::Some(vec![
                Pick::Numbers(3, 5),
                Pick::Time(1.42, 1.42),
                Pick::Time(1.2, 3.4)
            ])
        );
        for bad in ["0", "5..3", "@1.42", "@-1s", "@nans", "@3s..1s", "@1s..1s", "@", "3,"] {
            assert!(Select::parse(bad).is_err(), "{}", bad);
        }
    }

    #[test]
    fn a_note_of_a_chord_is_named_by_its_pitch() {
        // an E chord strummed at 1 s, its G# 30 cents flat, then E3 alone
        let one = pair().notes[0].clone();
        let heard: Vec<Note> = [
            (1.0, 2.0, 4000.0),
            (1.01, 2.0, 5200.0),
            (1.02, 2.0, 5570.0),
            (1.03, 2.0, 6400.0),
            (2.5, 3.0, 5195.0),
        ]
        .iter()
        .map(|&(start, end, center)| Note { start, end, center, ..one.clone() })
        .collect();
        let named = |sel: &str| -> Vec<usize> {
            let sel = Select::parse(sel).unwrap();
            (0..heard.len()).filter(|&k| sel.has(k + 1, &heard[k])).collect()
        };
        assert_eq!(named("@1.42s"), vec![0, 1, 2, 3]);
        assert_eq!(named("@1.42s:E3"), vec![1]);
        assert_eq!(named("@1.42s:G#3"), vec![2]);
        assert_eq!(named("@1.42s:Ab3,@1.42s:E2"), vec![0, 2]);
        assert_eq!(named("@1s..3s:E3"), vec![1, 4]);
        // the octave is not the note, and a note that isn't there is said
        assert_eq!(named("@2.7s:E4"), Vec::<usize>::new());
        let said = Select::parse("@2.7s:E4").unwrap().missing(&heard);
        assert!(said.len() == 1 && said[0].contains("no E4 at @2.7s ("), "{:?}", said);
        for bad in ["@1.42s:", "@1.42s:H3", "@1.42s:+1", "@1.42s:keep", "3:E3", "@1.42:E3"] {
            assert!(Select::parse(bad).is_err(), "{}", bad);
        }
    }

    #[test]
    fn the_printed_name_finds_its_note_however_the_take_is_cut() {
        let rate = 24000.0;
        let x = close_pair(rate);
        let an = analyze(&x, rate as u32);
        let named = |an: &Analysis, sel: &str| -> Vec<usize> {
            let sel = Select::parse(sel).unwrap();
            (0..an.notes.len()).filter(|&k| sel.has(k + 1, &an.notes[k])).collect()
        };
        let table = note_table(&an, None);
        let printed: Vec<&str> =
            table.lines().skip(1).map(|l| l.split_whitespace().nth(1).unwrap()).collect();
        for (k, name) in printed.iter().enumerate() {
            assert_eq!(named(&an, name), vec![k], "{}", table);
        }
        // note 1 heard as two, touching or with a consonant between: its
        // name finds both halves, note 2's name still finds note 2
        let first = an.notes[0].clone();
        let middle = 0.5 * (first.start + first.end);
        for gap in [0.0, 0.04] {
            let mut two = an.clone();
            two.notes[0].end = middle - 0.5 * gap;
            two.notes.insert(1, first.clone());
            two.notes[1].start = middle + 0.5 * gap;
            assert_eq!(named(&two, printed[0]), vec![0, 1], "gap {}", gap);
            assert_eq!(named(&two, printed[1]), vec![2], "gap {}", gap);
            assert_eq!(named(&two, "2"), vec![1]);
        }
        // the border between them heard 40 ms away
        for late in [-0.04, 0.04] {
            let mut moved = an.clone();
            moved.notes[0].end += late;
            moved.notes[1].start += late;
            assert_eq!(named(&moved, printed[0]), vec![0]);
            assert_eq!(named(&moved, printed[1]), vec![1]);
        }
        // both heard as one: either name finds it
        let mut one = an.clone();
        one.notes[0].end = one.notes.pop().unwrap().end;
        assert_eq!(named(&one, printed[0]), vec![0]);
        assert_eq!(named(&one, printed[1]), vec![0]);
        // a name that finds nothing is said, not skipped
        let req = Request {
            edits: vec![(Select::parse("@0.7s,9").unwrap(), NoteSettings::default())],
            ..Default::default()
        };
        assert_eq!(plan(&an, &req, &|_| 0.5).1.len(), 2);
    }
}
