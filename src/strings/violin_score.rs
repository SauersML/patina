// src/strings/violin_score.rs
//
//! Song score parser for `track NAME violin` (`violin=strad|guarneri|chamber`),
//! and for `viola`, `cello`, `contrabass` and every `players=N` section.
//!
//! Track options:
//!   - `violin` or `violin=strad|guarneri|chamber`
//!   - `tune=standard|cross|sawmill|calico|baroque` or 4 notes low to high (`tune=G3,D4,A4,E5`)
//!   - `mics=...`, `body_size=0.8..1.3`, `vel=`, `len=`, `swing=`, mixer options, and `vln_*` knobs
//!
//! Score tokens (`|`, `>N` seeks, `(..)xN` repeats work as on any track):
//!   - `R` / `R:2` / `.` / `.:2` — rest: smoothly lifts the bow (strings ring in sympathy)
//!   - `X` / `X:1` — stop: damps all strings and lifts the bow
//!   - Pitches: `G3`, `F#4:1.5`, `Bb5@0.8`, `A4/3` (on string 3 = D), `F#4-14c` (cents offset)
//!   - Explicit string/semitone: `S/F` (`1`=E5 .. `4`=G3, `0` open, fractions ok: `3/2.5`)
//!   - Double stops / chords: `[G3 D4]:2`, `[D4 B4]:1.5v0.2`, `[3/0 2/2]:2`
//!   - Continuous fretless portamento: `D4>G4:2`, `A4/3>C5:1.5Lv0.3`, `3/0>3/5:2`
//!   - Modifiers (suffixes in any order):
//!       `d` down-bow, `u` up-bow, `L` legato slur (no bow change), `s` spiccato,
//!       `V0` / `V0.08` vibrato onset delay in seconds (section model),
//!       `p` pizzicato, `t` sul tasto, `P` sul ponticello, `*` / `*N` harmonic,
//!       `v` / `v0.3` vibrato depth (semitones; `v0` off), `:beats`, `@vel`, `~shift`,
//!       `@0.2>0.9` a hairpin over the note, `%` / `%7` tremolo (strokes per second;
//!       not on the `violin=` models)
//!   - In a section a chord is divisi: `[C4 E4 G4]` shares the players out.

use super::violin::{DeskNote, VlnEvent, STANDARD_TUNING, VIOLIN_STRINGS};

/// Highest stopped semitone above open string allowed in score notation.
pub const MAX_SEMI: f32 = 28.0;

const EPS: f64 = 1e-5;

/// Event sort order at one beat.
pub const O_LIFT: u8 = 1;
pub const O_DAMP: u8 = 2;
pub const O_FINGER: u8 = 3;
pub const O_BOW: u8 = 4;
pub const O_GLIDE: u8 = 5;

/// Track context passed from `song.rs` for each token.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub vel: f32,
    pub len: f64,
    pub swing: f64,
}

/// Parse a `tune=` option into open string MIDI pitches (string 1 E5 first .. string 4 G3).
pub fn parse_tuning(s: &str) -> Result<[f32; VIOLIN_STRINGS], String> {
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "standard" | "gdae" => return Ok(STANDARD_TUNING),
        "cross" | "aeae" => return Ok([76.0, 69.0, 64.0, 57.0]),
        "sawmill" | "adad" => return Ok([74.0, 69.0, 62.0, 57.0]),
        "calico" => return Ok([73.0, 69.0, 64.0, 57.0]),
        "baroque" | "415" => return Ok([75.0, 68.0, 61.0, 54.0]),
        _ => {}
    }
    let parts: Vec<&str> = s.split("," ).collect();
    if parts.len() != VIOLIN_STRINGS {
        return Err(format!(
            "tune={s}: expected standard, cross, sawmill, calico, baroque, or 4 notes low to high (e.g. G3,D4,A4,E5)"
        ));
    }
    let mut low_to_high = [0.0f32; VIOLIN_STRINGS];
    for (i, p) in parts.iter().enumerate() {
        let (midi, rest) = parse_pitch_prefix(p.trim())
            .ok_or_else(|| format!("tune={s}: bad note {p}"))?;
        if !rest.is_empty() {
            return Err(format!("tune={s}: trailing text {rest} in {p}"));
        }
        low_to_high[i] = midi;
    }
    // Store string 1 (highest, E5) first .. string 4 (lowest, G3)
    Ok([low_to_high[3], low_to_high[2], low_to_high[1], low_to_high[0]])
}

