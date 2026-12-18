// src/guitar/score.rs
//
//! The song syntax of a guitar track (`track NAME guitar`, `guitar=nylon`).
//!
//! Track options: `capo=N` (0..12), `tune=` a name (standard dropd dadgad
//! openg opend opene halfdown) or six notes low to high
//! (`tune=D2,A2,D3,G3,B3,E4`), `gauge6=pb070` (a heavier low string for
//! tunings that drop it to B1, steel), `grid=` (beats per pattern slot, default
//! 0.5), the usual `vel= len= swing=`, mixer options and the `gtr_*` knobs.
//! Frets are counted from the capo, as tab writes them.
//!
//! Tokens (`|`, `>N` seeks, `(..)xN` repeats work as on any track):
//!
//! * `R` / `R:2` rest: the strings ring on. `X` / `X:1` stop: the palm
//!   damps every string, then rests.
//! * `S/F` a string (1 = high e .. 6 = low E) at a fret (0 open, `x` a dead
//!   note, fractions ok), then `:beats`, `@vel`, `~shift` as on any note,
//!   and a chain of techniques, each a new segment with its own `:beats`
//!   (default `len=`): `h7` hammer-on, `p5` pull-off, `s9` slide (arrives
//!   after half the segment, at most `gtr_slide` seconds, default 0.12),
//!   `b2` bend to +2 semitones over the segment, `r` release the bend over
//!   the segment, `v` / `v0.4` vibrato (semitones, default 0.25; with its own `:beats` a new segment,
//!   else on the segment before it). `B1` pre-bends before the pluck.
//!   Flags: `*` natural harmonic touched at the fret (`3/12*`, `6/7*`, or a
//!   fractional fret, `3/2.67*`); `S*N` touches string S at the node of mode N
//!   (`3*7`, 1/7 of the string);
//!   `*N` artificial harmonic touched at fret N (`3/2*14`), `L` let ring,
//!   `M` palm-muted (`M0.3` a lighter palm, 0..1), `u` upstroke. E.g. `3/5:0.5h7:0.5p5:1`, `2/8b2:1r:1`,
//!   `4/7:2v`, `6/0:0.5M`, `2/8B1:1r:1`.
//! * `'NAME` last in a note, chain, `[..]` or chord, before any `@`, `~` or `!`:
//!   all it plucks is plucked with that stroke (`6/0:1L'thumb@0.7`, `G:4=d.du'thumb`).
//!   A line names it for every guitar track below: `stroke thumb finger=0.6 pos=0.25`,
//!   with any of `finger= edge= pos= angle= push=`; the rest follows the track's `gtr_*`
//!   (so a thumb on a track with `gtr_edge=0` keeps the nail's edge unless it sets its own).
//! * Pitches: `E4`, `C#3:1`, `E4/2` (on string 2), chains with pitch
//!   targets (`A3/3:0.5hB3`). `[E2 B2 E3]` plays pitches together on
//!   strings chosen near the hand (max stretch 4 frets).
//! * Chords: a name (C Am G7 F#m7 Bb Cadd9 Dsus4 Em/B Cmaj7 A7sus4 Bdim
//!   Caug A9 Bm7b5 E_5 ...; open voicings as players use them, else a
//!   barre), a shape low to high (`x32010`, `8.10.10.9.8.8`), `Am^5` a
//!   voicing at or above fret 5. A pitch inside the guitar's range is a
//!   note, so write `E_5`, `C_6` for those chords. The chord holds for its
//!   `:beats` and plays a pattern, one character per grid slot, repeated
//!   to fill the chord: `G:4=d.du.udu`. `d`/`u` strum down/up (up = top 4
//!   strings), `D`/`U` accented (`U` = 5 strings), `x` chuck, `.` nothing,
//!   `1`-`6` pluck a string, `b` the bass string, `a` the alternate bass,
//!   `[61]` several at once. No pattern: one down strum (a `[..]` of
//!   pitches: all plucked at once). Strings that keep their fret into the
//!   next chord ring on; the rest are damped at the change.

use super::{DampHow, FretMove, GtrEvent, Stroke, STRINGS};
use std::collections::{BTreeMap, HashMap};

/// Highest fret a written `S/F` may name.
pub const MAX_FRET: f32 = 24.0;
/// Frets a pitch may be found at (pitch notes and their range).
const REACH: i32 = 20;
const EPS: f64 = 1e-6;
/// Order keys at one beat (song.rs sorts by beat, then this).
pub const O_DAMP: u8 = 2;
pub const O_FRET: u8 = 3;
pub const O_PLUCK: u8 = 4;
pub const O_MOVE: u8 = 5;

/// A fretting-hand shape: string i's fret (index 0 = string 1, the high
/// e), None = muted.
pub type Shape = [Option<f32>; STRINGS];

/// Standard tuning, string 1 first.
pub const STANDARD: [f32; STRINGS] = [64.0, 59.0, 55.0, 50.0, 45.0, 40.0];

/// `tune=`: a name or six notes low to high. Returned string 1 first.
pub fn parse_tuning(v: &str) -> Result<[f32; STRINGS], String> {
    // a named tuning may carry one offset for every string (`openg+40c`);
    // a list carries its cents per string
    let (name, all) = if v.contains(',') { (v, 0.0) } else { split_cents(v)? };
    let low_high: [f32; STRINGS] = match name {
        "standard" | "std" => [40.0, 45.0, 50.0, 55.0, 59.0, 64.0],
        "dropd" => [38.0, 45.0, 50.0, 55.0, 59.0, 64.0],
        "dadgad" => [38.0, 45.0, 50.0, 55.0, 57.0, 62.0],
        "openg" => [38.0, 43.0, 50.0, 55.0, 59.0, 62.0],
        "opend" => [38.0, 45.0, 50.0, 54.0, 57.0, 62.0],
        "opene" => [40.0, 47.0, 52.0, 56.0, 59.0, 64.0],
        "halfdown" => [39.0, 44.0, 49.0, 54.0, 58.0, 63.0],
        _ => {
            let parts: Vec<&str> = v.split(',').collect();
            if parts.len() != STRINGS {
                return Err(format!(
                    "tune={}: a name (standard dropd dadgad openg opend opene halfdown), optionally \
                     +Nc for every string, or six notes low to high, each optionally +Nc, e.g. \
                     tune=D2,A2,D3,G3,B3,E4 or tune=B1+40c,F#2+40c,B2+40c,F#3+40c,B3+40c,D#4+40c",
                    v
                ));
            }
            let mut t = [0.0; STRINGS];
            for (i, p) in parts.iter().enumerate() {
                let (note, cents) = split_cents(p)?;
                t[i] = match pitch_prefix(note, true) {
                    Some((m, n)) if n == note.len() => m as f32 + cents / 100.0,
                    _ => return Err(format!("tune={}: '{}' is not a note like E2 or E2-15c", v, p)),
                };
            }
            t
        }
    };
    let mut out = [0.0; STRINGS];
    for i in 0..STRINGS {
        out[i] = low_high[STRINGS - 1 - i] + all / 100.0;
    }
    Ok(out)
}

/// A trailing cents offset, `+40c` or `-12.5c`: (the rest, cents). Under
/// half a semitone either way: further off, the string is another note.
fn split_cents(p: &str) -> Result<(&str, f32), String> {
    let Some(body) = p.strip_suffix('c') else { return Ok((p, 0.0)) };
    let Some(i) = body.rfind(|c| c == '+' || c == '-') else { return Ok((p, 0.0)) };
    let (rest, num) = (&body[..i], &body[i..]);
    if rest.is_empty() {
        return Ok((p, 0.0));
    }
    let cents: f32 = num
        .parse()
        .map_err(|_| format!("tune: '{}': the cents after the note are a number, e.g. +40c", p))?;
    if !(cents.abs() < 50.0) {
        return Err(format!(
            "tune: '{}': {} cents is half a semitone or more; name the nearer note instead",
            p, cents
        ));
    }
    Ok((rest, cents))
}

/// A note name at the start of `s`: letter, `#`/`b` accidentals, octave.
/// Returns (MIDI, bytes used). Lowercase letters only when `lower`.
fn pitch_prefix(s: &str, lower: bool) -> Option<(i32, usize)> {
    let b = s.as_bytes();
    let l = *b.first()?;
    let l = if lower { l.to_ascii_uppercase() } else { l };
    let mut semi: i32 = match l {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let mut i = 1;
    while i < b.len() && (b[i] == b'#' || b[i] == b'b') {
        semi += if b[i] == b'#' { 1 } else { -1 };
        i += 1;
    }
    let d0 = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == d0 || i - d0 > 1 {
        return None;
    }
    let oct: i32 = s[d0..i].parse().ok()?;
    Some(((oct + 1) * 12 + semi, i))
}

/// A number at the start of `s` (digits and one '.'): (value, bytes).
fn num_prefix(s: &str) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut dot = false;
    while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && !dot)) {
        dot |= b[i] == b'.';
        i += 1;
    }
    // a trailing '.' is not part of the number
    if i > 0 && b[i - 1] == b'.' {
        i -= 1;
    }
    if i == 0 {
        return None;
    }
    s[..i].parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| (v, i))
}

fn finite(s: &str, what: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("invalid {} '{}'", what, s))
}

/// `@vel` and `~shift` off the end of a part of a token.
fn strip_tail(s: &str) -> Result<(&str, Option<f32>, Option<f64>), String> {
    let mut s = s;
    let mut shift = None;
    let mut vel = None;
    if let Some(i) = s.rfind('~') {
        let v = finite(&s[i + 1..], "timing shift")?;
        if v.abs() > 0.5 {
            return Err("timing shift must be within +/-0.5 beats".into());
        }
        shift = Some(v);
        s = &s[..i];
    }
    if let Some(i) = s.rfind('@') {
        vel = Some(finite(&s[i + 1..], "velocity")? as f32);
        s = &s[..i];
    }
    Ok((s, vel, shift))
}

