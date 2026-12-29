// A `synth NAME` block: an instrument invented in the song.
//
//     synth twang
//       soft = 3khz                    # a number alone is a knob
//       pick = hiss()*exp(-t/2ms) | lowpass(soft)
//       out  = delay(pick, 1/pitch, 0.99)
//       release = 200ms
//
//     track harp synth=twang soft=6khz
//       C3 G3 Eb4
//     automate harp.soft
//       800 6000:4
//
// Every line reads `name = sound`, `name(a, b) = sound` or, for a few
// settings of the whole instrument, `attack = 2ms`. The language is that of
// the lanes' `{expressions}` (gen.rs) with units, names and `x | f(a)` for
// `f(x, a)`; docs/own-synth.md teaches it.
//
//   mod.rs    the block's lines, knobs and settings
//   code.rs   from expressions to a flat list of steps
//   play.rs   the steps run a block at a time, voices, `harmonics`
//   metal.rs  `metal`, a cymbal that falls into step with the key
//   drops.rs  `drops`, what stands above a drum's low tone, or rain
//   math.rs   the arithmetic, branch-free
//
// The whole thing is compiled when the song loads. A song without a `synth`
// line never comes here.

mod code;
mod drops;
mod gesture;
mod math;
mod metal;
mod play;
mod write;

pub use play::SynthInstrument;
pub use gesture::Gesture;
pub(crate) use gesture::Gestures;
pub(crate) use write::turned;

use crate::song::Param;
use std::ops::Range;
use std::sync::Arc;

/// Knobs one synth may have.
const MOST_KNOBS: usize = 64;
/// How strong every synth is made when the song loads, rms: a little under
/// a full sine. Louder and softer is the track's.
const STRENGTH: f32 = 0.5;
/// Notes one synth plays at once, if the block doesn't say.
const VOICES: usize = 8;
const MOST_VOICES: usize = 32;
/// The longest a note may take to die away, s.
const LONGEST_RELEASE: f32 = 30.0;
/// Of one processor core: more than this for one note is refused, more than
/// this for all its notes gets a warning.
const MOST_FOR_A_NOTE: f32 = 1.0;
const MUCH_FOR_ALL: f32 = 0.7;
/// What the delays of all voices may hold, megabytes.
const MOST_DELAY: f32 = 64.0;

/// Words a track line keeps for itself, whatever instrument it plays (the
/// mixer strip's knobs come on top).
const TRACK_WORDS: &[&str] = &[
    "vel", "len", "swing", "duck_from", "duck_at", "spec_from", "body", "gran_pitches", "shape", "shape_beats",
    "tuning", "kit", "patch", "synth", "excite", "phase", "bpm", "glide_from", "words",
];

/// A number of the block's a track can set (`push=7`) and a lane can move
/// (`automate bass.push`).
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    pub name: String,
    pub value: f32,
    pub lo: f32,
    pub hi: f32,
    /// 1: seconds, -1: Hz, 0: a plain number.
    pub power: i8,
}

impl Knob {
    /// How far a hand turns it: its range, or where the block names none, from
    /// nothing to twice what it says.
    pub fn way(&self) -> (f32, f32) {
        match self.hi - self.lo < 1e6 {
            true => (self.lo, self.hi),
            false if self.value == 0.0 => (-1.0, 1.0),
            false => (self.value.min(0.0) * 2.0, self.value.max(0.0) * 2.0),
        }
    }
}

/// A compiled block.
#[derive(Debug)]
pub struct Synth {
    pub name: String,
    pub knobs: Vec<Knob>,
    /// How a note opens and closes, s, unless the track line says.
    pub attack: f32,
    pub release: f32,
    /// How long the pitch takes from the last note to the next, s.
    pub glide: f32,
    /// 1: one note at a time, and a key over a held one slurs.
    pub voices: usize,
    /// What brings it to the level every synth has (`play::strength`).
    level: f32,
    /// The block as written.
    text: String,
    code: code::Code,
}

/// The same words make the same sound.
impl PartialEq for Synth {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.text == other.text
    }
}

impl Synth {
    pub fn knob(&self, name: &str) -> Option<u8> {
        self.knobs.iter().position(|k| k.name == name).map(|i| i as u8)
    }

