// src/midi_file.rs
//
// Standard MIDI File import: `patina --play tune.mid [--patch NAME]`. A .mid
// becomes an ordinary Song — the same timed NoteOn/NoteOff/Param events a
// .song file parses to — so live play, --render, --render-stems and
// --export-events all take MIDI files through song::load_song. The live-input
// conventions of src/midi_handler.rs carry over: GM channel 10 is the 909
// board (one-shots, no note-offs), a velocity-0 note-on is a note-off, CCs go
// through Param::from_cc, and the pitch wheel spans +/-2 semitones until the
// file says otherwise (registered parameter 0). The engine bends 24 at most:
// a file that goes further gets a warning.
//
// What is one player's live is one instrument's here: the wheels, volume (7),
// expression (11), pan (10), the sends (91, 93, 95), the pedal and the resets
// (120, 121, 123) are for the part of the band they are sent to, and no other.
// Where the live chart and General MIDI mean different things by a number, a
// file means General MIDI's: https://www.amei.or.jp/midistandardcommittee/Recommended_Practice/e/GM2-v12a.pdf

use std::collections::BTreeMap;

use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

use crate::song::{Curve, EventKind, Param, Song, SongEvent};
use crate::voice_manager::ParamValues;

/// GM channel 10, 0-indexed.
const GM_DRUMS: u8 = 9;

/// Read a .mid file; every melodic MIDI channel plays `patch`
/// (`NAME.patch`, looked for as a song's is), or Init when none is named.
pub fn load(path: &str, patch: Option<&str>) -> Result<Song, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("could not read MIDI file '{}': {}", path, e))?;
    let text = match patch {
        Some(name) => crate::patch::find(name, std::path::Path::new(path).parent())?,
        None => crate::patch::FACTORY[0].1.to_string(),
    };
    let mut voice = crate::song::params_from_patch(&text)?;
    let bus = if patch.is_some() { bus_settings(&text)? } else { Vec::new() };
    let wet = |e: &SongEvent| match e.kind {
        EventKind::Param { param: Param::ReverbWet, value, .. } => Some(value),
        _ => None,
    };
    voice.reverb_wet = bus.iter().find_map(wet).unwrap_or(ParamValues::default().reverb_wet);
    let mut song = parse_midi(&bytes, voice).map_err(|e| format!("MIDI file '{}': {}", path, e))?;
    song.events.splice(0..0, bus);
    for w in &song.warnings {
        eprintln!("warning: {w}");
    }
    Ok(song)
}

/// One named patch plays the whole file, so it is the whole instrument —
/// what clicking it on the panel does: the bus half (tape, rooms, chorus,
/// width, and the level that stages the voice into them) lands at the
/// downbeat along with the voice. Which half a parameter belongs to is the
/// song parser's own rule (`reaches_track`). Songs mix several patches and
/// keep their own level; a lone patch's volume IS the mix level, and
/// without it a single line reaches the chorus ~20 dB under a song's
/// level, where the BBD hiss is no longer under the program.
fn bus_settings(patch: &str) -> Result<Vec<SongEvent>, String> {
    Ok(crate::song::patch_lines(patch)?
        .into_iter()
        .filter(|&(p, _)| !p.reaches_track(1))
        .map(|(param, value)| SongEvent {
            time: 0.0,
            kind: EventKind::Param {
                param,
                value,
                channel: 0,
            },
        })
        .collect())
}

/// Parse SMF bytes (type 0 or 1) into a Song whose melodic parts (see `Band`)
/// each get a private song channel seeded with `voice`.
pub fn parse_midi(bytes: &[u8], voice: ParamValues) -> Result<Song, String> {
    let smf = Smf::parse(bytes).map_err(|e| format!("not a readable MIDI file: {}", e))?;
    if smf.header.format == Format::Sequential {
        return Err("type 2 (sequential) MIDI files are not supported".into());
    }

    // Merge every track into one absolute-tick stream. Tracks go in file
    // order and the sort is stable, so equal ticks keep file order: an off
    // written before a re-strike of the same key still lands first.
    let mut merged: Vec<Placed> = Vec::new();
    let mut tempos: Vec<(u64, u32)> = Vec::new();
    let mut end = 0;
    for (n, track) in smf.tracks.iter().enumerate() {
        let mut tick = 0u64;
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Midi { channel, message } => {
                    merged.push((tick, n, channel.as_int(), message))
                }
                TrackEventKind::Meta(MetaMessage::Tempo(us)) => tempos.push((tick, us.as_int())),
                _ => {}
            }
        }
        end = end.max(tick);
    }
    merged.sort_by_key(|e| e.0);
    let clock = TickClock::new(smf.header.timing, tempos)?;

    let mut band = Band::read(&merged, &voice);
    let mut events: Vec<SongEvent> = Vec::with_capacity(merged.len());
    let mut said: Vec<EventKind> = Vec::new();
    // The room is behind the whole mix. In a file that says how much of it a
    // channel has (91), every part goes there by itself, from the start, and
    // as far as before until it says otherwise.
    if merged.iter().any(|m| matches!(m.3, MidiMessage::Controller { controller, .. } if controller.as_int() == 91)) {
        said.push(EventKind::Param { param: Param::ReverbWet, value: 0.0, channel: 0 });
        for part in &mut band.parts {
            part.tell(Param::ReverbSend, voice.reverb_wet, &mut said);
        }
        events.extend(said.drain(..).map(|kind| SongEvent { time: 0.0, kind }));
    }
    for (tick, track, midi, message) in merged {
        let own = band.of.get(&(track, midi)).copied();
        for (i, part) in band.parts.iter_mut().enumerate() {
            if own.map_or(part.midi == midi, |own| own == i) {
                part.take(message, &mut said);
            }
        }
        let time = clock.seconds(tick);
        events.extend(said.drain(..).map(|kind| SongEvent { time, kind }));
    }
    // (a pedal that is never lifted holds until the file is over)
    for part in &mut band.parts {
        part.foot(false, &mut said);
    }
    let time = clock.seconds(end);
    events.extend(said.drain(..).map(|kind| SongEvent { time, kind }));

    // Once for the file, and not for every step of the wheel
    let mut warnings = Vec::new();
    let most = Param::PitchBendSemis.accepts().1;
    let bend = |e: &SongEvent| match e.kind {
        EventKind::Param { param: Param::PitchBendSemis, value, .. } => value.abs(),
        _ => 0.0,
    };
    let farthest = events.iter().map(bend).fold(0.0, f32::max);
    if farthest > most {
        warnings.push(format!("the pitch wheel bends by up to {farthest:.1} semitones, and patina stops at {most}"));
    }

    // The tempo goes to the engine too, before what is played on its tick.
    // (A change after the last event would only make the file longer.)
    let mut timed = Vec::with_capacity(events.len() + 1);
    let mut clocks = clock.song_clocks().peekable();
    for e in events {
        while let Some(c) = clocks.next_if(|c| c.time <= e.time) {
            timed.push(c);
        }
        timed.push(e);
    }

    Ok(Song {
        events: timed,
        tail_seconds: crate::song::DEFAULT_TAIL_SECONDS,
        channels: vec![voice; band.parts.iter().filter(|p| p.midi != GM_DRUMS).count()],
        vox_wav: None,
        vox_pitch: None,
        samplers: Vec::new(),
        tracks: band.parts.into_iter().map(|p| (p.name, p.channel)).collect(),
        mix: Default::default(),
        instruments: Vec::new(),
        warnings,
        bounces: Vec::new(),
        vocals: Vec::new(),
        recording_chain: None,
        clock: Default::default(),
        lead: Vec::new(),
        lead_s: 0.0,
        runs_on: false,
    })
}