#[derive(Clone, Copy, Debug)]
enum Target {
    Fret(f32),
    Pitch(i32),
}

#[derive(Clone, Copy, Debug)]
enum Tech {
    Pluck,
    Legato(Target, FretMove),
    Slide(Target),
    Bend(f32),
    Release,
    Hold,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    tech: Tech,
    dur: Option<f64>,
    vib: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
enum Pick {
    Str(usize),
    Bass,
    Alt,
}

/// The most slots a pattern fills in one chord. They are all written out, so a
/// typo in a length or in `grid=` would fill the memory.
const MOST_SLOTS: f64 = 100_000.0;

#[derive(Clone, Debug)]
enum Step {
    Rest,
    Strum { up: bool, accent: bool },
    Chuck,
    Pluck(Vec<Pick>),
}

fn parse_pattern(p: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut chars = p.chars();
    let pick = |c: char| -> Option<Pick> {
        match c {
            '1'..='6' => Some(Pick::Str(c as usize - '1' as usize)),
            'b' => Some(Pick::Bass),
            'a' => Some(Pick::Alt),
            _ => None,
        }
    };
    while let Some(c) = chars.next() {
        steps.push(match c {
            '.' | '-' => Step::Rest,
            'd' => Step::Strum { up: false, accent: false },
            'D' => Step::Strum { up: false, accent: true },
            'u' => Step::Strum { up: true, accent: false },
            'U' => Step::Strum { up: true, accent: true },
            'x' => Step::Chuck,
            '[' => {
                let mut picks = Vec::new();
                loop {
                    match chars.next() {
                        Some(']') => break,
                        Some(c) => picks.push(pick(c).ok_or_else(|| {
                            format!("pattern '{}': '{}' inside [..] is not a string (1-6 b a)", p, c)
                        })?),
                        None => return Err(format!("pattern '{}': unclosed '['", p)),
                    }
                }
                if picks.is_empty() {
                    return Err(format!("pattern '{}': empty []", p));
                }
                Step::Pluck(picks)
            }
            c => Step::Pluck(vec![pick(c).ok_or_else(|| {
                format!(
                    "pattern '{}': '{}' is not a pattern step (d u D U x . 1-6 b a [..])",
                    p, c
                )
            })?]),
        });
    }
    if steps.is_empty() {
        return Err("empty pattern after '='".into());
    }
    Ok(steps)
}

/// A chord quality's canonical spelling.
fn canon(q: &str) -> Option<&'static str> {
    Some(match q {
        "" | "maj" | "M" => "",
        "m" | "min" | "-" => "m",
        "7" | "dom7" => "7",
        "maj7" | "M7" => "maj7",
        "m7" | "min7" | "-7" => "m7",
        "dim" | "o" => "dim",
        "dim7" | "o7" => "dim7",
        "aug" | "+" => "aug",
        "sus2" => "sus2",
        "sus4" | "sus" => "sus4",
        "7sus4" | "7sus" => "7sus4",
        "add9" | "add2" => "add9",
        "madd9" => "madd9",
        "6" => "6",
        "m6" => "m6",
        "9" => "9",
        "m9" => "m9",
        "maj9" => "maj9",
        "m7b5" => "m7b5",
        "5" => "5",
        _ => return None,
    })
}

/// A canonical quality's intervals above the root.
fn quality(q: &str) -> &'static [i32] {
    match q {
        "m" => &[0, 3, 7],
        "7" => &[0, 4, 7, 10],
        "maj7" => &[0, 4, 7, 11],
        "m7" => &[0, 3, 7, 10],
        "dim" => &[0, 3, 6],
        "dim7" => &[0, 3, 6, 9],
        "aug" => &[0, 4, 8],
        "sus2" => &[0, 2, 7],
        "sus4" => &[0, 5, 7],
        "7sus4" => &[0, 5, 7, 10],
        "add9" => &[0, 4, 7, 2],
        "madd9" => &[0, 3, 7, 2],
        "6" => &[0, 4, 7, 9],
        "m6" => &[0, 3, 7, 9],
        "9" => &[0, 4, 7, 10, 2],
        "m9" => &[0, 3, 7, 10, 2],
        "maj9" => &[0, 4, 7, 11, 2],
        "m7b5" => &[0, 3, 6, 10],
        "5" => &[0, 7],
        _ => &[0, 4, 7],
    }
}

/// Open-position voicings as players use them (standard tuning, low E
/// to high e, as written).
const OPEN_CHORDS: &[(&str, &str)] = &[
    ("C", "x32010"),
    ("C7", "x32310"),
    ("Cmaj7", "x32000"),
    ("Cadd9", "x32030"),
    ("Csus2", "x30013"),
    ("Csus4", "x33011"),
    ("C6", "x32210"),
    ("D", "xx0232"),
    ("Dm", "xx0231"),
    ("D7", "xx0212"),
    ("Dmaj7", "xx0222"),
    ("Dm7", "xx0211"),
    ("Dsus2", "xx0230"),
    ("Dsus4", "xx0233"),
    ("D6", "xx0202"),
    ("E", "022100"),
    ("Em", "022000"),
    ("E7", "020100"),
    ("Em7", "022030"),
    ("Emaj7", "021100"),
    ("Esus4", "022200"),
    ("E5", "022xxx"),
    ("E6", "022120"),
    ("E9", "020102"),
    ("F", "133211"),
    ("Fmaj7", "xx3210"),
    ("G", "320003"),
    ("G7", "320001"),
    ("Gmaj7", "320002"),
    ("G6", "320000"),
    ("A", "x02220"),
    ("Am", "x02210"),
    ("A7", "x02020"),
    ("Am7", "x02010"),
    ("Amaj7", "x02120"),
    ("Asus2", "x02200"),
    ("Asus4", "x02230"),
    ("A7sus4", "x02030"),
    ("A6", "x02222"),
    ("Am6", "x02212"),
    ("A5", "x022xx"),
    ("B7", "x21202"),
    ("Bm", "x24432"),
    ("Bm7", "x20202"),
    ("Bb", "x13331"),
];

/// A written shape (`x32010`, `8.10.10.9.8.8`), low to high, as a Shape.
fn parse_shape(s: &str) -> Option<Shape> {
    let parts: Vec<&str> = if s.contains('.') {
        s.split('.').collect()
    } else if s.len() == STRINGS && s.chars().all(|c| c == 'x' || c.is_ascii_digit()) {
        (0..STRINGS).map(|i| &s[i..i + 1]).collect()
    } else {
        return None;
    };
    if parts.len() != STRINGS {
        return None;
    }
    let mut out: Shape = [None; STRINGS];
    for (i, p) in parts.iter().enumerate() {
        out[STRINGS - 1 - i] = match *p {
            "x" | "X" => None,
            p => Some(p.parse::<f32>().ok().filter(|f| (0.0..=MAX_FRET).contains(f))?),
        };
    }
    Some(out)
}

/// A parsed chord name: root pitch class, intervals, bass pitch class.
struct ChordName {
    root: i32,
    ivs: &'static [i32],
    bass: i32,
    slash: bool,
    pos: Option<u8>,
    /// the name with its root and quality normalised, for the library
    key: String,
}

fn parse_chord_name(s: &str) -> Result<ChordName, String> {
    let (s, pos) = match s.split_once('^') {
        Some((a, p)) => {
            let n: u8 = p
                .parse()
                .ok()
                .filter(|n| *n <= 20)
                .ok_or_else(|| format!("'^{}': a position is a fret 0-20", p))?;
            (a, Some(n))
        }
        None => (s, None),
    };
    let (s, bass_name) = match s.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let root_pc = |n: &str| -> Option<(i32, usize)> {
        let b = n.as_bytes();
        let mut pc: i32 = match b.first()? {
            b'C' => 0,
            b'D' => 2,
            b'E' => 4,
            b'F' => 5,
            b'G' => 7,
            b'A' => 9,
            b'B' => 11,
            _ => return None,
        };
        let mut i = 1;
        if i < b.len() && (b[i] == b'#' || b[i] == b'b') {
            pc += if b[i] == b'#' { 1 } else { -1 };
            i += 1;
        }
        Some((pc.rem_euclid(12), i))
    };
    let (root, n) = root_pc(s).ok_or_else(|| format!("'{}' is not a note, string/fret or chord", s))?;
    let q = s[n..].strip_prefix('_').unwrap_or(&s[n..]);
    let canon = canon(q).ok_or_else(|| {
        format!(
            "'{}': unknown chord quality '{}' (m 7 maj7 m7 dim dim7 aug sus2 sus4 7sus4 add9 \
             madd9 6 m6 9 m9 maj9 m7b5 5)",
            s, q
        )
    })?;
    let ivs = quality(canon);
    let bass = match bass_name {
        Some(b) => match root_pc(b) {
            Some((pc, k)) if k == b.len() => pc,
            _ => return Err(format!("'/{}': the bass is a note name like B or F#", b)),
        },
        None => root,
    };
    const NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
    Ok(ChordName {
        root,
        ivs,
        bass,
        slash: bass_name.is_some(),
        pos,
        key: format!("{}{}", NAMES[root as usize], canon),
    })
}

struct Pending {
    idx: usize,
    beat: f64,
    /// a chord's damp: a rest moves it on (the chord rings through)
    shape: bool,
}

