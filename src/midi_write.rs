// src/midi_write.rs
//
// A song as a Standard MIDI File: `patina --play x.song --export-midi out.mid`,
// for a DAW or a notation program. midi_file.rs reads what this writes.
//
// Format 1, 960 ticks to a quarter note. The first track has the tempo, the
// meters and a marker for every section; then every song track has one of its
// own, with its name and its notes where Patina plays them (swing, shifts and
// the gate are in the song's events already). Kits are on channel 10, as they
// are when Patina reads a file, everything else on channel 1: a DAW gives each
// track an instrument.
//
// The pedal goes along as controller 64, and `pitch_shift` as the pitch wheel,
// whose range is in the file (registered parameter 0). A bend or a detuned
// note uses the wheel too, as far as one wheel can: it moves every note of
// its track. What does not fit is said in words (`MidiTrack::left_out`), and
// so are the parts of guitars and bowed strings, which Patina plays with
// hands on strings and not with notes.

use std::collections::HashMap;

use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, PitchBend, Smf, Timing, TrackEvent, TrackEventKind};

use crate::audition::Audition;
use crate::drums::kit_for_channel;
use crate::physical::instrument_for_channel;
use crate::sampler::slot_for_channel;
use crate::song::{EventKind, Param, Song, SongEvent};
use crate::voice_manager::{bus_for_channel, MIX_CHANNEL};
use crate::vox::VOX_CHANNEL;

pub const TICKS_PER_BEAT: u32 = 960;
/// A moving tempo is written in steps: how far they may put a place from
/// where Patina has it, in seconds.
const TEMPO_SLACK_S: f64 = 1e-4;
/// The wheel is sent again once the pitch is this far from where it stands,
/// in semitones.
const WHEEL_STEP: f32 = 0.005;
/// How often the wheel follows a note's bend, in seconds.
const BEND_STEP_S: f64 = 0.01;
/// The farthest Patina's own wheel bends, in semitones.
const WHEEL_REACH: f32 = 24.0;

