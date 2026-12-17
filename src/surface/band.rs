// A track as a band: its notes, how loud it is at every beat, and how high.
//
// Loud is the track's gain times how hard a note is struck times where its
// envelope is; notes that sound together add up as the root of their squares.
// That is what the text says, not a measurement: a filter or an effect that
// makes a track quieter is not seen.

use super::paint::{LANE_PER_REACH, ROOM};
use crate::drums;
use crate::hand::Hand;
use crate::song::places::{By, Step, What};
use crate::song::{EventKind, Param, Song};
use crate::tune::notes;
use std::collections::{HashMap, VecDeque};

/// The band is worked out so many times a beat, from so many beats before the
/// song to so many behind it.
const STEPS: f64 = 32.0;
const BEFORE: f64 = 8.0;
const BEHIND: f64 = 12.0;

/// The drums from the floor up, as a song writes them, and the seconds in which
/// each falls to a third (by guess: the kits differ).
const DRUMS: [(&str, f32); 14] = [
    ("BD", 0.16),
    ("SD", 0.09),
    ("RS", 0.03),
    ("CP", 0.08),
    ("CH", 0.03),
    ("PH", 0.04),
    ("OH", 0.12),
    ("LT", 0.16),
    ("MT", 0.14),
    ("HT", 0.12),
    ("RD", 0.4),
    ("RB", 0.3),
    ("CR", 0.5),
    ("CX", 0.5),
];
/// So far apart are two drums, and all of them, as if they were semitones.
const DRUM_ROW: f64 = 2.6;
const DRUM_ROWS: f64 = 13.0;

/// The notes that begin with a step, if it has any: the beat, how hard, and which.
pub(super) fn notes_of(step: &Step) -> Option<(f64, f32, &[f64])> {
    let (on, vel, pitches) = match &step.what {
        What::Notes { on, vel, pitches } => (*on, *vel, pitches),
        What::Played { vel, pitches } => (step.beat, *vel, pitches),
        _ => return None,
    };
    (!pitches.is_empty()).then_some((on, vel, pitches.as_slice()))
}

/// A note as it is drawn. Beats are the song's.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Body {
    /// Its step in the text, and which of the step's notes it is.
    pub step: usize,
    pub note: usize,
    pub beat: f64,
    /// When it is let go.
    pub end: f64,
    /// A MIDI note, in fractions if need be. None: only its player knows.
    pub key: Option<f64>,
    /// How high it lies on its band, and the lowest and highest of its chord.
    pub high: f64,
    pub chord: (f64, f64),
    pub vel: f32,
    /// A drum's: the seconds in which it falls to a third.
    pub tail: Option<f32>,
}

/// The seconds of the song's beats.
#[derive(PartialEq)]
pub(super) struct Time(Vec<f64>);

impl Time {
    fn of(song: &Song, end: f64) -> Time {
        let at = |beat: f64| song.clock.time_of.as_ref().map_or(0.5 * beat, |time_of| time_of(beat));
        let (zero, first) = (at(0.0), at(1.0) - at(0.0));
        let count = ((BEFORE + end + BEHIND) * STEPS) as usize + 2;
        let beats = (0..count).map(|i| i as f64 / STEPS - BEFORE);
        Time(beats.map(|b| if b < 0.0 { zero + b * first } else { at(b) }).collect())
    }

    pub fn secs(&self, beat: f64) -> f64 {
        let at = ((beat + BEFORE) * STEPS).max(0.0);
        let i = (at as usize).min(self.0.len() - 2);
        self.0[i] + (at - i as f64) * (self.0[i + 1] - self.0[i])
    }

    pub fn beat(&self, secs: f64) -> f64 {
        let i = self.0.partition_point(|s| *s <= secs).clamp(1, self.0.len() - 1);
        let (a, b) = (self.0[i - 1], self.0[i]);
        ((i - 1) as f64 + (secs - a) / (b - a).max(1e-9)) / STEPS - BEFORE
    }
}

/// How a note swells and falls, as in envelope.rs. Seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Envelope {
    pub attack: f64,
    pub decay: f64,
    pub sustain: f64,
    pub release: f64,
}

/// Something struck or plucked that has no envelope of its own.
const STRUCK: Envelope = Envelope { attack: 0.003, decay: 1.2, sustain: 0.25, release: 0.25 };

