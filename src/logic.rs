// A song as a folder that Logic Pro can be built from:
//
//   patina --play x.song --export-logic DIR [--range ..m65]
//
//   song.mid                   tempos, meters, sections, and the notes of the tracks
//                              the Audio Unit plays (midi_write.rs)
//   song.json                  the tracks, their faders and the lanes that turn knobs
//   sounds/SONG TRACK.aupreset what Patina's Audio Unit would save as a preset
//   audio/TRACK.wav            a track that no plug-in plays yet
//
// A track with a `patch=` is a voice of the synth, and the Audio Unit plays
// it. A track owns its voice and its strip and nothing else: what a patch
// says about the reverb, the chorus or the tape is not heard in a song, so
// its preset has them out, and the song's own stand in `room`, as the plug-in's
// knobs in the plug-in's words. Nothing in Logic plays them yet.
//
// Places are ticks from the first bar, 960 to a beat (a quarter note). A lane
// begins at `start`, which is where the preset has that knob. Its values are
// written as the plug-in shows them, in one `unit` from end to end: 50 and "%",
// 1900 and "Hz" (never kHz), and no unit where it shows a bare number. Its
// points are joined by straight lines, a jump is two points one tick apart, and
// the last value stays. With `"on": "strip"` it moves the track's fader
// (`volume`, dB) or its `pan` (-64 to 63) and no knob.
//
// What Patina does and Logic will not do by itself is in `leftOut`, in words.

use crate::host_params::{self, Display, ParamDef};
use crate::midi_write::{self, Ticks};
use crate::song::{Curve, EventKind, Param, Song, PARAM_DEFS};
use crate::voice_manager::{bus_for_channel, ParamValues, VoiceManager, MIX_CHANNEL};
use std::fmt::Write;

/// The most points one lane has, and how far it may be from the song's in
/// between, as a share of the knob's way.
const POINTS: usize = 48;
const NEAR: f32 = 0.01;

/// A circuit under every track: the song has one, and no track owns it.
fn is_room(p: Param) -> bool {
    let name = p.name();
    let parts = ["reverb_", "echo", "spring", "chorus_", "tape_", "comp_", "limit", "clip"];
    matches!(name, "volume" | "output" | "width" | "fuzz" | "noise")
        || (!p.is_strip() && parts.iter().any(|part| name.starts_with(part)))
}

fn is_voice(p: Param) -> bool {
    p.apply_to_params(&mut ParamValues::neutral(), p.range().0)
}

/// Where a value stands on its knob, 0..1.
fn way(p: Param, value: f32) -> f32 {
    let (lo, hi, curve) = p.knob_range();
    match curve {
        Curve::Log if lo > 0.0 => (value.max(lo) / lo).ln() / (hi / lo).ln(),
        _ => (value - lo) / (hi - lo),
    }
}

type Point = (i64, f32);

/// Where a control starts, and how it moves after that: every value the song
/// sends, with the last one held up to a jump.
struct Moves {
    param: Param,
    start: f32,
    points: Vec<Point>,
}

impl Moves {
    fn moves(&self) -> bool {
        self.points.iter().any(|(_, v)| *v != self.start)
    }

    fn to(&mut self, tick: i64, value: f32) {
        // Lanes come 32 or more times a beat: a longer gap is a rest
        const REST: i64 = 40;
        let (last, held) = *self.points.last().unwrap();
        if tick <= last {
            self.points.last_mut().unwrap().1 = value;
        } else {
            if tick - last > REST && value != held {
                self.points.push((tick - 1, held));
            }
            self.points.push((tick, value));
        }
    }

    /// As few points as keep the lines between them NEAR, and how far off
    /// they are at the worst.
    fn thin(&self, way: impl Fn(f32) -> f32) -> (Vec<Point>, f32) {
        let all = &self.points;
        let mut keep = vec![0, all.len() - 1];
        keep.dedup();
        loop {
            let mut worst = (0.0, 0);
            for ends in keep.windows(2) {
                let ((t0, v0), (t1, v1)) = (all[ends[0]], all[ends[1]]);
                for (i, (t, v)) in all.iter().enumerate().take(ends[1]).skip(ends[0] + 1) {
                    let line = v0 + (v1 - v0) * (t - t0) as f32 / (t1 - t0) as f32;
                    let off = (way(*v) - way(line)).abs();
                    if off > worst.0 {
                        worst = (off, i);
                    }
                }
            }
            if worst.0 <= NEAR || keep.len() >= POINTS {
                return (keep.into_iter().map(|i| all[i]).collect(), worst.0);
            }
            keep.push(worst.1);
            keep.sort_unstable();
        }
    }
}