/// One guitar track's parser state; the song parser feeds it tokens.
pub struct GuitarScore {
    tuning: [f32; STRINGS],
    capo: f32,
    grid: f64,
    cur: [Option<f32>; STRINGS],
    /// A fretted note ended and its finger is no longer down.
    lifted: [bool; STRINGS],
    bend: [f32; STRINGS],
    pending: [Option<Pending>; STRINGS],
    hand: f32,
    shapes: HashMap<String, Shape>,
    events: Vec<(f64, u8, GtrEvent)>,
    /// strings a `damp=` passage holds muted (until played or changed)
    damped: [bool; STRINGS],
    /// the song's strokes by name, and the one this token is played with
    pub strokes: BTreeMap<String, Stroke>,
    stroke: Stroke,
}

/// One token's timing context, from the track.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub vel: f32,
    pub len: f64,
    pub swing: f64,
}

impl GuitarScore {
    pub fn new(tuning: [f32; STRINGS], capo: u8, grid: f64) -> Self {
        GuitarScore {
            tuning,
            capo: capo as f32,
            grid,
            cur: [Some(0.0); STRINGS],
            lifted: [false; STRINGS],
            bend: [0.0; STRINGS],
            pending: Default::default(),
            hand: 1.0,
            shapes: HashMap::new(),
            events: Vec::new(),
            damped: [false; STRINGS],
            strokes: BTreeMap::new(),
            stroke: Stroke::default(),
        }
    }

    /// The events so far, cancelled ones dropped: (beat, order, event);
    /// `secs` fields hold end beats.
    pub fn finish(self) -> Vec<(f64, u8, GtrEvent)> {
        self.events.into_iter().filter(|e| e.2 != GtrEvent::Nop).collect()
    }

    fn open(&self, s: usize) -> i32 {
        (self.tuning[s] + self.capo).round() as i32
    }

    /// How it stands before a token, for `heard_since`.
    pub fn mark(&self) -> (usize, [Option<f32>; STRINGS]) {
        (self.events.len(), self.cur)
    }

    /// What was played since: how hard, and the pitches it began with as MIDI
    /// notes, low to high. None for a rest, a damp, a dead note or a harmonic.
    pub fn heard_since(&self, (from, mut frets): (usize, [Option<f32>; STRINGS])) -> Option<(f32, Vec<f64>)> {
        let mut heard = [None; STRINGS];
        let mut first = None;
        for (_, _, e) in &self.events[from..] {
            match e {
                GtrEvent::Fret { s, fret, .. } => frets[*s as usize] = Some(*fret).filter(|f| *f >= 0.0),
                GtrEvent::Pluck { s, vel, dead: false, harm: None, .. } => {
                    let s = *s as usize;
                    heard[s] = heard[s].or(frets[s]);
                    first = first.or(Some(*vel));
                }
                GtrEvent::Strum { frets: all, vel, chuck: false, .. } => {
                    (0..STRINGS).for_each(|s| heard[s] = heard[s].or(all[s]));
                    first = first.or(Some(*vel));
                }
                _ => {}
            }
        }
        let strings = heard.iter().zip(self.tuning).filter_map(|(f, open)| Some((open + self.capo + (*f)?) as f64));
        let mut pitches: Vec<f64> = strings.collect();
        pitches.sort_by(f64::total_cmp);
        first.filter(|_| !pitches.is_empty()).map(|vel| (vel, pitches))
    }

    fn push(&mut self, beat: f64, order: u8, ev: GtrEvent) -> usize {
        self.events.push((beat.max(0.0), order, ev));
        self.events.len() - 1
    }

    /// Commit lifts strictly before `t`. At `t` a common finger can
    /// still carry through (`keep`), or a rest can extend a chord.
    fn settle(&mut self, t: f64) {
        for (s, p) in self.pending.iter_mut().enumerate() {
            if p.as_ref().map_or(false, |p| p.beat < t - EPS) {
                // DampHow::Lift returns a fretted string to the nut/capo.
                // Mirror that here or `place` skips the next visit to the
                // same fret and the pluck sounds open. Leave mutes alone.
                self.lifted[s] = matches!(self.cur[s], Some(f) if f > 0.0);
                *p = None;
            }
        }
    }

    /// The token at `t` carries string `s` on: cancel its damp at `t`.
    fn keep(&mut self, s: usize, t: f64) {
        if let Some(p) = &self.pending[s] {
            if (p.beat - t).abs() < EPS {
                self.events[p.idx].2 = GtrEvent::Nop;
                self.pending[s] = None;
            }
        }
    }

    fn damp_at(&mut self, s: usize, beat: f64, shape: bool) {
        let idx = self.push(beat, O_DAMP, GtrEvent::Damp { s: s as u8, how: DampHow::Lift });
        self.pending[s] = Some(Pending { idx, beat, shape });
    }

    fn place(&mut self, s: usize, fret: Option<f32>, beat: f64) {
        if self.lifted[s] || self.cur[s] != fret {
            self.lifted[s] = false;
            self.push(
                beat,
                O_FRET,
                GtrEvent::Fret { s: s as u8, fret: fret.unwrap_or(-1.0), how: FretMove::Place },
            );
            self.cur[s] = fret;
        }
        if self.bend[s] != 0.0 {
            self.push(beat, O_FRET, GtrEvent::Bend { s: s as u8, semis: 0.0, secs: beat });
            self.bend[s] = 0.0;
        }
    }

    fn move_hand(&mut self, frets: impl Iterator<Item = f32>) {
        let fretted: Vec<f32> = frets.filter(|f| *f > 0.0).collect();
        if fretted.is_empty() {
            return;
        }
        let lo = fretted.iter().cloned().fold(f32::INFINITY, f32::min);
        let hi = fretted.iter().cloned().fold(0.0, f32::max);
        if lo < self.hand {
            self.hand = lo;
        }
        if hi > self.hand + 3.0 {
            self.hand = hi - 3.0;
        }
        self.hand = self.hand.max(1.0);
    }

    fn lean(beat: f64, swing: f64) -> f64 {
        let ph = beat.rem_euclid(0.5);
        if swing != 0.5 && (ph - 0.25).abs() < 1e-6 {
            (swing - 0.5) * 0.5
        } else {
            0.0
        }
    }

    /// The strings a damp list names (index 0 = string 1): numbers 1-6, or
    /// the open strings' note names in this tuning (`G`, `D`, `F#`, `Bb`).
    /// A name two strings share picks the lower string in capitals and the
    /// higher in lower case (`E` the low E, `e` the high e). An empty list
    /// names none.
    fn damp_list(&self, list: &str) -> Result<Vec<usize>, String> {
        let mut out = Vec::new();
        for name in list.split(',').filter(|n| !n.is_empty()) {
            let s = if let Ok(n) = name.parse::<usize>() {
                if !(1..=STRINGS).contains(&n) {
                    return Err(format!("damp: string {n}: strings are 1 (high e) to 6 (low E)"));
                }
                n - 1
            } else {
                let b = name.as_bytes();
                let pc = match b[0].to_ascii_uppercase() {
                    b'C' => 0,
                    b'D' => 2,
                    b'E' => 4,
                    b'F' => 5,
                    b'G' => 7,
                    b'A' => 9,
                    b'B' => 11,
                    _ => return Err(format!("damp: '{name}' is not a string (1-6 or an open string's note, e.g. G)")),
                };
                let acc = match &name[1..] {
                    "" => 0,
                    "#" => 1,
                    "b" => -1,
                    _ => return Err(format!("damp: '{name}' is not a string (1-6 or an open string's note, e.g. G)")),
                };
                let pc = (pc + acc as i32).rem_euclid(12);
                let mut hits: Vec<usize> =
                    (0..STRINGS).filter(|&s| (self.tuning[s].round() as i32).rem_euclid(12) == pc).collect();
                // lowest pitch first
                hits.sort_by(|&a, &b| self.tuning[a].partial_cmp(&self.tuning[b]).unwrap());
                match (hits.first(), hits.last()) {
                    (None, _) => return Err(format!("damp: no open string is {name} in this tuning")),
                    (Some(&lo), Some(&hi)) => {
                        if b[0].is_ascii_uppercase() {
                            lo
                        } else {
                            hi
                        }
                    }
                    _ => unreachable!(),
                }
            };
            out.push(s);
        }
        Ok(out)
    }

    /// `damp=G,D` (a track option, or a token in the part): from `beat` the
    /// named strings lie muted under the hand, a finger resting on each,
    /// until they are played or a later `damp=` leaves them out; `damp=`
    /// lifts them all.
    pub fn damp_strings(&mut self, list: &str, beat: f64) -> Result<(), String> {
        let named = self.damp_list(list)?;
        let mut now = [false; STRINGS];
        for &s in &named {
            now[s] = true;
        }
        for s in 0..STRINGS {
            if now[s] {
                self.keep(s, beat);
                self.place(s, None, beat);
            } else if self.damped[s] && self.cur[s].is_none() {
                self.place(s, Some(0.0), beat);
            }
        }
        self.damped = now;
        Ok(())
    }

