// src/tune/roll.rs
//
// The note editor: a page of the window for a song with a `vocal=` track.
// Every note is a body on the row of its semitone, as thick as it is loud,
// brass where a `tune` line names it. The bright line is the pitch that is
// heard, the faint one what was sung.
//
// Three things can be done to a note: drag it to another pitch (Shift: in
// cents), double-click to put it back, Alt-click to cut it. When the hand
// lets go, the song that plays gets the edited take (splice.rs). If it comes to
// the note in a moment, the edit is heard there, and otherwise the phrase is
// sung again and played alone. All of it is `tune` lines (desk.rs), and the
// song file is written by Cmd-S only.
//
// Space plays the whole song from the bar before that phrase, with every edit, and
// stops it again: a new engine begins there (`Line::play`, watch.rs).
//
// Seconds here are those of the tuned take, where a note may start earlier
// or later than it was sung (`Take::map` leads from one to the other).

use super::booth::{phrase, Booth, Part};
use super::desk::{self, Change, Desk, Saved};
use super::notes::{self, Note};
use super::resynth::TimeMap;
use super::splice::{Edit, Splicer};
use super::{plan, target_curve, time_map, Analysis, NoteSettings, Pick, PitchSet, Plan};
use super::{Request, Select, Vocal};
use crate::panel::{self, INSET, PHOSPHOR, TOUCH, TOUCH_DEEP, WELL_LINE, WELL_TXT, WELL_TXT_HOVER};
use crate::sampler::SampleData;
use crate::song::{end_seconds, Song};
use crate::watch::Line;
use eframe::egui::epaint::Mesh;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Modifiers, Painter,
    Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// A body's top and bottom, lit from above, and its upper rim.
type Look = ([Color32; 2], Stroke);
/// Dull as it was sung, a rim of brass where it has a `tune` line of its own;
/// both dark enough for the bright line to stand out.
const BODY: Look = {
    let top = Color32::from_rgb(0x5e, 0x61, 0x52);
    ([top, Color32::from_rgb(0x30, 0x36, 0x2e)], Stroke { width: 1.0, color: top })
};
const MOVED: Look =
    ([TOUCH_DEEP, Color32::from_rgb(0x4d, 0x3a, 0x1a)], Stroke { width: 1.5, color: TOUCH });
/// The line that was sung. What is heard is `PHOSPHOR`.
const SUNG: Color32 = WELL_TXT;
/// The rows of the white keys, and every row with a note in it.
const ROW: Color32 = Color32::from_rgb(0x14, 0x1d, 0x19);
const ROW_IN_USE: Color32 = Color32::from_rgb(0x1b, 0x26, 0x21);
/// The row that a note is held over.
const ROW_HELD: Color32 = Color32::from_rgb(0x26, 0x35, 0x2e);
/// The name of a row without a note.
const NAME: Color32 = Color32::from_rgb(0x6e, 0x6c, 0x5f);

/// Left of the field: note names. Under it: beats, then the strip.
const NAMES_W: f32 = 48.0;
const BEATS_H: f32 = 20.0;
const STRIP_H: f32 = 32.0;
/// The size of all type but the name under the hand.
const TYPE: f32 = 12.0;
/// The ends of a body are round over so many points.
const ROUND: f32 = 8.0;
/// A semitone is at least this high; what doesn't fit is scrolled to.
const MIN_ROW: f32 = 14.0;
/// A body grows with its row up to this height.
const MAX_BODY: f32 = 36.0;
/// So many semitones are in view at least.
const MIN_ROWS: f64 = 12.0;
/// The seconds in view when the page opens, and the fewest.
const OPEN_S: f64 = 8.0;
const MIN_S: f64 = 0.5;
/// A hand that holds a note still doesn't mean to move it.
const STILL: f32 = 3.0;
/// A note that the song comes to within this time is heard there after an
/// edit, seconds, if the edited take is ready before the note is over: in this
/// time at least, and in one and a half times what the last edit took.
const SOON_S: f64 = 3.0;
const READY_S: f64 = 0.5;
/// Space plays from this much before a bar, seconds: the song fades in there, and
/// what comes on the bar keeps its attack.
pub(crate) const BEFORE_BAR_S: f64 = 0.05;
/// The lowest and the highest pitch a note can be dragged to: C0 and C9.
const LOWEST: f64 = 1200.0;
const HIGHEST: f64 = 12000.0;

const HINT: &str = if cfg!(target_os = "macos") {
    "Drag a note, with Shift in cents. Double-click puts it back. Option-click cuts. Space plays the song."
} else {
    "Drag a note, with Shift in cents. Double-click puts it back. Alt-click cuts. Space plays the song."
};

/// `A3 -22c`.
fn spoken(cents: f64) -> String {
    let name = notes::name_of(cents);
    match name.rfind(&['+', '-'][..]).filter(|_| name.ends_with('c')) {
        Some(i) => format!("{} {}", &name[..i], &name[i..]),
        None => name,
    }
}

/// One vocal of the song, as the edited text has it.
struct Take {
    /// Its request is the one the song was read with; `desk::request` puts
    /// the edits in.
    vocal: Vocal,
    take: Arc<SampleData>,
    an: Analysis,
    req: Request,
    plans: Vec<Plan>,
    /// The pitch that is heard, cents per frame of the take.
    target: Vec<f64>,
    map: TimeMap,
    /// Which notes a `tune` line names.
    own: Vec<bool>,
    /// The level, smoothed, per frame, and the loudest of it, dB.
    level: Vec<f64>,
    loudest: f64,
    /// Its slot in the song that is playing, if that can take an edit, and the
    /// plans the slot got last.
    deck: Option<usize>,
    given: Vec<Plan>,
}

impl Take {
    /// (The page draws one voice: a `chords=` track is edited in the text.)
    fn new(mut vocal: Vocal) -> Option<Take> {
        if vocal.request.chords {
            return None;
        }
        let result = vocal.result.take()?;
        let an = result.analysis;
        let level: Vec<f64> = an.track.level_db.iter().map(|db| db.max(-100.0)).collect();
        let level = notes::moving_average(&level, 13);
        Some(Take {
            loudest: level.iter().copied().fold(-100.0, f64::max),
            level,
            take: result.take,
            req: vocal.request.clone(),
            plans: Vec::new(),
            target: Vec::new(),
            map: TimeMap::identity(),
            own: Vec::new(),
            an,
            deck: (!vocal.in_grains).then_some(vocal.slot),
            given: result.corrected.plans,
            vocal,
        })
    }

    /// The same recording at the same place in the song? Then an edit of the
    /// one can be played for the other.
    fn is(&self, other: &Take) -> bool {
        let (a, b) = (&self.vocal, &other.vocal);
        (&a.track, a.at_s, &a.beat_secs) == (&b.track, b.at_s, &b.beat_secs)
            && self.take.rate == other.take.rate
            && self.take.left == other.take.left
            && self.take.right == other.take.right
    }

    /// The song that plays is the one `takes` belong to.
    fn plays_among(&mut self, takes: &[Take]) {
        let same = takes.iter().find(|t| t.is(self));
        (self.deck, self.given) = same.map_or((None, Vec::new()), |t| (t.deck, t.given.clone()));
    }

    /// What the song that plays doesn't have yet.
    fn edit(&mut self) -> Option<Edit> {
        let slot = self.deck.filter(|_| self.plans != self.given)?;
        self.given = self.plans.clone();
        Some(Edit {
            slot,
            take: Arc::clone(&self.take),
            an: self.an.clone(),
            plans: self.plans.clone(),
            at_s: self.vocal.at_s,
        })
    }

    /// Do what the text says. True when a note is another one now.
    fn follow(&mut self, text: &str) -> Result<bool, String> {
        let req = desk::request(text, &self.vocal.track, &self.vocal.request)?;
        let cut = req.cuts != self.req.cuts;
        if cut {
            self.an.cut(&req.cuts);
        }
        let (plans, target) = self.planned(&req);
        let named = |(k, n): (usize, &Note)| {
            req.edits.iter().any(|(s, _)| matches!(s, Select::Some(_)) && s.has(k + 1, n))
        };
        self.own = self.an.notes.iter().enumerate().map(named).collect();
        self.map = time_map(&self.an.notes, &plans, 1.0);
        let changed = cut || plans != self.plans;
        (self.req, self.plans, self.target) = (req, plans, target);
        Ok(changed)
    }

    fn planned(&self, req: &Request) -> (Vec<Plan>, Vec<f64>) {
        let at = self.vocal.at_s;
        let (plans, _) = plan(&self.an, req, &|t| self.vocal.secs_per_beat(at + t));
        let target = target_curve(&self.an, &plans);
        (plans, target)
    }

    /// What there will be once note `k` is let go at this pitch.
    fn with(&self, k: usize, cents: f64) -> (Vec<Plan>, Vec<f64>) {
        let mut req = self.req.clone();
        let set = NoteSettings { pitch: Some(PitchSet::To(cents)), ..Default::default() };
        req.edits.push((Select::Some(vec![Pick::Numbers(k + 1, k + 1)]), set));
        self.planned(&req)
    }

    /// The rows its notes need, as cents from one row's edge to another's.
    fn span(&self) -> (f64, f64) {
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for p in &self.plans {
            low = low.min(p.from).min(p.to);
            high = high.max(p.from).max(p.to);
        }
        if low > high {
            (low, high) = (6000.0, 6000.0);
        }
        let low = 100.0 * (low / 100.0).floor() - 350.0;
        let high = 100.0 * (high / 100.0).ceil() + 350.0;
        let more = 100.0 * ((MIN_ROWS - (high - low) / 100.0) / 2.0).ceil().max(0.0);
        (low - more, high + more)
    }

    /// Where the page can be scrolled to, seconds.
    fn ends(&self) -> (f64, f64) {
        let secs = self.take.frames() as f64 / self.take.rate.max(1) as f64;
        let first = self.plans.first().map_or(0.0, |p| p.out_start);
        let last = self.plans.last().map_or(0.0, |p| p.out_end);
        (first.min(0.0) - 0.3, last.max(self.map.to_out(secs)) + 0.3)
    }

    /// The note under the pointer: of two that touch, the nearer row.
    fn note_at(&self, view: &View, at: Pos2) -> Option<usize> {
        let reach = (0.6 * view.row).max(9.0);
        let off = |k: usize| (view.y(self.plans[k].to) - at.y).abs();
        let under = |&k: &usize| {
            let (from, to) = view.across(&self.plans[k]);
            let more = (4.0 - 0.5 * (to - from)).max(0.0); // a short one is hard to hit
            off(k) <= reach && from - more <= at.x && at.x <= to + more
        };
        (0..self.plans.len()).filter(under).min_by(|&i, &j| off(i).total_cmp(&off(j)))
    }

    /// Was the border before note `k` cut by hand?
    fn cut_by_hand(&self, k: usize) -> bool {
        let border = self.an.notes[k].start;
        self.req.cuts.cut.iter().any(|t| (t - border).abs() <= 0.6 * self.an.track.hop)
    }

    /// The cut under the pointer, as the note it starts.
    fn cut_at(&self, view: &View, at: Pos2) -> Option<usize> {
        (1..self.plans.len()).find(|&k| {
            let (x, top, bottom) = view.border(&self.plans, k);
            (x - at.x).abs() <= 4.0 && (top..=bottom).contains(&at.y) && self.cut_by_hand(k)
        })
    }
}