/// A MIDI channel's pitch wheel.
#[derive(Clone, Copy)]
pub(crate) struct Wheel {
    /// Where it stands, -1..1.
    pub(crate) at: f32,
    /// Semitones it bends at either end.
    range: f32,
    /// The registered parameter (controllers 101 and 100) that data entry (6
    /// and 38) sets now. Number 0 is the wheel's range.
    entry: [u8; 2],
}

impl Default for Wheel {
    fn default() -> Self {
        Self { at: 0.0, range: 2.0, entry: [127; 2] }
    }
}

impl Wheel {
    /// Take a controller that is about the wheel's range; false: it is not.
    pub(crate) fn control(&mut self, controller: u8, value: u8) -> bool {
        match controller {
            101 => self.entry[0] = value,
            100 => self.entry[1] = value,
            // (a parameter of some maker's: data entry is not for the wheel)
            98 | 99 => self.entry = [127; 2],
            // semitones, then cents
            6 if self.entry == [0; 2] => self.range = value as f32,
            38 if self.entry == [0; 2] => self.range = self.range.floor() + value.min(99) as f32 / 100.0,
            _ => return false,
        }
        true
    }

    /// Reset all controllers: it stands in the middle. How far it bends stays.
    pub(crate) fn reset(&mut self) {
        *self = Self { range: self.range, ..Self::default() };
    }

    /// How far it bends the sound where it stands.
    pub(crate) fn semitones(&self) -> f32 {
        self.at * self.range
    }

}

/// A message of the file: its tick, its track, its MIDI channel.
type Placed = (u64, usize, u8, MidiMessage);

/// Who plays the file. In a file written for a General MIDI synth the channel
/// is the instrument, however many tracks it has. MuseScore writes a track for
/// each staff, so a piano has two on one channel: the program, the volume and
/// the pan are in the upper staff's only, and the pedal is in that of the staff
/// it is written under (its `exportmidi.cpp`, read at 8aeec8bc). A sequencer
/// puts all its tracks on channel 1 (Patina's own `--export-midi` does), and
/// there the track is the instrument. The first kind says which sound a channel
/// has: so a channel with one program is one part, and so is one without in a
/// file that names any (it is the piano). Where the file names none at all, or a
/// channel's tracks name different ones, each track is a part. Channel 10 is the
/// drum board.
struct Band {
    /// In the order they are first heard.
    parts: Vec<Part>,
    /// The part of every track that has notes, by track and MIDI channel. What
    /// other tracks send to a channel is for all of its parts.
    of: BTreeMap<(usize, u8), usize>,
}

impl Band {
    fn read(merged: &[Placed], voice: &ParamValues) -> Self {
        // the first program each track names for a channel (a drum track that
        // picks its kit says nothing about the others)
        let mut sounds: BTreeMap<(u8, usize), u8> = BTreeMap::new();
        for &(_, track, midi, message) in merged.iter().filter(|m| m.2 != GM_DRUMS) {
            if let MidiMessage::ProgramChange { program } = message {
                sounds.entry((midi, track)).or_insert(program.as_int());
            }
        }
        let is_one = |midi: u8| {
            let mut named = sounds.range((midi, 0)..=(midi, usize::MAX)).map(|s| *s.1);
            let first = named.next();
            midi == GM_DRUMS || first.map_or(!sounds.is_empty(), |first| named.all(|other| other == first))
        };
        let mut band = Band { parts: Vec::new(), of: BTreeMap::new() };
        let mut melodic = 0;
        for &(_, track, midi, message) in merged {
            let strikes = matches!(message, MidiMessage::NoteOn { vel, .. } if vel.as_int() > 0);
            if !strikes || band.of.contains_key(&(track, midi)) {
                continue;
            }
            let first = band.parts.iter().position(|p| p.midi == midi);
            let part = first.filter(|_| is_one(midi)).unwrap_or_else(|| {
                let (name, channel) = if midi == GM_DRUMS {
                    ("drums".to_string(), crate::drums::DRUM_CHANNEL)
                } else {
                    melodic += 1;
                    let name = match band.parts.iter().filter(|p| p.midi == midi).count() {
                        0 => format!("ch{}", midi + 1),
                        n => format!("ch{}-{}", midi + 1, n + 1),
                    };
                    (name, melodic)
                };
                band.parts.push(Part::new(midi, channel, name, *voice));
                band.parts.len() - 1
            });
            band.of.insert((track, midi), part);
        }
        band
    }
}

/// One instrument of the file, and what the file has done to it so far.
struct Part {
    midi: u8,
    /// The song channel it plays on: board 0 for the drums (as a .song's first
    /// `kit=909` track), a private one for every other part (like a bare
    /// `track` in a .song).
    channel: u16,
    name: String,
    /// The patch it plays, as the file finds it.
    voice: ParamValues,
    wheel: Wheel,
    volume: u8,
    expression: u8,
    pedal: bool,
    /// Portamento: its time (controller 5), and whether it is on (65).
    slide: (Option<u8>, bool),
    /// The keys that are down, and those let go that the pedal holds.
    down: [bool; 128],
    rings: [bool; 128],
    /// What the engine has been told, starting with how a channel starts.
    told: Vec<(Param, f32)>,
}

impl Part {
    fn new(midi: u8, channel: u16, name: String, voice: ParamValues) -> Self {
        let sound = (71..=77).chain([5]).filter_map(Param::from_cc);
        let mix = [
            (Param::TrackGain, 1.0),
            (Param::TrackPan, 0.0),
            (Param::ReverbSend, 0.0),
            (Param::ChorusSend, 0.0),
            (Param::SpringSend, 0.0),
            (Param::ModWheel, 0.0),
            (Param::PitchBendSemis, 0.0),
        ];
        Self {
            told: mix.into_iter().chain(sound.filter_map(|p| Some((p, p.read(&voice)?)))).collect(),
            midi,
            channel,
            name,
            voice,
            wheel: Wheel::default(),
            volume: 100,
            expression: 127,
            pedal: false,
            slide: (None, false),
            down: [false; 128],
            rings: [false; 128],
        }
    }