    /// Parse one token at cursor beat `t`; returns the beats it takes.
    pub fn token(&mut self, token: &str, t: f64, ctx: Ctx) -> Result<f64, String> {
        if let Some(list) = token.strip_prefix("damp=") {
            self.damp_strings(list, t)?;
            return Ok(0.0);
        }
        // `lean=1@0.005,2@0.01`: a fretting fingertip leans lightly on each
        // ringing string (amount in the string's wave impedances), until
        // the string is next played; `lean=` lifts every lean
        if let Some(list) = token.strip_prefix("lean=") {
            if list.is_empty() {
                self.push(t, O_DAMP, GtrEvent::Damp { s: 255, how: DampHow::Lean(0.0) });
                return Ok(0.0);
            }
            for item in list.split(',') {
                let (name, amt) = item
                    .split_once('@')
                    .ok_or_else(|| format!("lean: '{item}' needs an amount, e.g. lean=1@0.005"))?;
                let a: f32 = amt.parse().map_err(|_| format!("lean: '{amt}' is not a number"))?;
                if !(0.0..=3.0).contains(&a) {
                    return Err(format!("lean: amount {a} must lie in 0-3 (wave impedances)"));
                }
                for s in self.damp_list(name)? {
                    self.push(t, O_DAMP, GtrEvent::Damp { s: s as u8, how: DampHow::Lean(a) });
                }
            }
            return Ok(0.0);
        }
        // `'thumb`: what this token plucks is plucked with that stroke
        if let Some((note, rest)) = token.split_once('\'') {
            let (name, tail) = rest.split_at(rest.find(['@', '~', '!']).unwrap_or(rest.len()));
            if note.contains(['@', '~']) || !Stroke::is_name(name) {
                return Err("a stroke goes last, before any @, ~ or !, e.g. 6/0:1'thumb@0.7".into());
            }
            let Some(&stroke) = self.strokes.get(name) else {
                let known: Vec<&str> = self.strokes.keys().map(|n| n.as_str()).collect();
                return Err(format!("no stroke called '{name}' above this track (strokes there: {})", known.join(" ")));
            };
            self.stroke = stroke;
            let taken = self.token(&format!("{note}{tail}"), t, ctx);
            self.stroke = Stroke::default();
            return taken;
        }
        // `!G,D` at a note's end: those strings are muted as it is played
        // (and stay so until they are played)
        let token: &str = match token.split_once('!') {
            Some((note, rest)) => {
                // the list runs to a `:beats`, `@vel` or `~shift`, kept on the note
                let end = rest.find(|c| c == ':' || c == '@' || c == '~').unwrap_or(rest.len());
                let named = self.damp_list(&rest[..end])?;
                if named.is_empty() {
                    return Err(format!("{token}: '!' names the strings to damp (e.g. !G,D)"));
                }
                for s in named {
                    self.keep(s, t);
                    self.place(s, None, t);
                }
                let rebuilt = format!("{note}{}", &rest[end..]);
                return self.token(&rebuilt, t, ctx);
            }
            None => token,
        };
        let (head, pattern) = match token.find('=') {
            Some(i) => (&token[..i], Some(&token[i + 1..])),
            None => (token, None),
        };
        let (head, v1, s1) = strip_tail(head)?;
        let (pattern, v2, s2) = match pattern {
            Some(p) => {
                let (p, v, s) = strip_tail(p)?;
                (Some(p), v, s)
            }
            None => (None, None, None),
        };
        let vel = v1.or(v2).unwrap_or(ctx.vel);
        if !(0.0..=1.0).contains(&vel) {
            return Err(format!("{token}: velocity {vel} is outside 0-1"));
        }
        let shift = s1.or(s2).unwrap_or(0.0);
        self.settle(t);
        // rest / stop
        let (word, dur) = match head.rfind(':') {
            Some(i) => (&head[..i], Some(&head[i + 1..])),
            None => (head, None),
        };
        let beats = |d: Option<&str>| -> Result<f64, String> {
            match d {
                None => Ok(ctx.len),
                Some(d) => {
                    let v = finite(d, "duration")?;
                    if v <= 0.0 {
                        return Err("duration must be positive".into());
                    }
                    Ok(v)
                }
            }
        };
        if matches!(word, "R" | "r" | ".") && pattern.is_none() {
            let d = match dur {
                Some(d) => finite(d, "duration")?.max(0.0),
                None => ctx.len,
            };
            for s in 0..STRINGS {
                if let Some(p) = self.pending[s].as_mut().filter(|p| p.shape && (p.beat - t).abs() < EPS) {
                    p.beat = t + d;
                    self.events[p.idx].0 = t + d;
                }
            }
            return Ok(d);
        }
        if word == "X" && pattern.is_none() {
            let d = beats(dur)?;
            for s in 0..STRINGS {
                self.keep(s, t);
            }
            let at = (t + shift).max(0.0);
            self.push(at, O_DAMP, GtrEvent::Damp { s: 255, how: DampHow::Palm });
            return Ok(d);
        }
        if head.starts_with('[') {
            let close = head.find(']').ok_or("unclosed '['")?;
            let d = match head[close + 1..].strip_prefix(':') {
                Some(d) => beats(Some(d))?,
                None if head.len() == close + 1 => ctx.len,
                None => return Err(format!("unexpected '{}' after ']'", &head[close + 1..])),
            };
            let mut pitches = Vec::new();
            for p in head[1..close].split_whitespace() {
                match pitch_prefix(p, true) {
                    Some((m, n)) if n == p.len() => pitches.push(m),
                    _ => return Err(format!("'{}' in [..] is not a pitch like E2", p)),
                }
            }
            if pitches.is_empty() {
                return Err("empty []".into());
            }
            let placed = self.assign(&pitches)?;
            let mut shape: Shape = [None; STRINGS];
            for &(s, f) in &placed {
                shape[s] = Some(f as f32);
            }
            if pattern.is_some() {
                return self.play_shape(t, shape, d, pattern, vel, shift, ctx.swing);
            }
            // a pinch: these strings plucked together, the others untouched
            let on = t + shift + Self::lean(t, ctx.swing);
            for &(s, f) in &placed {
                self.keep(s, t);
                self.place(s, Some(f as f32), t.min(on));
                self.push(on, O_PLUCK, GtrEvent::Pluck {
                    s: s as u8, vel, up: false, dead: false, harm: None, palm: 0.0, stroke: self.stroke,
                });
                self.damp_at(s, t + d, false);
            }
            self.move_hand(placed.iter().map(|p| p.1 as f32));
            return Ok(d);
        }
        let first = head.as_bytes().first().copied().unwrap_or(b' ');
        // a natural harmonic by its mode: `3*7` touches string 3 at the
        // node of mode 7, 1/7 of the string from the nut (where fret
        // -12 log2(1 - 1/7) = 2.67 would be)
        if first.is_ascii_digit() && !head.contains('/') {
            if let Some(star) = head.find('*') {
                if let Ok(s) = head[..star].parse::<usize>() {
                    if !(1..=STRINGS).contains(&s) {
                        return Err(format!("string {}: strings are 1 (high e) to 6 (low E)", s));
                    }
                    if pattern.is_some() {
                        return Err("a note takes no '=' pattern (patterns ride chords)".into());
                    }
                    let rest = &head[star + 1..];
                    let (n, used) = num_prefix(rest)
                        .ok_or_else(|| format!("'{}': S*N is string S touched at the node of mode N (3*7)", head))?;
                    if n.fract() != 0.0 || n < 2.0 {
                        return Err(format!("harmonic mode {} must be a whole number from 2", n));
                    }
                    let touch = -12.0 * (1.0 - 1.0 / n).log2();
                    if touch > MAX_FRET as f64 {
                        return Err(format!("mode {}'s node lies off the neck", n));
                    }
                    let chain = format!("*{:.6}{}", touch, &rest[used..]);
                    return self.note(t, Some(s - 1), Some(Target::Fret(0.0)), &chain, vel, shift, ctx);
                }
            }
        }
        // a string/fret note
        if first.is_ascii_digit() && head.contains('/') {
            if pattern.is_some() {
                return Err("a note takes no '=' pattern (patterns ride chords)".into());
            }
            let slash = head.find('/').unwrap();
            let s: usize = head[..slash]
                .parse()
                .ok()
                .filter(|s| (1..=STRINGS).contains(s))
                .ok_or_else(|| format!("string '{}' : strings are 1 (high e) to 6 (low E)", &head[..slash]))?;
            let rest = &head[slash + 1..];
            let (start, used) = if let Some(r) = rest.strip_prefix('x') {
                let _ = r;
                (None, 1)
            } else {
                let (f, n) = num_prefix(rest)
                    .ok_or_else(|| format!("'{}': a fret is a number (0 open) or x (dead)", rest))?;
                (Some(Target::Fret(f as f32)), n)
            };
            return self.note(t, Some(s - 1), start, &rest[used..], vel, shift, ctx);
        }
        // a shape
        if let Some(shape) = parse_shape(word) {
            let d = beats(dur)?;
            return self.play_shape(t, shape, d, pattern, vel, shift, ctx.swing);
        }
        if first.is_ascii_digit() || first == b'x' {
            return Err(format!(
                "'{}': a string/fret note is S/F (3/5), a shape six frets low to high (x32010) \
                 or dotted (8.10.10.9.8.8)",
                head
            ));
        }
        // a pitch note, if it is one inside the guitar's range
        if let Some((m, n)) = pitch_prefix(head, true) {
            let lo = (0..STRINGS).map(|s| self.open(s)).min().unwrap();
            let hi = (0..STRINGS).map(|s| self.open(s)).max().unwrap() + REACH;
            let tail = &head[n..];
            let slash_chord = tail.starts_with('/')
                && !tail.as_bytes().get(1).map_or(false, |c| c.is_ascii_digit());
            if (lo..=hi).contains(&m) && !slash_chord {
                if pattern.is_some() {
                    return Err("a note takes no '=' pattern (patterns ride chords)".into());
                }
                let (s, tail) = match tail.strip_prefix('/') {
                    Some(r) => {
                        let k = r.bytes().take_while(|c| c.is_ascii_digit()).count();
                        let s: usize = r[..k]
                            .parse()
                            .ok()
                            .filter(|s| (1..=STRINGS).contains(s))
                            .ok_or_else(|| format!("string '{}': strings are 1 to 6", &r[..k]))?;
                        (Some(s - 1), &r[k..])
                    }
                    None => (None, tail),
                };
                return self.note(t, s, Some(Target::Pitch(m)), tail, vel, shift, ctx);
            }
        }
        // a chord name
        let d = beats(dur)?;
        let shape = self.chord(word)?;
        self.play_shape(t, shape, d, pattern, vel, shift, ctx.swing)
    }