impl Envelope {
    fn of(song: &Song, channel: u16) -> Envelope {
        let Some(p) = channel.checked_sub(1).and_then(|i| song.channels.get(i as usize)) else { return STRUCK };
        let secs = |x: f32| (x as f64).max(1e-3);
        Envelope {
            attack: secs(p.attack),
            decay: secs(p.decay),
            sustain: p.sustain.clamp(0.0, 1.0) as f64,
            release: secs(p.release),
        }
    }

    /// How loud a note is `t` seconds in that is let go after `held`; 1 at most.
    pub fn level(&self, t: f64, held: f64) -> f64 {
        let on = |t: f64| {
            if t < self.attack {
                1.25 * (1.0 - (-5f64.ln() * t / self.attack).exp())
            } else {
                self.sustain + (1.0 - self.sustain) * (-4.0 * (t - self.attack) / self.decay).exp()
            }
        };
        match t {
            _ if t < 0.0 => 0.0,
            _ if t < held => on(t),
            _ => on(held) * (-4.0 * (t - held) / self.release).exp(),
        }
    }
}

/// The tracks that share a level, and their notes in the order of the beats.
#[derive(Clone)]
pub(super) struct Band {
    /// The first track's.
    pub name: String,
    pub channel: u16,
    pub drums: bool,
    pub envelope: Envelope,
    /// What lies in the middle of its lane, and how far from it a note lies at most.
    pub middle: f64,
    pub reach: f64,
    pub bodies: Vec<Body>,
    /// The beat on which its round is over. What begins later isn't heard.
    round: f64,
    /// The drums it plays: each one's key, and how high its row lies.
    pub rows: Vec<(f64, f64)>,
    /// The gain, and from which second on.
    gain: Vec<(f64, f32)>,
    /// How loud it is, seen from afar and close up, and how high.
    far: Vec<f32>,
    near: Vec<f32>,
    most: [f32; 2],
    bend: Vec<f32>,
}

/// All of a song: the last track in the file on top, as a melody mostly is, and
/// the drums at the bottom.
pub(super) struct Score {
    pub bands: Vec<Band>,
    pub time: Time,
    /// The beat on which the last note or part is over, or the round.
    pub end: f64,
    /// The same with what lies behind the round.
    pub last: f64,
}

impl Score {
    /// `was` is the one before an edit: a band stays where it lay. The one that a hand
    /// `holds` something on does so in any case.
    pub fn of(hand: &Hand, was: Option<&Score>, holds: Option<&str>) -> Score {
        let song = &hand.song;
        let parts = song.clock.sections.values().map(|span| span.1);
        let steps = hand.steps.iter().filter(|s| s.by != By::Lane && s.end.is_finite());
        let notes = steps.filter(|s| notes_of(s).is_some());
        let last = notes.map(|s| s.end).chain(parts).fold(4.0, f64::max);
        // (one that goes round is as long as a round)
        let end = song.clock.round.map_or(last, |round| round.beats);
        let last = last.max(end);
        let time = Time::of(song, last);

        // When each key of each track is let go
        let mut offs: HashMap<(u16, u8), Vec<f64>> = HashMap::new();
        for e in &song.events {
            if let EventKind::NoteOff { note, channel } = e.kind {
                offs.entry((channel, note)).or_default().push(e.time);
            }
        }
        offs.values_mut().for_each(|all| all.sort_unstable_by(f64::total_cmp));

        let mut bands: Vec<Band> = Vec::new();
        for (name, channel) in &song.tracks {
            if bands.iter().all(|b| b.channel != *channel) {
                let was = was.and_then(|was| was.bands.iter().find(|b| b.name == *name));
                bands.push(Band::of(hand, name, *channel, &time, &offs, was, holds));
            }
        }
        // (one without a note is there if somebody can sing into it)
        bands.retain(|b| !b.bodies.is_empty() || matches!(hand.player(&b.name), Some(By::Keys | By::Drums)));
        bands.reverse();
        bands.iter_mut().for_each(|b| b.flow(&time));
        Score { bands, time, end, last }
    }
}