    /// One message for this part, and what the engine hears of it.
    fn take(&mut self, message: MidiMessage, out: &mut Vec<EventKind>) {
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                let note = key.as_int();
                // (struck again under the pedal, the old one makes way)
                if std::mem::take(&mut self.rings[note as usize]) {
                    out.push(self.off(note));
                }
                self.down[note as usize] = self.midi != GM_DRUMS;
                let velocity = vel.as_int() as f32 / 127.0;
                out.push(EventKind::NoteOn { note, velocity, channel: self.channel });
            }
            // MIDI spec: Note On with velocity 0 is a Note Off. Drum voices
            // are one-shots; the 909 trigger has no falling edge.
            MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                if self.midi != GM_DRUMS {
                    self.lift(key.as_int(), out);
                }
            }
            MidiMessage::Controller { controller, value } => {
                self.control(controller.as_int(), value.as_int(), out)
            }
            MidiMessage::PitchBend { bend } => {
                self.wheel.at = bend.as_f32();
                self.turn(out);
            }
            // Program changes are left to --patch: the file picks notes,
            // the player picks the voice.
            _ => {}
        }
    }

    fn control(&mut self, controller: u8, value: u8, out: &mut Vec<EventKind>) {
        let drums = self.midi == GM_DRUMS;
        let dial = value as f32 / 127.0;
        match controller {
            7 => {
                self.volume = value;
                self.tell(Param::TrackGain, self.level(), out);
            }
            11 => {
                self.expression = value;
                self.tell(Param::TrackGain, self.level(), out);
            }
            // (64 is the middle, and both 0 and 1 are the left end)
            10 => self.tell(Param::TrackPan, ((value as f32 - 64.0) / 63.0).max(-1.0), out),
            91 => self.tell(Param::ReverbSend, dial, out),
            93 => self.tell(Param::ChorusSend, dial, out),
            95 => self.tell(Param::SpringSend, dial, out),
            // (tremolo and celeste, for this channel: Patina has neither, and
            // the wow and flutter of the live chart are the whole mix's tape)
            92 | 94 => {}
            // All sound off, whatever the pedal does; all notes off (the four
            // changes of mode mean it too), which the pedal goes on holding
            120 => {
                for note in 0..128 {
                    let was = std::mem::take(&mut self.down[note as usize]);
                    if std::mem::take(&mut self.rings[note as usize]) || was {
                        out.push(self.off(note));
                    }
                }
            }
            123..=127 => {
                for note in 0..128 {
                    if self.down[note as usize] {
                        self.lift(note, out);
                    }
                }
            }
            // Reset all controllers: the volume, the pan, the sends and the
            // sound (71 to 78) stay, by the MIDI Association's list
            // (https://www.amei.or.jp/midistandardcommittee/Recommended_Practice/e/rp15.pdf)
            121 => {
                self.expression = 127;
                self.tell(Param::TrackGain, self.level(), out);
                self.tell(Param::ModWheel, 0.0, out);
                self.wheel.reset();
                self.turn(out);
                self.foot(false, out);
                self.slide.1 = false;
                self.glide(out);
            }
            // (a drum has no wheels, nothing to hold and no patch)
            1 | 5 | 64 | 65 | 71..=79 if drums => {}
            1 => self.tell(Param::ModWheel, dial, out),
            64 => self.foot(value >= 64, out),
            5 => {
                self.slide.0 = Some(value);
                self.glide(out);
            }
            65 => {
                self.slide.1 = value >= 64;
                self.glide(out);
            }
            71..=77 => {
                if let Some(param) = Param::from_cc(controller) {
                    self.tell(param, around(param, self.own(param), value), out);
                }
            }
            // The vibrato's delay, which no patch has, and the finer half of
            // the next note's velocity (https://midi.org/high-resolution-velocity-prefix).
            // The live chart has other knobs on these two, and a patch's macros
            // on the finer halves of 12 to 19
            44..=51 | 78 | 88 => {}
            _ if self.wheel.control(controller, value) => self.turn(out),
            _ => {
                if let Some(param) = Param::from_cc(controller) {
                    out.push(EventKind::Param { param, value: param.midi_value(dial), channel: self.channel });
                }
            }
        }
    }

    /// The part's gain, by General MIDI 2's curve for its volume and its
    /// expression (3.3.4 and 3.3.6): 40 log10(value / 127) dB each, so that half
    /// the way down is 12 dB. A volume of 100 is what a channel has when nothing
    /// is said, and is a gain of 1 here.
    fn level(&self) -> f32 {
        (self.volume as f32 / 100.0 * (self.expression as f32 / 127.0)).powi(2)
    }

    fn turn(&mut self, out: &mut Vec<EventKind>) {
        if self.midi != GM_DRUMS {
            self.tell(Param::PitchBendSemis, self.wheel.semitones(), out);
        }
    }

    /// What the patch has.
    fn own(&self, param: Param) -> f32 {
        param.read(&self.voice).unwrap_or(0.0)
    }

    /// Portamento's time counts while it is on. Otherwise the patch's does.
    fn glide(&mut self, out: &mut Vec<EventKind>) {
        let seconds = match self.slide {
            (Some(time), true) => Param::Glide.midi_value(time as f32 / 127.0),
            _ => self.own(Param::Glide),
        };
        self.tell(Param::Glide, seconds, out);
    }

    /// The pedal. What it holds is let go when it comes up.
    fn foot(&mut self, down: bool, out: &mut Vec<EventKind>) {
        self.pedal = down;
        for note in 0..128 {
            if !down && std::mem::take(&mut self.rings[note as usize]) {
                out.push(self.off(note));
            }
        }
    }

    /// A key comes up, and its note ends unless the pedal holds it.
    fn lift(&mut self, note: u8, out: &mut Vec<EventKind>) {
        let was_down = std::mem::take(&mut self.down[note as usize]);
        if self.pedal {
            self.rings[note as usize] |= was_down;
        } else {
            out.push(self.off(note));
        }
    }

    fn off(&self, note: u8) -> EventKind {
        EventKind::NoteOff { note, channel: self.channel }
    }

    /// Set something of this part's own, if that is news.
    fn tell(&mut self, param: Param, value: f32, out: &mut Vec<EventKind>) {
        for told in self.told.iter_mut().filter(|t| t.0 == param && t.1 != value) {
            told.1 = value;
            out.push(EventKind::Param { param, value, channel: self.channel });
        }
    }
}