    /// Strings for pitches played together: distinct strings, the lowest
    /// pitch on the lowest string, frets near the hand, stretch <= 4.
    fn assign(&self, pitches: &[i32]) -> Result<Vec<(usize, i32)>, String> {
        let mut ps = pitches.to_vec();
        ps.sort_unstable();
        if ps.len() > STRINGS {
            return Err("more than six pitches".into());
        }
        let mut best: Option<(f32, Vec<(usize, i32)>)> = None;
        let mut cur = Vec::new();
        self.assign_dfs(&ps, STRINGS, &mut cur, &mut best);
        best.map(|b| b.1).ok_or_else(|| {
            let names: Vec<String> = ps.iter().map(|p| p.to_string()).collect();
            format!(
                "no fingering for MIDI {} on distinct strings within a 4-fret stretch",
                names.join(" ")
            )
        })
    }

    fn fret_cost(&self, f: i32) -> f32 {
        if f == 0 {
            return if self.hand <= 5.0 { 0.0 } else { 1.5 };
        }
        let f = f as f32;
        let out = if f < self.hand {
            self.hand - f
        } else if f > self.hand + 3.0 {
            f - self.hand - 3.0
        } else {
            0.0
        };
        out + 0.1 * f
    }

    fn assign_dfs(
        &self,
        ps: &[i32],
        below: usize,
        cur: &mut Vec<(usize, i32)>,
        best: &mut Option<(f32, Vec<(usize, i32)>)>,
    ) {
        let k = cur.len();
        if k == ps.len() {
            let fretted: Vec<i32> = cur.iter().map(|c| c.1).filter(|f| *f > 0).collect();
            if let (Some(lo), Some(hi)) = (fretted.iter().min(), fretted.iter().max()) {
                if hi - lo > 4 {
                    return;
                }
            }
            let mut cost: f32 = cur.iter().map(|c| self.fret_cost(c.1)).sum();
            for w in cur.windows(2) {
                cost += 0.3 * (w[0].0 - w[1].0 - 1) as f32;
            }
            if best.as_ref().map_or(true, |b| cost < b.0) {
                *best = Some((cost, cur.clone()));
            }
            return;
        }
        // strings below `below` in index terms: higher strings
        for s in (0..below).rev() {
            let f = ps[k] - self.open(s);
            if !(0..=REACH).contains(&f) {
                continue;
            }
            cur.push((s, f));
            self.assign_dfs(ps, s, cur, best);
            cur.pop();
        }
    }

    /// A chord name's voicing (cached).
    fn chord(&mut self, name: &str) -> Result<Shape, String> {
        if let Some(s) = self.shapes.get(name) {
            return Ok(*s);
        }
        let c = parse_chord_name(name)?;
        let mut shape = None;
        if c.pos.is_none() && !c.slash && self.tuning == STANDARD {
            shape = OPEN_CHORDS
                .iter()
                .find(|(n, _)| *n == c.key)
                .and_then(|(_, s)| parse_shape(s));
        }
        let shape = match shape {
            Some(s) => s,
            None => self.voice(&c).ok_or_else(|| {
                format!("no playable voicing for chord '{}' in this tuning", name)
            })?,
        };
        self.shapes.insert(name.to_string(), shape);
        Ok(shape)
    }

    /// Search a voicing: frets in a 4-fret window (or open), contiguous
    /// sounding strings, the bass (root or slash note) lowest, every
    /// chord tone but perhaps the fifth, at most four fingers (a barre
    /// counts one, and leaves no open string).
    fn voice(&self, c: &ChordName) -> Option<Shape> {
        let tone = |pc: i32| -> bool {
            c.ivs.iter().any(|i| (c.root + i).rem_euclid(12) == pc) || pc == c.bass
        };
        let (w0, w1) = match c.pos {
            Some(p) => (p.max(1) as i32, p.max(1) as i32 + 3),
            None => (1, 12),
        };
        let open_ok = c.pos.map_or(true, |p| p == 0);
        let min_strings = if c.ivs.len() == 2 { 2 } else { 3 };
        let mut best: Option<(f32, Shape)> = None;
        for w in w0..=w1 {
            let mut opts: Vec<Vec<Option<i32>>> = Vec::new();
            for s in 0..STRINGS {
                let mut o = vec![None];
                if open_ok && tone(self.open(s).rem_euclid(12)) {
                    o.push(Some(0));
                }
                for f in w..=w + 3 {
                    if tone((self.open(s) + f).rem_euclid(12)) {
                        o.push(Some(f));
                    }
                }
                opts.push(o);
            }
            let mut pick = [None; STRINGS];
            self.voice_dfs(c, &opts, 0, &mut pick, min_strings, &mut best);
        }
        best.map(|b| b.1)
    }

    fn voice_dfs(
        &self,
        c: &ChordName,
        opts: &[Vec<Option<i32>>],
        s: usize,
        pick: &mut [Option<i32>; STRINGS],
        min_strings: usize,
        best: &mut Option<(f32, Shape)>,
    ) {
        if s < STRINGS {
            for o in &opts[s] {
                pick[s] = *o;
                self.voice_dfs(c, opts, s + 1, pick, min_strings, best);
            }
            return;
        }
        let sounding: Vec<usize> = (0..STRINGS).filter(|&s| pick[s].is_some()).collect();
        let n = sounding.len();
        if n < min_strings {
            return;
        }
        let (top, low) = (sounding[0], sounding[n - 1]);
        if low - top + 1 != n {
            return;
        }
        let pc = |s: usize| (self.open(s) + pick[s].unwrap()).rem_euclid(12);
        if pc(low) != c.bass {
            return;
        }
        let mut missing_fifth = false;
        for &i in c.ivs {
            let want = (c.root + i).rem_euclid(12);
            if !sounding.iter().any(|&s| pc(s) == want) {
                if i == 7 && c.ivs.len() > 2 {
                    missing_fifth = true;
                } else {
                    return;
                }
            }
        }
        let fretted: Vec<i32> = sounding.iter().map(|&s| pick[s].unwrap()).filter(|f| *f > 0).collect();
        let opens = n - fretted.len();
        let minf = fretted.iter().cloned().min().unwrap_or(0);
        let maxf = fretted.iter().cloned().max().unwrap_or(0);
        let at_min = fretted.iter().filter(|f| **f == minf).count();
        let fingers = if fretted.len() > 4 && at_min > 1 {
            if opens > 0 {
                return;
            }
            fretted.len() - at_min + 1
        } else {
            fretted.len()
        };
        if fingers > 4 {
            return;
        }
        let place = match c.pos {
            Some(p) => (minf - p as i32).abs() as f32 * 1.5,
            None => minf as f32,
        };
        let cost = -3.0 * n as f32
            + place
            + if missing_fifth { 2.0 } else { 0.0 }
            + 0.3 * fingers as f32
            + top as f32
            + if maxf - minf >= 3 { 4.0 } else { 0.0 }
            // an open string under a hand high on the neck: players barre
            + if minf >= 4 { 2.0 * opens as f32 } else { 0.0 };
        if best.as_ref().map_or(true, |b| cost < b.0) {
            let mut shape: Shape = [None; STRINGS];
            for s in 0..STRINGS {
                shape[s] = pick[s].map(|f| f as f32);
            }
            *best = Some((cost, shape));
        }
    }

    /// A chord: place the hand, play the pattern, damp at the end (the
    /// next chord keeps what it shares).
    #[allow(clippy::too_many_arguments)]
    fn play_shape(
        &mut self,
        t: f64,
        shape: Shape,
        dur: f64,
        pattern: Option<&str>,
        vel: f32,
        shift: f64,
        swing: f64,
    ) -> Result<f64, String> {
        let steps = match pattern {
            Some(p) => parse_pattern(p)?,
            None => vec![Step::Strum { up: false, accent: false }],
        };
        if pattern.is_some() && steps.len() as f64 * self.grid > dur + EPS {
            return Err(format!(
                "pattern '{}' is {} slots of {} beats, longer than the chord's {} beats",
                pattern.unwrap(),
                steps.len(),
                self.grid,
                dur
            ));
        }
        if pattern.is_some() && dur / self.grid > MOST_SLOTS {
            return Err(format!(
                "pattern '{}' over {} beats in slots of {}: at most {} slots fit one chord",
                pattern.unwrap(),
                dur,
                self.grid,
                MOST_SLOTS
            ));
        }
        let on0 = t + shift + Self::lean(t, swing);
        let tf = t.min(on0);
        for s in 0..STRINGS {
            if shape[s].is_some() && shape[s] == self.cur[s] {
                self.keep(s, t);
            }
        }
        for s in 0..STRINGS {
            self.place(s, shape[s], tf);
        }
        self.move_hand(shape.iter().flatten().cloned());
        let bass = (0..STRINGS).rev().find(|&s| shape[s].is_some()).unwrap_or(STRINGS - 1);
        let alt = if bass >= 4 { 3 } else { bass.saturating_sub(1) };
        let accent = (vel * 1.25).min(1.0);
        let mut k = 0usize;
        while (k as f64) * self.grid < dur - EPS {
            let beat = t + k as f64 * self.grid;
            let on = beat + shift + Self::lean(beat, swing);
            match &steps[k % steps.len()] {
                Step::Rest => {}
                Step::Strum { up, accent: acc } => {
                    let top = match (up, acc) {
                        (false, _) => 6,
                        (true, false) => 4,
                        (true, true) => 5,
                    };
                    let v = if *acc { accent } else if *up { vel * 0.85 } else { vel };
                    self.push(on, O_PLUCK, GtrEvent::Strum {
                        frets: shape, vel: v, up: *up, top, chuck: false, stroke: self.stroke,
                    });
                }
                Step::Chuck => {
                    self.push(on, O_PLUCK, GtrEvent::Strum {
                        frets: shape, vel, up: false, top: 6, chuck: true, stroke: self.stroke,
                    });
                }
                Step::Pluck(picks) => {
                    for p in picks.clone() {
                        let s = match p {
                            Pick::Str(s) => s,
                            Pick::Bass => bass,
                            Pick::Alt => alt,
                        };
                        self.push(on, O_PLUCK, GtrEvent::Pluck {
                            s: s as u8, vel, up: false, dead: shape[s].is_none(), harm: None, palm: 0.0, stroke: self.stroke,
                        });
                    }
                }
            }
            if pattern.is_none() {
                break;
            }
            k += 1;
        }
        for s in 0..STRINGS {
            if shape[s].is_some() {
                self.damp_at(s, t + dur, true);
            }
        }
        Ok(dur)
    }