impl Band {
    /// Would both be painted the same? (Which steps of the text their notes come from is
    /// another matter.)
    pub fn looks_like(&self, other: &Band) -> bool {
        let Band { name: _, channel: _, drums, envelope, middle, reach, bodies, round, rows, gain, far, near, most, bend } = self;
        let same = |(a, b): (&Body, &Body)| Body { step: b.step, ..a.clone() } == *b;
        (*drums, *envelope, *round, *most) == (other.drums, other.envelope, other.round, other.most)
            && (*middle, *reach) == (other.middle, other.reach)
            && (rows, gain, far, near, bend) == (&other.rows, &other.gain, &other.far, &other.near, &other.bend)
            && bodies.len() == other.bodies.len()
            && bodies.iter().zip(&other.bodies).all(same)
    }

    fn of(
        hand: &Hand,
        name: &str,
        channel: u16,
        time: &Time,
        offs: &HashMap<(u16, u8), Vec<f64>>,
        was: Option<&Band>,
        holds: Option<&str>,
    ) -> Band {
        let song = &hand.song;
        let drums = drums::kit_for_channel(channel).is_some();
        let mut bodies = Vec::new();
        for (step, s) in hand.steps.iter().enumerate().filter(|(_, s)| s.channel == channel && s.by != By::Lane) {
            let body = |note, key: Option<f64>, vel, beat: f64, end: f64, tail| Body {
                step,
                note,
                beat,
                end: end.max(beat + 0.02),
                key,
                high: key.unwrap_or(f64::NAN),
                chord: (0.0, 0.0),
                vel,
                tail,
            };
            match notes_of(s) {
                Some((on, vel, pitches)) => {
                    let struck = time.secs(on);
                    // (swing lets it go later too)
                    let last = s.end + (on - s.beat).max(0.0);
                    bodies.extend(pitches.iter().enumerate().map(|(note, &key)| {
                        if drums {
                            let tail = tail_of(key);
                            return body(note, Some(key), vel, on, time.beat(struck + tail as f64), Some(tail));
                        }
                        let all = offs.get(&(channel, key.round() as u8));
                        let off = all.and_then(|all| all.get(all.partition_point(|t| *t < struck + 1e-3)));
                        let end = off.map_or(last, |secs| time.beat(*secs).min(last));
                        body(note, Some(key), vel, on, end, None)
                    }));
                }
                None if s.what == What::Other && hand.is_grip(step) => {
                    bodies.push(body(0, None, (0.8 * s.louder).min(1.0), s.beat, s.end, None));
                }
                _ => {}
            }
        }
        bodies.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.step.cmp(&b.step)));
        let mut band = Band {
            name: name.to_string(),
            channel,
            drums,
            envelope: Envelope::of(song, channel),
            middle: 0.0,
            reach: 0.0,
            bodies,
            round: song.clock.round.map_or(f64::INFINITY, |round| round.beats),
            rows: Vec::new(),
            gain: gain(song, channel),
            far: Vec::new(),
            near: Vec::new(),
            most: [0.0; 2],
            bend: Vec::new(),
        };
        band.stack(was, holds == Some(name));
        band
    }

    /// Lay the notes out: a key as high as it is, drums one over the other.
    fn stack(&mut self, was: Option<&Band>, held: bool) {
        let mut keys: Vec<f64> = self.bodies.iter().filter_map(|b| b.key).collect();
        if self.drums {
            let place = |key: f64| DRUMS.iter().position(|d| drums::note_from_name(d.0) == Some(key as u8)).unwrap_or(99);
            keys.sort_by(|a, b| place(*a).cmp(&place(*b)).then(a.total_cmp(b)));
            keys.dedup();
            let most = keys.len().max(2) as f64 - 1.0;
            let apart = DRUM_ROW.min(DRUM_ROWS / most);
            let high = |row: usize| (row as f64 - 0.5 * (keys.len() as f64 - 1.0)) * apart;
            self.rows = keys.iter().enumerate().map(|(row, key)| (*key, high(row))).collect();
            for b in &mut self.bodies {
                b.high = self.rows.iter().find(|row| Some(row.0) == b.key).map_or(0.0, |row| row.1);
            }
            self.middle = 0.0;
            self.reach = self.rows.iter().map(|row| row.1.abs()).fold(0.0, f64::max);
        } else {
            // (a few low notes don't pull the whole band out of its lane)
            keys.sort_by(f64::total_cmp);
            let some = keys.len() / 10;
            let ends = keys.get(some).zip(keys.iter().rev().nth(some));
            let middle = ends.map_or(60.0, |(low, high)| 0.5 * (low + high));
            let farthest = |middle: f64| keys.iter().map(|key| (key - middle).abs()).fold(0.0, f64::max);
            let reach = farthest(middle);
            // While somebody works on it, it stays where it lies, or all its notes would move
            // when one is let go: as long as none is outside of its lane, and they don't lie
            // much closer together than they have to
            let stays = was.filter(|was| {
                let room = was.reach.max(ROOM);
                let fits = farthest(was.middle) <= room * LANE_PER_REACH && room <= 1.5 * reach.max(ROOM);
                !was.drums && (held || fits)
            });
            (self.middle, self.reach) = stays.map_or((middle, reach), |was| (was.middle, was.reach));
            for b in &mut self.bodies {
                b.high = b.key.unwrap_or(self.middle);
            }
        }
        self.gather();
    }

    /// The key that lies so high, and how high that is. A drum machine has only the
    /// drums it plays, and a guitar's keys are not known.
    pub fn key_at(&self, high: f64) -> Option<(f64, f64)> {
        if self.drums {
            return self.rows.iter().copied().min_by(|a, b| (a.1 - high).abs().total_cmp(&(b.1 - high).abs()));
        }
        let key = high.round().clamp(0.0, 127.0);
        self.bodies.iter().any(|b| b.key.is_some()).then_some((key, key))
    }

    /// What a key is called here, if it has a name.
    pub fn name_of(&self, key: f64) -> Option<String> {
        if !self.drums {
            return Some(notes::name_of(100.0 * key));
        }
        let drum = DRUMS.iter().find(|d| drums::note_from_name(d.0) == Some(key as u8))?;
        Some(drum.0.to_string())
    }

    /// The whole track so many times as loud.
    pub fn turn_up(&mut self, by: f32) {
        if self.gain.is_empty() {
            self.gain.push((f64::NEG_INFINITY, 1.0));
        }
        self.gain.iter_mut().for_each(|(_, gain)| *gain *= by);
    }

    /// Each note knows how far its chord goes.
    pub fn gather(&mut self) {
        let mut chords: HashMap<usize, (f64, f64)> = HashMap::new();
        for b in &self.bodies {
            let c = chords.entry(b.step).or_insert((b.high, b.high));
            *c = (c.0.min(b.high), c.1.max(b.high));
        }
        self.bodies.iter_mut().for_each(|b| b.chord = chords[&b.step]);
    }

    /// Is a note ever heard? One behind the round's end isn't: it has no copper under it.
    pub fn hears(&self, b: &Body) -> bool {
        b.beat < self.round - 1e-3
    }

    /// How loud a note is `t` seconds in, of its own strength.
    pub fn level(&self, b: &Body, t: f64, held: f64) -> f64 {
        match b.tail {
            Some(tail) => (-t.max(0.0) / tail as f64).exp(),
            None => self.envelope.level(t, held),
        }
    }

    /// Work out how loud and how high it is.
    pub fn flow(&mut self, time: &Time) {
        let count = time.0.len();
        let (mut power, mut pitch) = (vec![0.0f32; count], vec![0.0f32; count]);
        for b in self.bodies.iter().filter(|b| self.hears(b)) {
            let struck = time.secs(b.beat);
            let held = time.secs(b.end) - struck;
            let rings = b.tail.map_or(held + self.envelope.release, |tail| 4.0 * tail as f64);
            // (drums have rows, so their band lies straight)
            let lies = if self.drums { 0.0 } else { (0.5 * (b.chord.0 + b.chord.1) - self.middle) as f32 };
            let from = ((b.beat + BEFORE) * STEPS).ceil().max(0.0) as usize;
            for i in from..count {
                // (a hit is over so soon that it is seen from the step before)
                let late = if b.tail.is_some() { time.0[i] - time.0[i.max(1) - 1] } else { 0.0 };
                let t = (time.0[i] - struck - late).max(0.0);
                if t > rings {
                    break;
                }
                let v = (b.vel as f64 * self.level(b, t, held)).powi(2) as f32;
                power[i] += v;
                pitch[i] += v * lies;
            }
        }
        let mut gain = self.gain.iter().peekable();
        let mut now = 1.0;
        let mut loud = Vec::with_capacity(count);
        for (secs, power) in time.0.iter().zip(&power) {
            while let Some((_, value)) = gain.next_if(|(from, _)| from <= secs) {
                now = *value;
            }
            loud.push(now * power.sqrt());
        }
        let wide = |beats: f64| (beats * STEPS) as usize;
        self.far = blur(loudest(&loud, wide(1.5)), 0.8 * STEPS);
        self.near = blur(loudest(&loud, wide(0.5)), 0.6 * STEPS);
        self.most = [&self.far, &self.near].map(|loud| loud.iter().copied().fold(0.0, f32::max));
        let weight = blur(power, 1.1 * STEPS);
        self.bend = blur(pitch, 1.1 * STEPS);
        let mut last = 0.0;
        for (bend, weight) in self.bend.iter_mut().zip(weight) {
            if weight > 1e-5 {
                last = *bend / weight;
            }
            *bend = last;
        }
    }

    /// How loud it is at a beat, from afar (`z` 0) or close up (1).
    pub fn loud(&self, beat: f64, z: f32) -> f32 {
        at(&self.far, beat) * (1.0 - z) + at(&self.near, beat) * z
    }

    /// As loud as it ever is.
    pub fn loudest(&self, z: f32) -> f32 {
        self.most[0] * (1.0 - z) + self.most[1] * z
    }

    /// The beat from which on there is a band, before its first note.
    pub fn begins(&self) -> f64 {
        let first = self.near.iter().zip(&self.far).position(|(a, b)| a.max(*b) > 0.02);
        first.map_or(0.0, |i| i as f64 / STEPS - BEFORE)
    }

    /// How far over the middle of its lane it lies there.
    pub fn bend(&self, beat: f64) -> f32 {
        at(&self.bend, beat)
    }
}