/// Parse a pitch like `G3`, `F#4`, `Bb5`, `F#4-14c`, `A4+5.5c` from the start of `s`.
/// Returns `(midi_float, remaining_slice)`.
fn parse_pitch_prefix(s: &str) -> Option<(f32, &str)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let pc = match bytes[0] {
        b'C' | b'c' => 0,
        b'D' | b'd' => 2,
        b'E' | b'e' => 4,
        b'F' | b'f' => 5,
        b'G' | b'g' => 7,
        b'A' | b'a' => 9,
        b'B' | b'b' => 11,
        _ => return None,
    };
    let mut idx = 1usize;
    let mut acc = 0i32;
    if idx < bytes.len() {
        if bytes[idx] == b'#' {
            acc = 1;
            idx += 1;
        } else if bytes[idx] == b'b' {
            acc = -1;
            idx += 1;
        }
    }
    if idx >= bytes.len() || !bytes[idx].is_ascii_digit() {
        return None;
    }
    let oct = (bytes[idx] - b'0') as i32;
    idx += 1;
    let mut midi = ((oct + 1) * 12 + pc + acc) as f32;

    // Optional +/-Nc cents offset (e.g. -14c, +6.5c)
    if idx < bytes.len() && (bytes[idx] == b'+' || bytes[idx] == b'-') {
        let sign = if bytes[idx] == b'-' { -1.0f32 } else { 1.0f32 };
        let num_start = idx + 1;
        let mut j = num_start;
        let mut saw_dot = false;
        while j < bytes.len() {
            if bytes[j].is_ascii_digit() {
                j += 1;
            } else if bytes[j] == b'.' && !saw_dot {
                saw_dot = true;
                j += 1;
            } else {
                break;
            }
        }
        if j > num_start && j < bytes.len() && (bytes[j] == b'c' || bytes[j] == b'C') {
            if let Ok(cents) = s[num_start..j].parse::<f32>() {
                midi += sign * cents / 100.0;
                idx = j + 1;
            }
        }
    }
    Some((midi, &s[idx..]))
}

#[derive(Clone, Debug)]
struct NoteSpec {
    /// Explicit string index (0=E5..3=G3) if forced via `S/F` or `PITCH/S`.
    string: Option<usize>,
    /// Target MIDI pitch (or stopped semitones if `is_explicit_semi` is true).
    val: f32,
    is_explicit_semi: bool,
    /// Optional portamento target (same encoding as val).
    glide_val: Option<(f32, bool)>,
}

#[derive(Clone, Debug, Default)]
struct Modifiers {
    dur: Option<f64>,
    vel: Option<f32>,
    vel_to: Option<f32>,
    trem: Option<f32>,
    shift: f64,
    dir: i8,
    slur: bool,
    spiccato: bool,
    pizz: bool,
    pos_override: Option<f32>,
    harmonic: Option<usize>,
    vib: Option<f32>,
    vib_delay: Option<f32>,
}

fn parse_float_prefix(s: &str, allow_sign: bool) -> Option<(f64, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if allow_sign && i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start_digits = i;
    let mut saw_dot = false;
    let mut saw_digit = false;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        } else if bytes[i] == b'.' && !saw_dot {
            saw_dot = true;
            i += 1;
        } else {
            break;
        }
    }
    if !saw_digit || i == start_digits {
        return None;
    }
    let v = s[..i].parse::<f64>().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some((v, &s[i..]))
}

