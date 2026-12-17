// Auditioning: hear part of a song without rendering all of it.
//
// A composer changes eight bars and wants to hear those eight bars. The
// engine is one long recursion (tanks, tape, drifting oscillators), so the
// exact sound at bar 40 exists only by playing bars 1-39 first. What the ear
// needs is far less: the parameters standing where the automation left them,
// the notes that are being held, and the rooms filled. So a range render
//
//   1. picks a pre-roll point PREROLL_S before the range,
//   2. puts there, at one instant, everything that happened earlier and still
//      matters (`chase`, the word sequencers use for it): every parameter
//      change in order, the song clock, every note still down, the strings
//      still ringing,
//   3. plays from there and throws the pre-roll away.
//
// It is done by rewriting the parsed `Song`, not by a second engine: the
// result is an ordinary, shorter song, and every renderer (threads, stems,
// 16-bit) takes it unchanged.
//
// What is approximate, on purpose: free-running phases (oscillators, LFOs,
// tape wow) and the noise start elsewhere, a note already long held is
// struck afresh at the pre-roll point, echoes and tails older than the
// pre-roll are missing. What is not: tape-deck tracks (`sample=`, `vocal=`)
// and a recorded voice (`wav=`) sound minutes after the note that started
// them, so the deck alone is run up to the pre-roll point (it is cheap), and
// a take is at the same word it would be in the full render.
//
// `solo` and `mute` differ from a stem (`--render-stems`), which plays every
// voice and hears one: here the notes of tracks nobody hears are dropped, so
// a solo costs what the soloed track costs. A dropped track that keys a
// duck, excites a body or modulates a heard track stays in, unheard.

use crate::drums::kit_for_channel;
use crate::physical::{instrument_for_channel, InstrumentKind, INSTRUMENT_CHANNEL_BASE};
use crate::song::{EventKind, Param, Song, SongEvent};
use crate::voice_manager::{bus_for_channel, MIX_CHANNEL};
use crate::vox::VOX_CHANNEL;
use crate::worn::written;
use std::collections::{HashMap, HashSet};

/// Pre-roll, seconds, unless `--preroll` says otherwise. docs/performance.md
/// has the measurements it was chosen by.
pub const PREROLL_S: f64 = 3.0;
/// A pluck older than this is not struck again for the pre-roll.
pub(crate) const RING_S: f64 = 6.0;

/// What part of a song to render, and how: the flags `patina --render` and
/// the `bounce` example share.
#[derive(Clone, Debug, PartialEq)]
pub struct Audition {
    /// `A..B`, `A..`, `..B` or one section's name.
    pub range: Option<String>,
    pub preroll: f64,
    pub solo: Vec<String>,
    pub mute: Vec<String>,
}

impl Default for Audition {
    fn default() -> Self {
        Self { range: None, preroll: PREROLL_S, solo: Vec::new(), mute: Vec::new() }
    }
}

pub const USAGE: &str = "\
    --range <A..B>   render only this span: beats (16..32), bars (m5..m9),
                     section names (VERSE..CHORUS, B exclusive; VERSE alone;
                     CHORUS..; a name's end is NAME.end) or seconds
                     (12.5s..20s). What came before is approximated by a
                     pre-roll
    --preroll <S>    seconds played and thrown away before the range (default 3)
    --solo <a,b>     only these tracks (or buses), and only their cost
    --mute <a,b>     everything but these tracks (or buses)";

/// The tracks a render hears (None = all of them) and the seconds of
/// pre-roll to throw away before the first one it writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub heard: Option<Vec<u16>>,
    pub preroll_s: f64,
    /// Length of the range (None = to the song's end).
    pub length_s: Option<f64>,
    /// Where in the whole song the range starts, seconds.
    pub from_s: f64,
}

impl Cut {
    /// Of a render of `total` frames at 48 kHz: how many to throw away, and
    /// how many to keep after them.
    pub fn frames(&self, total: usize) -> (usize, usize) {
        let at = |s: f64| (s * 48000.0).round() as usize;
        let skip = at(self.preroll_s).min(total);
        (skip, (total - skip).min(self.length_s.map_or(usize::MAX, at)))
    }
}

impl Audition {
    /// Take this struct's flags out of `args`, leaving the rest.
    pub fn from_args(args: &mut Vec<String>) -> Result<Self, String> {
        let mut take = |flag: &str| -> Result<Option<String>, String> {
            let Some(i) = args.iter().position(|a| a == flag) else {
                return Ok(None);
            };
            if i + 1 >= args.len() || args[i + 1].starts_with("--") {
                return Err(format!("{flag} needs a value"));
            }
            args.remove(i);
            Ok(Some(args.remove(i)))
        };
        let list = |v: Option<String>| -> Vec<String> {
            v.map_or(Vec::new(), |v| {
                v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
            })
        };
        let range = take("--range")?;
        let preroll = match take("--preroll")? {
            None => PREROLL_S,
            Some(v) => v
                .trim_end_matches('s')
                .parse::<f64>()
                .ok()
                .filter(|s| s.is_finite() && *s >= 0.0)
                .ok_or_else(|| format!("--preroll takes seconds, got '{v}'"))?,
        };
        let (solo, mute) = (list(take("--solo")?), list(take("--mute")?));
        Ok(Self { range, preroll, solo, mute })
    }

    /// The part asked for, for what reads a song instead of playing it
    /// (midi_write.rs): the channels heard (None = all of them), and the
    /// range in seconds.
    pub fn part(&self, song: &Song) -> Result<(Option<Vec<u16>>, f64, Option<f64>), String> {
        let (from, to) = self.range.as_ref().map_or(Ok((0.0, None)), |spec| span(song, spec))?;
        Ok((self.heard(song)?, from, to))
    }

    /// Rewrite `song` into the part asked for.
    pub fn cut(&self, song: &mut Song) -> Result<Cut, String> {
        let mut cut = Cut { heard: self.heard(song)?, ..Cut::default() };
        if let Some(heard) = &cut.heard {
            drop_unheard(song, heard);
        }
        if let Some(spec) = &self.range {
            let (from, to) = span(song, spec)?;
            cut.preroll_s = from.min(self.preroll);
            cut.length_s = to.map(|t| t - from);
            cut.from_s = from;
            seek(song, from - cut.preroll_s, to);
        }
        Ok(cut)
    }

