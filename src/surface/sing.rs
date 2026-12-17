// Singing into the song.
//
//   Tab, held     sing (or tap, or do the drums with your mouth), and let go
//   Tab, tapped   the same with free hands: the next Tab ends it
//   Escape        that was nothing
//
// It goes onto the band that the pointer is on. A song that stands still begins to play
// from there. While somebody sings, a thread of light runs along the band where the voice
// is, and then it falls into notes: one line of text (hand/line.rs), one change in the
// file, one step back. The light is there before the microphone is open, a ring
// until something is heard. What comes after it has gone isn't kept, and no recording is.

use super::*;
use crate::hand::Tone;
use crate::sing::ear::Ear;
use crate::sing::{hear, sung, Heard};
use crate::tune::pyin;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Whoever holds Tab for longer than this lets it go at the end of the line.
const HELD: Duration = Duration::from_millis(350);
/// The thread grows so often, and is heard in so much of the take, seconds. The last
/// moment of it isn't sure yet.
const GROWS_S: f64 = 0.06;
const HEARD_S: f64 = 0.4;
const UNSURE_S: f64 = 0.03;
/// Quieter than this there is no thread, dB, and so much louder it is at its thickest.
const FAINT_DB: f64 = -55.0;
const LOUD_DB: f64 = 40.0;
/// The light of the open microphone is so wide, and at its loudest twice that.
const LIGHT: f32 = 18.0;
/// Two moments further apart than this are not one thread, beats.
const APART: f64 = 0.25;

/// A moment of the voice: the beat, a MIDI note if it has a pitch, and how loud it is.
#[derive(Clone, Copy, Debug)]
struct Mote {
    beat: f64,
    key: Option<f64>,
    loud: f32,
}

/// Somebody sings.
pub(super) struct Voice {
    ear: Ear,
    into: Into,
    since: Instant,
    /// Tab is up again, and it goes on.
    free: bool,
    /// The song has played since.
    plays: bool,
    /// Seconds of the take that are in the thread.
    heard: f64,
}

/// Where it goes, and the thread there.
struct Into {
    track: String,
    row: Option<i32>,
    thread: Vec<Mote>,
}

/// A line that is being worked out.
pub(super) struct Coming {
    into: Into,
    heard: Receiver<Result<Heard, String>>,
}

impl Page {
    /// Tab, and Escape.
    pub(super) fn sing(&mut self, ui: &egui::Ui, surface: &egui::Response, view: &View) {
        // (egui gives the keyboard to the next thing that takes clicks, and here is only one)
        ui.memory_mut(|m| m.surrender_focus(surface.id));
        self.write_down();
        let is_tab = |event: &egui::Event, down: bool| match event {
            egui::Event::Key { key: Key::Tab, pressed, repeat: false, modifiers, .. } => {
                *pressed == down && (!down || modifiers.is_none())
            }
            _ => false,
        };
        let (down, up, escape, focused) = ui.input(|i| {
            let any = |down: bool| i.events.iter().any(|event| is_tab(event, down));
            (any(true), any(false), i.key_pressed(Key::Escape), i.focused)
        });
        let now = self.now();
        let stops = matches!(self.coming, Some(Course::Silent));
        let Some(voice) = &mut self.voice else {
            if down && self.drag.is_none() && self.sung.is_none() {
                self.open_ear(view);
            }
            return;
        };
        if escape {
            return self.forget();
        }
        let is_there = self.hand.song.tracks.iter().any(|track| track.0 == voice.into.track);
        let gone = (!is_there).then(|| "somebody has taken that track out".to_string());
        if let Some(why) = voice.ear.trouble().or(gone) {
            self.forget();
            return self.remark(&why, None);
        }
        let over = voice.plays && now.is_none();
        voice.plays |= now.is_some();
        let let_go = up && !voice.free && voice.since.elapsed() > HELD;
        if let_go || (down && voice.free) || over || stops || voice.ear.is_over() {
            return self.close_ear();
        }
        // (without the window's focus nobody says when Tab is up)
        voice.free |= up || !focused;
        self.follow(now);
    }

    /// That was nothing.
    fn forget(&mut self) {
        self.voice = None;
        self.booth.hush();
    }

