// What the song asks for, note by note: when each one starts and ends, and
// at which pitch. Read off the parsed events, so it is what the engine is
// told, with every phrase, chord and strum already spelled out.

use crate::drums::{kit_for_channel, DrumVoice};
use crate::guitar::{FretMove, GtrEvent};
use crate::physical::{instrument_for_channel, InstrumentKind};
use crate::sampler::slot_for_channel;
use crate::song::{EventKind, Param, Song};
use crate::strings::violin::VlnEvent;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Note {
    pub channel: u16,
    /// Seconds from the first sample that is listened to.
    pub start: f64,
    pub end: f64,
    /// A MIDI key and its fraction. None: a drum, a slice, a harmonic, a bell.
    pub pitch: Option<f32>,
    /// It bends, slides or flies past, so its pitch is not one number.
    pub moves: bool,
    /// It sounds on until it is let go: a key or a bow, not a pluck.
    pub held: bool,
    /// It is a kick drum.
    pub kick: bool,
}

/// What each string is stopped at, or a key's cents.
type Hands = HashMap<(u16, u8), f32>;

/// The notes being written down, and the one sounding on each key or string.
struct Scribe {
    notes: Vec<Note>,
    on: HashMap<(u16, u8), usize>,
    last: f64,
}

impl Scribe {
    fn begin(&mut self, key: (u16, u8), start: f64, pitch: Option<f32>, held: bool) {
        self.end(key, start);
        self.on.insert(key, self.notes.len());
        self.notes.push(Note { channel: key.0, start, end: self.last, pitch, moves: false, held, kick: false });
    }

    fn end(&mut self, key: (u16, u8), at: f64) {
        if let Some(i) = self.on.remove(&key) {
            self.notes[i].end = at.max(self.notes[i].start);
        }
    }

    fn end_all(&mut self, channel: u16, at: f64) {
        let keys: Vec<_> = self.on.keys().filter(|k| k.0 == channel).copied().collect();
        keys.into_iter().for_each(|k| self.end(k, at));
    }

    fn moves(&mut self, key: (u16, u8)) {
        if let Some(i) = self.on.get(&key) {
            self.notes[*i].moves = true;
        }
    }
}

