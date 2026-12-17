// The bench: the notes of one track, large, to be pulled with the mouse.
//
// What stands here is the song's text (hand.rs), and nothing is kept beside
// it. A note that is pulled shows at once what the text would say and what
// else would move with it; when it is let go, the text is in the file, and the
// song that plays goes on with it (`Line::say`, watch.rs). Somebody else who
// writes in the file is seen too: their notes glow for a while.
//
//   up and down    another pitch        its end    longer or shorter
//   sideways       another time         with Cmd   how hard it is struck
//   Space          plays from the bar before it, and stops
//   Cmd-Z          takes the last pull back
//
// A note that is written once and plays eight times is bright where it stands
// first, and moves in all eight places.

use crate::drums;
use crate::hand::{back, put, Edit, Hand, Moved, Splice};
use crate::panel::{self, INSET, IVORY, PHOSPHOR, TOUCH, TOUCH_HI, TOUCH_INK, TOUCH_TXT, TXT, TXT_MID};
use crate::panel::{EBONY, WELL_LINE, WELL_TXT};
use crate::song::places::{By, Place, Step, What};
use crate::song::{end_seconds, read_with_places, Song};
use crate::tune::booth::Booth;
use crate::tune::roll::{space_struck, Course, BEFORE_BAR_S};
use crate::tune::{desk, notes};
use crate::watch::{beat_at, stamp, Line};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Modifiers, Painter, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// A note where it is written, and where it plays again.
const NOTE: Color32 = TOUCH;
const COPY: Color32 = Color32::from_rgb(0x85, 0x6c, 0x3a);
/// Somebody else's.
const THEIRS: Color32 = Color32::from_rgb(0xff, 0x8f, 0x78);
/// The rows of the white keys, and every row with a note in it.
const ROW: Color32 = Color32::from_rgb(0x14, 0x1d, 0x19);
const ROW_IN_USE: Color32 = Color32::from_rgb(0x1b, 0x26, 0x21);

/// The list of the tracks, the space beside it, and one of its lines.
const LIST_W: f32 = 150.0;
const GAP: f32 = 12.0;
const LIST_ROW: f32 = 26.0;
/// Left of the notes: the rows' names and the keys. Over them the bars, and
/// under everything the line of the text.
const NAMES_W: f32 = 38.0;
const KEYS_W: f32 = 26.0;
const BARS_H: f32 = 24.0;
const STRIP_H: f32 = 34.0;
const TYPE: f32 = 12.5;
const LINE_TYPE: f32 = 14.5;

/// A row is between so many points high; what doesn't fit is scrolled to.
const MIN_ROW: f32 = 14.0;
const MAX_ROW: f32 = 34.0;
/// So many keys are in view at least, and so many beyond the outermost notes.
const MIN_KEYS: i32 = 14;
const SPARE_KEYS: i32 = 3;
/// The beats in view when a track is opened, and the fewest.
const OPEN_BEATS: f64 = 16.0;
const MIN_BEATS: f64 = 1.0;
/// A hand that holds a note still doesn't mean to move it.
const STILL: f32 = 3.0;
/// So close to its end, a note is taken by the end.
const END: f32 = 6.0;
/// A note moves by so many beats, and with Shift by so many.
const GRID: f64 = 0.25;
const FINE_GRID: f64 = 1.0 / 32.0;
/// So many points up or down are all there is from silent to loud.
const LEVEL_TRAVEL: f32 = 150.0;
/// Somebody else's notes glow for so long.
const GLOW: Duration = Duration::from_secs(2);
/// How often the file is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(200);

const HINT: &str = "Pull a note up, down or sideways, or by its end; with Cmd, how hard it is struck.";

/// The drums from the floor up, as a song writes them.
const DRUMS: [&str; 14] =
    ["BD", "SD", "RS", "CP", "CH", "PH", "OH", "LT", "MT", "HT", "RD", "RB", "CR", "CX"];

/// Whose hand is on a note. (There is one, until the page hears of others.)
struct Who {
    name: &'static str,
    color: Color32,
}
const YOU: Who = Who { name: "you", color: TOUCH };

/// A note as it is drawn. Beats are the song's.
#[derive(Clone, Debug, PartialEq)]
struct Body {
    /// Its step in the text, and which of the step's notes it is.
    step: usize,
    note: usize,
    beat: f64,
    end: f64,
    /// A MIDI note, in fractions if need be.
    key: f64,
    vel: f32,
    /// It is written where another one stands.
    copy: bool,
}

/// What is written once and plays `times` times: where it is written, and
/// where the last copy ends.
#[derive(Clone, Debug, PartialEq)]
struct Block {
    from: f64,
    to: f64,
    last: f64,
    times: usize,
}

/// One track as the text has it.
#[derive(Default)]
struct Score {
    bodies: Vec<Body>,
    blocks: Vec<Block>,
    /// The drums it has, from the floor up; None: it plays keys.
    drums: Option<Vec<u8>>,
}

