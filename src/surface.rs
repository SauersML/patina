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
//   a rest, to the right                 a new note, as long as one pulls
//   a band by its upper edge             how loud its track is
//   Space                                plays from where the pointer is, and stops
//                                        (until then the song stands still)
//   Shift-Space                          only the track there; while it plays, at once
//   Tab, held                            what you sing meanwhile stands on the band there
//                                        (surface/sing.rs)
//   Cmd-Z                                takes your own last change back
//
// What stands here is the song's text (hand.rs), and nothing is kept beside it. A
// note that is let go is in the file at once, and the song that plays goes on with
// it (`Line::say`, watch.rs). A note that is written once and plays eight times
// moves in all eight places. Somebody else who writes in the file is seen too:
// what is new glows, and cools down in a minute. An editor that still has the text
// from before your last changes writes over them: that is said, and Shift-Cmd-Z makes
// them again in what was saved.

mod band;
mod paint;
mod sing;

use crate::hand::{back, put, Also, Edit, Hand, Moved, Splice};
use crate::metal::lerp;
use crate::panel::{TXT, TXT_LOW};
use crate::song::places::Step;
use crate::tune::booth::Booth;
use crate::tune::desk;
use crate::tune::roll::{space_struck, Course, BEFORE_BAR_S};
use crate::watch::{stamp, Line};
use band::{notes_of, Band, Body, Score};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Mesh, Modifiers, Painter, Pos2, Rect, Sense, Shape,
    Stroke, TextureId,
};
use paint::{blend, Edges, Lamp, Light, View, BLUE, BRASS, LEFT, OVER, REST, SOUND, UNDER};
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
/// A new note begins when one is so close (`View::z`).
const CLOSE: f32 = 0.35;
/// How hard a new note is struck, until the text has said it.
const NEW: f32 = 0.8;
/// A note that is thinner than this from afar is taken as if it were so thick.
const LEAST: f32 = 7.0;
/// A note moves by so many beats, and with Shift by so many.
const GRID: f64 = 0.25;
const FINE_GRID: f64 = 1.0 / 32.0;
/// One notch of a wheel is so much closer, as a logarithm.
const NOTCH: f64 = 0.22;
/// The longest tick of a disk's clock, and some more. Two changes within one leave the
/// same time on a file, and if they are as long as each other, only its text tells.
const TICK: Duration = Duration::from_millis(2500);
/// How often the file is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// What is new glows, stays coloured longer, and is as the others after a minute in
/// view.
const HALO_S: f32 = 6.0;
const COLOR_S: f32 = 20.0;
const COLD_S: f32 = 60.0;
/// Colours that change so slowly are painted so often.
const COOLS_EVERY: Duration = Duration::from_millis(100);
/// A hit is over before one sees it, so it shines so long at least.
const SHINE_S: f64 = 0.1;
/// A note is so thick when its name is on it, and so thick when it begins to show.
const NAMED: f32 = 18.0;
const HINTED: f32 = 14.0;
/// So wide are the names of a drum machine's rows at the left edge.
const ROW_NAMES: f32 = 46.0;
/// Until so long after Space the place may still be that of the song before.
const SETTLES: Duration = Duration::from_millis(300);
/// Bars this far apart have a line, and beats this far apart count for Space.
const BAR_SEEN: f32 = 64.0;
const BEAT_SEEN: f64 = 64.0;

const INK: Color32 = Color32::from_rgb(0x1d, 0x1a, 0x14);
const YOU: Color32 = Color32::from_rgb(0xff, 0xd9, 0x8a);
const WARM: u32 = 0xFFB066;
const PLAYS: u32 = 0xB6F5DA;

/// What a hand does with a note.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pull {
    Pitch,
    Later,
    Longer,
    Level,
    /// Out of a rest.
    New,
    /// A band's edge: the level of its track.
    Track,
}

/// A note in the hand, or a band's edge.
struct Drag {
    /// Its band, its place there (a new one's: where it will be; none: it is the
    /// band's edge), and itself as it was taken.
    lane: usize,
    body: Option<usize>,
    was: Body,
    from: Pos2,
    /// Which way it is pulled. Not said yet while the hand is still.
    pull: Option<Pull>,
    edit: Option<Edit>,
    /// The band as it would be. The page draws that itself: the text is asked once,
    /// when the note is let go.
    now: Option<Band>,
}

/// What one goes closer to: where the pointer is, and what was there. (On the way the
/// song's edges may push it aside.)
#[derive(Clone, Copy)]
struct Goal {
    at: Pos2,
    beat: f64,
    lane: usize,
    /// A note of the band, or so many semitones under the middle of the lane.
    note: Option<usize>,
    under: f32,
}

/// What a step is, wherever it stands in the text.
type Sign = (u16, i64, i64, u32, Vec<i64>);

fn sign(step: &Step) -> Option<Sign> {
    let (on, vel, pitches) = notes_of(step)?;
    let whole = |x: f64| (x * 1e4).round() as i64;
    let pitches: Vec<i64> = pitches.iter().map(|p| whole(*p)).collect();
    Some((step.channel, whole(on), whole(step.end), vel.to_bits(), pitches))
}

/// The step that plays the same in `hand`: the same notes, or the same rest.
fn same(step: &Step, hand: &Hand) -> Option<usize> {
    let mine = sign(step);
    let whole = |s: &Step| (s.channel, s.beat, s.end);
    let is_it = |s: &Step| match &mine {
        Some(mine) => sign(s).as_ref() == Some(mine),
        None => whole(s) == whole(step) && s.what == step.what,
    };
    hand.steps.iter().position(is_it)
}

/// Something new, for how many seconds it has been in view, and whose it is.
#[derive(Clone, Copy)]
struct Glow {
    age: f32,
    yours: bool,
}

impl Glow {
    /// How much is left of a light that is down to a third after so many seconds.
    fn left(&self, third: f32) -> f32 {
        (-1.1 * self.age / third).exp()
    }
}

