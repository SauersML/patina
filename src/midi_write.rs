// src/midi_write.rs
//
// The other way round from midi_file.rs: a song as a Standard MIDI File,
// `patina --play x.song --export-midi out.mid`, and `song.mid` in the folder
// `--export-logic` writes. It is for a sequencer with instruments of its own:
// tempos, meters and section markers on the first track, then a track for each
// of the song's that has notes, all on channel 1.
//
// The notes come from the song's events, so they stand where Patina plays them
// and last as long: swing, `gate`, velocities and phase lanes are in them. A
// track's pitch lane and its note bends turn the pitch wheel, over the usual 2
// semitones or as far as the file says, and the pedal is controller 64. Faders,
// pans and the other knobs stay out: a mixer and an instrument have their own.
// What a single channel can't say is listed, never dropped in silence.

use midly::num::{u14, u15, u24, u28, u4, u7};
use midly::{
    Format, Header, MetaMessage, MidiMessage, PitchBend, Smf, Timing, TrackEvent, TrackEventKind,
};

use crate::audition::Audition;
use crate::song::{EventKind, Param, Song, SongEvent};
use crate::voice::curve_power;

/// Ticks in a beat, as many as Logic counts.
pub const PER_BEAT: u16 = 960;

/// The wheel leaves out moves smaller than this, in semitones.
const WHEEL_STEP: f32 = 0.005;
/// How far a wheel reaches unless it is told otherwise, and at most: as far as
/// Patina's own takes it.
const WHEEL_USUAL: f32 = 2.0;
const WHEEL_MAX: f32 = 24.0;
/// A synth takes some 10 ms to follow the wheel, so it is where a note starts
/// this many ticks ahead, if nothing sounds there.
const WHEEL_LEAD: u32 = 24;

/// A song written out.
pub struct Written {
    pub bytes: Vec<u8>,
    pub bars: u32,
    /// The last bar line, in ticks.
    pub end: u32,
    /// Every track of the song, in its order.
    pub tracks: Vec<Track>,
}

/// What became of one track.
pub struct Track {
    pub name: String,
    pub channel: u16,
    /// Why it isn't in the file, if it isn't.
    pub absent: Option<String>,
    pub notes: usize,
    /// The wheel's range in semitones, if anything turns it. The wheel then
    /// has all of the track's pitch lane, so whatever plays the notes keeps
    /// its own `pitch_shift` at 0.
    pub wheel: Option<u8>,
    /// What else of it isn't.
    pub left_out: Vec<String>,
}

impl Track {
    fn absent(name: &str, channel: u16, why: String) -> Self {
        Self { name: name.into(), channel, absent: Some(why), notes: 0, wheel: None, left_out: Vec::new() }
    }
}

/// A song's seconds as ticks, by the clocks among its events.
pub struct Ticks {
    /// (second, beat, beats a minute from there on)
    clocks: Vec<(f64, f64, f64)>,
}

impl Ticks {
    pub fn of(song: &Song) -> Self {
        let clock = |e: &SongEvent| match e.kind {
            EventKind::Clock { beat, bpm } => Some((e.time, beat, bpm)),
            _ => None,
        };
        let mut clocks: Vec<_> = song.events.iter().filter_map(clock).collect();
        if clocks.is_empty() {
            clocks.push((0.0, 0.0, 120.0));
        }
        Self { clocks }
    }

    fn beat(&self, second: f64) -> f64 {
        let i = self.clocks.partition_point(|c| c.0 <= second).saturating_sub(1);
        let (from, beat, bpm) = self.clocks[i];
        beat + (second - from) * bpm / 60.0
    }

    pub fn at(&self, second: f64) -> u32 {
        tick(self.beat(second))
    }

    /// (tick, microseconds a beat): one for each steady stretch, and in a
    /// glide as few as keep every moment within a tenth of a millisecond.
    fn tempos(&self) -> Vec<(u32, u32)> {
        const NEAR: f64 = 1e-4;
        /// A glide is a row of clocks no further apart than this, in beats.
        const GLIDE: f64 = 0.04;
        let c = &self.clocks;
        let mut out = Vec::new();
        // `now`: what a reader's clock says at clock i
        let (mut i, mut now) = (0, c[0].0);
        while i < c.len() {
            let (mut pace, mut next) = (60.0 / c[i].2, i + 1);
            for k in i + 1..c.len() {
                let even = (c[k].0 - now) / (c[k].1 - c[i].1);
                let off = |m: &(f64, f64, f64)| (now + (m.1 - c[i].1) * even - m.0).abs();
                if c[k].1 - c[k - 1].1 > GLIDE || c[i + 1..k].iter().any(|m| off(m) > NEAR) {
                    break;
                }
                (pace, next) = (even, k);
            }
            let us = (pace * 1e6).round().clamp(1.0, 0xff_ffff as f64);
            out.push((tick(c[i].1), us as u32));
            if next < c.len() {
                now += us * 1e-6 * (c[next].1 - c[i].1);
            }
            i = next;
        }
        out
    }
}