    fn fret_of(&self, s: usize, target: Target) -> Result<f32, String> {
        let f = match target {
            Target::Fret(f) => f,
            Target::Pitch(m) => (m - self.open(s)) as f32,
        };
        if !(0.0..=MAX_FRET).contains(&f) {
            return Err(match target {
                Target::Pitch(_) => format!(
                    "that pitch is not on string {} (it would be fret {})",
                    s + 1,
                    f
                ),
                Target::Fret(_) => format!("fret {} is off the neck (0-{})", f, MAX_FRET),
            });
        }
        Ok(f)
    }

    /// A single-string note and its technique chain.
    #[allow(clippy::too_many_arguments)]
    fn note(
        &mut self,
        t: f64,
        string: Option<usize>,
        start: Option<Target>,
        chain: &str,
        vel: f32,
        shift: f64,
        ctx: Ctx,
    ) -> Result<f64, String> {
        // parse the chain
        let mut segs = vec![Seg { tech: Tech::Pluck, dur: None, vib: None }];
        let (mut ring, mut palm, mut up) = (false, 0.0f32, false);
        let mut harm: Option<Option<f32>> = None;
        let mut prebend = 0.0f32;
        let mut i = 0;
        let b = chain.as_bytes();
        let num = |i: &mut usize, what: &str| -> Result<f64, String> {
            let (v, n) = num_prefix(&chain[*i..])
                .ok_or_else(|| format!("'{}' needs a number at '{}'", what, &chain[*i..]))?;
            *i += n;
            Ok(v)
        };
        let target = |i: &mut usize, what: &str| -> Result<Target, String> {
            if let Some((v, n)) = num_prefix(&chain[*i..]) {
                *i += n;
                return Ok(Target::Fret(v as f32));
            }
            if let Some((m, n)) = pitch_prefix(&chain[*i..], false) {
                *i += n;
                return Ok(Target::Pitch(m));
            }
            Err(format!("'{}' needs a fret or a pitch (h7, hB3) at '{}'", what, &chain[*i..]))
        };
        while i < b.len() {
            let c = b[i] as char;
            i += 1;
            match c {
                ':' => {
                    let d = num(&mut i, ":")?;
                    if d <= 0.0 {
                        return Err("duration must be positive".into());
                    }
                    let last = segs.last_mut().unwrap();
                    if last.dur.is_some() {
                        return Err("two durations on one segment".into());
                    }
                    last.dur = Some(d);
                }
                'h' | 'p' => {
                    let hammer = c == 'h';
                    let tg = target(&mut i, if hammer { "h" } else { "p" })?;
                    let how = if b.get(i) == Some(&b'x') {
                        i += 1;
                        let x = num(&mut i, "legato force multiplier x")?;
                        if !(0.0..=2.0).contains(&x) {
                            return Err("legato force multiplier must be in 0..2".into());
                        }
                        if hammer { FretMove::HammerForce(x as f32) } else { FretMove::PullForce(x as f32) }
                    } else if hammer {
                        FretMove::Hammer
                    } else {
                        FretMove::Pull
                    };
                    segs.push(Seg { tech: Tech::Legato(tg, how), dur: None, vib: None });
                }
                's' => segs.push(Seg { tech: Tech::Slide(target(&mut i, "s")?), dur: None, vib: None }),
                'b' => segs.push(Seg { tech: Tech::Bend(num(&mut i, "b")? as f32), dur: None, vib: None }),
                'r' => segs.push(Seg { tech: Tech::Release, dur: None, vib: None }),
                'B' => {
                    if segs.len() > 1 {
                        return Err("B (pre-bend) belongs before the techniques".into());
                    }
                    prebend = num(&mut i, "B")? as f32;
                }
                'v' => {
                    let depth = match num_prefix(&chain[i..]) {
                        Some((v, n)) => {
                            i += n;
                            v as f32
                        }
                        None => 0.25,
                    };
                    if b.get(i) == Some(&b':') {
                        segs.push(Seg { tech: Tech::Hold, dur: None, vib: Some(depth) });
                    } else {
                        segs.last_mut().unwrap().vib = Some(depth);
                    }
                }
                '*' => {
                    harm = Some(match num_prefix(&chain[i..]) {
                        Some((v, n)) => {
                            i += n;
                            Some(v as f32)
                        }
                        None => None,
                    });
                }
                'L' => ring = true,
                // `M` palm-muted (0.6), `M0.3` with its own amount, 0..1
                'M' => {
                    palm = match num_prefix(&chain[i..]) {
                        Some((v, n)) => {
                            i += n;
                            if !(v > 0.0 && v <= 1.0) {
                                return Err(format!("palm mute amount M{} must lie in (0, 1]", v));
                            }
                            v as f32
                        }
                        None => 0.6,
                    };
                }
                'u' => up = true,
                c => {
                    return Err(format!(
                        "'{}' is not a technique or flag (h p s b B r v * L M u, :beats)",
                        c
                    ))
                }
            }
        }
        let dead = start.is_none();
        if dead && (segs.len() > 1 || harm.is_some() || prebend != 0.0) {
            return Err("a dead note (x) takes no techniques".into());
        }
        // its string
        let s = match (string, start) {
            (Some(s), _) => s,
            (None, Some(Target::Pitch(m))) => self.assign(&[m])?[0].0,
            (None, _) => unreachable!(),
        };
        let fret = match start {
            Some(t) => Some(self.fret_of(s, t)?),
            None => None,
        };
        // a harmonic: natural = open string touched at the fret
        let (fret, harm) = match (harm, fret) {
            (Some(None), Some(f)) => (Some(0.0), Some(f)),
            (Some(Some(n)), Some(f)) => {
                if n <= f || n > MAX_FRET {
                    return Err(format!("harmonic touch fret {} must lie above fret {}", n, f));
                }
                (Some(f), Some(n))
            }
            (_, f) => (f, None),
        };
        self.keep(s, t);
        let base = t + shift + Self::lean(t, ctx.swing);
        self.place(s, fret, t.min(base));
        if prebend != 0.0 {
            self.push(t.min(base), O_FRET, GtrEvent::Bend { s: s as u8, semis: prebend, secs: t.min(base) });
            self.bend[s] = prebend;
        }
        self.push(base, O_PLUCK, GtrEvent::Pluck { s: s as u8, vel, up, dead, harm, palm, stroke: self.stroke });
        let mut at = 0.0;
        let mut frets_used = vec![fret.unwrap_or(0.0)];
        let bend_next = matches!(segs.get(1).map(|s| s.tech), Some(Tech::Bend(_)));
        for (k, seg) in segs.iter().enumerate() {
            // the pluck's own segment, unlengthed, before a bend: the bend
            // starts at the pluck (`2/8b2:1`)
            let d = match seg.dur {
                Some(d) => d,
                None if k == 0 && bend_next => 0.0,
                None => ctx.len,
            };
            let start = base + at;
            match seg.tech {
                Tech::Pluck | Tech::Hold => {}
                Tech::Legato(tg, how) => {
                    let f = self.fret_of(s, tg)?;
                    self.push(start, O_FRET, GtrEvent::Fret { s: s as u8, fret: f, how });
                    self.cur[s] = Some(f);
                    frets_used.push(f);
                }
                Tech::Slide(tg) => {
                    let f = self.fret_of(s, tg)?;
                    // half the segment; the instrument caps it at gtr_slide s
                    let arrive = d * 0.5;
                    self.push(start, O_MOVE, GtrEvent::Slide { s: s as u8, fret: f, secs: start + arrive });
                    self.cur[s] = Some(f);
                    frets_used.push(f);
                }
                Tech::Bend(semis) => {
                    self.push(start, O_MOVE, GtrEvent::Bend { s: s as u8, semis, secs: start + d });
                    self.bend[s] = semis;
                }
                Tech::Release => {
                    self.push(start, O_MOVE, GtrEvent::Bend { s: s as u8, semis: 0.0, secs: start + d });
                    self.bend[s] = 0.0;
                }
            }
            if let Some(depth) = seg.vib {
                self.push(start, O_MOVE, GtrEvent::Vibrato { s: s as u8, depth });
                self.push(start + d, O_DAMP, GtrEvent::Vibrato { s: s as u8, depth: 0.0 });
            }
            at += d;
        }
        if !ring {
            self.damp_at(s, t + at, false);
        }
        self.move_hand(frets_used.into_iter());
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx { vel: 0.8, len: 1.0, swing: 0.5 }
    }

    fn run(tokens: &str) -> Vec<(f64, u8, GtrEvent)> {
        let mut g = GuitarScore::new(STANDARD, 0, 0.5);
        let mut t = 0.0;
        // split as the song tokenizer does: a `[..]` group is one token
        let mut toks: Vec<String> = Vec::new();
        let mut depth = 0;
        for w in tokens.split_whitespace() {
            if depth > 0 {
                let last = toks.last_mut().unwrap();
                last.push(' ');
                last.push_str(w);
            } else {
                toks.push(w.to_string());
            }
            depth += w.matches('[').count() as i32 - w.matches(']').count() as i32;
        }
        for tok in &toks {
            t += g.token(tok, t, ctx()).unwrap_or_else(|e| panic!("{}: {}", tok, e));
        }
        g.finish()
    }