/// Parse one note atom (without suffixes): `S/F`, `PITCH`, `PITCH/S`, with optional `>TARGET`.
fn parse_note_atom(s: &str) -> Result<(NoteSpec, &str), String> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return Err("empty note".into());
    }
    let (string, val, is_explicit_semi, mut rest) = if bytes.len() >= 3
        && (b'1'..=b'4').contains(&bytes[0])
        && bytes[1] == b'/'
    {
        let si = (bytes[0] - b'1') as usize;
        let (semi, r) = parse_float_prefix(&s[2..], false)
            .ok_or_else(|| format!("expected semitone after {}/", bytes[0] as char))?;
        let semi_f = semi as f32;
        if !(0.0..=MAX_SEMI).contains(&semi_f) {
            return Err(format!("semitone {semi_f} out of range 0..={MAX_SEMI}"));
        }
        (Some(si), semi_f, true, r)
    } else if let Some((midi, r0)) = parse_pitch_prefix(s) {
        let mut r = r0;
        let mut forced = None;
        if r.starts_with("/") {
            let rb = r.as_bytes();
            if rb.len() >= 2 && (b'1'..=b'4').contains(&rb[1]) {
                forced = Some((rb[1] - b'1') as usize);
                r = &r[2..];
            } else {
                return Err("string hint after / must be 1..4 (1=E5..4=G3)".into());
            }
        }
        (forced, midi, false, r)
    } else {
        return Err(format!("unrecognized violin note: {s}"));
    };

    // Optional portamento target `>TARGET`
    let mut glide_val = None;
    if let Some(after_gt) = rest.strip_prefix(">") {
        let ab = after_gt.as_bytes();
        if ab.len() >= 3 && (b'1'..=b'4').contains(&ab[0]) && ab[1] == b'/' {
            let g_si = (ab[0] - b'1') as usize;
            if let Some(si) = string {
                if g_si != si {
                    return Err("portamento glide must stay on the same string".into());
                }
            }
            let (semi, r2) = parse_float_prefix(&after_gt[2..], false)
                .ok_or_else(|| "expected semitone after glide string/".to_string())?;
            glide_val = Some((semi as f32, true));
            rest = r2;
        } else if let Some((g_midi, r2)) = parse_pitch_prefix(after_gt) {
            glide_val = Some((g_midi, false));
            rest = r2;
        } else if let Some((semi, r2)) = parse_float_prefix(after_gt, false) {
            glide_val = Some((semi as f32, true));
            rest = r2;
        } else {
            return Err(format!("bad portamento target after > in {s}"));
        }
    }

    Ok((NoteSpec { string, val, is_explicit_semi, glide_val }, rest))
}

fn parse_modifiers(mut s: &str) -> Result<Modifiers, String> {
    let mut m = Modifiers::default();
    while !s.is_empty() {
        let b = s.as_bytes()[0];
        match b {
            b':' => {
                let (v, r) = parse_float_prefix(&s[1..], false)
                    .ok_or_else(|| format!("expected beat duration after : in {s}"))?;
                if v < 0.0 {
                    return Err("duration must be non-negative".into());
                }
                m.dur = Some(v);
                s = r;
            }
            b'@' => {
                let (v, r) = parse_float_prefix(&s[1..], false)
                    .ok_or_else(|| format!("expected velocity after @ in {s}"))?;
                m.vel = Some((v as f32).clamp(0.0, 1.0));
                s = r;
                if let Some(t) = s.strip_prefix('>') {
                    let (v, r) = parse_float_prefix(t, false)
                        .ok_or_else(|| format!("expected where the hairpin goes after > in {t}"))?;
                    m.vel_to = Some((v as f32).clamp(0.0, 1.0));
                    s = r;
                }
            }
            b'~' => {
                let (v, r) = parse_float_prefix(&s[1..], true)
                    .ok_or_else(|| format!("expected shift after ~ in {s}"))?;
                m.shift = v;
                s = r;
            }
            b'd' => {
                m.dir = 1;
                s = &s[1..];
            }
            b'u' => {
                m.dir = -1;
                s = &s[1..];
            }
            b'L' => {
                m.slur = true;
                s = &s[1..];
            }
            b's' => {
                m.spiccato = true;
                s = &s[1..];
            }
            b'p' => {
                m.pizz = true;
                s = &s[1..];
            }
            b't' => {
                m.pos_override = Some(0.21);
                s = &s[1..];
            }
            b'P' => {
                m.pos_override = Some(0.055);
                s = &s[1..];
            }
            b'%' => {
                let (rate, r) = parse_float_prefix(&s[1..], false).unwrap_or((9.5, &s[1..]));
                if !(2.0..=16.0).contains(&rate) {
                    return Err(format!("tremolo %{rate}: 2 to 16 strokes per second"));
                }
                m.trem = Some(rate as f32);
                s = r;
            }
            b'*' => {
                if let Some((n, r)) = parse_float_prefix(&s[1..], false) {
                    let ni = n.round() as usize;
                    if !(2..=8).contains(&ni) {
                        return Err(format!("harmonic partial *{ni} must be 2..8"));
                    }
                    m.harmonic = Some(ni);
                    s = r;
                } else {
                    m.harmonic = Some(2);
                    s = &s[1..];
                }
            }
            b'V' => {
                let (delay, r) = parse_float_prefix(&s[1..], false)
                    .ok_or_else(|| format!("expected vibrato delay in seconds after V in {s}"))?;
                if !(0.0..=10.0).contains(&delay) || m.vib_delay.is_some() {
                    return Err("write one vibrato delay V0 to V10 (seconds)".into());
                }
                m.vib_delay = Some(delay as f32);
                s = r;
            }
            b'v' => {
                if let Some((depth, r)) = parse_float_prefix(&s[1..], false) {
                    m.vib = Some((depth as f32).clamp(0.0, 1.5));
                    s = r;
                } else {
                    m.vib = Some(0.24);
                    s = &s[1..];
                }
            }
            _ => {
                return Err(format!("unknown violin modifier starting at {s}"));
            }
        }
    }
    Ok(m)
}