/// Every note of `song` in the order they start, with `zero` seconds of it
/// before the first sample that is listened to.
pub(super) fn notes(song: &Song, zero: f64) -> Vec<Note> {
    let last = song.events.iter().map(|e| e.at()).fold(0.0, f64::max) + song.tail_seconds - zero;
    let mut s = Scribe { notes: Vec::new(), on: HashMap::new(), last };
    let kind = |ch: u16| instrument_for_channel(ch).and_then(|i| song.instruments.get(i)).map(|i| &i.kind);
    let (mut stop, mut cents) = (Hands::new(), Hands::new());
    let flying = flying(song);
    // Strings, bells and plates that are bowed sound for as long as the note
    let bowed = |ch: u16| {
        song.events.iter().any(|e| match e.kind {
            EventKind::Param { param: Param::StrExcite | Param::ModalExcite, value, channel } => {
                channel == ch && value == 2.0
            }
            EventKind::Param { param: Param::PltExcite, value, channel } => channel == ch && value == 1.0,
            _ => false,
        })
    };
    let bowed: Vec<u16> = (0..song.instruments.len())
        .map(|i| crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16)
        .filter(|ch| bowed(*ch))
        .collect();
    for e in &song.events {
        let t = e.at() - zero;
        match &e.kind {
            &EventKind::Tune { note, channel, cents: c } => {
                cents.insert((channel, note), c);
            }
            &EventKind::NoteOn { note, channel, .. } => {
                let key = (channel, note);
                let off = cents.remove(&key).unwrap_or(0.0);
                let bell = matches!(kind(channel), Some(InstrumentKind::Modal(_) | InstrumentKind::Plate(_)));
                let drum = kit_for_channel(channel).is_some() || slot_for_channel(channel).is_some();
                let rings = matches!(kind(channel), Some(k) if !matches!(k, InstrumentKind::Additive(_) | InstrumentKind::Growl(_)));
                let struck = drum || rings && !bowed.contains(&channel);
                s.begin(key, t, (!drum && !bell).then(|| note as f32 + off / 100.0), !struck);
                if let (Some(n), Some(_)) = (s.notes.last_mut(), kit_for_channel(channel)) {
                    n.kick = matches!(DrumVoice::for_note(note), Some(DrumVoice::Kick));
                }
            }
            &EventKind::NoteOff { note, channel } => s.end((channel, note), t),
            &EventKind::Bend { note, channel, .. } => s.moves((channel, note)),
            EventKind::SliceOn { channel, hit } => s.begin((*channel, hit.note), t, None, false),
            EventKind::Guitar { channel, ev, .. } => {
                let Some(InstrumentKind::Guitar(g)) = kind(*channel) else { continue };
                let open = |i: u8| g.tuning.get(i as usize).map(|p| p + g.capo as f32);
                let at = |stop: &Hands, i: u8| Some(open(i)? + stop.get(&(*channel, i)).unwrap_or(&0.0));
                match *ev {
                    GtrEvent::Fret { s: i, fret, how } => {
                        stop.insert((*channel, i), fret.max(0.0));
                        let ringing = s.on.contains_key(&(*channel, i));
                        s.end((*channel, i), t);
                        if ringing && fret >= 0.0 && how != FretMove::Place {
                            s.begin((*channel, i), t, at(&stop, i), false);
                        }
                    }
                    GtrEvent::Slide { s: i, fret, .. } => {
                        s.moves((*channel, i));
                        stop.insert((*channel, i), fret);
                    }
                    GtrEvent::Bend { s: i, .. } => s.moves((*channel, i)),
                    GtrEvent::Pluck { s: i, dead, harm, .. } => {
                        let pitch = at(&stop, i).filter(|_| !dead && harm.is_none());
                        s.begin((*channel, i), t, pitch, false);
                    }
                    GtrEvent::Strum { ref frets, up, top, chuck, .. } => {
                        for (i, fret) in frets.iter().enumerate() {
                            let i = i as u8;
                            let reached = if up { i < top } else { i + top >= frets.len() as u8 };
                            match fret {
                                Some(f) if reached => {
                                    stop.insert((*channel, i), *f);
                                    s.begin((*channel, i), t, at(&stop, i).filter(|_| !chuck), false);
                                }
                                Some(_) => {}
                                None => s.end((*channel, i), t),
                            }
                        }
                    }
                    GtrEvent::Damp { s: 255, .. } => s.end_all(*channel, t),
                    GtrEvent::Damp { s: i, .. } => s.end((*channel, i), t),
                    GtrEvent::Vibrato { .. } | GtrEvent::Nop => {}
                }
            }
            EventKind::Violin { channel, ev, .. } => {
                let open = |i: u8| match kind(*channel) {
                    Some(InstrumentKind::Violin(v)) => v.tuning.get(i as usize).copied(),
                    Some(InstrumentKind::Section(v)) => v.tuning.get(i as usize).copied(),
                    _ => None,
                };
                // (a harmonic's stop is kept as NaN: it sounds elsewhere)
                let at = |stop: &Hands, i: u8| {
                    Some(open(i)? + stop.get(&(*channel, i)).unwrap_or(&0.0)).filter(|p| p.is_finite())
                };
                match ev {
                    VlnEvent::Finger { s: i, stop: to, glide_secs, harmonic } => {
                        let to = if harmonic.is_some() { f32::NAN } else { to.unwrap_or(0.0) };
                        stop.insert((*channel, *i), to);
                        if *glide_secs > 0.0 {
                            s.moves((*channel, *i));
                        }
                    }
                    VlnEvent::Bow { strings, .. } => {
                        for (i, bowed) in strings.iter().enumerate() {
                            match bowed {
                                true => s.begin((*channel, i as u8), t, at(&stop, i as u8), true),
                                false => s.end((*channel, i as u8), t),
                            }
                        }
                    }
                    VlnEvent::Pizz { s: i, .. } => s.begin((*channel, *i), t, at(&stop, *i), false),
                    VlnEvent::BowLift | VlnEvent::Damp { s: 255 } => s.end_all(*channel, t),
                    VlnEvent::Damp { s: i } => s.end((*channel, *i), t),
                    VlnEvent::Desks { notes, secs, pizz, harmonic, .. } => {
                        s.end_all(*channel, t);
                        for n in notes {
                            s.notes.push(Note {
                                channel: *channel,
                                start: t,
                                end: t + secs,
                                pitch: Some(n.midi).filter(|_| harmonic.is_none()),
                                moves: n.to.is_some(),
                                held: !pizz,
                                kick: false,
                            });
                        }
                    }
                    VlnEvent::Vib { .. } | VlnEvent::Swell { .. } | VlnEvent::Nop => {}
                }
            }
            _ => {}
        }
    }
    s.notes.iter_mut().filter(|n| flying.contains(&n.channel)).for_each(|n| n.moves = true);
    s.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    s.notes
}