    fn heard(&self, song: &Song) -> Result<Option<Vec<u16>>, String> {
        if self.solo.is_empty() && self.mute.is_empty() {
            return Ok(None);
        }
        let solo = channels(song, &self.solo)?;
        let mute = channels(song, &self.mute)?;
        let mut heard: Vec<u16> = Vec::new();
        for &(_, ch) in &song.tracks {
            let wanted = self.solo.is_empty() || solo.contains(&ch);
            if wanted && !mute.contains(&ch) && ch != MIX_CHANNEL && !heard.contains(&ch) {
                heard.push(ch);
            }
        }
        // A bus is heard through its members (the engine opens the bus of a
        // heard member, and every member of a heard bus)
        heard.retain(|&ch| bus_for_channel(ch).is_none());
        if heard.is_empty() {
            return Err("no track is left to hear".into());
        }
        Ok(Some(heard))
    }
}

/// The channels `names` stand for; a bus stands for its members.
fn channels(song: &Song, names: &[String]) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    for n in names {
        let ch = song.tracks.iter().find(|(t, _)| t == n).map(|(_, c)| *c).ok_or_else(|| {
            let mut known: Vec<&str> = song.tracks.iter().map(|(t, _)| t.as_str()).collect();
            known.dedup();
            format!("no track named '{n}' (tracks: {})", known.join(" "))
        })?;
        out.push(ch);
        for (_, members) in song.mix.buses.iter().filter(|(b, _)| *b == ch) {
            out.extend(members);
        }
    }
    Ok(out)
}

/// The channel an event plays on (0: the panel, the whole instrument).
pub(crate) fn channel_of(kind: &EventKind) -> u16 {
    match *kind {
        EventKind::NoteOn { channel, .. }
        | EventKind::NoteOff { channel, .. }
        | EventKind::Param { channel, .. }
        | EventKind::Bend { channel, .. }
        | EventKind::Tune { channel, .. }
        | EventKind::Length { channel, .. }
        | EventKind::DuckHit { channel }
        | EventKind::SliceOn { channel, .. }
        | EventKind::Guitar { channel, .. }
        | EventKind::Violin { channel, .. } => channel,
        EventKind::VoxLead { .. } => VOX_CHANNEL,
        EventKind::Clock { .. } => 0,
    }
}

/// Drop the events of every track that is neither heard nor needed by one
/// that is.
pub(crate) fn drop_unheard(song: &mut Song, heard: &[u16]) {
    let mut need: HashSet<u16> = heard.iter().copied().collect();
    need.insert(0);
    need.insert(MIX_CHANNEL);
    loop {
        let before = need.len();
        for (bus, members) in &song.mix.buses {
            if members.iter().any(|m| need.contains(m)) {
                need.insert(*bus);
            }
        }
        // What these listen to, and all of it if that is a bus
        let mix = &song.mix;
        let routed = mix.routes.iter().map(|r| (r.dst, r.src));
        let ducked = mix.duck_keys.iter().map(|(dst, key)| (*dst, key.channel));
        let excited = song.instruments.iter().enumerate().filter_map(|(i, spec)| {
            Some((INSTRUMENT_CHANNEL_BASE + i as u16, spec.excite?))
        });
        let mut sources: Vec<u16> = routed
            .chain(mix.spec_sources.iter().copied())
            .chain(ducked)
            .chain(excited)
            .filter(|(dst, _)| need.contains(dst))
            .map(|(_, src)| src)
            .collect();
        for (_, members) in mix.buses.iter().filter(|(bus, _)| sources.contains(bus)).collect::<Vec<_>>() {
            sources.extend(members);
        }
        need.extend(sources);
        // The plain duck (`duck=`, no key) answers every kit's kick
        let ducks = song.events.iter().any(|e| {
            matches!(e.kind, EventKind::Param { param: Param::DuckAmount, value, channel }
                if value > 0.0 && need.contains(&channel))
        });
        if ducks {
            need.extend(
                song.tracks
                    .iter()
                    .map(|t| t.1)
                    .filter(|&c| kit_for_channel(c).is_some()),
            );
        }
        if need.len() == before {
            break;
        }
    }
    song.events.retain(|e| need.contains(&channel_of(&e.kind)));
}

/// `--range`'s span in seconds; the end is None when it runs to the end.
fn span(song: &Song, spec: &str) -> Result<(f64, Option<f64>), String> {
    let sections = &song.clock.sections;
    let known = || {
        let mut s: Vec<(&String, &(f64, f64))> = sections.iter().collect();
        s.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
        match s.is_empty() {
            true => "the song names no sections".to_string(),
            false => format!(
                "sections: {}",
                s.iter().map(|(n, r)| format!("{n} {}..{}", r.0, r.1)).collect::<Vec<_>>().join(", ")
            ),
        }
    };
    let seconds = |beat: f64| -> Result<f64, String> {
        match &song.clock.time_of {
            Some(f) => Ok(f(beat)),
            None => Err("a MIDI file's range is in seconds: --range 12s..20s".into()),
        }
    };
    let point = |p: &str| -> Result<f64, String> {
        if let Some(s) = p.strip_suffix('s').and_then(|s| s.parse::<f64>().ok()) {
            return Ok(s);
        }
        if let Ok(b) = p.parse::<f64>() {
            return seconds(b);
        }
        match crate::song::resolve_seek(p, sections, &song.clock.bars) {
            Ok(beat) => seconds(beat),
            Err(_) => Err(format!(
                "--range {spec}: '{p}' is not a beat or a section, nor a bar like m17 ({})",
                known()
            )),
        }
    };
    let (from, to) = match spec.split_once("..") {
        Some((a, b)) => (
            if a.is_empty() { 0.0 } else { point(a)? },
            if b.is_empty() { None } else { Some(point(b)?) },
        ),
        None => match sections.get(spec) {
            Some(&(a, b)) => (seconds(a)?, Some(seconds(b)?)),
            None => return Err(format!("--range {spec}: write A..B, or one section ({})", known())),
        },
    };
    if !(from.is_finite() && from >= 0.0) {
        return Err(format!("--range {spec}: starts before the song"));
    }
    if to.is_some_and(|t| !t.is_finite() || t <= from) {
        return Err(format!("--range {spec}: ends before it starts"));
    }
    let end = song.events.iter().map(SongEvent::at).fold(0.0, f64::max) + song.tail_seconds;
    if from >= end {
        return Err(format!("--range {spec}: the song ends at {end:.1} s"));
    }
    Ok((from, to))
}

