// A song as a folder that Logic Pro can be built from:
//
//   patina --play x.song --export-logic DIR [--range ..m65]
//
//   song.json            the tracks, their faders and the lanes that turn knobs
//   sounds/TRACK.aupreset  what Patina's Audio Unit would save as a preset
//   audio/TRACK.wav      a track that no plug-in plays yet
//
// A track with a `patch=` is a voice of the synth, and the Audio Unit plays
// it. A track owns its voice and its strip and nothing else: what a patch
// says about the reverb, the chorus or the tape is not heard in a song, so
// its preset has them out, and the song's own stand in `room`.
//
// Places are ticks from the first bar, 960 to a beat (a quarter note). A
// lane's points are joined by straight lines in the knob's own unit; the
// first is at tick 0, and the last value stays.
//
// What Patina does and Logic will not do by itself is in `leftOut`, in words.

use crate::host_params::{self, ParamDef};
use crate::song::{Curve, EventKind, Param, Song, PARAM_DEFS};
use crate::voice_manager::{bus_for_channel, ParamValues, VoiceManager, MIX_CHANNEL};
use std::fmt::Write;

const TICKS_PER_BEAT: f64 = 960.0;
/// The most points one lane has, and how far it may be from the song's in
/// between, as a share of the knob's way.
const POINTS: usize = 48;
const NEAR: f32 = 0.01;

/// Events to ticks, by the clock that every song sends.
struct Beats(Vec<(f64, f64, f64)>);

impl Beats {
    fn of(song: &Song) -> Self {
        let clock = |e: &crate::song::SongEvent| match e.kind {
            EventKind::Clock { beat, bpm } => Some((e.time, beat, bpm)),
            _ => None,
        };
        Self(song.events.iter().filter_map(clock).collect())
    }

    fn at(&self, time: f64) -> f64 {
        let last = self.0.iter().rfind(|(t, ..)| *t <= time + 1e-9).or(self.0.first());
        last.map_or(time * 2.0, |(t, beat, bpm)| beat + (time - t) * bpm / 60.0)
    }