/// Every control that `channel` is sent before tick `end`, in order of
/// appearance.
fn moves_of(song: &Song, ticks: &Ticks, channel: u16, end: i64) -> Vec<Moves> {
    let mut all: Vec<Moves> = Vec::new();
    for e in &song.events {
        let EventKind::Param { param, value, channel: c } = e.kind else {
            continue;
        };
        let tick = ticks.at(e.time) as i64;
        if c != channel || tick >= end {
            continue;
        }
        let at = all.iter().position(|m| m.param == param).unwrap_or_else(|| {
            // (untouched until now; what it stood at, its caller knows)
            all.push(Moves { param, start: if tick <= 0 { value } else { f32::NAN }, points: Vec::new() });
            all.len() - 1
        });
        let control = &mut all[at];
        if tick <= 0 {
            control.start = value;
            control.points = vec![(0, value)];
        } else if control.points.is_empty() {
            control.points = vec![(tick, value)];
        } else {
            control.to(tick, value);
        }
    }
    all
}

/// Give a control that the song first touches in its middle the value it had
/// before.
fn from_the_start(mut m: Moves, before: f32) -> Moves {
    if m.start.is_nan() {
        let later = std::mem::replace(&mut m.points, vec![(0, before)]);
        m.start = before;
        later.into_iter().for_each(|(tick, value)| m.to(tick, value));
    }
    m
}

struct Lane {
    /// The track's fader or pan, and no knob of the plug-in.
    strip: bool,
    knob: String,
    id: &'static str,
    /// Empty for a bare number.
    unit: &'static str,
    start: f32,
    points: Vec<Point>,
}

impl Lane {
    /// `m` in few points, and how far off they are at the worst.
    fn new(strip: bool, knob: &str, id: &'static str, unit: Unit, m: &Moves, way: impl Fn(f32) -> f32) -> (Self, f32) {
        let (mut points, off) = m.thin(way);
        points.iter_mut().for_each(|(_, v)| *v = unit.of(*v));
        (Self { strip, knob: knob.to_string(), id, unit: unit.name, start: unit.of(m.start), points }, off)
    }

    fn json(&self) -> String {
        format!(
            "\n        {{ {}\"knob\": {}, \"id\": {}, {}\"start\": {}, \"points\": {} }}",
            if self.strip { "\"on\": \"strip\", " } else { "" },
            text(&self.knob),
            text(self.id),
            if self.unit.is_empty() { String::new() } else { format!("\"unit\": {}, ", text(self.unit)) },
            self.start,
            list(self.points.iter().map(|(tick, value)| format!("[{tick}, {value}]")))
        )
    }
}

/// One of the song's tracks, for the Audio Unit.
struct Voice {
    /// The plug-in's knobs, in the table's order.
    knobs: Vec<f32>,
    gain_db: f32,
    pan: i32,
    lanes: Vec<Lane>,
    left_out: Vec<String>,
}

fn db(gain: f32) -> f32 {
    20.0 * gain.max(1e-5).log10()
}

/// Logic's pan knob, -64 to 63.
fn pan_knob(pan: f32) -> f32 {
    (pan * 64.0).clamp(-64.0, 63.0)
}

/// Every knob by the name that a host shows, and its value in the plug-in's own words.
fn in_words(defs: &[ParamDef], knobs: &[f32]) -> String {
    defs.iter().zip(knobs).map(|(def, v)| word(def, *v)).collect::<Vec<_>>().join(", ")
}

fn word(def: &ParamDef, value: f32) -> String {
    format!("{}: {}", text(shown(def)), text(&def.text(value)))
}

fn shown(def: &ParamDef) -> &'static str {
    match def {
        ParamDef::Float(f) => f.name,
        ParamDef::Choice(c) => c.name,
    }
}

/// What a lane counts a knob in: a hundredth of the engine's 1 is a percent.
#[derive(Clone, Copy)]
struct Unit {
    name: &'static str,
    in_one: f32,
}

impl Unit {
    const fn named(name: &'static str) -> Self {
        Self { name, in_one: 1.0 }
    }