fn tick(beat: f64) -> u32 {
    (beat * PER_BEAT as f64).round().max(0.0) as u32
}

/// An event on its tick. At one tick, notes end before the wheel and the
/// pedal move, and those move before notes begin.
type Placed<'a> = (u32, Order, TrackEventKind<'a>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Off,
    Control,
    On,
}

/// Write the song in the file `from` to `path`, up to the end of the range
/// and with the tracks that are asked for, and say what is in it.
pub fn export(song: &Song, from: &str, asked: &Audition, path: &str) -> Result<(), String> {
    let (heard, start, to) = asked.part(song)?;
    if start > 0.0 {
        return Err("a MIDI file starts where the song does: --range ..CHORUS, or 0..64".into());
    }
    let mut tracks = song.tracks.clone();
    if let Some(heard) = heard {
        tracks.retain(|t| heard.contains(&t.1));
    }
    let name = std::path::Path::new(from).file_stem().map_or("".into(), |n| n.to_string_lossy());
    let written = write_tracks(song, &tracks, &name, to)?;
    std::fs::write(path, &written.bytes).map_err(|e| format!("could not write '{path}': {e}"))?;
    println!("{path}: {} bars", written.bars);
    // (tracks that are missing for one reason share a line)
    let mut absent: Vec<(&str, Vec<&str>)> = Vec::new();
    for t in &written.tracks {
        if let Some(why) = &t.absent {
            match absent.iter_mut().find(|a| a.0 == why) {
                Some(a) => a.1.push(&t.name),
                None => absent.push((why, vec![&t.name])),
            }
            continue;
        }
        let wheel = t.wheel.map_or(String::new(), |r| format!(", pitch wheel +/-{r} semitones"));
        let left_out = match t.left_out.is_empty() {
            true => String::new(),
            false => format!("; left out: {}", t.left_out.join(", ")),
        };
        println!("  {:<12} {:>5} notes{wheel}{left_out}", t.name, t.notes);
    }
    for (why, names) in absent {
        println!("  not in the file ({why}): {}", names.join(", "));
    }
    Ok(())
}

/// `song` up to `to` (seconds; None: to the bar line after its last note).
/// Nothing stands on the last bar line, which would open another bar: a note
/// that reaches it ends a tick before.
pub fn write(song: &Song, name: &str, to: Option<f64>) -> Result<Written, String> {
    write_tracks(song, &song.tracks, name, to)
}

/// `write` with some of the song's tracks: the others are neither in the file
/// nor in what is said about it.
pub fn write_tracks(
    song: &Song,
    chosen: &[(String, u16)],
    name: &str,
    to: Option<f64>,
) -> Result<Written, String> {
    let ticks = Ticks::of(song);
    // (a track with a worn tape is sent its notes early)
    let events = crate::worn::as_written(song);
    let bars = &song.clock.bars;
    let is_note = |k: &EventKind| matches!(k, EventKind::NoteOn { .. } | EventKind::NoteOff { .. });
    let end = match to {
        Some(second) => ticks.beat(second),
        None => {
            let last = events.iter().rfind(|e| is_note(&e.1.kind)).ok_or("the song has no notes")?;
            bars.line_after(ticks.beat(last.0)).1
        }
    };
    let bar_count = bars.line_after(end).0 - 1;
    let end = tick(end);

    let mut head: Vec<Placed> = vec![(0, Order::Control, meta(MetaMessage::TrackName(name.as_bytes())))];
    for (at, us) in ticks.tempos() {
        head.push((at, Order::Control, meta(MetaMessage::Tempo(u24::from(us)))));
    }
    for (beat, (beats, unit)) in bars.signatures() {
        // (a click on every beat of the meter, in 24ths of a quarter)
        let click = (96 / unit) as u8;
        let signature = MetaMessage::TimeSignature(beats as u8, unit.ilog2() as u8, click, 8);
        head.push((tick(beat), Order::Control, meta(signature)));
    }
    let mut sections: Vec<_> = song.clock.sections.iter().map(|(n, &(from, _))| (from, n)).collect();
    sections.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
    for (beat, section) in sections {
        head.push((tick(beat), Order::Control, meta(MetaMessage::Marker(section.as_bytes()))));
    }
    head.retain(|e| e.0 < end);

    let mut file = Smf::new(Header::new(Format::Parallel, Timing::Metrical(u15::from(PER_BEAT))));
    file.tracks.push(chunk(head));
    let mut tracks: Vec<Track> = Vec::new();
    for (name, channel) in chosen {
        if crate::voice_manager::bus_for_channel(*channel).is_some() {
            continue;
        }
        if let Some(first) = tracks.iter().find(|t| t.channel == *channel) {
            let why = format!("its notes are in {}, whose board it plays", first.name);
            tracks.push(Track::absent(name, *channel, why));
            continue;
        }
        let (placed, track) = one_track(song, &events, &ticks, end, name, *channel);
        if track.notes > 0 {
            file.tracks.push(chunk(placed));
        }
        tracks.push(track);
    }
    let mut bytes = Vec::new();
    file.write_std(&mut bytes).map_err(|e| e.to_string())?;
    Ok(Written { bytes, bars: bar_count, end, tracks })
}