impl Score {
    fn of(hand: &Hand, channel: u16) -> Score {
        let mut score = Score::default();
        let steps = || hand.steps.iter().enumerate().filter(|(_, s)| s.channel == channel && s.by != By::Lane);
        let mut times: HashMap<Place, usize> = HashMap::new();
        for (_, step) in steps() {
            *times.entry(step.place).or_default() += 1;
        }
        // (the block a place belongs to, and the one that is still growing)
        let mut blocks: HashMap<Place, usize> = HashMap::new();
        let mut open: Option<usize> = None;
        let mut seen: HashSet<Place> = HashSet::new();
        for (i, step) in steps() {
            let What::Notes { on, vel, pitches } = &step.what else { continue };
            // One formula or drum row is many notes, and none of them a copy
            let many = hand.text.get(step.place.from..step.place.to);
            let many = many.is_some_and(|text| text.contains('{') || crate::grid::is_row(text));
            let copy = !seen.insert(step.place) && !many;
            let times = if many { 1 } else { times[&step.place] };
            let body = |(note, &key): (usize, &f64)| Body {
                step: i,
                note,
                beat: *on,
                end: step.end.max(on + 0.02),
                key,
                vel: *vel,
                copy,
            };
            score.bodies.extend(pitches.iter().enumerate().map(body));
            if copy {
                open = None;
                if let Some(&k) = blocks.get(&step.place) {
                    let block: &mut Block = &mut score.blocks[k];
                    block.last = block.last.max(step.end);
                }
            } else if times < 2 {
                open = None;
            } else {
                let grows = open.filter(|&k| score.blocks[k].times == times);
                let k = grows.unwrap_or(score.blocks.len());
                if grows.is_none() {
                    score.blocks.push(Block { from: step.beat, to: step.end, last: step.end, times });
                }
                score.blocks[k].to = step.end;
                score.blocks[k].last = step.end;
                blocks.insert(step.place, k);
                open = Some(k);
            }
        }
        let bodies = &score.bodies;
        score.blocks.retain(|b| bodies.iter().any(|n| n.beat >= b.from - 1e-6 && n.beat < b.to));
        if drums::kit_for_channel(channel).is_some() {
            let mut used: Vec<u8> = bodies.iter().map(|b| b.key as u8).collect();
            let place = |key: &u8| (DRUMS.iter().position(|d| drum_name(*key) == Some(*d)).unwrap_or(99), *key);
            used.sort_unstable_by_key(place);
            used.dedup();
            score.drums = Some(used);
        }
        score
    }

    /// The row of a key: its number, or a drum's place from the floor up.
    fn row(&self, key: f64) -> f64 {
        match &self.drums {
            Some(drums) => drums.iter().position(|d| *d as f64 == key).unwrap_or(0) as f64,
            None => key,
        }
    }

    /// The rows it needs, the lowest and the highest.
    fn rows(&self) -> (i32, i32) {
        if let Some(drums) = &self.drums {
            return (0, drums.len().max(1) as i32 - 1);
        }
        let keys = || self.bodies.iter().map(|b| b.key.round() as i32);
        let (low, high) = (keys().min().unwrap_or(60), keys().max().unwrap_or(60));
        let more = (MIN_KEYS - (high - low + 1)).max(2 * SPARE_KEYS);
        ((low - more / 2).max(0), (high + more - more / 2).min(127))
    }

    /// When the last note is over.
    fn end(&self) -> f64 {
        self.bodies.iter().map(|b| b.end).fold(0.0, f64::max)
    }
}

/// How the field shows beats and rows.
#[derive(Clone, Copy)]
struct View {
    field: Rect,
    /// The beat at the left edge, and points per beat.
    from: f64,
    zoom: f64,
    /// The row that stands on the bottom edge, and how high rows are.
    floor: f64,
    row: f32,
}

impl View {
    fn x(&self, beat: f64) -> f32 {
        self.field.left() + ((beat - self.from) * self.zoom) as f32
    }
    fn beat(&self, x: f32) -> f64 {
        self.from + (x - self.field.left()) as f64 / self.zoom
    }
    /// The middle of a row.
    fn y(&self, row: f64) -> f32 {
        self.field.bottom() - (row - self.floor + 0.5) as f32 * self.row
    }
    fn row_at(&self, y: f32) -> f64 {
        self.floor - 0.5 + ((self.field.bottom() - y) / self.row) as f64
    }
    fn body(&self, score: &Score, b: &Body) -> Rect {
        let (left, right) = (self.x(b.beat), self.x(b.end));
        let half = 0.5 * self.row * (0.45 + 0.47 * b.vel.clamp(0.0, 1.0));
        let y = self.y(score.row(b.key));
        Rect::from_min_max(pos2(left, y - half), pos2((right - 1.0).max(left + 3.0), y + half))
    }
}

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
    /// As it was taken.
    body: Body,
    from: Pos2,
    /// Which way it is pulled. Not said yet while the hand is still.
    pull: Option<Pull>,
    /// What was tried last.
    edit: Option<Edit>,
    /// The song as it would be, if that is not what it is, and its track.
    moved: Option<(Moved, Score)>,
    /// The body that is in the hand there.
    now: Body,
}

/// What a step is, wherever it stands in the text.
type Sign = (u16, i64, i64, u32, Vec<i64>);

fn sign(step: &Step) -> Option<Sign> {
    let What::Notes { on, vel, pitches } = &step.what else { return None };
    let whole = |x: f64| (x * 1e4).round() as i64;
    let pitches: Vec<i64> = pitches.iter().map(|p| whole(*p)).collect();
    (!pitches.is_empty()).then(|| (step.channel, whole(*on), whole(step.end), vel.to_bits(), pitches))
}

/// One line of the list.
struct Track {
    name: String,
    channel: u16,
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
    /// The song as the file has it.
    hand: Hand,
    song: Song,
    booth: Arc<Booth>,
    /// To the song that plays, unless `--osc` plays on its engine too.
    line: Option<Line>,
    tracks: Vec<Track>,
    shown: usize,
    score: Score,
    /// How far the list is scrolled, in points.
    scrolled: f32,
    /// The beat at the left edge and the beats in view.
    from: f64,
    beats: f64,
    /// The rows that can be seen, the lowest and the highest, and the one on
    /// the bottom edge.
    rows: (i32, i32),
    floor: f64,
    /// The note last clicked or pulled: its step, and which of its notes.
    held: Option<(usize, usize)>,
    drag: Option<Drag>,
    /// What stands in the place of the line until the next click.
    said: String,
    /// The file has a text that can't be read. It is not written over.
    broken: Option<String>,
    /// What takes an edit back, and what makes it again.
    undo: Vec<Vec<Splice>>,
    redo: Vec<Vec<Splice>>,
    /// What somebody else has just written.
    glow: HashMap<Sign, Instant>,
    /// The file when it was last looked at.
    seen: Option<(SystemTime, u64)>,
    looked: Instant,
    /// The thread has a text that it hasn't answered for.
    told: bool,
    /// What Space has made of the song, and what it has asked for since.
    course: Course,
    coming: Option<Course>,
    /// Somebody has looked at this page: from then on the song that plays goes on
    /// with whatever is written in the file.
    opened: bool,
    /// Where the song was in the frame before this one.
    played: Option<f64>,
}