    fn of(self, value: f32) -> f32 {
        if self.in_one == 1.0 {
            return value;
        }
        // (0.07 is 7%, and no 7.0000005)
        (value * self.in_one * 1e3).round() / 1e3
    }
}

/// The unit that `Display::text` writes, the same one for a small value and a
/// large one.
fn unit(display: Display) -> Unit {
    match display {
        Display::Percent => Unit { name: "%", in_one: 100.0 },
        Display::Hertz => Unit::named("Hz"),
        Display::Seconds => Unit::named("s"),
        Display::Plain(unit) => Unit::named(unit.trim()),
        Display::Fraction => Unit::named(""),
    }
}

/// `wheel`: the MIDI file turns the pitch wheel for this track's pitch lane.
fn voice(song: &Song, defs: &[ParamDef], ticks: &Ticks, channel: u16, wheel: bool, end: i64) -> Result<Voice, String> {
    // The sound at the first bar
    let mut values = match channel {
        0 => VoiceManager::new(48000.0, 1).params,
        _ => song.channels[channel as usize - 1],
    };
    let mut controls = Vec::new();
    for m in moves_of(song, ticks, channel, end) {
        // (channel 0 is the panel, which has the room's knobs too)
        if channel == 0 && is_room(m.param) {
            continue;
        }
        let strip = match m.param {
            Param::TrackGain => 1.0,
            _ => 0.0,
        };
        let before = if is_voice(m.param) { m.param.read(&values).unwrap_or(strip) } else { strip };
        let m = from_the_start(m, before);
        m.param.apply_to_params(&mut values, m.start);
        controls.push(m);
    }
    let knobs = defs.iter().map(|def| {
        let p = def.param();
        let value = is_voice(p).then(|| p.read(&values)).flatten();
        value.map_or(def.default_value(), |v| p.switch_index(v))
    });
    let knobs: Vec<f32> = knobs.collect();

    let (mut gain_db, mut pan) = (0.0, 0);
    let mut lanes = Vec::new();
    let mut left_out = Vec::new();
    for m in &controls {
        let p = m.param;
        let row = defs.iter().position(|d| d.param() == p && is_voice(p));
        let lane = match (p, row) {
            (Param::TrackGain, _) => {
                gain_db = db(m.start);
                let points = m.points.iter().map(|(t, v)| (*t, db(*v))).collect();
                let faded = Moves { param: p, start: gain_db, points };
                // (60 dB are a fader's way)
                faded.moves().then(|| Lane::new(true, "volume", "gain", Unit::named("dB"), &faded, |v| v / 60.0))
            }
            (Param::TrackPan, _) => {
                pan = pan_knob(m.start).round() as i32;
                let points = m.points.iter().map(|(t, v)| (*t, pan_knob(*v))).collect();
                let panned = Moves { param: p, start: pan_knob(m.start), points };
                panned.moves().then(|| Lane::new(true, "pan", "pan", Unit::named(""), &panned, |v| v / 128.0))
            }
            (Param::PitchShift, _) => None,
            (_, Some(row)) => {
                let (def, name) = (&defs[row], p.name());
                if m.moves() && knobs[row] != m.start {
                    return Err(format!("{name} starts at {} and its preset has {}: this is a bug", m.start, knobs[row]));
                }
                match def {
                    ParamDef::Float(f) if m.moves() => Some(Lane::new(false, f.name, f.id, unit(f.display), m, |v| way(p, v))),
                    // (its positions are words, and a lane has numbers)
                    ParamDef::Choice(c) if m.moves() => {
                        left_out.push(format!("{} moves: it is a switch, and stands where the song starts", c.id));
                        None
                    }
                    _ => None,
                }
            }
            (_, None) => {
                if m.moves() {
                    left_out.push(format!("{} moves", p.name()));
                } else if m.start != 0.0 && !is_voice(p) {
                    let level = matches!(p, Param::EqLow | Param::EqMid | Param::EqHigh | Param::TrackComp);
                    left_out.push(format!("{} {}{}", p.name(), m.start, if level { " dB" } else { "" }));
                }
                None
            }
        };
        if let Some((lane, off)) = lane {
            if off > NEAR {
                let off = off * 100.0;
                left_out.push(format!("{} moves too much for {POINTS} points: up to {off:.0}% off", lane.id));
            }
            lanes.push(lane);
        }
    }
    if values.pitch_shift != 0.0 && !wheel {
        left_out.push(format!("pitch_shift {}: the plug-in has no knob for it", values.pitch_shift));
    }
    for (def, value) in defs.iter().zip(&knobs) {
        if let ParamDef::Float(f) = def {
            if !(f.min..=f.max).contains(value) {
                left_out.push(format!("{} {value}: the knob goes from {} to {}", f.id, f.min, f.max));
            }
        }
    }
    // The voice's settings that the plug-in has no knob for (the curve of a
    // note's bend is in the MIDI file)
    let plain = ParamValues::neutral();
    for def in PARAM_DEFS.iter().filter(|d| d.param != Param::BendCurve && is_voice(d.param)) {
        let (value, usual) = (def.param.read(&values), def.param.read(&plain));
        if value != usual && defs.iter().all(|d| d.param() != def.param) {
            left_out.push(format!("{} {}", def.name, value.unwrap_or(0.0)));
        }
    }
    let called = |c: u16| song.tracks.iter().find(|t| t.1 == c).map_or("a track that is not in this folder", |t| t.0.as_str());
    let mix = &song.mix;
    for (_, key) in mix.duck_keys.iter().filter(|(c, _)| *c == channel) {
        left_out.push(format!("ducks under {}", called(key.channel)));
    }
    for route in mix.routes.iter().filter(|r| r.dst == channel) {
        left_out.push(format!("is modulated by {}", called(route.src)));
    }
    for (bus, _) in mix.buses.iter().filter(|(_, members)| members.contains(&channel)) {
        left_out.push(format!("goes through the bus {}", called(*bus)));
    }
    if mix.shapers.iter().any(|(c, _)| *c == channel) {
        left_out.push("its volume shaper (shape=)".into());
    }
    if mix.bodies.iter().any(|(c, ..)| *c == channel) {
        left_out.push("its body (body=)".into());
    }
    Ok(Voice { knobs, gain_db, pan, lanes, left_out })
}