/// A note as the file has it.
struct Note {
    key: u8,
    velocity: f32,
    from: u32,
    to: u32,
    bend: Option<Bend>,
}

#[derive(Clone, Copy, PartialEq)]
struct Bend {
    semitones: f32,
    /// The tick it arrives on.
    by: u32,
    /// voice::curve_power
    power: f32,
}

fn one_track<'a>(
    song: &Song,
    song_events: &[(f64, &SongEvent)],
    ticks: &Ticks,
    end: u32,
    name: &'a str,
    channel: u16,
) -> (Vec<Placed<'a>>, Track) {
    let absent = |why: &str| (Vec::new(), Track::absent(name, channel, why.into()));
    if crate::sampler::slot_for_channel(channel).is_some() {
        return absent("recordings, audio only");
    }
    // A fader that is down all along: a track that only keys a duck, say
    let mut fader = song_events.iter().take_while(|e| ticks.at(e.0) < end).filter_map(|e| match e.1.kind {
        EventKind::Param { param: Param::TrackGain, value, channel: c } if c == channel => Some((e.0, value)),
        _ => None,
    });
    if fader.next() == Some((0.0, 0.0)) && fader.all(|f| f.1 == 0.0) {
        return absent("silent, its gain is 0");
    }
    // The patch of a track the synth's own voices play: the pedal and the
    // wheel reach those, a pitch lane as well
    let patch = channel.checked_sub(1).and_then(|c| song.channels.get(c as usize));
    let modeled = crate::physical::instrument_for_channel(channel).and_then(|i| song.instruments.get(i));
    let piano = modeled.is_some_and(|i| matches!(i.kind, crate::physical::InstrumentKind::Piano(_)));
    let mut notes: Vec<Note> = Vec::new();
    // by key: its last note, and whether that is still held
    let mut last = [(0usize, false); 128];
    let (mut tuned, mut cents_most, mut twice) = (0usize, 0f32, 0usize);
    let mut pedal: Vec<(u32, u8)> = Vec::new();
    let mut shift = vec![(0u32, patch.map_or(0.0, |p| p.pitch_shift))];
    let mut lean = vec![(0u32, 0f32)];
    let mut power = curve_power(patch.map_or(0.0, |p| p.bend_curve));
    for &(time, e) in song_events {
        let at = ticks.at(time);
        // (what begins on the last tick has no room to end)
        if at + 1 >= end {
            break;
        }
        match e.kind {
            EventKind::NoteOn { note, velocity, channel: c } if c == channel => {
                let (i, held) = last[note as usize & 127];
                if notes.get(i).is_some_and(|n| n.key == note && n.from == at) {
                    // the same key twice on one tick is one note
                    notes[i].velocity = notes[i].velocity.max(velocity);
                    notes[i].to = end - 1;
                    last[note as usize & 127].1 = true;
                    twice += 1;
                    continue;
                }
                if held {
                    notes[i].to = at;
                }
                last[note as usize & 127] = (notes.len(), true);
                notes.push(Note { key: note, velocity, from: at, to: end - 1, bend: None });
            }
            EventKind::NoteOff { note, channel: c } if c == channel => {
                let (i, held) = &mut last[note as usize & 127];
                if std::mem::take(held) {
                    notes[*i].to = at.max(notes[*i].from + 1);
                }
            }
            EventKind::Bend { note, channel: c, semitones, seconds } if c == channel => {
                let (i, held) = last[note as usize & 127];
                if held {
                    let by = ticks.at(time + seconds).max(at + 1);
                    notes[i].bend = Some(Bend { semitones, by, power });
                }
            }
            EventKind::Tune { channel: c, cents, .. } if c == channel => {
                tuned += 1;
                cents_most = if cents.abs() > cents_most.abs() { cents } else { cents_most };
            }
            // (without a track's name it is every piano's)
            EventKind::Param { param: Param::PnoPedal, value, channel: c } if piano && (c == channel || c == 0) => {
                pedal.push((at, (value * 127.0).round().clamp(0.0, 127.0) as u8));
            }
            // (one pedal and one `bend` under every track)
            EventKind::Param { param: Param::SustainPedal, value, .. } if patch.is_some() => {
                pedal.push((at, if value >= 0.5 { 127 } else { 0 }));
            }
            EventKind::Param { param: Param::PitchBendSemis, value, .. } if patch.is_some() => {
                lean.push((at, value));
            }
            EventKind::Param { param, value, channel: c } if c == channel && patch.is_some() => match param {
                Param::PitchShift => shift.push((at, value)),
                Param::BendCurve => power = curve_power(value),
                _ => {}
            },
            _ => {}
        }
    }

    if notes.is_empty() {
        let by_hand = |e: &SongEvent| match e.kind {
            EventKind::Guitar { channel: c, .. } | EventKind::Violin { channel: c, .. } => c == channel,
            _ => false,
        };
        return absent(match song.events.iter().any(by_hand) {
            true => "strings without keys, audio only",
            false => "no notes before the end",
        });
    }
    let mut left_out = Vec::new();
    if tuned > 0 {
        left_out.push(format!("notes tuned in cents ({tuned}, by up to {cents_most:.0})"));
    }
    if twice > 0 {
        left_out.push(format!("keys struck twice at one moment ({twice})"));
    }
    if channel == crate::vox::VOX_CHANNEL {
        left_out.push("its words".into());
    }

    let mut events: Vec<Placed> = vec![(0, Order::Control, meta(MetaMessage::TrackName(name.as_bytes())))];
    let control = |controller: u8, value: u8| {
        midi(MidiMessage::Controller { controller: u7::from(controller), value: u7::from(value) })
    };

    // Each start: from when the wheel may be there, its tick, and its bend,
    // if all that sounds with it bends alike: a wheel turns the whole
    // channel. It holds until the next start.
    let mut starts: Vec<(u32, u32, Option<Bend>)> = Vec::with_capacity(notes.len());
    let mut in_chords = 0;
    // (when what started before this tick has ended, and all so far)
    let (mut start, mut before, mut so_far) = (0, 0, 0);
    for note in &notes {
        if note.from > start {
            (start, before) = (note.from, so_far);
        }
        so_far = so_far.max(note.to);
        let early = note.from.saturating_sub(WHEEL_LEAD).max(before).min(note.from);
        let bend = note.bend.filter(|_| {
            let sounds_with = |n: &Note| n.from < note.to && note.from < n.to;
            let alike = |n: &Note| n.from == note.from && n.bend == note.bend;
            notes.iter().all(|n| alike(n) || !sounds_with(n))
        });
        in_chords += (note.bend.is_some() && bend.is_none()) as usize;
        starts.push((early, note.from, bend));
    }
    if in_chords > 0 {
        left_out.push(format!("bends inside a chord ({in_chords})"));
    }

    // The wheel: the pitch lane, `bend` and the notes' bends in one. A pitch
    // that stands still all along stays with the instrument's own knob.
    let still = |line: &[(u32, f32)]| line.iter().all(|&(at, v)| at == 0 || v == standing(line, 0));
    let bent = starts.iter().any(|s| s.2.is_some());
    let mut wheel = None;
    if bent || !still(&shift) || !still(&lean) || standing(&lean, 0) != 0.0 {
        let mut when: Vec<u32> = vec![0];
        when.extend(shift.iter().chain(&lean).map(|v| v.0));
        for &(early, from, bend) in &starts {
            when.push(early);
            if let Some(b) = bend {
                when.extend((from..b.by.min(end)).step_by(PER_BEAT as usize / 32));
                when.push(b.by.min(end - 1));
            }
        }
        when.retain(|&at| at < end);
        when.sort_unstable();
        when.dedup();
        let pitch: Vec<(u32, f32)> = when
            .into_iter()
            .map(|at| {
                let i = starts.partition_point(|s| s.0 <= at);
                let (_, from, bend) = i.checked_sub(1).map_or((0, 0, None), |i| starts[i]);
                let heard = at.max(from);
                let bend = bend.map_or(0.0, |b| {
                    let left = 1.0 - ((heard - from) as f32 / (b.by - from) as f32).min(1.0);
                    b.semitones * (1.0 - left.powf(b.power))
                });
                (at, standing(&shift, heard) + standing(&lean, heard) + bend)
            })
            .collect();
        let most = pitch.iter().fold(0f32, |m, p| m.max(p.1.abs()));
        if most > WHEEL_MAX {
            left_out.push(format!("pitch beyond {WHEEL_MAX} semitones (it goes to {most:.1})"));
        }
        let range = most.ceil().clamp(WHEEL_USUAL, WHEEL_MAX);
        wheel = Some(range as u8);
        if range > WHEEL_USUAL {
            // (127 and 127: nothing sent later is about the range)
            for (controller, value) in [(101, 0), (100, 0), (6, range as u8), (38, 0), (101, 127), (100, 127)] {
                events.push((0, Order::Control, control(controller, value)));
            }
        }
        let mut written = f32::NAN;
        for (at, semitones) in pitch {
            if (semitones - written).abs() < WHEEL_STEP {
                continue;
            }
            written = semitones;
            let turn = (semitones / range * 8192.0).round() + 8192.0;
            let bend = PitchBend(u14::from(turn.clamp(0.0, 16383.0) as u16));
            events.push((at, Order::Control, midi(MidiMessage::PitchBend { bend })));
        }
    }

    if pedal.iter().any(|p| p.1 > 0) {
        let mut foot = None;
        // up at the start unless the song says so there, and up at the end
        let start = (pedal[0].0 > 0).then_some((0, 0));
        for (at, value) in start.into_iter().chain(pedal).chain([(end - 1, 0)]) {
            if foot.replace(value) != Some(value) {
                events.push((at, Order::Control, control(64, value)));
            }
        }
    }

    for n in &notes {
        let key = u7::from(n.key);
        // (velocity 0 would be a note's end)
        let vel = u7::from((n.velocity * 127.0).round().clamp(1.0, 127.0) as u8);
        events.push((n.from, Order::On, midi(MidiMessage::NoteOn { key, vel })));
        events.push((n.to, Order::Off, midi(MidiMessage::NoteOff { key, vel: u7::from(0) })));
    }
    (events, Track { name: name.into(), channel, absent: None, notes: notes.len(), wheel, left_out })
}