/// The bands as they were painted, and the edges of those in view.
struct Copper {
    of: View,
    mesh: Arc<Mesh>,
    edges: Vec<Option<Edges>>,
}

/// When the notes were painted, and whether one of them was still changing its colour.
#[derive(Clone, Copy)]
struct Paint {
    at: Instant,
    cooling: bool,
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

/// How far one text is from another: how many lines only one of them has, and how long
/// the piece is in which they differ.
fn apart(a: &str, b: &str) -> (usize, usize) {
    let mut lines: HashMap<&str, isize> = HashMap::new();
    a.lines().for_each(|line| *lines.entry(line).or_default() += 1);
    b.lines().for_each(|line| *lines.entry(line).or_default() -= 1);
    let gap = Gap::between(a, b);
    (lines.values().map(|n| n.unsigned_abs()).sum(), gap.was + gap.is)
}

/// These edits, which were made one after the other in `old`, in `new`: each counts from
/// the text with those before it. With the text that they make. None if one of their
/// places isn't there any more.
fn again(old: &str, new: &str, edits: &[Vec<Splice>]) -> Option<(Vec<Vec<Splice>>, String)> {
    let (mut old, mut new, mut made) = (old.to_string(), new.to_string(), Vec::new());
    for splices in edits {
        let there = |s: &Splice| Some(Splice { at: place(&old, &new, s)?, ..s.clone() });
        let there = splices.iter().map(there).collect::<Option<Vec<_>>>()?;
        (old, new) = (put(&old, splices)?, put(&new, &there)?);
        made.push(there);
    }
    Some((made, new))
}

/// Where in `new` this place of `old` is. Between their first and their last difference
/// it is found by its whole line, if just one line there is the same.
fn place(old: &str, new: &str, s: &Splice) -> Option<usize> {
    let gap = Gap::between(old, new);
    if s.at + s.old.len() <= gap.from {
        return Some(s.at);
    }
    if s.at >= gap.from + gap.was {
        return Some(s.at + gap.is - gap.was);
    }
    let from = old[..s.at].rfind('\n').map_or(0, |i| i + 1);
    let line = old[from..].lines().next()?;
    let mut at = 0;
    let starts = new.split_inclusive('\n').map(|l| {
        at += l.len();
        (at - l.len(), l)
    });
    let mut same = starts.filter(|(at, l)| at + l.len() > gap.from && *at < gap.from + gap.is && l.lines().next() == Some(line));
    let (there, _) = same.next()?;
    same.next().is_none().then_some(there + s.at - from)
}

pub struct Page {
    path: PathBuf,
    /// The song as the file has it, and as it is drawn.
    hand: Hand,
    score: Score,
    booth: Arc<Booth>,
    /// To the song that plays, or stands still.
    line: Line,
    /// How close one is: 0 with the whole song in view, and so far still to go.
    closer: f64,
    to_go: f64,
    /// The beat at the left edge, and the middle of the upper lane.
    from: f64,
    top: f32,
    /// Where the pointer was last.
    pointed: Option<Pos2>,
    goal: Option<Goal>,
    drag: Option<Drag>,
    said: Option<Said>,
    /// The file has a text that can't be read. It is not written over.
    broken: Option<String>,
    /// What takes an edit back, and what makes it again.
    undo: Vec<Vec<Splice>>,
    redo: Vec<Vec<Splice>>,
    /// Among what can be made again is an edit that somebody has saved over. The next
    /// pull doesn't throw it away.
    owed: bool,
    glow: HashMap<Sign, Glow>,
    /// The file when it was last looked at.
    seen: Option<(SystemTime, u64)>,
    /// When that was new, and whether the text was read once more after a `TICK`.
    new_since: Instant,
    sure: bool,
    looked: Instant,
    /// The thread has a text that it hasn't answered for.
    told: bool,
    /// What Space has made of the song: it plays `From` a beat, since then, or it is
    /// `Silent`, as at first. And what Space has asked for since.
    course: Course,
    since: Instant,
    coming: Option<Course>,
    /// The tracks that are heard alone. None: all of them.
    alone: Vec<String>,
    /// Nobody has pressed Space yet.
    new_here: bool,
    /// Somebody has clicked, scrolled or pressed a key here. Until then the pointer lies
    /// where the double-click on the file has left it, and says nothing about the song.
    touched: bool,
    /// The beat the song was on in the frame before this one.
    played: Option<f64>,
    /// Somebody sings into the song, and the line that comes of it.
    voice: Option<sing::Voice>,
    sung: Option<sing::Coming>,
    /// How late what is sung here is, seconds. And nobody has sung yet.
    late: f64,
    new_voice: bool,
    /// The copper and the notes on it, while nothing about them moves, and what they
    /// were painted for.
    copper: Option<Copper>,
    notes: Option<(View, Arc<Mesh>, Paint)>,
}

/// Is this a hand at the song, and not only a pointer that comes by? (Space just plays.)
fn is_a_touch(event: &egui::Event) -> bool {
    match event {
        egui::Event::PointerButton { pressed, .. } => *pressed,
        egui::Event::Key { key, pressed, .. } => *pressed && *key != egui::Key::Space,
        egui::Event::MouseWheel { .. } | egui::Event::Zoom(_) => true,
        _ => false,
    }
}

impl Page {
    /// The surface for the song at `path`, which was opened at rest (`watch::at_rest`),
    /// with a line to it.
    pub fn open(path: &str, booth: Arc<Booth>, line: Line) -> Result<Page, String> {
        let path = PathBuf::from(path);
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Err(format!("{}: only a .song has a text that a hand could change", path.display()));
        }
        let seen = stamp(&path.to_string_lossy());
        let hand = Hand::read(&desk::read(&path)?, path.parent())?;
        Ok(Page {
            score: Score::of(&hand, None),
            path,
            hand,
            booth,
            line,
            closer: 0.0,
            to_go: 0.0,
            from: 0.0,
            top: 0.0,
            pointed: None,
            goal: None,
            drag: None,
            said: None,
            broken: None,
            undo: Vec::new(),
            redo: Vec::new(),
            owed: false,
            glow: HashMap::new(),
            seen,
            new_since: Instant::now(),
            sure: false,
            looked: Instant::now(),
            told: false,
            course: Course::Silent,
            since: Instant::now(),
            coming: None,
            alone: Vec::new(),
            new_here: true,
            touched: false,
            played: None,
            voice: None,
            sung: None,
            late: 0.0,
            new_voice: true,
            copper: None,
            notes: None,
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
        let body = band.bodies.get(drag.body?)?;
        Some((self.line.channel(band.channel), body.key?.round().clamp(0.0, 127.0) as u8, body.vel))
    }

    /// The text is another one now. The surface stays where it is.
    fn has(&mut self, hand: Hand) {
        self.score = Score::of(&hand, Some(&self.score));
        self.hand = hand;
        (self.copper, self.notes, self.goal) = (None, None, None);
        // (with none of them left, all are heard)
        if !self.hand.song.tracks.iter().any(|track| self.alone.contains(&track.0)) {
            self.alone.clear();
        }
    }

    // ---- the file, and the song that plays

    /// Somebody else may have written in the file.
    pub fn keep_up(&mut self) {
        if self.drag.is_some() || self.looked.elapsed() < LOOK_EVERY {
            return;
        }
        self.looked = Instant::now();
        let seen = stamp(&self.path.to_string_lossy());
        if seen != self.seen {
            self.has_seen(seen);
        } else if self.sure {
            return;
        }
        let sure = self.new_since.elapsed() > TICK;
        // (an editor may be putting a new file in its place just now)
        let Ok(text) = desk::read(&self.path) else { return };
        self.sure = sure;
        // (some editors empty a file before they write it)
        if text.is_empty() && !sure {
            return;
        }
        self.go_on(text);
    }

    fn has_seen(&mut self, seen: Option<(SystemTime, u64)>) {
        (self.seen, self.new_since, self.sure) = (seen, Instant::now(), false);
    }

    /// The file says this now. How many of your last edits are not in it any more, or
    /// None if it can't be read.
    fn go_on(&mut self, text: String) -> Option<usize> {
        if text == self.hand.text {
            self.broken = None;
            return Some(0);
        }
        let new = match self.hand.again(&text) {
            Ok(new) => new,
            Err(e) => {
                self.broken = Some(format!("The file can't be read right now: {e}"));
                return None;
            }
        };
        let lost = self.carry(&text);
        let before: HashSet<Sign> = self.hand.steps.iter().filter_map(sign).collect();
        let fresh = new.steps.iter().filter_map(sign).filter(|s| !before.contains(s));
        self.glow.extend(fresh.map(|s| (s, Glow { age: 0.0, yours: false })));
        self.broken = None;
        self.has(new);
        self.say();
        Some(lost)
    }

    /// Somebody has saved `new`, and your edits are carried over it. If it was read before
    /// your last ones, it is closer to the text from before them than to yours, and has
    /// lost them. That is said, and they wait to be made again. How many are they?
    fn carry(&mut self, new: &str) -> usize {
        let mut text = self.hand.text.clone();
        let (mut least, mut lost, mut read) = (apart(&text, new), 0, text.clone());
        for (i, splices) in self.undo.iter().rev().enumerate() {
            let Some(before) = put(&text, splices) else { break };
            text = before;
            let far = apart(&text, new);
            if far < least {
                (least, lost, read) = (far, i + 1, text.clone());
            }
        }
        let gone = self.undo.split_off(self.undo.len() - lost);
        let gone: Vec<Vec<Splice>> = gone.iter().map(|splices| back(splices)).collect();
        Gap::between(&read, new).carry(&mut self.undo);
        let made = again(&read, new, &gone);
        if lost > 0 {
            let keys = if cfg!(target_os = "macos") { "Shift-Cmd-Z" } else { "Ctrl-Shift-Z" };
            let (what, back) = match lost {
                1 => ("change".to_string(), format!("{keys} brings it back.")),
                _ => (format!("{lost} changes"), format!("{keys} brings them back, one by one.")),
            };
            let then = if made.is_some() { back } else { "It has something else in that place.".to_string() };
            self.remark(&format!("The file was saved without your last {what}. {then}"), None);
        }
        match made {
            Some((made, whole)) => {
                Gap::between(&self.hand.text, &whole).carry(&mut self.redo);
                self.redo.extend(made.into_iter().rev());
                self.owed |= lost > 0;
            }
            None => self.redo.clear(),
        }
        lost
    }

    /// The song that plays goes on with the text as it is. (One that stands still gets
    /// it from Space.)
    fn say(&mut self) {
        let Course::From { secs, .. } = self.coming.unwrap_or(self.course) else { return };
        let from = self.coming.map(|_| (secs - BEFORE_BAR_S).max(0.0));
        self.line.say(self.hand.text.clone(), from);
        self.told = true;
    }

    /// The song's second, while it plays.
    fn now(&self) -> Option<f64> {
        let Course::From { ends, .. } = self.course else { return None };
        let now = self.booth.song().filter(|now| *now < ends)?;
        Some(self.hand.song.clock.round.map_or(now, |round| round.place(now)))
    }

    /// The names of the tracks on a band.
    fn tracks<'a>(&'a self, band: &'a Band) -> impl Iterator<Item = &'a String> {
        self.hand.song.tracks.iter().filter(move |track| track.1 == band.channel).map(|track| &track.0)
    }

    /// Space: the song from where the pointer is, or from its beginning as long as nobody
    /// has touched it. Once more, and it stops. With Shift
    /// only the track there is heard; while the song plays it goes on so, and once more
    /// brings the others back.
    fn space(&mut self, ui: &egui::Ui, view: &View) {
        let one = space_struck(ui, Modifiers::SHIFT);
        if self.drag.is_some() || !(one || space_struck(ui, Modifiers::NONE)) {
            return;
        }
        self.booth.stop();
        self.said = None;
        self.new_here = false;
        self.told = true;
        let heard = self.coming.is_some() || self.booth.song().is_some();
        let plays = heard && matches!(self.coming.unwrap_or(self.course), Course::From { .. });
        let there = self.pointed.and_then(|at| self.score.bands.get(view.lane_at(at.y, &self.score)));
        let mut alone: Vec<String> = there.filter(|_| one).map_or(Vec::new(), |band| self.tracks(band).cloned().collect());
        if one && plays {
            if alone == self.alone {
                alone.clear();
            }
            self.line.only(alone.clone());
            self.alone = alone;
            self.say();
            return;
        }
        if plays {
            self.line.play(self.hand.song.copy_to_play(), None);
            self.coming = Some(Course::Silent);
            return;
        }
        self.play_from(view, alone);
    }

    /// Play from where the pointer is; only these tracks, if there are any.
    fn play_from(&mut self, view: &View, alone: Vec<String>) {
        let pointed = self.pointed.map_or(self.from, |at| view.beat(at.x)).clamp(0.0, self.score.end);
        let pointed = if self.touched { pointed } else { 0.0 };
        // From the bar it is in; close up, where one sees each beat, from the beat
        let bars = &self.hand.song.clock.bars;
        let beat = if view.zoom < BEAT_SEEN { bars.line_before(pointed) } else { (pointed + 1e-6).floor() };
        let secs = self.score.time.secs(beat);
        self.line.only(alone.clone());
        self.alone = alone;
        self.line.say(self.hand.text.clone(), Some((secs - BEFORE_BAR_S).max(0.0)));
        self.coming = Some(Course::From { beat, secs, ends: self.hand.song.is_over_at() });
    }

    /// What became of the text that the thread got, or of Space.
    fn hear(&mut self) {
        let over = |now: f64| matches!(self.course, Course::From { ends, .. } if now >= ends);
        if self.coming.is_none() && self.since.elapsed() > SETTLES && self.booth.song().is_some_and(over) {
            self.course = Course::Silent;
        }
        let answer = self.told.then(|| self.line.answer()).flatten();
        let Some(answer) = answer else { return };
        self.told = false;
        match (answer, self.coming.take()) {
            (Ok(()), coming) => {
                if let Some(coming) = coming {
                    (self.course, self.since) = (coming, Instant::now());
                }
                // (with a note behind the last one it ends later)
                if let Course::From { ends, .. } = &mut self.course {
                    *ends = self.hand.song.is_over_at();
                }
            }
            (Err(e), Some(_)) => self.remark(&e, None),
            (Err(e), None) if self.now().is_some() => self.remark(&format!("What plays stays as it was: {e}"), None),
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
            if self.go_on(theirs).is_none() {
                return Err(self.broken.clone().unwrap_or_default());
            }
            same(&mine, &self.hand).ok_or("somebody else has just changed this note, and this is how it is now")?
        };
        let moved = self.hand.edit(step, edit).map_err(|refused| refused.to_string())?;
        let Moved { hand, steps, splices, also, .. } = moved;
        if splices.is_empty() {
            return Ok(None);
        }
        let new = steps.iter().filter_map(|&k| sign(&hand.steps[k])).collect();
        self.keep(hand, &splices, new)?;
        // (what shares a level is one band here, and one sees that)
        let also = also.iter().filter(|also| **also != Also::SharedLevel);
        let also: Vec<String> = also.map(ToString::to_string).collect();
        Ok((!also.is_empty()).then(|| also.join(". ")))
    }

    /// The file has your change now, and the song that plays goes on with it. What is `new`
    /// glows.
    fn keep(&mut self, hand: Hand, splices: &[Splice], new: Vec<Sign>) -> Result<(), String> {
        desk::write(&self.path, &hand.text)?;
        self.has_seen(stamp(&self.path.to_string_lossy()));
        self.undo.push(back(splices));
        if self.owed {
            Gap::between(&self.hand.text, &hand.text).carry(&mut self.redo);
        } else {
            self.redo.clear();
        }
        self.glow.extend(new.into_iter().map(|sign| (sign, Glow { age: 0.0, yours: true })));
        self.has(hand);
        self.say();
        Ok(())
    }

    /// Take the last edit back, or make it again.
    fn turn_back(&mut self, again: bool) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        match self.go_on(theirs) {
            None => return Err(self.broken.clone().unwrap_or_default()),
            Some(0) => {}
            // (the edit that was meant is gone already, and that is said)
            Some(_) => return Ok(()),
        }
        let (from, to) = if again { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(splices) = from.last() else { return Ok(()) };
        let Some(text) = put(&self.hand.text, splices) else {
            from.pop();
            return Err("that place has changed since, so it stays as it is".into());
        };
        let hand = self.hand.again(&text)?;
        desk::write(&self.path, &text)?;
        // (it is off the pile once it is in the file)
        to.extend(from.pop().map(|splices| back(&splices)));
        self.owed &= !self.redo.is_empty();
        self.has_seen(stamp(&self.path.to_string_lossy()));
        self.has(hand);
        self.say();
        Ok(())
    }

    // ---- the hand

    /// The song, on this plate.
    pub fn show(&mut self, ui: &mut egui::Ui, plate: Option<TextureId>) {
        let field = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(field, Sense::click_and_drag());
        if let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|at| field.contains(*at)) {
            self.pointed = Some(at);
        }
        self.touched |= ui.input(|i| i.events.iter().any(is_a_touch));
        self.hear();
        let view = self.look_around(ui, &response);
        self.sing(ui, &response, &view);
        self.space(ui, &view);
        self.keys(ui);
        self.pull(ui, &response, &view);
        self.draw(ui, &view, response.hover_pos(), plate);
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
        let known = self.goal.filter(|goal| goal.at == at && along == vec2(0.0, 0.0));
        let goal = known.unwrap_or_else(|| {
            let note = self.under(&view, at).map(|(lane, i, _)| (lane, i));
            let lane = note.map_or_else(|| view.lane_at(at.y, &self.score), |note| note.0);
            let under = (at.y - view.lane_y(lane)) / view.semi;
            Goal { at, beat: view.beat(at.x), lane, note: note.map(|note| note.1), under }
        });
        self.goal = (along == vec2(0.0, 0.0)).then_some(goal);
        view = View::new(field, &self.score, self.closer, px);
        view.top = 0.0;
        let high = match (goal.note, self.score.bands.get(goal.lane)) {
            (Some(i), Some(band)) => view.y(band, goal.lane, &band.bodies[i]),
            _ => view.lane_y(goal.lane) + goal.under * view.semi,
        };
        let from = goal.beat - ((at.x - field.left() + along.x) as f64) / view.zoom;
        view.go(from, at.y + along.y - high, &self.score);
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
            self.drag = press.filter(|at| at.y > view.edge()).and_then(|at| self.taken(view, at));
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

    /// What a hand takes at `at`: a note, a band's edge, or a rest.
    fn taken(&self, view: &View, at: Pos2) -> Option<Drag> {
        let drag = |lane, body, was, pull| Drag { lane, body, was, from: at, pull, edit: None, now: None };
        if let Some((lane, i, pull)) = self.under(view, at) {
            return Some(drag(lane, Some(i), self.score.bands[lane].bodies[i].clone(), pull));
        }
        if let Some(lane) = self.edge_at(view, at) {
            // (of tracks that share a strip, the first has its level)
            let first = self.score.bands[lane].bodies.iter().min_by_key(|b| self.hand.steps[b.step].part)?;
            return Some(drag(lane, None, first.clone(), Some(Pull::Track)));
        }
        let lane = view.lane_at(at.y, &self.score);
        let band = self.score.bands.get(lane).filter(|_| view.z >= CLOSE)?;
        let up = view.lane_y(lane) - at.y;
        if up.abs() > 0.5 * view.lane {
            return None;
        }
        let (key, high) = band.key_at(band.middle + (up / view.semi_of(band)) as f64)?;
        let beat = ((view.beat(at.x) / GRID).floor() * GRID).max(0.0);
        // (of several tracks the one that plays such a note close by)
        let near = band.bodies.iter().filter(|b| !band.drums || b.key == Some(key));
        let near = near.min_by(|a, b| (a.beat - beat).abs().total_cmp(&(b.beat - beat).abs()))?;
        let step = self.hand.room_at(self.hand.steps[near.step].part, beat)?;
        let (key, chord) = (Some(key), (high, high));
        let was = Body { step, note: 0, beat, end: beat, key, high, chord, vel: NEW, tail: near.tail };
        let place = self.hand.copies(step).iter().position(|&k| k == step)?;
        Some(drag(lane, Some(band.bodies.len() + place), was, Some(Pull::New)))
    }

    /// The band whose upper edge is there, if it is thick enough to be taken by it.
    fn edge_at(&self, view: &View, at: Pos2) -> Option<usize> {
        let lane = view.lane_at(at.y, &self.score);
        let own = || Some(Edges::of(view, self.score.bands.get(lane)?, lane).at(view, at.x));
        let known = self.copper.as_ref().filter(|copper| copper.of == *view);
        let known = known.and_then(|copper| Some(copper.edges.get(lane)?.as_ref()?.at(view, at.x)));
        let [top, bottom] = known.or_else(own)?;
        (bottom - top >= 2.0 * EDGE_OF && (top - at.y).abs() < EDGE).then_some(lane)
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
                // (a drum's rows are not semitones, and it says why it can't move)
                let semi = if band.drums { view.semi } else { view.semi_of(band) };
                let by = (-way.y / semi).round() as i32;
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
            Pull::New => {
                let rest = &self.hand.steps[drag.was.step];
                let after = drag.was.beat - rest.beat;
                let most = if rest.end > drag.was.beat { rest.end - drag.was.beat } else { f64::INFINITY };
                let beats = ((view.beat(at.x) - drag.was.beat) / grid).round() * grid;
                // (up and down it is another one, as with a note that is there)
                let up = if band.drums { 0.0 } else { (-way.y / view.semi_of(band)).round() as f64 };
                let key = drag.was.key.map_or(60, |key| (key + up).clamp(0.0, 127.0) as i32);
                (beats > 0.0).then_some(Edit::Note { after, beats: beats.min(most), key, level: None })
            }
            Pull::Track => {
                let [top, bottom] = Edges::of(view, band, drag.lane).at(view, drag.from.x);
                let half = 0.5 * (bottom - top);
                let was = self.hand.level(self.hand.steps[drag.was.step].part).unwrap_or(1.0);
                let to = (was * (half - way.y).max(0.0) / half).min(4.0);
                let to = (to * 100.0).round() / 100.0;
                (to != was).then_some(Edit::Level(to))
            }
        };
        if edit != drag.edit {
            drag.edit = edit;
            drag.now = edit.map(|edit| self.with(band, drag.was.step, edit));
        }
    }