/// Whether anything is struck on `channel` before tick `end`.
fn plays(song: &Song, ticks: &Ticks, channel: u16, end: i64) -> bool {
    song.events.iter().any(|e| {
        let on = match e.kind {
            EventKind::NoteOn { channel: c, .. }
            | EventKind::SliceOn { channel: c, .. }
            | EventKind::Guitar { channel: c, .. }
            | EventKind::Violin { channel: c, .. } => c == channel,
            EventKind::VoxLead { .. } => channel == crate::vox::VOX_CHANNEL,
            _ => false,
        };
        on && (ticks.at(e.time) as i64) < end
    })
}

/// Why a track goes as audio.
fn why(channel: u16) -> &'static str {
    if crate::sampler::slot_for_channel(channel).is_some() {
        "it plays a recording"
    } else if crate::drums::kit_for_channel(channel).is_some() {
        "a drum machine of its own"
    } else if channel == crate::vox::VOX_CHANNEL {
        "the voice box"
    } else {
        "an instrument without a plug-in"
    }
}

/// The Audio Unit that plays the voices: its subtype and its name. With
/// PATINA_TEST set it is the test build's, as in build.rs.
fn plug_in() -> (&'static str, &'static str) {
    match std::env::var("PATINA_TEST").is_ok_and(|v| !v.is_empty()) {
        true => ("Ptst", "Patina Test"),
        false => ("Ptna", "Patina"),
    }
}

// --- JSON ---------------------------------------------------------------------

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out + "\""
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// A track's name as a file's.
fn file(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '-' }).collect()
}

/// What `song.json` says, and what stands beside it.
struct Folder {
    json: String,
    midi: Vec<u8>,
    bars: u32,
    presets: Vec<(String, String)>,
    /// The tracks that go as audio.
    audio: Vec<String>,
}