impl Page {
    /// The page for the song at `path`, if it has a track with notes.
    pub fn open(path: &str, booth: Arc<Booth>, line: Option<Line>) -> Result<Option<Page>, String> {
        let path = PathBuf::from(path);
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Ok(None); // a MIDI file has no text
        }
        let seen = stamp(&path.to_string_lossy());
        let hand = Hand::read(&desk::read(&path)?)?;
        let song = read_with_places(&hand.text)?.0;
        let tracks = tracks(&hand, &song);
        if tracks.is_empty() {
            return Ok(None);
        }
        let mut page = Page {
            path,
            hand,
            song,
            booth,
            line,
            tracks,
            shown: 0,
            score: Score::default(),
            scrolled: 0.0,
            from: 0.0,
            beats: OPEN_BEATS,
            rows: (0, 0),
            floor: 0.0,
            held: None,
            drag: None,
            said: String::new(),
            broken: None,
            undo: Vec::new(),
            redo: Vec::new(),
            glow: HashMap::new(),
            seen,
            looked: Instant::now(),
            told: false,
            course: Course::Own,
            coming: None,
            opened: false,
            played: None,
        };
        page.turn_to(0);
        Ok(Some(page))
    }

    /// The sound comes from another device now.
    pub fn move_to(&mut self, booth: Arc<Booth>) {
        self.booth = booth;
    }

    /// The key that the hand holds down, to be heard: its channel, and how hard.
    /// (A note that is pulled in time would sound on and on.)
    pub fn finger(&self) -> Option<(u16, u8, f32)> {
        let drag = self.drag.as_ref().filter(|d| !matches!(d.pull, Some(Pull::Later | Pull::Longer)))?;
        let key = drag.now.key.round().clamp(0.0, 127.0) as u8;
        Some((self.tracks[self.shown].channel, key, drag.now.vel))
    }

    /// The notes for a map one wide and one high: both ends of each.
    pub fn map(&self) -> impl Iterator<Item = [Pos2; 2]> + '_ {
        let (low, high) = self.score.rows();
        let (wide, tall) = (self.score.end().max(1.0), (high - low).max(1) as f64);
        self.score.bodies.iter().map(move |b| {
            let y = 1.0 - (self.score.row(b.key) - low as f64) / tall;
            [b.beat, b.end].map(|at| pos2((at / wide) as f32, y as f32))
        })
    }

    fn turn_to(&mut self, track: usize) {
        self.shown = track;
        self.score = Score::of(&self.hand, self.tracks[track].channel);
        let first = self.score.bodies.iter().map(|b| b.beat).fold(f64::INFINITY, f64::min);
        let first = if first.is_finite() { first } else { 0.0 };
        self.from = self.song.clock.bars.line_before(first);
        self.beats = OPEN_BEATS;
        self.rows = self.score.rows();
        self.floor = f64::MAX; // (`view` puts the middle in the middle)
        (self.held, self.drag) = (None, None);
        self.said.clear();
    }

    /// The text is another one now. The page stays where it is.
    fn has(&mut self, hand: Hand) {
        if let Ok((song, _)) = read_with_places(&hand.text) {
            self.song = song;
        }
        self.hand = hand;
        let name = self.tracks[self.shown].name.clone();
        let tracks = tracks(&self.hand, &self.song);
        if !tracks.is_empty() {
            self.tracks = tracks;
        }
        match self.tracks.iter().position(|t| t.name == name) {
            Some(i) => {
                self.shown = i;
                self.score = Score::of(&self.hand, self.tracks[i].channel);
                // the rows only grow, so that nothing moves under the hand
                let rows = self.score.rows();
                self.rows = if self.score.drums.is_some() {
                    rows
                } else {
                    (self.rows.0.min(rows.0), self.rows.1.max(rows.1))
                };
            }
            None => self.turn_to(0),
        }
    }

    // ---- the file, and the song that plays

    /// Somebody else may have written in the file.
    pub fn keep_up(&mut self) {
        if self.drag.is_some() || self.looked.elapsed() < LOOK_EVERY {
            return;
        }
        self.looked = Instant::now();
        self.glow.retain(|_, since| since.elapsed() < GLOW);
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
        let new = match Hand::read(&text) {
            Ok(new) => new,
            Err(e) => {
                self.broken = Some(format!("The file can't be read right now. {e}"));
                return false;
            }
        };
        let gap = Gap::between(&self.hand.text, &text);
        gap.carry(&mut self.undo);
        gap.carry(&mut self.redo);
        let before: HashSet<Sign> = self.hand.steps.iter().filter_map(sign).collect();
        let fresh = new.steps.iter().filter_map(sign).filter(|s| !before.contains(s));
        self.glow.extend(fresh.map(|s| (s, Instant::now())));
        self.held = self.held.and_then(|(i, note)| Some((same(&self.hand.steps[i], &new)?, note)));
        self.broken = None;
        self.has(new);
        if self.opened {
            self.say();
        }
        true
    }

    /// The song that plays goes on with the text as it is.
    fn say(&mut self) {
        let Some(line) = &self.line else {
            self.said = "It is in the file. With --osc the song that plays stays as it was.".to_string();
            return;
        };
        let from = match self.coming.unwrap_or(self.course) {
            // (Space plays the text as it is then)
            Course::Silent => return,
            Course::From { secs, .. } if self.coming.is_some() => Some((secs - BEFORE_BAR_S).max(0.0)),
            _ => None,
        };
        line.say(self.hand.text.clone(), from);
        self.told = true;
    }

    /// Space: the song from the bar before the note in hand, or before the first
    /// one in view. Once more, and it stops.
    fn space(&mut self, ui: &egui::Ui) {
        if self.drag.is_some() || !space_struck(ui) {
            return;
        }
        let Some(line) = &self.line else {
            self.said = "Space can't play the song together with --osc.".to_string();
            return;
        };
        self.booth.stop();
        self.said.clear();
        self.told = true;
        let heard = self.coming.is_some() || self.booth.song().is_some();
        if heard && matches!(self.coming.unwrap_or(self.course), Course::From { .. }) {
            line.play(self.song.copy_to_play(), None);
            self.coming = Some(Course::Silent);
            return;
        }
        let held = self.held.map(|(step, _)| self.hand.steps[step].beat);
        let in_view = || self.score.bodies.iter().map(|b| b.beat).filter(|b| *b >= self.from).min_by(f64::total_cmp);
        let clock = &self.song.clock;
        let beat = clock.bars.bar_before(held.or_else(in_view).unwrap_or(self.from));
        let secs = clock.time_of.as_ref().map_or(beat, |time_of| time_of(beat));
        line.say(self.hand.text.clone(), Some((secs - BEFORE_BAR_S).max(0.0)));
        self.coming = Some(Course::From { beat, secs, ends: end_seconds(&self.song) });
    }

    /// Put `moved` into the file, unless somebody else was there first: then it
    /// is made again in what they wrote.
    fn write(&mut self, step: usize, moved: Moved) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        let (step, moved) = if theirs == self.hand.text {
            (step, moved)
        } else {
            let mine = self.hand.steps[step].clone();
            if !self.go_on(theirs) {
                return Err(self.broken.clone().unwrap_or_default());
            }
            let step = same(&mine, &self.hand).ok_or("Somebody else has just changed this note. This is how it is now.")?;
            (step, self.hand.edit(step, moved.edit).map_err(|refused| refused.to_string())?)
        };
        desk::write(&self.path, &moved.hand.text)?;
        self.seen = stamp(&self.path.to_string_lossy());
        self.undo.push(back(&moved.splices));
        self.redo.clear();
        let place = self.hand.copies(step).iter().position(|&k| k == step).unwrap_or(0);
        let note = self.held.map_or(0, |held| held.1);
        self.held = moved.steps.get(place).map(|&step| (step, note));
        // (what else has changed with it stands in place of the line, until the
        // next click)
        let also: Vec<String> = moved.also.iter().map(ToString::to_string).collect();
        self.said = also.join(". ");
        self.has(moved.hand);
        self.say();
        Ok(())
    }

    /// Take the last edit back, or make it again.
    fn turn_back(&mut self, again: bool) -> Result<(), String> {
        let theirs = desk::read(&self.path)?;
        if !self.go_on(theirs) {
            return Err(self.broken.clone().unwrap_or_default());
        }
        let from = if again { &mut self.redo } else { &mut self.undo };
        let Some(splices) = from.pop() else { return Ok(()) };
        let text = put(&self.hand.text, &splices).ok_or("That place has changed since, so it stays as it is.")?;
        let hand = Hand::read(&text)?;
        desk::write(&self.path, &text)?;
        self.seen = stamp(&self.path.to_string_lossy());
        (if again { &mut self.undo } else { &mut self.redo }).push(back(&splices));
        self.held = None;
        self.has(hand);
        self.say();
        Ok(())
    }

    // ---- the page

    /// The list of the tracks. Returns the place that is left beside it.
    pub fn choose(&mut self, ui: &mut egui::Ui, page: Rect) -> Rect {
        let list = Rect::from_min_size(page.min, vec2(LIST_W, page.height()));
        let all = ui.interact(list, ui.id().with("tracks"), Sense::hover());
        let most = (LIST_ROW * self.tracks.len() as f32 - list.height()).max(0.0);
        if all.contains_pointer() {
            self.scrolled -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scrolled = self.scrolled.clamp(0.0, most);
        let painter = ui.painter_at(list);
        let mut chosen = None;
        for (i, track) in self.tracks.iter().enumerate() {
            let corner = list.min + vec2(0.0, i as f32 * LIST_ROW - self.scrolled);
            let line = Rect::from_min_size(corner, vec2(LIST_W, LIST_ROW - 2.0));
            let Some(seen) = Some(line.intersect(list)).filter(|r| r.is_positive()) else { continue };
            let response = ui.interact(seen, ui.id().with(("track", i)), Sense::click());
            let open = i == self.shown;
            if open {
                painter.rect_filled(line, CornerRadius::same(6), Color32::from_black_alpha(90));
                let mark = Rect::from_min_size(line.min + vec2(0.0, 4.0), vec2(3.0, line.height() - 8.0));
                painter.rect_filled(mark, CornerRadius::same(1), TOUCH);
            }
            let color = match (open, response.hovered()) {
                (true, _) => TOUCH_TXT,
                (_, true) => TXT,
                _ => TXT_MID,
            };
            let at = pos2(line.left() + 12.0, line.center().y);
            let name = painter.with_clip_rect(Rect::from_min_max(line.min, line.max - vec2(18.0, 0.0)).intersect(list));
            name.text(at, Align2::LEFT_CENTER, &track.name, FontId::proportional(15.0), color);
            if self.glow.keys().any(|sign| sign.0 == track.channel) {
                painter.circle_filled(pos2(line.right() - 9.0, line.center().y), 3.5, THEIRS);
            }
            if response.clicked() && !open {
                chosen = Some(i);
            }
        }
        if let Some(i) = chosen {
            self.turn_to(i);
        }
        Rect::from_min_max(pos2(list.right() + GAP, page.top()), page.max)
    }

    /// Beside the list: the well, the field of the notes in it, and the strip for
    /// the line under it.
    fn places(&self, page: Rect) -> (Rect, Rect, Rect) {
        let strip = Rect::from_min_max(pos2(page.left(), page.bottom() - STRIP_H), page.max);
        let well = Rect::from_min_max(page.min, pos2(page.right(), strip.top() - GAP));
        let left = NAMES_W + if self.score.drums.is_some() { 0.0 } else { KEYS_W };
        let field = Rect::from_min_max(well.min + vec2(left, BARS_H), well.max - vec2(10.0, 8.0));
        (well, field, strip)
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.opened = true;
        let page = ui.available_rect_before_wrap();
        ui.allocate_rect(page, Sense::hover());
        let page = self.choose(ui, page);
        let (well, field, strip) = self.places(page);
        panel::well(ui.painter(), well);
        panel::well(ui.painter(), strip);

        let response = ui.interact(field, ui.id().with("notes"), Sense::click_and_drag());
        self.hear();
        self.space(ui);
        self.keys(ui);
        self.look_around(ui, &response);
        self.pull(ui, &response);
        let view = self.view(field);
        self.draw(ui, &view, response.hover_pos());
        self.draw_line(ui, strip);

        let played = self.booth.song();
        let moves = played != self.played;
        self.played = played;
        if moves || self.told || self.drag.is_some() {
            // (egui's own clock wakes the window once a second at the latest)
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if !self.glow.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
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
            (Err(e), Some(_)) => self.said = format!("Space: {e}."),
            (Err(e), None) if self.booth.song().is_some() => self.said = format!("The song plays on as it was: {e}."),
            // (a song that is over gets its new text when Space plays it)
            _ => {}
        }
    }

    /// What the field shows now. Keeps it inside the song.
    fn view(&mut self, field: Rect) -> View {
        let count = (self.rows.1 - self.rows.0 + 1) as f32;
        let row = (field.height() / count).clamp(MIN_ROW, MAX_ROW);
        let seen = (field.height() / row) as f64;
        let (low, high) = (self.rows.0 as f64, self.rows.1 as f64 + 1.0);
        // (fewer rows than there is room for stand in the middle)
        self.floor = if high - low < seen || self.floor == f64::MAX {
            0.5 * (low + high - seen)
        } else {
            self.floor.clamp(low, high - seen)
        };
        let end = self.score.end().max(self.beats - 4.0) + 4.0;
        self.beats = self.beats.clamp(MIN_BEATS, end.max(MIN_BEATS));
        self.from = self.from.min(end - self.beats).max(0.0);
        View { field, from: self.from, zoom: field.width() as f64 / self.beats, floor: self.floor, row }
    }

    fn keys(&mut self, ui: &egui::Ui) {
        let (redo, undo) = ui.input_mut(|i| {
            // (Cmd-Z would take Shift-Cmd-Z too)
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            (redo, i.consume_key(Modifiers::COMMAND, Key::Z))
        });
        if self.drag.is_none() && (redo || undo) {
            self.said = self.turn_back(redo).err().unwrap_or_default();
        }
    }

    /// The wheel moves the page in time, and up and down where there is more;
    /// pinching, or the wheel with Cmd, zooms where the pointer is.
    fn look_around(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let Some(at) = response.hover_pos() else { return };
        let view = self.view(response.rect);
        let (scroll, zoom): (Vec2, f32) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        let mut along = scroll.x;
        if (self.rows.1 - self.rows.0 + 1) as f32 * view.row > view.field.height() + 1.0 {
            self.floor = view.floor + (scroll.y / view.row) as f64;
        } else {
            along += scroll.y;
        }
        self.from = view.from - along as f64 / view.zoom;
        if zoom != 1.0 {
            let under = view.beat(at.x);
            self.beats = (self.beats / zoom as f64).max(MIN_BEATS);
            let part = (at.x - view.field.left()) / view.field.width();
            self.from = under - part as f64 * self.beats;
        }
    }

    /// The note under the pointer: of two that touch, the nearer one.
    fn under(&self, view: &View, at: Pos2) -> Option<&Body> {
        let off = |b: &Body| {
            let r = view.body(&self.score, b);
            let row = (view.y(self.score.row(b.key)) - at.y).abs();
            let beside = (r.left() - at.x).max(at.x - r.right()).max(0.0);
            (row <= 0.5 * view.row + 1.0 && beside <= 3.0).then_some(beside + 0.01 * row)
        };
        let near = self.score.bodies.iter().filter_map(|b| Some((off(b)?, b)));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, b)| b)
    }

    /// Is this near enough to the note's end to take it there?
    fn by_the_end(&self, view: &View, b: &Body, x: f32) -> bool {
        let r = view.body(&self.score, b);
        self.score.drums.is_none() && r.width() >= 2.5 * END && x > r.right() - END
    }

    fn pull(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let view = self.view(response.rect);
        let (keys, press, down) = ui.input(|i| (i.modifiers, i.pointer.press_origin(), i.pointer.primary_pressed()));
        // (without the window's focus nobody may say when the button is up)
        let ends = ui.input(|i| i.key_pressed(Key::Escape) || !i.focused);
        // The note is in the hand as soon as the button is down: it is heard then
        if down && response.contains_pointer() {
            self.said.clear();
            let taken = press.and_then(|at| Some((at, self.under(&view, at)?.clone())));
            self.held = taken.as_ref().map(|(_, b)| (b.step, b.note));
            self.drag = taken.map(|(from, body)| {
                let end = self.by_the_end(&view, &body, from.x).then_some(Pull::Longer);
                let pull = if keys.command { Some(Pull::Level) } else { end };
                Drag { now: body.clone(), body, from, pull, edit: None, moved: None }
            });
        }
        if let Some(at) = ui.input(|i| i.pointer.latest_pos()) {
            if let Some(drag) = self.drag.take() {
                self.drag = Some(self.pulled(&view, drag, at, keys.shift));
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

    /// `drag` with the hand at `at`.
    fn pulled(&mut self, view: &View, mut drag: Drag, at: Pos2, fine: bool) -> Drag {
        let way = at - drag.from;
        if drag.edit.is_none() && way.length() < STILL {
            return drag;
        }
        let pull = *drag.pull.get_or_insert(if way.y.abs() > way.x.abs() { Pull::Pitch } else { Pull::Later });
        let grid = if fine { FINE_GRID } else { GRID };
        let beats = (way.x as f64 / view.zoom / grid).round() * grid;
        let edit = match pull {
            Pull::Pitch => {
                let by = (-way.y / view.row).round() as i32;
                (by != 0).then_some(Edit::Pitch { note: drag.body.note, by })
            }
            Pull::Later => (beats != 0.0).then_some(Edit::Later(beats)),
            Pull::Longer => (beats != 0.0).then_some(Edit::Longer(beats)),
            Pull::Level => {
                let to = drag.body.vel - way.y / LEVEL_TRAVEL;
                let to = (to.clamp(0.01, 1.0) * 100.0).round() / 100.0;
                (to != drag.body.vel).then_some(Edit::Velocity(to))
            }
        };
        if edit == drag.edit {
            return drag;
        }
        drag.edit = edit;
        self.said.clear();
        let Some(edit) = edit else {
            (drag.moved, drag.now) = (None, drag.body.clone());
            return drag;
        };
        // (refused, it stays where it could last go, and that is where it lands)
        match self.hand.edit(drag.body.step, edit) {
            Ok(moved) => {
                let score = Score::of(&moved.hand, self.tracks[self.shown].channel);
                let place = self.hand.copies(drag.body.step).iter().position(|&k| k == drag.body.step);
                let step = place.and_then(|place| moved.steps.get(place));
                let is_it = |b: &&Body| Some(&b.step) == step && b.note == drag.body.note;
                if let Some(now) = score.bodies.iter().find(is_it) {
                    drag.now = now.clone();
                }
                drag.moved = Some((moved, score));
            }
            Err(refused) => self.said = refused.to_string(),
        }
        drag
    }

    fn let_go(&mut self, drag: Drag) {
        let Some((moved, _)) = drag.moved else { return };
        if moved.splices.is_empty() {
            return;
        }
        // (what was refused last is no news any more: this is where it lands)
        self.said.clear();
        if let Err(e) = self.write(drag.body.step, moved) {
            self.said = e;
        }
    }

    // ---- the drawing

    fn draw(&self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let moved = self.drag.as_ref().and_then(|drag| drag.moved.as_ref());
        let score = moved.map_or(&self.score, |(_, score)| score);
        self.draw_paper(ui, view, score);
        let painter = ui.painter_at(view.field);
        let now = self.booth.song().map(|secs| beat_at(&self.song.clock, secs));

        // Written once: a frame round it, and how often it plays
        for block in &score.blocks {
            let top = view.field.top() + 1.0;
            let frame = Rect::from_min_max(pos2(view.x(block.from), top), pos2(view.x(block.to), view.field.bottom() - 1.0));
            if frame.width() > 4.0 && frame.intersects(view.field) {
                painter.rect_filled(frame, CornerRadius::same(4), TOUCH.gamma_multiply(0.05));
                let edge = Stroke::new(1.0_f32, TOUCH.gamma_multiply(0.35));
                painter.rect_stroke(frame, CornerRadius::same(4), edge, StrokeKind::Inside);
            }
        }

        // Where the pulled ones were
        if moved.is_some() {
            let hollow = Stroke::new(1.0_f32, TOUCH.gamma_multiply(0.55));
            let step = self.drag.as_ref().map_or(0, |drag| drag.body.step);
            let place = self.hand.steps[step].place;
            for b in self.score.bodies.iter().filter(|b| self.hand.steps[b.step].place == place) {
                let r = view.body(&self.score, b);
                painter.rect_stroke(r, CornerRadius::same(3), hollow, StrokeKind::Inside);
            }
        }

        let hand = moved.map_or(&self.hand, |(moved, _)| &moved.hand);
        let held = match &self.drag {
            Some(drag) => Some((drag.now.step, drag.now.note)),
            None => self.held,
        };
        let place = held.map(|(step, _)| hand.steps[step].place);
        for b in &score.bodies {
            let r = view.body(score, b);
            if r.right() < view.field.left() || r.left() > view.field.right() {
                continue;
            }
            let step = &hand.steps[b.step];
            let sounds = now.is_some_and(|now| b.beat <= now && now < b.end);
            let fresh = if self.glow.is_empty() { None } else { sign(step).and_then(|s| self.glow.get(&s)) };
            let fresh = fresh.map(|since| 1.0 - since.elapsed().as_secs_f32() / GLOW.as_secs_f32());
            let own = if b.copy { COPY } else { NOTE };
            let color = match fresh.filter(|left| *left > 0.0) {
                _ if held == Some((b.step, b.note)) => TOUCH_HI,
                Some(left) => own.lerp_to_gamma(THEIRS, left.sqrt()),
                None if sounds => PHOSPHOR,
                None if place == Some(step.place) => own.lerp_to_gamma(TOUCH_HI, 0.35),
                None => own,
            };
            if held == Some((b.step, b.note)) || sounds {
                painter.rect_filled(r.expand(3.0), CornerRadius::same(5), color.gamma_multiply(0.18));
            }
            painter.rect_filled(r, CornerRadius::same(3), color);
        }
        let in_hand = |b: &&Body| held == Some((b.step, b.note));
        if let Some(b) = score.bodies.iter().find(in_hand) {
            draw_name(&painter, view, view.body(score, b), &YOU);
        }

        if let Some(now) = now {
            let x = view.x(now);
            let ends = [pos2(x, view.field.top()), pos2(x, view.field.bottom())];
            painter.line_segment(ends, Stroke::new(5.0_f32, PHOSPHOR.gamma_multiply(0.12)));
            painter.line_segment(ends, Stroke::new(1.5_f32, PHOSPHOR));
        }
        if self.score.bodies.is_empty() {
            let text = "The notes of this instrument can't be shown here yet.";
            let font = FontId::proportional(14.0);
            painter.text(view.field.center(), Align2::CENTER_CENTER, text, font, WELL_TXT);
        }
        self.point(ui, view, pointer);
    }

    /// The pointer says what the hand would take.
    fn point(&self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let pull = match &self.drag {
            Some(drag) => drag.pull,
            None => {
                let Some(at) = pointer else { return };
                let Some(b) = self.under(view, at) else { return };
                self.by_the_end(view, b, at.x).then_some(Pull::Longer)
            }
        };
        ui.ctx().set_cursor_icon(match pull {
            Some(Pull::Pitch | Pull::Level) => CursorIcon::ResizeVertical,
            Some(Pull::Later | Pull::Longer) => CursorIcon::ResizeHorizontal,
            None => CursorIcon::Grab,
        });
    }

    /// The rows with their keys and names, the bars and the sections.
    fn draw_paper(&self, ui: &egui::Ui, view: &View, score: &Score) {
        let field = view.field;
        let (inside, around) = (ui.painter_at(field), ui.painter());
        let font = || FontId::proportional(TYPE);
        let used: HashSet<i32> = score.bodies.iter().map(|b| score.row(b.key).round() as i32).collect();
        for row in self.rows.0..=self.rows.1 {
            let y = view.y(row as f64);
            let (top, bottom) = (y - 0.5 * view.row, y + 0.5 * view.row);
            if bottom < field.top() + 1.0 || top > field.bottom() - 1.0 {
                continue;
            }
            let band = Rect::from_min_max(pos2(field.left(), top + 0.5), pos2(field.right(), bottom - 0.5));
            let black = score.drums.is_none() && is_black(row);
            if used.contains(&row) || !black {
                let fill = if used.contains(&row) { ROW_IN_USE } else { ROW };
                inside.rect_filled(band, CornerRadius::ZERO, fill);
            }
            let name = match &score.drums {
                Some(drums) => {
                    drums.get(row as usize).map(|&key| drum_name(key).map_or(key.to_string(), str::to_string))
                }
                None => {
                    let x = field.left() - KEYS_W;
                    let long = if black { 0.62 * (KEYS_W - 4.0) } else { KEYS_W - 4.0 };
                    let key = Rect::from_min_max(pos2(x, top + 0.5), pos2(x + long, bottom - 0.5)).intersect(
                        Rect::from_x_y_ranges(x..=field.left(), field.y_range()),
                    );
                    let ink = if black { EBONY } else { IVORY.gamma_multiply(0.75) };
                    around.rect_filled(key, CornerRadius::same(1), ink);
                    let named = used.contains(&row) || row.rem_euclid(12) == 0;
                    named.then(|| notes::name_of(100.0 * row as f64))
                }
            };
            let keys = if score.drums.is_some() { 0.0 } else { KEYS_W };
            if let Some(name) = name.filter(|_| y > field.top() + 5.0 && y < field.bottom() - 5.0) {
                let at = pos2(field.left() - keys - 6.0, y);
                let color = if used.contains(&row) { WELL_TXT } else { WELL_TXT.gamma_multiply(0.55) };
                around.text(at, Align2::RIGHT_CENTER, name, font(), color);
            }
        }

        // Beats, where they are far enough apart, then bars and their names
        let line = |beat: f64, color: Color32| {
            let x = view.x(beat);
            inside.line_segment([pos2(x, field.top()), pos2(x, field.bottom())], Stroke::new(1.0_f32, color));
        };
        let to = view.from + self.beats;
        if view.zoom >= 14.0 {
            let mut beat = view.from.ceil();
            while beat <= to {
                line(beat, WELL_LINE);
                beat += 1.0;
            }
        }
        let clock = &self.song.clock;
        let above = around.with_clip_rect(Rect::from_min_max(field.left_top() - vec2(0.0, BARS_H), field.right_top()));
        let y = field.top() - 0.5 * BARS_H;
        // A word over the field, if there is room for the whole of it
        let mut taken: Vec<Rect> = Vec::new();
        let mut write = |x: f32, align: Align2, text: String, size: f32, color: Color32| {
            let text = above.layout_no_wrap(text, FontId::proportional(size), color);
            let at = align.anchor_size(pos2(x, y), text.size());
            let fits = at.left() >= field.left() && at.right() <= field.right();
            if !fits || taken.iter().any(|t| t.intersects(at.expand2(vec2(3.0, 0.0)))) {
                return None;
            }
            above.galley(at.min, text, color);
            taken.push(at);
            Some(at.right())
        };
        let mut free = f32::NEG_INFINITY;
        let mut at = view.from;
        loop {
            let (bar, beat) = clock.bars.line_after(at);
            if beat > to {
                break;
            }
            let x = view.x(beat);
            line(beat, WELL_TXT.gamma_multiply(0.22));
            let starts = clock.sections.iter().filter(|(_, span)| (span.0 - beat).abs() < 0.02);
            let section = starts.map(|(name, _)| name).min();
            if section.is_some() || x > free {
                let mut left = x + 4.0;
                if let Some(name) = section {
                    let end = write(left, Align2::LEFT_CENTER, name.clone(), TYPE + 1.5, TOUCH_TXT);
                    left = end.map_or(left, |end| end + 7.0);
                }
                if let Some(end) = write(left, Align2::LEFT_CENTER, format!("bar {bar}"), TYPE, WELL_TXT) {
                    free = end + 26.0;
                }
            }
            at = beat + 0.05;
        }
        for block in &score.blocks {
            let x = view.x(block.last) - 4.0;
            write(x, Align2::RIGHT_CENTER, format!("x{}", block.times), TYPE, TXT_MID);
        }
    }

    /// The line of the text that belongs to what the hand holds, or why it
    /// can't be moved. On the right, what is being done.
    fn draw_line(&self, ui: &egui::Ui, strip: Rect) {
        let moved = self.drag.as_ref().and_then(|drag| drag.moved.as_ref());
        let hand = moved.map_or(&self.hand, |(moved, _)| &moved.hand);
        let held = match &self.drag {
            Some(drag) => Some(drag.now.step),
            None => self.held.map(|held| held.0),
        };
        let inner = strip.shrink2(vec2(14.0, 2.0));
        let painter = ui.painter_at(inner);
        let write = |x: f32, text: &str, color: Color32| {
            let font = FontId::proportional(LINE_TYPE);
            painter.text(pos2(x, inner.center().y), Align2::LEFT_CENTER, text, font, color).right()
        };
        if let Some(said) = Some(&self.said).filter(|s| !s.is_empty()).or(self.broken.as_ref()) {
            write(inner.left(), said, THEIRS);
            return;
        }
        let tale = match (self.coming, self.course) {
            _ if moved.is_some() => self.tale(hand, held.unwrap_or(0)),
            (Some(Course::From { beat, .. }), _) => format!("Going to beat {beat}"),
            (None, Course::From { beat, .. }) => format!("Plays from beat {beat}. Space stops it"),
            _ => held.map_or_else(|| "Space plays".to_string(), |step| self.tale(hand, step)),
        };
        let font = FontId::proportional(TYPE);
        let tale = painter.layout_no_wrap(tale, font, WELL_TXT);
        let right = inner.right() - tale.size().x;
        painter.galley(pos2(right, inner.center().y - 0.5 * tale.size().y), tale, WELL_TXT);
        let Some(step) = held else {
            write(inner.left(), HINT, WELL_TXT);
            return;
        };

        let left = write(inner.left(), &hand.line(step).to_string(), WELL_TXT) + 14.0;
        let (before, token, after) = around_token(&hand.text, hand.steps[step].place);
        let ink = |color: Color32, background: Color32| TextFormat {
            font_id: FontId::proportional(LINE_TYPE),
            color,
            background,
            ..Default::default()
        };
        let mut job = LayoutJob::default();
        job.append(before, 0.0, ink(TXT_MID, Color32::TRANSPARENT));
        let from = painter.layout_job(job.clone()).size().x;
        job.append(token, 0.0, ink(TOUCH_INK, TOUCH));
        job.append(after, 0.0, ink(TXT_MID, Color32::TRANSPARENT));
        let line = painter.layout_job(job);
        // A long line is moved until the note is in sight
        let room = Rect::from_min_max(pos2(left, inner.top()), pos2(right - 16.0, inner.bottom()));
        let hidden = (line.size().x - room.width()).max(0.0);
        let shift = (from - 0.4 * room.width()).clamp(0.0, hidden);
        let at = pos2(room.left() - shift, inner.center().y - 0.5 * line.size().y);
        painter.with_clip_rect(room).galley(at, line, TXT_MID);
        let fade = |x: f32| draw_edge(&painter, room, x);
        if shift > 0.0 {
            fade(room.left());
        }
        if shift < hidden {
            fade(room.right());
        }
    }

    /// What the hand holds, or what it is doing with it, in a few words.
    fn tale(&self, hand: &Hand, step: usize) -> String {
        let copies = self.hand.copies(self.drag.as_ref().map_or(step, |drag| drag.body.step)).len();
        let step = &hand.steps[step];
        let name = |b: &Body| notes::name_of(100.0 * b.key); // (a drum has no pitch to pull)
        let beats = |x: f64| {
            let text = format!("{x:.3}");
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        let own = match &self.drag {
            Some(drag) if drag.moved.is_some() => match drag.pull {
                Some(Pull::Pitch) => format!("{}, was {}", name(&drag.now), name(&drag.body)),
                Some(Pull::Later) => format!("beat {}, was {}", beats(drag.now.beat), beats(drag.body.beat)),
                Some(Pull::Longer) => {
                    let long = |b: &Body| beats(b.end - b.beat);
                    format!("{} beats long, was {}", long(&drag.now), long(&drag.body))
                }
                _ => format!("struck at {:.2}, was {:.2}", drag.now.vel, drag.body.vel),
            },
            _ => format!("beat {}, {} long", beats(step.beat), beats(step.end - step.beat)),
        };
        match copies {
            1 => own,
            2 => format!("{own}. Both move together"),
            n => format!("{own}. All {n} move together"),
        }
    }
}

/// The name of whoever holds a note, on a tag over it, or under it at the top.
fn draw_name(painter: &Painter, view: &View, r: Rect, who: &Who) {
    let text = painter.layout_no_wrap(who.name.to_string(), FontId::proportional(TYPE - 1.0), TOUCH_INK);
    let size = text.size() + vec2(10.0, 2.0);
    let above = r.top() - size.y - 4.0;
    let y = if above >= view.field.top() { above } else { r.bottom() + 4.0 };
    let tag = Rect::from_min_size(pos2(r.left(), y), size);
    painter.rect_filled(tag, CornerRadius::same(4), who.color);
    painter.galley(tag.min + vec2(5.0, 1.0), text, TOUCH_INK);
}

/// A shadow where a line goes on beyond the edge.
fn draw_edge(painter: &Painter, room: Rect, x: f32) {
    let width = 14.0;
    let edge = Rect::from_x_y_ranges(x - 0.5 * width..=x + 0.5 * width, room.y_range());
    painter.rect_filled(edge, CornerRadius::ZERO, INSET.gamma_multiply(0.7));
}

/// The tracks that have notes, in the order of the song. (A recorded voice has
/// none in the text; its notes are the tuner's.)
fn tracks(hand: &Hand, song: &Song) -> Vec<Track> {
    let is_note = |s: &&Step| s.by != By::Lane && matches!(s.what, What::Notes { .. } | What::Other);
    let played: HashSet<u16> = hand.steps.iter().filter(is_note).map(|s| s.channel).collect();
    let track = |(name, channel): &(String, u16)| {
        played.contains(channel).then(|| Track { name: name.clone(), channel: *channel })
    };
    song.tracks.iter().filter_map(track).collect()
}

/// The step that plays the same in `hand`.
fn same(step: &Step, hand: &Hand) -> Option<usize> {
    let mine = sign(step)?;
    hand.steps.iter().position(|s| sign(s).as_ref() == Some(&mine))
}

fn is_black(key: i32) -> bool {
    matches!(key.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

fn drum_name(key: u8) -> Option<&'static str> {
    DRUMS.into_iter().find(|name| drums::note_from_name(name) == Some(key))
}

/// The line round `place`: what stands before it, itself, and what follows.
fn around_token(text: &str, place: Place) -> (&str, &str, &str) {
    let from = text[..place.from].rfind('\n').map_or(0, |i| i + 1);
    let to = text[place.to..].find(['\r', '\n']).map_or(text.len(), |i| place.to + i);
    (text[from..place.from].trim_start(), &text[place.from..place.to], &text[place.to..to])
}

#[cfg(test)]
pub(crate) mod tests;