/// Seconds a head started by this note could still be sounding, for a reel
/// that needs no note-off (None: it stops soon after its note-off).
fn reel_seconds(song: &Song, channel: u16) -> Option<f64> {
    let slot = crate::sampler::slot_for_channel(channel)?;
    let s = song.samplers.get(slot)?;
    let vocal = song.vocals.iter().any(|v| v.channel == channel);
    if s.cfg.mode != crate::sampler::PlayMode::OneShot && !vocal {
        return None;
    }
    if s.cfg.loop_pts.is_some() {
        return Some(f64::INFINITY);
    }
    // four times the reel covers two octaves down, or as much slowdown
    let secs = s.data.frames() as f64 / s.data.rate.max(1) as f64;
    Some(4.0 * secs / (s.cfg.speed as f64).clamp(0.03, 1.0))
}

/// Start `song` at `p` seconds and stop it at `to`: earlier events collapse
/// onto the new start (see the header), later ones move with it.
pub(crate) fn seek(song: &mut Song, p: f64, to: Option<f64>) {
    let total = to.unwrap_or_else(|| {
        song.events.iter().map(SongEvent::at).fold(0.0, f64::max) + song.tail_seconds
    }) - p;
    let events = std::mem::take(&mut song.events);
    // (a hit that goes through a worn tape is sent before the bar line it is on)
    let mix = &song.mix;
    if p <= 0.0 {
        song.events = events;
    } else {
        // Tracks whose sound is a recording under way: the deck itself is
        // run to `p` from the first head that could still be playing there
        let deck = |ch: u16| on_deck(ch, song.vox_wav.is_some());
        let mut lead_from = p;
        let mut down: HashMap<(u16, u8), f64> = HashMap::new();
        for e in events.iter().filter(|e| written(mix, e) < p) {
            match e.kind {
                EventKind::NoteOn { note, channel, .. } if deck(channel) => {
                    down.insert((channel, note), e.time);
                }
                EventKind::SliceOn { channel, hit } => {
                    down.insert((channel, hit.note), e.time);
                }
                EventKind::NoteOff { note, channel } if deck(channel) => {
                    // (one second is any release the deck has)
                    if let Some(on) = down.get(&(channel, note)).copied() {
                        if e.time + 1.0 < p {
                            down.remove(&(channel, note));
                        }
                        if channel == VOX_CHANNEL || reel_seconds(song, channel).is_some_and(|s| on + s > p) {
                            lead_from = lead_from.min(on);
                        }
                    }
                }
                _ => {}
            }
        }
        lead_from = down.values().copied().fold(lead_from, f64::min);
        let lead = lead_from < p;

        let mut chase = Chase::new(song, p);
        let mut later: Vec<SongEvent> = Vec::new();
        let mut deck_events: Vec<SongEvent> = Vec::new();
        for mut e in events {
            let on = written(mix, &e);
            if on >= p {
                if to.is_some_and(|t| e.at() + (on - e.time) >= t) {
                    continue;
                }
                e.time = (e.time - p).max(0.0);
                later.push(e);
                continue;
            }
            let ch = channel_of(&e.kind);
            if lead && ch != 0 && deck(ch) {
                // (a head from before that is done: only its knobs stand)
                if e.time >= lead_from || matches!(e.kind, EventKind::Param { .. }) {
                    e.time = (e.time - lead_from).max(0.0);
                    deck_events.push(e);
                }
                continue;
            }
            chase.tell(e);
        }
        let now = chase.into_now();
        song.lead_s = if lead { p - lead_from } else { 0.0 };
        song.lead = deck_events;
        song.events = now.into_iter().map(|kind| SongEvent { time: 0.0, kind }).chain(later).collect();
    }
    if to.is_some() {
        song.events.retain(|e| e.at() + (written(mix, e) - e.time) < total);
    }
    let last = song.events.iter().map(SongEvent::at).fold(0.0, f64::max);
    song.tail_seconds = (total - last).max(0.0);
}

/// Is the sound of this channel a recording? The voice box may sing one.
fn on_deck(channel: u16, sings_one: bool) -> bool {
    crate::sampler::slot_for_channel(channel).is_some() || (channel == VOX_CHANNEL && sings_one)
}

/// What stands at one moment of a song: all that has been done by then and still
/// counts. An engine that begins there is told it (`seek`); one that goes on with
/// another text is told where that differs (watch/turn.rs).
pub(crate) struct Chase {
    p: f64,
    /// Every knob turned so far, in order.
    pub knobs: Vec<EventKind>,
    /// The notes that are down: (channel, note), its note-on with its tuning, its
    /// length and its bends, and its note-off if only a pedal holds it.
    pub held: Vec<((u16, u8), Vec<SongEvent>)>,
    /// Physical strings: (channel, string), and what its hands last did.
    pub hands: Vec<((u16, u8, Hand), SongEvent)>,
    clock: Option<(f64, f64, f64)>,
    /// The syllable the voice is on, and whether its note has begun.
    sung: Option<(EventKind, bool)>,
    /// Pianos with the pedal down, whose lifted keys ring on; a lane without a
    /// track's name (channel 0) is every piano's.
    pedal: HashSet<u16>,
    pianos: Vec<u16>,
    /// The synth's own pedal, one for every keyboard track: a key lifted over it is
    /// still held.
    pub foot: bool,
    sings_one: bool,
    tuned: Option<SongEvent>,
    length: Option<SongEvent>,
}

impl Chase {
    pub fn new(song: &Song, p: f64) -> Self {
        let is_piano = |i: &crate::physical::InstrumentSpec| matches!(i.kind, InstrumentKind::Piano(_));
        let pianos = (INSTRUMENT_CHANNEL_BASE..).zip(&song.instruments).filter(|i| is_piano(i.1)).map(|i| i.0);
        Self {
            p,
            knobs: Vec::new(),
            held: Vec::new(),
            hands: Vec::new(),
            clock: None,
            sung: None,
            pedal: HashSet::new(),
            pianos: pianos.collect(),
            foot: false,
            sings_one: song.vox_wav.is_some(),
            tuned: None,
            length: None,
        }
    }