/// `song`'s tracks up to `to` (seconds; None: to its end).
fn folder(song: &Song, name: &str, to: Option<f64>) -> Result<Folder, String> {
    // The voices of the synth go as notes, and only they: whatever comes as
    // audio would sound twice
    let is_bus = |channel| channel == MIX_CHANNEL || bus_for_channel(channel).is_some();
    let is_synth = |channel| !is_bus(channel) && channel as usize <= song.channels.len();
    let voices: Vec<_> = song.tracks.iter().filter(|t| is_synth(t.1)).cloned().collect();
    let written = midi_write::write_tracks(song, &voices, name, to)?;
    let mut voices = written.tracks.iter();

    let ticks = Ticks::of(song);
    let end = written.end as i64;
    let defs = host_params::param_defs();
    let (subtype, plug_in) = plug_in();
    let plug_in = format!(
        "\"plugIn\": {{ \"type\": \"aumu\", \"subtype\": {}, \"maker\": \"Saur\", \"makerName\": \"Sauers\", \"name\": {} }}",
        text(subtype),
        text(plug_in)
    );
    let mut tracks = Vec::new();
    let mut presets = Vec::new();
    let mut audio = Vec::new();
    let mut left_out = Vec::new();
    let mut seen = Vec::new();
    for (track, channel) in &song.tracks {
        let channel = *channel;
        let notes = if is_synth(channel) { voices.next() } else { None };
        let fader = moves_of(song, &ticks, channel, end).into_iter().find(|m| m.param == Param::TrackGain);
        let missing = if is_bus(channel) {
            Some("a bus")
        } else if let Some(t) = notes {
            t.absent.as_deref()
        } else if seen.contains(&channel) {
            Some("in the recording of the track whose board it plays")
        } else if fader.is_some_and(|m| m.start == 0.0 && !m.moves()) {
            Some("silent, its gain is 0")
        } else if !plays(song, &ticks, channel, end) {
            Some("no notes of its own before the end")
        } else {
            None
        };
        if let Some(why) = missing {
            left_out.push(text(&format!("{track}: {why}")));
            continue;
        }
        seen.push(channel);
        let Some(t) = notes else {
            tracks.push(format!(
                "    {{ \"name\": {}, \"audio\": {}, \"why\": {}, \"volumeDb\": 0, \"pan\": 0 }}",
                text(&format!("{track} (audio)")),
                text(&format!("audio/{track}.wav")),
                text(why(channel))
            ));
            audio.push(track.clone());
            continue;
        };
        let v = voice(song, &defs, &ticks, channel, t.wheel.is_some(), end).map_err(|e| format!("track {track}: {e}"))?;
        let title = file(&format!("{name} {track}"));
        let sound = format!("sounds/{title}.aupreset");
        tracks.push(format!(
            "    {{ \"name\": {}, \"notes\": true, {}\n      {plug_in},\n      \
             \"sound\": {}, \"volumeDb\": {}, \"pan\": {},\n      \"knobs\": {{ {} }},\n      \"lanes\": {},\n      \
             \"leftOut\": {} }}",
            text(track),
            t.wheel.map_or(String::new(), |semitones| format!("\"wheel\": {semitones},")),
            text(&sound),
            round2(v.gain_db),
            v.pan,
            in_words(&defs, &v.knobs),
            list(v.lanes.iter().map(Lane::json)),
            list(v.left_out.iter().chain(&t.left_out).map(|s| text(s)))
        ));
        let knobs = host_params::state_text(&defs, |i| v.knobs[i]);
        presets.push((sound, crate::aupreset::preset(subtype, &title, &knobs)));
    }

    // What lies under every track
    let mut room = Vec::new();
    let mut lanes = Vec::new();
    for m in moves_of(song, &ticks, 0, end) {
        let p = m.param;
        // (the MIDI file has the pedal and the wheel, and a track on the
        // panel its own knobs)
        let elsewhere = matches!(p, Param::SustainPedal | Param::PitchBendSemis) || seen.contains(&0);
        if !is_room(p) && elsewhere {
            continue;
        }
        let m = from_the_start(m, crate::patch::init_value(p).unwrap_or(0.0));
        let moves = if m.moves() { ", moves" } else { "" };
        left_out.push(text(&format!("{} {}{moves}", p.name(), m.start)));
        if is_room(p) {
            // (`leftOut` has them all: also what no knob is there for, and a switch that moves)
            let Some(def) = defs.iter().find(|d| d.param() == p) else {
                continue;
            };
            room.push(word(def, p.switch_index(m.start)));
            if let (ParamDef::Float(f), true) = (def, m.moves()) {
                lanes.push(Lane::new(false, f.name, f.id, unit(f.display), &m, |v| way(p, v)).0);
            }
        }
    }

    let json = format!(
        "{{ \"version\": 1, \"name\": {}, \"bars\": {}, \"midi\": \"song.mid\",\n  \"tracks\": [\n{}\n  ],\n  \
         \"room\": {{ {plug_in}, \"knobs\": {{ {} }}, \"lanes\": {} }},\n  \"leftOut\": {} }}\n",
        text(name),
        written.bars,
        tracks.join(",\n"),
        room.join(", "),
        list(lanes.iter().map(Lane::json)),
        list(left_out)
    );
    Ok(Folder { json, midi: written.bytes, bars: written.bars, presets, audio })
}

