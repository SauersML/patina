// A song as a folder that Logic Pro can be built from:
//
//   patina --play x.song --export-logic DIR [--range ..m33]
//
//   song.mid                   tempos, meters, sections, and the notes of the tracks
//                              the Audio Unit plays (midi_write.rs)
//   song.json                  the tracks, their faders and the lanes that turn knobs
//   sounds/SONG TRACK.aupreset what Patina's Audio Unit would save as a preset
//   audio/TRACK.wav            a track that no plug-in plays yet
//
// A track that plays the synth, with a `patch=` or without, is for the Audio
// Unit. It owns its voice and its strip and nothing else: what a patch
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
// A track's macros are in its preset, by their names, with what they move of its
// voice, and a macro's lane is a knob's lane. The fader and the pan are Logic's
// here: their lanes say where they are heard, macro and all. What one moves on
// the rest of the strip is left out.
//
// What Patina does and Logic will not do by itself is in `leftOut`, in words:
// a track's with the track, and what lies over the whole mix with the song.

use crate::host_params::{self, Display, ParamDef};
use crate::macros::{in_a_patch, of_channel, Wiring, MACROS};
use crate::midi_write::{self, Ticks};
use crate::song::{EventKind, Param, Song, PARAM_DEFS};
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

/// What lies over the whole mix when a song turns it without naming a track.
fn is_over_all(p: Param) -> bool {
    use Param as P;
    let glitch = matches!(p, P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve);
    is_room(p) || p.is_granular() || p.is_spectral() || p.is_body() || glitch
}

/// A knob of the kits, the voice box, the tape deck or an instrument. Whatever has one comes as a recording, and `dry`
/// leaves the knob where the song has it: in Logic it would be turned twice.
fn is_recorded(p: Param) -> bool {
    let kits = ["bd_", "sd_", "rs_", "cp_", "hh_", "ch_", "oh_", "tm_", "lt_", "mt_", "ht_", "dr_", "br_"];
    let others = ["vox_", "smp_", "str_", "gtr_", "vln_", "pno_", "modal_", "plt_", "add_", "excite_"];
    kits.iter().chain(&others).any(|part| p.name().starts_with(part))
}

/// A track's way into the room.
fn is_send(p: Param) -> bool {
    matches!(p, Param::ReverbSend | Param::SpringSend | Param::ChorusSend | Param::EchoSend | Param::GranSend)
}

/// Where a knob of a strip changes nothing. None: nowhere that is known here, so it is named wherever a song sets it.
fn at_rest(p: Param) -> Option<f32> {
    use Param as P;
    match p {
        P::TrackGain | P::TrackStereo | P::DistMix | P::FltMix | P::ShapeDepth => Some(1.0),
        P::TrackPan | P::MonoBelow | P::DuckAmount | P::TrackComp | P::Dist | P::Ott => Some(0.0),
        P::EqLow | P::EqMid | P::EqHigh => Some(0.0),
        P::TrackWow | P::TrackFlutter | P::TrackAge | P::TrackHiss => Some(0.0),
        P::XFm | P::XFilterFm | P::XRing | P::Feed => Some(0.0),
        p if is_send(p) => Some(0.0),
        _ => None,
    }
}

/// Whether a macro moves `p` in the plug-in that plays `channel` too.
fn moves_there(p: Param, channel: u16) -> bool {
    let own = match channel {
        // (the panel has the whole mix's knobs and the kits' too)
        0 => !is_over_all(p) && !is_recorded(p),
        _ => p.reaches_track(channel),
    };
    own && p.is_voice() && in_a_patch(p)
}