/// How the field shows seconds and cents.
#[derive(Clone, Copy)]
struct View {
    field: Rect,
    /// The second at the left edge, and points per second.
    from: f64,
    zoom: f64,
    /// The cents at the top edge, and points per semitone.
    top: f64,
    row: f32,
}

impl View {
    fn x(&self, secs: f64) -> f32 {
        self.field.left() + ((secs - self.from) * self.zoom) as f32
    }
    fn secs(&self, x: f32) -> f64 {
        self.from + (x - self.field.left()) as f64 / self.zoom
    }
    fn y(&self, cents: f64) -> f32 {
        self.field.top() + ((self.top - cents) / 100.0) as f32 * self.row
    }
    fn cents(&self, y: f32) -> f64 {
        self.top - 100.0 * ((y - self.field.top()) / self.row) as f64
    }
    /// The left and right end of a note.
    fn across(&self, p: &Plan) -> (f32, f32) {
        (self.x(p.out_start), self.x(p.out_end))
    }
    /// The border before note `k`: where it is, from its top to its bottom.
    fn border(&self, plans: &[Plan], k: usize) -> (f32, f32, f32) {
        let (a, b) = (self.y(plans[k - 1].to), self.y(plans[k].to));
        (self.x(plans[k].out_start), a.min(b) - 0.6 * self.row, a.max(b) + 0.6 * self.row)
    }
}

/// A note in the hand.
struct Drag {
    note: usize,
    /// Where on the note it was taken, cents above its middle.
    grip: f64,
    from: Pos2,
    /// Its new pitch and what comes of it, once it has moved.
    to: Option<f64>,
    plans: Vec<Plan>,
    target: Vec<f64>,
}

/// What Space has made of the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Course {
    /// It plays as it was opened.
    Own,
    /// From this beat, which is at this second, until it is over.
    From { beat: f64, secs: f64, ends: f64 },
    Silent,
}

/// The note editor's page.
pub struct Page {
    path: String,
    desk: Desk,
    takes: Vec<Take>,
    shown: usize,
    booth: Arc<Booth>,
    splicer: Splicer,
    /// To the song that plays, unless `--osc` plays on its engine too. If it goes
    /// on with its file whenever that is saved (`--watch`), it says so here, has
    /// its edits from there, and takes none from the page.
    line: Option<Line>,
    /// The text it went on with, and its song, while edits made here that are not
    /// saved stand in the way.
    news: Option<(String, Song)>,
    course: Course,
    /// What Space has asked for, until it is heard, and whether the thread knows.
    coming: Option<Course>,
    told: bool,
    /// The second of the take where a note was last clicked or moved.
    touched: Option<f64>,
    /// The second at the left edge, how many are in view, the cents at the
    /// top, and the rows there are.
    from: f64,
    secs: f64,
    top: f64,
    span: (f64, f64),
    drag: Option<Drag>,
    /// The note of the last click: only two on the same one put it back.
    clicked: Option<usize>,
    /// Somebody else changed the file, and the player has to say what now:
    /// the question.
    ask: Option<String>,
    /// The song is being read again.
    reading: Option<Receiver<Result<Vec<Vocal>, String>>>,
    /// That failed: the text is the file's, the takes are still the old ones.
    behind: bool,
    /// What the strip says in place of the hint.
    said: String,
}

/// Has Space been pressed for a page, with these keys? (Whoever types, or has gone to
/// a button with Tab, means that.)
pub(crate) fn space_struck(ui: &egui::Ui, with: Modifiers) -> bool {
    let struck = |e: &egui::Event| {
        let egui::Event::Key { key, pressed, repeat, modifiers, .. } = e else { return false };
        *key == Key::Space && *pressed && !*repeat && modifiers.matches_exact(with)
    };
    !ui.ctx().wants_keyboard_input() && ui.input(|i| i.events.iter().any(struck))
}

impl Page {
    /// The page for the song read from `path`, if it has a vocal, with a line to
    /// the song that plays.
    pub fn open(
        path: &str,
        mut song: Song,
        booth: Arc<Booth>,
        line: Option<Line>,
    ) -> Result<Option<Page>, String> {
        let to_play = song.copy_to_play();
        let takes: Vec<Take> = song.vocals.into_iter().filter_map(Take::new).collect();
        let tray = (!line.as_ref().is_some_and(Line::follows)).then(|| Arc::clone(booth.tray()));
        if takes.is_empty() {
            return Ok(None);
        }
        let mut page = Page {
            path: path.to_string(),
            desk: Desk::open(Path::new(path))?,
            takes,
            shown: 0,
            splicer: Splicer::new(to_play, tray),
            booth,
            line,
            news: None,
            course: Course::Own,
            coming: None,
            told: false,
            touched: None,
            from: 0.0,
            secs: OPEN_S,
            top: f64::MAX,
            span: (0.0, 0.0),
            drag: None,
            clicked: None,
            ask: None,
            reading: None,
            behind: false,
            said: String::new(),
        };
        if page.desk.found() {
            page.said = "These edits were not saved last time.".to_string();
        }
        page.follow();
        page.turn_to(0);
        Ok(Some(page))
    }

    /// The sound comes from another device now, at a rate of its own. Every
    /// edit stays as it is; a phrase that was being sung is not heard.
    pub fn move_to(&mut self, booth: Arc<Booth>) {
        self.booth = booth;
    }

    /// Is there an edit that isn't in the song file?
    pub fn unsaved(&self) -> bool {
        self.desk.unsaved()
    }