    fn open_ear(&mut self, view: &View) {
        let at = self.pointed.unwrap_or(view.field.center());
        let lane = view.lane_at(at.y, &self.score);
        let Some(band) = self.score.bands.get(lane) else { return self.remark("there is no track to sing into yet", None) };
        let Some(track) = self.tracks(band).next().cloned() else { return };
        let high = band.middle + ((view.lane_y(lane) - at.y) / view.semi_of(band)) as f64;
        let row = band.key_at(high).filter(|_| band.drums).map(|(key, _)| key as i32);
        self.hears(Ear::open(), Into { track, row, thread: Vec::new() });
        if self.now().is_none() && self.coming.is_none() {
            self.booth.stop();
            (self.new_here, self.told) = (false, true);
            self.play_from(view, Vec::new());
        }
    }

    fn hears(&mut self, ear: Ear, into: Into) {
        self.said = None;
        self.booth.listen();
        self.voice = Some(Voice { ear, into, since: Instant::now(), free: false, plays: false, heard: 0.0 });
    }

    /// Let the thread grow to where the voice is.
    fn follow(&mut self, now: Option<f64>) {
        let (Some(voice), Some(now)) = (&mut self.voice, now) else { return };
        let len = voice.ear.len();
        if len - voice.heard < GROWS_S {
            return;
        }
        let (x, rate, from) = voice.ear.lately(HEARD_S);
        let track = pyin::track(&x, rate as f32);
        let round = self.hand.song.clock.round;
        for j in (0..track.len()).step_by(2) {
            let at = from + j as f64 * track.hop;
            if at <= voice.heard || at > len - UNSURE_S {
                continue;
            }
            voice.heard = at;
            let loud = ((track.level_db[j] - FAINT_DB) / LOUD_DB).clamp(0.0, 1.0) as f32;
            if loud == 0.0 {
                continue;
            }
            let secs = now - (len - at);
            let secs = round.map_or(secs, |round| secs.rem_euclid(round.secs));
            let key = track.voiced(j).then(|| pyin::cents_of(track.f0[j]) / 100.0);
            voice.into.thread.push(Mote { beat: self.score.time.beat(secs), key, loud });
        }
    }

    /// Close the microphone, and work out what was meant.
    fn close_ear(&mut self) {
        let Some(Voice { ear, into, .. }) = self.voice.take() else { return };
        let tape = ear.close();
        let (text, path) = (self.hand.text.clone(), self.path.clone());
        let (booth, late, track, row) = (Arc::clone(&self.booth), self.late, into.track.clone(), into.row);
        let work = move || -> Result<Heard, String> {
            let played = booth.heard().ok_or("the sound has stopped")?;
            let take = tape.beside(&played)?;
            hear(&Hand::read(&text, path.parent())?, &take.take(late), &track, row)
        };
        let (send, heard) = channel();
        std::thread::spawn(move || {
            // (the window may be closed by now)
            let _ = send.send(work());
        });
        self.sung = Some(Coming { into, heard });
    }