/// Stateful score parser for one violin track.
pub struct ViolinScore {
    tuning: [f32; VIOLIN_STRINGS],
    hand_pos: f32,
    /// The lift at the end of the last bowed note: its place in `events`, the note's start, its own beat.
    pending_lift: Option<(usize, f64, f64)>,
    events: Vec<(f64, u8, VlnEvent)>,
    /// Players on a section track (1: a soloist of the section's model).
    players: Option<usize>,
}

impl ViolinScore {
    pub fn new(tuning: [f32; VIOLIN_STRINGS]) -> Self {
        ViolinScore {
            tuning,
            hand_pos: 2.0,
            pending_lift: None,
            events: Vec::new(),
            players: None,
        }
    }

    /// A track played by strings/section.rs.
    pub fn section(tuning: [f32; VIOLIN_STRINGS], players: usize) -> Self {
        ViolinScore { players: Some(players), ..Self::new(tuning) }
    }

    /// Whether one hand looks for its strings from note to note. (In a section
    /// each note finds its own.)
    pub fn fingers(&self) -> bool {
        self.players.map_or(true, |n| n == 1)
    }

    /// How it stands before a token, for `heard_since`.
    pub fn mark(&self) -> usize {
        self.events.len()
    }

    /// What was played since: how hard, and the pitches it began with as MIDI
    /// notes, low to high. None for a rest, a damp or a harmonic.
    pub fn heard_since(&self, from: usize) -> Option<(f32, Vec<f64>)> {
        let (mut first, mut pitches) = (None, Vec::new());
        for (_, order, e) in &self.events[from..] {
            match e {
                VlnEvent::Desks { notes, vel, harmonic: None, .. } => {
                    first = Some(*vel);
                    pitches.extend(notes.iter().map(|n| n.midi as f64));
                }
                VlnEvent::Finger { s, stop, harmonic: None, .. } if *order == O_FINGER => {
                    pitches.push((self.tuning[*s as usize] + stop.unwrap_or(0.0)) as f64);
                }
                VlnEvent::Bow { vel, .. } | VlnEvent::Pizz { vel, .. } => first = Some(*vel),
                _ => {}
            }
        }
        pitches.sort_by(f64::total_cmp);
        first.filter(|_| !pitches.is_empty()).map(|vel| (vel, pitches))
    }

    /// The notes of one token as a section takes them.
    fn desk_notes(&self, specs: &[NoteSpec]) -> Result<Vec<DeskNote>, String> {
        let low = self.tuning.iter().cloned().fold(f32::INFINITY, f32::min);
        let high = self.tuning.iter().cloned().fold(0.0, f32::max) + MAX_SEMI;
        let mut v = Vec::with_capacity(specs.len());
        for n in specs {
            let open = n.string.map_or(0.0, |s| self.tuning[s]);
            let at = |x: f32, semi: bool| if semi { open + x } else { x };
            let note = DeskNote {
                midi: at(n.val, n.is_explicit_semi),
                to: n.glide_val.map(|(g, semi)| at(g, semi)),
                string: n.string.map(|s| s as u8),
            };
            let floor = if n.string.is_some() { open } else { low } - 0.6;
            for x in [Some(note.midi), note.to].into_iter().flatten() {
                if x < floor || x > high {
                    return Err("note out of the instrument's range".into());
                }
            }
            v.push(note);
        }
        v.sort_by(|a, b| a.midi.total_cmp(&b.midi));
        Ok(v)
    }

    /// What begins at `beat` takes the bow over from the note it begins in, or right
    /// after: the lift at that note's end is off. (Left in behind a note that begins a
    /// little early, it would take the bow off that one.) A line may also jump back in
    /// time, and then the note written before keeps its lift. Scores with four decimals
    /// miss each other by 0.0001 beats.
    fn cancel_lift(&mut self, beat: f64) {
        if let Some((idx, start, lift)) = self.pending_lift.take() {
            if start <= beat && beat <= lift + 2e-4 {
                self.events[idx].2 = VlnEvent::Nop;
            }
        }
    }