/// A song as a MIDI file, and what became of its tracks.
pub struct MidiSong {
    pub bytes: Vec<u8>,
    /// Every track asked for, in the song's order (buses have no notes).
    pub tracks: Vec<MidiTrack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiTrack {
    pub name: String,
    /// The song's channel (`Song::tracks`), not the file's.
    pub channel: u16,
    /// How many notes are in the file. With none, the track is not in it.
    pub notes: usize,
    /// What is left out of it, in words. The knobs, the sound and the mix are
    /// not listed: no MIDI file has them.
    pub left_out: Vec<String>,
}

/// Write `song`, or the part of it that `--range`, `--solo` and `--mute` ask
/// for. A range chooses notes and does not move them: they keep their bars.
pub fn write(song: &Song, part: &Audition) -> Result<MidiSong, String> {
    let (heard, from, to) = part.part(song)?;
    let ticks = Ticks::of(song);
    let mut parts = read(song, &ticks, heard.as_deref());
    let (from, to) = (ticks.at(from), to.map_or(u32::MAX, |t| ticks.at(t)));
    for p in &mut parts {
        p.notes.retain(|n| (from..to).contains(&n.on));
    }
    // The last note ends a tick early: on a bar line it would give a DAW one
    // more, empty bar
    let last = parts.iter().flat_map(|p| &p.notes).map(|n| n.off).max().unwrap_or(1);
    let end = to.min(last).max(1);

    let mut sections: Vec<(&str, u32)> =
        song.clock.sections.iter().map(|(name, s)| (name.as_str(), beat_ticks(s.0))).collect();
    sections.sort_by_key(|s| (s.1, s.0));
    let mut first: Vec<Event<'_>> = Vec::new();
    for (beat, count, unit) in song.clock.bars.meters() {
        // (the click falls on the meter's own unit; a MIDI clock is 1/24 of a quarter)
        let meter = MetaMessage::TimeSignature(count as u8, unit.trailing_zeros() as u8, (96 / unit) as u8, 8);
        first.push((beat_ticks(beat), SET, TrackEventKind::Meta(meter)));
    }
    for (tick, us) in ticks.tempos() {
        first.push((tick, SET, TrackEventKind::Meta(MetaMessage::Tempo(u24::from(us)))));
    }
    for (name, tick) in &sections {
        first.push((*tick, SET, TrackEventKind::Meta(MetaMessage::Marker(name.as_bytes()))));
    }
    first.retain(|e| e.0 < to);

    let wheels: Vec<Vec<(u32, f32)>> = parts.iter_mut().map(|p| p.wheel(&ticks)).collect();
    let mut bytes = Vec::new();
    {
        let timing = Timing::Metrical(u15::from(TICKS_PER_BEAT as u16));
        let mut file = Smf::new(Header::new(Format::Parallel, timing));
        file.tracks.push(in_deltas(first));
        for (p, wheel) in parts.iter().zip(&wheels).filter(|(p, _)| !p.notes.is_empty()) {
            file.tracks.push(in_deltas(p.events(wheel, to, end)));
        }
        file.write_std(&mut bytes).map_err(|e| format!("the MIDI file could not be written: {e}"))?;
    }
    let tracks = parts
        .into_iter()
        .map(|p| MidiTrack { name: p.name, channel: p.channel, notes: p.notes.len(), left_out: p.left_out })
        .collect();
    Ok(MidiSong { bytes, tracks })
}

/// `--export-midi`: write the file, and say what is not in it.
pub fn export(song: &Song, part: &Audition, path: &str) -> Result<(), String> {
    let midi = write(song, part)?;
    std::fs::write(path, &midi.bytes).map_err(|e| format!("could not write '{path}': {e}"))?;
    let written = midi.tracks.iter().filter(|t| t.notes > 0);
    println!(
        "Wrote {path} ({} tracks, {} notes)",
        written.clone().count(),
        written.map(|t| t.notes).sum::<usize>()
    );
    for t in &midi.tracks {
        for what in &t.left_out {
            println!("  {}: left out {what}", t.name);
        }
    }
    println!("A MIDI file has no sounds, no mix and none of Patina's knobs.");
    let moving = moving(song, &midi.tracks);
    if !moving.is_empty() {
        println!("These move in the song and stand still in the file:");
        for (track, knobs) in moving {
            println!("  {track}: {}", knobs.join(", "));
        }
    }
    Ok(())
}

/// The knobs a song moves while it plays, for each of `tracks`, and then for
/// the whole mix; without those that `write` turns into the wheel or the pedal.
fn moving(song: &Song, tracks: &[MidiTrack]) -> Vec<(String, Vec<&'static str>)> {
    // (channel, knob) -> where it first stood, and whether it left there
    let mut knobs: Vec<(u16, Param, f32, bool)> = Vec::new();
    let mut at: HashMap<(u16, usize), usize> = HashMap::new();
    for e in &song.events {
        if let EventKind::Param { param, value, channel } = e.kind {
            let i = *at.entry((channel, param as usize)).or_insert_with(|| {
                knobs.push((channel, param, value, false));
                knobs.len() - 1
            });
            knobs[i].3 |= knobs[i].2 != value;
        }
    }
    let written = |channel: u16, param: Param| match param {
        Param::PitchShift => is_card(channel),
        Param::PnoPedal | Param::SustainPedal | Param::PitchBendSemis => true,
        _ => false,
    };
    let list = |channel: u16| -> Vec<&'static str> {
        let moves = |k: &&(u16, Param, f32, bool)| k.0 == channel && k.3 && !written(k.0, k.1);
        knobs.iter().filter(moves).map(|k| k.1.name()).collect()
    };
    let named = tracks.iter().map(|t| (t.name.clone(), t.channel)).chain([("the whole mix".to_string(), 0)]);
    named.map(|(name, channel)| (name, list(channel))).filter(|t| !t.1.is_empty()).collect()
}

/// A place in seconds as ticks from bar 1, through the song's tempo.
pub struct Ticks {
    /// (seconds, beat, beats per minute) wherever the tempo changes.
    clocks: Vec<(f64, f64, f64)>,
}

impl Ticks {
    pub fn of(song: &Song) -> Self {
        let mut clocks: Vec<(f64, f64, f64)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Clock { beat, bpm } => Some((e.time, beat, bpm)),
                _ => None,
            })
            .collect();
        // (a .mid file in timecode has no beats: any tempo will do)
        if clocks.first().map_or(true, |c| c.0 > 0.0) {
            clocks.insert(0, (0.0, 0.0, 120.0));
        }
        Self { clocks }
    }

    pub fn at(&self, seconds: f64) -> u32 {
        let i = self.clocks.partition_point(|c| c.0 <= seconds).max(1) - 1;
        let (time, beat, bpm) = self.clocks[i];
        beat_ticks(beat + (seconds - time) * bpm / 60.0)
    }

    /// The tempo as (tick, microseconds a beat). A glide has a clock at every
    /// 32nd of a beat; a step here covers as many of them as it can.
    fn tempos(&self) -> Vec<(u32, u32)> {
        let c = &self.clocks;
        let mut out: Vec<(u32, u32)> = Vec::new();
        let mut step = |beat: f64, seconds_a_beat: f64| {
            // (three bytes: nothing slower than 3.6 beats a minute)
            let us = (seconds_a_beat * 1e6).round().clamp(1.0, 0xFF_FFFF as f64) as u32;
            if out.last().map_or(true, |o| o.1 != us) {
                out.push((beat_ticks(beat), us));
            }
        };
        let mut i = 0;
        while i + 1 < c.len() {
            // From clock i in a straight line to a later one: the steepest and
            // the flattest line that pass every clock between closely enough
            let (mut low, mut high) = (0.0f64, f64::INFINITY);
            let mut to = i + 1;
            for j in i + 1..c.len() {
                let (seconds, beats) = (c[j].0 - c[i].0, c[j].1 - c[i].1);
                if (low..=high).contains(&(seconds / beats)) {
                    to = j;
                }
                low = low.max((seconds - TEMPO_SLACK_S) / beats);
                high = high.min((seconds + TEMPO_SLACK_S) / beats);
                if low > high {
                    break;
                }
            }
            step(c[i].1, (c[to].0 - c[i].0) / (c[to].1 - c[i].1));
            i = to;
        }
        step(c[i].1, 60.0 / c[i].2);
        out
    }
}