/// The tracks that move through the air (binaural.rs): a Doppler shift bends
/// their notes, so their pitch is not the written one, and should not be.
fn flying(song: &Song) -> Vec<u16> {
    let mut at: HashMap<(u16, Param), f32> = HashMap::new();
    let (mut out, mut still) = (Vec::new(), Vec::new());
    for e in &song.events {
        let EventKind::Param { param, value, channel } = e.kind else { continue };
        match param {
            Param::Doppler if value == 0.0 => still.push(channel),
            Param::Orbit if value != 0.0 => out.push(channel),
            Param::Distance | Param::PosX | Param::PosY | Param::PosZ => {
                if at.insert((channel, param), value).is_some_and(|before| before != value) {
                    out.push(channel);
                }
            }
            _ => {}
        }
    }
    out.retain(|c| !still.contains(c));
    out
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// `F#4`, as a song writes it.
pub(super) fn name(pitch: f32) -> String {
    let key = pitch.round() as i32;
    format!("{}{}", NAMES[key.rem_euclid(12) as usize], key.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, f64, f64, bool)> {
        let song = crate::song::parse_song_text(text).unwrap_or_else(|e| panic!("{e}"));
        let round = |t: f64| (t * 100.0).round() / 100.0;
        notes(&song, 0.0)
            .iter()
            .map(|n| (n.pitch.map_or("-".into(), name), round(n.start), round(n.end), n.held))
            .collect()
    }

    #[test]
    fn keys_drums_strings_and_bows_are_written_down() {
        let keys = read("bpm 60\ngate 1\ntail 1\ntrack a\nC4:2 [E4 G4]:1\n");
        assert_eq!(keys.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["C4", "E4", "G4"]);
        assert!((keys[0].1, keys[0].3) == (0.0, true) && keys[0].2 > 1.8, "{keys:?}");
        assert!((keys[1].1 - 2.0).abs() < 1e-6, "{keys:?}");

        let beat = read("bpm 60\ntail 1\ntrack beat kit=909\nBD SD\n");
        assert_eq!(beat.iter().map(|n| (n.0.as_str(), n.3)).collect::<Vec<_>>(), [("-", false); 2]);
        let song = crate::song::parse_song_text("bpm 60\ntail 1\ntrack beat kit=909\nBD SD CH BD\n").unwrap();
        assert_eq!(notes(&song, 0.0).iter().map(|n| n.kick).collect::<Vec<_>>(), [true, false, false, true]);

        // a capo moves what a fret means, and an open string is its tuning
        let guitar = read("bpm 60\ntail 1\ntrack g guitar=steel capo=2 grid=0.5\nxx0232:2=[4]3..\n");
        let names: Vec<_> = guitar.iter().map(|n| n.0.as_str()).collect();
        assert_eq!(names[..2], ["E3", "B3"], "{guitar:?}");

        // the same string plucked rings by itself, bowed it is held
        let string = |how: &str| read(&format!("bpm 60\ntail 1\ntrack s string={how}\nD3:2\n"))[0].3;
        assert!(!string("pluck") && string("bow"));

        let cello = read("bpm 60\ntail 1\ntrack vc cello\nD3:2 A2:2\n");
        assert_eq!(cello.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["D3", "A2"], "{cello:?}");
        assert!(cello[0].3 && (cello[0].2 - 2.0).abs() < 0.1, "{cello:?}");
    }

    #[test]
    fn a_track_that_flies_past_has_no_fixed_pitch() {
        let moves = |line: &str| {
            let text = format!("bpm 60\ntail 1\ntrack a distance=2\nC4:4\n{line}");
            notes(&crate::song::parse_song_text(&text).unwrap(), 0.0)[0].moves
        };
        assert!(!moves("") && moves("automate a.distance\n2 20:4\n"));
        assert!(!moves("automate a.distance\n2 20:4\nautomate a.doppler\n0\n"));
    }

    #[test]
    fn keys_have_names() {
        assert_eq!([name(60.0), name(69.2), name(21.0), name(66.9)], ["C4", "A4", "A0", "G4"]);
    }
}
