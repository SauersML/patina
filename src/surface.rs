// The song as one surface: time goes to the right, each track is a band, and its
// notes lie on it. Thick is loud, for the band and for the note.
//
// Going closer is the only way to get anywhere. From afar the whole song is there,
// close up its notes have names, and nothing in between is another view
// (surface/paint.rs draws it, surface/band.rs knows how loud a track is).
//
//   the wheel, or two fingers apart      closer, to where the pointer is
//   two fingers along                    elsewhere
//   a note up and down                   another pitch
//          sideways                      another time
//          by its end                    longer or shorter; pulled shut, it is gone
//          by its upper edge             how hard it is struck
//   Space                                plays from where the pointer is, and stops
//   Cmd-Z                                takes your own last change back
//
// What stands here is the song's text (hand.rs), and nothing is kept beside it. A
// note that is let go is in the file at once, and the song that plays goes on with
// it (`Line::say`, watch.rs). A note that is written once and plays eight times
// moves in all eight places. Somebody else who writes in the file is seen too:
// what is new glows, and cools down in a minute.

mod band;
mod paint;

use crate::hand::{back, put, Edit, Hand, Moved, Splice};
use crate::panel::{TXT, TXT_LOW};
use crate::song::end_seconds;
use crate::song::places::{Step, What};
use crate::tune::booth::Booth;
use crate::tune::roll::{space_struck, Course, BEFORE_BAR_S};
use crate::tune::{desk, notes};
use crate::watch::{stamp, Line};
use band::{Band, Body, Score};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Mesh, Modifiers, Painter, Pos2, Rect, Sense, Shape,
    Stroke,
};
use paint::{blend, Lamp, Light, View, BLUE, BRASS, LEFT, OVER, REST, UNDER};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// A hand that holds a note still doesn't mean to move it.
const STILL: f32 = 3.0;
/// So close to its end or its upper edge a note is taken there, if it is so long
/// or so thick.
const EDGE: f32 = 6.0;
const EDGE_OF: f32 = 16.0;
/// A note that is thinner than this from afar is taken as if it were so thick.
const LEAST: f32 = 7.0;
/// A note moves by so many beats, and with Shift by so many.
const GRID: f64 = 0.25;
const FINE_GRID: f64 = 1.0 / 32.0;
/// One notch of a wheel is so much closer, as a logarithm.
const NOTCH: f64 = 0.22;
/// How often the file is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// What is new glows, stays coloured longer, and is as the others after a minute.
const HALO_S: f32 = 6.0;
const COLOR_S: f32 = 20.0;
const COLD: Duration = Duration::from_secs(60);
/// A note is so thick when its name is on it.
const NAMED: f32 = 18.0;
/// Bars this far apart have a line, and beats this far apart count for Space.
const BAR_SEEN: f32 = 64.0;
const BEAT_SEEN: f64 = 64.0;

const INK: Color32 = Color32::from_rgb(0x1d, 0x1a, 0x14);
const YOU: Color32 = Color32::from_rgb(0xff, 0xd9, 0x8a);
const WARM: u32 = 0xFFB066;
const PLAYS: u32 = 0xFFE9BE;

/// What a hand does with a note.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pull {
    Pitch,
    Later,
    Longer,
    Level,
}

/// A note in the hand.
struct Drag {
    /// Its band, its place there, and itself as it was taken.
    lane: usize,
    body: usize,
    was: Body,
    from: Pos2,
    /// Which way it is pulled. Not said yet while the hand is still.
    pull: Option<Pull>,
    edit: Option<Edit>,
    /// The band as it would be. The page draws that itself: the text is asked once,
    /// when the note is let go.
    now: Option<Band>,
}

/// What a step is, wherever it stands in the text.
type Sign = (u16, i64, i64, u32, Vec<i64>);

fn sign(step: &Step) -> Option<Sign> {
    let What::Notes { on, vel, pitches } = &step.what else { return None };
    let whole = |x: f64| (x * 1e4).round() as i64;
    let pitches: Vec<i64> = pitches.iter().map(|p| whole(*p)).collect();
    (!pitches.is_empty()).then(|| (step.channel, whole(*on), whole(step.end), vel.to_bits(), pitches))
}

/// The step that plays the same in `hand`.
fn same(step: &Step, hand: &Hand) -> Option<usize> {
    let mine = sign(step)?;
    hand.steps.iter().position(|s| sign(s).as_ref() == Some(&mine))
}

/// Something new, and whose.
#[derive(Clone, Copy)]
struct Glow {
    since: Instant,
    yours: bool,
}

/// Words beside a note: why it can't move, or what moves with it.
struct Said {
    text: String,
    /// The beat and the height they belong to; None: to all of the song.
    at: Option<(f64, usize, f64)>,
}

/// What somebody else has changed in a text: from which byte on, how many there
/// were, and how many there are.
#[derive(Clone, Copy)]
struct Gap {
    from: usize,
    was: usize,
    is: usize,
}