fn at(of: &[f32], beat: f64) -> f32 {
    let at = (beat + BEFORE) * STEPS;
    let i = at.floor();
    if i < 0.0 || i as usize >= of.len().saturating_sub(1) {
        return 0.0;
    }
    let (a, b) = (of[i as usize], of[i as usize + 1]);
    a + (b - a) * (at - i) as f32
}

fn tail_of(key: f64) -> f32 {
    let drum = DRUMS.iter().find(|d| drums::note_from_name(d.0) == Some(key as u8));
    drum.map_or(0.1, |d| d.1)
}

/// A track's gain, and from which second on.
fn gain(song: &Song, of: u16) -> Vec<(f64, f32)> {
    let level = song.events.iter().filter_map(|e| match e.kind {
        EventKind::Param { param: Param::TrackGain, value, channel } if channel == of => Some((e.time, value)),
        _ => None,
    });
    let mut level: Vec<_> = level.collect();
    level.sort_by(|a, b| a.0.total_cmp(&b.0));
    level
}

/// The largest value within `wide` places on either side.
pub(super) fn loudest(of: &[f32], wide: usize) -> Vec<f32> {
    let mut best: VecDeque<usize> = VecDeque::new();
    let mut out = Vec::with_capacity(of.len());
    for i in 0..of.len() + wide {
        if let Some(new) = of.get(i) {
            while best.back().is_some_and(|&k| of[k] <= *new) {
                best.pop_back();
            }
            best.push_back(i);
        }
        if i >= wide {
            let middle = i - wide;
            while best.front().is_some_and(|&k| k + wide < middle) {
                best.pop_front();
            }
            out.push(best.front().map_or(0.0, |&k| of[k]));
        }
    }
    out
}