    /// `push, w and tone`, for an error.
    pub fn knob_names(&self) -> String {
        match self.knobs.len() {
            0 => format!("synth {} has no knobs: a line like `push = 5` makes one", self.name),
            _ => {
                let names: Vec<&str> = self.knobs.iter().map(|k| k.name.as_str()).collect();
                format!("synth {}'s knobs are {}", self.name, names.join(" "))
            }
        }
    }

    /// Read a knob's value as a track line or lane writes it, held in the
    /// knob's range; the text is a warning.
    pub fn knob_value(&self, i: u8, text: &str) -> Result<(f32, Option<String>), String> {
        let k = &self.knobs[i as usize];
        let (v, _) = crate::gen::number(text).ok_or_else(|| format!("{}={text}: not a number", k.name))?;
        Ok((v as f32, self.outside(i, v as f32)))
    }

    /// A warning if `v` is further than the knob turns.
    pub fn outside(&self, i: u8, v: f32) -> Option<String> {
        let k = &self.knobs[i as usize];
        (v < k.lo || v > k.hi).then(|| format!("{} goes from {} to {}: {v} is held there", k.name, k.lo, k.hi))
    }
}

/// The `synth` blocks of a file.
#[derive(Default)]
pub(crate) struct Blocks {
    synths: Vec<Arc<Synth>>,
    lines: Vec<Range<usize>>,
    pub warnings: Vec<String>,
}

impl Blocks {
    /// Find and compile them. A block goes on until a line that starts with
    /// one of `starts`, the words the rest of the file is made of.
    pub fn read(text: &str, starts: &[&str]) -> Result<Blocks, String> {
        let mut found = Blocks::default();
        let lines: Vec<&str> = text.lines().map(|l| crate::song::strip_comment(l).trim()).collect();
        let mut at = 0;
        while at < lines.len() {
            if lines[at].split_whitespace().next() != Some("synth") {
                at += 1;
                continue;
            }
            let (synth, end, warnings) =
                read_block(&lines, at, starts).map_err(|(line, m)| format!("line {}: {m}", line + 1))?;
            if found.get(&synth.name).is_some() {
                return Err(format!("line {}: there is a synth {} above: pick another name", at + 1, synth.name));
            }
            found.warnings.extend(warnings.into_iter().map(|(line, m)| format!("line {}: {m}", line + 1)));
            let mut synth = Arc::new(synth);
            let level = match play::strength(&synth) {
                Some(x) if x > 1e-4 => STRENGTH / x,
                quiet => {
                    let what = if quiet.is_some() { "makes no sound" } else { "runs away and is cut off" };
                    found.warnings.push(format!(
                        "line {}: synth {} {what} in the first half second of a C2 or a C4",
                        at + 1,
                        synth.name
                    ));
                    1.0
                }
            };
            Arc::get_mut(&mut synth).expect("nobody else has it yet").level = level;
            found.synths.push(synth);
            found.lines.push(at..end);
            at = end;
        }
        Ok(found)
    }

    /// Whether line `i` (from 0) belongs to a block.
    pub fn holds(&self, i: usize) -> bool {
        self.lines.iter().any(|r| r.contains(&i))
    }

    pub fn first(&self) -> Option<&Arc<Synth>> {
        self.synths.first()
    }

    pub fn get(&self, name: &str) -> Option<&Arc<Synth>> {
        self.synths.iter().find(|s| s.name == name)
    }

    /// The synth a track asks for: this song's, or `NAME.patch` (patch::find;
    /// `folder` is the song's).
    pub fn find(&self, name: &str, folder: Option<&std::path::Path>) -> Result<Arc<Synth>, String> {
        if let Some(s) = self.get(name) {
            return Ok(s.clone());
        }
        let Ok(text) = crate::patch::find(name, folder) else {
            let here: Vec<&str> = self.synths.iter().map(|s| s.name.as_str()).collect();
            return Err(match here.len() {
                0 => format!("synth={name}: this song has no `synth {name}` block, and there is no {name}.patch"),
                _ => format!(
                    "synth={name}: this song's synths are {}, and there is no {name}.patch",
                    here.join(" ")
                ),
            });
        };
        let file = Blocks::read(&text, &[]).map_err(|m| format!("{name}.patch, {m}"))?;
        match file.first() {
            Some(s) => Ok(s.clone()),
            None => Err(format!("{name}.patch is a patch of the panel's synth, not a synth block: patch={name}")),
        }
    }
}