    fn err(tok: &str) -> String {
        let mut g = GuitarScore::new(STANDARD, 0, 0.5);
        g.token(tok, 0.0, ctx()).unwrap_err()
    }

    fn sh(s: &str) -> Shape {
        parse_shape(s).unwrap()
    }

    #[test]
    fn library_shapes_are_their_chords() {
        let g = GuitarScore::new(STANDARD, 0, 0.5);
        for (name, shape) in OPEN_CHORDS {
            let c = parse_chord_name(name).unwrap();
            assert_eq!(&c.key, name, "library key");
            let s = parse_shape(shape).unwrap();
            let low = (0..STRINGS).rev().find(|&i| s[i].is_some()).unwrap();
            let pc = |i: usize| (g.open(i) + s[i].unwrap() as i32).rem_euclid(12);
            assert_eq!(pc(low), c.root, "{name} bass");
            for i in 0..STRINGS {
                if s[i].is_some() {
                    assert!(c.ivs.iter().any(|v| (c.root + v).rem_euclid(12) == pc(i)), "{name} s{}", i + 1);
                }
            }
        }
    }

    #[test]
    fn voicings_found_by_search() {
        let mut g = GuitarScore::new(STANDARD, 0, 0.5);
        assert_eq!(g.chord("C").unwrap(), sh("x32010"));
        assert_eq!(g.chord("B").unwrap(), sh("x24442"));
        assert_eq!(g.chord("F#m").unwrap(), sh("244222"));
        assert_eq!(g.chord("C#m").unwrap(), sh("x46654"));
        assert_eq!(g.chord("Am^5").unwrap(), sh("577555"));
        let cg = g.chord("C/G").unwrap();
        assert_eq!(cg[5], Some(3.0), "C/G has G in the bass: {:?}", cg);
        for name in ["F#m7", "Bb", "G7", "A7sus4", "Bdim", "Caug", "A9", "Bm7b5", "E_5", "C_6", "Ebmaj7", "Dm/F"] {
            g.chord(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        // drop D: the library is for standard tuning; D still voices
        let mut d = GuitarScore::new(parse_tuning("dropd").unwrap(), 0, 0.5);
        let s = d.chord("D").unwrap();
        assert_eq!(s[5], Some(0.0), "drop-D D uses the low D: {:?}", s);
    }

    #[test]
    fn progression_strums_and_rings_common_strings() {
        let ev = run("C:4=d.du.udu G:4=d.du.udu Am:4 F:4");
        let strums: Vec<f64> = ev.iter().filter(|e| matches!(e.2, GtrEvent::Strum { .. })).map(|e| e.0).collect();
        // 5 per bar for the patterned chords, then one each
        assert_eq!(strums, vec![0.0, 1.0, 1.5, 2.5, 3.0, 3.5, 4.0, 5.0, 5.5, 6.5, 7.0, 7.5, 8.0, 12.0]);
        let ups: Vec<u8> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Strum { up: true, top, .. } => Some(top),
            _ => None,
        }).collect();
        assert!(ups.iter().all(|t| *t == 4));
        // C x32010 -> G 320003: string 3 (index 2) keeps fret 0, rings on;
        // strings 1,2,4,5 change and are damped at 4; string 6 was muted
        let damps4: Vec<u8> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Damp { s, .. } if e.0 == 4.0 => Some(s),
            _ => None,
        }).collect();
        assert_eq!(damps4, vec![0, 1, 3, 4]);
        // G -> Am x02210: string 3 open in both? Am string 3 = 2: damped.
        let damps8: Vec<u8> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Damp { s, .. } if e.0 == 8.0 => Some(s),
            _ => None,
        }).collect();
        assert_eq!(damps8, vec![0, 1, 2, 3, 4, 5]);
        // Am -> F 133211: strings 2 and 3 keep frets 1 and 2
        let damps12: Vec<u8> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Damp { s, .. } if e.0 == 12.0 => Some(s),
            _ => None,
        }).collect();
        assert_eq!(damps12, vec![0, 3, 4]);
        // frets placed at 4 for G: strings changing only
        let frets4: Vec<(u8, f32)> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Fret { s, fret, how: FretMove::Place } if e.0 == 4.0 => Some((s, fret)),
            _ => None,
        }).collect();
        assert_eq!(frets4, vec![(0, 3.0), (1, 0.0), (3, 0.0), (4, 2.0), (5, 3.0)]);
        // the last chord's strings are damped at its end
        assert_eq!(ev.iter().filter(|e| e.0 == 16.0).count(), 6);
        assert!(ev.iter().all(|e| e.2 != GtrEvent::Nop));
    }

    #[test]
    fn travis_pattern() {
        let ev = run("C:4=b3a2b3a2");
        let plucks: Vec<(f64, u8)> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Pluck { s, dead: false, .. } => Some((e.0, s)),
            _ => None,
        }).collect();
        assert_eq!(
            plucks,
            vec![(0.0, 4), (0.5, 2), (1.0, 3), (1.5, 1), (2.0, 4), (2.5, 2), (3.0, 3), (3.5, 1)]
        );
        // repeats to fill, and [..] pinches
        let ev = run("G:4=[61]3");
        let at0 = ev.iter().filter(|e| e.0 == 0.0 && matches!(e.2, GtrEvent::Pluck { .. })).count();
        assert_eq!(at0, 2);
        let n = ev.iter().filter(|e| matches!(e.2, GtrEvent::Pluck { .. })).count();
        assert_eq!(n, 12);
    }

    #[test]
    fn single_line_techniques() {
        let ev = run("3/5:0.5h7:0.5p5:1 2/8b2:1r:1 4/7:2v 3/12* 3/2*14 5/x:0.5 6/0:0.5M");
        let has = |b: f64, want: &GtrEvent| ev.iter().any(|e| e.0 == b && &e.2 == want);
        let stroke = Stroke::default();
        assert!(has(0.0, &GtrEvent::Fret { s: 2, fret: 5.0, how: FretMove::Place }));
        assert!(has(0.5, &GtrEvent::Fret { s: 2, fret: 7.0, how: FretMove::Hammer }));
        assert!(has(1.0, &GtrEvent::Fret { s: 2, fret: 5.0, how: FretMove::Pull }));
        assert!(has(2.0, &GtrEvent::Damp { s: 2, how: DampHow::Lift }));
        assert!(has(2.0, &GtrEvent::Bend { s: 1, semis: 0.0, secs: 2.0 }) == false);
        assert!(has(2.0, &GtrEvent::Bend { s: 1, semis: 2.0, secs: 3.0 }));
        assert!(has(3.0, &GtrEvent::Bend { s: 1, semis: 0.0, secs: 4.0 }));
        assert!(has(4.0, &GtrEvent::Vibrato { s: 3, depth: 0.25 }));
        assert!(has(6.0, &GtrEvent::Vibrato { s: 3, depth: 0.0 }));
        assert!(has(6.0, &GtrEvent::Pluck { s: 2, vel: 0.8, up: false, dead: false, harm: Some(12.0), palm: 0.0, stroke }));
        assert!(has(6.0, &GtrEvent::Fret { s: 2, fret: 0.0, how: FretMove::Place }));
        assert!(has(7.0, &GtrEvent::Fret { s: 2, fret: 2.0, how: FretMove::Place }));
        assert!(has(7.0, &GtrEvent::Pluck { s: 2, vel: 0.8, up: false, dead: false, harm: Some(14.0), palm: 0.0, stroke }));
        assert!(has(8.0, &GtrEvent::Fret { s: 4, fret: -1.0, how: FretMove::Place }));
        assert!(has(8.0, &GtrEvent::Pluck { s: 4, vel: 0.8, up: false, dead: true, harm: None, palm: 0.0, stroke }));
        assert!(has(8.5, &GtrEvent::Pluck { s: 5, vel: 0.8, up: false, dead: false, harm: None, palm: 0.6, stroke }));
        assert!(has(9.0, &GtrEvent::Damp { s: 5, how: DampHow::Lift }));
        // a light lean, then lifted
        let ev = run("1/0:1L lean=1@0.005,G@0.01 R:1 lean=");
        assert!(ev.iter().any(|e| e.0 == 1.0 && e.2 == GtrEvent::Damp { s: 0, how: DampHow::Lean(0.005) }));
        assert!(ev.iter().any(|e| e.0 == 1.0 && e.2 == GtrEvent::Damp { s: 2, how: DampHow::Lean(0.01) }));
        assert!(ev.iter().any(|e| e.0 == 2.0 && e.2 == GtrEvent::Damp { s: 255, how: DampHow::Lean(0.0) }));
        // a palm mute with its own amount
        let ev = run("6/0:1M0.3 6/0:1M 6/0:1LM0.85");
        let palms: Vec<f32> = ev.iter().filter_map(|e| match e.2 { GtrEvent::Pluck { palm, .. } => Some(palm), _ => None }).collect();
        assert_eq!(palms, vec![0.3, 0.6, 0.85]);
        // slide: half the segment (the instrument caps it at gtr_slide s)
        let ev = run("3/5:1s9:1");
        assert!(ev.iter().any(|e| e.0 == 1.0
            && matches!(e.2, GtrEvent::Slide { s: 2, fret, secs } if fret == 9.0 && (secs - 1.5).abs() < 1e-9)));
        // pre-bend at the pluck, released after
        let ev = run("2/8B1:1r:1");
        assert_eq!(ev[1], (0.0, O_FRET, GtrEvent::Bend { s: 1, semis: 1.0, secs: 0.0 }));
    }

    /// `'thumb` marks the plucks of its own token, chain, group or pattern.
    /// Anywhere but last it is an error; so is a name nobody gave.
    #[test]
    fn a_stroke_belongs_to_its_token() {
        let thumb = Stroke { finger: Some(0.6), ..Default::default() };
        let mut g = GuitarScore::new(STANDARD, 0, 0.5);
        g.strokes.insert("thumb".into(), thumb);
        let tokens = ["6/0:0.5h2:0.5L'thumb@0.7~0.01", "1/0:1", "6/0:1'thumb!G@0.5", "[E2 B2]:1'thumb", "C:1=d.'thumb", "C:1=b."];
        for (i, tok) in tokens.iter().enumerate() {
            assert_eq!(g.token(tok, i as f64, ctx()).unwrap(), 1.0, "{tok}");
        }
        for (tok, want) in [
            ("6/0'nail", "no stroke called 'nail' above this track (strokes there: thumb)"),
            ("6/0'thumb:1", "goes last"),
            ("6/0:1@0.7'thumb", "goes last"),
            ("C:1'thumb=d.", "goes last"),
            ("[E2'thumb B2]:1", "goes last"),
            ("6/0:1'", "goes last"),
        ] {
            let e = g.token(tok, 6.0, ctx()).unwrap_err();
            assert!(e.contains(want), "{tok}: {e}");
        }
        let played: Vec<(f64, bool)> = g
            .finish()
            .iter()
            .filter_map(|e| match e.2 {
                GtrEvent::Pluck { stroke, .. } | GtrEvent::Strum { stroke, .. } => Some((e.0, stroke == thumb)),
                _ => None,
            })
            .collect();
        assert_eq!(played, [(0.01, true), (1.0, false), (2.0, true), (3.0, true), (3.0, true), (4.0, true), (5.0, false)]);
    }

    #[test]
    fn left_hand_dynamics_belong_to_each_transition() {
        let ev = run("2/3:0.5h5x1.2:0.25p3x0.4:0.25L@0.6");
        assert!(ev.iter().any(|e| matches!(e.2, GtrEvent::Pluck { vel: 0.6, .. })));
        assert!(ev.iter().any(|e| e.0 == 0.5 && e.2 == GtrEvent::Fret { s: 1, fret: 5.0, how: FretMove::HammerForce(1.2) }));
        assert!(ev.iter().any(|e| e.0 == 0.75 && e.2 == GtrEvent::Fret { s: 1, fret: 3.0, how: FretMove::PullForce(0.4) }));
        assert!(err("2/3h5x2.1").contains("force multiplier"));
        assert!(err("2/3p0x").contains("force multiplier"));
    }

    #[test]
    fn note_damps_cancel_on_the_same_string() {
        let ev = run("3/5 3/7 2/5L 2/5");
        let damps: Vec<(f64, u8)> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Damp { s, .. } => Some((e.0, s)),
            _ => None,
        }).collect();
        // 3/5 -> 3/7 at beat 1: cancelled (the next event is on string 3);
        // 3/7 ends at 2 and string 2 plays next: damped; L: no damp
        assert_eq!(damps, vec![(2.0, 2), (4.0, 1)]);
        // a rest lets a chord ring through it, not a note
        let ev = run("G:2 R:2 G:2");
        assert!(!ev.iter().any(|e| matches!(e.2, GtrEvent::Damp { .. }) && e.0 < 6.0));
        let ev = run("3/5 R 3/5");
        assert!(ev.iter().any(|e| e.0 == 1.0 && matches!(e.2, GtrEvent::Damp { s: 2, .. })));
        // a stop palms every string
        let ev = run("G:2 X:1");
        assert!(ev.iter().any(|e| e.0 == 2.0 && e.2 == GtrEvent::Damp { s: 255, how: DampHow::Palm }));
        assert!(!ev.iter().any(|e| matches!(e.2, GtrEvent::Damp { how: DampHow::Lift, .. })));
    }

    #[test]
    fn pitch_notes_and_chords() {
        // E4 is the open high e; G3 the open G; E4/2 fret 5 on the B
        let ev = run("E4 G3:0.5 E4/2 A3/3:0.5hB3:0.5 [E2 B2 E3]");
        let plucks: Vec<(f64, u8)> = ev.iter().filter_map(|e| match e.2 {
            GtrEvent::Pluck { s, .. } => Some((e.0, s)),
            _ => None,
        }).collect();
        assert_eq!(plucks, vec![(0.0, 0), (1.0, 2), (1.5, 1), (2.5, 2), (3.5, 5), (3.5, 4), (3.5, 3)]);
        assert!(ev.iter().any(|e| e.2 == GtrEvent::Fret { s: 1, fret: 5.0, how: FretMove::Place }));
        assert!(ev.iter().any(|e| e.0 == 3.0 && e.2 == GtrEvent::Fret { s: 2, fret: 4.0, how: FretMove::Hammer }));
        // chord names vs pitches: G7 A7 C9 are chords, E5 a pitch
        let ev = run("G7");
        assert!(matches!(ev.last().unwrap().2, GtrEvent::Damp { .. }));
        assert!(ev.iter().any(|e| matches!(e.2, GtrEvent::Strum { .. })));
        let ev = run("E5");
        assert!(ev.iter().any(|e| matches!(e.2, GtrEvent::Pluck { .. })));
        let ev = run("E_5:2=dd x32010 8.10.10.9.8.8:1=x");
        assert_eq!(ev.iter().filter(|e| matches!(e.2, GtrEvent::Strum { .. })).count(), 7);
        // capo: frets from the capo
        let mut g = GuitarScore::new(STANDARD, 2, 0.5);
        g.token("F#4", 0.0, ctx()).unwrap();
        assert!(g.finish().iter().any(|e| matches!(e.2, GtrEvent::Pluck { s: 0, .. })));
    }

    #[test]
    fn damp_marks_mute_open_strings() {
        let fret = |ev: &[(f64, u8, GtrEvent)], beat: f64, s: u8, f: f32| {
            ev.iter().any(|e| (e.0 - beat).abs() < 1e-9 && e.2 == GtrEvent::Fret { s, fret: f, how: FretMove::Place })
        };
        // a passage: G and D (strings 3, 4) muted, then lifted
        let ev = run("damp=G,D 2*7:1 damp= 1/0:1");
        assert!(fret(&ev, 0.0, 2, -1.0) && fret(&ev, 0.0, 3, -1.0), "{ev:?}");
        assert!(fret(&ev, 1.0, 2, 0.0) && fret(&ev, 1.0, 3, 0.0), "{ev:?}");
        // names by number, e and E apart, played strings stay muted no more
        let ev = run("damp=e,E,5 6/3:1");
        assert!(fret(&ev, 0.0, 0, -1.0) && fret(&ev, 0.0, 5, -1.0) && fret(&ev, 0.0, 4, -1.0), "{ev:?}");
        assert!(fret(&ev, 0.0, 5, 3.0), "{ev:?}");
        // one note's mark, before its pluck, its @vel kept
        let ev = run("R:1 2*7!G,A:4@0.5");
        assert!(fret(&ev, 1.0, 2, -1.0) && fret(&ev, 1.0, 4, -1.0), "{ev:?}");
        assert!(ev.iter().any(|e| matches!(e.2, GtrEvent::Pluck { s: 1, vel, .. } if vel == 0.5)), "{ev:?}");
        assert!(err("damp=H").contains("not a string"), "{}", err("damp=H"));
        assert!(err("damp=F").contains("no open string is F"), "{}", err("damp=F"));
        assert!(err("damp=7").contains("strings are 1"), "{}", err("damp=7"));
        assert!(err("2*7!").contains("names the strings"), "{}", err("2*7!"));
    }

    #[test]
    fn errors_name_the_problem() {
        assert!(err("7/3").contains("strings are 1"), "{}", err("7/3"));
        assert!(err("3/30").contains("off the neck"), "{}", err("3/30"));
        assert!(err("3/q").contains("a fret is a number"), "{}", err("3/q"));
        assert!(err("3/5:1z").contains("'z' is not a technique"), "{}", err("3/5:1z"));
        assert!(err("C:1=d.du.udu").contains("longer than"), "{}", err("C:1=d.du.udu"));
        assert!(err("C:4=dq").contains("'q' is not a pattern step"), "{}", err("C:4=dq"));
        assert!(err("C:60000=b3a2").contains("at most 100000 slots"), "{}", err("C:60000=b3a2"));
        let e = GuitarScore::new(STANDARD, 0, 1e-5).token("C:4=b3a2", 0.0, ctx()).unwrap_err();
        assert!(e.contains("at most 100000 slots"), "{e}");
        assert!(err("Cblah").contains("unknown chord quality"), "{}", err("Cblah"));
        assert!(err("E2/1").contains("not on string 1"), "{}", err("E2/1"));
        assert!(err("x3201").contains("shape"), "{}", err("x3201"));
        assert!(parse_tuning("D2,A2,D3,G3,B3,E4").unwrap()[5] == 38.0);
        assert!(parse_tuning("weird").is_err());
        // cents: per string, or once for a named tuning
        let t = parse_tuning("B1+40c,F#2+40c,B2+40c,F#3+40c,B3+40c,D#4-12.5c").unwrap();
        assert!((t[5] - 35.4).abs() < 1e-5 && (t[0] - (63.0 - 0.125)).abs() < 1e-5, "{t:?}");
        let s = parse_tuning("standard+40c").unwrap();
        assert!((s[0] - 64.4).abs() < 1e-5 && (s[5] - 40.4).abs() < 1e-5, "{s:?}");
        assert!(parse_tuning("E2+50c,A2,D3,G3,B3,E4").is_err());
        assert!(parse_tuning("E2+xc,A2,D3,G3,B3,E4").is_err());
        assert!(parse_tuning("E2,A2,D3,G3,B3,E4+40c").is_ok());
    }
}