/// A sound controller (71 to 77) starts from what the patch has, `own`: 64 is
/// no change (General MIDI 2, 3.3.11 to 3.3.17, which leaves the rest to us).
/// Here 0 and 127 are the two ends of the knob, and between them and the middle
/// it turns evenly.
fn around(param: Param, own: f32, value: u8) -> f32 {
    let (low, high, curve) = param.range();
    // (a patch can say "attack 0", which is below the knob's end)
    let near = param.clamp(own);
    let (from, to, way) = match value {
        0 => return low,
        64 => return own,
        127.. => return high,
        1..=63 => (low, near, value as f32 / 64.0),
        _ => (near, high, (value - 64) as f32 / 63.0),
    };
    match curve {
        Curve::Log => param.clamp(from * (to / from).powf(way)),
        _ => param.clamp(from + (to - from) * way),
    }
}

/// Absolute tick -> seconds. Metrical time integrates the tempo map
/// exactly (120 BPM until the first Tempo event, from any track); SMPTE
/// timecode ticks are a fixed fraction of a second.
struct TickClock {
    /// (start tick, seconds at start, seconds per tick), ascending
    segments: Vec<(u64, f64, f64)>,
    /// Ticks in a beat; timecode has no beats.
    per_beat: Option<f64>,
}

impl TickClock {
    fn new(timing: Timing, mut tempos: Vec<(u64, u32)>) -> Result<Self, String> {
        let per_beat = match timing {
            Timing::Metrical(ppq) if ppq.as_int() > 0 => ppq.as_int() as f64,
            Timing::Metrical(_) => return Err("the header declares 0 ticks per beat".into()),
            Timing::Timecode(fps, sub) if sub > 0 => {
                let per_tick = 1.0 / (fps.as_f32() as f64 * sub as f64);
                return Ok(Self {
                    segments: vec![(0, 0.0, per_tick)],
                    per_beat: None,
                });
            }
            Timing::Timecode(..) => return Err("the header declares 0 ticks per frame".into()),
        };
        // Stable: of several tempos on one tick, the last written wins
        tempos.sort_by_key(|t| t.0);
        let mut segments = vec![(0u64, 0.0f64, 0.5 / per_beat)];
        for (tick, us_per_beat) in tempos {
            let per_tick = us_per_beat as f64 * 1e-6 / per_beat;
            let &(t0, s0, rate) = segments.last().unwrap();
            if tick == t0 {
                segments.last_mut().unwrap().2 = per_tick;
            } else {
                segments.push((tick, s0 + (tick - t0) as f64 * rate, per_tick));
            }
        }
        Ok(Self { segments, per_beat: Some(per_beat) })
    }

    fn seconds(&self, tick: u64) -> f64 {
        let i = self.segments.partition_point(|s| s.0 <= tick) - 1;
        let (t0, s0, rate) = self.segments[i];
        s0 + (tick - t0) as f64 * rate
    }

    /// The tempo map as the events that tell the engine, for what counts in
    /// beats there.
    fn song_clocks(&self) -> impl Iterator<Item = SongEvent> + '_ {
        self.per_beat.into_iter().flat_map(move |per_beat| {
            self.segments.iter().filter(|s| s.2 > 0.0).map(move |&(tick, time, per_tick)| SongEvent {
                time,
                kind: EventKind::Clock { beat: tick as f64 / per_beat, bpm: 60.0 / (per_tick * per_beat) },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use midly::num::{u15, u28, u4, u7};
    use midly::{Fps, Header, PitchBend, TrackEvent};

    type Ev = (u32, TrackEventKind<'static>);

    /// Assemble an SMF with midly's writer: (delta ticks, event) per track.
    fn smf(format: Format, timing: Timing, tracks: Vec<Vec<Ev>>) -> Vec<u8> {
        let mut file = Smf::new(Header::new(format, timing));
        for track in tracks {
            let mut t: Vec<TrackEvent> = track
                .into_iter()
                .map(|(delta, kind)| TrackEvent {
                    delta: u28::from(delta),
                    kind,
                })
                .collect();
            t.push(TrackEvent {
                delta: u28::from(0),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            });
            file.tracks.push(t);
        }
        let mut bytes = Vec::new();
        file.write_std(&mut bytes).unwrap();
        bytes
    }

    fn metrical(ppq: u16) -> Timing {
        Timing::Metrical(u15::from(ppq))
    }

    fn msg(ch: u8, message: MidiMessage) -> TrackEventKind<'static> {
        TrackEventKind::Midi {
            channel: u4::from(ch),
            message,
        }
    }

    fn on(ch: u8, key: u8, vel: u8) -> TrackEventKind<'static> {
        let (key, vel) = (u7::from(key), u7::from(vel));
        msg(ch, MidiMessage::NoteOn { key, vel })
    }

    fn off(ch: u8, key: u8) -> TrackEventKind<'static> {
        let (key, vel) = (u7::from(key), u7::from(0));
        msg(ch, MidiMessage::NoteOff { key, vel })
    }

    fn cc(ch: u8, controller: u8, value: u8) -> TrackEventKind<'static> {
        let (controller, value) = (u7::from(controller), u7::from(value));
        msg(ch, MidiMessage::Controller { controller, value })
    }

    fn turn(ch: u8, to: f32) -> TrackEventKind<'static> {
        msg(ch, MidiMessage::PitchBend { bend: PitchBend::from_f32(to) })
    }