    /// Put the line into the song as soon as it is there, and nobody holds a note.
    fn write_down(&mut self) {
        let Some(coming) = self.sung.as_ref().filter(|_| self.drag.is_none()) else { return };
        let heard = match coming.heard.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("that could not be understood".into()),
            Ok(heard) => heard,
        };
        let Some(Coming { into, .. }) = self.sung.take() else { return };
        let written = heard.and_then(|Heard { tones, late }| {
            (self.late, self.new_voice) = (late, false);
            self.write_tones(&into.track, &tones)
        });
        if let Err(why) = written {
            self.remark(&why, None);
        }
    }

    /// The line goes into the file as it is now, also if somebody has written there since.
    fn write_tones(&mut self, track: &str, tones: &[Tone]) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        if self.go_on(theirs).is_none() {
            return Err(self.broken.clone().unwrap_or_default());
        }
        let line = self.hand.write_line(track, tones)?;
        let before: HashSet<Sign> = self.hand.steps.iter().filter_map(sign).collect();
        let new = line.hand.steps.iter().filter_map(sign).filter(|s| !before.contains(s)).collect();
        self.keep(line.hand, &line.splices, new)
    }

    /// Somebody sings, or did just now: the window has to look again soon.
    pub(super) fn is_sung_to(&self) -> bool {
        self.voice.is_some() || self.sung.is_some()
    }

    /// The thread of light, and a light at its end while the microphone is open.
    pub(super) fn draw_voice(&self, painter: &Painter, view: &View, now: Option<f64>) {
        let voice = self.voice.as_ref();
        let Some(into) = voice.map(|voice| &voice.into).or(self.sung.as_ref().map(|coming| &coming.into)) else { return };
        // (somebody may have written a new track meanwhile)
        let is_it = |band: &Band| self.tracks(band).any(|track| *track == into.track);
        let Some(lane) = self.score.bands.iter().position(is_it) else { return };
        let band = &self.score.bands[lane];
        // It lies where the notes are going to be: in the octave of the band, or in its row
        let mut keys: Vec<i32> = into.thread.iter().filter_map(|mote| Some(mote.key?.round() as i32)).collect();
        keys.sort_unstable();
        let middle = keys.get(keys.len() / 2).copied().unwrap_or(60);
        let range = ((band.middle - band.reach).round() as i32, (band.middle + band.reach).round() as i32);
        let up = sung::octave(&[middle], Some(range)) as f64;
        let row = into.row.and_then(|row| band.rows.iter().find(|r| r.0 as i32 == row)).map_or(band.middle, |r| r.1);
        let semi = view.semi_of(band);
        let place = |mote: &Mote| {
            let high = if band.drums { row } else { mote.key? + up };
            Some(pos2(view.x(mote.beat), view.lane_y(lane) - (high - band.middle) as f32 * semi))
        };
        for pair in into.thread.windows(2) {
            let (Some(a), Some(b)) = (place(&pair[0]), place(&pair[1])) else { continue };
            let one = (0.0..APART).contains(&(pair[1].beat - pair[0].beat));
            if !one || b.x < view.field.left() || a.x > view.field.right() {
                continue;
            }
            let loud = pair[1].loud;
            painter.line_segment([a, b], Stroke::new(5.0 + 9.0 * loud, YOU.gamma_multiply(0.10)));
            painter.line_segment([a, b], Stroke::new(1.0 + 2.5 * loud, YOU.gamma_multiply(0.45 + 0.55 * loud)));
        }
        let Some(voice) = voice else { return };
        // (wherever one looks, and before the song is heard too: nobody is listened to unseen)
        let begins = match self.coming {
            Some(Course::From { beat, .. }) => beat,
            _ => self.from,
        };
        let now = now.unwrap_or(begins);
        let last = into.thread.last().filter(|mote| (0.0..APART).contains(&(now - mote.beat)));
        let y = last.and_then(place).map_or(view.lane_y(lane), |at| at.y);
        let seen = Rect::from_min_max(pos2(view.field.left(), view.edge()), view.field.max).shrink(LIGHT);
        let (at, loud) = (seen.clamp(pos2(view.x(now), y)), last.map_or(0.0, |mote| mote.loud));
        painter.circle_filled(at, 0.5 * LIGHT * (1.0 + loud), YOU.gamma_multiply(0.18));
        let is_open = voice.ear.len() > 0.0;
        if is_open {
            painter.circle_filled(at, 3.5 + 1.5 * loud, YOU);
        } else {
            painter.circle_stroke(at, 3.5, Stroke::new(1.5_f32, YOU));
        }
        if self.new_voice {
            let words = match (is_open, voice.free) {
                (false, _) => "The microphone opens",
                (true, false) => "Sing, and let Tab go",
                (true, true) => "Tab when you are done",
            };
            painter.text(at + vec2(16.0, -16.0), Align2::LEFT_BOTTOM, words, FontId::proportional(16.0), YOU);
        }
    }
}

#[cfg(test)]
impl Page {
    /// As if Tab had been pressed over this track, and the microphone had heard this.
    pub(super) fn is_sung(&mut self, ear: Ear, track: &str) {
        self.hears(ear, Into { track: track.into(), row: None, thread: Vec::new() });
        // (however slow the machine is, the next Tab is a tap)
        self.voice.iter_mut().for_each(|voice| voice.since += Duration::from_secs(60));
    }

    /// Wait until the line is worked out.
    pub(super) fn is_written(&mut self) {
        while self.sung.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            self.write_down();
        }
    }
}