    /// Choose the best distinct string assignment for 1..=4 notes near `self.hand_pos`.
    fn assign_strings(&self, specs: &[NoteSpec]) -> Result<Vec<(usize, f32, Option<f32>)>, String> {
        if specs.is_empty() || specs.len() > VIOLIN_STRINGS {
            return Err(format!("violin chord must have 1..={VIOLIN_STRINGS} notes"));
        }
        // Gather candidates per note: (string_idx, stop_semi, glide_stop_semi)
        let mut cands: Vec<Vec<(usize, f32, Option<f32>)>> = Vec::with_capacity(specs.len());
        for ns in specs {
            let mut list = Vec::new();
            let range: Vec<usize> = match ns.string {
                Some(s) => vec![s],
                None => (0..VIOLIN_STRINGS).collect(),
            };
            for s in range {
                let semi = if ns.is_explicit_semi {
                    ns.val
                } else {
                    ns.val - self.tuning[s]
                };
                if semi < -0.05 || semi > MAX_SEMI {
                    continue;
                }
                let semi = semi.max(0.0);
                let g_semi = match ns.glide_val {
                    Some((gv, true)) => {
                        if gv < -0.05 || gv > MAX_SEMI {
                            continue;
                        }
                        Some(gv.max(0.0))
                    }
                    Some((gv, false)) => {
                        let gs = gv - self.tuning[s];
                        if gs < -0.05 || gs > MAX_SEMI {
                            continue;
                        }
                        Some(gs.max(0.0))
                    }
                    None => None,
                };
                list.push((s, semi, g_semi));
            }
            if list.is_empty() {
                return Err("note out of violin string range".into());
            }
            cands.push(list);
        }

        // Exhaustive search (at most 4^4 = 256 combos) minimizing shift + non-adjacent bow penalty
        let mut best: Option<(f32, Vec<(usize, f32, Option<f32>)>)> = None;
        let mut cur: Vec<(usize, f32, Option<f32>)> = Vec::with_capacity(specs.len());
        let mut used = [false; VIOLIN_STRINGS];

        fn dfs(
            i: usize,
            cands: &[Vec<(usize, f32, Option<f32>)>],
            used: &mut [bool; VIOLIN_STRINGS],
            cur: &mut Vec<(usize, f32, Option<f32>)>,
            hand_pos: f32,
            best: &mut Option<(f32, Vec<(usize, f32, Option<f32>)>)>,
        ) {
            if i == cands.len() {
                let mut cost = 0.0f32;
                let mut stopped_min = f32::INFINITY;
                let mut stopped_max = f32::NEG_INFINITY;
                let mut s_min = VIOLIN_STRINGS;
                let mut s_max = 0usize;
                for &(s, semi, _) in cur.iter() {
                    s_min = s_min.min(s);
                    s_max = s_max.max(s);
                    if semi < 1e-3 {
                        // Open string: slight preference when hand is low, small penalty if high
                        cost += 0.25 + 0.05 * hand_pos;
                    } else {
                        cost += (semi - hand_pos).abs() * 0.8 + semi * 0.22;
                        stopped_min = stopped_min.min(semi);
                        stopped_max = stopped_max.max(semi);
                    }
                }
                if stopped_max > stopped_min {
                    let span = stopped_max - stopped_min;
                    if span > 5.0 {
                        cost += (span - 5.0) * 6.0;
                    }
                }
                // Prefer adjacent strings for bowable double-stops
                if cur.len() >= 2 {
                    let gap = (s_max - s_min + 1) as i32 - cur.len() as i32;
                    cost += (gap as f32) * 18.0;
                }
                if best.as_ref().map_or(true, |b| cost < b.0) {
                    *best = Some((cost, cur.clone()));
                }
                return;
            }
            for &cand in &cands[i] {
                if used[cand.0] {
                    continue;
                }
                used[cand.0] = true;
                cur.push(cand);
                dfs(i + 1, cands, used, cur, hand_pos, best);
                cur.pop();
                used[cand.0] = false;
            }
        }

        dfs(0, &cands, &mut used, &mut cur, self.hand_pos, &mut best);
        best.map(|(_, v)| v)
            .ok_or_else(|| "cannot finger chord on distinct violin strings".into())
    }