    /// The band with this edit made to a note and its copies.
    fn with(&self, band: &Band, step: usize, edit: Edit) -> Band {
        let steps = &self.hand.steps;
        let place = steps[step].place;
        let mut band = band.clone();
        if let Edit::Level(to) = edit {
            band.turn_up(to / self.hand.level(steps[step].part).unwrap_or(1.0).max(1e-3));
        }
        if let Edit::Note { after, beats, key, .. } = edit {
            let key = key as f64;
            let like = band.bodies.iter().find(|b| band.drums && b.key == Some(key));
            let (high, tail) = like.map_or((key, None), |b| (b.high, b.tail));
            let new = self.hand.copies(step).into_iter().map(|step| {
                let beat = steps[step].beat + after;
                Body { step, note: 0, beat, end: beat + beats, key: Some(key), high, chord: (high, high), vel: NEW, tail }
            });
            band.bodies.extend(new);
        }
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
        let plays = |s: &&Step| notes_of(s).is_some();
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

    fn draw(&mut self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>, plate: Option<TextureId>) {
        let painter = ui.painter_at(view.field);
        if let Some(plate) = plate {
            painter.add(Shape::mesh(paint::plate(plate, view.field)));
        }
        let now = self.now().map(|secs| self.score.time.beat(secs));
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

        let cooling = self.cool(ui, view);
        let quiet = self.drag.is_none();
        let known = self.copper.take().filter(|copper| quiet && copper.of == *view);
        let copper = known.unwrap_or_else(|| self.paint_copper(view, &light));
        let known = self.notes.take().filter(|(of, _, paint)| {
            let dry = !cooling && !paint.cooling;
            quiet && of == view && (dry || paint.at.elapsed() < COOLS_EVERY)
        });
        let fresh = || (Arc::new(self.paint_notes(view, &light)), Paint { at: Instant::now(), cooling });
        let (notes, paint) = known.map_or_else(fresh, |(_, mesh, paint)| (mesh, paint));
        for mesh in [&copper.mesh, &notes] {
            painter.add(Shape::mesh(Arc::clone(mesh)));
        }

        let mut over = Mesh::default();
        if let Some(now) = now {
            self.draw_now(&mut over, view, &light, now);
        }
        let front = self.front(view, pointer);
        if let Some((lane, i)) = front.filter(|_| self.drag.is_none() && view.note > HINTED) {
            let band = &self.score.bands[lane];
            let b = &band.bodies[i];
            let sounds = now.is_some_and(|now| self.sounds(b, now));
            let metal = if sounds { blend(SOUND, SOUND, 0.0) } else { self.metal(b.step) };
            paint::note(&mut over, view, &light, &view.form(band, lane, b, &self.score), metal);
        }
        painter.add(Shape::mesh(over));
        self.draw_hand(&painter, view);
        self.draw_voice(&painter, view, now);
        self.draw_names(&painter, view, front, &copper.edges);
        if quiet {
            self.copper = Some(copper);
            self.notes = Some((*view, notes, paint));
        }
        if let Some(plate) = plate {
            painter.add(Shape::mesh(paint::upper_edge(plate, view.field)));
        }
        self.draw_parts(&painter, view);
        self.draw_said(&painter, view);
        self.draw_space(&painter, view);
        self.point(ui, view, pointer);

        let moves = now != self.played;
        self.played = now;
        if moves || self.told || self.drag.is_some() || self.is_sung_to() {
            // (egui's own clock wakes the window once a second at the latest)
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if cooling {
            ui.ctx().request_repaint_after(COOLS_EVERY);
        }
    }

    /// What is new gets older while it is in view, and only then: whoever was away finds
    /// it as it was. True if anything in view still changes its colour.
    fn cool(&mut self, ui: &egui::Ui, view: &View) -> bool {
        let (dt, looks) = ui.input(|i| (i.unstable_dt.clamp(0.0, 1.0), i.focused));
        let (from, to) = (view.from, view.beat(view.field.right()));
        let bands = &self.score.bands;
        let mut any = false;
        self.glow.retain(|sign, glow| {
            let lane = bands.iter().position(|b| b.channel == sign.0);
            let y = lane.map(|lane| view.lane_y(lane)).filter(|y| view.field.y_range().contains(*y));
            if y.is_some() && (from..to).contains(&(sign.1 as f64 * 1e-4)) {
                any = true;
                glow.age += if looks { dt } else { 0.0 };
            }
            glow.age < COLD_S
        });
        any
    }

    /// The line stays in view while the song plays, if it was in view.
    fn run_along(&mut self, view: &View, now: Option<f64>) {
        let (Some(now), Some(before)) = (now, self.played) else { return };
        let right = view.beat(view.field.right() - 24.0);
        if self.drag.is_none() && before < right && now >= right && now - before < 2.0 && self.closer > 0.0 {
            self.from = now - LEFT as f64 / view.zoom;
            self.goal = None;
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
        Some(view.form(band, drag.lane, band.bodies.get(drag.body?)?, &self.score))
    }

    /// A note as it lies on its band. A hit fades before it gets to the names of the
    /// rows at the left edge.
    fn form(&self, view: &View, band: &Band, lane: usize, b: &Body) -> paint::Form {
        let mut form = view.form(band, lane, b, &self.score);
        if band.drums {
            let clear = ((form.left() - view.field.left() - ROW_NAMES) / 12.0).clamp(0.0, 1.0);
            let there = 1.0 - rows_show(view) * (1.0 - clear);
            form.rows.iter_mut().for_each(|row| row[2] *= there);
        }
        form
    }

    fn glow(&self, step: usize) -> Option<Glow> {
        if self.glow.is_empty() {
            return None;
        }
        self.glow.get(&sign(&self.hand.steps[step])?).copied()
    }

    /// A note's metal while nobody holds it: what is new cools down to the others'.
    fn metal(&self, step: usize) -> [crate::metal::Rgb; 3] {
        self.glow(step).map_or(blend(REST, REST, 0.0), |glow| {
            blend(REST, if glow.yours { BRASS } else { BLUE }, glow.left(COLOR_S))
        })
    }

    /// Does it sound on this beat?
    fn sounds(&self, b: &Body, now: f64) -> bool {
        let time = &self.score.time;
        b.beat <= now && now < b.end.max(time.beat(time.secs(b.beat) + SHINE_S))
    }

    /// The note in the hand or under the pointer: it lies in front, and its name with it.
    fn front(&self, view: &View, pointer: Option<Pos2>) -> Option<(usize, usize)> {
        if let Some(drag) = &self.drag {
            return Some((drag.lane, drag.body?));
        }
        let at = pointer.filter(|at| at.y > view.edge())?;
        self.under(view, at).map(|(lane, i, _)| (lane, i))
    }

    /// The lanes in view.
    fn lanes<'a>(&self, view: &'a View) -> impl Iterator<Item = usize> + 'a {
        (0..self.score.bands.len()).filter(move |lane| {
            let y = view.lane_y(*lane);
            y + view.lane > view.field.top() && y - view.lane < view.field.bottom()
        })
    }

    fn paint_copper(&self, view: &View, light: &Light) -> Copper {
        let mut mesh = Mesh::default();
        let mut edges: Vec<Option<Edges>> = self.score.bands.iter().map(|_| None).collect();
        for lane in self.lanes(view) {
            let own = Edges::of(view, self.band(lane), lane);
            paint::band(&mut mesh, view, light, &own, lane);
            edges[lane] = Some(own);
        }
        Copper { of: *view, mesh: Arc::new(mesh), edges }
    }

    /// The notes. (The one in the hand comes later.)
    fn paint_notes(&self, view: &View, light: &Light) -> Mesh {
        let mut mesh = Mesh::default();
        let held = self.drag.as_ref();
        let note = held.filter(|drag| drag.pull != Some(Pull::Track));
        let place = note.map(|drag| self.hand.steps[drag.was.step].place);
        for lane in self.lanes(view) {
            let band = self.band(lane);
            // (where each drum was drawn last, and how hard it was)
            let mut last: HashMap<i64, (f32, f32)> = HashMap::new();
            for (i, b) in band.bodies.iter().enumerate() {
                let (left, right) = (view.x(b.beat), view.x(b.end));
                if right < view.field.left() - 60.0 || left > view.field.right() || b.end <= b.beat {
                    continue;
                }
                if held.is_some_and(|drag| drag.lane == lane && drag.body == Some(i)) {
                    continue;
                }
                let glow = self.glow(b.step);
                if let (Some(key), Some(_), None) = (b.key, b.tail, glow) {
                    // Of hits that lie on one another from afar, one is enough
                    let last = last.entry(key as i64).or_insert((f32::NEG_INFINITY, 0.0));
                    if left - last.0 < 1.2 && b.vel <= last.1 {
                        continue;
                    }
                    *last = (left, b.vel);
                }
                let form = self.form(view, band, lane, b);
                let mut metal = self.metal(b.step);
                // (of a chord pulled higher only the one note moves)
                let alone = held.filter(|drag| matches!(drag.pull, None | Some(Pull::Pitch)));
                let moves = alone.map_or(true, |drag| drag.was.note == b.note);
                if moves && place == Some(self.hand.steps[b.step].place) {
                    metal = blend(REST, BRASS, 0.55); // (it moves along)
                } else if let Some(glow) = glow {
                    let color = if glow.yours { 0xFFD98A } else { 0x9ADBFF };
                    paint::halo(&mut mesh, &form, color, 5.0 + 13.0 * view.z, 0.5 * glow.left(HALO_S));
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
        let heard = |band: &Band| self.alone.is_empty() || self.tracks(band).any(|track| self.alone.contains(track));
        for (lane, band) in self.score.bands.iter().enumerate().filter(|(_, band)| heard(band)) {
            let from = band.bodies.partition_point(|b| b.beat < now - 64.0);
            for b in band.bodies[from..].iter().take_while(|b| b.beat <= now).filter(|b| self.sounds(b, now)) {
                let form = self.form(view, band, lane, b);
                if form.right() < view.field.left() || form.left() > view.field.right() || self.drag.is_some() {
                    continue;
                }
                paint::halo(mesh, &form, PLAYS, 4.0 + 9.0 * view.z, 0.42);
                paint::note(mesh, view, light, &form, blend(SOUND, SOUND, 0.0));
            }
        }
        let (x, top, bottom) = (view.x(now), view.field.top() + OVER - 40.0, view.field.bottom());
        paint::fading_line(mesh, x, top, bottom, 7.0, PLAYS, 0.10);
        paint::fading_line(mesh, x, top, bottom, 1.5, PLAYS, 0.85);
    }

    /// The note in the hand, and where it was.
    fn draw_hand(&self, painter: &Painter, view: &View) {
        // (it is out of the metal, and brass has its own colour)
        let light = &Light { screen: view.field, lamps: &[] };
        let Some((drag, form)) = self.drag.as_ref().zip(self.in_hand(view)) else { return };
        if drag.now.is_some() && drag.pull != Some(Pull::New) {
            let was = view.form(&self.score.bands[drag.lane], drag.lane, &drag.was, &self.score);
            painter.add(Shape::closed_line(was.outline(), Stroke::new(1.3_f32, YOU.gamma_multiply(0.5))));
        }
        let mut mesh = Mesh::default();
        let body = drag.now.as_ref().zip(drag.body).and_then(|(band, i)| band.bodies.get(i));
        let shut = body.is_some_and(|b| b.end <= b.beat);
        if !shut {
            paint::halo(&mut mesh, &form, 0xFFD98A, 6.0 + 14.0 * view.z, 0.34);
            paint::note(&mut mesh, view, light, &form, blend(BRASS, BRASS, 0.0));
        }
        painter.add(Shape::mesh(mesh));
    }

    /// The names of the parts, along the upper edge.
    fn draw_parts(&self, painter: &Painter, view: &View) {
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

    }

    /// The names of the tracks, and of the notes that have room for one.
    fn draw_names(&self, painter: &Painter, view: &View, front: Option<(usize, usize)>, edges: &[Option<Edges>]) {
        let field = view.field;
        for lane in self.lanes(view) {
            let band = self.band(lane);
            draw_track(painter, view, band, lane, edges[lane].as_ref().and_then(Edges::top));
            if view.note < HINTED {
                continue;
            }
            // (a drum's name stands in its row, and on a hit only in front)
            draw_rows(painter, view, band, lane);
            let named = |i: usize| !band.drums || front == Some((lane, i));
            let there = band.bodies.iter().enumerate().filter(|(_, b)| b.end > b.beat);
            let there = there.filter(|(_, b)| view.x(b.end) > field.left() && view.x(b.beat) < field.right());
            let seen: Vec<(usize, &Body, Rect)> = there.map(|(i, b)| (i, b, view.around(band, lane, b))).collect();
            let (mut names, mut without) = (Vec::new(), HashSet::new());
            for (i, b, r) in seen.iter().filter(|(i, _, r)| r.height() > HINTED && named(*i)) {
                let Some(name) = b.key.and_then(|key| band.name_of(key)) else { continue };
                let (mut size, mut color, mut y) = ((0.62 * r.height()).round().min(21.0), INK, r.center().y);
                let mut text = painter.layout_no_wrap(name.clone(), FontId::proportional(size), color);
                let left = if b.tail.is_none() {
                    let time = &self.score.time;
                    let slow = view.x(time.beat(time.secs(b.beat) + band.envelope.attack)) - r.left();
                    r.left() + 9.0 + (0.8 * slow).min(40.0)
                } else if text.size().x < r.width() - 2.0 {
                    r.center().x - 0.5 * text.size().x
                } else {
                    // (most hits are too narrow for their name: it stands over them)
                    (size, color, y) = (14.0, TXT, r.top() - 8.0);
                    text = painter.layout_no_wrap(name, FontId::proportional(size), color);
                    r.center().x - 0.5 * text.size().x
                };
                let letters = Rect::from_min_size(pos2(left, y - 0.36 * size), vec2(text.size().x, 0.72 * size));
                let fits = b.tail.is_some() || letters.right() < r.right() - 4.0;
                // No name is better than half of one, except in front, and of a chord none is
                // better than some
                let free = || seen.iter().all(|(k, _, other)| k == i || !other.intersects(letters));
                let front = front == Some((lane, *i));
                let shows = if front { 1.0 } else { ((r.height() - HINTED) / (NAMED - HINTED)).min(1.0) };
                let has_room = fits && free();
                if !has_room {
                    without.insert(b.step);
                }
                if has_room || fits && front {
                    let at = pos2(left, y - 0.5 * text.size().y);
                    names.push((b.step, front, at, text, color.gamma_multiply(shows)));
                }
            }
            for (.., at, text, color) in names.into_iter().filter(|name| name.1 || !without.contains(&name.0)) {
                painter.galley_with_override_text_color(at, text, color);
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
        // (the note may have been the last one of its track, and then there is no band)
        let there = at.and_then(|(beat, lane, high)| Some((beat, lane, high, self.score.bands.get(lane)?)));
        let place = match there {
            Some((beat, lane, high, band)) => {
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

    /// What nobody can see: it is said until somebody has done it.
    fn draw_space(&self, painter: &Painter, view: &View) {
        if self.new_here {
            let at = pos2(view.field.center().x, view.field.bottom() - 0.5 * UNDER);
            painter.text(at, Align2::CENTER_CENTER, "Space to play, hold Tab to sing", FontId::proportional(16.0), TXT_LOW);
        }
    }

    /// The pointer says what the hand would take.
    fn point(&self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let pointer = pointer.filter(|at| at.y > view.edge());
        let pull = match &self.drag {
            Some(drag) => drag.pull,
            None => match pointer.and_then(|at| self.under(view, at)) {
                Some((.., pull)) => pull,
                None if pointer.is_some_and(|at| self.edge_at(view, at).is_some()) => Some(Pull::Track),
                None => return,
            },
        };
        ui.ctx().set_cursor_icon(match pull {
            Some(Pull::Level | Pull::Track) => CursorIcon::ResizeVertical,
            Some(Pull::Longer | Pull::New) => CursorIcon::ResizeHorizontal,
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

/// A track's name stands before its band. When that is out of sight, the name stays at
/// the left edge, over all that one sees of the band (`top`).
fn draw_track(painter: &Painter, view: &View, band: &Band, lane: usize, top: Option<f32>) {
    let field = view.field;
    let text = painter.layout_no_wrap(band.name.clone(), FontId::proportional(16.0), TXT_LOW);
    let size = text.size();
    let (left, inside) = (view.x(band.begins()) - 9.0 - size.x, field.left() + 14.0);
    if left > field.right() {
        return;
    }
    let first = band.bodies.iter().map(|b| b.beat).fold(f64::INFINITY, f64::min);
    let beside = view.band(band, lane, first + 1.0).0;
    let top = top.unwrap_or(view.lane_y(lane));
    let free = (top - 0.5 * size.y - 1.0).max(view.edge() + 0.5 * size.y);
    let over = free.max(view.lane_y(lane) - 0.5 * (view.lane - size.y));
    // (right under the edge of a drum machine's band its rows have their names)
    let over = if band.drums { lerp(over, free, rows_show(view)) } else { over };
    // (it goes there while the band's beginning goes out of sight)
    let y = lerp(beside, over, ((inside - left) / 40.0).clamp(0.0, 1.0));
    painter.galley(pos2(left.max(inside), y - 0.5 * size.y), text, TXT_LOW);
}

/// How much of the names of a drum machine's rows shows: from afar nothing.
fn rows_show(view: &View) -> f32 {
    ((view.note - NAMED) / 8.0).clamp(0.0, 1.0)
}

/// Each drum's name at the beginning of its row, or at the left edge when that is out of
/// sight.
fn draw_rows(painter: &Painter, view: &View, band: &Band, lane: usize) {
    let apart = band.rows.get(1).map_or(f64::INFINITY, |row| row.1 - band.rows[0].1);
    let size = (0.9 * apart as f32 * view.semi_of(band)).min(14.0);
    if size < 8.0 {
        return;
    }
    let first = band.bodies.iter().map(|b| b.beat).fold(f64::INFINITY, f64::min);
    for &(key, high) in &band.rows {
        let Some(name) = band.name_of(key) else { continue };
        let text = painter.layout_no_wrap(name, FontId::proportional(size), TXT);
        let left = (view.x(first) - 10.0 - text.size().x).max(view.field.left() + 14.0);
        let y = view.lane_y(lane) - (high - band.middle) as f32 * view.semi_of(band);
        let at = pos2(left, y - 0.5 * text.size().y);
        painter.galley_with_override_text_color(at, text, TXT.gamma_multiply(0.85 * rows_show(view)));
    }
}

#[cfg(test)]
pub(crate) mod tests;