    /// The next thing done before that moment.
    pub fn tell(&mut self, mut e: SongEvent) {
        let sings_one = self.sings_one;
        let keyboard = |ch: u16| {
            !on_deck(ch, sings_one) && instrument_for_channel(ch).is_none() && kit_for_channel(ch).is_none()
        };
        let Self { p, held, pedal, sung, .. } = self;
        match e.kind {
            EventKind::Param { param, value, channel } => {
                if param == Param::PnoPedal {
                    for &piano in self.pianos.iter().filter(|&&c| channel == 0 || channel == c) {
                        if value > 0.5 {
                            pedal.insert(piano);
                        } else if pedal.remove(&piano) {
                            // the dampers come down on the lifted keys
                            held.retain(|h| h.0 .0 != piano || h.1.last().is_some_and(|e| !is_off(e)));
                        }
                    }
                }
                if param == Param::SustainPedal {
                    self.foot = value >= 0.5;
                    if !self.foot {
                        held.retain(|h| !keyboard(h.0 .0) || h.1.last().is_some_and(|e| !is_off(e)));
                    }
                }
                self.knobs.push(e.kind)
            }
            EventKind::Clock { beat, bpm } => self.clock = Some((e.time, beat, bpm)),
            EventKind::Tune { .. } => self.tuned = Some(e),
            EventKind::Length { .. } => self.length = Some(e),
            // a drum is hit, not held (and a MIDI file never lets go of it)
            EventKind::NoteOn { channel, .. } if kit_for_channel(channel).is_some() => self.tuned = None,
            EventKind::NoteOn { note, channel, .. } => {
                if let (VOX_CHANNEL, Some(s)) = (channel, &mut *sung) {
                    s.1 = true;
                }
                held.retain(|h| h.0 != (channel, note));
                let mut v: Vec<SongEvent> = self.tuned.take().into_iter().chain(self.length.take()).collect();
                v.push(e);
                held.push(((channel, note), v));
            }
            EventKind::Bend { note, channel, .. } => {
                if let Some(h) = held.iter_mut().find(|h| h.0 == (channel, note)) {
                    h.1.push(e);
                }
            }
            EventKind::NoteOff { note, channel } => {
                let rings = pedal.contains(&channel);
                let stays = self.foot && keyboard(channel);
                held.retain_mut(|h| {
                    let this = h.0 == (channel, note);
                    if this && (stays || rings && *p - h.1[0].time < RING_S) {
                        h.1.push(e.clone());
                        return true;
                    }
                    !this
                });
                // the last key up closes the syllable, unless it is the
                // next note's, begun early
                let down = |h: &((u16, u8), Vec<SongEvent>)| h.0 .0 == channel && !h.1.last().is_some_and(is_off);
                if channel == VOX_CHANNEL && !held.iter().any(down) {
                    *sung = sung.take().filter(|s| !s.1);
                }
            }
            EventKind::Guitar { .. } | EventKind::Violin { .. } => hand(&mut self.hands, e, *p),
            EventKind::VoxLead { ref mut next, .. } => {
                *next -= (*p - e.time) as f32;
                *sung = Some((e.kind, false));
            }
            // hits and picks that have been and gone
            EventKind::DuckHit { .. } | EventKind::SliceOn { .. } => {}
        }
    }

    /// The beat at that moment, and the tempo.
    pub fn clock(&self) -> Option<(f64, f64)> {
        self.clock.map(|(t, beat, bpm)| (beat + (self.p - t) * bpm / 60.0, bpm))
    }

    /// A held note as it is struck now: a glide that would be over by now is, and
    /// its length is what is left of it.
    pub fn struck(&self, note: &[SongEvent]) -> Vec<EventKind> {
        let left = |e: &SongEvent| {
            let mut kind = e.kind.clone();
            if let EventKind::Bend { seconds, .. } | EventKind::Length { seconds, .. } = &mut kind {
                *seconds = (*seconds - (self.p - e.time)).max(1e-3);
            }
            kind
        };
        note.iter().map(left).collect()
    }

    /// What the hands do on these tracks, left ones before right ones: fret, then pluck.
    pub fn hands_on(&self, tracks: &[u16]) -> Vec<EventKind> {
        let mut hands: Vec<_> = self.hands.iter().filter(|h| tracks.contains(&h.0 .0)).collect();
        hands.sort_by_key(|h| h.0 .2 == Hand::Sound);
        hands.into_iter().map(|h| h.1.kind.clone()).collect()
    }

    /// All of it, in the order in which an engine has to be told.
    fn into_now(mut self) -> Vec<EventKind> {
        let mut now = std::mem::take(&mut self.knobs);
        if let Some((beat, bpm)) = self.clock() {
            now.insert(0, EventKind::Clock { beat, bpm });
        }
        // (before the note-on that pitches and holds it)
        now.extend(self.sung.take().map(|s| s.0));
        for (_, note) in &self.held {
            now.extend(self.struck(note));
        }
        // (left hands before right ones: fret, then pluck)
        self.hands.sort_by_key(|h| h.0 .2 == Hand::Sound);
        now.extend(self.hands.into_iter().map(|h| h.1.kind));
        now
    }
}

fn is_off(e: &SongEvent) -> bool {
    matches!(e.kind, EventKind::NoteOff { .. })
}

/// What a hand last did to a string; one of each kind survives a seek.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Hand {
    Fret,
    Bend,
    Vibrato,
    Sound,
}

/// Every string at once (a strum, a bow stroke, `255`).
const ALL: u8 = 255;