/// Take the song's own room off every track, and the tracks' ways into it.
fn dry(song: &mut Song) {
    let into_the_room =
        |p| matches!(p, Param::ReverbSend | Param::SpringSend | Param::ChorusSend | Param::EchoSend | Param::GranSend);
    song.events.retain(|e| match e.kind {
        EventKind::Param { param, channel, .. } => {
            !into_the_room(param) && channel != MIX_CHANNEL && !(channel == 0 && is_room(param))
        }
        _ => true,
    });
    let out = PARAM_DEFS.iter().map(|d| d.param).filter(|p| is_room(*p));
    let out = out.filter_map(|param| Some((param, crate::patch::init_value(param)?)));
    let events = out.map(|(param, value)| crate::song::SongEvent {
        time: 0.0,
        kind: EventKind::Param { param, value, channel: 0 },
    });
    drop(song.events.splice(0..0, events.collect::<Vec<_>>()));
    song.recording_chain = None;
}

/// `patina --play x.song --export-logic DIR`: `song`, from the file `from`,
/// up to the end of the range and with the tracks that are asked for.
pub fn export(mut song: Song, from: &str, dir: &str, options: &crate::render::RenderOptions) -> Result<(), String> {
    let (heard, start, to) = options.audition.part(&song)?;
    if start > 0.0 {
        return Err("--export-logic begins at the first bar: --range ..m65".into());
    }
    if let Some(heard) = heard {
        song.tracks.retain(|t| heard.contains(&t.1));
    }
    let name = std::path::Path::new(from).file_stem().map_or("song".into(), |n| n.to_string_lossy());
    let folder = folder(&song, &name, to)?;

    let failed = |what: &str, e: &dyn std::fmt::Display| format!("{dir}/{what}: {e}");
    std::fs::create_dir_all(format!("{dir}/sounds")).map_err(|e| failed("sounds", &e))?;
    std::fs::write(format!("{dir}/song.mid"), &folder.midi).map_err(|e| failed("song.mid", &e))?;
    for (path, preset) in &folder.presets {
        std::fs::write(format!("{dir}/{path}"), preset).map_err(|e| failed(path, &e))?;
    }
    if !folder.audio.is_empty() {
        dry(&mut song);
        let mut options = options.clone();
        options.audition.solo = folder.audio.clone();
        options.audition.mute = Vec::new();
        crate::render::render_stems_with(song, &format!("{dir}/audio"), &options).map_err(|e| failed("audio", &e))?;
    }
    std::fs::write(format!("{dir}/song.json"), folder.json).map_err(|e| failed("song.json", &e))?;
    let (voices, audio) = (folder.presets.len(), folder.audio.len());
    println!("{dir}: {} bars, {voices} tracks for Patina's Audio Unit, {audio} as audio", folder.bars);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "\
bpm 120
meter 7/4
automate reverb_wet
0.2 R:7 0.5:7
track pad patch=kaini gain=0.5 pan=-0.12 reverb_send=0.3
set pad.attack=0.5
C4:7 E4:7
track wash kit=909 gain=0.5
BD:1
track reel patch=init
R:20 C4:1
track key kit=909 gain=0
BD:1
automate pad.cutoff
420 R:7 1900:3@smooth
";

    fn song() -> Song {
        crate::song::parse_song_text(SONG).unwrap()
    }

    fn pad() -> (Song, Voice) {
        let song = song();
        let v = voice(&song, &host_params::param_defs(), &Ticks::of(&song), 1, false, 14 * 960).unwrap();
        (song, v)
    }

    /// A track's preset is the sound the track has in the song: its patch and its own `set` lines, and none of what the
    /// song leaves out of a patch.
    #[test]
    fn a_track_brings_its_sound_and_leaves_the_room() {
        let ((_, v), defs) = (pad(), host_params::param_defs());
        let knob = |id: &str| v.knobs[defs.iter().position(|d| d.id() == id).unwrap()];
        assert_eq!((knob("attack"), knob("cutoff")), (0.5, 420.0));
        // (the patch has the chorus on; under a song's track it is the song's)
        assert!(std::fs::read_to_string("patches/kaini.patch").unwrap().contains("\nchorus_mode 2"));
        assert_eq!((knob("chorus_mode"), knob("reverb_wet")), (0.0, 0.0));
        assert_eq!((round2(v.gain_db), v.pan), (-6.02, -8));
        assert_eq!(v.left_out, ["reverb_send 0.3"]);
    }

    #[test]
    fn a_lane_keeps_its_shape_in_a_few_points() {
        let (song, v) = pad();
        let [lane] = &v.lanes[..] else {
            panic!("{} lanes", v.lanes.len());
        };
        assert_eq!((lane.strip, lane.knob.as_str(), lane.id, lane.unit), (false, "Filter Cutoff", "cutoff", "Hz"));
        assert!((4..=POINTS).contains(&lane.points.len()), "{:?}", lane.points);
        assert_eq!((lane.start, lane.points[0], *lane.points.last().unwrap()), (420.0, (0, 420.0), (10 * 960, 1900.0)));
        // Between the points it is the song's own
        let sent = moves_of(&song, &Ticks::of(&song), 1, 14 * 960).into_iter().find(|m| m.param == Param::Cutoff).unwrap();
        for (tick, value) in sent.points {
            let k = lane.points.iter().rposition(|p| p.0 <= tick).unwrap();
            let (from, to) = (lane.points[k], lane.points[(k + 1).min(lane.points.len() - 1)]);
            let part = (tick - from.0) as f32 / (to.0 - from.0).max(1) as f32;
            let line = from.1 + (to.1 - from.1) * part;
            let off = (way(Param::Cutoff, value) - way(Param::Cutoff, line)).abs();
            assert!(off <= NEAR + 1e-4, "{off} off at tick {tick}");
        }
    }

    /// Whoever draws a lane goes by what the plug-in shows: the values and the unit mean the same there, on every knob.
    #[test]
    fn a_lane_says_what_the_knob_shows() {
        for def in &host_params::param_defs() {
            let ParamDef::Float(f) = def else {
                continue;
            };
            for part in [0.0, 0.07, 0.5, 0.85, 1.0] {
                let v = f.min + (f.max - f.min) * part;
                let m = Moves { param: f.param, start: v, points: vec![(0, v)] };
                let (lane, _) = Lane::new(false, f.name, f.id, unit(f.display), &m, |v| v);
                assert_eq!(lane.points, [(0, lane.start)]);
                let says = format!("{}{}", lane.start, lane.unit);
                let read = f.display.parse(&says, f.min, f.max);
                let near = read.is_some_and(|read| (read - v).abs() <= 1e-5 * f.max.abs().max(1.0));
                assert!(near, "{} at {v}: the lane says {says}, the plug-in reads {read:?}", f.name);
            }
        }
        let bare = Moves { param: Param::Resonance, start: 1.5, points: vec![(0, 1.5)] };
        let (lane, _) = Lane::new(false, "Filter Resonance", "resonance", unit(Display::Plain("")), &bare, |v| v);
        assert!(lane.json().contains(r#""id": "resonance", "start": 1.5,"#), "{}", lane.json());
    }

    /// A lane on a switch would be a row of numbers that the plug-in shows nowhere.
    #[test]
    fn a_moving_switch_is_named_and_not_drawn() {
        let song = "track a patch=init\nC4:4\nautomate a.osc2_wave\n0 R:2 2:1\nautomate comp_attack\n0 R:2 3:1\n";
        let json = folder(&crate::song::parse_song_text(song).unwrap(), "test", None).unwrap().json;
        assert!(json.contains("osc2_wave moves: it is a switch, and stands where the song starts"), "{json}");
        assert!(json.contains("comp_attack 0, moves"), "{json}");
        let defs = host_params::param_defs();
        let attack = defs.iter().find(|d| d.param() == Param::CompAttack).unwrap();
        assert!(json.contains(&format!("\"knobs\": {{ {} }}", word(attack, 0.0))), "{json}");
        assert!(!json.contains(r#""points""#), "{json}");
    }

    /// A recording comes without the song's room, or a reverb in Logic would be the second one: it is the recording of
    /// the same track in a song that has no room.
    #[test]
    fn a_recording_leaves_the_room_behind() {
        let song = |text: &str| crate::song::parse_song_text(text).unwrap();
        let play = |song: &Song| crate::song::render_offline(song, 48000.0).collect::<Vec<_>>();
        let dried = |mut song: Song| {
            dry(&mut song);
            play(&song)
        };
        let bare = "bpm 120\ntrack wash kit=909 gain=0.5\nBD:1 SD:1\n";
        let wet = "bpm 120\nautomate reverb_wet\n0.4\nautomate tape_drive\n0.5\nautomate echo_time\n0.2\n\
                   track wash kit=909 gain=0.5 reverb_send=0.8 echo_send=0.6\nBD:1 SD:1\n";
        let (without, with) = (dried(song(bare)), dried(song(wet)));
        assert!(without.iter().any(|(l, _)| l.abs() > 0.01), "nothing plays");
        let first = without.iter().zip(&with).position(|(a, b)| a != b);
        assert_eq!(first, None, "the room is still in it from this sample on");
        assert_ne!(play(&song(wet)), with, "the song has no room to leave");
    }

    /// Two knobs of one name would be one in `song.json`, and nobody could tell them apart in a host's list.
    #[test]
    fn every_knob_has_a_name_of_its_own() {
        let defs = host_params::param_defs();
        let names: std::collections::BTreeSet<_> = defs.iter().map(shown).collect();
        assert_eq!(names.len(), defs.len());
    }

    /// A pitch that stands still is on no wheel, and the plug-in has no knob for it.
    #[test]
    fn a_tuned_track_says_so() {
        let song = crate::song::parse_song_text("track a patch=init\nset a.pitch_shift=-3\nC4:1\n").unwrap();
        let json = folder(&song, "test", None).unwrap().json;
        assert!(!json.contains("wheel"));
        assert!(json.contains(r#""leftOut": ["pitch_shift -3: the plug-in has no knob for it"]"#), "{json}");
    }

    /// A value that waits and then jumps is no ramp, and noise fits into its points as well as it can.
    #[test]
    fn jumps_stay_jumps() {
        let mut m = Moves { param: Param::Resonance, start: 0.0, points: vec![(0, 0.0)] };
        m.to(1920, 1.0);
        assert_eq!(m.thin(|v| v), (vec![(0, 0.0), (1919, 0.0), (1920, 1.0)], 0.0));
        let mut m = Moves { param: Param::Resonance, start: 0.0, points: vec![(0, 0.0)] };
        (1..4000).for_each(|i| m.to(i * 30, (i % 2) as f32));
        let (points, off) = m.thin(|v| v);
        assert_eq!(points.len(), POINTS);
        assert!(off > NEAR);
    }

    #[test]
    fn the_folder_lists_what_plays() {
        // (two bars of 7/4 at 120)
        let f = folder(&song(), "a \"test\"", Some(7.0)).unwrap();
        assert_eq!(f.presets.len(), 1);
        assert_eq!(f.presets[0].0, "sounds/a -test- pad.aupreset");
        assert_eq!(f.audio, ["wash"]);
        for part in [
            r#""name": "a \"test\"", "bars": 2, "midi": "song.mid""#,
            r#""name": "pad", "notes": true"#,
            r#""Filter Cutoff": "420 Hz""#,
            r#""start": 420, "points": [[0, 420]"#,
            r#""name": "wash (audio)", "audio": "audio/wash.wav""#,
            r#""room": { "plugIn": { "type": "aumu", "subtype": "#,
            r#""knobs": { "Reverb Mix": "20%" }, "lanes": ["#,
            r#""knob": "Reverb Mix", "id": "reverb_wet", "unit": "%", "start": 20, "points": [[0, 20]"#,
            r#""leftOut": ["reel: no notes before the end", "key: silent, its gain is 0", "reverb_wet 0.2, moves"]"#,
        ] {
            assert!(f.json.contains(part), "{part} is not in\n{}", f.json);
        }
        // The kit is a recording there: its notes would play it twice
        let midi = midly::Smf::parse(&f.midi).unwrap();
        assert_eq!(midi.tracks.len(), 2, "the tempo's track and the pad's");
    }
}