    /// Parse one token at `beat` and return how many beats to advance.
    pub fn token(&mut self, token: &str, beat: f64, ctx: Ctx) -> Result<f64, String> {
        // Rest: R / R:beats / . / .:beats
        if let Some(rest_tail) = token.strip_prefix("R").or_else(|| token.strip_prefix(".")) {
            let m = parse_modifiers(rest_tail)?;
            if m.vib_delay.is_some() {
                return Err("vibrato delay V needs a bowed note".into());
            }
            let dur = m.dur.unwrap_or(ctx.len);
            if dur <= EPS {
                return Ok(0.0);
            }
            let at = (beat + m.shift).max(0.0);
            self.cancel_lift(at);
            self.events.push((at, O_LIFT, VlnEvent::BowLift));
            return Ok(dur);
        }

        // Damp + rest: X / X:beats
        if let Some(damp_tail) = token.strip_prefix("X") {
            let m = parse_modifiers(damp_tail)?;
            if m.vib_delay.is_some() {
                return Err("vibrato delay V needs a bowed note".into());
            }
            let dur = m.dur.unwrap_or(ctx.len);
            let at = (beat + m.shift).max(0.0);
            self.cancel_lift(at);
            self.events.push((at, O_DAMP, VlnEvent::Damp { s: 255 }));
            return Ok(dur.max(0.0));
        }

        // Parse chord `[n1 n2 ...]` or single note
        let (specs, tail) = if let Some(inner_start) = token.strip_prefix("[") {
            let end = inner_start
                .find("]")
                .ok_or_else(|| "unclosed [ in violin chord".to_string())?;
            let inside = &inner_start[..end];
            let after = &inner_start[end + 1..];
            let mut specs = Vec::new();
            for part in inside.split_whitespace() {
                let (ns, rem) = parse_note_atom(part)?;
                if !rem.is_empty() {
                    return Err(format!("unexpected trailing {rem} inside chord note {part}"));
                }
                specs.push(ns);
            }
            (specs, after)
        } else {
            let (ns, after) = parse_note_atom(token)?;
            (vec![ns], after)
        };

        let m = parse_modifiers(tail)?;
        if m.vib_delay.is_some() && (m.pizz || self.players.is_none()) {
            return Err("vibrato delay V needs a bowed note on the section model (not violin=)".into());
        }
        let dur = m.dur.unwrap_or(ctx.len);
        if dur <= EPS {
            return Ok(0.0);
        }
        let vel = m.vel.unwrap_or(ctx.vel).clamp(0.05, 1.0);
        let ph = beat.rem_euclid(0.5);
        let lean = if ctx.swing != 0.5 && (ph - 0.25).abs() < 1e-6 {
            (ctx.swing - 0.5) * 0.5
        } else {
            0.0
        };
        let at = (beat + m.shift + lean).max(0.0);
        let end = at + dur;

        if m.trem.is_some() && self.players.is_none() {
            return Err("tremolo (%) needs a section or a soloist: players=N".into());
        }
        let divisi = match self.players {
            Some(n) if n > 1 => {
                let v = self.desk_notes(&specs)?;
                if v.len() > n {
                    return Err(format!("{} notes for {n} players", v.len()));
                }
                Some(v)
            }
            _ => None,
        };
        let assigned = if divisi.is_some() { Vec::new() } else { self.assign_strings(&specs)? };
        // Update hand position from stopped notes
        let mut stopped_sum = 0.0f32;
        let mut stopped_n = 0.0f32;
        for &(_, semi, g_semi) in &assigned {
            let eff = g_semi.unwrap_or(semi);
            if eff > 1e-3 {
                stopped_sum += eff;
                stopped_n += 1.0;
            }
        }
        if stopped_n > 0.0 {
            self.hand_pos = (stopped_sum / stopped_n).clamp(1.0, 19.0);
        }

        if let Some(n) = self.players {
            let notes = divisi.unwrap_or_else(|| {
                assert_eq!(n, 1);
                assigned
                    .iter()
                    .map(|&(s, semi, to)| DeskNote {
                        midi: self.tuning[s] + semi,
                        to: to.map(|t| self.tuning[s] + t),
                        string: Some(s as u8),
                    })
                    .collect()
            });
            self.cancel_lift(at);
            self.events.push((
                at,
                O_BOW,
                VlnEvent::Desks {
                    notes,
                    secs: end,
                    vel,
                    vel_to: m.vel_to,
                    dir: m.dir,
                    slur: m.slur,
                    spiccato: m.spiccato,
                    pizz: m.pizz,
                    pos: m.pos_override,
                    vib: m.vib,
                    vib_delay: m.vib_delay,
                    harmonic: m.harmonic,
                    trem: m.trem,
                },
            ));
            if !m.pizz && !m.spiccato {
                let idx = self.events.len();
                self.events.push((end, O_LIFT, VlnEvent::BowLift));
                self.pending_lift = Some((idx, at, end));
            }
            return Ok(dur);
        }

        if m.pizz {
            // (a pluck doesn't take the bow over: that leaves when its own note ends)
            for &(s, semi, _) in &assigned {
                self.events.push((
                    at,
                    O_FINGER,
                    VlnEvent::Finger {
                        s: s as u8,
                        stop: if semi > 1e-3 { Some(semi) } else { None },
                        glide_secs: 0.0,
                        harmonic: m.harmonic,
                    },
                ));
                self.events.push((
                    at,
                    O_BOW,
                    VlnEvent::Pizz {
                        s: s as u8,
                        vel,
                        harmonic: m.harmonic,
                    },
                ));
            }
            return Ok(dur);
        }

        self.cancel_lift(at);
        let mut strings = [false; VIOLIN_STRINGS];
        for &(s, semi, g_semi) in &assigned {
            strings[s] = true;
            self.events.push((
                at,
                O_FINGER,
                VlnEvent::Finger {
                    s: s as u8,
                    stop: if semi > 1e-3 { Some(semi) } else { None },
                    glide_secs: 0.0,
                    harmonic: m.harmonic,
                },
            ));
            if let Some(target_semi) = g_semi {
                self.events.push((
                    at,
                    O_GLIDE,
                    VlnEvent::Finger {
                        s: s as u8,
                        stop: if target_semi > 1e-3 { Some(target_semi) } else { None },
                        // Stored as end beat here; song.rs converts span_mut() to seconds
                        glide_secs: end,
                        harmonic: m.harmonic,
                    },
                ));
            }
        }

        self.events.push((
            at,
            O_BOW,
            VlnEvent::Bow {
                strings,
                vel,
                dir: m.dir,
                slur: m.slur,
                spiccato: m.spiccato,
                pos_override: m.pos_override,
                vib: m.vib,
            },
        ));

        if let Some(to) = m.vel_to {
            self.events.push((at, O_GLIDE, VlnEvent::Swell { from: vel, to, secs: end }));
        }

        if !m.spiccato {
            let idx = self.events.len();
            self.events.push((end, O_LIFT, VlnEvent::BowLift));
            self.pending_lift = Some((idx, at, end));
        }

        Ok(dur)
    }