/// Whether a file holds a `synth` block (and not a list of panel knobs).
pub(crate) fn is_block(text: &str) -> bool {
    text.lines().any(|l| l.split_whitespace().next() == Some("synth"))
}

type Fault = (usize, String);

/// `name = ...` or `name(a, b) = ...`.
struct Statement {
    line: usize,
    name: String,
    params: Option<Vec<String>>,
    text: String,
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The start of a statement, if this line is one.
fn statement(line: &str, at: usize) -> Option<Statement> {
    let b = line.as_bytes();
    let eq = (0..b.len()).find(|&i| b[i] == b'=')?;
    if b.get(eq + 1) == Some(&b'=') || eq == 0 || b"<>!".contains(&b[eq - 1]) {
        return None;
    }
    let (head, text) = (line[..eq].trim(), line[eq + 1..].trim().to_string());
    if is_name(head) {
        return Some(Statement { line: at, name: head.to_string(), params: None, text });
    }
    let (name, params) = head.strip_suffix(')')?.split_once('(')?;
    let params: Vec<String> = params.split(',').map(|p| p.trim().to_string()).collect();
    (is_name(name.trim()) && params.iter().all(|p| is_name(p)))
        .then(|| Statement { line: at, name: name.trim().to_string(), params: Some(params), text })
}

/// Whether an expression can't be over yet.
fn is_open(text: &str) -> bool {
    let depth = text.chars().fold(0i32, |d, c| match c {
        '(' => d + 1,
        ')' => d - 1,
        _ => d,
    });
    depth > 0 || text.is_empty() || text.ends_with(|c: char| "+-*/%^,|=<>&?:".contains(c))
}

/// The block whose heading is `lines[at]`, and the line after it.
fn read_block(lines: &[&str], at: usize, starts: &[&str]) -> Result<(Synth, usize, Vec<Fault>), Fault> {
    let mut words = lines[at].split_whitespace().skip(1);
    let name = words.next().ok_or((at, "a synth needs a name: synth twang".to_string()))?;
    if !name.chars().all(|c| c.is_alphanumeric() || "_-".contains(c)) {
        return Err((at, format!("synth '{name}': a name is letters, digits, _ and -")));
    }
    if let Some(extra) = words.next() {
        return Err((at, format!("synth {name} stands alone on its line: '{extra}' goes on one of its own below")));
    }
    let mut said: Vec<Statement> = Vec::new();
    let mut end = lines.len();
    for (i, &line) in lines.iter().enumerate().skip(at + 1) {
        if line.is_empty() {
            continue;
        }
        let letter = line.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        if let Some(s) = said.last_mut().filter(|s| !letter || is_open(&s.text)) {
            s.text.push(' ');
            s.text.push_str(line);
        } else if let Some(s) = statement(line, i) {
            said.push(s);
        } else if starts.contains(&line.split_whitespace().next().unwrap_or("")) || line.starts_with("synth ") {
            end = i;
            break;
        } else {
            return Err((
                i,
                format!(
                    "'{line}': a synth's lines read `name = sound`, like `out = saw(pitch)`; its block ends where \
                     a line of the song starts (track, automate, section ...)"
                ),
            ));
        }
    }
    let (synth, warnings) = compile(name, &said, at)?;
    Ok((synth, end, warnings))
}

fn compile(name: &str, said: &[Statement], at: usize) -> Result<(Synth, Vec<Fault>), Fault> {
    let mut make = code::Maker::new();
    let mut knobs: Vec<Knob> = Vec::new();
    let (mut attack, mut release, mut glide, mut voices) = (0.002, 0.015, 0.0, VOICES);
    for s in said {
        let fail = |m: String| (s.line, m);
        if let Some(params) = &s.params {
            make.function(&s.name, params.clone(), &s.text, Some(s.line)).map_err(|f| fail(f.text()))?;
            continue;
        }
        let setting = |lo: f32, hi: f32| {
            let v = crate::gen::number(&s.text).filter(|(_, power)| *power >= 0).map(|(v, _)| v as f32);
            v.filter(|v| (lo..=hi).contains(v))
                .ok_or_else(|| fail(format!("{} is a plain time from {lo} s to {hi} s, like {0} = 20ms", s.name)))
        };
        match s.name.as_str() {
            "attack" => attack = setting(0.0, 10.0)?,
            "release" => release = setting(0.002, LONGEST_RELEASE)?,
            "glide" => glide = setting(0.0, 10.0)?,
            "voices" => {
                let n = s.text.parse::<usize>().ok().filter(|n| (1..=MOST_VOICES).contains(n));
                voices = n.ok_or_else(|| fail(format!("voices is how many notes sound at once, 1 to {MOST_VOICES}")))?;
            }
            _ => match knob(&s.name, &s.text).map_err(fail)? {
                Some((k, power)) => {
                    if knobs.len() == MOST_KNOBS {
                        return Err(fail(format!("a synth has at most {MOST_KNOBS} knobs")));
                    }
                    make.knob(&k.name, knobs.len() as u8, power, s.line).map_err(fail)?;
                    knobs.push(k);
                }
                None => make.value(&s.name, &s.text, s.line).map_err(fail)?,
            },
        }
    }
    let (code, mut warnings) = make.finish(name).map_err(|(line, m)| (line.unwrap_or(at), m))?;
    // (before it is played to find its level, which would take as long)
    let note = code.price * 48_000.0 * 1e-9;
    if note > MOST_FOR_A_NOTE {
        return Err((
            at,
            format!(
                "synth {name} is too much: one note of it would keep about {note:.1} processor cores busy. Fewer \
                 copies in sum() help most"
            ),
        ));
    }
    let all = note * voices as f32;
    if all > MUCH_FOR_ALL {
        warnings.push((
            at,
            format!(
                "synth {name} is heavy: {voices} notes at once take about {:.0} % of a processor core, so it may \
                 crackle when it is played live. Fewer copies in sum() help, or a line like `voices = 2`",
                100.0 * all
            ),
        ));
    }
    // (both ears of every voice, at the fastest rate there is)
    let held = code.delays.iter().sum::<f32>() * 192_000.0 * 8.0 * (voices + 2) as f32 * 1e-6;
    if held > MOST_DELAY {
        return Err((
            at,
            format!(
                "synth {name}'s delays would take {held:.0} MB of memory: shorter ones help, fewer copies in sum(), \
                 or a line like `voices = 2`"
            ),
        ));
    }
    let text = said
        .iter()
        .map(|s| match &s.params {
            Some(p) => format!("{}({}) = {}\n", s.name, p.join(", "), s.text),
            None => format!("{} = {}\n", s.name, s.text),
        })
        .collect();
    // (low, so that the ceiling is out of the way while its level is found)
    let level = 1e-3;
    Ok((Synth { name: name.to_string(), knobs, attack, release, glide, voices, level, text, code }, warnings))
}

/// `4`, `4 0..16`, `800hz 100..5000`: a number alone is a knob. Its power
/// of seconds comes with it.
fn knob(name: &str, text: &str) -> Result<Option<(Knob, i8)>, String> {
    let (value, range) = match text.rsplit_once(char::is_whitespace) {
        Some((v, r)) if r.contains("..") => (v.trim(), Some(r)),
        _ => (text, None),
    };
    let Some((value, power)) = crate::gen::number(value) else {
        return match range {
            Some(_) => Err(format!("{name} = {text}: a knob is a number and how far it turns, like {name} = 4 0..16")),
            None => Ok(None),
        };
    };
    if name == "out" {
        return Err("`out` is the sound you hear: out = saw(pitch)".into());
    }
    let strip = |p: Param| p.is_strip() || p.is_strip_comp_knob() || p.is_strip_insert();
    if TRACK_WORDS.contains(&name) || Param::from_name(name).is_some_and(strip) {
        return Err(format!("`{name}` is something every track has: give the synth's knob another name"));
    }
    let (mut lo, mut hi) = (-1e6, 1e6);
    if let Some(r) = range {
        let ends = r.split_once("..").and_then(|(a, b)| Some((crate::gen::number(a)?, crate::gen::number(b)?)));
        let ends = ends.filter(|(a, b)| a.0 < b.0 && [a.1, b.1].iter().all(|p| *p == 0 || *p == power));
        let (a, b) = ends.ok_or_else(|| format!("{name} = {text}: the range goes from low to high, like {name} = 4 0..16"))?;
        (lo, hi) = (a.0 as f32, b.0 as f32);
        if !(lo..=hi).contains(&(value as f32)) {
            return Err(format!("{name} = {text}: it starts outside its own range"));
        }
    }
    Ok(Some((Knob { name: name.to_string(), value: value as f32, lo, hi, power }, power)))
}

#[cfg(test)]
mod tests;
