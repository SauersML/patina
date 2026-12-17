// Singing into the song.
//
//   V, held       sing (or tap, or do the drums with your mouth), and let go
//   V, tapped     the same with free hands: the next V ends it
//   Escape        that was nothing
//
// It goes onto the band that the pointer is on. A song that stands still begins to play
// from there. While somebody sings, a thread of light runs along the band where the voice
// is, and then it falls into notes: one line of text (hand/line.rs), one step back.

use super::*;
use crate::hand::{Line as Written, Tone};
use crate::hum::ear::Ear;
use crate::hum::{self, sung, Heard};
use crate::tune::pyin;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Whoever holds V for longer than this lets it go at the end of the line.
const HELD: Duration = Duration::from_millis(350);
/// The thread grows so often, and is heard in so much of the take, seconds. The last
/// moment of it isn't sure yet.
const GROWS_S: f64 = 0.06;
const HEARD_S: f64 = 0.4;
const UNSURE_S: f64 = 0.03;
/// Quieter than this there is no thread, dB, and so much louder it is at its thickest.
const FAINT_DB: f64 = -55.0;
const LOUD_DB: f64 = 40.0;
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
    /// V is up again, and it goes on.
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
    /// V.
    pub(super) fn sing(&mut self, ui: &egui::Ui, view: &View) {
        let is_v = |event: &egui::Event, down: bool| match event {
            egui::Event::Key { key: Key::V, pressed, repeat: false, modifiers, .. } => {
                *pressed == down && (!down || modifiers.is_none())
            }
            _ => false,
        };
        let (down, up) = ui.input(|i| (i.events.iter().any(|e| is_v(e, true)), i.events.iter().any(|e| is_v(e, false))));
        let (escape, focused) = ui.input(|i| (i.key_pressed(Key::Escape), i.focused));
        self.write_down();
        let now = self.now();
        let stops = matches!(self.coming, Some(Course::Silent));
        let Some(voice) = &mut self.voice else {
            if down && self.drag.is_none() && self.sung.is_none() && !ui.ctx().wants_keyboard_input() {
                self.open_ear(view);
            }
            return;
        };
        if escape {
            self.voice = None;
            self.booth.hush();
            return;
        }
        let over = voice.plays && now.is_none();
        voice.plays |= now.is_some();
        let let_go = up && !voice.free && voice.since.elapsed() > HELD;
        if let_go || (down && voice.free) || over || stops || voice.ear.is_over() {
            return self.close_ear();
        }
        // (without the window's focus nobody says when V is up)
        voice.free |= up || !focused;
        self.follow(now);
    }

    fn open_ear(&mut self, view: &View) {
        let at = self.pointed.unwrap_or(view.field.center());
        let lane = view.lane_at(at.y, &self.score);
        let Some(band) = self.score.bands.get(lane) else { return self.remark("there is no track to sing into yet", None) };
        let Some(track) = self.tracks(band).next().cloned() else { return };
        let high = band.middle + ((view.lane_y(lane) - at.y) / view.semi_of(band)) as f64;
        let row = band.key_at(high).filter(|_| band.drums).map(|(key, _)| key as i32);
        let ear = match Ear::open() {
            Ok(ear) => ear,
            Err(why) => return self.remark(&why, None),
        };
        self.hears(ear, Into { track, row, thread: Vec::new() });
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
        let hand = match self.hand.again(&self.hand.text) {
            Ok(hand) => hand,
            Err(why) => return self.remark(&why, None),
        };
        let (booth, late) = (Arc::clone(&self.booth), self.late);
        let (track, row) = (into.track.clone(), into.row);
        let (send, heard) = channel();
        std::thread::spawn(move || {
            let played = booth.heard().ok_or_else(|| "the sound has stopped".to_string());
            let take = played.and_then(|played| tape.beside(&played));
            // (the window may be closed by now)
            let _ = send.send(take.and_then(|take| hum::hear(&hand, &take.take(late), &track, row)));
        });
        self.sung = Some(Coming { into, heard });
    }

    /// Put the line into the file as soon as it is there.
    fn write_down(&mut self) {
        let Some(coming) = &self.sung else { return };
        let heard = match coming.heard.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("that could not be understood".into()),
            Ok(heard) => heard,
        };
        let Some(Coming { into, .. }) = self.sung.take() else { return };
        let written = heard.and_then(|heard| {
            self.late = heard.late;
            self.write_line(&into.track, &heard.tones)?;
            self.new_voice = false;
            Ok(())
        });
        if let Err(why) = written {
            self.remark(&why, None);
        }
    }

    fn write_line(&mut self, track: &str, tones: &[Tone]) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        if !self.go_on(theirs) {
            return Err(self.broken.clone().unwrap_or_default());
        }
        let Written { hand, steps, splices } = self.hand.write_line(track, tones)?;
        desk::write(&self.path, &hand.text)?;
        self.wrote(hand, &steps, &splices);
        Ok(())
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
        let (Some(voice), Some(now)) = (voice, now) else { return };
        let last = into.thread.last().filter(|mote| (0.0..APART).contains(&(now - mote.beat)));
        let y = last.and_then(place).map_or(view.lane_y(lane), |at| at.y);
        let (at, loud) = (pos2(view.x(now), y), last.map_or(0.0, |mote| mote.loud));
        painter.circle_filled(at, 9.0 + 9.0 * loud, YOU.gamma_multiply(0.18));
        painter.circle_filled(at, 3.5 + 1.5 * loud, YOU);
        if self.new_voice {
            let words = if voice.free { "V when you are done" } else { "Sing, and let V go" };
            painter.text(at + vec2(16.0, -16.0), Align2::LEFT_BOTTOM, words, FontId::proportional(16.0), YOU);
        }
    }
}

#[cfg(test)]
impl Page {
    /// As if V had been pressed over this track, and the microphone had heard this.
    pub(super) fn is_sung(&mut self, ear: Ear, track: &str) {
        self.hears(ear, Into { track: track.into(), row: None, thread: Vec::new() });
    }

    /// Wait until the line is worked out.
    pub(super) fn is_written(&mut self) {
        while self.sung.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            self.write_down();
        }
    }
}