/// Where a value stands on its knob, 0..1.
fn way(p: Param, value: f32) -> f32 {
    p.knob_place(value)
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

    /// Where it is at `tick`, on the straight lines between its points.
    fn at(&self, tick: i64) -> f32 {
        let next = self.points.partition_point(|p| p.0 <= tick);
        let Some(&(t0, v0)) = self.points[..next].last() else {
            return self.start;
        };
        let line = |&(t1, v1): &Point| v0 + (v1 - v0) * (tick - t0) as f32 / (t1 - t0) as f32;
        self.points.get(next).map_or(v0, line)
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

/// A song as it is written: its events on the file's ticks, up to the last bar line. (A track with a worn tape is sent
/// its notes and its knobs early. The MIDI file has them where they are written, and so has this.)
struct Score<'a> {
    song: &'a Song,
    events: Vec<(i64, &'a EventKind)>,
}

impl<'a> Score<'a> {
    fn of(song: &'a Song, end: i64) -> Self {
        let ticks = Ticks::of(song);
        let events = crate::worn::as_written(song).into_iter().map(|(time, e)| (ticks.at(time) as i64, &e.kind));
        Self { song, events: events.filter(|e| e.0 < end).collect() }
    }

    /// Every control that `channel` is sent, in order of appearance.
    fn moves(&self, channel: u16) -> Vec<Moves> {
        let mut all: Vec<Moves> = Vec::new();
        for &(tick, kind) in &self.events {
            let EventKind::Param { param, value, channel: c } = *kind else {
                continue;
            };
            if c != channel {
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

    /// Whether anything is struck on `channel`.
    fn plays(&self, channel: u16) -> bool {
        self.events.iter().any(|(_, kind)| match **kind {
            EventKind::NoteOn { channel: c, .. }
            | EventKind::SliceOn { channel: c, .. }
            | EventKind::Guitar { channel: c, .. }
            | EventKind::Violin { channel: c, .. } => c == channel,
            EventKind::VoxLead { .. } => channel == crate::vox::VOX_CHANNEL,
            _ => false,
        })
    }

    fn called(&self, channel: u16) -> &str {
        self.song.tracks.iter().find(|t| t.1 == channel).map_or("a track without a name", |t| t.0.as_str())
    }

    /// The buses that `channel` goes through.
    fn buses(&self, channel: u16) -> Vec<&str> {
        let on_it = self.song.mix.buses.iter().filter(|(_, members)| members.contains(&channel));
        on_it.map(|(bus, _)| self.called(*bus)).collect()
    }

    /// What the song's macros on `channel` move of all that is `gone` here, in words. One that stays at its start moves
    /// nothing.
    fn unmoved(&self, channel: u16, gone: impl Fn(Param) -> bool) -> Vec<String> {
        let (wiring, sent) = (of_channel(self.song, channel), self.moves(channel));
        let mut out = Vec::new();
        for (param, name, start) in wiring.macros() {
            let leaves = sent.iter().any(|m| m.param == param && m.points.iter().any(|p| p.1 != start));
            let lost: Vec<&str> = wiring.moves(param).map(|w| w.param).filter(|p| gone(*p)).map(Param::name).collect();
            if leaves && !lost.is_empty() {
                out.push(format!("{} moves {} in the song and not here", name.as_str(), lost.join(", ")));
            }
        }
        out
    }

    /// The strip's knobs that do something, in words. (Its macros: `unmoved`.)
    fn strip(&self, channel: u16, which: impl Fn(Param) -> bool) -> Vec<String> {
        let moves = self.moves(channel).into_iter().filter(|m| which(m.param) && m.param.macro_slot().is_none());
        let from_rest = |m: Moves| {
            let before = at_rest(m.param).unwrap_or(f32::NAN);
            from_the_start(m, before)
        };
        moves.filter_map(|m| in_short(&from_rest(m))).collect()
    }

    /// What hangs on a strip beside its knobs.
    fn wired(&self, channel: u16) -> Vec<String> {
        let mix = &self.song.mix;
        let mut out = Vec::new();
        for (_, key) in mix.duck_keys.iter().filter(|(c, _)| *c == channel) {
            out.push(format!("ducks under {}", self.called(key.channel)));
        }
        if mix.duck_lists.contains(&channel) {
            out.push("ducks where the song says (duck_at=)".into());
        }
        for route in mix.routes.iter().filter(|r| r.dst == channel) {
            out.push(format!("is modulated by {}", self.called(route.src)));
        }
        for (_, source) in mix.spec_sources.iter().filter(|(c, _)| *c == channel) {
            out.push(format!("takes its spectrum from {}", self.called(*source)));
        }
        if mix.glide_from_any.contains(&channel) {
            out.push("glides from the last note of any track (glide_from=any)".into());
        }
        out.extend(self.buses(channel).iter().map(|bus| format!("goes through the bus {bus}")));
        if mix.shapers.iter().any(|(c, _)| *c == channel) {
            out.push("its volume shaper (shape=)".into());
        }
        if mix.bodies.iter().any(|(c, ..)| *c == channel) {
            out.push("its body (body=)".into());
        }
        out
    }
}

/// Give a control that the song first touches in its middle the value it had before.
fn from_the_start(mut m: Moves, before: f32) -> Moves {
    if m.start.is_nan() {
        let later = std::mem::replace(&mut m.points, vec![(0, before)]);
        m.start = before;
        later.into_iter().for_each(|(tick, value)| m.to(tick, value));
    }
    m
}

/// What of a track is Logic's own fader and pan knob.
const ON_THE_FADER: [Param; 2] = [Param::TrackGain, Param::TrackPan];

/// Where `p` is heard, if one of the macros moves it: with what the song's `controls` do to both, and with its mod
/// `wheel`.
fn carried(wiring: &Wiring, p: Param, controls: &[Moves], wheel: Option<&Moves>) -> Option<Moves> {
    let (hand, _, start) = wiring.macros().find(|(hand, ..)| wiring.moves(*hand).any(|w| w.param == p))?;
    let slot = hand.macro_slot()?;
    let of = |param: Param| controls.iter().find(|m| m.param == param);
    let (own, turned) = (of(p), of(hand));
    let begins = wiring.begins(p)?;
    let heard = |tick: i64| {
        let mut at = [0.0; MACROS];
        let set = turned.map_or(start, |m| m.at(tick));
        at[slot] = wiring.with_wheel(slot, set, wheel.map_or(0.0, |m| m.at(tick)));
        wiring.carry(p, own.map_or(begins, |m| m.at(tick)), &at)
    };
    let moves = [own, turned, wheel].into_iter().flatten();
    let mut ticks: Vec<i64> = moves.flat_map(|m| &m.points).map(|point| point.0).chain([0]).collect();
    ticks.sort_unstable();
    ticks.dedup();
    Some(Moves { param: p, start: heard(0), points: ticks.into_iter().map(|tick| (tick, heard(tick))).collect() })
}

/// A knob in words, where it stands and whether it stays there. None: it does nothing.
fn in_short(m: &Moves) -> Option<String> {
    if m.start.is_nan() {
        // (the song first turns it later, and where it stood before isn't known here)
        return Some(format!("{} moves", m.param.name()));
    }
    if !m.moves() && at_rest(m.param) == Some(m.start) {
        return None;
    }
    let level = matches!(m.param, Param::EqLow | Param::EqMid | Param::EqHigh | Param::TrackComp);
    let (unit, moves) = (if level { " dB" } else { "" }, if m.moves() { ", moves" } else { "" });
    Some(format!("{} {}{unit}{moves}", m.param.name(), m.start))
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

/// Said of a lane whose points are further off than NEAR.
fn too_much(id: &str, off: f32) -> Option<String> {
    let off_by = off * 100.0;
    (off > NEAR).then(|| format!("{id} moves too much for {POINTS} points: up to {off_by:.0}% off"))
}

/// A knob's lane under the name `knob`, and what it can't follow in words. (A song may turn `detune` and `glide` further
/// than the knob goes.)
fn turned(knob: &str, f: &host_params::FloatDef, m: &Moves) -> (Lane, Vec<String>) {
    let mut said = Vec::new();
    let ends = |(lo, hi): (f32, f32), p: &Point| (lo.min(p.1), hi.max(p.1));
    let (lo, hi) = m.points.iter().fold((m.start, m.start), ends);
    if lo < f.min || hi > f.max {
        said.push(format!("{} goes from {lo} to {hi}: the knob goes from {} to {}", f.id, f.min, f.max));
    }
    let points = m.points.iter().map(|(t, v)| (*t, v.clamp(f.min, f.max))).collect();
    let m = Moves { param: m.param, start: m.start.clamp(f.min, f.max), points };
    let (lane, off) = Lane::new(false, knob, f.id, unit(f.display), &m, |v| way(m.param, v));
    said.extend(too_much(f.id, off));
    (lane, said)
}

/// One of the song's tracks, for the Audio Unit.
struct Voice {
    /// The plug-in's knobs, in the table's order.
    knobs: Vec<f32>,
    /// Its macros, with the knobs that the plug-in has.
    wiring: Wiring,
    gain_db: f32,
    pan: i32,
    lanes: Vec<Lane>,
    left_out: Vec<String>,
}

fn db(gain: f32) -> f32 {
    20.0 * gain.max(1e-5).log10()
}

/// Where Logic's fader ends, dB. A song's `gain` goes to 4, which is 12.
const FADER_TOP: f32 = 6.0;

fn fader(gain: f32) -> f32 {
    db(gain).min(FADER_TOP)
}

/// Logic's pan knob, -64 to 63.
fn pan_knob(pan: f32) -> f32 {
    (pan * 64.0).clamp(-64.0, 63.0)
}

/// Every knob by the name that a host shows, and its value in the plug-in's own words.
fn in_words(defs: &[ParamDef], knobs: &[f32], wiring: &Wiring) -> String {
    let named = |i: usize| format!("{}: {}", text(&host_params::title(defs, i, wiring)), text(&defs[i].text(knobs[i])));
    (0..defs.len()).map(named).collect::<Vec<_>>().join(", ")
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
fn voice(score: &Score, defs: &[ParamDef], channel: u16, wheel: bool) -> Result<Voice, String> {
    // The sound at the first bar
    let mut values = match channel {
        0 => VoiceManager::new(48000.0, 1).params,
        _ => score.song.channels[channel as usize - 1],
    };
    let mut controls = Vec::new();
    for m in score.moves(channel) {
        // (channel 0 is the panel, which has the whole mix's knobs too)
        if channel == 0 && is_over_all(m.param) {
            continue;
        }
        let before = match m.param.is_voice() {
            true => m.param.read(&values).unwrap_or(0.0),
            false => at_rest(m.param).unwrap_or(f32::NAN),
        };
        let m = from_the_start(m, before);
        m.param.apply_to_params(&mut values, m.start);
        controls.push(m);
    }
    let knobs = defs.iter().map(|def| {
        let p = def.param();
        let value = p.is_voice().then(|| p.read(&values)).flatten();
        value.map_or(def.default_value(), |v| p.switch_index(v))
    });
    let knobs: Vec<f32> = knobs.collect();
    // Once the MIDI file turns the pitch wheel, the pitch that a macro starts at
    // is in there. The plug-in would add it again
    let macros = of_channel(score.song, channel);
    let twice = wheel && macros.begins(Param::PitchShift).is_some_and(|pitch| pitch != 0.0);
    let there = |p: Param| moves_there(p, channel) && !(twice && p == Param::PitchShift);
    let wiring = macros.only(there);
    // (the song's mod wheel is every track's that has none of its own)
    let mod_wheel = |channel| score.moves(channel).into_iter().find(|m| m.param == Param::ModWheel);
    let mod_wheel = mod_wheel(channel).or_else(|| mod_wheel(0)).map(|m| from_the_start(m, 0.0));
    for p in ON_THE_FADER {
        let Some(heard) = carried(&macros, p, &controls, mod_wheel.as_ref()) else {
            continue;
        };
        match controls.iter_mut().find(|m| m.param == p) {
            Some(own) => *own = heard,
            None => controls.push(heard),
        }
    }

    let (mut gain_db, mut pan) = (0.0, 0);
    let mut lanes = Vec::new();
    let mut left_out = Vec::new();
    for m in &controls {
        let p = m.param;
        let row = defs.iter().position(|d| d.param() == p && p.is_voice());
        let lane = match (p, row) {
            (Param::TrackGain, _) => {
                let most = m.points.iter().fold(m.start, |most, p| most.max(p.1));
                if db(most) > FADER_TOP + 0.1 {
                    left_out.push(format!("gain {most} at the most: Logic's fader ends at 2 (+6 dB)"));
                }
                gain_db = fader(m.start);
                let points = m.points.iter().map(|(t, v)| (*t, fader(*v))).collect();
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
                    // (all that it moves is left out: `unmoved`)
                    _ if p.macro_slot().is_some() && wiring.moves(p).next().is_none() => None,
                    ParamDef::Float(f) if m.moves() => {
                        let (lane, said) = turned(&host_params::title(defs, row, &wiring), f, m);
                        left_out.extend(said);
                        Some((lane, 0.0))
                    }
                    // (its positions are words, and a lane has numbers)
                    ParamDef::Choice(c) if m.moves() => {
                        left_out.push(format!("{} moves: it is a switch, and stands where the song starts", c.id));
                        None
                    }
                    _ => None,
                }
            }
            (_, None) => {
                // (a setting of the voice that stands still is found below)
                if m.moves() || !p.is_voice() {
                    left_out.extend(in_short(m));
                }
                None
            }
        };
        if let Some((lane, off)) = lane {
            left_out.extend(too_much(lane.id, off));
            lanes.push(lane);
        }
    }
    left_out.extend(score.unmoved(channel, |p| !there(p) && !is_recorded(p) && !ON_THE_FADER.contains(&p)));
    // (a macro that moves the pitch starts there in the plug-in too)
    if values.pitch_shift != wiring.begins(Param::PitchShift).unwrap_or(0.0) && !wheel {
        left_out.push(format!("pitch_shift {}: the plug-in has no knob for it", values.pitch_shift));
    }
    for (def, value) in defs.iter().zip(&knobs) {
        if let ParamDef::Float(f) = def {
            // (a lane has said it already)
            if !(f.min..=f.max).contains(value) && lanes.iter().all(|lane: &Lane| lane.id != f.id) {
                left_out.push(format!("{} {value}: the knob goes from {} to {}", f.id, f.min, f.max));
            }
        }
    }
    // The voice's settings that the plug-in has no knob for (the curve of a
    // note's bend is in the MIDI file)
    let plain = ParamValues::neutral();
    for def in PARAM_DEFS.iter().filter(|d| d.param != Param::BendCurve && d.param.is_voice()) {
        let (value, usual) = (def.param.read(&values), def.param.read(&plain));
        let moves = controls.iter().any(|m| m.param == def.param && m.moves());
        if value != usual && !moves && defs.iter().all(|d| d.param() != def.param) {
            left_out.push(format!("{} {}", def.name, value.unwrap_or(0.0)));
        }
    }
    left_out.extend(score.wired(channel));
    Ok(Voice { knobs, wiring, gain_db, pan, lanes, left_out })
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

/// What a track's recording doesn't have, and how it was made.
fn not_recorded(score: &Score, channel: u16) -> Vec<String> {
    let mut out = score.strip(channel, is_send);
    out.extend(score.unmoved(channel, is_send));
    out.extend(score.buses(channel).iter().map(|bus| {
        format!("went through the bus {bus} by itself: a compressor there hears all its tracks together in the song")
    }));
    out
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

/// `song`'s tracks up to `to` (seconds; None: to its end), those that are `heard` (None: all).
fn folder(song: &Song, name: &str, to: Option<f64>, heard: Option<&[u16]>) -> Result<Folder, String> {
    // The voices of the synth go as notes, and only they: whatever comes as
    // audio would sound twice
    let is_bus = |channel| channel == MIX_CHANNEL || bus_for_channel(channel).is_some();
    let is_synth = |channel| !is_bus(channel) && channel as usize <= song.channels.len();
    let is_heard = |channel: u16| heard.map_or(true, |heard| heard.contains(&channel));
    let voices: Vec<_> = song.tracks.iter().filter(|t| is_synth(t.1) && is_heard(t.1)).cloned().collect();
    let written = midi_write::write_tracks(song, &voices, name, to)?;
    let mut voices = written.tracks.iter();

    let score = Score::of(song, written.end as i64);
    let defs = host_params::param_defs();
    let (subtype, plug_in) = plug_in();
    let plug_in = format!(
        "\"plugIn\": {{ \"type\": \"aumu\", \"subtype\": {}, \"maker\": \"Saur\", \"makerName\": \"Sauers\", \"name\": {} }}",
        text(subtype),
        text(plug_in)
    );
    let mut tracks = Vec::new();
    let mut presets: Vec<(String, String)> = Vec::new();
    let mut audio = Vec::new();
    let mut left_out = Vec::new();
    let mut seen = Vec::new();
    for (track, channel) in &song.tracks {
        let channel = *channel;
        if is_bus(channel) {
            let members = song.mix.buses.iter().filter(|b| b.0 == channel).flat_map(|b| &b.1);
            if channel == MIX_CHANNEL || members.copied().any(is_heard) {
                let mut words = vec![format!("{track}: a bus")];
                words.extend(score.strip(channel, |_| true));
                words.extend(score.unmoved(channel, |_| true));
                words.extend(score.wired(channel));
                left_out.push(text(&words.join(", ")));
            }
            continue;
        }
        if !is_heard(channel) {
            continue;
        }
        let notes = if is_synth(channel) { voices.next() } else { None };
        let fader = score.moves(channel).into_iter().find(|m| m.param == Param::TrackGain);
        let fader = fader.filter(|_| !of_channel(song, channel).has(Param::TrackGain));
        let missing = if let Some(t) = notes {
            t.absent.as_deref()
        } else if seen.contains(&channel) {
            Some("in the recording of the track whose board it plays")
        } else if fader.is_some_and(|m| m.start == 0.0 && !m.moves()) {
            Some("silent, its gain is 0")
        } else if !score.plays(channel) {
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
                "    {{ \"name\": {}, \"audio\": {}, \"why\": {}, \"volumeDb\": 0, \"pan\": 0,\n      \"leftOut\": {} }}",
                text(&format!("{track} (audio)")),
                text(&format!("audio/{track}.wav")),
                text(why(channel)),
                list(not_recorded(&score, channel).iter().map(|s| text(s)))
            ));
            audio.push(track.clone());
            continue;
        };
        let v = voice(&score, &defs, channel, t.wheel.is_some()).map_err(|e| format!("track {track}: {e}"))?;
        // (`a:b` and `a-b` are one file's name, and on most disks so are `Pad` and `pad`)
        let first = file(&format!("{name} {track}"));
        let path = |title: &str| format!("sounds/{title}.aupreset");
        let free = |title: &String| presets.iter().all(|p| p.0.to_lowercase() != path(title).to_lowercase());
        let numbered = (2..).map(|n| format!("{first} {n}"));
        let title = std::iter::once(first.clone()).chain(numbered).find(free).unwrap();
        let sound = path(&title);
        tracks.push(format!(
            "    {{ \"name\": {}, \"notes\": true, {}\n      {plug_in},\n      \
             \"sound\": {}, \"volumeDb\": {}, \"pan\": {},\n      \"knobs\": {{ {} }},\n      \"lanes\": {},\n      \
             \"leftOut\": {} }}",
            text(track),
            t.wheel.map_or(String::new(), |semitones| format!("\"wheel\": {semitones},")),
            text(&sound),
            round2(v.gain_db),
            v.pan,
            in_words(&defs, &v.knobs, &v.wiring),
            list(v.lanes.iter().map(Lane::json)),
            list(v.left_out.iter().chain(&t.left_out).map(|s| text(s)))
        ));
        let knobs = host_params::state_text(&defs, |i| v.knobs[i], &v.wiring);
        presets.push((sound, crate::aupreset::preset(subtype, &title, &knobs)));
    }

    // What lies over every track. A song that never names its reverb has it on: Patina starts there, and Init doesn't
    let mut start = ParamValues::default();
    let mut over_all = score.moves(0);
    over_all.retain(|m| m.param.macro_slot().is_none());
    // Its chorus runs at the mode's own rate and depth until the song turns them, and the plug-in always gets both
    let switch = over_all.iter().filter(|m| m.param == Param::ChorusModeSel);
    let modes: Vec<f32> = switch.flat_map(|m| std::iter::once(m.start).chain(m.points.iter().map(|p| p.1))).filter(|v| *v >= 0.5).collect();
    if let Some((rate, depth)) = modes.first().and_then(|v| crate::chorus::ChorusMode::of(*v).own()) {
        (start.chorus_rate, start.chorus_depth) = (rate, depth);
        // (from III on a mode has several lines)
        let one = modes.iter().all(|v| *v == modes[0]) && modes[0] < 2.5;
        if !one && over_all.iter().all(|m| m.param != Param::ChorusRate) {
            left_out.push(text("chorus_rate: several speeds in the song, one here"));
        }
    }
    if !seen.contains(&0) {
        // (a voice's knobs it moves on the tracks that have no patch: they have that macro themselves)
        left_out.extend(score.unmoved(0, |p| !is_recorded(p) && !p.is_voice()).iter().map(|s| text(s)));
    }
    for p in PARAM_DEFS.iter().map(|d| d.param).filter(|p| is_room(*p)) {
        let untouched = over_all.iter().all(|m| m.param != p);
        if let (true, Some(here), Some(init)) = (untouched, p.read(&start), crate::patch::init_value(p)) {
            if here != init {
                over_all.push(Moves { param: p, start: here, points: vec![(0, here)] });
            }
        }
    }
    let mut room = Vec::new();
    let mut lanes = Vec::new();
    for m in over_all {
        let p = m.param;
        // (the MIDI file has the pedal and the wheel, and a track on the
        // panel its own knobs)
        let elsewhere = matches!(p, Param::SustainPedal | Param::PitchBendSemis) || seen.contains(&0);
        // (a voice's knob without a track is a lane or a setting of each track that plays it, and turns no other)
        if !is_over_all(p) && (elsewhere || p.is_voice() || is_recorded(p)) {
            continue;
        }
        let before = p.read(&start).or_else(|| crate::patch::init_value(p)).unwrap_or(0.0);
        let m = from_the_start(m, before);
        let moves = if m.moves() { ", moves" } else { "" };
        left_out.push(text(&format!("{} {}{moves}", p.name(), m.start)));
        if is_room(p) {
            // (`leftOut` has them all: also what no knob is there for, and a switch that moves)
            let Some(def) = defs.iter().find(|d| d.param() == p) else {
                continue;
            };
            room.push(word(def, p.switch_index(m.start)));
            if let (ParamDef::Float(f), true) = (def, m.moves()) {
                let (lane, said) = turned(f.name, f, &m);
                lanes.push(lane);
                left_out.extend(said.iter().map(|s| text(s)));
            }
        }
    }
    for (_, body, to) in song.mix.bodies.iter().filter(|b| b.0 == 0) {
        let to = to.map_or(String::new(), |to| format!("..{to:?}"));
        left_out.push(text(&format!("body {body:?}{to}, around the whole mix").to_lowercase()));
    }
    if song.recording_chain.is_some() {
        left_out.push(text("recording_chain, on the finished mix"));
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

/// Take off every track what lies over the whole mix, and the tracks' ways into the room: a recording has its own
/// strip and its bus, and nothing else.
fn dry(song: &mut Song) {
    song.events.retain(|e| match e.kind {
        EventKind::Param { param, channel, .. } => {
            !is_send(param) && channel != MIX_CHANNEL && !(channel == 0 && is_over_all(param))
        }
        _ => true,
    });
    let mix = &mut song.mix;
    mix.bodies.retain(|b| b.0 != 0);
    mix.buses.retain(|b| b.0 != MIX_CHANNEL);
    mix.shapers.retain(|s| s.0 != MIX_CHANNEL);
    mix.duck_keys.retain(|d| d.0 != MIX_CHANNEL);
    mix.duck_lists.retain(|c| *c != MIX_CHANNEL);
    mix.macros.retain(|m| m.0 != MIX_CHANNEL);
    for (channel, wiring) in &mut mix.macros {
        *wiring = wiring.only(|p| !is_send(p) && !(*channel == 0 && is_over_all(p)));
    }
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
        return Err("--export-logic begins at the first bar: --range ..m33".into());
    }
    let name = std::path::Path::new(from).file_stem().map_or("song".into(), |n| n.to_string_lossy());
    let folder = folder(&song, &name, to, heard.as_deref())?;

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
meter 5/4
automate reverb_wet
0.2 R:5 0.5:5
track pad patch=kaini gain=0.5 pan=0.25 reverb_send=0.6
set pad.attack=0.5
C4:5 E4:5
track drums kit=909 gain=0.5
BD:1
track late patch=init
R:20 C4:1
track mute kit=909 gain=0
BD:1
automate pad.cutoff
420 R:5 1900:3@smooth
";

    fn song() -> Song {
        crate::song::parse_song_text(SONG).unwrap()
    }

    fn pad() -> (Song, Voice) {
        let song = song();
        let v = voice(&Score::of(&song, 10 * 960), &host_params::param_defs(), 1, false).unwrap();
        (song, v)
    }

    fn knob(v: &Voice, id: &str) -> f32 {
        v.knobs[host_params::param_defs().iter().position(|d| d.id() == id).unwrap()]
    }

    /// A track's preset is the sound the track has in the song: its patch and its own `set` lines, and none of what the
    /// song leaves out of a patch.
    #[test]
    fn a_track_brings_its_sound_and_leaves_the_room() {
        let (_, v) = pad();
        assert_eq!((knob(&v, "attack"), knob(&v, "cutoff")), (0.5, 420.0));
        // (the patch has the chorus on; under a song's track it is the song's)
        assert!(std::fs::read_to_string("patches/kaini.patch").unwrap().contains("\nchorus_mode 2"));
        assert_eq!((knob(&v, "chorus_mode"), knob(&v, "reverb_wet")), (0.0, 0.0));
        assert_eq!((round2(v.gain_db), v.pan), (-6.02, 16));
        assert_eq!(v.left_out, ["reverb_send 0.6"]);
    }

    #[test]
    fn a_lane_keeps_its_shape_in_a_few_points() {
        let (song, v) = pad();
        let [lane] = &v.lanes[..] else {
            panic!("{} lanes", v.lanes.len());
        };
        assert_eq!((lane.strip, lane.knob.as_str(), lane.id, lane.unit), (false, "Filter Cutoff", "cutoff", "Hz"));
        assert!((4..=POINTS).contains(&lane.points.len()), "{:?}", lane.points);
        assert_eq!((lane.start, lane.points[0], *lane.points.last().unwrap()), (420.0, (0, 420.0), (8 * 960, 1900.0)));
        // Between the points it is the song's own
        let sent = Score::of(&song, 10 * 960).moves(1).into_iter().find(|m| m.param == Param::Cutoff).unwrap();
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
        let json = folder(&crate::song::parse_song_text(song).unwrap(), "test", None, None).unwrap().json;
        assert!(json.contains("osc2_wave moves: it is a switch, and stands where the song starts"), "{json}");
        assert!(json.contains("comp_attack 0, moves"), "{json}");
        let defs = host_params::param_defs();
        let attack = defs.iter().find(|d| d.param() == Param::CompAttack).unwrap();
        assert!(json.contains(&format!("\"knobs\": {{ {}, ", word(attack, 0.0))), "{json}");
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
        let bare = "bpm 120\ntrack drums kit=909 gain=0.5\nBD:1 SD:1\n";
        let wet = "bpm 120\nbody cathedral\nrecording_chain tilt=2 corner=200\nautomate reverb_wet\n0.4\n\
                   automate tape_drive\n0.5\nautomate echo_time\n0.2\nautomate gran\n0.5\nautomate stutter\n8\n\
                   automate spec_blur\n0.5\ntrack drums kit=909 gain=0.5 reverb_send=0.8 echo_send=0.6\n\
                   BD:1 SD:1\nbus mix gain=0.5\n";
        let (without, with) = (dried(song(bare)), dried(song(wet)));
        assert!(without.iter().any(|(l, _)| l.abs() > 0.01), "nothing plays");
        let first = without.iter().zip(&with).position(|(a, b)| a != b);
        assert_eq!(first, None, "the room is still in it from this sample on");
        assert_ne!(play(&song(wet)), with, "the song has no room to leave");
    }

    /// Nor does a macro bring it back.
    #[test]
    fn a_recording_leaves_its_macros_room_behind() {
        let bare = "bpm 120\nset reverb_wet=0.4\ntrack drums kit=909\nBD:1 SD:1\n";
        let far = "macro drums.far reverb_send=0..1 echo_send=0..0.6\nautomate drums.far\n0 1:1\n\
                   macro room reverb_wet=0..0.8 echo=0..0.5\nautomate room\n0 1:1\n";
        let play = |text: &str, dried: bool| {
            let mut song = crate::song::parse_song_text(text).unwrap();
            if dried {
                dry(&mut song);
            }
            crate::song::render_offline(&song, 48000.0).collect::<Vec<_>>()
        };
        let with = format!("{bare}{far}");
        assert!(play(bare, true) == play(&with, true), "the room is still in it");
        assert!(play(bare, false) != play(&with, false), "the macros do nothing");
        let json = folder(&crate::song::parse_song_text(&with).unwrap(), "test", None, None).unwrap().json;
        for part in ["far moves reverb_send, echo_send in the song and not here", "room moves reverb_wet, echo in the song and not here"] {
            assert!(json.contains(part), "{part} is not in\n{json}");
        }
    }

    /// A track's macro is a knob of its preset, by its name and with its lane, and moves the voice there as in the song.
    /// One that only moves the strip keeps its place in the list.
    #[test]
    fn a_macro_comes_along() {
        let song = "bpm 120\ntrack pad patch=init\nset pad.cutoff=400\nC3:4\nmacro pad.loud=0.5 gain=0..1\n\
                    macro pad.growl=0.25 cutoff=400..6400 dist=0..0.5 pitch_shift=0..4\n\
                    automate pad.loud\n0.5 1:2\nautomate pad.growl\n0.25 R:1 1:2\n";
        let song = crate::song::parse_song_text(song).unwrap();
        let defs = host_params::param_defs();
        let v = voice(&Score::of(&song, 4 * 960), &defs, 1, false).unwrap();
        let lanes: Vec<_> = v.lanes.iter().map(|lane| (lane.knob.as_str(), lane.id, lane.start)).collect();
        assert!(lanes.contains(&("Growl", "macro2", 25.0)) && lanes.len() == 2, "{lanes:?}");
        assert!(lanes.iter().any(|lane| lane.1 == "gain" && round2(lane.2) == -6.02), "{lanes:?}");
        // (the strip's knobs stand where the macros have them at the start)
        assert_eq!(v.left_out, ["dist 0.125", "growl moves dist in the song and not here"]);
        let json = folder(&song, "test", None, None).unwrap().json;
        assert!(json.contains(r#""Loud": "50%", "Growl": "25%""#), "{json}");

        // The preset read back, as the Audio Unit reads it
        let state = host_params::state_text(&defs, |i| v.knobs[i], &v.wiring);
        assert!(Wiring::of_patch(&state).is_err() && Wiring::of_state(&state).unwrap() == v.wiring);
        let moved = |param| v.wiring.moves(param).map(|w| w.param).collect::<Vec<_>>();
        assert_eq!((moved(Param::Macro1), moved(Param::Macro2)), (vec![], vec![Param::Cutoff, Param::PitchShift]));
    }

    /// A track that starts at gain 0 is not silent if a macro fades it in: it has its preset and its notes.
    #[test]
    fn a_macro_fades_a_track_in() {
        let song = "bpm 120\ntrack pad patch=init\nC4:4\nmacro pad.swell gain=0..1\nautomate pad.swell\n0 1:4\n";
        let f = folder(&crate::song::parse_song_text(song).unwrap(), "test", None, None).unwrap();
        assert_eq!(f.presets.len(), 1, "{}", f.json);
        assert!(f.json.contains(r#""on": "strip", "knob": "volume""#) && !f.json.contains("swell moves"), "{}", f.json);
        assert_eq!(midly::Smf::parse(&f.midi).unwrap().tracks.len(), 2, "the tempo's track and the pad's");
    }

    /// Where the fader and the pan knob are on every beat and at the end, for a song that moves them with `lines`.
    fn on_the_fader(lines: &str) -> Vec<(String, [f32; 5])> {
        let song = crate::song::parse_song_text(&format!("bpm 120\ntrack pad patch=init\nC4:4\n{lines}")).unwrap();
        let v = voice(&Score::of(&song, 4 * 960), &host_params::param_defs(), 1, false).unwrap();
        assert!(v.left_out.is_empty(), "{lines}: {:?}", v.left_out);
        let on_beats = |lane: &Lane| {
            let m = Moves { param: Param::TrackGain, start: lane.start, points: lane.points.clone() };
            [0, 960, 1920, 2880, 3839].map(|tick| m.at(tick))
        };
        let mut lanes: Vec<_> = v.lanes.iter().filter(|l| l.strip).map(|l| (l.knob.clone(), on_beats(l))).collect();
        lanes.sort_by(|a, b| a.0.cmp(&b.0));
        lanes
    }

    /// What a macro does to a track's gain and pan is on Logic's fader and its pan knob as if the song moved them
    /// itself, also when the mod wheel turns the macro.
    #[test]
    fn a_macro_moves_the_fader() {
        let near = |a: &[(String, [f32; 5])], b: &[(String, [f32; 5])]| {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && a.1.iter().zip(b.1).all(|(a, b)| (a - b).abs() < 1.5))
        };
        let own = on_the_fader("automate pad.gain\n0.25 1:4@lin\nautomate pad.pan\n-1 1:4@lin\n");
        assert_eq!(own.iter().map(|lane| lane.0.as_str()).collect::<Vec<_>>(), ["pan", "volume"]);
        let ways = "gain=0.25..1@lin pan=-1..1@lin";
        let by_macro = on_the_fader(&format!("macro pad.swell {ways}\nautomate pad.swell\n0 1:4@lin\n"));
        assert!(near(&own, &by_macro), "{own:?}\n{by_macro:?}");
        let by_wheel = on_the_fader(&format!("macro pad.swell wheel {ways}\nautomate mod_wheel\n0 1:4@lin\n"));
        assert!(near(&own, &by_wheel), "{own:?}\n{by_wheel:?}");
    }

    /// A lane says where the fader stands, and a macro moves it on from there.
    #[test]
    fn a_macro_and_a_lane_share_the_fader() {
        let both = on_the_fader(
            "macro pad.loud=0.5 gain=0..1@lin\nautomate pad.gain\n0.25 0.5:4@lin\nautomate pad.loud\n0.5 R:2 1:0.5@lin\n",
        );
        let [start, .., end] = both[0].1;
        assert!((start - db(0.25)).abs() < 0.7 && (end - db(1.0)).abs() < 0.7, "{both:?}");
    }

    /// Where a macro starts a track's pitch is on the pitch wheel, if the MIDI file has one for the track, or in the
    /// preset. Never in both.
    #[test]
    fn a_macros_pitch_is_there_once() {
        let there = |notes: &str| {
            let text = format!("bpm 120\ntrack pad patch=init\n{notes}\nmacro pad.growl=0.25 pitch_shift=0..4\nautomate pad.growl\n0.25 1:2\n");
            let song = crate::song::parse_song_text(&text).unwrap();
            let wheel = folder(&song, "test", None, None).unwrap().json.contains(r#""wheel": "#);
            let v = voice(&Score::of(&song, 4 * 960), &host_params::param_defs(), 1, wheel).unwrap();
            let said = v.left_out.iter().any(|s| s == "growl moves pitch_shift in the song and not here");
            (wheel, v.wiring.has(Param::PitchShift), said)
        };
        assert_eq!(there("D4:2>E4 R:2"), (true, false, true));
        assert_eq!(there("D4:4"), (false, true, false));
    }

    /// Two knobs of one name would be one in `song.json`, and nobody could tell them apart in a host's list.
    #[test]
    fn every_knob_has_a_name_of_its_own() {
        let defs = host_params::param_defs();
        let names: std::collections::BTreeSet<_> = defs.iter().map(shown).collect();
        assert_eq!(names.len(), defs.len());
    }

    /// Whatever the folder can't carry is named: the reverb of a song that never mentions it, a recording's way into it,
    /// a knob whose 0 does something, a bus with all its tracks elsewhere, and what lies over the whole mix.
    #[test]
    fn nothing_goes_missing_in_silence() {
        let song = "bpm 120\nbody hall..cathedral\nrecording_chain tilt=2 corner=200\n\
                    track pad patch=init stereo=0 gain=4\nC4:4\ntrack drums kit=909 reverb_send=0.3\nBD:1\n\
                    bus boards tracks=drums comp=-12 echo_send=0.2\nbus mix gain=0.5\n\
                    automate pad.glide\n0 R:2 4:1\nautomate reverb_decay\n0.5 R:2 0.9:1\nautomate gran\n0.4\n";
        let song = crate::song::parse_song_text(song).unwrap();
        let json = folder(&song, "test", None, None).unwrap().json;
        for part in [
            r#""reverb_wet 0.5""#,
            r#""Reverb Mix": "50%""#,
            r#""leftOut": ["reverb_send 0.3", "went through the bus boards by itself"#,
            r#""stereo 0""#,
            "gain 4 at the most",
            r#""volumeDb": 6,"#,
            "boards: a bus",
            "echo_send 0.2",
            r#""mix: a bus, gain 0.5"#,
            r#""gran 0.4""#,
            r#""body hall..cathedral, around the whole mix""#,
            r#""recording_chain, on the finished mix""#,
            "glide goes from 0 to 4: the knob goes from 0 to ",
        ] {
            assert!(json.contains(part), "{part} is not in\n{json}");
        }
        let defs = host_params::param_defs();
        let v = voice(&Score::of(&song, 4 * 960), &defs, 1, false).unwrap();
        let glide = v.lanes.iter().find(|lane| lane.id == "glide").unwrap();
        assert!(glide.points.iter().all(|p| p.1 <= Param::Glide.range().1), "{:?}", glide.points);
    }

    /// A chorus switched on without its rate and depth runs at its mode's own, and the folder says those. What the song
    /// names stays, and a mode with several speeds is said to have them.
    #[test]
    fn the_chorus_keeps_its_modes_own_speed() {
        let said = |lines: &str| {
            let song = format!("bpm 120\n{lines}track pad patch=init\nC4:4\n");
            folder(&crate::song::parse_song_text(&song).unwrap(), "test", None, None).unwrap().json
        };
        for (lines, rate, depth, several) in [
            ("set chorus_mode=2\n", "0.863", "0.535", false),
            ("set chorus_mode=2 chorus_rate=1.5\n", "1.5", "0.535", false),
            ("set chorus_mode=1 chorus_depth=0.2\n", "0.513", "0.2", false),
            ("set chorus_mode=3\n", "0.688", "0.37", true),
        ] {
            let json = said(lines);
            for part in [format!("\"chorus_rate {rate}\""), format!("\"chorus_depth {depth}\"")] {
                assert!(json.contains(&part), "{part} is not in\n{json}");
            }
            assert_eq!(json.contains("several speeds"), several, "{json}");
        }
        assert!(!said("").contains("chorus_rate"));
    }

    /// The song's list is what somebody still has to do in Logic. A drum knob without a track is in the recording
    /// already, and a voice's turns no track that has a patch; the mod wheel is in no file.
    #[test]
    fn what_a_recording_has_is_not_left_out() {
        let song = "bpm 120\nset hh_tune=0.2 drive=0.3\ntrack pad patch=init\nC4:4\ntrack drums kit=909\nBD:1 CH:1\n\
                    automate sd_tune\n0.2 R:1 0.8:1\nautomate resonance\n1 R:1 2:1\nautomate mod_wheel\n0 R:1 1:1\n";
        let mut song = crate::song::parse_song_text(song).unwrap();
        let json = folder(&song, "test", None, None).unwrap().json;
        let (_, left_out) = json.rsplit_once(r#""leftOut": "#).unwrap();
        for (knob, named) in [
            ("hh_tune", false),
            ("sd_tune", false),
            (r#""drive"#, false),
            ("resonance", false),
            ("mod_wheel 0, moves", true),
        ] {
            assert_eq!(left_out.contains(knob), named, "{knob} in {left_out}");
        }
        dry(&mut song);
        let kept = Score::of(&song, 4 * 960).moves(0);
        for p in [Param::HhTune, Param::SdTune] {
            assert!(kept.iter().any(|m| m.param == p), "the recordings have lost {}", p.name());
        }
    }

    /// A voice's knob without a track is on every track that plays it, as a lane or in its sound, and so the song's list
    /// has nothing to say of it. A track with a patch, or with a lane of its own for the knob, keeps its own.
    #[test]
    fn a_lane_for_everybody_is_on_every_track_that_plays_it() {
        let song = "bpm 120\nset drive=0.3\ntrack pad\nC4:4\ntrack bell patch=init\nC5:4\ntrack lead\nE4:4\n\
                    automate cutoff\n400 R:1 1200:2@exp\nautomate lead.cutoff\n900\n";
        let song = crate::song::parse_song_text(song).unwrap();
        let (score, defs) = (Score::of(&song, 4 * 960), host_params::param_defs());
        let [pad, bell, lead] = [1, 2, 3].map(|channel| voice(&score, &defs, channel, false).unwrap());
        let end = |l: &Lane| l.points.last().unwrap().1.round();
        let ends = |v: &Voice| v.lanes.iter().map(|l| (l.id, l.start, end(l))).collect::<Vec<_>>();
        assert_eq!(ends(&pad), [("cutoff", 400.0, 1200.0)]);
        assert_eq!((ends(&bell), ends(&lead)), (vec![], vec![]));
        assert_eq!((knob(&pad, "cutoff"), knob(&lead, "cutoff")), (400.0, 900.0));
        assert_eq!((knob(&pad, "drive"), knob(&lead, "drive")), (0.3, 0.3));
        let plain = crate::song::parse_song_text("track bell patch=init\nC5:4\n").unwrap();
        assert_eq!(bell.knobs, voice(&Score::of(&plain, 4 * 960), &defs, 1, false).unwrap().knobs);
        let json = folder(&song, "test", None, None).unwrap().json;
        let (_, left_out) = json.rsplit_once(r#""leftOut": "#).unwrap();
        assert!(!left_out.contains("cutoff") && !left_out.contains("drive"), "{left_out}");
    }

    /// With `--solo` a track still says what it hangs on by name, and the strip over the whole mix is still left out.
    #[test]
    fn a_chosen_track_names_the_others() {
        let song = "track bass patch=init duck=0.5 duck_from=thump.BD\nC2:4\ntrack thump kit=909 gain=0\nBD:1\n\
                    track zither patch=init\nC4:4\nbus quartet tracks=zither\nbus mix gain=0.5\n";
        let song = crate::song::parse_song_text(song).unwrap();
        let f = folder(&song, "test", None, Some(&[1])).unwrap();
        assert!(f.json.contains(r#""leftOut": ["duck 0.5", "ducks under thump"]"#), "{}", f.json);
        assert!(f.json.contains(r#""leftOut": ["mix: a bus, gain 0.5"#), "{}", f.json);
        assert!(!f.json.contains("zither") && !f.json.contains("quartet"), "{}", f.json);
        assert_eq!((f.presets.len(), f.audio.len()), (1, 0));
    }

    /// A track with a worn tape is sent everything a little early. In the folder its knobs move where they are written,
    /// as its notes do.
    #[test]
    fn a_worn_track_moves_on_the_beat() {
        let lane = |wow: &str| {
            let text = format!("track a patch=init{wow}\nR:4 C4:4\nautomate a.cutoff\n400 R:4 4000:2\n");
            let song = crate::song::parse_song_text(&text).unwrap();
            let mut v = voice(&Score::of(&song, 8 * 960), &host_params::param_defs(), 1, false).unwrap();
            v.lanes.remove(0).points
        };
        let plain = lane("");
        assert!(plain.iter().any(|p| (3839..3900).contains(&p.0)), "{plain:?}");
        assert_eq!(lane(" wow=1 flutter=1"), plain);
    }

    /// `noise` is one generator behind the whole mix. A patch that turns it up plays without it on a song's track, and
    /// so does its preset. A voice's own noise is in the preset.
    #[test]
    fn a_patch_leaves_the_shared_noise_out_in_both() {
        let text = std::fs::read_to_string("patches/bocuma.patch").unwrap();
        let quiet = text.replace("\nnoise 0.1", "\nnoise 0");
        assert_ne!(text, quiet);
        let sound = |text: &str| crate::patch::serialize(&crate::song::params_from_patch(text).unwrap());
        assert_eq!(sound(&text), sound(&quiet));
        let song = crate::song::parse_song_text("track a patch=bocuma\nset a.noise_osc=0.3\nC4:1\n").unwrap();
        let v = voice(&Score::of(&song, 960), &host_params::param_defs(), 1, false).unwrap();
        assert_eq!((knob(&v, "noise"), knob(&v, "noise_osc")), (0.0, 0.3));
    }

    /// A pitch that stands still is on no wheel, and the plug-in has no knob for it.
    #[test]
    fn a_tuned_track_says_so() {
        let song = crate::song::parse_song_text("track a patch=init\nset a.pitch_shift=-3\nC4:1\n").unwrap();
        let json = folder(&song, "test", None, None).unwrap().json;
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
        // (two bars of 5/4 at 120)
        let f = folder(&song(), "a \"test\"", Some(5.0), None).unwrap();
        assert_eq!(f.presets.len(), 1);
        assert_eq!(f.presets[0].0, "sounds/a -test- pad.aupreset");
        assert_eq!(f.audio, ["drums"]);
        for part in [
            r#""name": "a \"test\"", "bars": 2, "midi": "song.mid""#,
            r#""name": "pad", "notes": true"#,
            r#""Filter Cutoff": "420 Hz""#,
            r#""start": 420, "points": [[0, 420]"#,
            r#""name": "drums (audio)", "audio": "audio/drums.wav""#,
            r#""room": { "plugIn": { "type": "aumu", "subtype": "#,
            r#""knobs": { "Reverb Mix": "20%", "Volume": "50%" }, "lanes": ["#,
            r#""knob": "Reverb Mix", "id": "reverb_wet", "unit": "%", "start": 20, "points": [[0, 20]"#,
            r#""leftOut": ["late: no notes before the end", "mute: silent, its gain is 0", "reverb_wet 0.2, moves", "volume 0.5"]"#,
        ] {
            assert!(f.json.contains(part), "{part} is not in\n{}", f.json);
        }
        // The kit is a recording there: its notes would play it twice
        let midi = midly::Smf::parse(&f.midi).unwrap();
        assert_eq!(midi.tracks.len(), 2, "the tempo's track and the pad's");
    }
}