    fn tick(&self, time: f64) -> i64 {
        (self.at(time) * TICKS_PER_BEAT).round() as i64
    }
}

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
fn moves_of(song: &Song, beats: &Beats, channel: u16, end: i64) -> Vec<Moves> {
    let mut all: Vec<Moves> = Vec::new();
    for e in &song.events {
        let EventKind::Param { param, value, channel: c } = e.kind else {
            continue;
        };
        let tick = beats.tick(e.time);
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
    /// The plug-in's own knob, or the strip's fader or pan.
    on: &'static str,
    knob: String,
    id: &'static str,
    unit: &'static str,
    points: Vec<Point>,
}

/// One of the song's tracks, for the Audio Unit.
struct Voice {
    name: String,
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

fn unit(def: &ParamDef) -> &'static str {
    use host_params::Display;
    match def {
        ParamDef::Choice(_) => "",
        ParamDef::Float(f) => match f.display {
            Display::Hertz => "Hz",
            Display::Seconds => "s",
            Display::Plain(unit) => unit.trim(),
            Display::Percent | Display::Fraction => "",
        },
    }
}

fn voice(song: &Song, defs: &[ParamDef], beats: &Beats, name: &str, channel: u16, end: i64) -> Voice {
    // The sound at the first bar
    let mut values = match channel {
        0 => VoiceManager::new(48000.0, 1).params,
        _ => song.channels[channel as usize - 1],
    };
    let mut controls = Vec::new();
    for m in moves_of(song, beats, channel, end) {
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

    let mut out = Voice {
        name: name.to_string(),
        knobs: knobs.collect(),
        gain_db: 0.0,
        pan: 0,
        lanes: Vec::new(),
        left_out: Vec::new(),
    };
    type Way<'a> = &'a dyn Fn(f32) -> f32;
    let mut lane = |on: &'static str, knob: &str, id: &'static str, unit: &'static str, m: &Moves, way: Way| {
        let (points, off) = m.thin(way);
        if off > NEAR {
            let off = off * 100.0;
            out.left_out.push(format!("{id} moves too much for {POINTS} points: up to {off:.0}% off"));
        }
        out.lanes.push(Lane { on, knob: knob.to_string(), id, unit, points });
    };
    let mut left_out = Vec::new();
    for m in &controls {
        let p = m.param;
        let row = defs.iter().find(|d| d.param() == p && is_voice(p));
        match (p, row) {
            (Param::TrackGain, _) => {
                out.gain_db = db(m.start);
                if m.moves() {
                    let points = m.points.iter().map(|(t, v)| (*t, db(*v))).collect();
                    let faded = Moves { param: p, start: db(m.start), points };
                    // (60 dB are a fader's way)
                    lane("strip", "Volume", "gain", "dB", &faded, &|v| v / 60.0);
                }
            }
            (Param::TrackPan, _) => {
                out.pan = pan_knob(m.start).round() as i32;
                if m.moves() {
                    let points = m.points.iter().map(|(t, v)| (*t, pan_knob(*v))).collect();
                    let panned = Moves { param: p, start: pan_knob(m.start), points };
                    lane("strip", "Pan", "pan", "", &panned, &|v| v / 128.0);
                }
            }
            // It is in the MIDI file, as the pitch wheel
            (Param::PitchShift, _) => {}
            (_, Some(def)) if m.moves() => {
                let name = match def {
                    ParamDef::Float(f) => f.name,
                    ParamDef::Choice(c) => c.name,
                };
                lane("plugIn", name, def.id(), unit(def), m, &|v| way(p, v));
            }
            (_, Some(_)) => {}
            _ if m.moves() => left_out.push(format!("{} moves", p.name())),
            _ if m.start != 0.0 && !is_voice(p) => left_out.push(format!("{} {}", p.name(), m.start)),
            _ => {}
        }
    }
    out.left_out.append(&mut left_out);
    for (def, value) in defs.iter().zip(&out.knobs) {
        if let ParamDef::Float(f) = def {
            if !(f.min..=f.max).contains(value) {
                out.left_out.push(format!("{} {value}: the knob goes from {} to {}", f.id, f.min, f.max));
            }
        }
    }
    // The voice's settings that the plug-in has no knob for
    let plain = ParamValues::neutral();
    for def in PARAM_DEFS {
        let p = def.param;
        let known = p == Param::PitchShift || defs.iter().any(|d| d.param() == p);
        if is_voice(p) && !known && p.read(&values) != p.read(&plain) {
            let value = p.read(&values).unwrap_or(0.0);
            out.left_out.push(format!("{} {value}", def.name));
        }
    }
    let called = |c: u16| song.tracks.iter().find(|t| t.1 == c).map_or("?", |t| t.0.as_str());
    let mix = &song.mix;
    for (_, key) in mix.duck_keys.iter().filter(|(c, _)| *c == channel) {
        out.left_out.push(format!("ducks under {}", called(key.channel)));
    }
    for route in mix.routes.iter().filter(|r| r.dst == channel) {
        out.left_out.push(format!("is modulated by {}", called(route.src)));
    }
    for (bus, _) in mix.buses.iter().filter(|(_, members)| members.contains(&channel)) {
        out.left_out.push(format!("goes through the bus {}", called(*bus)));
    }
    if mix.shapers.iter().any(|(c, _)| *c == channel) {
        out.left_out.push("its volume shaper (shape=)".into());
    }
    if mix.bodies.iter().any(|(c, ..)| *c == channel) {
        out.left_out.push("its body (body=)".into());
    }
    out
}

/// Whether anything is struck on `channel` before tick `end`.
fn plays(song: &Song, beats: &Beats, channel: u16, end: i64) -> bool {
    song.events.iter().any(|e| {
        let on = match e.kind {
            EventKind::NoteOn { channel: c, .. }
            | EventKind::SliceOn { channel: c, .. }
            | EventKind::Guitar { channel: c, .. }
            | EventKind::Violin { channel: c, .. } => c == channel,
            EventKind::VoxLead { .. } => channel == crate::vox::VOX_CHANNEL,
            _ => false,
        };
        on && beats.tick(e.time) < end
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

/// An .aupreset: the property list `kAudioUnitProperty_ClassInfo` carries
/// (src/au/mod.rs), with every knob in `data`.
pub fn preset(subtype: &str, name: &str, knobs: &str) -> String {
    let code = |c: &str| c.bytes().fold(0u32, |n, b| n << 8 | b as u32);
    let escaped = name.replace('&', "&amp;").replace('<', "&lt;");
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    let _ = writeln!(out, "\t<key>data</key>\n\t<data>{}</data>", base64(knobs.as_bytes()));
    let whose = [("manufacturer", code("Saur")), ("subtype", code(subtype)), ("type", code("aumu"))];
    let numbers = whose.map(|(key, code)| (key, code as i64)).into_iter();
    // (-1: none of the factory's)
    for (key, number) in numbers.chain([("preset-number", -1), ("version", 0)]) {
        let _ = writeln!(out, "\t<key>{key}</key>\n\t<integer>{number}</integer>");
    }
    let _ = writeln!(out, "\t<key>name</key>\n\t<string>{escaped}</string>\n</dict>\n</plist>");
    out
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | three.get(i).copied().unwrap_or(0) as u32);
        for i in 0..4 {
            let digit = DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char;
            out.push(if i <= three.len() { digit } else { '=' });
        }
    }
    out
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

fn points(p: &[Point]) -> String {
    list(p.iter().map(|(tick, value)| format!("[{tick}, {value}]")))
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// A track's name as a file's.
fn file(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '-' }).collect()
}

/// What `song.json` says, and the presets beside it.
struct Folder {
    json: String,
    presets: Vec<(String, String)>,
    /// The tracks that go as audio.
    audio: Vec<String>,
}

fn folder(song: &Song, name: &str, end: i64) -> Folder {
    let beats = Beats::of(song);
    let defs = host_params::param_defs();
    let (subtype, plug_in) = plug_in();
    let mut tracks = Vec::new();
    let mut presets = Vec::new();
    let mut audio = Vec::new();
    let mut seen = Vec::new();
    for (track, channel) in &song.tracks {
        let channel = *channel;
        let bus = channel == MIX_CHANNEL || bus_for_channel(channel).is_some();
        if bus || seen.contains(&channel) || !plays(song, &beats, channel, end) {
            continue;
        }
        seen.push(channel);
        if channel as usize > song.channels.len() {
            let shown = text(&format!("{track} (audio)"));
            let path = text(&format!("audio/{track}.wav"));
            tracks.push(format!(
                "    {{ \"name\": {shown}, \"audio\": {path}, \"why\": {}, \"volumeDb\": 0, \"pan\": 0 }}",
                text(why(channel))
            ));
            audio.push(track.clone());
            continue;
        }
        let v = voice(song, &defs, &beats, track, channel, end);
        let sound = format!("sounds/{}.aupreset", file(track));
        let lanes = v.lanes.iter().map(|l| {
            format!(
                "\n        {{ \"on\": {}, \"knob\": {}, \"id\": {}, \"unit\": {}, \"points\": {} }}",
                text(l.on),
                text(&l.knob),
                text(l.id),
                text(l.unit),
                points(&l.points)
            )
        });
        tracks.push(format!(
            "    {{ \"name\": {}, \"notes\": true,\n      \"plugIn\": {{ \"type\": \"aumu\", \"subtype\": {}, \"maker\": \"Saur\", \
             \"name\": {} }},\n      \"sound\": {}, \"volumeDb\": {}, \"pan\": {},\n      \"lanes\": {},\n      \"leftOut\": {} }}",
            text(&v.name),
            text(subtype),
            text(plug_in),
            text(&sound),
            round2(v.gain_db),
            v.pan,
            list(lanes),
            list(v.left_out.iter().map(|s| text(s)))
        ));
        presets.push((sound, preset(subtype, track, &host_params::state_text(&defs, |i| v.knobs[i]))));
    }

    // What lies under every track
    let mut room = Vec::new();
    let mut room_lanes = Vec::new();
    let mut left_out = Vec::new();
    for m in moves_of(song, &beats, 0, end) {
        let p = m.param;
        if !is_room(p) {
            continue;
        }
        let m = from_the_start(m, crate::patch::init_value(p).unwrap_or(0.0));
        room.push(format!("{}: {}", text(p.name()), m.start));
        let mut words = format!("{} {}", p.name(), m.start);
        if m.moves() {
            words += ", moves";
            let (thinned, _) = m.thin(|v| way(p, v));
            room_lanes.push(format!("\n    {{ \"id\": {}, \"points\": {} }}", text(p.name()), points(&thinned)));
        }
        left_out.push(text(&words));
    }

    let bar_line = |bar: i32| song.clock.bars.beat(&format!("m{bar}")).map(|beat| beat * TICKS_PER_BEAT);
    let bars = (1..).find(|n| bar_line(n + 1).is_none_or(|tick| tick >= end as f64 - 1.0));
    let json = format!(
        "{{ \"version\": 1, \"name\": {}, \"bars\": {}, \"end\": {end},\n  \"tracks\": [\n{}\n  ],\n  \"room\": {{ {} }},\n  \
         \"roomLanes\": {},\n  \"leftOut\": {} }}\n",
        text(name),
        bars.unwrap_or(1),
        tracks.join(",\n"),
        room.join(", "),
        list(room_lanes),
        list(left_out)
    );
    Folder { json, presets, audio }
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

/// `patina --play x.song --export-logic DIR`.
pub fn export(mut song: Song, name: &str, dir: &str, options: &crate::render::RenderOptions) -> Result<(), String> {
    let (from, to) = match &options.audition.range {
        Some(range) => crate::audition::span(&song, range)?,
        None => (0.0, None),
    };
    if from > 0.0 {
        return Err("--export-logic begins at the first bar: --range ..m65".into());
    }
    let end = to.unwrap_or_else(|| song.events.iter().map(|e| e.at()).fold(0.0, f64::max));
    let end = Beats::of(&song).tick(end);
    let folder = folder(&song, name, end);

    let failed = |what: &str, e: &dyn std::fmt::Display| format!("{dir}/{what}: {e}");
    std::fs::create_dir_all(format!("{dir}/sounds")).map_err(|e| failed("sounds", &e))?;
    for (path, preset) in &folder.presets {
        std::fs::write(format!("{dir}/{path}"), preset).map_err(|e| failed(path, &e))?;
    }
    if !folder.audio.is_empty() {
        dry(&mut song);
        let mut options = options.clone();
        options.audition.solo = folder.audio.clone();
        crate::render::render_stems_with(song, &format!("{dir}/audio"), &options).map_err(|e| failed("audio", &e))?;
    }
    std::fs::write(format!("{dir}/song.json"), folder.json).map_err(|e| failed("song.json", &e))?;
    println!("{dir}: {} tracks for Patina, {} as audio", folder.presets.len(), folder.audio.len());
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
automate pad.cutoff
420 R:7 1900:3@smooth
";

    fn song() -> Song {
        crate::song::parse_song_text(SONG).unwrap()
    }

    /// A track's preset is the sound the track has in the song: its patch and its own `set` lines, and none of what the
    /// song leaves out of a patch.
    #[test]
    fn a_track_brings_its_sound_and_leaves_the_room() {
        let (song, defs) = (song(), host_params::param_defs());
        let v = voice(&song, &defs, &Beats::of(&song), "pad", 1, 14 * 960);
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
        let (song, defs) = (song(), host_params::param_defs());
        let v = voice(&song, &defs, &Beats::of(&song), "pad", 1, 14 * 960);
        let [lane] = &v.lanes[..] else {
            panic!("{} lanes", v.lanes.len());
        };
        assert_eq!((lane.on, lane.knob.as_str(), lane.id, lane.unit), ("plugIn", "Cutoff", "cutoff", "Hz"));
        assert!((4..=POINTS).contains(&lane.points.len()), "{:?}", lane.points);
        assert_eq!((lane.points[0], *lane.points.last().unwrap()), ((0, 420.0), (10 * 960, 1900.0)));
        // Between the points it is the song's own
        let sent = moves_of(&song, &Beats::of(&song), 1, 14 * 960).into_iter().find(|m| m.param == Param::Cutoff).unwrap();
        for (tick, value) in sent.points {
            let k = lane.points.iter().rposition(|p| p.0 <= tick).unwrap();
            let (from, to) = (lane.points[k], lane.points[(k + 1).min(lane.points.len() - 1)]);
            let part = (tick - from.0) as f32 / (to.0 - from.0).max(1) as f32;
            let line = from.1 + (to.1 - from.1) * part;
            let off = (way(Param::Cutoff, value) - way(Param::Cutoff, line)).abs();
            assert!(off <= NEAR + 1e-4, "{off} off at tick {tick}");
        }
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
        let f = folder(&song(), "a \"test\"", 14 * 960);
        assert_eq!(f.presets.len(), 1, "a reel after the end is no track");
        assert_eq!(f.presets[0].0, "sounds/pad.aupreset");
        assert_eq!(f.audio, ["wash"]);
        for part in [
            r#""name": "a \"test\"", "bars": 2, "end": 13440"#,
            r#""name": "pad", "notes": true"#,
            r#""name": "wash (audio)", "audio": "audio/wash.wav""#,
            r#""room": { "reverb_wet": 0.2 }"#,
            r#""leftOut": ["reverb_wet 0.2, moves"]"#,
        ] {
            assert!(f.json.contains(part), "{part} is not in\n{}", f.json);
        }
    }

    #[test]
    fn a_tempo_change_moves_no_beat() {
        let song = crate::song::parse_song_text("automate bpm\n60 R:4 120:4\ntrack a patch=init\nR:12 C4:1\n").unwrap();
        let beats = Beats::of(&song);
        let on = song.events.iter().find(|e| matches!(e.kind, EventKind::NoteOn { .. })).unwrap();
        assert!((beats.tick(on.time) - 12 * 960).abs() <= 1, "tick {}", beats.tick(on.time));
    }

    #[test]
    fn base64_as_everybody_writes_it() {
        assert_eq!([&b"Patina"[..], b"Pa", b"P"].map(base64), ["UGF0aW5h", "UGE=", "UA=="]);
    }
}