/// Smooth over `sigma` places: three boxes one after the other are nearly a bell.
pub(super) fn blur(mut of: Vec<f32>, sigma: f64) -> Vec<f32> {
    let half = (0.5 * ((4.0 * sigma * sigma + 1.0).sqrt() - 1.0)).round() as usize;
    let last = of.len().saturating_sub(1);
    for _ in 0..3 {
        let from = |i: isize| of[i.clamp(0, last as isize) as usize] as f64;
        let mut sum: f64 = (0..=2 * half).map(|k| from(k as isize - half as isize)).sum();
        let mut out = Vec::with_capacity(of.len());
        for i in 0..of.len() as isize {
            out.push((sum / (2 * half + 1) as f64) as f32);
            sum += from(i + half as isize + 1) - from(i - half as isize);
        }
        of = out;
    }
    of
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(text: &str) -> Score {
        Score::of(&Hand::read(text, None).unwrap(), None, None)
    }

    /// A line longer than the round: what begins behind its end is there to be seen, and has
    /// no copper under it.
    #[test]
    fn copper_ends_with_the_round() {
        let score = score("bpm 120\nround 2 bars\ntrack a patch=init\nA3:4 B3:4 [C4 E4]:4\n");
        let band = &score.bands[0];
        assert_eq!((score.end, score.last), (8.0, 12.0));
        let hears: Vec<bool> = band.bodies.iter().map(|b| band.hears(b)).collect();
        assert_eq!(hears, [true, true, false, false]);
        for z in [0.0, 1.0] {
            assert!(band.loud(6.0, z) > 0.1 && band.loud(11.5, z) < 0.01, "{} {}", band.loud(6.0, z), band.loud(11.5, z));
        }
    }

    /// Bands lie as the file has them, from its end to its beginning, and tracks on
    /// one drum machine share a level and a band.
    #[test]
    fn what_shares_a_level_is_one_band() {
        let score = score(
            "bpm 120\ntrack beat kit=909\n(BD SD)x4\ntrack hats kit=beat\n(CH:0.5)x16\n\
             track bass\nC2:4 G2:4\ntrack lead\nR:4 E4:4\n",
        );
        let names: Vec<_> = score.bands.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["lead", "bass", "beat"]);
        assert_eq!((score.bands[2].bodies.len(), score.end), (24, 8.0));
        let high = |key: &str| {
            let key = drums::note_from_name(key).map(f64::from);
            score.bands[2].bodies.iter().find(|b| b.key == key).unwrap().high
        };
        assert!(high("BD") < high("SD") && high("SD") < high("CH"));
    }

    /// Twice as hard is twice as thick, half the gain half as thick, and where
    /// nothing sounds there is no band.
    #[test]
    fn a_band_is_as_thick_as_its_track_is_loud() {
        let at = |text: &str, beat: f64| {
            let score = score(&format!("bpm 120\ntrack a{text}"));
            (score.bands[0].loud(beat, 1.0), score.bands[0].loud(beat, 0.0))
        };
        let (near, far) = at("\nC4:8@0.8 R:24 C4:8@0.8", 4.0);
        assert!(near > 0.3 && far > 0.3, "{near} {far}");
        for text in ["\nC4:8@0.4 R:24 C4:8@0.4", " gain=0.5\nC4:8@0.8 R:24 C4:8@0.8"] {
            let half = at(text, 4.0);
            assert!((half.0 / near - 0.5).abs() < 0.01 && (half.1 / far - 0.5).abs() < 0.01, "{text:?}: {half:?}");
        }
        assert!(at("\nC4:8@0.8 R:24 C4:8@0.8", 22.0).0 < 0.01);
    }

    #[test]
    fn a_band_bends_with_its_notes() {
        let score = score("bpm 120\ntrack a\nC4:8 C5:8\n");
        let band = &score.bands[0];
        assert_eq!(band.middle, 66.0);
        assert!((band.bend(4.0) + 6.0).abs() < 0.3 && (band.bend(12.0) - 6.0).abs() < 0.3);
        // a note ends when it is let go, not where the next one begins
        assert!(band.bodies[0].end > 7.0 && band.bodies[0].end < 8.0, "{}", band.bodies[0].end);
    }

    #[test]
    fn beats_and_seconds_go_both_ways() {
        let score = score("bpm 88\nautomate bpm\n88 >8 60\ntrack a\nC4:16\n");
        for beat in [-3.0, 0.0, 0.4, 7.9, 12.5, 15.0] {
            let there = score.time.beat(score.time.secs(beat));
            assert!((there - beat).abs() < 1e-6, "{beat}: {there}");
        }
    }

    #[test]
    fn the_loudest_and_the_bell() {
        assert_eq!(loudest(&[0.0, 3.0, 0.0, 0.0, 1.0], 1), [3.0, 3.0, 3.0, 1.0, 1.0]);
        let mut one = vec![0.0; 101];
        one[50] = 1.0;
        let bell = blur(one, 5.0);
        let (sum, wide) = bell.iter().enumerate().fold((0.0, 0.0), |(sum, wide), (i, v)| {
            (sum + v, wide + v * (i as f32 - 50.0).powi(2))
        });
        assert!((sum - 1.0).abs() < 1e-4 && (wide.sqrt() - 5.0).abs() < 0.6, "{sum} {wide}");
    }
}