impl Gap {
    fn between(old: &str, new: &str) -> Gap {
        let from = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let rest = old.len().min(new.len()) - from;
        let back = old.bytes().rev().zip(new.bytes().rev()).take(rest);
        let after = back.take_while(|(a, b)| a == b).count();
        Gap { from, was: old.len() - from - after, is: new.len() - from - after }
    }

    /// The edits that can be taken back (or made again) one after the other, the
    /// last one first, when the text has this gap. One that meets it is gone, and
    /// those before it too.
    fn carry(mut self, edits: &mut Vec<Vec<Splice>>) {
        let mut kept = Vec::new();
        for mut splices in std::mem::take(edits).into_iter().rev() {
            let before = |s: &Splice| s.at + s.old.len() <= self.from;
            if !splices.iter().all(|s| before(s) || s.at >= self.from + self.was) {
                break;
            }
            // (the edit under this one counts from the text without this one)
            let mut longer = 0;
            for s in &mut splices {
                if before(s) {
                    longer += s.new.len() as isize - s.old.len() as isize;
                } else {
                    s.at = s.at + self.is - self.was;
                }
            }
            self.from = self.from.wrapping_add_signed(longer);
            kept.push(splices);
        }
        kept.reverse();
        *edits = kept;
    }
}

pub struct Page {
    path: PathBuf,
    /// The song as the file has it, and as it is drawn.
    hand: Hand,
    score: Score,
    booth: Arc<Booth>,
    /// To the song that plays, unless `--osc` plays on its engine too.
    line: Option<Line>,
    /// How close one is: 0 with the whole song in view, and so far still to go.
    closer: f64,
    to_go: f64,
    /// The beat at the left edge, and the middle of the upper lane.
    from: f64,
    top: f32,
    /// Where the pointer was last.
    pointed: Option<Pos2>,
    /// The note last clicked or pulled: its step, and which of its notes.
    held: Option<(usize, usize)>,
    drag: Option<Drag>,
    said: Option<Said>,
    /// The file has a text that can't be read. It is not written over.
    broken: Option<String>,
    /// What takes an edit back, and what makes it again.
    undo: Vec<Vec<Splice>>,
    redo: Vec<Vec<Splice>>,
    glow: HashMap<Sign, Glow>,
    /// The file when it was last looked at.
    seen: Option<(SystemTime, u64)>,
    looked: Instant,
    /// The thread has a text that it hasn't answered for.
    told: bool,
    /// What Space has made of the song, and what it has asked for since.
    course: Course,
    coming: Option<Course>,
    /// The beat the song was on in the frame before this one.
    played: Option<f64>,
    /// The picture while nothing in it moves, and what it was painted for.
    still: Option<(View, Arc<Mesh>)>,
}