    /// The notes as they lie on the page, for a map one wide and one high:
    /// both ends of each, and whether a `tune` line names it.
    pub fn map(&self) -> impl Iterator<Item = ([Pos2; 2], bool)> + '_ {
        let take = &self.takes[self.shown];
        let (begin, end) = take.ends();
        let (low, high) = self.span;
        let x = move |secs: f64| ((secs - begin) / (end - begin)) as f32;
        take.plans.iter().zip(&take.own).map(move |(p, &own)| {
            let y = ((high - p.to) / (high - low)) as f32;
            ([pos2(x(p.out_start), y), pos2(x(p.out_end), y)], own)
        })
    }

    /// The window closes.
    pub fn leave(&mut self) -> Result<(), String> {
        self.desk.leave()
    }

    /// Show this vocal from its first note.
    fn turn_to(&mut self, shown: usize) {
        self.shown = shown;
        let take = &self.takes[shown];
        let (from, to) = take.ends();
        self.span = take.span();
        self.top = f64::MAX;
        self.secs = OPEN_S.min(to - from).max(MIN_S);
        self.from = take.plans.first().map_or(from, |p| p.out_start - 0.3);
        (self.drag, self.clicked, self.touched) = (None, None, None);
    }

    /// Does the song that plays go on with its file?
    fn follows(&self) -> bool {
        self.line.as_ref().is_some_and(Line::follows)
    }

    /// Bring every take up to the text. The first one that changed.
    fn follow(&mut self) -> Option<usize> {
        let mut changed = None;
        for (i, take) in self.takes.iter_mut().enumerate() {
            match take.follow(self.desk.text()) {
                Ok(true) => changed = changed.or(Some(i)),
                Ok(false) => {}
                Err(e) => self.said = e,
            }
        }
        self.give();
        // the rows only grow, so that nothing moves under the hand
        let span = self.takes[self.shown].span();
        self.span = (self.span.0.min(span.0), self.span.1.max(span.1));
        changed
    }

    /// Give the song that plays every take it hasn't got as it is now.
    fn give(&mut self) {
        for take in &mut self.takes {
            if let Some(edit) = take.edit() {
                self.splicer.ask(edit);
            }
        }
    }

    /// True when it was made.
    fn change(&mut self, change: &Change) -> bool {
        let take = &self.takes[self.shown];
        match self.desk.change(&take.vocal.track, &take.an, change) {
            Ok(true) => {
                self.follow();
                return true;
            }
            Ok(false) => {}
            Err(e) => self.said = e,
        }
        false
    }

    /// The note around this second of the take, or the nearest one.
    fn near(&self, secs: f64) -> Option<usize> {
        let off = |n: &Note| (n.start - secs).max(secs - n.end).max(0.0);
        let notes = self.takes[self.shown].an.notes.iter().enumerate();
        Some(notes.min_by(|a, b| off(a.1).total_cmp(&off(b.1)))?.0)
    }

    /// Sing the phrase around this second of the take.
    fn sing(&self, secs: f64) {
        let take = &self.takes[self.shown];
        let part = self.near(secs).and_then(|k| Part::of(&take.take, &take.an, &take.plans, k));
        if let Some(part) = part {
            self.booth.sing(part);
        }
    }

    /// The note around this second was edited: hear it in the song, if the song
    /// comes to it in a moment, or else its phrase alone. `took` is what the edit
    /// before this one took: asked for before this one goes to the splicer, which
    /// may be through with it by now.
    fn hear(&self, secs: f64, took: f64) {
        let take = &self.takes[self.shown];
        let there = take.deck.is_some() && !self.follows();
        let plays = self.coming.is_none() && self.course != Course::Silent;
        let soon = |k: usize| {
            let song = self.booth.song().filter(|_| there && plays)?;
            let (now, p) = (song - take.vocal.at_s, &take.plans[k]);
            let ready = READY_S.max(1.5 * took);
            Some(p.out_start - now <= SOON_S && p.out_end - now >= ready)
        };
        if self.near(secs).and_then(soon) == Some(true) {
            self.booth.stop();
        } else {
            self.sing(secs);
        }
    }

    fn save(&mut self) {
        match self.desk.save() {
            Ok(Saved::Yes) => {
                let said = if self.follows() {
                    "Saved."
                } else if self.takes.iter().any(|t| t.deck.is_none()) {
                    "Saved. The song plays it when it is opened again."
                } else if self.takes.iter().any(|t| t.vocal.bounced) {
                    "Saved. A bounce of it changes when the song is opened again."
                } else {
                    "Saved."
                };
                self.said = said.to_string();
            }
            Ok(Saved::Changed) => self.ask(),
            Err(e) => self.said = e,
        }
    }

    /// The file has changed, and that must not cost anybody an edit unasked.
    fn ask(&mut self) {
        self.ask = Some(match self.desk.clash() {
            Some(track) => format!("The file was changed, its edits of {} too. Keep my edits drops those.", track),
            None => "The song file was changed outside this window.".to_string(),
        });
    }

    /// Where the song that plays has gone on with a new text (`--watch`), the
    /// page does too. It asks first if it has edits that are not saved.
    pub fn keep_up(&mut self) {
        if self.drag.is_some() || self.reading.is_some() {
            return; // (the news waits)
        }
        let fresh = self.line.as_ref().and_then(Line::song);
        let asks = fresh.is_some();
        self.news = fresh.or(self.news.take());
        // (once "Not now" was the answer, it waits for the edits to be undone)
        if self.unsaved() && !asks {
            return;
        }
        let Some((text, song)) = self.news.take() else { return };
        let current = self.desk.is_current();
        if current {
            self.ask = None; // saved here, or read since
        }
        if self.desk.has_read(&text) {
            // (if the file has changed again since, that comes next)
            if self.behind {
                self.said.clear();
            }
            self.take_over(song);
        } else if current {
            // an older text: the page is further already
        } else if self.unsaved() {
            self.news = Some((text, song));
            self.ask();
        } else {
            self.ask = None;
            self.desk.go_on(text);
            self.said = "The song file was changed. This is how it is now.".to_string();
            self.take_over(song);
        }
    }

    /// The song that plays is this one now, and Space plays it too.
    fn take_over(&mut self, mut song: Song) {
        // (an edit that is still being sung goes into the old one)
        self.splicer = Splicer::new(song.copy_to_play(), None);
        self.take_up(song.vocals);
    }

    /// The file is theirs, with or without the edits made here. Whatever
    /// else changed in it, the take too, is read on a thread of its own.
    fn read_again(&mut self, done: Result<(), String>) {
        self.ask = None;
        self.said.clear();
        if let Err(e) = done {
            self.said = e;
            return;
        }
        // (unless the song that plays has just read that very text)
        if let Some((_, song)) = self.news.take().filter(|news| self.desk.has_read(&news.0)) {
            self.take_over(song);
            return;
        }
        let path = self.path.clone();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            // (nobody listens any more when the window has closed)
            let _ = send.send(crate::song::load_song(&path).map(|song| song.vocals));
        });
        self.reading = Some(receive);
    }

    fn finish_reading(&mut self, ctx: &egui::Context) {
        let Some(receive) = &self.reading else { return };
        let read = match receive.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("The song could not be read.".to_string()),
            Ok(read) => read,
        };
        self.reading = None;
        match read {
            Ok(vocals) => self.take_up(vocals),
            Err(e) => {
                self.behind = true;
                self.said = e;
                self.follow();
            }
        }
    }

    /// These are the song's vocals now. The page stays where it is.
    fn take_up(&mut self, vocals: Vec<Vocal>) {
        self.behind = false;
        let track = self.takes[self.shown].vocal.track.clone();
        let mut takes: Vec<Take> = vocals.into_iter().filter_map(Take::new).collect();
        if !self.follows() {
            takes.iter_mut().for_each(|take| take.plays_among(&self.takes));
        }
        if takes.is_empty() {
            self.said = "The song has no vocal any more.".to_string();
            self.takes.iter_mut().for_each(|take| take.deck = None);
        } else {
            if !self.follows() && takes.iter().any(|t| t.deck.is_none()) {
                self.said = "The song plays on as it was. Open it again to hear the file.".to_string();
            }
            self.takes = takes;
        }
        self.shown = self.takes.iter().position(|t| t.vocal.track == track).unwrap_or(0);
        self.follow();
    }

    /// What the field shows now.
    fn view(&self, field: Rect) -> View {
        let rows = (self.span.1 - self.span.0) / 100.0;
        let row = (field.height() / rows as f32).max(MIN_ROW);
        let seen = 100.0 * (field.height() / row) as f64;
        let (begin, end) = self.takes[self.shown].ends();
        View {
            field,
            from: self.from.min(end - self.secs).max(begin),
            zoom: field.width() as f64 / self.secs,
            top: self.top.max(self.span.0 + seen).min(self.span.1),
            row,
        }
    }

    fn space(&mut self, ui: &egui::Ui) {
        if self.drag.is_none() && space_struck(ui, Modifiers::NONE) {
            self.strike();
        }
    }

    /// Can Space play the song here? (Not together with `--osc`.)
    pub(crate) fn has_a_line(&self) -> bool {
        self.line.is_some()
    }

    /// Space: the song from the bar before the phrase in hand, or silence again. (The
    /// panel comes here too while the page is closed, and then to `send`.)
    pub(crate) fn strike(&mut self) {
        if self.line.is_none() {
            self.said = "Space can't play the song together with --osc.".to_string();
            return;
        }
        self.booth.stop();
        self.told = false;
        let now = self.booth.song();
        let plays = match self.coming.unwrap_or(self.course) {
            Course::Own => now.is_some_and(|now| now < self.splicer.is_over_at()),
            Course::From { .. } => self.coming.is_some() || now.is_some(),
            Course::Silent => false,
        };
        if plays {
            self.coming = Some(Course::Silent);
            self.said.clear();
            return;
        }
        let song = self.splicer.song();
        let take = &self.takes[self.shown];
        // The note last touched, or the first one in view
        let in_view = || take.plans.iter().position(|p| p.out_end > self.from);
        let note = self.touched.and_then(|t| self.near(t)).or_else(in_view);
        let sung = note.map_or(self.from, |k| take.plans[phrase(&take.an.notes, k).0].out_start);
        let beat = song.clock.bars.bar_before(take.vocal.beat_of(take.vocal.at_s + sung));
        self.coming = Some(Course::From { beat, secs: take.vocal.secs_of(beat), ends: end_seconds(&song) });
        // (seen at once: in a busy song it takes a moment until it is heard)
        self.said = format!("Going to beat {beat}.");
    }

    /// Tell the thread what Space wants, and hear what became of it.
    pub(crate) fn send(&mut self) {
        let over = |now: f64| matches!(self.course, Course::From { ends, .. } if now >= ends);
        if self.coming.is_none() && self.booth.song().is_some_and(over) {
            self.course = Course::Own;
            self.said.clear();
        }
        let (Some(line), Some(coming)) = (&self.line, self.coming) else { return };
        if !self.told {
            // (with `--watch` an edit that is sung later doesn't reach the song)
            if line.follows() && self.splicer.busy() {
                return;
            }
            let from = match coming {
                Course::From { secs, .. } => Some((secs - BEFORE_BAR_S).max(0.0)),
                _ => None,
            };
            line.play(self.splicer.song(), from);
            self.told = true;
        }
        let Some(answer) = line.answer() else { return };
        self.coming = None;
        if let Err(e) = answer {
            self.said = format!("Space: {e}.");
            return;
        }
        self.splicer.catch_up();
        self.course = coming;
        if let Course::From { beat, .. } = coming {
            self.said = format!("Plays from beat {beat}. Space stops it.");
        }
    }

    /// The song's second, while it plays from where Space has sent it.
    fn sent(&self) -> Option<f64> {
        let on = self.coming.is_none() && matches!(self.course, Course::From { .. });
        self.booth.song().filter(|_| on)
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.finish_reading(ui.ctx());
        self.keep_up();
        self.space(ui);
        self.send();
        if self.splicer.failed() {
            self.said = "This take could not be sung. The song goes on as it was.".to_string();
        }
        let well = ui.available_rect_before_wrap();
        ui.allocate_rect(well, Sense::hover());
        panel::well(ui.painter(), well);
        let field = field_of(well);

        let response = ui.interact(field, ui.id().with("notes"), Sense::click_and_drag());
        let ready = self.ask.is_none() && !self.desk.older() && self.reading.is_none();
        if ready {
            self.keys(ui);
            self.look_around(ui, &response);
            self.hand(ui, &response);
        } else {
            self.drag = None;
        }
        let pointer = response.hover_pos().filter(|_| ready);
        self.draw(ui, &self.view(field), pointer);
        self.strip(ui, Rect::from_min_max(pos2(well.left(), well.bottom() - STRIP_H), well.max));
        if self.booth.busy() || self.coming.is_some() || self.sent().is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if self.splicer.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    fn keys(&mut self, ui: &egui::Ui) {
        let (redo, undo, save) = ui.input_mut(|i| {
            // (Cmd-Z would take Shift-Cmd-Z too)
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            let undo = i.consume_key(Modifiers::COMMAND, Key::Z);
            (redo, undo, i.consume_key(Modifiers::COMMAND, Key::S))
        });
        if self.drag.is_some() {
            return; // first let go
        }
        if (undo && self.desk.undo()) || (redo && self.desk.redo()) {
            self.said.clear();
            self.clicked = None;
            // an edit of another vocal is not undone out of sight
            if let Some(other) = self.follow().filter(|&i| i != self.shown) {
                self.turn_to(other);
            }
        }
        if save {
            self.save();
        }
    }

    /// The wheel moves the page in time, and up and down where there is
    /// more; pinching, or the wheel with Cmd, zooms where the pointer is.
    fn look_around(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let Some(at) = response.hover_pos() else { return };
        let view = self.view(response.rect);
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        let mut along = scroll.x;
        if self.span.1 - self.span.0 > 100.0 * (view.field.height() / view.row) as f64 + 1.0 {
            self.top = view.top + 100.0 * (scroll.y / view.row) as f64;
        } else {
            along += scroll.y;
        }
        let (begin, end) = self.takes[self.shown].ends();
        self.from = view.from - along as f64 / view.zoom;
        if zoom != 1.0 {
            self.secs = (self.secs / zoom as f64).min(end - begin).max(MIN_S);
            let left = (at.x - view.field.left()) / view.field.width();
            self.from = view.secs(at.x) - left as f64 * self.secs;
        }
        self.from = self.from.min(end - self.secs).max(begin);
    }

    fn hand(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let view = self.view(response.rect);
        let (keys, press, escape) =
            ui.input(|i| (i.modifiers, i.pointer.press_origin(), i.key_pressed(Key::Escape)));
        let pointer = response.interact_pointer_pos();
        let take = &self.takes[self.shown];
        if response.drag_started() && !keys.alt {
            // what was under the pointer when the button went down
            let taken = press.and_then(|at| Some((at, take.note_at(&view, at)?)));
            self.drag = taken.map(|(from, note)| Drag {
                note,
                grip: view.cents(from.y) - take.plans[note].to,
                from,
                to: None,
                plans: take.plans.clone(),
                target: take.target.clone(),
            });
            if self.drag.is_some() {
                self.said.clear();
                self.booth.stop();
            }
            self.clicked = None;
        }
        if let (Some(drag), Some(at)) = (&mut self.drag, pointer) {
            if drag.to.is_some() || (at.y - drag.from.y).abs() >= STILL {
                let to = view.cents(at.y) - drag.grip;
                let to = if keys.shift { to.round() } else { 100.0 * (to / 100.0).round() };
                let to = to.clamp(LOWEST, HIGHEST);
                if drag.to != Some(to) {
                    drag.to = Some(to);
                    (drag.plans, drag.target) = take.with(drag.note, to);
                }
            }
        }
        if escape {
            self.drag = None;
        }
        if response.drag_stopped() {
            if let Some(drag) = self.drag.take() {
                self.let_go(&drag);
            }
        } else if !response.dragged() {
            self.drag = None;
        }
        if response.clicked() {
            if let Some(at) = pointer {
                self.click(&view, at, keys.alt, response.double_clicked());
            }
        }
    }

    fn let_go(&mut self, drag: &Drag) {
        let take = &self.takes[self.shown];
        let (n, now) = (&take.an.notes[drag.note], take.plans[drag.note].to);
        let middle = 0.5 * (n.start + n.end);
        self.touched = Some(middle);
        if let Some(to) = drag.to.filter(|to| (to - now).abs() >= 0.5) {
            let pitch = format!("pitch={}", notes::name_of(to));
            let took = self.splicer.took();
            if self.change(&Change::Set(drag.note, &[pitch.as_str()])) {
                self.hear(middle, took);
                return;
            }
        }
        self.sing(middle);
    }

    fn click(&mut self, view: &View, at: Pos2, alt: bool, double: bool) {
        self.said.clear();
        let before = self.clicked.take();
        let take = &self.takes[self.shown];
        if alt {
            if let Some(t) = self.cut_here(view, at) {
                self.touched = Some(t);
                self.change(&Change::Cut(t));
            }
            return;
        }
        if let Some(k) = take.cut_at(view, at).filter(|_| double) {
            self.change(&Change::Uncut(k));
            return;
        }
        let Some(k) = take.note_at(view, at) else {
            self.booth.stop();
            return;
        };
        let middle = 0.5 * (take.an.notes[k].start + take.an.notes[k].end);
        self.touched = Some(middle);
        let took = self.splicer.took();
        let edited = double && before == Some(k) && self.change(&Change::PutBack(k));
        self.clicked = Some(k);
        if edited {
            self.hear(middle, took);
        } else {
            self.sing(middle);
        }
    }

    /// The second of the take under the pointer, if a cut can be made there.
    fn cut_here(&self, view: &View, at: Pos2) -> Option<f64> {
        let take = &self.takes[self.shown];
        let t = take.map.to_take(view.secs(at.x));
        self.desk.try_cut(&take.vocal.track, &take.an, t).map(|_| t)
    }

    fn draw(&self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>) {
        let take = &self.takes[self.shown];
        let (plans, target) = match &self.drag {
            Some(drag) => (&drag.plans, &drag.target),
            None => (&take.plans, &take.target),
        };
        let held = self.drag.as_ref().map(|drag| drag.note);
        let alt = ui.input(|i| i.modifiers.alt);
        let named = held.or_else(|| take.note_at(view, pointer.filter(|_| !alt)?));
        self.draw_paper(ui, view, plans, held);
        let painter = ui.painter_at(view.field);
        for k in 0..plans.len() {
            let own = take.own[k] || self.drag.as_ref().map_or(false, |d| d.note == k && d.to.is_some());
            let look = if own { MOVED } else { BODY };
            draw_body(&painter, view, take, k, &plans[k], look, named == Some(k));
        }
        let brass = Stroke::new(1.0_f32, TOUCH);
        for k in (1..plans.len()).filter(|&k| take.cut_by_hand(k)) {
            let (x, top, bottom) = view.border(plans, k);
            painter.line_segment([pos2(x, top), pos2(x, bottom)], brass);
        }
        draw_line(&painter, view, take, &take.an.curves.pitch, &[Stroke::new(1.0_f32, SUNG)]);
        let glow = Stroke::new(5.0_f32, PHOSPHOR.gamma_multiply(0.13));
        let bright = [glow, Stroke::new(1.5_f32, PHOSPHOR)];
        draw_line(&painter, view, take, target, &bright);

        if let Some(at) = pointer.filter(|_| alt && held.is_none()) {
            self.draw_cut(ui, view, at);
        } else if let Some(k) = named {
            draw_label(&painter, view, &plans[k]);
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        if take.plans.is_empty() {
            let text = "No sung note was found in this take.";
            let font = FontId::proportional(13.0);
            painter.text(view.field.center(), Align2::CENTER_CENTER, text, font, WELL_TXT);
        }
        let song = self.sent().map(|now| now - take.vocal.at_s);
        if let Some(now) = self.booth.now().or(song) {
            let x = view.x(now);
            let ends = [pos2(x, view.field.top()), pos2(x, view.field.bottom())];
            painter.line_segment(ends, Stroke::new(1.0_f32, PHOSPHOR.gamma_multiply(0.6)));
        }
    }

    /// The rows with their names, and the beats. The row of the note that is
    /// `held` is lit.
    fn draw_paper(&self, ui: &egui::Ui, view: &View, plans: &[Plan], held: Option<usize>) {
        let (field, vocal) = (view.field, &self.takes[self.shown].vocal);
        let inside = ui.painter_at(field);
        let around = ui.painter();
        let line = Stroke::new(1.0_f32, WELL_LINE);
        let lowest = (view.cents(field.bottom()) / 100.0).round() as i64;
        let highest = (view.cents(field.top()) / 100.0).round() as i64;
        let row_of = |p: &Plan| (p.to / 100.0).round() as i64;
        let lit = held.map(|k| row_of(&plans[k]));
        for key in lowest..=highest {
            let cents = 100.0 * key as f64;
            let in_use = plans.iter().any(|p| row_of(p) == key);
            let (top, bottom) = (view.y(cents + 50.0), view.y(cents - 50.0));
            if !in_use && matches!(key.rem_euclid(12), 1 | 3 | 6 | 8 | 10) {
                continue;
            }
            let row = Rect::from_min_max(pos2(field.left(), top), pos2(field.right(), bottom));
            let (fill, name) = if in_use { (ROW_IN_USE, WELL_TXT) } else { (ROW, NAME) };
            let fill = if lit == Some(key) { ROW_HELD } else { fill };
            inside.rect_filled(row.shrink2(vec2(0.0, 0.5)), CornerRadius::ZERO, fill);
            let middle = view.y(cents);
            if middle > field.top() + 5.0 && middle < field.bottom() - 5.0 {
                let at = pos2(field.left() - 10.0, middle);
                let font = FontId::proportional(TYPE);
                around.text(at, Align2::RIGHT_CENTER, notes::name_of(cents), font, name);
            }
        }
        // beats as the song counts them, not closer than a number is wide
        let beat = |x: f32| vocal.beat_of(vocal.at_s + view.secs(x));
        let (first, last) = (beat(field.left()), beat(field.right()));
        let room = (last - first).max(1e-6) / (field.width() / 56.0).max(1.0) as f64;
        let step = 2f64.powf(room.log2().ceil()).max(0.25);
        let mut k = (first / step).ceil().max(0.0);
        while k * step <= last {
            let x = view.x(vocal.secs_of(k * step) - vocal.at_s);
            inside.line_segment([pos2(x, field.top()), pos2(x, field.bottom())], line);
            let at = pos2(x, field.bottom() + 0.5 * BEATS_H);
            let font = FontId::proportional(TYPE);
            around.text(at, Align2::CENTER_CENTER, format!("{}", k * step), font, WELL_TXT);
            k += 1.0;
        }
        let at = pos2(field.left() - 10.0, field.bottom() + 0.5 * BEATS_H);
        around.text(at, Align2::RIGHT_CENTER, "beat", FontId::proportional(TYPE), WELL_TXT);
    }

    /// Where a click cuts, and the border that would move there.
    fn draw_cut(&self, ui: &egui::Ui, view: &View, at: Pos2) {
        let take = &self.takes[self.shown];
        let t = take.map.to_take(view.secs(at.x));
        let Some((cut, gone)) = self.desk.try_cut(&take.vocal.track, &take.an, t) else { return };
        // as high as the note that is cut
        let holds = |n: &&Note| n.start <= cut && cut <= n.end;
        let Some(k) = take.an.notes.iter().position(|n| holds(&n)) else { return };
        let y = view.y(take.plans[k].to);
        let high = 0.5 * view.row.min(MAX_BODY) + 8.0;
        let painter = ui.painter_at(view.field);
        let draw = |t: f64, color: Color32| {
            let x = view.x(take.map.to_out(t));
            let ends = [pos2(x, y - high), pos2(x, y + high)];
            painter.line_segment(ends, Stroke::new(1.5_f32, color));
        };
        if let Some(gone) = gone {
            draw(gone, SUNG.gamma_multiply(0.6));
        }
        draw(cut, WELL_TXT_HOVER);
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }

    /// The bottom strip: whether there is something to save, a word of help
    /// or what went wrong, and what can be done about it.
    fn strip(&mut self, ui: &egui::Ui, strip: Rect) {
        let y = strip.center().y;
        let mut right = strip.right() - 12.0;
        let mut word = |text: &str, lit: bool| strip_button(ui, &mut right, y, text, lit);
        let message = if self.reading.is_some() {
            "Reading the song again.".to_string()
        } else if let Some(question) = self.ask.clone() {
            let later = word("Not now", false);
            let theirs = word("Take the file as it is", false);
            let mine = word("Keep my edits", true);
            if later {
                self.ask = None;
            } else if theirs {
                let done = self.desk.take_theirs();
                self.read_again(done);
            } else if mine {
                let done = self.desk.save_into_theirs();
                self.read_again(done);
            }
            question
        } else if self.desk.older() {
            let gone = word("Drop them", false);
            let back = word("Bring them back", true);
            if gone || back {
                ui.ctx().request_repaint();
            }
            if gone {
                self.said = self.desk.drop_older().err().unwrap_or_default();
            } else if back {
                self.said = match self.desk.bring_back() {
                    Ok(()) => "Your edits, in place of the song's. Cmd-Z takes them away.".to_string(),
                    Err(e) => e,
                };
                self.follow();
            }
            if self.said.is_empty() {
                "There are unsaved edits from before the song was last changed.".to_string()
            } else {
                self.said.clone()
            }
        } else {
            if self.unsaved() && word("Save", true) {
                self.save();
            }
            if self.takes.len() > 1 {
                let names: Vec<String> = self.takes.iter().map(|t| t.vocal.track.clone()).collect();
                for (i, name) in names.iter().enumerate().rev() {
                    if word(name, i == self.shown) && i != self.shown {
                        self.turn_to(i);
                    }
                }
            }
            if self.said.is_empty() { HINT.to_string() } else { self.said.clone() }
        };
        let painter = ui.painter();
        let dot = self.unsaved();
        let mut left = strip.left() + if dot { 27.0 } else { 14.0 };
        let mut write = |text: String, color: Color32| {
            let mut job = LayoutJob::simple_singleline(text, FontId::proportional(TYPE), color);
            job.wrap = TextWrapping::truncate_at_width((right - left).max(20.0));
            let text = painter.layout_job(job);
            let size = text.size();
            painter.galley(pos2(left, y - 0.5 * size.y), text, color);
            left += size.x + 18.0;
        };
        if dot {
            painter.circle_filled(pos2(strip.left() + 17.0, y), 3.5, TOUCH);
            write("Not saved".to_string(), TOUCH);
        }
        write(message, WELL_TXT);
    }
}

/// The notes' part of the page.
fn field_of(well: Rect) -> Rect {
    let end = pos2(well.right() - 12.0, well.bottom() - STRIP_H - BEATS_H);
    Rect::from_min_max(well.min + vec2(NAMES_W, 10.0), end)
}

/// A word to click, left of the last one. True when it was clicked.
fn strip_button(ui: &egui::Ui, right: &mut f32, y: f32, text: &str, lit: bool) -> bool {
    let painter = ui.painter();
    let font = FontId::proportional(TYPE);
    let galley = painter.layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
    let size = galley.size() + vec2(18.0, 7.0);
    let cell = Rect::from_min_size(pos2(*right - size.x, y - 0.5 * size.y), size);
    *right = cell.left() - 6.0;
    let response = ui.interact(cell, ui.id().with(("strip", text)), Sense::click());
    let color = match (lit, response.hovered()) {
        (true, _) => TOUCH,
        (false, true) => WELL_TXT_HOVER,
        (false, false) => WELL_TXT,
    };
    let edge = if lit || response.hovered() { color } else { WELL_LINE };
    let round = CornerRadius::same(6);
    painter.rect_stroke(cell, round, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    painter.galley(cell.center() - 0.5 * galley.size(), galley, color);
    response.clicked()
}

/// A note as thick as it is loud: 30 dB under the loudest it is a thread.
/// The one that is `named` has a bright edge.
fn draw_body(
    painter: &Painter,
    view: &View,
    take: &Take,
    k: usize,
    p: &Plan,
    (color, rim): Look,
    named: bool,
) {
    let (from, to) = view.across(p);
    if to < view.field.left() || from > view.field.right() {
        return;
    }
    let n = &take.an.notes[k];
    let y = view.y(p.to);
    let steps = ((to - from) / 2.0).ceil().clamp(4.0, 4000.0) as usize;
    let mut mesh = Mesh::default();
    let (mut upper, mut lower) = (Vec::new(), Vec::new());
    let round = ROUND.min(0.5 * (to - from));
    for i in 0..=steps {
        let x = from + (to - from) * i as f32 / steps as f32;
        // (the first and last frames are quiet: seen there, the level would
        // make a thorn of a round end)
        let seen = x.max(from + round).min(to - round);
        let frame = (take.map.to_take(view.secs(seen)) / take.an.track.hop) as usize;
        let db = take.level[frame.clamp(n.a, n.b - 1)] + p.gain_db - take.loudest;
        let loud = (1.0 + db / 30.0).clamp(0.0, 1.0) as f32;
        let end = ((x - from).min(to - x) / ROUND).clamp(0.0, 1.0);
        let half = view.row.min(MAX_BODY) * (0.06 + 0.40 * loud) * (end * (2.0 - end)).sqrt();
        upper.push(pos2(x, y - half));
        lower.push(pos2(x, y + half));
        mesh.colored_vertex(upper[i], color[0]);
        mesh.colored_vertex(lower[i], color[1]);
        if i > 0 {
            let v = 2 * i as u32;
            mesh.add_triangle(v - 2, v - 1, v);
            mesh.add_triangle(v, v - 1, v + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    // (a mesh has hard edges; these lines are smooth)
    let edge = |color: Color32| if named { WELL_TXT_HOVER } else { color };
    painter.add(Shape::line(upper, Stroke::new(rim.width, edge(rim.color))));
    painter.add(Shape::line(lower, Stroke::new(1.0_f32, edge(color[1]))));
}

/// A pitch line, cents per frame of the take, with a gap where it is NaN.
fn draw_line(painter: &Painter, view: &View, take: &Take, line: &[f64], strokes: &[Stroke]) {
    let hop = take.an.track.hop;
    let frame = |x: f32| (take.map.to_take(view.secs(x)) / hop) as usize;
    // points so far apart that a line has no thorns where they join, and the
    // same ones wherever the page is scrolled to
    let step = ((1.5 / (hop * view.zoom)) as usize).max(1);
    let from = frame(view.field.left()) / step * step;
    let to = (frame(view.field.right()) + step + 1).min(line.len());
    let mut run = Vec::new();
    for j in (from..to).step_by(step).chain([usize::MAX]) {
        match line.get(j).filter(|cents| !cents.is_nan()) {
            Some(&cents) => {
                run.push(pos2(view.x(take.map.to_out(j as f64 * hop)), view.y(cents)));
            }
            None if run.len() > 1 => {
                for &stroke in strokes {
                    painter.add(Shape::line(run.clone(), stroke));
                }
                run.clear();
            }
            None => run.clear(),
        }
    }
}

/// The name of the note under the hand, and what it was sung as.
fn draw_label(painter: &Painter, view: &View, p: &Plan) {
    let (from, to) = view.across(p);
    let half = 0.5 * view.row.min(MAX_BODY) + 3.0;
    let y = view.y(p.to);
    let around = Rect::from_min_max(pos2(from - 4.0, y - half), pos2(to + 4.0, y + half));
    let mut lines = vec![(spoken(p.to), 14.0, WELL_TXT_HOVER)];
    if (p.to - p.from).abs() >= 0.5 {
        lines.push((format!("sung {}", spoken(p.from)), TYPE, WELL_TXT));
    }
    let text: Vec<_> = lines
        .into_iter()
        .map(|(text, size, color)| (painter.layout_no_wrap(text, FontId::proportional(size), color), color))
        .collect();
    let width = text.iter().map(|t| t.0.size().x).fold(0.0, f32::max);
    let height: f32 = text.iter().map(|t| t.0.size().y).sum();
    // above the note, or under it at the top of the field
    let field = view.field;
    let x = around.left().min(field.right() - width - 12.0).max(field.left() + 6.0);
    let above = around.top() - height - 6.0;
    let mut y = if above >= field.top() { above } else { around.bottom() + 4.0 };
    let back = Rect::from_min_size(pos2(x - 5.0, y - 2.0), vec2(width + 10.0, height + 4.0));
    painter.rect_filled(back, CornerRadius::same(5), INSET);
    for (text, color) in text {
        let high = text.size().y;
        painter.galley(pos2(x, y), text, color);
        y += high;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::sing;
    use super::super::splice::{tests::Stage, Tray};
    use super::super::{booth, cli};
    use super::*;
    use crate::song::load_song;
    use eframe::egui::{Event, FullOutput, PointerButton, RawInput};
    use std::path::PathBuf;

    const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1000.0, 500.0) };

    /// A booth for a device that never asks for sound.
    fn device() -> Arc<Booth> {
        device_for(Arc::default())
    }

    /// And one for the engine that this tray belongs to.
    fn device_for(tray: Arc<Tray>) -> Arc<Booth> {
        let (booth, speaker) = booth::open(24000.0, tray);
        std::mem::forget(speaker);
        booth
    }

    /// A song with a vocal, in a folder of its own that goes with it: A3
    /// slurred into C4, a rest, G3, each out of tune.
    pub(crate) struct Song(PathBuf);

    impl Song {
        pub(crate) fn new(name: &str) -> Song {
            let name = format!("patina-roll-{}-{}", name, std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let rate = 24000.0;
            let mut x = sing(&|t| if t < 0.6 { 5665.0 } else { 6020.0 }, 1.2, rate);
            x.extend(vec![0.0; (0.5 * rate) as usize]);
            x.extend(sing(&|_| 5530.0, 0.8, rate));
            x.extend(vec![0.0; (0.3 * rate) as usize]);
            let take = dir.join("take.wav");
            cli::write_wav(take.to_str().unwrap(), &x, &x, rate as u32).unwrap();
            let text = format!("bpm 120\ntrack lead vocal={} at=4\n", take.display());
            let song = Song(dir);
            std::fs::write(song.path(), text).unwrap();
            song
        }
        pub(crate) fn path(&self) -> String {
            self.0.join("a.song").to_str().unwrap().to_string()
        }
        fn text(&self) -> String {
            std::fs::read_to_string(self.path()).unwrap()
        }
        /// The song with these options, on this beat, with these lines.
        pub(crate) fn write(&self, options: &str, at: f64, lines: &str) {
            let take = self.0.join("take.wav");
            let track = format!("track lead vocal={} at={} {}", take.display(), at, options);
            std::fs::write(self.path(), format!("bpm 120\nset reverb_wet=0\n{}\n{}", track, lines)).unwrap();
        }
        pub(crate) fn page(&self) -> Page {
            self.page_on(device())
        }
        fn page_on(&self, booth: Arc<Booth>) -> Page {
            self.page_of(booth, None)
        }
        pub(crate) fn page_of(&self, booth: Arc<Booth>, line: Option<Line>) -> Page {
            let song = load_song(&self.path()).unwrap();
            let page = Page::open(&self.path(), song, booth, line).unwrap().unwrap();
            assert_eq!(page.takes[0].plans.len(), 3, "{:?}", page.takes[0].an.notes);
            page
        }
        /// The page with its first note moved, and not saved.
        pub(crate) fn edited(&self) -> Page {
            let mut player = Player::new(self.page());
            let (from, row) = (player.note(0), player.view().row);
            player.drag(from, from - vec2(0.0, 2.0 * row), |_| {});
            assert!(player.page.unsaved());
            player.page
        }
    }

    impl Drop for Song {
        fn drop(&mut self) {
            for name in ["a.song", "a.song.unsaved", "take.wav"] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn a_chord_track_has_no_page() {
        let song = Song::new("chords");
        let mut read = load_song(&song.path()).unwrap();
        read.vocals[0].request.chords = true;
        assert!(Page::open(&song.path(), read, device(), None)
            .unwrap()
            .is_none());
    }

    /// The page in a window, and a hand on the mouse.
    struct Player {
        ctx: egui::Context,
        page: Page,
        time: f64,
        keys: Modifiers,
    }

    impl Player {
        fn new(page: Page) -> Player {
            let ctx = egui::Context::default();
            let mut player = Player { ctx, page, time: 0.0, keys: Modifiers::NONE };
            player.frame(vec![]);
            player
        }

        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            self.time += 0.02;
            let input = RawInput {
                screen_rect: Some(SCREEN),
                time: Some(self.time),
                modifiers: self.keys,
                focused: true,
                events,
                ..Default::default()
            };
            let page = &mut self.page;
            self.ctx.run(input, |ctx| {
                let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
                bare.show(ctx, |ui| page.show(ui));
            })
        }

        fn view(&self) -> View {
            self.page.view(field_of(SCREEN))
        }

        /// The middle of note `k`.
        fn note(&self, k: usize) -> Pos2 {
            let (view, p) = (self.view(), &self.page.takes[0].plans[k]);
            pos2(view.x(0.5 * (p.out_start + p.out_end)), view.y(p.to))
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let (button, modifiers) = (PointerButton::Primary, self.keys);
            self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers }]);
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            self.button(at, true);
            self.button(at, false);
        }

        /// So long that the next click is a new one.
        fn wait(&mut self) {
            self.time += 1.0;
        }

        /// Take what is at `from` to `to`, and look before letting go.
        fn drag(&mut self, from: Pos2, to: Pos2, look: impl FnOnce(&Page)) {
            self.frame(vec![Event::PointerMoved(from)]);
            self.button(from, true);
            for i in 1..=10 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 10.0))]);
            }
            look(&self.page);
            self.button(to, false);
        }

        fn press(&mut self, modifiers: Modifiers, key: Key) {
            let old = std::mem::replace(&mut self.keys, modifiers);
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
            self.keys = old;
        }

        /// Every text on the page, and where it is.
        fn texts(&mut self) -> Vec<(String, Rect)> {
            let output = self.frame(vec![]);
            let text = |s: &egui::epaint::ClippedShape| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), s.shape.visual_bounding_rect())),
                _ => None,
            };
            output.shapes.iter().filter_map(text).collect()
        }

        fn click_on(&mut self, word: &str) {
            let texts = self.texts();
            let found = texts.iter().find(|t| t.0 == word);
            let at = found.unwrap_or_else(|| panic!("no `{}` in {:?}", word, texts)).1.center();
            self.click(at);
        }

        /// Until the song is read again.
        fn read(&mut self) {
            assert!(self.page.reading.is_some());
            for _ in 0..3000 {
                if self.page.reading.is_none() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
                self.frame(vec![]);
            }
            panic!("the song is never read");
        }

        fn edits(&self) -> Vec<String> {
            let lines = self.page.desk.text().lines();
            lines.filter(|l| l.starts_with("tune")).map(String::from).collect()
        }
    }

    #[test]
    fn a_dragged_note_is_a_tune_line_and_only_save_writes_the_file() {
        let song = Song::new("drag");
        let before = song.text();
        let mut player = Player::new(song.page());
        let sung = player.page.takes[0].plans[0].to;
        let (from, row) = (player.note(0), player.view().row);

        // two rows up: from 35 cents under A3 to B3
        let mut shown = Vec::new();
        player.drag(from, from - vec2(0.0, 2.0 * row), |page| {
            shown = page.drag.as_ref().unwrap().plans.clone();
        });
        let edits = player.edits();
        assert!(edits.len() == 1 && edits[0].ends_with(" pitch=B3"), "{:?}", edits);
        assert_eq!(player.page.takes[0].plans, shown, "it went elsewhere than was shown");
        assert_eq!((shown[0].to, shown[1].to), (5900.0, shown[1].from));
        assert!(player.page.takes[0].own[0] && !player.page.takes[0].own[1]);
        assert!(player.page.booth.busy(), "the phrase is not sung");
        assert_eq!(song.text(), before, "written before it was saved");

        // with Shift by cents, on the same line
        player.wait();
        player.keys = Modifiers::SHIFT;
        let (from, view) = (player.note(0), player.view());
        let to = from + vec2(0.0, 0.3 * view.row);
        player.drag(from, to, |_| {});
        player.keys = Modifiers::NONE;
        assert_eq!(player.page.takes[0].plans[0].to, 5870.0);
        let edits = player.edits();
        assert!(edits.len() == 1 && edits[0].ends_with(" pitch=B3-30c"), "{:?}", edits);

        // undo, twice, and redo
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(player.page.takes[0].plans[0].to, 5900.0);
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(player.page.takes[0].plans[0].to, sung);
        assert!(!player.page.desk.unsaved());
        player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        assert_eq!(player.page.takes[0].plans[0].to, 5900.0);

        assert!(player.texts().iter().any(|t| t.0 == "Not saved"));
        assert_eq!(song.text(), before);
        player.press(Modifiers::COMMAND, Key::S);
        assert_eq!(song.text(), player.page.desk.text());
        assert_ne!(song.text(), before);
        assert!(!player.texts().iter().any(|t| t.0 == "Not saved"));
    }

    #[test]
    fn the_page_says_whether_it_saved() {
        const SAVED: &str = "Saved.";
        for by_key in [true, false] {
            let song = Song::new(if by_key { "said-key" } else { "said-button" });
            let mut player = Player::new(song.page());
            // which of these are on the page: "Not saved", the button, "Saved."
            let says = |player: &mut Player| {
                let texts = player.texts();
                ["Not saved", "Save", SAVED].map(|word| texts.iter().any(|t| t.0 == word))
            };
            let up_a_row = |player: &mut Player| {
                player.wait();
                let (from, row) = (player.note(2), player.view().row);
                player.drag(from, from - vec2(0.0, row), |_| {});
                player.wait();
            };
            let save = |player: &mut Player| {
                if by_key {
                    player.press(Modifiers::COMMAND, Key::S);
                } else {
                    player.click_on("Save");
                }
            };
            assert_eq!(says(&mut player), [false, false, false]);
            up_a_row(&mut player);
            assert_eq!(says(&mut player), [true, true, false]);
            save(&mut player);
            assert_eq!(song.text(), player.page.desk.text());
            assert_eq!(says(&mut player), [false, false, true], "{:?}", player.texts());

            // the next edit is not saved yet, and somebody has made the song read-only
            up_a_row(&mut player);
            assert_eq!(says(&mut player), [true, true, false]);
            let before = song.text();
            let path = song.0.join("a.song");
            let may = std::fs::metadata(&path).unwrap().permissions();
            let mut locked = may.clone();
            locked.set_readonly(true);
            std::fs::set_permissions(&path, locked).unwrap();
            save(&mut player);
            std::fs::set_permissions(&path, may).unwrap();
            assert_eq!(song.text(), before);
            assert_eq!(says(&mut player), [true, true, false]);
            let why = player.texts().iter().any(|t| t.0.contains("a.song: "));
            assert!(why, "{:?}", player.texts());

            player.wait();
            save(&mut player);
            assert_eq!(song.text(), player.page.desk.text());
            assert_eq!(says(&mut player), [false, false, true], "{:?}", player.texts());
        }
    }

    #[test]
    fn a_new_device_plays_the_next_phrase_and_takes_no_edit_away() {
        let song = Song::new("device");
        let mut player = Player::new(song.page());
        let (from, row) = (player.note(0), player.view().row);
        player.drag(from, from - vec2(0.0, 2.0 * row), |_| {});
        let (edits, old) = (player.edits(), Arc::clone(&player.page.booth));
        let new = device();
        player.page.move_to(Arc::clone(&new));
        assert!(player.edits() == edits && player.page.unsaved());
        assert!(old.busy() && !new.busy());
        player.wait();
        let at = player.note(1);
        player.click(at);
        assert!(new.busy(), "the phrase is not sung for the new device");
        player.press(Modifiers::COMMAND, Key::Z);
        assert!(player.edits().is_empty());
    }

    /// The splicer is through.
    fn sung(page: &Page) {
        for _ in 0..3000 {
            if !page.splicer.busy() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the splicer is stuck");
    }

    #[test]
    fn an_edit_in_the_song_is_what_the_saved_song_plays() {
        let song = Song::new("splice");
        let before = song.text();
        let as_read = Stage::new(&song.path()).play(5.0);
        for undone in [false, true] {
            std::fs::write(song.path(), &before).unwrap();
            let mut stage = Stage::new(&song.path());
            let mut player = Player::new(song.page_on(device_for(Arc::clone(&stage.tray))));
            assert!(!player.page.splicer.busy(), "a song that nobody edits gets a take");
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            if undone {
                player.press(Modifiers::COMMAND, Key::Z);
            }
            sung(&player.page);
            let heard = stage.play(5.0);
            assert_eq!(heard == as_read, undone, "undone: {}", undone);
            player.press(Modifiers::COMMAND, Key::S);
            assert!(heard == Stage::new(&song.path()).play(5.0), "not what the saved song plays");
        }
    }

    #[test]
    fn an_edit_is_heard_in_the_song_if_that_comes_to_it_soon() {
        // note 3 is sung from 3.7 s to 4.5 s of the song; the last: where an
        // edit takes a second, 3.9 s is too late
        for (place, took, alone) in [
            (f64::NAN, 0.0, true),
            (0.0, 0.0, true),
            (1.5, 0.0, false),
            (3.9, 0.0, false),
            (4.2, 0.0, true),
            (9.0, 0.0, true),
            (1.5, 1.0, false),
            (3.9, 1.0, true),
        ] {
            let song = Song::new("soon");
            let mut player = Player::new(song.page());
            player.page.booth.song_is_at(place);
            player.page.splicer.takes(took);
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            assert_eq!(player.page.booth.has_clip(), alone, "the song is at {}", place);
            sung(&player.page);
            player.page.splicer.takes(took);
            // a click asks for the phrase alone, wherever the song is
            player.wait();
            let at = player.note(2);
            player.click(at);
            assert!(player.page.booth.has_clip());
            // and the second one, which puts the note back, is an edit
            player.click(at);
            assert!(player.edits().is_empty(), "{:?}", player.edits());
            assert_eq!(player.page.booth.has_clip(), alone, "put back, the song is at {}", place);
        }
    }

    #[test]
    fn a_take_that_nobody_has_fetched_waits_for_the_next_output() {
        let song = Song::new("engine");
        let tray: Arc<Tray> = Arc::default();
        let mut player = Player::new(song.page_on(device_for(Arc::clone(&tray))));
        let (from, row) = (player.note(2), player.view().row);
        player.drag(from, from - vec2(0.0, row), |_| {});
        sung(&player.page);
        // The output goes before anybody has fetched the take. The next one
        // plays the same engine, and the take still lies there.
        player.page.move_to(device_for(Arc::clone(&tray)));
        assert!(!player.page.splicer.busy(), "sung again for nothing");
        let heard = Stage::on(&song.path(), tray).play(5.0);
        player.press(Modifiers::COMMAND, Key::S);
        assert!(heard == Stage::new(&song.path()).play(5.0), "the take is lost with the output");
    }

    #[test]
    fn the_page_says_what_only_the_next_opening_changes() {
        for (more, said) in [
            ("bounce b from 0..4 tracks=lead\n", "Saved. A bounce of it changes when the song is opened again."),
            ("automate lead.smp_formant\n  2\n", "Saved. The song plays it when it is opened again."),
        ] {
            let song = Song::new("says");
            std::fs::write(song.path(), song.text() + more).unwrap();
            let mut player = Player::new(song.page());
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            assert_eq!(player.page.takes[0].deck.is_some(), more.starts_with("bounce"));
            player.press(Modifiers::COMMAND, Key::S);
            assert!(player.texts().iter().any(|t| t.0 == said), "{:?}", player.texts());
        }
    }

    #[test]
    fn a_song_that_follows_its_file_has_the_edits_from_there() {
        let song = Song::new("follows");
        std::fs::write(song.path(), song.text() + "bounce b from 0..4 tracks=lead\n").unwrap();
        let as_read = Stage::new(&song.path()).play(5.0);
        let tray: Arc<Tray> = Arc::default();
        let open = || Player::new(song.page_of(device_for(Arc::clone(&tray)), Some(Line::idle(true))));
        let mut player = open();
        // (without `--watch` the song would have this edit in two seconds)
        player.page.booth.song_is_at(1.5);
        let (from, row) = (player.note(2), player.view().row);
        player.drag(from, from - vec2(0.0, row), |_| {});
        assert!(player.page.booth.has_clip(), "the phrase is not sung");
        sung(&player.page);
        // Not saved, the edit is there when the page opens the next time
        player.page.leave().unwrap();
        let mut player = open();
        assert!(player.page.unsaved());
        sung(&player.page);
        let heard = Stage::on(&song.path(), Arc::clone(&tray)).play(5.0);
        assert!(heard == as_read, "a take that nobody wants lies in the tray");
        player.press(Modifiers::COMMAND, Key::S);
        assert!(player.texts().iter().any(|t| t.0 == "Saved."), "{:?}", player.texts());

        // Another hand moves the take: the song that plays does that too
        std::fs::write(song.path(), song.text().replace("at=4", "at=8")).unwrap();
        player.press(Modifiers::COMMAND, Key::S);
        player.wait();
        player.click_on("Take the file as it is");
        player.read();
        let take = &player.page.takes[0];
        assert_eq!(take.vocal.at_beat, 8.0);
        assert_eq!(player.page.said, "");
    }

    /// Another hand saves this text, and the song that plays goes on with it.
    fn saved_elsewhere(song: &Song, page: &Page, text: &str) {
        std::fs::write(song.path(), text).unwrap();
        page.line.as_ref().unwrap().has_changed(text, load_song(&song.path()).unwrap());
    }

    #[test]
    fn the_page_goes_on_with_a_file_that_is_saved_elsewhere() {
        let song = Song::new("goes-on");
        let first = song.text();
        let mut player = Player::new(song.page_of(device(), Some(Line::idle(true))));
        let theirs = first.replace("at=4", "at=8") + "tune lead 3 pitch=E3\n";
        // An edit is undone, to compare, and just then somebody else saves
        let (from, row) = (player.note(0), player.view().row);
        player.drag(from, from - vec2(0.0, 2.0 * row), |_| {});
        let undone = player.edits();
        player.press(Modifiers::COMMAND, Key::Z);
        assert!(undone.len() == 1 && player.page.desk.text() == first);
        saved_elsewhere(&song, &player.page, &theirs);
        player.frame(vec![]);
        let page = &player.page;
        assert!(page.ask.is_none() && page.reading.is_none(), "nothing here was in the way");
        assert!(page.desk.text() == theirs && !page.unsaved());
        assert_eq!((page.takes[0].vocal.at_beat, page.takes[0].plans[2].to), (8.0, 5200.0));
        assert!(page.takes[0].own[2]);
        assert!(player.texts().iter().any(|t| t.0.starts_with("The song file was changed.")));

        // It can be redone in the new text, and undone there
        player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let both = theirs.replace("tune lead 3 pitch=E3", &undone[0]);
        assert!(player.page.desk.text() == both && player.page.unsaved() && song.text() == theirs);
        player.press(Modifiers::COMMAND, Key::Z);
        assert!(player.page.desk.text() == theirs && !player.page.unsaved());

        // News of a text the file no longer has: the page is further already
        let old = load_song(&song.path()).unwrap();
        player.page.line.as_ref().unwrap().has_changed(&first, old);
        player.frame(vec![]);
        assert!(player.page.desk.text() == theirs && player.page.ask.is_none());

        // What is saved here comes back as news, and one can still undo it
        let (from, row) = (player.note(0), player.view().row);
        player.drag(from, from - vec2(0.0, row), |_| {});
        player.press(Modifiers::COMMAND, Key::S);
        let mine = song.text();
        assert_ne!(mine, theirs);
        saved_elsewhere(&song, &player.page, &mine);
        player.frame(vec![]);
        assert!(player.page.ask.is_none() && player.page.said == "Saved.", "{}", player.page.said);
        player.press(Modifiers::COMMAND, Key::Z);
        assert!(player.page.desk.text() == theirs && player.page.unsaved());
    }

    #[test]
    fn a_file_saved_elsewhere_takes_no_edit_away_unasked() {
        for answer in ["Take the file as it is", "Keep my edits", "Not now"] {
            let song = Song::new(&format!("unasked-{}", answer.len()));
            let first = song.text();
            let mut player = Player::new(song.page_of(device(), Some(Line::idle(true))));
            let theirs = first.replace("at=4", "at=8") + "tune lead 3 pitch=E3\n";
            // it comes while a note is in the hand: first that is let go
            let (from, row) = (player.note(0), player.view().row);
            player.drag(from, from - vec2(0.0, 2.0 * row), |page| saved_elsewhere(&song, page, &theirs));
            player.frame(vec![]);
            let mine = player.edits();
            assert!(mine.len() == 1 && mine[0].ends_with(" pitch=B3"), "{:?}", mine);
            assert_eq!(player.page.takes[0].vocal.at_beat, 4.0);
            let asked = |player: &mut Player| {
                player.texts().iter().any(|t| t.0 == "The file was changed, its edits of lead too. Keep my edits drops those.")
            };
            assert!(asked(&mut player), "{:?}", player.texts());
            assert_eq!(song.text(), theirs);

            player.wait();
            player.click_on(answer);
            let both = theirs.replace("tune lead 3 pitch=E3", &mine[0]);
            match answer {
                "Take the file as it is" => {
                    assert!(player.page.reading.is_none(), "the song that plays has read it");
                    assert!(player.page.desk.text() == theirs && song.text() == theirs);
                }
                "Keep my edits" => {
                    player.read();
                    assert!(player.page.desk.text() == both && song.text() == both);
                    assert!(player.page.takes[0].own[0] && !player.page.takes[0].own[2]);
                }
                _ => {
                    // The question is gone, not the edit. Undone, nothing is in
                    // the way any more
                    assert!(!asked(&mut player) && player.edits() == mine);
                    assert_eq!(player.page.takes[0].vocal.at_beat, 4.0);
                    player.press(Modifiers::COMMAND, Key::Z);
                    player.frame(vec![]);
                    assert_eq!(player.page.desk.text(), theirs);
                    // (and even that undo can be taken back)
                    player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
                    assert!(player.page.desk.text() == both && song.text() == theirs);
                    player.press(Modifiers::COMMAND, Key::Z);
                }
            }
            assert!(!player.page.unsaved() && !asked(&mut player));
            assert_eq!(player.page.takes[0].vocal.at_beat, 8.0);
        }
    }

    #[test]
    fn a_page_that_could_not_read_the_song_has_it_from_the_one_that_plays() {
        let song = Song::new("behind");
        let mut player = Player::new(song.page_of(device(), Some(Line::idle(true))));
        let theirs = song.text().replace("at=4", "at=8");
        std::fs::write(song.path(), &theirs).unwrap();
        player.press(Modifiers::COMMAND, Key::S);
        player.wait();
        // The recording is just being replaced
        let (take, away) = (song.0.join("take.wav"), song.0.join("away.wav"));
        std::fs::rename(&take, &away).unwrap();
        player.click_on("Take the file as it is");
        player.read();
        std::fs::rename(&away, &take).unwrap();
        let page = &player.page;
        assert!(page.desk.text() == theirs && !page.said.is_empty(), "it could be read");
        assert_eq!(page.takes[0].vocal.at_beat, 4.0);

        saved_elsewhere(&song, &player.page, &theirs);
        player.frame(vec![]);
        assert_eq!(player.page.takes[0].vocal.at_beat, 8.0);
        assert_eq!(player.page.said, "");
    }

    /// What Space has asked of the song that plays: from which second.
    fn wished(player: &Player) -> Option<Option<f64>> {
        player.page.line.as_ref().unwrap().wished().map(|(_, from)| from)
    }

    fn became(player: &mut Player, answer: Result<(), String>) {
        player.page.line.as_ref().unwrap().say_became(answer);
        player.frame(vec![]);
    }

    #[test]
    fn space_plays_from_the_bar_before_the_phrase_and_stops() {
        let song = Song::new("space");
        // The first phrase begins on beat 14, G3 on 17.4: bars of four beats, and
        // two beats are a second
        song.write("", 14.0, "");
        let mut player = Player::new(song.page_of(device(), Some(Line::idle(false))));
        let from = |beat: f64| Some(Some(0.5 * beat - BEFORE_BAR_S));
        let near = |a: Option<Option<f64>>, b: Option<Option<f64>>| match (a, b) {
            (Some(Some(a)), Some(Some(b))) => (a - b).abs() < 1e-6,
            _ => a == b,
        };
        let space = |player: &mut Player| {
            player.press(Modifiers::NONE, Key::Space);
            wished(player)
        };
        // It plays by itself (`--play`)
        player.page.booth.song_is_at(3.0);
        assert_eq!(space(&mut player), Some(None), "it plays on");
        became(&mut player, Ok(()));
        // Nothing was touched yet: the first note in view. The page says so at once
        let first = space(&mut player);
        assert!(near(first, from(8.0)), "{first:?}");
        assert_eq!(player.page.said, "Going to beat 8.");
        became(&mut player, Ok(()));
        player.page.booth.song_is_at(4.0);
        assert_eq!(player.page.said, "Plays from beat 8. Space stops it.");
        assert_eq!(space(&mut player), Some(None), "it doesn't stop");
        became(&mut player, Ok(()));
        // The same place again, and another one once G3 was touched
        assert!(near(space(&mut player), from(8.0)));
        became(&mut player, Ok(()));
        let at = player.note(2);
        player.click(at);
        assert_eq!(space(&mut player), Some(None));
        became(&mut player, Ok(()));
        assert!(near(space(&mut player), from(12.0)));
        // Pressed again before it is heard, it doesn't come at all
        assert_eq!(space(&mut player), Some(None));
        became(&mut player, Ok(()));
        // Over by itself, it has nothing left to stop
        assert!(near(space(&mut player), from(12.0)));
        became(&mut player, Ok(()));
        player.page.booth.song_is_at(1000.0);
        player.frame(vec![]);
        assert_eq!(player.page.said, "");
        assert!(near(space(&mut player), from(12.0)));
        became(&mut player, Err("there is no sound output yet".into()));
        assert_eq!(player.page.said, "Space: there is no sound output yet.");
    }

    #[test]
    fn space_is_left_to_whoever_types_and_doesnt_repeat() {
        let song = Song::new("typing");
        let mut player = Player::new(song.page_of(device(), Some(Line::idle(false))));
        player.ctx.memory_mut(|m| m.request_focus(egui::Id::new("a text field")));
        player.press(Modifiers::NONE, Key::Space);
        assert_eq!(wished(&player), None, "a space that was typed plays the song");
        player.press(Modifiers::COMMAND, Key::Space);
        assert_eq!(wished(&player), None, "Cmd-Space is the system's");
        let down = |repeat| Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        };
        player.frame(vec![down(false)]);
        assert!(matches!(wished(&player), Some(Some(_))));
        player.frame(vec![down(true)]);
        assert_eq!(wished(&player), None, "a key that is held stops the song");
        // With `--osc` there is no line
        let mut player = Player::new(song.page());
        player.press(Modifiers::NONE, Key::Space);
        assert!(player.page.said.contains("--osc"), "{}", player.page.said);
    }

    /// The reel of the vocal in this song.
    fn reel(song: &crate::song::Song) -> Vec<f32> {
        song.samplers[song.vocals[0].slot].data.left.clone()
    }

    /// What Space has sent, and the song as it would be if the page were saved.
    fn sent_and_saved(song: &Song, page: &Page) -> [crate::song::Song; 2] {
        let (sent, _) = page.line.as_ref().unwrap().wished().unwrap();
        let edited = song.0.join("edited.song");
        std::fs::write(&edited, page.desk.text()).unwrap();
        let saved = load_song(edited.to_str().unwrap()).unwrap();
        std::fs::remove_file(&edited).unwrap();
        [sent, saved]
    }

    #[test]
    fn space_plays_the_edits_that_are_not_saved() {
        let song = Song::new("unsaved-space");
        let as_read = reel(&load_song(&song.path()).unwrap());
        for follows in [false, true] {
            let mut stage = Stage::new(&song.path());
            let line = Some(Line::idle(follows));
            let mut player = Player::new(song.page_of(device_for(Arc::clone(&stage.tray)), line));
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            sung(&player.page);
            player.press(Modifiers::NONE, Key::Space);
            let [sent, saved] = sent_and_saved(&song, &player.page).map(|song| reel(&song));
            assert!(sent == saved && sent != as_read, "follows: {follows}");
            // An edit that is sung on the way: the engine before has fetched it
            let (from, row) = (player.note(0), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            sung(&player.page);
            stage.play(0.1);
            assert_eq!(stage.waiting(), 0);
            became(&mut player, Ok(()));
            // (with `--watch` the song that plays has its edits from its file)
            assert_eq!(stage.waiting(), if follows { 0 } else { 1 });
        }
    }

    #[test]
    fn with_watch_space_plays_the_song_that_was_saved_last() {
        let song = Song::new("watch-space");
        let mut player = Player::new(song.page_of(device(), Some(Line::idle(true))));
        let theirs = song.text().replace("at=4", "at=8") + "tune lead 3 pitch=E3\n";
        saved_elsewhere(&song, &player.page, &theirs);
        player.frame(vec![]);
        player.press(Modifiers::NONE, Key::Space);
        let (sent, from) = player.page.line.as_ref().unwrap().wished().unwrap();
        assert!(sent.vocals[0].at_beat == 8.0 && reel(&sent) == reel(&load_song(&song.path()).unwrap()));
        assert!((from.unwrap() - (2.0 - BEFORE_BAR_S)).abs() < 1e-6, "{from:?}");
        // Saved here, and edited once more before the saved song is heard
        for (k, save) in [(2, true), (0, false)] {
            let (from, row) = (player.note(k), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            if save {
                player.press(Modifiers::COMMAND, Key::S);
            }
        }
        let on_disk = song.text();
        saved_elsewhere(&song, &player.page, &on_disk);
        player.frame(vec![]);
        assert!(player.page.unsaved() && player.page.ask.is_none());
        sung(&player.page);
        became(&mut player, Ok(()));
        player.press(Modifiers::NONE, Key::Space);
        let [sent, saved] = sent_and_saved(&song, &player.page).map(|song| reel(&song));
        assert!(sent == saved && sent != reel(&load_song(&song.path()).unwrap()));
    }

    #[test]
    fn an_edit_in_a_song_that_space_has_stopped_is_sung_alone() {
        let song = Song::new("stopped");
        for stopped in [false, true] {
            let mut player = Player::new(song.page_of(device(), Some(Line::idle(false))));
            if stopped {
                player.press(Modifiers::NONE, Key::Space);
                player.press(Modifiers::NONE, Key::Space);
                became(&mut player, Ok(()));
            }
            // (G3 is due in two seconds)
            player.page.booth.song_is_at(1.7);
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, row), |_| {});
            assert_eq!(player.page.booth.has_clip(), stopped);
            player.press(Modifiers::COMMAND, Key::Z);
        }
    }

    #[test]
    fn a_page_where_nothing_moves_asks_for_no_frames() {
        let song = Song::new("rest");
        let mut player = Player::new(song.page());
        let at = player.note(0);
        player.frame(vec![Event::PointerMoved(at)]);
        let mut next = Duration::ZERO;
        for _ in 0..50 {
            next = player.frame(vec![]).viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert!(next > Duration::from_secs(1), "the next frame in {:?}", next);
    }

    #[test]
    fn a_note_that_is_only_held_stays_where_it_is() {
        let song = Song::new("hold");
        let mut player = Player::new(song.page());
        let at = player.note(0);
        player.frame(vec![Event::PointerMoved(at)]);
        player.button(at, true);
        player.wait(); // too long for a click
        player.frame(vec![Event::PointerMoved(at + vec2(0.0, 1.0))]);
        assert!(player.page.drag.is_some());
        player.button(at, false);
        assert!(player.edits().is_empty() && player.page.drag.is_none());

        // Escape lets it go where it was
        player.wait();
        player.button(at, true);
        for i in 1..=10 {
            player.frame(vec![Event::PointerMoved(at - vec2(0.0, 10.0 * i as f32))]);
        }
        assert!(player.page.drag.as_ref().unwrap().to.is_some());
        player.press(Modifiers::NONE, Key::Escape);
        player.button(at - vec2(0.0, 100.0), false);
        assert!(player.edits().is_empty(), "{:?}", player.edits());
    }

    #[test]
    fn a_cut_is_made_where_it_is_shown_and_two_clicks_take_things_back() {
        let song = Song::new("cut");
        let before = song.text();
        let mut player = Player::new(song.page());
        let at = player.note(2);
        let lines = |output: &FullOutput| -> Vec<f32> {
            let across = |s: &egui::epaint::ClippedShape| match &s.shape {
                Shape::LineSegment { points, stroke } if stroke.color == WELL_TXT_HOVER => Some(points[0].x),
                _ => None,
            };
            output.shapes.iter().filter_map(across).collect()
        };
        assert!(lines(&player.frame(vec![Event::PointerMoved(at)])).is_empty());
        player.keys = Modifiers::ALT;
        let shown = lines(&player.frame(vec![]));
        assert_eq!(shown.len(), 1, "no line where the cut would be");
        player.click(at);
        player.keys = Modifiers::NONE;
        assert_eq!(player.page.takes[0].plans.len(), 4, "{:?}", player.edits());
        let border = player.view().x(player.page.takes[0].plans[3].out_start);
        assert!((border - shown[0]).abs() < 0.1, "shown at {}, cut at {}", shown[0], border);

        // a piece moved, and put back: the cut stays
        player.wait();
        let (from, row) = (player.note(3), player.view().row);
        player.drag(from, from - vec2(0.0, 3.0 * row), |_| {});
        assert_eq!(player.edits().len(), 2, "{:?}", player.edits());
        player.wait();
        let at = player.note(3);
        player.click(at);
        assert_eq!(player.edits().len(), 2, "one click put it back");
        player.click(at);
        assert_eq!(player.edits().len(), 1, "{:?}", player.edits());

        // and two clicks on the cut
        player.wait();
        let border = pos2(border, player.note(3).y);
        player.click(border);
        player.click(border);
        assert_eq!(player.page.desk.text(), before);
        assert_eq!(player.page.takes[0].plans.len(), 3);
    }

    #[test]
    fn the_note_under_the_pointer_says_its_name() {
        let song = Song::new("name");
        let mut player = Player::new(song.page());
        let name = spoken(player.page.takes[0].plans[0].to);
        assert!(name.starts_with("A3 -3"), "{}", name);
        let said = |player: &mut Player| player.texts().iter().any(|t| t.0 == name);
        assert!(!said(&mut player));
        let at = player.note(0);
        player.frame(vec![Event::PointerMoved(at)]);
        assert!(said(&mut player), "{:?}", player.texts());
        player.frame(vec![Event::PointerMoved(at - vec2(0.0, 80.0))]);
        assert!(!said(&mut player));
        assert_eq!((spoken(6000.0), spoken(5712.0)), ("C4".into(), "A3 +12c".into()));
    }

    #[test]
    fn unsaved_edits_older_than_the_song_are_asked_about() {
        for (answer, back) in [("Bring them back", true), ("Drop them", false)] {
            let song = Song::new(if back { "back" } else { "gone" });
            let beside = song.0.join("a.song.unsaved");
            let mut player = Player::new(song.page());
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, 2.0 * row), |_| {});
            let mine = player.edits();
            player.page.leave().unwrap();
            let old = || std::fs::File::options().write(true).open(&beside).unwrap();
            old().set_modified(std::time::UNIX_EPOCH).unwrap();
            let theirs = song.text().replace("at=4", "at=8");
            std::fs::write(song.path(), &theirs).unwrap();

            // the song is shown as it is, and nothing is edited before the
            // answer
            let mut player = Player::new(song.page());
            assert_eq!(player.page.desk.text(), theirs);
            assert!(player.texts().iter().any(|t| t.0.starts_with("There are unsaved edits")));
            player.drag(from, from - vec2(0.0, 2.0 * row), |page| assert!(page.drag.is_none()));
            assert!(player.edits().is_empty() && beside.exists());

            player.wait();
            player.click_on(answer);
            assert_eq!(song.text(), theirs, "written without being saved");
            assert_eq!(player.page.takes[0].own[2], back);
            if back {
                assert_eq!(player.edits(), mine);
                assert!(player.page.desk.unsaved());
                player.press(Modifiers::COMMAND, Key::Z);
            }
            assert_eq!(player.page.desk.text(), theirs);
            assert!(!beside.exists());
        }
    }

    #[test]
    fn a_black_keys_row_is_named_while_a_note_is_in_it() {
        let song = Song::new("black");
        let mut player = Player::new(song.page());
        let named = |player: &mut Player| {
            player.texts().iter().any(|t| t.0 == "A#3" && t.1.right() < NAMES_W)
        };
        assert!(!named(&mut player));
        let (from, row) = (player.note(0), player.view().row);
        player.drag(from, from - vec2(0.0, row), |_| {});
        assert!(named(&mut player), "{:?}", player.edits());
        player.press(Modifiers::COMMAND, Key::Z);
        assert!(!named(&mut player));
    }

    #[test]
    fn a_file_changed_elsewhere_is_asked_about() {
        for (answer, kept) in [("Keep my edits", true), ("Take the file as it is", false)] {
            let song = Song::new(if kept { "mine" } else { "theirs" });
            let mut player = Player::new(song.page());
            let (from, row) = (player.note(2), player.view().row);
            player.drag(from, from - vec2(0.0, 2.0 * row), |_| {});
            let mine = player.edits();
            assert_eq!(mine.len(), 1);
            let theirs = format!("# another hand\n{}", song.text()).replace("at=4", "at=8");
            std::fs::write(song.path(), &theirs).unwrap();
            player.press(Modifiers::COMMAND, Key::S);
            assert_eq!(song.text(), theirs, "written over");
            // nothing is edited until it is answered
            player.wait();
            player.drag(from, from + vec2(0.0, 2.0 * row), |page| assert!(page.drag.is_none()));

            player.wait();
            player.click_on(answer);
            player.read();
            let take = &player.page.takes[0];
            assert_eq!(take.vocal.at_beat, 8.0);
            assert!(!player.page.desk.unsaved());
            // the song that plays has the take elsewhere
            assert!(take.deck.is_none() && player.page.said.starts_with("The song plays on as it was"));
            if kept {
                assert_eq!(song.text(), format!("{}{}\n", theirs, mine[0]));
                assert!(take.own[2]);
            } else {
                assert_eq!(song.text(), theirs);
                assert!(!take.own[2]);
            }
        }
    }

    #[test]
    fn the_wheel_moves_the_page_and_stops_at_its_ends() {
        let song = Song::new("wheel");
        let mut player = Player::new(song.page());
        let at = player.note(1);
        player.frame(vec![Event::PointerMoved(at)]);
        // pinched open where the pointer is: that second stays under it
        let before = player.view();
        player.frame(vec![Event::Zoom(3.0)]);
        let zoomed = player.view();
        assert!((zoomed.zoom / before.zoom - 3.0).abs() < 1e-3);
        assert!((zoomed.secs(at.x) - before.secs(at.x)).abs() < 1e-3);
        for (delta, end) in [(-9000.0, 1), (9000.0, 0)] {
            let unit = egui::MouseWheelUnit::Point;
            let (delta, modifiers) = (vec2(delta, 0.0), Modifiers::NONE);
            player.frame(vec![Event::MouseWheel { unit, delta, modifiers }]);
            for _ in 0..100 {
                player.frame(vec![]);
            }
            let (view, ends) = (player.view(), player.page.takes[0].ends());
            let edge = [view.secs(view.field.left()), view.secs(view.field.right())][end];
            assert!((edge - [ends.0, ends.1][end]).abs() < 1e-3, "stops at {} of {:?}", edge, ends);
        }
    }
}