/// Keep, per string, where the left hand stands and what is still ringing.
fn hand(hands: &mut Vec<((u16, u8, Hand), SongEvent)>, mut e: SongEvent, p: f64) {
    use crate::guitar::GtrEvent as G;
    use crate::strings::violin::VlnEvent as V;
    let ch = channel_of(&e.kind);
    debug_assert!(instrument_for_channel(ch).is_some());
    let (due, fresh) = (e.at(), p - e.at() < RING_S);
    let left = |span: &mut f64| *span = (*span - (p - due)).max(0.0);
    let (s, what) = match &mut e.kind {
        EventKind::Guitar { ev, ahead, .. } => {
            *ahead = 0.0;
            match ev {
                G::Nop => return,
                G::Fret { s, .. } => {
                    hands.retain(|h| h.0 != (ch, *s, Hand::Bend));
                    (*s, Hand::Fret)
                }
                G::Slide { s, secs, .. } => {
                    left(secs);
                    (*s, Hand::Fret)
                }
                G::Bend { s, secs, .. } => {
                    left(secs);
                    (*s, Hand::Bend)
                }
                G::Vibrato { s, .. } => (*s, Hand::Vibrato),
                G::Damp { s, .. } => {
                    let s = *s;
                    hands.retain(|h| {
                        !(h.0 .0 == ch && h.0 .2 == Hand::Sound && (s == ALL || h.0 .1 == s))
                    });
                    return;
                }
                G::Pluck { s, .. } => (*s, Hand::Sound),
                G::Strum { .. } => {
                    hands.retain(|h| !(h.0 .0 == ch && h.0 .2 == Hand::Sound));
                    (ALL, Hand::Sound)
                }
            }
        }
        EventKind::Violin { ev, ahead, .. } => {
            *ahead = 0.0;
            match ev {
                V::Nop => return,
                V::Finger { s, glide_secs, .. } => {
                    left(glide_secs);
                    (*s, Hand::Fret)
                }
                V::Vib { s, .. } => (*s, Hand::Vibrato),
                V::BowLift | V::Damp { .. } => {
                    hands.retain(|h| !(h.0 .0 == ch && h.0 .2 == Hand::Sound));
                    return;
                }
                V::Bow { .. } => {
                    hands.retain(|h| !(h.0 .0 == ch && h.0 .2 == Hand::Sound));
                    (ALL, Hand::Sound)
                }
                V::Pizz { s, .. } => (*s, Hand::Sound),
                // a hairpin joins where it has got to
                V::Swell { from, to, secs } => {
                    *from += (*to - *from) * ((p - due) / secs.max(1e-9)).clamp(0.0, 1.0) as f32;
                    left(secs);
                    (ALL, Hand::Bend)
                }
                V::Desks { secs, vel, vel_to, .. } => {
                    hands.retain(|h| !(h.0 .0 == ch && h.0 .2 == Hand::Sound));
                    if let Some(to) = *vel_to {
                        *vel += (to - *vel) * ((p - due) / secs.max(1e-9)).clamp(0.0, 1.0) as f32;
                    }
                    left(secs);
                    (ALL, Hand::Sound)
                }
            }
        }
        _ => return,
    };
    // A bow stroke lasts until it is lifted; a pluck dies on its own
    let bowed = matches!(e.kind, EventKind::Violin { ev: V::Bow { .. } | V::Desks { pizz: false, .. }, .. });
    hands.retain(|h| h.0 != (ch, s, what));
    if what != Hand::Sound || fresh || bowed {
        hands.push(((ch, s, what), e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{parse_song_text, render_offline, render_offline_set, render_offline_solo};

    const RATE: f32 = 48000.0;

    fn rms(x: &[(f32, f32)]) -> f32 {
        (x.iter().map(|(l, r)| l * l + r * r).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn db(a: f32, b: f32) -> f32 {
        20.0 * (a / b).log10()
    }

    fn cut(text: &str, a: Audition) -> Vec<(f32, f32)> {
        let mut song = parse_song_text(text).unwrap();
        let cut = a.cut(&mut song).unwrap();
        let pre = (cut.preroll_s * RATE as f64).round() as usize;
        let n = cut.length_s.map_or(usize::MAX, |s| (s * RATE as f64).round() as usize);
        render_offline_set(&song, RATE, cut.heard).skip(pre).take(n).collect()
    }

    fn range(r: &str) -> Audition {
        Audition { range: Some(r.into()), preroll: 1.0, ..Audition::default() }
    }

    const PADS: &str = "bpm 120\ntail 1\nsection A 0..8\nsection B 8..16\n\
        automate bpm\n120 90:8\n\
        track pad\n[C3 E3 G3]:16\n\
        track bass duck=0.8\n(E2:0.5 R:0.5)x16\n\
        track kick kit=909\n(BD R)x8\n";

    /// A range is as long as its beats are through the tempo lane, and as
    /// loud as the same span of the whole song, a chord held since before
    /// it included.
    #[test]
    fn a_range_sounds_like_its_span_of_the_song() {
        let song = parse_song_text(PADS).unwrap();
        let f = song.clock.time_of.clone().unwrap();
        let (a, b) = ((f(8.0) * 48000.0).round() as usize, (f(16.0) * 48000.0).round() as usize);
        let full: Vec<_> = render_offline_solo(&song, RATE, None).skip(a).take(b - a).collect();
        for spec in ["B", "8..16", "A.end..B.end"] {
            let part = cut(PADS, range(spec));
            assert!(part.len().abs_diff(b - a) <= 1, "{spec}: {} vs {}", part.len(), b - a);
            let d = db(rms(&part), rms(&full));
            assert!(d.abs() < 1.0, "{spec}: {d:.2} dB off");
        }
        // an open range runs through the tail
        let open = cut(PADS, range("B.."));
        assert!(open.len() > b - a + 40000, "{}", open.len());
        // from the top nothing is approximate
        let head = cut(PADS, range("..4"));
        let whole: Vec<_> = render_offline_solo(&song, RATE, None).take(head.len()).collect();
        assert_eq!(head, whole);
    }

    /// A recording started long before the range is at the place it would
    /// have reached.
    #[test]
    fn a_reel_under_way_is_at_its_place() {
        let text = "bpm 120\ntail 4\ntrack a\nC4:1 E4:1 G4:1 C5:1 D3:1 F5:1 A3:1 B4:1\n\
            bounce tune from 0..8 tracks=a\n\
            track mem sample=@tune mode=oneshot root=C3\n>8 C3:0.5 R:7.5\n";
        let full: Vec<_> = render_offline_solo(&parse_song_text(text).unwrap(), RATE, None).collect();
        let part = cut(text, range("13..14"));
        let at = (6.5 * 48000.0) as usize;
        // The best fit within 3 ms either way: the tape's wander, whose
        // phase starts elsewhere, moves both a little
        let fit = |lag: usize| {
            let (mut dot, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
            for (x, y) in full[at - 144 + lag..].iter().zip(&part) {
                dot += (x.0 * y.0) as f64;
                aa += (x.0 * x.0) as f64;
                bb += (y.0 * y.0) as f64;
            }
            assert!(aa > 1e-3, "the reel sounds");
            dot / (aa * bb).sqrt()
        };
        let r = (0..288).map(fit).fold(-1.0, f64::max);
        // (0.84 here; what is left is the room and the tape, modulated from
        // other phases. Half a beat off is another note, near 0.)
        assert!(r > 0.8, "correlation {r:.3}");
    }

    /// A sung note held into the range is still singing: the syllable began
    /// before the range did, ahead of its note.
    #[test]
    fn a_range_inside_a_sung_note_has_its_voice() {
        let both = |text: &str, from: usize, to: usize| {
            let song = parse_song_text(text).unwrap();
            let full: Vec<_> = render_offline_solo(&song, RATE, None)
                .skip(from * 48000)
                .take((to - from) * 48000)
                .collect();
            (rms(&cut(text, range(&format!("{from}..{to}")))), rms(&full))
        };
        let song = |score: &str| format!("bpm 60\ntail 0\ntrack choir vox\n{score}\n");
        // held since long before the pre-roll; then a pre-roll (from 7) that
        // starts between the consonant and its note
        for (score, from, to) in [("[A2 E3 A3]:12=AA", 8, 10), ("R:7 [A2 E3 A3]:6=S-AA", 8, 10)] {
            let (part, full) = both(&song(score), from, to);
            assert!(full > 1e-3, "{score}: the whole song sings ({full})");
            assert!(db(part, full).abs() < 2.0, "{score}: {part} in the range, {full} in the song");
        }
        // a syllable that is over stays over, and the next one has not begun
        let (part, full) = both(&song("[A2 E3 A3]:2=AA R:8 [A2 E3 A3]:2=AA"), 6, 8);
        assert!(part < full * 1.5 + 1e-4, "{part} in the range, {full} in the song");
    }

    /// Started inside a held word, its glide is sung before the next one as in
    /// the whole song: "go" closes to its "oo", which is darker.
    #[test]
    fn a_range_inside_a_word_has_its_glide() {
        let text = "bpm 60\ntail 0\ntrack v vox\nA2:12=OW A2:2=S-AA\n\
                    automate vox_level\n0\nautomate vox_dry\n1\n";
        let song = parse_song_text(text).unwrap();
        let whole: Vec<_> = render_offline_solo(&song, RATE, None).skip(11 * 48000).take(48000).collect();
        let bright = |y: &[(f32, f32)], from: usize, to: usize| {
            let y = &y[from * 48..to * 48];
            let steps: f32 = y.windows(2).map(|w| (w[1].0 - w[0].0).powi(2)).sum();
            (steps / y.iter().map(|v| v.0 * v.0).sum::<f32>()).sqrt()
        };
        // the S begins 895 ms into the range
        let (held, sung) = (bright(&whole, 300, 500), bright(&whole, 830, 890));
        let part = bright(&cut(text, range("11..12")), 830, 890);
        let old = parse_song_text(&text.replace("vox\nA2", "vox words=wait\nA2")).unwrap();
        assert!(old.mix.words_wait);
        let cut_off: Vec<_> = render_offline_solo(&old, RATE, None).skip(11 * 48000).take(48000).collect();
        let row = |y: &[(f32, f32)]| (30..90).step_by(5).map(|i| format!("{:.4}", bright(y, i * 10, i * 10 + 50))).collect::<Vec<_>>().join(" ");
        panic!("held {held} sung {sung} range {part} cut off {} | sung {} | cut off {}", bright(&cut_off, 830, 890), row(&whole), row(&cut_off));
    }

    /// A chord let go over the synth's sustain pedal sounds until the pedal
    /// lifts, in a range as in the song.
    #[test]
    fn a_range_keeps_what_the_pedal_holds() {
        let both = |lane: &str| {
            let text = format!("bpm 120\ntail 14\ntrack pad\n[C3 G3]:0.5\nautomate pedal\n{lane}\n");
            let song = parse_song_text(&text).unwrap();
            let full: Vec<_> =
                render_offline_solo(&song, RATE, None).skip(8 * 48000).take(4 * 48000).collect();
            (rms(&cut(&text, range("16..24"))), rms(&full))
        };
        let (part, full) = both("1");
        assert!(full > 1e-2, "the song holds the chord ({full})");
        assert!(db(part, full).abs() < 1.5, "{part} in the range, {full} in the song");
        // lifted at beat 4, long before the range
        let (part, full) = both("1 1:4 0:0.1");
        assert!(part < 1e-3 && full < 1e-3, "{part} in the range, {full} in the song");
    }

    /// A piano pedal's lane without a track's name holds the lifted keys of
    /// every piano; a lane with one lifts that piano's alone.
    #[test]
    fn one_pedal_lane_holds_every_piano() {
        let held = |lanes: &str| -> Vec<&'static str> {
            let text = format!(
                "bpm 120\ntail 8\ntrack one piano=felt\nC4:0.5\ntrack two piano=grand\nE4:0.5\n\
                 track syn\nG4:0.5\n{lanes}\n"
            );
            let mut song = parse_song_text(&text).unwrap();
            range("8..12").cut(&mut song).unwrap();
            let struck = |name: &&str| {
                let ch = song.tracks.iter().find(|t| t.0 == *name).unwrap().1;
                song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == ch))
            };
            ["one", "two", "syn"].into_iter().filter(struck).collect()
        };
        assert_eq!(held("automate pno_pedal\n1"), ["one", "two"]);
        assert_eq!(held("automate one.pno_pedal\n1"), ["one"]);
        // lifted at beat 2, before the range and its pre-roll
        assert!(held("automate pno_pedal\n1 1:2 0:0.1").is_empty());
        assert_eq!(held("automate pno_pedal\n1\nautomate one.pno_pedal\n1 1:2 0:0.1"), ["two"]);
    }

    /// The pedal is the synth's: a recording that ended is not started again
    /// because the pedal is still down.
    #[test]
    fn the_pedal_does_not_hold_the_tape() {
        let text = "bpm 120\ntail 24\ntrack a\nC4:1 E4:1\n\
            bounce tune from 0..2 tracks=a\n\
            track mem sample=@tune mode=oneshot root=C3\n>2 C3:0.5\n\
            automate pedal\n1\n";
        let mut song = parse_song_text(text).unwrap();
        let mem = song.tracks.iter().find(|t| t.0 == "mem").unwrap().1;
        let starts = |song: &Song| {
            let on = |e: &&SongEvent| matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == mem);
            song.lead.iter().chain(&song.events).filter(on).count()
        };
        assert_eq!(starts(&song), 1);
        range("40..44").cut(&mut song).unwrap();
        assert_eq!(starts(&song), 0, "the tape is struck again at the range's start");
    }

    /// A recording that ended long before the range stays ended, also when
    /// the deck is run ahead for another one.
    #[test]
    fn a_reel_that_is_over_is_not_played_again() {
        let text = "bpm 120\ntail 0\ntrack a\n(C4 E4 G4 C5)x2\n\
            bounce tune from 0..8 tracks=a\n\
            track old sample=@tune mode=oneshot root=C3\n>8 C3:0.5\n\
            track held sample=@tune loop gain=0 root=C3\n>44 C3:16\n";
        let full: Vec<_> = render_offline_solo(&parse_song_text(text).unwrap(), RATE, None).collect();
        let part = rms(&cut(text, range("48..56")));
        let (played, over) = (rms(&full[4 * 48000..8 * 48000]), rms(&full[24 * 48000..28 * 48000]));
        assert!(played > 1e-2 && over < 1e-3, "the song: {played} at beat 8, {over} at beat 48");
        assert!(part < 1e-3, "{part} in the range");
    }

    /// Drums hit before the range are not hit again where it starts: not a
    /// long note's, nor those of a MIDI file, whose drums have no note-off.
    #[test]
    fn a_range_does_not_hit_the_drums_again() {
        let hits = |midi: bool| {
            let mut song =
                parse_song_text("bpm 120\ntail 1\ntrack k kit=909\nBD SD OH:14 BD\n").unwrap();
            if midi {
                song.events.retain(|e| !matches!(e.kind, EventKind::NoteOff { .. }));
            }
            range("8..18").cut(&mut song).unwrap();
            let on = |e: &&SongEvent| matches!(e.kind, EventKind::NoteOn { .. });
            song.events.iter().filter(on).map(|e| e.time).collect::<Vec<_>>()
        };
        // (beat 16, from the pre-roll's start at beat 6)
        assert_eq!(hits(false), [5.0]);
        assert_eq!(hits(true), [5.0]);

        // A tuned hit takes its tuning with it: the next held note must not
        // carry it into the range
        let mut song =
            parse_song_text("bpm 120\ntail 1\ntrack k kit=909\nBD\ntrack pad\n>1 C3:16\n").unwrap();
        let hit = song.events.iter().position(|e| matches!(e.kind, EventKind::NoteOn { .. })).unwrap();
        let (time, EventKind::NoteOn { note, channel, .. }) = (song.events[hit].time, &song.events[hit].kind)
        else {
            unreachable!()
        };
        let kind = EventKind::Tune { note: *note, channel: *channel, cents: 500.0 };
        song.events.insert(hit, SongEvent { time, kind });
        range("8..16").cut(&mut song).unwrap();
        assert!(!song.events.iter().any(|e| matches!(e.kind, EventKind::Tune { .. })));
    }

    /// A solo keeps what keys and drives it, and drops the rest; its level
    /// is its stem's.
    #[test]
    fn a_solo_keeps_its_sources_and_drops_the_rest() {
        let a = Audition { solo: vec!["bass".into()], ..Audition::default() };
        let mut song = parse_song_text(PADS).unwrap();
        let bass = song.tracks.iter().find(|t| t.0 == "bass").unwrap().1;
        let pad = song.tracks.iter().find(|t| t.0 == "pad").unwrap().1;
        let stem: Vec<_> = render_offline_solo(&song, RATE, Some(bass)).collect();
        a.cut(&mut song).unwrap();
        let on = |c: u16| song.events.iter().any(|e| {
            matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == c)
        });
        assert!(on(bass) && !on(pad), "the pad is gone, the bass is not");
        assert!(on(crate::drums::DRUM_CHANNEL), "the kick still ducks it");
        let solo = cut(PADS, a);
        assert!(db(rms(&solo), rms(&stem)).abs() < 0.5);
        // muting the others is the same thing
        let m = Audition { mute: vec!["pad".into(), "kick".into()], ..Audition::default() };
        assert_eq!(solo, cut(PADS, m));
    }

    /// Every key of a duck stays in a solo, and a range dips on them all as
    /// the whole song does there.
    #[test]
    fn a_part_of_a_song_keeps_every_duck_key() {
        const TWO: &str = "bpm 120\ntail 1\nautomate reverb_wet\n0\nautomate echo\n0\n\
            track pad\n[C3 E3 G3]:16\n\
            track kick kit=909 gain=0\n(BD R)x8\n\
            track stab gain=0\n(R C5)x8\n\
            track bass duck=1 duck_from=kick@0.95,stab@0.6 duck_hold=0.2 duck_release=0.05\n\
            E3:16\n";
        let song = parse_song_text(TWO).unwrap();
        let at = |name: &str| song.tracks.iter().find(|t| t.0 == name).unwrap().1;
        let solo = |range: Option<&str>| Audition {
            range: range.map(Into::into),
            preroll: 1.0,
            solo: vec!["bass".into()],
            ..Audition::default()
        };
        let mut part = parse_song_text(TWO).unwrap();
        solo(None).cut(&mut part).unwrap();
        let on = |c: u16| part.events.iter().any(|e| {
            matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == c)
        });
        assert!(on(at("kick")) && on(at("stab")) && !on(at("pad")));

        // Beats 8 and 9: a kick, then a stab. How far each dips the bass,
        // next to the same moment of the same bass undipped: its detuned
        // oscillators beat, so its level moves by several dB on its own
        let flat = TWO.replace("duck=1", "duck=0");
        let whole = |song: &Song| -> Vec<(f32, f32)> {
            render_offline_solo(song, RATE, Some(at("bass"))).collect()
        };
        let (full, full_flat) = (whole(&song), whole(&parse_song_text(&flat).unwrap()));
        let part = cut(TWO, solo(Some("8..12")));
        let part_flat = cut(&flat, solo(Some("8..12")));
        let dip = |ducked: &[(f32, f32)], plain: &[(f32, f32)], beat: f64| {
            let i = |s: f64| ((beat * 0.5 + s) * RATE as f64) as usize;
            let held = i(0.005)..i(0.195);
            db(rms(&ducked[held.clone()]), rms(&plain[held]))
        };
        for (beat, what, share) in [(0.0, "kick", 0.95), (1.0, "stab", 0.6)] {
            let asked = db(1.0 - share, 1.0);
            let in_song = dip(&full, &full_flat, 8.0 + beat);
            let in_range = dip(&part, &part_flat, beat);
            assert!(
                (in_song - asked).abs() < 1.0 && (in_range - asked).abs() < 1.0,
                "{what}: {asked:.1} dB asked, {in_song:.1} in the song, {in_range:.1} in the range"
            );
        }
    }

    /// A range that starts inside a long note hears how loud that note is, and
    /// a solo keeps the track it is ducked by, unheard.
    #[test]
    fn a_range_inside_a_held_note_keeps_the_others_down() {
        const HELD: &str = "bpm 120\ngate 1\ntail 0\nautomate reverb_wet\n0\nautomate echo\n0\n\
            track vox gain=0\nR:2 C4:12 R:2\n\
            track bass duck=0.5 duck_from=vox.level duck_level=-60\nE3:16\n";
        let flat = HELD.replace("duck=0.5", "duck=0");
        let whole = |text: &str| -> Vec<(f32, f32)> {
            render_offline(&parse_song_text(text).unwrap(), RATE).collect()
        };
        let part = |text: &str| {
            cut(text, Audition { range: Some("8..12".into()), preroll: 1.0, solo: vec!["bass".into()], ..Audition::default() })
        };
        let dip = |ducked: &[(f32, f32)], plain: &[(f32, f32)], from: f64| {
            let i = |s: f64| ((from + s) * RATE as f64) as usize;
            let span = i(0.05)..i(1.9);
            db(rms(&ducked[span.clone()]), rms(&plain[span]))
        };
        let in_song = dip(&whole(HELD), &whole(&flat), 4.0);
        let in_range = dip(&part(HELD), &part(&flat), 0.0);
        assert!((in_song + 6.02).abs() < 0.3 && (in_range + 6.02).abs() < 0.3, "{in_song:.2} in the song, {in_range:.2} in the range");
    }

    /// A track that is ducked by a bus dips in a solo and in its stem as it
    /// does in the song, whatever on that bus is heard: a drum, a plain synth
    /// track, one whose strip has an EQ.
    #[test]
    fn a_solo_hears_the_whole_bus_that_ducks_it() {
        const HITS: &str = "bpm 120\ngate 1\ntail 0\nautomate reverb_wet\n0\nautomate echo\n0\n\
            track kick kit=909\nR:2 BD R:5\n\
            track stab\nR:4 C5:0.5 R:3.5\n\
            track bell eq_low=3\nR:6 C5:0.5 R:1.5\n\
            track pad duck=0.5 duck_from=hits.onset duck_hold=0.3 duck_release=0.05\n[C3 E3 G3]:8\n\
            bus hits tracks=kick,stab,bell\n";
        let loud = HITS.replace("hits.onset", "hits.level duck_level=-50");
        let flat = HITS.replace("duck=0.5", "duck=0");
        let stem = |text: &str| -> Vec<(f32, f32)> {
            let song = parse_song_text(text).unwrap();
            let pad = song.tracks.iter().find(|t| t.0 == "pad").unwrap().1;
            render_offline_solo(&song, RATE, Some(pad)).collect()
        };
        let solo = |text: &str, names: &[&str]| {
            cut(text, Audition { solo: names.iter().map(|n| n.to_string()).collect(), ..Audition::default() })
        };
        // (seconds in which nothing that is heard plays but the pad)
        for (what, ducked, plain, hits) in [
            ("the stem", stem(HITS), stem(&flat), &[1.0, 2.0, 3.0][..]),
            ("the stem, by level", stem(&loud), stem(&flat), &[1.0, 2.0, 3.0][..]),
            ("the pad alone", solo(HITS, &["pad"]), solo(&flat, &["pad"]), &[1.0, 2.0, 3.0][..]),
            ("the pad and the stab", solo(HITS, &["pad", "stab"]), solo(&flat, &["pad", "stab"]), &[1.0][..]),
        ] {
            let dip = |from: f64, to: f64| {
                let span = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
                db(rms(&ducked[span.clone()]), rms(&plain[span]))
            };
            assert!(dip(0.3, 0.9).abs() < 0.3, "{what}, before any hit: {:.2} dB", dip(0.3, 0.9));
            for &at in hits {
                let got = dip(at + 0.05, at + 0.25);
                assert!((got + 6.02).abs() < 0.3, "{what}, the hit at {at} s: {got:.2} dB, not -6");
            }
        }
    }

    /// A member of one bus, soloed in a song with two, does not bring its
    /// bus mates (each further bus used to widen the solo again).
    #[test]
    fn a_solo_through_the_first_of_two_buses_is_alone() {
        let song = |loud: bool| {
            format!(
                "bpm 120\ntail 0\ntrack a\nR:4\ntrack b\n{}\ntrack c\nC3:4\ntrack d\nC4:4\n\
                 bus one tracks=a,b\nbus two tracks=c,d\n",
                if loud { "C4:4" } else { "R:4" }
            )
        };
        let s = parse_song_text(&song(true)).unwrap();
        let a = s.tracks.iter().find(|t| t.0 == "a").unwrap().1;
        let out: Vec<_> = render_offline_solo(&s, RATE, Some(a)).collect();
        assert!(rms(&out) < 1e-3, "{}", rms(&out));
    }

    #[test]
    fn a_range_counts_in_bars_too() {
        let song = parse_song_text(PADS).unwrap();
        for (bars, beats) in [("m2..m4", "4..12"), ("m3+1..", "9.."), ("A+2..B-1", "2..7")] {
            assert_eq!(span(&song, bars).unwrap(), span(&song, beats).unwrap(), "{bars}");
        }
    }

    #[test]
    fn a_bad_range_says_why() {
        let bad = |r: &str| {
            let mut song = parse_song_text(PADS).unwrap();
            range(r).cut(&mut song).unwrap_err()
        };
        assert!(bad("NOPE").contains("A 0..8, B 8..16"));
        assert!(bad("8..NOPE").contains("not a beat or a section"));
        assert!(bad("8..4").contains("ends before"));
        assert!(bad("400..500").contains("the song ends at"));
        let mut song = parse_song_text(PADS).unwrap();
        let e = Audition { solo: vec!["celesta".into()], ..Audition::default() }.cut(&mut song);
        assert!(e.unwrap_err().contains("pad bass kick"));
    }

    #[test]
    fn flags_leave_the_other_arguments() {
        let mut args: Vec<String> =
            "a.song --solo x,y --range A..B out.wav --preroll 2s".split(' ').map(Into::into).collect();
        let a = Audition::from_args(&mut args).unwrap();
        assert_eq!(args, ["a.song", "out.wav"]);
        assert_eq!((a.preroll, a.solo.len(), a.range.as_deref()), (2.0, 2, Some("A..B")));
        assert!(Audition::from_args(&mut vec!["--range".to_string()]).is_err());
    }
}