    fn program(ch: u8, program: u8) -> TrackEventKind<'static> {
        msg(ch, MidiMessage::ProgramChange { program: u7::from(program) })
    }

    /// What is said about `param`: when, what, to which song channel.
    fn said(song: &Song, param: Param) -> Vec<(f64, f32, u16)> {
        let said = |e: &SongEvent| match e.kind {
            EventKind::Param { param: p, value, channel } if p == param => Some((e.time, value, channel)),
            _ => None,
        };
        song.events.iter().filter_map(said).collect()
    }

    /// When each note of a song channel starts and ends.
    fn played(song: &Song, channel: u16) -> Vec<(u8, bool, f64)> {
        let played = |e: &SongEvent| match e.kind {
            EventKind::NoteOn { note, channel: c, .. } if c == channel => Some((note, true, e.time)),
            EventKind::NoteOff { note, channel: c } if c == channel => Some((note, false, e.time)),
            _ => None,
        };
        song.events.iter().filter_map(played).collect()
    }

    fn tempo(us_per_beat: u32) -> TrackEventKind<'static> {
        TrackEventKind::Meta(MetaMessage::Tempo(us_per_beat.into()))
    }

    /// What a file plays, without its tempo events (they have a test of
    /// their own).
    fn parse(bytes: &[u8]) -> Song {
        let mut song = parse_midi(bytes, ParamValues::default()).unwrap();
        song.events.retain(|e| !matches!(e.kind, EventKind::Clock { .. }));
        song
    }

    fn times(song: &Song) -> Vec<f64> {
        song.events.iter().map(|e| e.time).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// The engine hears the file's tempo, so a patch that counts in beats
    /// keeps it: before the notes of its tick, and not after the last one.
    #[test]
    fn the_tempo_reaches_the_engine() {
        let clocks = |bytes: &[u8]| -> Vec<(usize, f64, f64, f64)> {
            let song = parse_midi(bytes, ParamValues::default()).unwrap();
            let clock = |(i, e): (usize, &SongEvent)| match e.kind {
                EventKind::Clock { beat, bpm } => Some((i, e.time, beat, bpm)),
                _ => None,
            };
            song.events.iter().enumerate().filter_map(clock).collect()
        };
        let notes = || {
            vec![(0, on(0, 60, 100)), (960, off(0, 60)), (0, on(0, 62, 100)), (480, off(0, 62))]
        };
        // two beats at 60 BPM, then 120, and a change long after the end
        let tempos = vec![(0, tempo(1_000_000)), (960, tempo(500_000)), (9_600, tempo(250_000))];
        let got = clocks(&smf(Format::Parallel, metrical(480), vec![tempos, notes()]));
        // clock, on, clock, off, on, off
        let want = [(0, 0.0, 0.0, 60.0), (2, 2.0, 2.0, 120.0)];
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(g.0 == w.0 && close(g.1, w.1) && close(g.2, w.2) && close(g.3, w.3), "{got:?}");
        }
        // a file that names none plays at 120; timecode has no beats
        let silent = clocks(&smf(Format::SingleTrack, metrical(480), vec![notes()]));
        assert!(silent.len() == 1 && close(silent[0].3, 120.0), "{silent:?}");
        let film = clocks(&smf(Format::SingleTrack, Timing::Timecode(Fps::Fps25, 40), vec![notes()]));
        assert!(film.is_empty(), "{film:?}");
    }

    #[test]
    fn ticks_become_seconds_across_a_tempo_change() {
        // 480 ppq: 120 BPM for two beats, then 240 BPM (the tempo lives on
        // the conductor track, the notes on another)
        let bytes = smf(
            Format::Parallel,
            metrical(480),
            vec![
                vec![(0, tempo(500_000)), (960, tempo(250_000))],
                vec![(480, on(0, 60, 100)), (960, off(0, 60))],
            ],
        );
        let t = times(&parse(&bytes));
        // beat 1 at 0.5 s; beat 3 = 1.0 s + one 240-BPM beat (0.25 s)
        assert!(close(t[0], 0.5) && close(t[1], 1.25), "{t:?}");

        // No Tempo event: 120 BPM
        let bytes = smf(
            Format::SingleTrack,
            metrical(96),
            vec![vec![(192, on(0, 60, 100))]],
        );
        assert!(close(parse(&bytes).events[0].time, 1.0));
    }

    #[test]
    fn timecode_ticks_are_fixed_length() {
        // 25 fps x 40 subframes = 1000 ticks a second; tempo is moot
        let bytes = smf(
            Format::SingleTrack,
            Timing::Timecode(Fps::Fps25, 40),
            vec![vec![(0, tempo(250_000)), (500, on(0, 60, 100))]],
        );
        assert!(close(parse(&bytes).events[0].time, 0.5));
    }

    #[test]
    fn velocity_zero_note_on_is_a_note_off() {
        let bytes = smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![(0, on(0, 64, 127)), (480, on(0, 64, 0))]],
        );
        let song = parse(&bytes);
        assert!(matches!(
            song.events[0].kind,
            EventKind::NoteOn { note: 64, channel: 1, velocity } if velocity == 1.0
        ));
        assert!(matches!(
            song.events[1].kind,
            EventKind::NoteOff {
                note: 64,
                channel: 1
            }
        ));
    }

    #[test]
    fn controllers_map_through_the_cc_chart() {
        let song = parse(&smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![(0, cc(2, 1, 127)), (0, cc(2, 74, 127)), (0, on(2, 60, 100)), (480, off(2, 60))]],
        ));
        assert_eq!(said(&song, Param::ModWheel), [(0.0, 1.0, 1)]);
        assert_eq!(said(&song, Param::Cutoff), [(0.0, Param::Cutoff.midi_value(1.0), 1)]);
        assert_eq!(song.tracks, vec![("ch3".to_string(), 1)]);
    }

    #[test]
    fn pitch_bend_spans_two_semitones() {
        let events = vec![(0, on(0, 60, 100)), (0, turn(0, 0.5)), (10, turn(0, -1.0)), (10, off(0, 60))];
        let song = parse(&smf(Format::SingleTrack, metrical(480), vec![events]));
        let semis: Vec<f32> = said(&song, Param::PitchBendSemis).iter().map(|b| b.1).collect();
        assert_eq!(semis, vec![1.0, -2.0]);
    }

    /// A file can say how far its wheel bends: registered parameter 0, in
    /// semitones and cents. Data entry for anything else is not for it.
    #[test]
    fn the_wheel_bends_as_far_as_the_file_says() {
        let cc = |controller: u8, value: u8| (0, cc(0, controller, value));
        let half = (0, turn(0, 0.5));
        let bends = |mut events: Vec<Ev>| -> Vec<f32> {
            events.push((0, on(0, 60, 100)));
            let song = parse(&smf(Format::SingleTrack, metrical(480), vec![events]));
            said(&song, Param::PitchBendSemis).iter().map(|b| b.1).collect()
        };
        assert_eq!(bends(vec![cc(101, 0), cc(100, 0), cc(6, 12), cc(38, 50), half]), [6.25]);
        // turned first: it goes on to where the new range puts it
        assert_eq!(bends(vec![half, cc(101, 0), cc(100, 0), cc(6, 7)]).last(), Some(&3.5));
        // parameter 1 is the fine tuning, 127 is none
        assert_eq!(bends(vec![cc(101, 0), cc(100, 1), cc(6, 12), half]), [1.0]);
        assert_eq!(bends(vec![cc(101, 127), cc(100, 127), cc(6, 12), half]), [1.0]);
    }

    /// Keyboards with a wheel for each note set 48 semitones, and the engine
    /// has 24.
    #[test]
    fn a_bend_past_the_engines_end_is_told_once() {
        let range = [(0, on(0, 60, 100)), (0, cc(0, 101, 0)), (0, cc(0, 100, 0)), (0, cc(0, 6, 48))];
        let told = |turns: &[f32]| {
            let events: Vec<Ev> = range.iter().copied().chain(turns.iter().map(|&b| (0, turn(0, b)))).collect();
            parse(&smf(Format::SingleTrack, metrical(480), vec![events])).warnings
        };
        assert!(told(&[0.5, -0.5]).is_empty());
        let warnings = told(&[0.6, -1.0, 0.9]);
        assert!(warnings.len() == 1 && warnings[0].contains("48.0"), "{warnings:?}");
    }

    #[test]
    fn channel_ten_plays_the_drum_board() {
        let bytes = smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![
                (0, on(9, 36, 100)),
                (240, off(9, 36)),
                (0, on(9, 38, 0)),
                (0, cc(9, 123, 0)),
                (0, cc(9, 120, 0)),
            ]],
        );
        let song = parse(&bytes);
        // one trigger; offs (vel-0 ons, all notes off) are dropped for one-shots
        assert_eq!(song.events.len(), 1);
        assert!(matches!(
            song.events[0].kind,
            EventKind::NoteOn { note: 36, channel, .. } if channel == crate::drums::DRUM_CHANNEL
        ));
        assert!(song.channels.is_empty(), "drums need no voice channel");
        assert_eq!(
            song.tracks,
            vec![("drums".to_string(), crate::drums::DRUM_CHANNEL)]
        );
    }

    #[test]
    fn same_tick_off_then_on_keeps_file_order() {
        // A repeated key: the first note's off and the re-strike share a tick
        let bytes = smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![
                (0, on(0, 60, 100)),
                (480, off(0, 60)),
                (0, on(0, 60, 90)),
                (480, off(0, 60)),
            ]],
        );
        let song = parse(&bytes);
        let at_half: Vec<&EventKind> = song
            .events
            .iter()
            .filter(|e| close(e.time, 0.5))
            .map(|e| &e.kind)
            .collect();
        assert!(matches!(at_half[0], EventKind::NoteOff { note: 60, .. }));
        assert!(matches!(at_half[1], EventKind::NoteOn { note: 60, .. }));
    }

    #[test]
    fn type_1_tracks_merge_onto_their_own_channels() {
        let bytes = smf(
            Format::Parallel,
            metrical(480),
            vec![
                vec![(0, tempo(1_000_000))], // 60 BPM: a beat is a second
                vec![(480, on(4, 48, 100)), (960, off(4, 48))],
                vec![(0, on(1, 72, 100)), (960, off(1, 72))],
            ],
        );
        let song = parse(&bytes);
        let t = times(&song);
        assert!(t.windows(2).all(|w| w[0] <= w[1]), "unsorted: {t:?}");
        assert_eq!(t, vec![0.0, 1.0, 2.0, 3.0]);
        // Channels are allocated in order of first sound
        assert_eq!(
            song.tracks,
            vec![("ch2".to_string(), 1), ("ch5".to_string(), 2)]
        );
        assert_eq!(song.channels.len(), 2);
        assert!(matches!(
            song.events[1].kind,
            EventKind::NoteOn {
                note: 48,
                channel: 2,
                ..
            }
        ));
    }

    /// Two channels, and one thing turned on the first: it gets softer, goes to
    /// the left or has its pedal down. The other sounds as if nothing had
    /// happened, to the bit. (Its cards hear their neighbours' oscillators and
    /// the supply they share, as in the instrument. So the first one plays the
    /// same key as long in every file, and its bend is another test's.)
    #[test]
    fn a_channel_turns_nothing_of_another_ones() {
        let file = |turned: Option<(u8, u8)>| {
            let event = turned.map_or(program(0, 0), |(controller, value)| cc(0, controller, value));
            let first = vec![(0, on(0, 48, 100)), (240, event), (720, off(0, 48)), (0, cc(0, 64, 0))];
            let second = vec![(0, on(1, 64, 100)), (480, off(1, 64)), (0, on(1, 67, 100)), (480, off(1, 67))];
            parse(&smf(Format::Parallel, metrical(480), vec![first, second]))
        };
        let (first, other) = (hear(file(None), 1), hear(file(None), 2));
        assert!(other.iter().any(|x| x.0.abs() > 0.01), "the other one is silent");
        for turned in [(7, 40), (10, 0), (11, 90), (64, 127)] {
            // (the pedal holds nothing here: its own test says what it does)
            let heard = hear(file(Some(turned)), 1) != first;
            assert_eq!(heard, turned.0 != 64, "{turned:?} on its own channel");
            assert!(hear(file(Some(turned)), 2) == other, "the other one hears {turned:?}");
        }
    }

    /// A patch that is nowhere near the middle of its knobs.
    fn far_off() -> ParamValues {
        let patch = "cutoff 2600\nresonance 0.4\nattack 0.02\ndecay 0.9\nrelease 0.4\n\
                     lfo_rate 5\nlfo_pitch 12\nglide 0.05\n";
        crate::song::params_from_patch(patch).unwrap()
    }

    /// Many files open with a row of controllers that say "no change". The patch
    /// sounds as it does without them, to the bit.
    #[test]
    fn no_change_is_no_change() {
        let with = |head: &[(u8, u8)]| {
            let head = head.iter().map(|&(controller, value)| (0, cc(0, controller, value)));
            let notes = [(0, on(0, 48, 100)), (240, off(0, 48)), (0, on(0, 60, 60)), (480, off(0, 60))];
            let bytes = smf(Format::SingleTrack, metrical(480), vec![head.chain(notes).collect()]);
            parse_midi(&bytes, far_off()).unwrap()
        };
        let bare = hear(with(&[]), 1);
        assert!(bare.iter().any(|x| x.0.abs() > 0.01), "it is silent");
        for controller in 71..=77 {
            assert!(hear(with(&[(controller, 64)]), 1) == bare, "64 on {controller} is heard");
            assert!(hear(with(&[(controller, 20), (controller, 64)]), 1) == bare, "{controller} doesn't come back");
        }
        // the vibrato's delay, a finer velocity, a time for a portamento that
        // is off, and one that is on without a time
        for (controller, value) in [(78, 100), (88, 100), (5, 100), (65, 127)] {
            assert!(hear(with(&[(controller, value)]), 1) == bare, "{controller} is heard");
        }
    }

    /// 64 is the patch's own setting, the ends are the knob's, and it turns one
    /// way in between.
    #[test]
    fn a_sound_controller_starts_from_the_patch() {
        for controller in 71..=77 {
            let param = Param::from_cc(controller).unwrap();
            let own = param.read(&far_off()).unwrap();
            let turns = [127, 96, 65, 64, 63, 32, 0].map(|value| (10, cc(0, controller, value)));
            let events = turns.into_iter().chain([(0, on(0, 60, 100))]).collect();
            let song = parse_midi(&smf(Format::SingleTrack, metrical(480), vec![events]), far_off()).unwrap();
            let got: Vec<f32> = said(&song, param).iter().map(|s| s.1).collect();
            let (name, (low, high, _)) = (param.name(), param.range());
            assert_eq!(got.len(), 7, "{name}: {got:?}");
            assert_eq!((got[0], got[3], got[6]), (high, own, low), "{name}");
            assert!(got.windows(2).all(|w| w[0] > w[1]), "{name}: {got:?}");
        }
    }

    /// A patch can say "attack 0". No ratio leads up from there.
    #[test]
    fn an_attack_of_nothing_can_be_turned_up() {
        let voice = crate::song::params_from_patch("attack 0\n").unwrap();
        let events = vec![(0, cc(0, 73, 96)), (0, on(0, 60, 100))];
        let song = parse_midi(&smf(Format::SingleTrack, metrical(480), vec![events]), voice).unwrap();
        let attack = said(&song, Param::Attack)[0].1;
        assert!(attack > 0.001 && attack < 1.0, "{attack}");
    }

    /// The time may come before the switch, and a reset turns only the switch.
    #[test]
    fn portamento_waits_for_its_switch() {
        let events = vec![
            (0, on(0, 60, 100)),
            (0, cc(0, 5, 64)),
            (480, cc(0, 65, 127)),
            (480, cc(0, 65, 0)),
            (480, cc(0, 65, 64)),
            (480, cc(0, 121, 0)),
            (480, cc(0, 65, 127)),
        ];
        let song = parse_midi(&smf(Format::SingleTrack, metrical(480), vec![events]), far_off()).unwrap();
        let (own, time) = (far_off().glide, Param::Glide.midi_value(64.0 / 127.0));
        let switched = [(0.5, time, 1), (1.0, own, 1), (1.5, time, 1), (2.0, own, 1), (2.5, time, 1)];
        assert_eq!(said(&song, Param::Glide), switched);
    }

    /// The drums have no patch that these could turn.
    #[test]
    fn a_drum_hears_no_sound_controller() {
        let head = [1, 5, 64, 65, 88].into_iter().chain(71..=79).map(|controller| (0, cc(9, controller, 100)));
        let events = head.chain([(0, turn(9, 1.0)), (0, on(9, 36, 100))]).collect();
        let song = parse(&smf(Format::SingleTrack, metrical(480), vec![events]));
        assert_eq!(song.events.len(), 1, "{:?}", song.events);
    }

    /// The first second of a song, one of its channels alone.
    fn hear(song: Song, channel: u16) -> Vec<(f32, f32)> {
        let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 4);
        let events = song.events.clone();
        let _set_up = crate::song::Player::new(&mut vm, song);
        vm.set_solo(Some(channel));
        let mut next = events.iter().peekable();
        let frames = (0..48_000).map(|frame| {
            while let Some(e) = next.next_if(|e| e.time <= frame as f64 / 48000.0) {
                crate::song::dispatch(&mut vm, &e.kind);
            }
            vm.render_next()
        });
        frames.collect()
    }

    /// The same for the wheels: one channel turns both of its own while it
    /// waits, and the one that plays doesn't notice. Its own two it hears, as
    /// it always did.
    #[test]
    fn a_channel_has_wheels_of_its_own() {
        let file = |turned: Option<u8>| {
            let turns = |ch: u8| [(240, turn(ch, -1.0)), (0, cc(ch, 1, 127))];
            let mut events = vec![(0, on(0, 64, 100))];
            events.extend(turned.map_or([(240, program(0, 0)), (0, program(0, 0))], turns));
            events.extend([(720, off(0, 64)), (0, on(1, 48, 100)), (480, off(1, 48))]);
            parse(&smf(Format::SingleTrack, metrical(480), vec![events]))
        };
        let still = hear(file(None), 1);
        assert!(still.iter().any(|x| x.0.abs() > 0.01), "it is silent");
        assert!(hear(file(Some(0)), 1) != still, "its own wheels do nothing");
        assert!(hear(file(Some(1)), 1) == still, "it hears the other one's wheels");
    }

    /// Volume and expression by General MIDI's curve; what a channel starts
    /// with needs no word, and neither does a channel without notes.
    #[test]
    fn volume_expression_and_pan_are_the_channels() {
        let notes = [(0, on(0, 60, 100)), (480, off(0, 60)), (0, on(1, 64, 100)), (480, off(1, 64))];
        let with = |head: Vec<TrackEventKind<'static>>| {
            let events = head.into_iter().map(|e| (0, e)).chain(notes).collect();
            parse(&smf(Format::SingleTrack, metrical(480), vec![events]))
        };
        let bare = format!("{:?}", with(vec![]).events);
        // (the head of many a file)
        let usual = |ch| [cc(ch, 121, 0), cc(ch, 7, 100), cc(ch, 11, 127), cc(ch, 10, 64), turn(ch, 0.0), cc(ch, 64, 0)];
        let head = usual(0).into_iter().chain(usual(1)).chain([cc(5, 7, 20), cc(5, 1, 127)]).collect();
        assert_eq!(format!("{:?}", with(head).events), bare);

        let song = with(vec![cc(1, 7, 50), cc(1, 11, 0), cc(1, 10, 127), cc(0, 10, 0), cc(0, 7, 127)]);
        let gains: Vec<(f32, u16)> = said(&song, Param::TrackGain).iter().map(|g| (g.1, g.2)).collect();
        assert_eq!(gains, [(0.25, 2), (0.0, 2), (1.27f32.powi(2), 1)]);
        assert_eq!(said(&song, Param::TrackPan), [(0.0, 1.0, 2), (0.0, -1.0, 1)]);
        assert!(said(&song, Param::Volume).is_empty(), "the whole synth's");
    }

    /// The room is the mix's until the file gives each channel its own; one
    /// that says nothing keeps what it had.
    #[test]
    fn a_channel_goes_into_the_room_by_itself() {
        let song = parse(&smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![
                (0, on(0, 60, 100)),
                (0, on(1, 64, 100)),
                (480, cc(1, 91, 127)),
                (0, cc(1, 93, 127)),
                (0, cc(1, 92, 127)),
                (0, cc(1, 94, 127)),
            ]],
        ));
        let wet = ParamValues::default().reverb_wet;
        assert_eq!(said(&song, Param::ReverbWet), [(0.0, 0.0, 0)]);
        assert_eq!(said(&song, Param::ReverbSend), [(0.0, wet, 1), (0.0, wet, 2), (0.5, 1.0, 2)]);
        assert_eq!(said(&song, Param::ChorusSend), [(0.5, 1.0, 2)]);
        for param in [Param::ChorusDepth, Param::TapeWow, Param::TapeFlutter] {
            assert!(said(&song, param).is_empty(), "{param:?} is the whole synth's");
        }
    }

    /// The pedal holds the notes of its channel until it comes up, or until
    /// the file is over. A key struck again ends its old note first.
    #[test]
    fn a_pedal_holds_its_own_channel() {
        let beats = |events: Vec<Ev>| parse(&smf(Format::SingleTrack, metrical(960), vec![events]));
        let song = beats(vec![
            (0, cc(0, 64, 127)),
            (0, on(0, 60, 100)),
            (0, on(1, 72, 100)),
            (960, off(0, 60)),
            (0, off(1, 72)),
            (960, on(0, 60, 100)),
            (960, on(0, 64, 100)),
            (960, off(0, 60)),
            (0, cc(0, 64, 0)),
            (960, off(0, 64)),
        ]);
        assert!(said(&song, Param::SustainPedal).is_empty(), "the whole synth's");
        let first = [(60, true, 0.0), (60, false, 1.0), (60, true, 1.0), (64, true, 1.5), (60, false, 2.0), (64, false, 2.5)];
        assert_eq!(played(&song, 1), first);
        assert_eq!(played(&song, 2), [(72, true, 0.0), (72, false, 0.5)]);
        // (a word after the last note: the file goes on for a beat)
        let left_down = beats(vec![(0, cc(0, 64, 127)), (0, on(0, 60, 100)), (960, off(0, 60)), (960, program(0, 1))]);
        assert_eq!(played(&left_down, 1), [(60, true, 0.0), (60, false, 1.0)]);
    }

    /// All sound off, all notes off and reset all controllers, in a file: for
    /// the channel they are sent to.
    #[test]
    fn a_channel_is_reset_and_silenced_alone() {
        let after = |sent: u8| {
            parse(&smf(
                Format::SingleTrack,
                metrical(960),
                vec![vec![
                    (0, on(0, 60, 100)),
                    (0, on(0, 64, 100)),
                    (0, on(1, 72, 100)),
                    (0, cc(0, 64, 127)),
                    (0, cc(0, 7, 50)),
                    (0, cc(0, 11, 0)),
                    (0, cc(0, 1, 127)),
                    (0, turn(0, -1.0)),
                    (960, off(0, 60)),
                    (0, cc(0, sent, 0)),
                    (960, cc(0, 64, 0)),
                    (960, off(1, 72)),
                ]],
            ))
        };
        let ends = |song: &Song| -> Vec<(u8, f64)> {
            played(song, 1).into_iter().filter(|n| !n.1).map(|n| (n.0, n.2)).collect()
        };
        // 120 ends all of them, 123 lifts the keys and the pedal holds on
        assert_eq!(ends(&after(120)), [(60, 0.5), (64, 0.5)]);
        assert_eq!(ends(&after(123)), [(60, 1.0), (64, 1.0)]);
        // 121 lifts the pedal, and 64 has its key down still
        let reset = after(121);
        assert_eq!(ends(&reset), [(60, 0.5)]);
        assert_eq!(said(&reset, Param::ModWheel), [(0.0, 1.0, 1), (0.5, 0.0, 1)]);
        assert_eq!(said(&reset, Param::PitchBendSemis), [(0.0, -2.0, 1), (0.5, 0.0, 1)]);
        assert_eq!(said(&reset, Param::TrackGain).last(), Some(&(0.5, 0.25, 1)), "its volume stays");
        for sent in [120, 121, 123] {
            assert_eq!(played(&after(sent), 2), [(72, true, 0.0), (72, false, 1.5)], "{sent}");
        }
    }

    /// Several tracks on one channel: one instrument if the file names one
    /// sound for it (a piano's two hands, the pedal in one of them), or sounds
    /// only for others; else as many as there are tracks. What a track without
    /// notes sends to the channel is for all of them.
    #[test]
    fn tracks_on_one_channel_are_one_instrument_if_it_has_one_sound() {
        let file = |right: Option<u8>, left: Option<u8>, elsewhere: Option<u8>| {
            let hand = |sound: Option<u8>, more: Vec<Ev>| -> Vec<Ev> {
                sound.map(|p| (0, program(0, p))).into_iter().chain(more).collect()
            };
            let right = hand(right, vec![(0, on(0, 72, 100)), (480, off(0, 72))]);
            let left = hand(left, vec![(0, cc(0, 64, 127)), (0, on(0, 48, 100)), (480, off(0, 48)), (480, cc(0, 64, 0))]);
            let mut desk = vec![(0, cc(0, 10, 127))];
            desk.extend(elsewhere.map(|ch| (0, program(ch, 0))));
            parse(&smf(Format::Parallel, metrical(480), vec![desk, right, left]))
        };
        let pianos = [(Some(0), None, None), (None, Some(0), None), (Some(0), Some(0), None), (None, None, Some(1))];
        for (right, left, elsewhere) in pianos {
            let piano = file(right, left, elsewhere);
            assert_eq!(piano.tracks, [("ch1".to_string(), 1)], "{right:?} {left:?}");
            let both = [(72, true, 0.0), (48, true, 0.0), (48, false, 1.0), (72, false, 1.0)];
            assert_eq!(played(&piano, 1), both, "{right:?} {left:?}");
        }
        // (a drum kit is no word about the others)
        for (right, left, elsewhere) in [(None, None, None), (Some(0), Some(33), None), (None, None, Some(9))] {
            let band = file(right, left, elsewhere);
            assert_eq!(band.tracks, [("ch1".to_string(), 1), ("ch1-2".to_string(), 2)], "{right:?} {left:?}");
            assert_eq!(band.channels.len(), 2);
            assert_eq!(played(&band, 1), [(72, true, 0.0), (72, false, 0.5)]);
            assert_eq!(played(&band, 2), [(48, true, 0.0), (48, false, 1.0)]);
            assert_eq!(said(&band, Param::TrackPan), [(0.0, 1.0, 1), (0.0, 1.0, 2)]);
        }
    }

    #[test]
    fn load_song_imports_by_extension() {
        let dir = std::env::temp_dir().join("patina_midi_import_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.MID");
        let bytes = smf(
            Format::SingleTrack,
            metrical(480),
            vec![vec![(0, on(0, 60, 100)), (480, off(0, 60))]],
        );
        std::fs::write(&path, bytes).unwrap();
        let song = crate::song::load_song(path.to_str().unwrap()).unwrap();
        // the tempo, then the note's start and its end
        assert!(matches!(song.events[0].kind, EventKind::Clock { .. }));
        assert_eq!(song.events.len(), 3);
        assert_eq!(song.tail_seconds, crate::song::DEFAULT_TAIL_SECONDS);
        // A .song picks its voices per track; a patch override is refused
        let text = dir.join("t.song");
        std::fs::write(&text, "track a\nC4\n").unwrap();
        assert!(crate::song::load_song_with_patch(text.to_str().unwrap(), Some("init")).is_err());
    }

    /// A named patch is the whole instrument: its bus half (chorus, tape,
    /// level...) fires once at the downbeat on the panel channel, while its
    /// voice half stays with the track.
    #[test]
    fn a_patch_brings_its_bus_settings() {
        let bus = bus_settings("chorus_mode 2\ntape_age 0.5\ncutoff 640\nvolume 0.3").unwrap();
        let find = |want: Param| {
            bus.iter().find_map(|e| match e.kind {
                EventKind::Param { param, value, channel } if param == want => {
                    assert_eq!((e.time, channel), (0.0, 0));
                    Some(value)
                }
                _ => None,
            })
        };
        assert_eq!(find(Param::ChorusModeSel), Some(2.0));
        assert_eq!(find(Param::TapeAge), Some(0.5));
        assert_eq!(find(Param::Cutoff), None, "voice settings ride the track channel");
        assert_eq!(find(Param::Volume), Some(0.3), "a lone patch sets the mix level");
    }
}