    /// Emit all non-cancelled events.
    pub fn finish(self) -> Vec<(f64, u8, VlnEvent)> {
        self.events
            .into_iter()
            .filter(|(_, _, e)| !matches!(e, VlnEvent::Nop))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The beats at which these tokens lift the bow, on a coupled violin (0) or with so many players.
    fn lifts(tokens: &[&str], players: usize) -> Vec<f64> {
        let mut score = if players == 0 { ViolinScore::new(STANDARD_TUNING) } else { ViolinScore::section(STANDARD_TUNING, players) };
        let mut beat = 0.0;
        for t in tokens {
            beat += score.token(t, beat, Ctx { vel: 0.75, len: 1.0, swing: 0.5 }).unwrap();
        }
        score.finish().iter().filter(|e| matches!(e.2, VlnEvent::BowLift)).map(|e| e.0).collect()
    }

    #[test]
    fn vibrato_delay_is_in_seconds_and_scoped_to_one_bowed_token() {
        let ctx = Ctx { vel: 0.75, len: 1.0, swing: 0.5 };
        let mut sc = ViolinScore::section(STANDARD_TUNING, 1);
        for (i, tok) in ["A4:1dv0.19V0@.4>.8", "[A4 E5]:1LV.085", "D4v.1"].iter().enumerate() {
            sc.token(tok, i as f64, ctx).unwrap();
        }
        let delays: Vec<_> = sc.finish().into_iter().filter_map(|(_, _, e)| match e {
            VlnEvent::Desks { vib_delay, .. } => Some(vib_delay),
            _ => None,
        }).collect();
        assert_eq!(delays, [Some(0.0), Some(0.085), None]);
        for bad in ["A4V", "A4V-1", "A4V11", "A4V0V1", "R:1V0", "XV0", "A4pV0"] {
            assert!(ViolinScore::section(STANDARD_TUNING, 1).token(bad, 0.0, ctx).is_err(), "{bad}");
        }
        assert!(ViolinScore::new(STANDARD_TUNING).token("D4V0", 0.0, ctx).is_err());
    }

    #[test]
    fn a_note_that_begins_early_keeps_the_bow_and_a_real_lift_stays() {
        let cases: &[(&[&str], &[f64])] = &[
            // one lift, where the last note ends
            (&["A4:1", "B4:1"], &[2.0]),
            (&["A4:1", "B4:1~-0.0001"], &[1.9999]),
            (&["A4:1", "B4:1~0.0001"], &[2.0001]),
            (&["A4:1", "B4:1~-0.02"], &[1.98]),
            (&["A4:1", "B4:1L~-0.02"], &[1.98]),
            (&["A4:1", "B4:0.5~-0.6", "D5:1"], &[0.9, 2.5]),
            // a rest and a gap lift it
            (&["A4:1", "R:1", "B4:1"], &[1.0, 3.0]),
            (&["A4:1", "R:1~-0.02", "B4:1"], &[0.98, 3.0]),
            (&["A4:1", "B4:1~0.02"], &[1.0, 2.02]),
            (&["A4:1", "X:1", "B4:1"], &[3.0]),
        ];
        for players in [0, 1, 8] {
            for &(tokens, want) in cases {
                let got = lifts(tokens, players);
                assert!(
                    got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
                    "{tokens:?}, players {players}: lifts at {got:?}, not {want:?}"
                );
            }
        }
        // a line that jumps back (`>8 C5:4`, below it `>0 A4:4`): each note has its own lift
        for players in [0, 1, 8] {
            let mut score = if players == 0 { ViolinScore::new(STANDARD_TUNING) } else { ViolinScore::section(STANDARD_TUNING, players) };
            for (t, beat) in [("C5:4", 8.0), ("A4:4", 0.0)] {
                score.token(t, beat, Ctx { vel: 0.75, len: 1.0, swing: 0.5 }).unwrap();
            }
            let up: Vec<f64> = score.finish().iter().filter(|e| matches!(e.2, VlnEvent::BowLift)).map(|e| e.0).collect();
            assert_eq!(up, [12.0, 4.0], "players {players}");
        }
        // on a coupled violin a pluck leaves the bow to its own note, during it and after it
        assert_eq!(lifts(&["G3:2", "E5:1p~-1"], 0), [2.0]);
        assert_eq!(lifts(&["G3:2", "E5:1p"], 0), [2.0]);
    }

    #[test]
    fn violin_score_parses_slurs_gliss_doublestops_and_pizz() {
        let mut sc = ViolinScore::new(STANDARD_TUNING);
        let ctx = Ctx { vel: 0.75, len: 1.0, swing: 0.5 };
        let mut b = 0.0;
        for tok in [
            "G#4:1d",
            "A4:1Lv0.28",
            "A4>C5:1.5Lv0.32",
            "[D4 B4]:2t",
            "3/0:0.5s",
            "G3:1p",
            "R:1",
        ] {
            b += sc.token(tok, b, ctx).expect(tok);
        }
        assert!((b - 8.0).abs() < 1e-6);
        let evs = sc.finish();
        // Verify consecutive bowed notes cancelled intermediate BowLift, slur kept, glide end-beat set
        assert!(evs.iter().any(|(_, _, e)| matches!(e, VlnEvent::Bow { slur: true, vib: Some(v), .. } if (*v - 0.28).abs() < 1e-3)));
        assert!(evs.iter().any(|(_, _, e)| matches!(e, VlnEvent::Finger { glide_secs, .. } if (*glide_secs - 3.5).abs() < 1e-3)));
        assert!(evs.iter().any(|(_, _, e)| matches!(e, VlnEvent::Bow { strings, pos_override: Some(p), .. } if strings.iter().filter(|&&x| x).count() == 2 && *p > 0.2)));
        assert!(evs.iter().any(|(_, _, e)| matches!(e, VlnEvent::Pizz { s: 3, .. })));
    }

    #[test]
    fn violin_tuning_parser_works() {
        assert_eq!(parse_tuning("standard").unwrap(), STANDARD_TUNING);
        assert_eq!(parse_tuning("G3,D4,A4,E5").unwrap(), STANDARD_TUNING);
        let cross = parse_tuning("cross").unwrap();
        assert_eq!(cross, [76.0, 69.0, 64.0, 57.0]);
    }
}