fn beat_ticks(beat: f64) -> u32 {
    (beat * TICKS_PER_BEAT as f64).round().max(0.0) as u32
}

/// (tick, order on that tick, what)
type Event<'a> = (u32, u8, TrackEventKind<'a>);
/// On one tick, notes end first, then the wheel, the pedal and the tempo are
/// set, then notes begin.
const OFF: u8 = 0;
const SET: u8 = 1;
const ON: u8 = 2;

/// One track of the file, from places in ticks.
fn in_deltas(mut events: Vec<Event<'_>>) -> Vec<TrackEvent<'_>> {
    events.sort_by_key(|e| (e.0, e.1));
    let mut at = 0;
    let mut out: Vec<TrackEvent<'_>> = events
        .into_iter()
        .map(|(tick, _, kind)| {
            let delta = u28::from(tick - at);
            at = tick;
            TrackEvent { delta, kind }
        })
        .collect();
    out.push(TrackEvent { delta: u28::from(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
    out
}

/// One song track on its way into the file.
struct Part {
    name: String,
    channel: u16,
    /// In the order they begin.
    notes: Vec<Note>,
    /// The keys that are down, and the notes they hold.
    down: HashMap<u8, usize>,
    /// Cents the next note on a key is away from it.
    tuned: HashMap<u8, f32>,
    /// `pitch_shift`, and the shape of a bend, where the song has them now.
    shift: f32,
    curve: f32,
    /// The pitch of the whole track from a tick on, in semitones.
    lane: Vec<(u32, f32)>,
    /// The pedal from a tick on, 0 to 127.
    pedal: Vec<(u32, u8)>,
    left_out: Vec<String>,
}

#[derive(Clone, Copy)]
struct Note {
    key: u8,
    velocity: u8,
    on: u32,
    off: u32,
    own: Own,
}

/// What a note's pitch does that its key does not say.
#[derive(Clone, Copy, Default, PartialEq)]
struct Own {
    cents: f32,
    bend: Option<Bend>,
}

#[derive(Clone, Copy, PartialEq)]
struct Bend {
    semitones: f32,
    /// Seconds: when it begins and how long it takes.
    from: f64,
    takes: f64,
    /// The exponent of its shape (`voice::curve_power`).
    power: f32,
}

/// Whether a channel is played by the voice cards.
fn is_card(channel: u16) -> bool {
    kit_for_channel(channel).is_none()
        && slot_for_channel(channel).is_none()
        && instrument_for_channel(channel).is_none()
}

/// The song's tracks as they stand in its events.
fn read(song: &Song, ticks: &Ticks, heard: Option<&[u16]>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut at: HashMap<u16, usize> = HashMap::new();
    for (name, channel) in &song.tracks {
        let bus = bus_for_channel(*channel).is_some() || *channel == MIX_CHANNEL;
        if bus || heard.is_some_and(|h| !h.contains(channel)) {
            continue;
        }
        if let Some(&i) = at.get(channel) {
            parts[i].left_out.push(format!("a track for {name}, which plays on this kit: its hits are in here"));
            continue;
        }
        at.insert(*channel, parts.len());
        // (a patch can bring a shift of its own)
        let patch = (*channel as usize).checked_sub(1).and_then(|i| song.channels.get(i));
        let shift = patch.map_or(0.0, |p| p.pitch_shift);
        parts.push(Part {
            name: name.clone(),
            channel: *channel,
            notes: Vec::new(),
            down: HashMap::new(),
            tuned: HashMap::new(),
            shift,
            curve: patch.map_or(0.0, |p| p.bend_curve),
            lane: vec![(0, shift)],
            pedal: Vec::new(),
            left_out: Vec::new(),
        });
    }

    // Per part: strokes of hands on strings, sung syllables, slices played
    // some other way than straight, and slices past the last key
    let (mut strokes, mut syllables) = (vec![0usize; parts.len()], 0usize);
    let (mut altered, mut past) = (vec![0usize; parts.len()], vec![0usize; parts.len()]);
    let mut wheel = 0.0f32;
    for e in &song.events {
        let tick = ticks.at(e.at());
        match &e.kind {
            EventKind::NoteOn { note, velocity, channel } => {
                if let Some(&i) = at.get(channel) {
                    parts[i].strike(*note, *velocity, tick);
                }
            }
            EventKind::NoteOff { note, channel } => {
                if let Some(&i) = at.get(channel) {
                    parts[i].let_go(*note, tick);
                }
            }
            EventKind::Tune { note, channel, cents } => {
                if let Some(&i) = at.get(channel) {
                    parts[i].tuned.insert(*note, *cents);
                }
            }
            EventKind::Bend { note, channel, semitones, seconds } => {
                if let Some(p) = at.get(channel).map(|&i| &mut parts[i]) {
                    let power = crate::voice::curve_power(p.curve);
                    if let Some(&n) = p.down.get(note).filter(|_| *semitones != 0.0) {
                        p.notes[n].own.bend =
                            Some(Bend { semitones: *semitones, from: e.time, takes: *seconds, power });
                    }
                }
            }
            EventKind::SliceOn { channel, hit } => {
                if let Some(&i) = at.get(channel) {
                    if hit.slice < 128 {
                        parts[i].strike(hit.note, hit.velocity, tick);
                    } else {
                        past[i] += 1;
                    }
                    if hit.reverse || hit.semis != 0.0 || hit.gain != 1.0 || hit.pan != 0.0 {
                        altered[i] += 1;
                    }
                }
            }
            EventKind::Param { param, value, channel } => match param {
                // One wheel and one pedal for all the cards
                Param::PitchBendSemis => {
                    wheel = *value;
                    for p in parts.iter_mut().filter(|p| is_card(p.channel)) {
                        p.lane.push((tick, p.shift + wheel));
                    }
                }
                Param::SustainPedal => {
                    for p in parts.iter_mut().filter(|p| is_card(p.channel)) {
                        p.press(tick, *value);
                    }
                }
                Param::PnoPedal | Param::PitchShift | Param::BendCurve => {
                    if let Some(p) = at.get(channel).map(|&i| &mut parts[i]) {
                        match param {
                            Param::PnoPedal => p.press(tick, *value),
                            Param::BendCurve => p.curve = *value,
                            _ if is_card(*channel) => {
                                p.shift = *value;
                                p.lane.push((tick, p.shift + wheel));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
            EventKind::VoxLead { .. } => syllables += 1,
            EventKind::Guitar { channel, .. } | EventKind::Violin { channel, .. } => {
                if let Some(&i) = at.get(channel) {
                    strokes[i] += 1;
                }
            }
            EventKind::Clock { .. } | EventKind::DuckHit { .. } => {}
        }
    }

    // What is still down ends with the song
    let end = ticks.at(song.events.iter().map(SongEvent::at).fold(0.0, f64::max));
    for (i, p) in parts.iter_mut().enumerate() {
        for (_, n) in p.down.drain() {
            p.notes[n].off = end;
        }
        for n in &mut p.notes {
            n.off = n.off.max(n.on + 1);
        }
        if strokes[i] > 0 {
            p.left_out.push("its part, played with hands on strings, which are not notes".into());
        }
        p.leave_out(altered[i], "slices reversed, transposed, louder or panned, which the file has straight");
        p.leave_out(past[i], "slices with numbers past 127, where MIDI has no keys");
        p.leave_out(if p.channel == VOX_CHANNEL { syllables } else { 0 }, "sung syllables");
    }
    parts
}

impl Part {
    fn strike(&mut self, key: u8, velocity: f32, tick: u32) {
        // (a drum of a .mid file never lets go)
        self.let_go(key, tick);
        self.down.insert(key, self.notes.len());
        self.notes.push(Note {
            key,
            // a velocity of 0 would be the end of a note
            velocity: (velocity * 127.0).round().clamp(1.0, 127.0) as u8,
            on: tick,
            off: tick,
            own: Own { cents: self.tuned.remove(&key).unwrap_or(0.0), bend: None },
        });
    }

    fn let_go(&mut self, key: u8, tick: u32) {
        if let Some(n) = self.down.remove(&key) {
            self.notes[n].off = tick;
        }
    }

    fn press(&mut self, tick: u32, value: f32) {
        let value = (value * 127.0).round().clamp(0.0, 127.0) as u8;
        if self.pedal.last().map_or(0, |p| p.1) != value {
            self.pedal.push((tick, value));
        }
    }

    fn leave_out(&mut self, count: usize, what: &str) {
        if count > 0 {
            self.left_out.push(format!("{what}: {count}"));
        }
    }

    /// Where the wheel goes, in semitones: the track's lane, and what its
    /// notes do on their own where they agree.
    fn wheel(&mut self, ticks: &Ticks) -> Vec<(u32, f32)> {
        let agree = in_agreement(&self.notes);
        let mut own: Vec<(u32, f32)> = Vec::new();
        for (n, &agrees) in self.notes.iter().zip(&agree) {
            let Own { cents, bend } = if agrees { n.own } else { Own::default() };
            own.push((n.on, cents / 100.0));
            if let Some(b) = bend {
                let steps = (b.takes / BEND_STEP_S).ceil().max(1.0) as usize;
                own.extend((1..=steps).map(|k| {
                    let x = k as f64 / steps as f64;
                    let moved = 1.0 - (1.0 - x as f32).powf(b.power);
                    (ticks.at(b.from + b.takes * x), cents / 100.0 + b.semitones * moved)
                }));
            }
        }
        // (stable: where one note's bend arrives and the next begins, the next counts)
        own.sort_by_key(|o| o.0);

        let (mut lane, mut own) = (self.lane.iter().peekable(), own.iter().peekable());
        let (mut track, mut note, mut stands) = (0.0f32, 0.0f32, 0.0f32);
        let mut out: Vec<(u32, f32)> = Vec::new();
        while let Some(tick) = [lane.peek().map(|l| l.0), own.peek().map(|o| o.0)].into_iter().flatten().min() {
            while let Some(l) = lane.next_if(|l| l.0 == tick) {
                track = l.1;
            }
            while let Some(o) = own.next_if(|o| o.0 == tick) {
                note = o.1;
            }
            if (track + note - stands).abs() >= WHEEL_STEP {
                stands = track + note;
                out.push((tick, stands));
            }
        }

        let alone = |is: fn(&Own) -> bool| {
            self.notes.iter().zip(&agree).filter(|(n, agrees)| !**agrees && is(&n.own)).count()
        };
        let (bends, detuned) = (alone(|o| o.bend.is_some()), alone(|o| o.cents != 0.0));
        self.leave_out(bends, "bends of one note among others, which one wheel would all move");
        self.leave_out(detuned, "tunings of one note among others, which are on the nearest key now");
        if reach(&out) > WHEEL_REACH {
            self.left_out.push(format!(
                "pitches past {WHEEL_REACH} semitones from the key, where Patina's own wheel ends (up to {})",
                reach(&out)
            ));
        }
        out
    }

    /// The track in the file: its controllers up to `to`, no note past `end`.
    fn events(&self, wheel: &[(u32, f32)], to: u32, end: u32) -> Vec<Event<'_>> {
        let drums = kit_for_channel(self.channel).is_some();
        let channel = u4::from(if drums { 9 } else { 0 });
        let play = |message| TrackEventKind::Midi { channel, message };
        let set = |controller: u8, value: u8| {
            play(MidiMessage::Controller { controller: u7::from(controller), value: u7::from(value) })
        };
        let mut out: Vec<Event<'_>> =
            vec![(0, OFF, TrackEventKind::Meta(MetaMessage::TrackName(self.name.as_bytes())))];
        let range = reach(wheel).clamp(2.0, 127.0);
        if !wheel.is_empty() {
            // Registered parameter 0 is the wheel's range, in semitones and
            // cents; then none, so that nothing sent later can change it
            let range = [(101, 0), (100, 0), (6, range as u8), (38, 0), (101, 127), (100, 127)];
            out.extend(range.map(|(controller, value)| (0, SET, set(controller, value))));
        }
        for &(tick, semitones) in wheel.iter().filter(|w| w.0 < to) {
            let bend = PitchBend::from_int((semitones / range * 8192.0).round() as i16);
            out.push((tick, SET, play(MidiMessage::PitchBend { bend })));
        }
        out.extend(self.pedal.iter().filter(|p| p.0 < to).map(|&(tick, value)| (tick, SET, set(64, value))));
        for n in &self.notes {
            let (key, off) = (u7::from(n.key), n.off.min(end - 1).max(n.on + 1));
            out.push((n.on, ON, play(MidiMessage::NoteOn { key, vel: u7::from(n.velocity) })));
            out.push((off, OFF, play(MidiMessage::NoteOff { key, vel: u7::from(64) })));
        }
        out
    }
}

/// The range a wheel needs, in whole semitones.
fn reach(wheel: &[(u32, f32)]) -> f32 {
    wheel.iter().map(|w| w.1.abs()).fold(0.0, f32::max).ceil()
}

/// Which notes the wheel can follow: those whose neighbours, sounding at the
/// same time, all want the same of it, and theirs too.
fn in_agreement(notes: &[Note]) -> Vec<bool> {
    let mut agree = vec![true; notes.len()];
    if notes.iter().all(|n| n.own == Own::default()) {
        return agree;
    }
    loop {
        let mut settled = true;
        for i in 0..notes.len() {
            for j in (i + 1..notes.len()).take_while(|&j| notes[j].on < notes[i].off) {
                let same = notes[i].own == notes[j].own && agree[i] == agree[j];
                if !same && (agree[i] || agree[j]) {
                    (agree[i], agree[j]) = (false, false);
                    settled = false;
                }
            }
        }
        if settled {
            return agree;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse_song_text;
    use crate::voice_manager::ParamValues;

    fn song(text: &str) -> Song {
        parse_song_text(text).unwrap_or_else(|e| panic!("{e}"))
    }

    fn whole(song: &Song) -> MidiSong {
        write(song, &Audition::default()).unwrap()
    }

    /// What the track called `name` ("" is the first one) has on which tick.
    fn track<'a>(file: &Smf<'a>, name: &str) -> Vec<(u32, TrackEventKind<'a>)> {
        let is = |e: &TrackEvent<'_>| {
            matches!(e.kind, TrackEventKind::Meta(MetaMessage::TrackName(n)) if n == name.as_bytes())
        };
        let track = match name {
            "" => &file.tracks[0],
            _ => file.tracks.iter().find(|t| t.iter().any(is)).unwrap_or_else(|| panic!("no track {name}")),
        };
        let mut tick = 0;
        let placed = track.iter().map(|e| {
            tick += e.delta.as_int();
            (tick, e.kind)
        });
        placed.collect()
    }

    /// One track of `midi` and its tempo, read by midi_file.rs.
    fn read_back(midi: &MidiSong, name: &str) -> Song {
        let all = Smf::parse(&midi.bytes).unwrap();
        let mut one = Smf::new(all.header);
        for part in ["", name] {
            one.tracks.push(in_deltas(track(&all, part).into_iter().map(|(t, k)| (t, SET, k)).collect()));
        }
        let mut bytes = Vec::new();
        one.write_std(&mut bytes).unwrap();
        crate::midi_file::parse_midi(&bytes, ParamValues::default()).unwrap()
    }

    /// (key, velocity, first second, last second) of the notes on `channel`;
    /// of a drum only its hit counts.
    fn notes(song: &Song, channel: u16) -> Vec<(u8, f32, f64, f64)> {
        let mut out: Vec<(u8, f32, f64, f64)> = Vec::new();
        for e in &song.events {
            match e.kind {
                EventKind::NoteOn { note, velocity, channel: c } if c == channel => {
                    out.push((note, velocity, e.time, f64::NAN))
                }
                EventKind::NoteOff { note, channel: c } if c == channel && kit_for_channel(c).is_none() => {
                    out.iter_mut().find(|n| n.0 == note && n.3.is_nan()).unwrap().3 = e.time
                }
                _ => {}
            }
        }
        out
    }

    /// `--export-midi` and `--play x.mid` are each other's way back: every
    /// note is on its place, as long and as loud, with swing, through a tempo
    /// that moves and jumps, in 7/4 and past a change of meter.
    #[test]
    fn a_song_comes_back_from_its_midi_file() {
        let song = song(
            "bpm 100\nmeter 7/4\nmeter 5/8 from m4\ngate 0.9\n\
             automate bpm\n100 R:5 143:6@smooth R:3 90\n\
             track lead swing=0.62\n\
             (C4:0.25 D4:0.25@0.31 E4:0.25 F4:0.25@0.02)x4 G4:0.333 A4:0.333@1 B4:0.334 C5:2 |\n\
             ([C4 E4 G4]:0.75~+0.02 C4:0.25)x5 D4:2@0.77 | C4:0.25 C4:0.25 C4:0.25 C4:6.25 | C4:2.5 |\n\
             track bass\nC2:3.5 C2:3.5 | G1:7 | F#1:7 | C2:2.5@0.6 |\n\
             track hum piano=felt\n[C3 G3]:7@0.4 | [D3 A3]:7@0.4\n\
             track kit kit=909\nBD=x...x...x..x.x..x.x.x...x\n",
        );
        let midi = whole(&song);
        let ticks = Ticks::of(&song);
        assert!(midi.tracks.iter().all(|t| t.left_out.is_empty()), "{:?}", midi.tracks);
        for t in &midi.tracks {
            let back = read_back(&midi, &t.name);
            let (want, got) = (notes(&song, t.channel), notes(&back, back.tracks[0].1));
            assert!(want.len() >= 4 && want.len() == t.notes, "{}: {} notes", t.name, want.len());
            assert_eq!(want.len(), got.len(), "{}", t.name);
            let back_ticks = Ticks::of(&back);
            for (w, g) in want.iter().zip(&got) {
                assert_eq!((w.0, ticks.at(w.2)), (g.0, back_ticks.at(g.2)), "{}: {w:?} came back as {g:?}", t.name);
                assert!((w.1 - g.1).abs() <= 0.5 / 127.0 + 1e-6, "{}: {w:?} is as loud as {g:?}", t.name);
                // half a tick at 90, and the steps of the tempo
                assert!((w.2 - g.2).abs() < 5e-4, "{}: {w:?} is at {g:?}", t.name);
                if !w.3.is_nan() {
                    // (the last note of the song gives a tick away)
                    let early = ticks.at(w.3) - back_ticks.at(g.3);
                    assert!(early <= 1 && (w.3 - g.3).abs() < 1.3e-3, "{}: {w:?} is as long as {g:?}", t.name);
                }
            }
        }
    }

    /// A slow glide is a few steps in the file and not one for every 32nd of
    /// a beat, and no beat is off its place; a steady song has one tempo.
    #[test]
    fn a_glide_is_written_in_few_steps() {
        let tempos = |midi: &MidiSong| -> Vec<(u32, u32)> {
            let first = track(&Smf::parse(&midi.bytes).unwrap(), "");
            let tempo = |e: &(u32, TrackEventKind<'_>)| match e.1 {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) => Some((e.0, us.as_int())),
                _ => None,
            };
            first.iter().filter_map(tempo).collect()
        };
        assert_eq!(tempos(&whole(&song("bpm 156\ntrack a\nC4:4 C4:4\n"))), [(0, 384_615)]);
        let jump = song("bpm 100\nautomate bpm\n100 >8 125\ntrack a\n(C4:4)x4\n");
        let steps = tempos(&whole(&jump));
        assert_eq!((steps[0], *steps.last().unwrap()), ((0, 600_000), (8 * 960, 480_000)));

        let glide = song("bpm 146\nautomate bpm\n146 R:4 156:28@smooth\ntrack a\n(C4:0.25)x160\n");
        let midi = whole(&glide);
        let steps = tempos(&midi).len();
        assert!((10..60).contains(&steps), "{steps} steps");
        let (want, got) = (notes(&glide, 1), notes(&read_back(&midi, "a"), 1));
        assert_eq!(want.len(), 160);
        let worst = want.iter().zip(&got).map(|(w, g)| (w.2 - g.2).abs()).fold(0.0, f64::max);
        // (these are on whole ticks; MIDI's whole microseconds add up a little)
        assert!(worst < 1.5e-4, "a note is {worst} s off");
    }

    #[test]
    fn meters_and_sections_are_on_the_first_track() {
        let song = song(
            "meter 7/8\nmeter 4/4 from m3\nsection CHORUS m3..m5\nsection VERSE m1..m3\ntrack a\nC4:7 C4:8\n",
        );
        let midi = whole(&song);
        let first = track(&Smf::parse(&midi.bytes).unwrap(), "");
        let meta: Vec<(u32, MetaMessage)> = first
            .iter()
            .filter_map(|&(tick, kind)| match kind {
                TrackEventKind::Meta(m @ (MetaMessage::TimeSignature(..) | MetaMessage::Marker(_))) => Some((tick, m)),
                _ => None,
            })
            .collect();
        let want = [
            (0, MetaMessage::TimeSignature(7, 3, 12, 8)),
            (0, MetaMessage::Marker(b"VERSE")),
            (7 * 960, MetaMessage::TimeSignature(4, 2, 24, 8)),
            (7 * 960, MetaMessage::Marker(b"CHORUS")),
        ];
        assert_eq!(meta, want);
    }

    /// A range picks notes and leaves them on their bars; what still sounds
    /// at its end stops a tick before.
    #[test]
    fn a_range_and_a_solo_choose_what_is_written() {
        let song = song(
            "gate 1\nsection A 0..4\nsection REEL 8..12\ntrack a\nC4:4 D4:6 E4:2\ntrack b\nC2:12\n\
             track c kit=909\nBD=x\ntrack d kit=c\nSD=x\n",
        );
        let on_off = |midi: &MidiSong, name: &str| -> Vec<(u32, bool, u8)> {
            let file = Smf::parse(&midi.bytes).unwrap();
            let note = |e: &(u32, TrackEventKind<'_>)| match e.1 {
                TrackEventKind::Midi { message: MidiMessage::NoteOn { key, .. }, .. } => Some((e.0, true, key.as_int())),
                TrackEventKind::Midi { message: MidiMessage::NoteOff { key, .. }, .. } => Some((e.0, false, key.as_int())),
                _ => None,
            };
            track(&file, name).iter().filter_map(note).collect()
        };
        let all = whole(&song);
        let last = 12 * 960 - 1;
        assert_eq!(on_off(&all, "b"), [(0, true, 36), (last, false, 36)]);
        assert_eq!(on_off(&all, "a")[5], (last, false, 64));
        // a kit of two tracks is one track, and the second name is not lost
        let names: Vec<(&str, usize)> = all.tracks.iter().map(|t| (t.name.as_str(), t.notes)).collect();
        assert_eq!(names, [("a", 3), ("b", 1), ("c", 2)]);
        assert!(all.tracks[2].left_out[0].contains("for d"), "{:?}", all.tracks[2]);

        let part = Audition { range: Some("4..8".into()), mute: vec!["c".into()], ..Default::default() };
        let part = write(&song, &part).unwrap();
        assert_eq!(on_off(&part, "a"), [(4 * 960, true, 62), (8 * 960 - 1, false, 62)]);
        let names: Vec<(&str, usize)> = part.tracks.iter().map(|t| (t.name.as_str(), t.notes)).collect();
        assert_eq!(names, [("a", 1), ("b", 0)]);
        let file = Smf::parse(&part.bytes).unwrap();
        assert_eq!(file.tracks.len(), 2, "a track without notes is not in the file");
        let reel = |e: &(u32, TrackEventKind<'_>)| e.1 == TrackEventKind::Meta(MetaMessage::Marker(b"REEL"));
        assert!(!track(&file, "").iter().any(reel), "a marker past the end of the range");
    }

    /// Where the wheel stands in what midi_file.rs reads: (tick, semitones).
    fn wheel(midi: &MidiSong, name: &str) -> Vec<(u32, f32)> {
        let back = read_back(midi, name);
        let ticks = Ticks::of(&back);
        let bend = |e: &SongEvent| match e.kind {
            EventKind::Param { param: Param::PitchBendSemis, value, .. } => Some((ticks.at(e.time), value)),
            _ => None,
        };
        back.events.iter().filter_map(bend).collect()
    }

    #[test]
    fn a_pitch_lane_becomes_the_wheel() {
        let midi = whole(&song("track a\nC4:4\nautomate a.pitch_shift\n0 >1 7 >2 -3.5\n"));
        let got = wheel(&midi, "a");
        assert_eq!(got.len(), 2, "{got:?}");
        for (g, w) in got.iter().zip([(960, 7.0), (1920, -3.5)]) {
            assert!(g.0 == w.0 && (g.1 - w.1).abs() < 0.002, "{got:?}");
        }
    }

    /// One wheel moves a whole chord, so it carries a bend that all notes
    /// share, and a lone detuned note; the next note is back in place. A bend
    /// of one note among others is said and not played.
    #[test]
    fn a_bend_goes_as_far_as_one_wheel_can() {
        let midi = whole(&song("gate 1\ntrack a\n[C4 E4]:2>-12 G4:1 A4+30c:1 C4:1\n"));
        assert!(midi.tracks[0].left_out.is_empty(), "{:?}", midi.tracks[0]);
        let got = wheel(&midi, "a");
        let at = |tick: u32| got.iter().rev().find(|w| w.0 <= tick).map_or(0.0, |w| w.1);
        for (tick, semitones) in [(0, 0.0), (960, -6.0), (1919, -12.0), (1920, 0.0), (2880, 0.3), (3840, 0.0)] {
            // (a bend is followed every 10 ms: here an eighth of a semitone)
            assert!((at(tick) - semitones).abs() < 0.13, "{} at {tick}, not {semitones}", at(tick));
        }

        let midi = whole(&song("track a\n[C4>D4 G4]:2 [C4+20c E4-14c]:1 [C4 E4]:1\n"));
        assert!(wheel(&midi, "a").is_empty());
        let said = &midi.tracks[0].left_out;
        assert!(said[0].starts_with("bends") && said[0].ends_with(": 1"), "{said:?}");
        assert!(said[1].starts_with("tunings") && said[1].ends_with(": 2"), "{said:?}");
    }

    #[test]
    fn a_piano_brings_its_pedal() {
        let midi = whole(&song("track p piano=felt\nC4:4\nautomate p.pno_pedal\n1 >2 0\n"));
        let pedal: Vec<(u32, f32)> = read_back(&midi, "p")
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param { param: Param::SustainPedal, value, .. } => Some(((e.time * 1e3).round() as u32, value)),
                _ => None,
            })
            .collect();
        assert_eq!(pedal, [(0, 1.0), (1000, 0.0)]);
    }

    /// Hands on strings are no notes: the track is named and not in the file.
    #[test]
    fn a_guitar_is_said_to_be_missing() {
        let midi = whole(&song("track g guitar\nC:4 Am:4\ntrack a\nC4:4\n"));
        assert_eq!((midi.tracks[0].notes, midi.tracks[1].notes), (0, 1));
        assert!(midi.tracks[0].left_out[0].contains("hands on strings"), "{:?}", midi.tracks[0]);
        assert_eq!(Smf::parse(&midi.bytes).unwrap().tracks.len(), 2);
    }
}