/// Where a line of (tick, value) stands at a tick; it starts at tick 0.
fn standing(line: &[(u32, f32)], at: u32) -> f32 {
    line[line.partition_point(|v| v.0 <= at) - 1].1
}

fn meta(message: MetaMessage) -> TrackEventKind {
    TrackEventKind::Meta(message)
}

fn midi<'a>(message: MidiMessage) -> TrackEventKind<'a> {
    TrackEventKind::Midi { channel: u4::from(0), message }
}

/// Events on their ticks as a file's track, each counted from the one before.
fn chunk(mut events: Vec<Placed>) -> Vec<TrackEvent> {
    events.sort_by_key(|e| (e.0, e.1));
    let mut now = 0;
    let mut track: Vec<TrackEvent> = events
        .into_iter()
        .map(|(at, _, kind)| {
            let delta = u28::from(at - now);
            now = at;
            TrackEvent { delta, kind }
        })
        .collect();
    track.push(TrackEvent { delta: u28::from(0), kind: meta(MetaMessage::EndOfTrack) });
    track
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse_song_text;

    /// A file read back: its tracks by name, every event on its tick.
    fn read(bytes: &[u8]) -> Vec<(String, Vec<(u32, TrackEventKind<'_>)>)> {
        let file = Smf::parse(bytes).unwrap();
        assert_eq!(file.header, Header::new(Format::Parallel, Timing::Metrical(u15::from(960))));
        file.tracks
            .into_iter()
            .map(|track| {
                let (mut now, mut name) = (0, String::new());
                let mut events = Vec::new();
                for e in track {
                    now += e.delta.as_int();
                    match e.kind {
                        TrackEventKind::Meta(MetaMessage::TrackName(n)) => name = String::from_utf8_lossy(n).into(),
                        kind => events.push((now, kind)),
                    }
                }
                (name, events)
            })
            .collect()
    }

    /// (from, to, key, velocity) of a track's notes, by their starts.
    fn notes(events: &[(u32, TrackEventKind)]) -> Vec<(u32, u32, u8, u8)> {
        let mut out: Vec<(u32, u32, u8, u8)> = Vec::new();
        for &(at, kind) in events {
            let TrackEventKind::Midi { channel, message } = kind else { continue };
            assert_eq!(channel.as_int(), 0);
            match message {
                MidiMessage::NoteOn { key, vel } => {
                    assert!(vel.as_int() > 0);
                    out.push((at, u32::MAX, key.as_int(), vel.as_int()));
                }
                MidiMessage::NoteOff { key, .. } => {
                    let held = |n: &&mut (u32, u32, u8, u8)| n.2 == key.as_int() && n.1 == u32::MAX;
                    out.iter_mut().rev().find(held).expect("an end without a note").1 = at;
                }
                _ => {}
            }
        }
        assert!(out.iter().all(|n| n.0 < n.1 && n.1 != u32::MAX), "a note never ends");
        out
    }

    /// (tick, semitones) of a track's wheel, by the range the file sets.
    fn wheel(events: &[(u32, TrackEventKind)]) -> (u8, Vec<(u32, f32)>) {
        let (mut set, mut turns, mut range) = (Vec::new(), Vec::new(), 2);
        for &(at, kind) in events {
            match kind {
                TrackEventKind::Midi { message: MidiMessage::Controller { controller, value }, .. } => {
                    set.push((at, controller.as_int()));
                    range = if controller.as_int() == 6 { value.as_int() } else { range };
                }
                TrackEventKind::Midi { message: MidiMessage::PitchBend { bend }, .. } => {
                    turns.push((at, bend.as_f32() * range as f32));
                }
                _ => {}
            }
        }
        let far = [101, 100, 6, 38, 101, 100].map(|c| (0, c));
        assert_eq!(set, if range > 2 { &far[..] } else { &[] });
        (range, turns)
    }

    fn midi_of(text: &str) -> Written {
        write(&parse_song_text(text).unwrap_or_else(|e| panic!("{e}")), "a song", None).unwrap()
    }

    /// 64 bars of 7/4 through three tempo glides: every note on the tick it
    /// is written on, whatever the tempo does.
    #[test]
    fn sixty_four_bars_of_seven() {
        let bar = [(0.0, 1.5, 52, 1.0), (1.5, 0.5, 59, 0.5), (2.0, 0.3333, 64, 0.002), (3.25, 3.75, 67, 0.7)];
        let line: String = (0..64)
            .map(|_| "E3:1.5@1 B3:0.5@.5 E4:0.3333@.002 R:0.9167 G4:3.75@.7 |\n")
            .collect();
        let song = parse_song_text(&format!(
            "bpm 156\ngate 1\nmeter 7/4\nsection ROOM 0..56\nsection STILL m57..m65\n\
             automate bpm\n146 R:28 156:28@smooth R:336 150:14@smooth R:14 132:28@smooth\n\
             track keys vel=1\n{line}"
        ))
        .unwrap_or_else(|e| panic!("{e}"));
        let written = write(&song, "sevens", None).unwrap();
        assert_eq!((written.bars, written.tracks.len(), written.tracks[0].notes), (64, 1, 256));
        assert!(written.tracks[0].wheel.is_none() && written.tracks[0].left_out.is_empty());

        let file = read(&written.bytes);
        assert_eq!(file.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["sevens", "keys"]);
        let end = 64 * 7 * 960;
        assert!(file.iter().flat_map(|t| &t.1).all(|e| e.0 < end), "something opens a bar 65");
        let got = notes(&file[1].1);
        assert_eq!(got.len(), 256);
        for (i, n) in got.iter().enumerate() {
            let (from, beats, key, vel) = bar[i % 4];
            let on = (i / 4) as f64 * 7.0 + from;
            let tick = |beat: f64| ((beat * 960.0).round() as u32).min(end - 1);
            assert_eq!(*n, (tick(on), tick(on + beats), key, (vel * 127.0_f64).round().max(1.0) as u8), "note {i}");
        }

        let mut signatures = Vec::new();
        let mut markers = Vec::new();
        let mut tempos = 0;
        for (at, kind) in &file[0].1 {
            match kind {
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) => signatures.push((*at, *n, *d)),
                TrackEventKind::Meta(MetaMessage::Marker(name)) => markers.push((*at, *name)),
                TrackEventKind::Meta(MetaMessage::Tempo(_)) => tempos += 1,
                _ => {}
            }
        }
        assert_eq!(signatures, [(0, 7, 2)]);
        assert_eq!(markers, [(0, &b"ROOM"[..]), (56 * 7 * 960, &b"STILL"[..])]);
        assert!((10..200).contains(&tempos), "{tempos} tempos");
    }

    /// Written and read by Patina's own reader (midi_file.rs), a song with
    /// swing, `gate`, a moving tempo and seven beats to a bar plays the same
    /// notes, at the same seconds, as long and as loud.
    #[test]
    fn patina_reads_back_what_it_wrote() {
        /// (key, second, length, velocity), by key and second.
        fn played(song: &Song) -> Vec<(u8, f64, f64, f32)> {
            let mut notes: Vec<(u8, f64, f64, f32)> = Vec::new();
            for e in &song.events {
                match e.kind {
                    EventKind::NoteOn { note, velocity, .. } => notes.push((note, e.time, -1.0, velocity)),
                    EventKind::NoteOff { note, .. } => {
                        let held = notes.iter_mut().rfind(|n| n.0 == note && n.2 < 0.0);
                        held.map(|n| n.2 = e.time - n.1).expect("an end without a note");
                    }
                    _ => {}
                }
            }
            notes.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            notes
        }
        let low = "E2:1.5 E2:0.25@.3 R:0.25 G2:2 A2:1 B2:2 |\n".repeat(32);
        let high = "B4:0.25 C5:0.25@.9 D5:0.25 E5:0.25@.35 [G5 B5]:0.75 R:0.25 D5:0.5~+0.02 B4:4.5>A4 |\n".repeat(32);
        let song = parse_song_text(&format!(
            "bpm 96\nmeter 7/4\nautomate bpm\n96 R:20 171:60@exp R:30 71:40@smooth\n\
             track low vel=0.9\n{low}track high swing=0.64 vel=0.55\n{high}"
        ))
        .unwrap_or_else(|e| panic!("{e}"));
        let written = write(&song, "swung", None).unwrap();
        assert_eq!((written.bars, written.tracks[0].notes, written.tracks[1].notes), (32, 160, 256));
        let back = crate::midi_file::parse_midi(&written.bytes, Default::default()).unwrap();
        let (sent, came) = (played(&song), played(&back));
        assert_eq!(sent.len(), came.len());
        for (a, b) in sent.iter().zip(&came) {
            // (half a tick is 0.4 ms at the slowest, the tempos are good to
            // 0.1, and a note's end may be off by both of its ends)
            assert!(a.0 == b.0 && (a.1 - b.1).abs() < 7e-4 && (a.2 - b.2).abs() < 14e-4, "{a:?} came as {b:?}");
            assert!((a.3 - b.3).abs() < 0.005, "{a:?} came as {b:?}");
        }
    }

    /// A pitch lane and the bend of a lone note, or of a whole chord, turn
    /// the wheel; a bend inside a chord is on the list of what isn't there.
    #[test]
    fn pitch_turns_the_wheel() {
        let song = "gate 1\ntrack lead\nC4:2 D4:2>G4 E4:2 [C4 E4]:2>-1 [C4 E4>F4]:2 C4:2\n\
                    automate lead.pitch_shift\n0 0.5:2 R:10\n";
        let written = midi_of(song);
        assert_eq!(written.tracks[0].wheel, Some(6));
        assert_eq!(written.tracks[0].left_out, ["bends inside a chord (1)"]);
        let file = read(&written.bytes);
        let (range, turns) = wheel(&file[1].1);
        assert_eq!(range, 6);
        let at = |beat: f64| {
            let tick = (beat * 960.0) as u32;
            turns.iter().rfind(|t| t.0 <= tick).unwrap().1
        };
        let near = |beat: f64, semitones: f32| {
            assert!((at(beat) - semitones).abs() < 0.02, "{} at beat {beat}, not {semitones}", at(beat));
        };
        near(0.0, 0.0);
        near(1.0, 0.25);
        near(2.0, 0.5);
        near(3.0, 3.0);
        near(3.96875, 5.422);
        near(4.0, 0.5);
        near(7.0, 0.0);
        near(7.96875, -0.484);
        near(8.0, 0.5);
        near(9.5, 0.5);
        // where there is a gap, the wheel is there before the next note (a gap
        // is at most 80 ms long, whatever the gate: the note ends at 1766)
        let gaps = midi_of("gate 0.5\ntrack lead\nC4:2>D4 E4:2 F4:2\n");
        let file = read(&gaps.bytes);
        let (range, turns) = wheel(&file[1].1);
        assert_eq!((range, turns[0], *turns.last().unwrap()), (2, (0, 0.0), (1920 - 24, 0.0)));
        assert!(turns[turns.len() - 2].0 == 1766 && turns[turns.len() - 2].1 > 1.999, "{turns:?}");
        // a pitch that stands still belongs to the knob, not to the wheel
        let still = midi_of("track lead\nC4:4\nset lead.pitch_shift=0.3\n");
        assert_eq!(still.tracks[0].wheel, None);
    }

    /// A worn tape plays late, so the song sends its notes and its pedal early.
    /// The file has them where they are written, and as many bars.
    #[test]
    fn a_worn_tape_moves_no_note() {
        let song = |knobs: &str, bus: &str| {
            midi_of(&format!(
                "bpm 97\ngate 1\ntrack pno piano=felt {knobs}\n[C4 E4]:1 C4:1 C5:2 | R:3 G4:1\n\
                 automate pno.pno_pedal\n0 R:1 1 R:1 0.5\n\
                 track lead {knobs}\nC4:2 D4:2>G4 | E4:0.3333 R:0.6667 F4:3\n{bus}"
            ))
        };
        let plain = song("", "");
        assert_eq!(plain.bars, 2);
        for (knobs, bus) in [("wow=0.8", ""), ("", "bus old tracks=pno,lead wow=0.8 flutter=0.3\n")] {
            let taped = song(knobs, bus);
            assert_eq!(taped.bars, 2, "{knobs}{bus}");
            let (a, b) = (read(&plain.bytes), read(&taped.bytes));
            for (a, b) in a.iter().zip(&b) {
                assert_eq!(notes(&a.1), notes(&b.1), "{}: {knobs}{bus}", a.0);
            }
            assert!(a == b, "something else moved: {knobs}{bus}");
        }
    }

    /// The pedal goes down and up where the song says, half-way on a piano,
    /// and is up at the end; a key struck again ends its note.
    #[test]
    fn the_pedal_is_controller_64() {
        let written = midi_of(
            "gate 1\ntrack pno piano=felt\n[C4 C4]:1 C4:1 C5:2\nautomate pno.pno_pedal\n0 R:1 1 R:1 0.5\n\
             track syn\nC4:4\nautomate pedal\n1\n",
        );
        fn pedal(track: &[(u32, TrackEventKind)]) -> Vec<(u32, u8)> {
            let cc = |e: &(u32, TrackEventKind)| match e.1 {
                TrackEventKind::Midi { message: MidiMessage::Controller { controller, value }, .. } => {
                    assert_eq!(controller.as_int(), 64);
                    Some((e.0, value.as_int()))
                }
                _ => None,
            };
            track.iter().filter_map(cc).collect()
        }
        let file = read(&written.bytes);
        assert_eq!(pedal(&file[1].1), [(0, 0), (960, 127), (1920, 64), (3839, 0)]);
        assert_eq!(pedal(&file[2].1), [(0, 127), (3839, 0)]);
        let keys: Vec<_> = notes(&file[1].1).iter().map(|n| (n.0, n.1, n.2)).collect();
        assert_eq!(keys, [(0, 960, 60), (960, 1920, 60), (1920, 3839, 72)]);
        assert_eq!(written.tracks[0].left_out, ["keys struck twice at one moment (1)"]);
        // a pedal lane without a track's name is every piano's, and nobody else's
        let all = midi_of(
            "track one piano=felt\nC4:4\ntrack two piano=grand\nE4:4\ntrack syn\nG4:4\n\
             automate pno_pedal\n0 R:1 1 R:1 0.5\n",
        );
        let file = read(&all.bytes);
        for t in [1, 2] {
            assert_eq!(pedal(&file[t].1), [(0, 0), (960, 127), (1920, 64), (3839, 0)], "track {t}");
        }
        assert!(pedal(&file[3].1).is_empty());
    }

    /// Up to an end that is asked for: what comes after it isn't there, and a
    /// note held over it ends a tick before. A track that isn't there says why.
    #[test]
    fn a_song_can_end_early() {
        let song = parse_song_text(
            "bpm 120\nsection A 0..8\nsection REEL 20..24\ntrack a\nC4:4 >7 E4:4 >20 G4:4\n\
             track hats kit=909\nCH=x.x.x.x.x.x.x.x.\ntrack more kit=hats\n>4 CH\n\
             track key kit=909 gain=0\nBD\ntrack gtr guitar=steel\nE4:2\ntrack later\n>20 C4\n\
             bounce reel from 0..1 tracks=a\ntrack tape sample=@reel root=C4\nC4\n\
             track dawn gain=0\nC4\nautomate dawn.gain\n0 >10 1\n",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let written = write(&song, "short", Some(4.0)).unwrap();
        assert_eq!(written.bars, 2);
        let file = read(&written.bytes);
        assert_eq!(file.len(), 3, "a track without notes of its own has none in the file");
        assert_eq!(notes(&file[1].1).last(), Some(&(7 * 960, 8 * 960 - 1, 64, 102)));
        assert_eq!(notes(&file[1].1).len(), 2);
        let marker = |e: &&(u32, TrackEventKind)| matches!(e.1, TrackEventKind::Meta(MetaMessage::Marker(_)));
        assert_eq!(file[0].1.iter().filter(marker).count(), 1);
        assert_eq!((written.tracks[0].notes, written.tracks[1].notes), (2, 9));
        let absent: Vec<_> = written.tracks.iter().filter_map(|t| Some((&*t.name, t.absent.as_deref()?))).collect();
        assert_eq!(
            absent,
            [
                ("more", "its notes are in hats, whose board it plays"),
                ("key", "silent, its gain is 0"),
                ("gtr", "strings without keys, audio only"),
                ("later", "no notes before the end"),
                ("tape", "recordings, audio only"),
                // (it comes up after the end)
                ("dawn", "silent, its gain is 0"),
            ]
        );
        // of two chosen ones the song is as long, and nothing is said of the rest
        let two = write_tracks(&song, &[song.tracks[4].clone(), song.tracks[1].clone()], "two", None).unwrap();
        assert_eq!(two.bars, write(&song, "all", None).unwrap().bars);
        assert_eq!(two.tracks.iter().map(|t| (&*t.name, t.notes)).collect::<Vec<_>>(), [("gtr", 0), ("hats", 9)]);
        assert_eq!(read(&two.bytes).len(), 2);
    }
}