impl Page {
    /// The surface for the song at `path`, with a line to the song that plays.
    pub fn open(path: &str, booth: Arc<Booth>, line: Option<Line>) -> Result<Page, String> {
        let path = PathBuf::from(path);
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Err(format!("{}: only a .song has a text that a hand could change", path.display()));
        }
        let seen = stamp(&path.to_string_lossy());
        let hand = Hand::read(&desk::read(&path)?, path.parent())?;
        Ok(Page {
            score: Score::of(&hand),
            path,
            hand,
            booth,
            line,
            closer: 0.0,
            to_go: 0.0,
            from: 0.0,
            top: 0.0,
            pointed: None,
            held: None,
            drag: None,
            said: None,
            broken: None,
            undo: Vec::new(),
            redo: Vec::new(),
            glow: HashMap::new(),
            seen,
            looked: Instant::now(),
            told: false,
            course: Course::Own,
            coming: None,
            played: None,
            still: None,
        })
    }

    /// The sound comes from another device now.
    pub fn move_to(&mut self, booth: Arc<Booth>) {
        self.booth = booth;
    }

    /// The key that the hand holds down, to be heard: its channel, and how hard.
    /// (A note that is pulled in time would sound on and on.)
    pub fn finger(&self) -> Option<(u16, u8, f32)> {
        let drag = self.drag.as_ref().filter(|d| !matches!(d.pull, Some(Pull::Later | Pull::Longer)))?;
        let band = drag.now.as_ref().unwrap_or(&self.score.bands[drag.lane]);
        let body = &band.bodies[drag.body];
        Some((band.channel, body.key?.round().clamp(0.0, 127.0) as u8, body.vel))
    }

    /// The text is another one now. The surface stays where it is.
    fn has(&mut self, hand: Hand) {
        self.score = Score::of(&hand);
        self.hand = hand;
        self.still = None;
    }

    // ---- the file, and the song that plays

    /// Somebody else may have written in the file.
    pub fn keep_up(&mut self) {
        if self.drag.is_some() || self.looked.elapsed() < LOOK_EVERY {
            return;
        }
        self.looked = Instant::now();
        self.glow.retain(|_, glow| glow.since.elapsed() < COLD);
        let seen = stamp(&self.path.to_string_lossy());
        if seen == self.seen {
            return;
        }
        // (an editor may be putting a new file in its place just now)
        let Ok(text) = desk::read(&self.path) else { return };
        self.seen = seen;
        self.go_on(text);
    }

    /// The file says this now. True if it can be read.
    fn go_on(&mut self, text: String) -> bool {
        if text == self.hand.text {
            self.broken = None;
            return true;
        }
        let new = match Hand::read(&text, self.path.parent()) {
            Ok(new) => new,
            Err(e) => {
                self.broken = Some(format!("The file can't be read right now: {e}"));
                return false;
            }
        };
        let gap = Gap::between(&self.hand.text, &text);
        gap.carry(&mut self.undo);
        gap.carry(&mut self.redo);
        let before: HashSet<Sign> = self.hand.steps.iter().filter_map(sign).collect();
        let fresh = new.steps.iter().filter_map(sign).filter(|s| !before.contains(s));
        self.glow.extend(fresh.map(|s| (s, Glow { since: Instant::now(), yours: false })));
        self.held = self.held.and_then(|(i, note)| Some((same(&self.hand.steps[i], &new)?, note)));
        self.broken = None;
        self.has(new);
        self.say();
        true
    }

    /// The song that plays goes on with the text as it is.
    fn say(&mut self) {
        let Some(line) = &self.line else { return };
        let from = match self.coming.unwrap_or(self.course) {
            // (Space plays the text as it is then)
            Course::Silent => return,
            Course::From { secs, .. } if self.coming.is_some() => Some((secs - BEFORE_BAR_S).max(0.0)),
            _ => None,
        };
        line.say(self.hand.text.clone(), from);
        self.told = true;
    }

    /// Space: the song from where the pointer is. Once more, and it stops.
    fn space(&mut self, ui: &egui::Ui, view: &View) {
        if self.drag.is_some() || !space_struck(ui) {
            return;
        }
        let Some(line) = &self.line else {
            self.remark("Space can't play the song together with --osc", None);
            return;
        };
        self.booth.stop();
        self.said = None;
        self.told = true;
        let heard = self.coming.is_some() || self.booth.song().is_some();
        if heard && matches!(self.coming.unwrap_or(self.course), Course::From { .. }) {
            line.play(self.hand.song.copy_to_play(), None);
            self.coming = Some(Course::Silent);
            return;
        }
        let pointed = self.pointed.map_or(self.from, |at| view.beat(at.x)).clamp(0.0, self.score.end);
        // From the bar it is in; close up, where one sees each beat, from the beat
        let bars = &self.hand.song.clock.bars;
        let beat = if view.zoom < BEAT_SEEN { bars.line_before(pointed) } else { (pointed + 1e-6).floor() };
        let secs = self.score.time.secs(beat);
        line.say(self.hand.text.clone(), Some((secs - BEFORE_BAR_S).max(0.0)));
        self.coming = Some(Course::From { beat, secs, ends: end_seconds(&self.hand.song) });
    }

    /// What became of the text that the thread got, or of Space.
    fn hear(&mut self) {
        let over = |now: f64| matches!(self.course, Course::From { ends, .. } if now >= ends);
        if self.coming.is_none() && self.booth.song().is_some_and(over) {
            self.course = Course::Own;
        }
        let answer = self.line.as_ref().filter(|_| self.told).and_then(Line::answer);
        let Some(answer) = answer else { return };
        self.told = false;
        match (answer, self.coming.take()) {
            (Ok(()), Some(coming)) => self.course = coming,
            (Err(e), Some(_)) => self.remark(&e, None),
            (Err(e), None) if self.booth.song().is_some() => self.remark(&format!("What plays stays as it was: {e}"), None),
            // (a song that is over gets its new text when Space plays it)
            _ => {}
        }
    }

    fn remark(&mut self, text: &str, at: Option<(f64, usize, f64)>) {
        // (the hand counts lines, and here is the note itself)
        let text = match text.split_once(": ") {
            Some((line, why)) if line.starts_with("line ") => why,
            _ => text,
        };
        let mut letters = text.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        self.said = Some(Said { text: first.chain(letters).collect(), at });
    }

    /// Put an edit into the file, in what somebody else may have written there first.
    fn write(&mut self, step: usize, edit: Edit) -> Result<Option<String>, String> {
        let theirs = desk::read(&self.path)?;
        let step = if theirs == self.hand.text {
            step
        } else {
            let mine = self.hand.steps[step].clone();
            if !self.go_on(theirs) {
                return Err(self.broken.clone().unwrap_or_default());
            }
            same(&mine, &self.hand).ok_or("somebody else has just changed this note, and this is how it is now")?
        };
        let moved = self.hand.edit(step, edit).map_err(|refused| refused.to_string())?;
        let Moved { hand, steps, splices, also, .. } = moved;
        if splices.is_empty() {
            return Ok(None);
        }
        desk::write(&self.path, &hand.text)?;
        self.seen = stamp(&self.path.to_string_lossy());
        self.undo.push(back(&splices));
        self.redo.clear();
        let place = self.hand.copies(step).iter().position(|&k| k == step).unwrap_or(0);
        let note = self.held.map_or(0, |held| held.1);
        self.held = steps.get(place).map(|&step| (step, note));
        let yours = Glow { since: Instant::now(), yours: true };
        self.glow.extend(steps.iter().filter_map(|&k| Some((sign(&hand.steps[k])?, yours))));
        self.has(hand);
        self.say();
        let also: Vec<String> = also.iter().map(ToString::to_string).collect();
        Ok((!also.is_empty()).then(|| also.join(". ")))
    }

    /// Take the last edit back, or make it again.
    fn turn_back(&mut self, again: bool) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        if !self.go_on(theirs) {
            return Err(self.broken.clone().unwrap_or_default());
        }
        let from = if again { &mut self.redo } else { &mut self.undo };
        let Some(splices) = from.pop() else { return Ok(()) };
        let text = put(&self.hand.text, &splices).ok_or("that place has changed since, so it stays as it is")?;
        let hand = Hand::read(&text, self.path.parent())?;
        desk::write(&self.path, &text)?;
        self.seen = stamp(&self.path.to_string_lossy());
        (if again { &mut self.undo } else { &mut self.redo }).push(back(&splices));
        self.held = None;
        self.has(hand);
        self.say();
        Ok(())
    }

    // ---- the hand

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let field = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(field, Sense::click_and_drag());
        if let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|at| field.contains(*at)) {
            self.pointed = Some(at);
        }
        self.hear();
        let view = self.look_around(ui, &response);
        self.space(ui, &view);
        self.keys(ui);
        self.pull(ui, &response, &view);
        self.draw(ui, &view, response.hover_pos());
    }

    fn view(&self, field: Rect, px: f32) -> View {
        let mut view = View::new(field, &self.score, self.closer, px);
        view.go(self.from, self.top, &self.score);
        view
    }

    /// A wheel goes closer, to where the pointer is, and so do two fingers apart; two
    /// fingers along go elsewhere.
    fn look_around(&mut self, ui: &egui::Ui, response: &egui::Response) -> View {
        let (field, px) = (response.rect, 1.0 / ui.ctx().pixels_per_point());
        let mut view = self.view(field, px);
        let Some(at) = response.hover_pos().or(self.pointed).filter(|_| self.drag.is_none()) else { return view };
        let was = self.closer;
        let mut along = vec2(0.0, 0.0);
        if response.contains_pointer() {
            ui.input(|i| {
                for event in &i.events {
                    let egui::Event::MouseWheel { unit, delta, modifiers } = event else { continue };
                    match unit {
                        // (egui makes a zoom of these)
                        _ if modifiers.command || modifiers.ctrl => {}
                        egui::MouseWheelUnit::Point => along += *delta,
                        _ if modifiers.shift => along += vec2(delta.x + delta.y, 0.0) * 60.0,
                        _ => self.to_go += NOTCH * delta.y as f64,
                    }
                }
                self.closer += (i.zoom_delta() as f64).ln();
            });
        }
        // (a notch is not a jump)
        let now = if self.to_go.abs() < 0.004 { self.to_go } else { 0.35 * self.to_go };
        self.to_go -= now;
        self.closer = (self.closer + now).clamp(0.0, paint::closest(field, self.score.end));
        if self.to_go != 0.0 {
            ui.ctx().request_repaint();
        }

        if self.closer == was && along == vec2(0.0, 0.0) {
            return view;
        }

        // What is under the pointer stays there
        let (beat, lane) = (view.beat(at.x), view.lane_at(at.y, &self.score));
        let high = (at.y - view.lane_y(lane)) / view.semi;
        let there = View::new(field, &self.score, self.closer, px);
        let from = beat - ((at.x - field.left() + along.x) as f64) / there.zoom;
        let top = at.y + along.y - high * there.semi - lane as f32 * there.lane;
        view = there;
        view.go(from, top, &self.score);
        (self.from, self.top) = (view.from, view.top);
        view
    }

    fn keys(&mut self, ui: &egui::Ui) {
        let (redo, undo) = ui.input_mut(|i| {
            // (Cmd-Z would take Shift-Cmd-Z too)
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            (redo, i.consume_key(Modifiers::COMMAND, Key::Z))
        });
        if self.drag.is_none() && (redo || undo) {
            self.said = None;
            if let Err(e) = self.turn_back(redo) {
                self.remark(&e, None);
            }
        }
    }

    /// The note under the pointer, its lane, and where on it that is: of two that
    /// touch, the nearer one.
    fn under(&self, view: &View, at: Pos2) -> Option<(usize, usize, Option<Pull>)> {
        let mut best: Option<(f32, usize, usize, Rect)> = None;
        for (lane, band) in self.score.bands.iter().enumerate() {
            if (view.lane_y(lane) - at.y).abs() > view.lane {
                continue;
            }
            for (i, b) in band.bodies.iter().enumerate() {
                if view.x(b.beat) > at.x + 4.0 || view.x(b.end) < at.x - 40.0 {
                    continue;
                }
                let r = view.around(band, lane, b);
                let beside = (r.left() - at.x).max(at.x - r.right()).max(0.0);
                let off = (r.center().y - at.y).abs();
                if beside > 3.0 || off > 0.5 * r.height().max(LEAST) + 1.0 {
                    continue;
                }
                let far = beside + 0.1 * off;
                if best.as_ref().map_or(true, |b| far < b.0) {
                    best = Some((far, lane, i, r));
                }
            }
        }
        let (_, lane, i, r) = best?;
        let by_the_end = !self.score.bands[lane].drums && r.width() >= 2.5 * EDGE && at.x > r.right() - EDGE;
        let by_the_edge = r.height() >= EDGE_OF && at.y < r.top() + EDGE;
        let pull = if by_the_end {
            Some(Pull::Longer)
        } else {
            by_the_edge.then_some(Pull::Level)
        };
        Some((lane, i, pull))
    }

    fn pull(&mut self, ui: &egui::Ui, response: &egui::Response, view: &View) {
        let (fine, press, down) = ui.input(|i| (i.modifiers.shift, i.pointer.press_origin(), i.pointer.primary_pressed()));
        // (without the window's focus nobody may say when the button is up)
        let ends = ui.input(|i| i.key_pressed(Key::Escape) || !i.focused);
        // The note is in the hand as soon as the button is down: it is heard then
        if down && response.contains_pointer() {
            self.said = None;
            self.held = None;
            if let Some((from, (lane, body, pull))) = press.and_then(|at| Some((at, self.under(view, at)?))) {
                let was = self.score.bands[lane].bodies[body].clone();
                self.held = Some((was.step, was.note));
                self.drag = Some(Drag { lane, body, was, from, pull, edit: None, now: None });
            }
        }
        if let Some(at) = ui.input(|i| i.pointer.latest_pos()) {
            if let Some(mut drag) = self.drag.take() {
                self.pulled(view, &mut drag, at, fine);
                self.drag = Some(drag);
            }
        }
        if ends {
            self.drag = None;
        }
        if ui.input(|i| !i.pointer.primary_down()) {
            if let Some(drag) = self.drag.take() {
                self.let_go(drag);
            }
        }
    }

    /// The hand is at `at` now.
    fn pulled(&self, view: &View, drag: &mut Drag, at: Pos2, fine: bool) {
        let way = at - drag.from;
        // (who took it by an edge has said what they mean)
        let still = if drag.pull.is_some() { 1.0 } else { STILL };
        if drag.edit.is_none() && way.length() < still {
            return;
        }
        let pull = *drag.pull.get_or_insert(if way.y.abs() > way.x.abs() { Pull::Pitch } else { Pull::Later });
        let grid = if fine { FINE_GRID } else { GRID };
        let beats = (way.x as f64 / view.zoom / grid).round() * grid;
        let band = &self.score.bands[drag.lane];
        let (before, behind) = self.room(drag.was.step);
        let edit = match pull {
            Pull::Pitch => {
                let by = (-way.y / view.semi_of(band)).round() as i32;
                (by != 0).then_some(Edit::Pitch { note: drag.was.note, by })
            }
            Pull::Later => Some(beats.clamp(-before, behind)).filter(|b| *b != 0.0).map(Edit::Later),
            Pull::Longer => {
                let step = &self.hand.steps[drag.was.step];
                Some(beats.clamp(step.beat - step.end, behind)).filter(|b| *b != 0.0).map(Edit::Longer)
            }
            Pull::Level => {
                // (its edge stays under the pointer: it grows on both sides)
                let whole = view.struck(&Body { vel: 1.0, ..drag.was.clone() });
                let to = drag.was.vel - 2.0 * way.y / whole;
                let to = (to.clamp(0.02, 1.0) * 100.0).round() / 100.0;
                (to != drag.was.vel).then_some(Edit::Velocity(to))
            }
        };
        if edit != drag.edit {
            drag.edit = edit;
            drag.now = edit.map(|edit| self.with(band, drag.was.step, edit));
        }
    }

    /// The band with this edit made to a note and its copies.
    fn with(&self, band: &Band, step: usize, edit: Edit) -> Band {
        let place = self.hand.steps[step].place;
        let mut band = band.clone();
        for b in band.bodies.iter_mut().filter(|b| self.hand.steps[b.step].place == place) {
            match edit {
                Edit::Pitch { note, by } if b.note == note && b.key.is_some() && !band.drums => {
                    b.key = b.key.map(|key| key + by as f64);
                    b.high += by as f64;
                }
                Edit::Later(by) => (b.beat, b.end) = (b.beat + by, b.end + by),
                Edit::Longer(by) => b.end = (b.end + by).max(b.beat),
                Edit::Velocity(to) => b.vel = to,
                _ => {}
            }
        }
        band.gather();
        band.flow(&self.score.time);
        band
    }

    /// The beats between a note and those before and behind it, wherever it plays.
    fn room(&self, step: usize) -> (f64, f64) {
        let steps = &self.hand.steps;
        let plays = |s: &&Step| matches!(&s.what, What::Notes { pitches, .. } if !pitches.is_empty());
        let (mut before, mut behind) = (f64::INFINITY, f64::INFINITY);
        for i in self.hand.copies(step) {
            let part = steps[i].part;
            let left = steps[..i].iter().rev().take_while(|s| s.part == part).find(plays);
            let right = steps[i + 1..].iter().take_while(|s| s.part == part).find(plays);
            before = before.min(steps[i].beat - left.map_or(0.0, |s| s.end));
            behind = behind.min(right.map_or(f64::INFINITY, |s| s.beat - steps[i].end));
        }
        (before.max(0.0), behind.max(0.0))
    }

    fn let_go(&mut self, drag: Drag) {
        let Some(edit) = drag.edit else { return };
        let was = &drag.was;
        let at = Some((was.beat, drag.lane, was.high));
        match self.write(was.step, edit) {
            Ok(None) => {}
            Ok(Some(also)) => self.remark(&also, at),
            Err(why) => self.remark(&why, at),
        }
    }

    // ---- the drawing

    fn draw(&mut self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let painter = ui.painter_at(view.field);
        let now = self.booth.song().map(|secs| self.score.time.beat(secs));
        self.run_along(view, now);

        let mut lamps = Vec::new();
        if let Some(form) = self.in_hand(view) {
            let at = pos2(0.5 * (form.left() + form.right()), form.y);
            lamps.push(Lamp { at, reach: 60.0 + 130.0 * view.z, color: WARM, strength: 0.3 });
        }
        let light = Light { screen: view.field, lamps: &lamps };

        let mut under = Mesh::default();
        self.draw_seams(&mut under, view);
        lamps.iter().for_each(|lamp| paint::shine(&mut under, lamp));
        painter.add(Shape::mesh(under));

        let quiet = self.drag.is_none() && self.glow.is_empty() && lamps.is_empty();
        let known = self.still.take().filter(|(of, _)| quiet && of == view);
        let song = known.map_or_else(|| Arc::new(self.paint(view, &light)), |(_, mesh)| mesh);
        painter.add(Shape::mesh(Arc::clone(&song)));
        if quiet {
            self.still = Some((*view, song));
        }

        let mut over = Mesh::default();
        if let Some(now) = now {
            self.draw_now(&mut over, view, &light, now);
        }
        painter.add(Shape::mesh(over));
        self.draw_hand(&painter, view, &light);
        self.draw_names(&painter, view);
        self.draw_said(&painter, view);
        self.point(ui, view, pointer);

        let moves = now != self.played;
        self.played = now;
        if moves || self.told || self.drag.is_some() {
            // (egui's own clock wakes the window once a second at the latest)
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if !self.glow.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The line stays in view while the song plays, if it was in view.
    fn run_along(&mut self, view: &View, now: Option<f64>) {
        let (Some(now), Some(before)) = (now, self.played) else { return };
        let right = view.beat(view.field.right() - 24.0);
        if self.drag.is_none() && before < right && now >= right && now - before < 2.0 && self.closer > 0.0 {
            self.from = now - LEFT as f64 / view.zoom;
        }
    }

    /// The band of a lane, as it is or as the hand would have it.
    fn band(&self, lane: usize) -> &Band {
        let pulled = self.drag.as_ref().filter(|drag| drag.lane == lane).and_then(|drag| drag.now.as_ref());
        pulled.unwrap_or(&self.score.bands[lane])
    }

    /// The note in the hand, as it is drawn now.
    fn in_hand(&self, view: &View) -> Option<paint::Form> {
        let drag = self.drag.as_ref()?;
        let band = self.band(drag.lane);
        Some(view.form(band, drag.lane, &band.bodies[drag.body], &self.score))
    }

    fn glow(&self, step: usize) -> Option<Glow> {
        if self.glow.is_empty() {
            return None;
        }
        self.glow.get(&sign(&self.hand.steps[step])?).copied()
    }

    /// The bands and the notes on them. (The one in the hand comes later.)
    fn paint(&self, view: &View, light: &Light) -> Mesh {
        let mut mesh = Mesh::default();
        let lanes = || {
            let seen = |lane: &usize| {
                let y = view.lane_y(*lane);
                y + view.lane > view.field.top() && y - view.lane < view.field.bottom()
            };
            (0..self.score.bands.len()).filter(seen)
        };
        for lane in lanes() {
            paint::band(&mut mesh, view, light, self.band(lane), lane);
        }
        let held = self.drag.as_ref();
        let place = held.map(|drag| self.hand.steps[drag.was.step].place);
        for lane in lanes() {
            let band = self.band(lane);
            for (i, b) in band.bodies.iter().enumerate() {
                let (left, right) = (view.x(b.beat), view.x(b.end));
                if right < view.field.left() - 60.0 || left > view.field.right() || b.end <= b.beat {
                    continue;
                }
                if held.is_some_and(|drag| drag.lane == lane && drag.body == i) {
                    continue;
                }
                let form = view.form(band, lane, b, &self.score);
                let mut metal = blend(REST, REST, 0.0);
                if place == Some(self.hand.steps[b.step].place) {
                    metal = blend(REST, BRASS, 0.55); // (it moves along)
                } else if let Some(glow) = self.glow(b.step) {
                    let age = glow.since.elapsed().as_secs_f32();
                    let cool = |third: f32| (-1.1 * age / third).exp();
                    let (own, color) = if glow.yours { (BRASS, 0xFFD98A) } else { (BLUE, 0x9ADBFF) };
                    metal = blend(REST, own, cool(COLOR_S));
                    let wide = 5.0 + 13.0 * view.z;
                    paint::halo(&mut mesh, &form, color, wide, 0.5 * cool(HALO_S));
                }
                paint::note(&mut mesh, view, light, &form, metal);
            }
        }
        mesh
    }

    /// A hair where each part begins, and each bar once they are far enough apart.
    fn draw_seams(&self, mesh: &mut Mesh, view: &View) {
        let (top, bottom) = (view.field.top() + OVER - 34.0, view.field.bottom() - 0.5 * UNDER);
        let clock = &self.hand.song.clock;
        for (from, _) in clock.sections.values().filter(|span| span.0 > 0.0) {
            paint::seam(mesh, view.x(*from), top, bottom, 0.9);
        }
        let mut at = view.from.max(0.0);
        let to = view.beat(view.field.right()).min(self.score.end);
        while at < to {
            let (_, beat) = clock.bars.line_after(at);
            let (_, next) = clock.bars.line_after(beat + 0.05);
            let seen = ((((next - beat) * view.zoom) as f32 - BAR_SEEN) / BAR_SEEN).clamp(0.0, 1.0);
            if seen == 0.0 || beat > to {
                break;
            }
            if clock.sections.values().all(|span| (span.0 - beat).abs() > 0.02) {
                paint::seam(mesh, view.x(beat), top, bottom, 0.6 * seen);
            }
            at = beat + 0.05;
        }
    }

    /// Where the song is, and what sounds there.
    fn draw_now(&self, mesh: &mut Mesh, view: &View, light: &Light, now: f64) {
        for (lane, band) in self.score.bands.iter().enumerate() {
            let from = band.bodies.partition_point(|b| b.beat < now - 64.0);
            for b in band.bodies[from..].iter().take_while(|b| b.beat <= now).filter(|b| now < b.end) {
                let form = view.form(self.band(lane), lane, b, &self.score);
                if form.right() < view.field.left() || form.left() > view.field.right() || self.drag.is_some() {
                    continue;
                }
                paint::halo(mesh, &form, WARM, 4.0 + 9.0 * view.z, 0.42);
                paint::note(mesh, view, light, &form, blend(REST, [0xE4D09F, 0xFFFDF2, 0xFFFFFF], 0.75));
            }
        }
        let (x, top, bottom) = (view.x(now), view.field.top() + OVER - 40.0, view.field.bottom());
        paint::fading_line(mesh, x, top, bottom, 7.0, PLAYS, 0.10);
        paint::fading_line(mesh, x, top, bottom, 1.5, PLAYS, 0.85);
    }

    /// The note in the hand, where it was, and whose hand that is.
    fn draw_hand(&self, painter: &Painter, view: &View, light: &Light) {
        let Some((drag, form)) = self.drag.as_ref().zip(self.in_hand(view)) else { return };
        if drag.now.is_some() {
            let was = view.form(&self.score.bands[drag.lane], drag.lane, &drag.was, &self.score);
            painter.add(Shape::closed_line(was.outline(), Stroke::new(1.3_f32, YOU.gamma_multiply(0.5))));
        }
        let mut mesh = Mesh::default();
        let shut = drag.now.as_ref().is_some_and(|band| band.bodies[drag.body].end <= band.bodies[drag.body].beat);
        if !shut {
            paint::halo(&mut mesh, &form, 0xFFD98A, 6.0 + 14.0 * view.z, 0.34);
            paint::note(&mut mesh, view, light, &form, blend(BRASS, BRASS, 0.0));
        }
        painter.add(Shape::mesh(mesh));
        let size = 17.0 + 5.0 * view.z;
        let at = pos2(0.5 * (form.left() + form.right()), form.y + form.r + 0.5 * size + 8.0);
        words(painter, at, Align2::CENTER_CENTER, "you", size, YOU);
    }

    /// The names: of the parts, of the tracks, and of the notes that can hold one.
    fn draw_names(&self, painter: &Painter, view: &View) {
        let field = view.field;
        let clock = &self.hand.song.clock;
        let mut parts: Vec<_> = clock.sections.iter().map(|(name, span)| (span.0, name)).collect();
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let size = 20.0 + 6.0 * view.z;
        let y = field.top() + 0.5 * OVER;
        let mut free = f32::INFINITY;
        // (from the right, so that each stops before the next; the one that one is in
        // stays in view)
        for (from, name) in parts.into_iter().rev() {
            let x = view.x(from);
            if x > field.right() {
                continue;
            }
            let text = painter.layout_no_wrap(spoken(name), FontId::proportional(size), TXT);
            let wide = text.size().x;
            let inside = field.left() + 24.0;
            let left = if x + 7.0 < inside { inside.min(free - wide - 18.0) } else { x + if from > 0.0 { 7.0 } else { 0.0 } };
            if left + wide + 10.0 < free {
                painter.galley(pos2(left, y - 0.5 * text.size().y), text, TXT);
                free = left;
            }
            if x < field.left() {
                break;
            }
        }

        for lane in 0..self.score.bands.len() {
            let band = self.band(lane);
            let first = band.bodies.iter().map(|b| b.beat).fold(f64::INFINITY, f64::min);
            let y = view.band(band, lane, first + 1.0).0;
            let text = painter.layout_no_wrap(band.name.clone(), FontId::proportional(16.0), TXT_LOW);
            // (as many points as the band is thinner before its first note)
            let right = view.x(first) - 34.0 - 40.0 * view.z;
            let at = Align2::RIGHT_CENTER.anchor_size(pos2(right.max(field.left() + text.size().x + 6.0), y), text.size());
            if right > field.left() && y > field.top() + OVER - 30.0 {
                painter.galley(at.min, text, TXT_LOW);
            }
            if view.note < NAMED {
                continue;
            }
            for b in band.bodies.iter().filter(|b| b.tail.is_none()) {
                let tall = b.vel * view.note;
                let (left, right) = (view.x(b.beat), view.x(b.end));
                if tall < NAMED || right < field.left() || left > field.right() {
                    continue;
                }
                let Some(key) = b.key else { continue };
                let size = (0.62 * tall).round().min(21.0);
                let text = painter.layout_no_wrap(notes::name_of(100.0 * key), FontId::proportional(size), INK);
                let slow = view.x(self.score.time.beat(self.score.time.secs(b.beat) + band.envelope.attack)) - left;
                let x = left + 9.0 + (0.8 * slow).min(40.0);
                if x + text.size().x < right - 4.0 {
                    painter.galley(pos2(x, view.y(band, lane, b) - 0.5 * text.size().y), text, INK);
                }
            }
        }
    }

    /// Why a note can't move, right beside it.
    fn draw_said(&self, painter: &Painter, view: &View) {
        let (text, at) = match (&self.said, &self.broken) {
            (Some(said), _) => (&said.text, said.at),
            (None, Some(broken)) => (broken, None),
            _ => return,
        };
        let size = 16.0 + 4.0 * view.z;
        let text = painter.layout(text.clone(), FontId::proportional(size), YOU, 340.0);
        let field = view.field.shrink(14.0);
        let place = match at {
            Some((beat, lane, high)) => {
                let band = &self.score.bands[lane.min(self.score.bands.len() - 1)];
                let y = view.lane_y(lane) - (high - band.middle) as f32 * view.semi_of(band);
                pos2(view.x(beat), y + 0.5 * view.note + 12.0)
            }
            None => pos2(field.center().x - 0.5 * text.size().x, field.top() + OVER),
        };
        let most = field.max - text.size();
        let place = place.min(most).max(field.min);
        let shade = Rect::from_min_size(place, text.size()).expand2(vec2(10.0, 6.0));
        painter.rect_filled(shade, CornerRadius::same(8), Color32::from_black_alpha(150));
        painter.galley(place, text, YOU);
    }

    /// The pointer says what the hand would take.
    fn point(&self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let pull = match &self.drag {
            Some(drag) => drag.pull,
            None => match pointer.and_then(|at| self.under(view, at)) {
                Some((.., pull)) => pull,
                None => return,
            },
        };
        ui.ctx().set_cursor_icon(match pull {
            Some(Pull::Level) => CursorIcon::ResizeVertical,
            Some(Pull::Longer) => CursorIcon::ResizeHorizontal,
            _ if self.drag.is_some() => CursorIcon::Grabbing,
            _ => CursorIcon::Grab,
        });
    }
}

/// `INTRO` as somebody would write it in a sentence.
fn spoken(name: &str) -> String {
    let mut letters = name.chars();
    let loud = name.chars().all(|c| !c.is_lowercase());
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    let rest: String = if loud { letters.as_str().to_lowercase() } else { letters.as_str().to_string() };
    first.chain(rest.chars()).map(|c| if c == '_' { ' ' } else { c }).collect()
}

/// A few words with a shadow, on any metal.
fn words(painter: &Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    painter.text(at + vec2(0.8, 1.2), align, text, font.clone(), Color32::from_black_alpha(130));
    painter.text(at, align, text, font, color);
}

#[cfg(test)]
pub(crate) mod tests;
