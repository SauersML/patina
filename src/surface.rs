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
//   a letter                             says what you would like there (surface/say.rs)
//   Enter                                what the words say: puts in what was set aside,
//                                        or throws back what can't be read with the rest
//
// What stands here is the song's text (hand.rs), and nothing is kept beside it. A note
// that is let go is in its file at once (surface/runner.rs brings it there), and the song
// that plays goes on with it (`Line::say`, watch.rs). A note that is written once and plays
// eight times moves in all eight places.
//
// What others do is seen too (surface/others.rs shows who did what): it glows, and cools
// down in a minute. It moves nothing that is yours: not the place you look at, not what
// you hear alone, and not the note in your hand. That one counts from the song as it was
// when you took it, and whether it still fits is said when you let it go.

mod band;
mod errand;
mod others;
mod paint;
mod runner;
mod say;
mod sing;

use crate::hand::{Edit, Hand, Splice};
use crate::live::wish::sounds_same;
use crate::live::Aside;
use crate::metal::lerp;
use crate::panel::{TXT, TXT_LOW};
use crate::sing::leave;
use crate::song::places::Step;
use crate::song::Song;
use crate::tune::booth::Booth;
use crate::tune::roll::{space_struck, Course, BEFORE_BAR_S};
use crate::watch::Line;
use band::{notes_of, Band, Body, Score};
use errand::{Came, Errand, Version};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Mesh, Modifiers, Painter, Pos2, Rect, Sense, Shape,
    Stroke, TextureId,
};
use others::Others;
use paint::{blend, Edges, Extent, Lamp, Light, View, BRASS, LEFT, OVER, REST, SOUND, UNDER};
use parking_lot::Mutex;
use runner::Runner;
use say::Say;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
/// How fast the view goes where a wheel sends it, and to the next page, in 1/s: most of the
/// way is done after four of these times.
const FOLLOWS: f64 = 24.0;
const TURNS: f64 = 16.0;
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
    /// The song as it was when the hand took it, the lane it was in there, and itself.
    /// The pull counts from that, whatever others do meanwhile.
    of: Version,
    then: usize,
    was: Body,
    /// In the song as it is now: its track and that one's lane, its place on the band (a
    /// new one's: where it will be; none: it is the band's edge), and its step. No step:
    /// somebody else has changed it, and what the hand holds lies there by itself.
    track: String,
    lane: usize,
    body: Option<usize>,
    here: Option<usize>,
    from: Pos2,
    /// Which way it is pulled. Not said yet while the hand is still.
    pull: Option<Pull>,
    edit: Option<Edit>,
    /// The band as it would be. The page draws that itself: the text is asked once,
    /// when the note is let go.
    now: Option<Band>,
}

impl Drag {
    /// Its band: the one that is there, or if that is gone the one it was taken from.
    fn band<'a>(&'a self, score: &'a Score) -> &'a Band {
        let there = score.bands.get(self.lane).filter(|band| band.name == self.track);
        there.unwrap_or(&self.of.score.bands[self.then])
    }
}

/// Something on its way: it sets off softly and comes to rest softly, and is there at the
/// same moment however often it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glide {
    left: f64,
    speed: f64,
}

impl Glide {
    /// How far it goes in the next `dt` seconds. What is less than `least` is no way.
    fn go(&mut self, dt: f64, soon: f64, least: f64) -> f64 {
        let Glide { left, speed } = *self;
        if left.abs() < least && speed.abs() < least * soon {
            *self = Glide::default();
            return left;
        }
        let (pull, fades) = (soon * left - speed, (-soon * dt).exp());
        *self = Glide { left: (left + pull * dt) * fades, speed: (speed + soon * pull * dt) * fades };
        left - self.left
    }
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

/// The step of `hand` that plays the same on this channel: the same notes, or the same
/// rest.
fn same(step: &Step, channel: u16, hand: &Hand) -> Option<usize> {
    let mine = sign(step).map(|sign| (channel, sign.1, sign.2, sign.3, sign.4));
    let is_it = |s: &Step| match &mine {
        Some(mine) => sign(s).as_ref() == Some(mine),
        None => (s.channel, s.beat, s.end) == (channel, step.beat, step.end) && s.what == step.what,
    };
    hand.steps.iter().position(is_it)
}

/// The channel that each one's track has in the song as it `is`: a track that somebody
/// puts in front of the others moves theirs.
fn same_tracks(was: &Song, is: &Song) -> impl Fn(u16) -> u16 {
    let to = |track: &(String, u16)| Some((track.1, is.tracks.iter().find(|t| t.0 == track.0)?.1));
    let moved: HashMap<u16, u16> = was.tracks.iter().filter_map(to).collect();
    move |channel| moved.get(&channel).copied().unwrap_or(channel)
}

/// Something new, for how many seconds it has been in view, and whose it is.
struct Glow {
    age: f32,
    who: Arc<str>,
    yours: bool,
    /// The beat where it was before others pushed it along.
    from: Option<f64>,
}

impl Glow {
    /// How much is left of a light that is down to a third after so many seconds.
    fn left(&self, third: f32) -> f32 {
        (-1.1 * self.age / third).exp()
    }
}

/// The lanes in view as they were painted last.
struct Pictures {
    of: View,
    lanes: Vec<Option<Painted>>,
}

impl Pictures {
    fn edges(&self, lane: usize) -> Option<&Edges> {
        Some(&self.lanes.get(lane)?.as_ref()?.edges)
    }
}

/// A lane's copper and the notes on it, and what they were painted from: as long as that is
/// what is there, they stay. A hand's light isn't in them, it comes over them (`paint::lit`).
struct Painted {
    of: Band,
    touch: Touch,
    edges: Edges,
    copper: Arc<Mesh>,
    notes: Arc<Mesh>,
    /// When the notes were painted, and whether one of them was still changing its colour.
    at: Instant,
    cooling: bool,
}

/// What a hand does to the notes of a lane: the one it holds isn't among them, and some move
/// along with that.
#[derive(Default, PartialEq)]
struct Touch {
    holds: Option<usize>,
    along: Vec<usize>,
}

/// A lane that has to be painted anew, and what of its last picture is still right.
struct Anew<'a> {
    lane: usize,
    band: &'a Band,
    touch: Touch,
    cooling: bool,
    was: Option<Painted>,
}

/// So many lanes are painted at once at most: the sound needs the other cores.
const AT_ONCE: usize = 4;

/// What the lanes are painted from. Several threads read it at once.
struct Ink<'a> {
    hand: &'a Hand,
    score: &'a Score,
    glow: &'a HashMap<Sign, Glow>,
    others: &'a Others,
}

impl Ink<'_> {
    /// A note as it lies on its band. A hit fades before it gets to the names of the
    /// rows at the left edge.
    fn form(&self, view: &View, band: &Band, lane: usize, b: &Body) -> paint::Form {
        let mut form = view.form(band, lane, b, self.score);
        if band.drums {
            let clear = ((form.left() - view.field.left() - ROW_NAMES) / 12.0).clamp(0.0, 1.0);
            let there = 1.0 - rows_show(view) * (1.0 - clear);
            form.rows.iter_mut().for_each(|row| row[2] *= there);
        }
        form
    }

    fn glow(&self, step: usize) -> Option<&Glow> {
        if self.glow.is_empty() {
            return None;
        }
        self.glow.get(&sign(&self.hand.steps[step])?)
    }

    /// A note's metal while nobody holds it: what is new cools down to the others'.
    fn metal(&self, step: usize) -> [crate::metal::Rgb; 3] {
        self.glow(step).map_or(blend(REST, REST, 0.0), |glow| {
            blend(REST, if glow.yours { BRASS } else { self.others.color(&glow.who).metal }, glow.left(COLOR_S))
        })
    }

    fn paint_lane(&self, view: &View, Anew { lane, band, touch, cooling, was }: Anew) -> Painted {
        let light = Light { screen: view.field, lamps: &[] };
        let (of, edges, copper) = match was {
            Some(was) => (was.of, was.edges, was.copper),
            None => {
                let (edges, mut mesh) = (Edges::of(view, band, lane), Mesh::default());
                paint::band(&mut mesh, view, &light, &edges, lane);
                (band.clone(), edges, Arc::new(mesh))
            }
        };
        let notes = Arc::new(self.paint_notes(view, &light, lane, band, &touch));
        Painted { of, touch, edges, copper, notes, at: Instant::now(), cooling }
    }

    /// A lane's notes. (The one in the hand comes later.)
    fn paint_notes(&self, view: &View, light: &Light, lane: usize, band: &Band, touch: &Touch) -> Mesh {
        let mut mesh = Mesh::default();
        // (where each drum was drawn last, and how hard it was)
        let mut last: HashMap<i64, (f32, f32)> = HashMap::new();
        for (i, b) in band.bodies.iter().enumerate() {
            let (left, right) = (view.x(b.beat), view.x(b.end));
            if right < view.field.left() - 60.0 || left > view.field.right() || b.end <= b.beat {
                continue;
            }
            if touch.holds == Some(i) {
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
            if touch.along.binary_search(&i).is_ok() {
                metal = blend(REST, BRASS, 0.55);
            } else if let Some(glow) = glow {
                let color = if glow.yours { 0xFFD98A } else { self.others.color(&glow.who).light };
                if let Some(from) = glow.from {
                    paint::wake(&mut mesh, view, &form, from, color, 0.45 * glow.left(COLOR_S));
                }
                paint::halo(&mut mesh, &form, color, 5.0 + 13.0 * view.z, 0.5 * glow.left(HALO_S));
            }
            paint::note(&mut mesh, view, light, &form, metal);
        }
        mesh
    }
}

/// A beat, a track and a height on it.
type Spot = (f64, String, f64);

/// Words beside a note: why it can't move, or what moves with it.
struct Said {
    text: String,
    /// Where they belong; None: to all of the song.
    at: Option<Spot>,
}

pub struct Page {
    /// Brings the hand's changes into the song, and what others have done here.
    runner: Runner,
    /// For each errand of the hand that is out: where words about it belong.
    spots: VecDeque<Option<Spot>>,
    /// The version that is drawn: its number, its text, and what that looks like.
    version: usize,
    hand: Arc<Hand>,
    score: Arc<Score>,
    booth: Arc<Booth>,
    /// To the song that plays, or stands still.
    line: Line,
    /// The song that is heard, and the one that the thread got last.
    heard: Arc<Score>,
    sent: Arc<Score>,
    /// What the sizes are for. How close one is: 0 with all of that in view. And what is
    /// still to go: closer, and along the song in beats.
    extent: Extent,
    closer: f64,
    nearer: Glide,
    along: Glide,
    /// The beat at the left edge, and the middle of the upper lane.
    from: f64,
    top: f32,
    /// How it was seen last: it stays so until somebody looks elsewhere or the window has
    /// another size. And so far the song may lie from its middle, because others have
    /// made it higher.
    seen: Option<View>,
    loose: f32,
    /// Where the pointer was last.
    pointed: Option<Pos2>,
    goal: Option<Goal>,
    drag: Option<Drag>,
    /// What the hand has let go of, until it is in the song.
    landing: Option<Drag>,
    said: Option<Said>,
    /// There is a text that can't be read, in the file or because two changes don't go
    /// together, and what was there before it stays. Or the song isn't in its file, or
    /// the others don't hear what is done here.
    broken: Option<String>,
    /// The last of two changes that don't go together: taken back, the rest can be read.
    torn: Option<usize>,
    glow: HashMap<Sign, Glow>,
    /// What didn't fit, and who is there.
    aside: Vec<Aside>,
    here: Vec<String>,
    others: Others,
    saying: Say,
    /// The thread has a text that it hasn't answered for.
    told: bool,
    /// What Space has made of the song: it plays `From` a beat, since then, or it is
    /// `Silent`, as at first. And what Space has asked for since.
    course: Course,
    since: Instant,
    coming: Option<Course>,
    /// The tracks that are heard alone. None: all of them, and so it is while none of
    /// them is there.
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
    /// (the Mac app doesn't, for now)
    can_listen: bool,
    pictures: Option<Pictures>,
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
        let path = Path::new(path);
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("song")) {
            return Err(format!("{}: only a .song has a text that a hand could change", path.display()));
        }
        let (runner, came) = Runner::open(path)?;
        let Version { number, hand, score } = came.now;
        let others = Others::new(runner.me(), &came.aside, &hand, &score);
        let mut page = Page {
            runner,
            spots: VecDeque::new(),
            version: number,
            hand,
            booth,
            line,
            heard: Arc::clone(&score),
            sent: Arc::clone(&score),
            extent: Extent::of(&score),
            score,
            closer: 0.0,
            nearer: Glide::default(),
            along: Glide::default(),
            from: f64::NEG_INFINITY, // (from the left margin on, once there is a window)
            top: 0.0,
            seen: None,
            loose: 0.0,
            pointed: None,
            goal: None,
            drag: None,
            landing: None,
            said: None,
            broken: None,
            torn: None,
            glow: HashMap::new(),
            aside: came.aside,
            here: came.here,
            others,
            saying: Say::default(),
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
            can_listen: leave::can_listen(),
            pictures: None,
        };
        page.heard_wishes(&came.changes);
        Ok(page)
    }

    /// As the Mac app has it for now, which can't listen: a picture for everybody
    /// doesn't promise singing.
    pub fn deaf(mut self) -> Self {
        self.can_listen = false;
        self
    }

    /// The sound comes from another device now.
    pub fn move_to(&mut self, booth: Arc<Booth>) {
        self.booth = booth;
    }

    /// The key that the hand holds down, to be heard: its channel, and how hard.
    /// (A note that is pulled in time would sound on and on.)
    pub fn finger(&self) -> Option<(u16, u8, f32)> {
        let drag = self.drag.as_ref().filter(|d| !matches!(d.pull, Some(Pull::Later | Pull::Longer)))?;
        let band = drag.now.as_ref().unwrap_or(drag.band(&self.score));
        let body = band.bodies.get(drag.body?)?;
        Some((self.line.channel(band.channel), body.key?.round().clamp(0.0, 127.0) as u8, body.vel))
    }

    /// What is out of the metal: in the hand, or let go just now.
    fn held(&self) -> Option<&Drag> {
        self.drag.as_ref().or(self.landing.as_ref())
    }

    // ---- everybody's song

    /// See what has come: the hand's own changes, and what others did.
    pub fn keep_up(&mut self) {
        while let Some(came) = self.runner.came() {
            self.takes(came);
        }
        // (a file that can't be read rings too, and is no new version)
        if !self.runner.is_out() && self.runner.rang() {
            self.runner.send(Errand::Look);
        }
    }

    /// The same, and wait for what is still on its way.
    fn settle(&mut self) {
        while let Some(came) = self.runner.comes() {
            self.takes(came);
        }
    }

    /// The song as it is drawn now.
    fn now_drawn(&self) -> Version {
        Version { number: self.version, hand: Arc::clone(&self.hand), score: Arc::clone(&self.score) }
    }

    /// An errand of the hand's own. Words about it belong to `spot`.
    fn errand(&mut self, errand: Errand, spot: Option<Spot>) {
        self.said = None;
        self.spots.push_back(spot);
        self.runner.send(errand);
    }

    /// Put these characters into the text as it is drawn now.
    fn change(&mut self, splices: Vec<Splice>) {
        self.errand(Errand::Splices { of: self.now_drawn(), splices }, None);
    }

    /// Once more what was set aside, over what stands there now.
    fn again(&mut self, edit: usize) {
        let spot = self.aside.iter().find(|aside| aside.edit == edit).and_then(|aside| self.spot(&aside.at));
        self.errand(Errand::Again(edit), spot);
    }

    /// Put back what stood there before this change, whoever made it.
    fn take_back(&mut self, edit: usize) {
        self.errand(Errand::TakeBack(edit), None);
    }

    fn takes(&mut self, came: Came) {
        (self.broken, self.torn) = (came.broken, came.torn);
        (self.aside, self.here) = (came.aside, came.here);
        if came.landed {
            self.landing = None;
        }
        self.has(came.now);
        self.glow.extend(came.fresh);
        self.others_did(&came.changes);
        if let Some((by, at)) = came.stays {
            self.others.stays(&by, at, &self.hand, &self.score);
        }
        if let Some((is_new, missed)) = came.missed {
            self.others.stand_by(&missed, is_new, &self.hand, &self.score);
        }
        self.heard_wishes(&came.changes);
        if let Some(lost) = came.lost {
            self.remark(&lost, None);
        }
        let Some(said) = came.said else { return };
        let spot = self.spots.pop_front().flatten();
        match said {
            Ok(None) => {}
            Ok(Some(also)) => self.remark(&also, spot),
            Err(why) => self.remark(&why, spot),
        }
    }

    /// The text is another one now. The surface stays where it is.
    fn has(&mut self, now: Version) {
        self.version = now.number;
        if Arc::ptr_eq(&now.hand, &self.hand) {
            return;
        }
        let was = std::mem::replace(&mut self.score, now.score);
        let before = std::mem::replace(&mut self.hand, now.hand);
        self.goal = None;
        if was.time != self.score.time {
            self.pictures = None; // (a note's shape has the tempo in it)
        }
        self.stay(&was);
        let channel = same_tracks(&before.song, &self.hand.song);
        let glow = std::mem::take(&mut self.glow).into_iter();
        self.glow = glow.map(|(sign, glow)| ((channel(sign.0), sign.1, sign.2, sign.3, sign.4), glow)).collect();
        if let Some(mut drag) = self.drag.take() {
            self.find_again(&mut drag);
            self.drag = Some(drag);
        }
        if let Some(mut drag) = self.landing.take() {
            self.find_again(&mut drag);
            self.landing = Some(drag);
        }
        // (a wish is only a comment, and what plays goes on)
        if !sounds_same(&before.text, &self.hand.text) {
            self.say();
        }
    }

    /// A lane that is new comes in beside the others: the one that the hand or the pointer
    /// is on stays where it is.
    fn stay(&mut self, was: &Score) {
        let Some(view) = self.seen else { return };
        let high = self.pointed.map_or(view.field.center().y, |at| at.y);
        let mine = self.held().map_or(view.lane_at(high, was), |drag| drag.lane);
        let now = |band: &Band| self.score.bands.iter().position(|b| b.name == band.name);
        let stays = was.bands.iter().enumerate().filter_map(|(lane, band)| Some((lane, now(band)?)));
        if let Some((lane, now)) = stays.min_by_key(|(lane, _)| lane.abs_diff(mine)) {
            self.top += (lane as f32 - now as f32) * view.lane;
        }
        self.loose = (self.top - view.rest(&self.score)).abs();
    }

    /// Where the thing in the hand is in the song as it is now.
    fn find_again(&self, drag: &mut Drag) {
        let bands = &self.score.bands;
        let lane = bands.iter().position(|band| band.name == drag.track);
        drag.lane = lane.unwrap_or(drag.lane.min(bands.len().saturating_sub(1)));
        let channel = lane.map(|lane| bands[lane].channel);
        let step = &drag.of.hand.steps[drag.was.step];
        // (a band's edge is there as long as its track plays a note)
        let any = |channel| self.hand.steps.iter().position(|s| s.channel == channel && notes_of(s).is_some());
        drag.here = channel.and_then(|channel| {
            same(step, channel, &self.hand).or_else(|| any(channel).filter(|_| drag.pull == Some(Pull::Track)))
        });
        self.lay(drag);
    }

    /// The note that these characters are, or the first one after them.
    fn spot(&self, at: &Range<usize>) -> Option<Spot> {
        let bodies = self.score.bands.iter().flat_map(|band| band.bodies.iter().map(move |body| (band, body)));
        let after = bodies.filter(|(_, body)| self.hand.steps[body.step].place.to > at.start);
        let (band, body) = after.min_by_key(|(_, body)| self.hand.steps[body.step].place.from)?;
        Some((body.beat, band.name.clone(), body.high))
    }

    /// The song that plays goes on with the text as it is. (One that stands still gets
    /// it from Space.)
    fn say(&mut self) {
        let Course::From { beat, .. } = self.coming.unwrap_or(self.course) else { return };
        let from = self.coming.map(|_| (self.score.time.secs(beat) - BEFORE_BAR_S).max(0.0));
        self.line.say(self.hand.text.clone(), from);
        self.sent = Arc::clone(&self.score);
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
            self.sent = Arc::clone(&self.score);
            // (the hand's song has no tuned vocals that a copy would have to leave out)
            self.line.play(self.hand.song.clone(), None);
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
        self.sent = Arc::clone(&self.score);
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
                self.heard = Arc::clone(&self.sent);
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

    fn remark(&mut self, text: &str, at: Option<Spot>) {
        // (the hand counts lines, and here is the note itself)
        let text = match text.split_once(": ") {
            Some((line, why)) if line.starts_with("line ") => why,
            _ => text,
        };
        self.said = Some(Said { text: sentence(text), at });
    }

    // ---- the hand

    /// The song, on this plate.
    pub fn show(&mut self, ui: &mut egui::Ui, plate: Option<TextureId>) {
        let field = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(field, Sense::click_and_drag());
        if let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|at| field.contains(*at)) {
            self.pointed = Some(at);
        }
        self.runner.wakes(ui.ctx());
        // (the hand takes the next note from the song that has the last one)
        if self.landing.is_some() && ui.input(|i| i.pointer.primary_pressed()) {
            self.settle();
        }
        self.touched |= ui.input(|i| i.events.iter().any(is_a_touch));
        self.hear();
        let view = self.look_around(ui, &response);
        self.sing(ui, &response, &view);
        let free = self.drag.is_none();
        let words = free || self.saying.is_typing();
        if !(words && self.say_keys(ui, &view)) && !(free && self.others_keys(ui)) {
            self.space(ui, &view);
            self.keys(ui);
        }
        self.pull(ui, &response, &view);
        self.draw(ui, &view, response.hover_pos(), plate);
    }

    fn view(&self, field: Rect, px: f32) -> View {
        let mut view = View::new(field, self.extent, self.closer, px);
        match &self.seen {
            Some(seen) if seen.field == field => (view.from, view.top) = (self.from, self.top),
            _ => view.go(self.from, self.top, self.loose, &self.score),
        }
        view
    }

    /// Somebody goes closer or further away: from now on the sizes are for the song as it
    /// has become. A beat stays as wide as it is.
    fn measure(&mut self) {
        let extent = Extent::of(&self.score);
        self.closer += (extent.end / self.extent.end).ln();
        self.extent = extent;
        self.loose *= 0.7;
    }

    /// A wheel goes closer, to where the pointer is, and so do two fingers apart; two
    /// fingers along go elsewhere.
    fn look_around(&mut self, ui: &egui::Ui, response: &egui::Response) -> View {
        let (field, px) = (response.rect, 1.0 / ui.ctx().pixels_per_point());
        let mut view = self.view(field, px);
        let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
        // (whoever holds a note wants it to stay)
        if self.drag.is_some() {
            (self.nearer, self.along) = Default::default();
        }
        let on = self.along.go(dt, TURNS, 0.3 / view.zoom);
        if on != 0.0 {
            let to = view.from + on;
            view.go(to, view.top, self.loose, &self.score);
            if view.from != to {
                self.along = Glide::default();
            }
            self.goal = None;
            ui.ctx().request_repaint();
        }
        (self.from, self.top, self.seen) = (view.from, view.top, Some(view));
        let Some(at) = response.hover_pos().or(self.pointed).filter(|_| self.drag.is_none()) else { return view };
        let (mut closer, mut notches) = (0.0, 0.0);
        let mut along = vec2(0.0, 0.0);
        if response.contains_pointer() {
            ui.input(|i| {
                for event in &i.events {
                    let egui::Event::MouseWheel { unit, delta, modifiers } = event else { continue };
                    match unit {
                        // (egui makes a zoom of these)
                        _ if modifiers.command || modifiers.ctrl => {}
                        egui::MouseWheelUnit::Point => along += *delta,
                        _ if modifiers.shift => self.along.left -= (delta.x + delta.y) as f64 * 60.0 / view.zoom,
                        _ => notches += NOTCH * delta.y as f64,
                    }
                }
                closer = (i.zoom_delta() as f64).ln();
            });
        }
        if closer != 0.0 || notches != 0.0 || self.nearer != Glide::default() {
            self.measure();
        }
        // (nothing piles up behind the closest and the farthest)
        let (was, closest) = (self.closer, paint::closest(field, self.extent.end));
        self.nearer.left = (self.nearer.left + notches).clamp(-was, (closest - was).max(-was));
        let to = was + closer + self.nearer.go(dt, FOLLOWS, 0.0005);
        self.closer = to.clamp(0.0, closest);
        if self.closer != to {
            self.nearer = Glide::default();
        }
        if self.nearer != Glide::default() || self.along != Glide::default() {
            ui.ctx().request_repaint();
        }
        // (the hand comes before the line that plays)
        if notches != 0.0 || along != vec2(0.0, 0.0) {
            self.along = Glide::default();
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
        view = View::new(field, self.extent, self.closer, px);
        let high = match (goal.note, self.score.bands.get(goal.lane)) {
            (Some(i), Some(band)) => view.y(band, goal.lane, &band.bodies[i]),
            _ => view.lane_y(goal.lane) + goal.under * view.semi,
        };
        let from = goal.beat - ((at.x - field.left() + along.x) as f64) / view.zoom;
        view.go(from, at.y + along.y - high, self.loose, &self.score);
        (self.from, self.top, self.seen) = (view.from, view.top, Some(view));
        view
    }

    fn keys(&mut self, ui: &egui::Ui) {
        let (redo, undo) = ui.input_mut(|i| {
            // (Cmd-Z would take Shift-Cmd-Z too)
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            (redo, i.consume_key(Modifiers::COMMAND, Key::Z))
        });
        if self.drag.is_none() && (redo || undo) {
            self.errand(if redo { Errand::Redo } else { Errand::Undo }, None);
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
            self.drag = press.filter(|at| at.y > view.edge() && !self.saying.is_at(*at)).and_then(|at| self.taken(view, at));
            self.runner.holds(self.drag.as_ref().map(|drag| drag.track.as_str()));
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
        if self.drag.is_none() {
            self.runner.holds(None);
        }
    }

    /// What a hand takes at `at`: a note, a band's edge, or a rest.
    fn taken(&self, view: &View, at: Pos2) -> Option<Drag> {
        let drag = |lane: usize, body, was: Body, pull| Drag {
            of: self.now_drawn(),
            then: lane,
            here: Some(was.step),
            was,
            track: self.score.bands[lane].name.clone(),
            lane,
            body,
            from: at,
            pull,
            edit: None,
            now: None,
        };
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
        let known = self.pictures.as_ref().filter(|pictures| pictures.of == *view);
        let known = known.and_then(|pictures| Some(pictures.edges(lane)?.at(view, at.x)));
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
        // (what it was when it was taken counts, and what is beside it there)
        let (hand, band) = (&drag.of.hand, drag.band(&self.score));
        let (before, behind) = room(hand, drag.was.step);
        let edit = match pull {
            Pull::Pitch => {
                // (a drum's rows are not semitones, and it says why it can't move)
                let semi = if band.drums { view.semi } else { view.semi_of(band) };
                let by = (-way.y / semi).round() as i32;
                (by != 0).then_some(Edit::Pitch { note: drag.was.note, by })
            }
            Pull::Later => Some(beats.clamp(-before, behind)).filter(|b| *b != 0.0).map(Edit::Later),
            Pull::Longer => {
                let step = &hand.steps[drag.was.step];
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
                let rest = &hand.steps[drag.was.step];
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
                let was = hand.level(hand.steps[drag.was.step].part).unwrap_or(1.0);
                let to = (was * (half - way.y).max(0.0) / half).min(4.0);
                let to = (to * 100.0).round() / 100.0;
                (to != was).then_some(Edit::Level(to))
            }
        };
        if edit != drag.edit {
            drag.edit = edit;
            self.lay(drag);
        }
    }

    /// Lay what the hand holds into the song as it is now.
    fn lay(&self, drag: &mut Drag) {
        let there = self.score.bands.get(drag.lane).filter(|band| band.name == drag.track);
        if let (Some(step), Some(band)) = (drag.here, there) {
            drag.now = drag.edit.map(|edit| self.with(band, step, edit));
            drag.body = match drag.pull {
                Some(Pull::Track) => None,
                Some(Pull::New) => {
                    // (they come behind all others, one for each round of a repeat)
                    let round = self.hand.copies(step).iter().position(|k| *k == step);
                    round.map(|round| band.bodies.len() + round)
                }
                _ => band.bodies.iter().position(|b| b.step == step && b.note == drag.was.note),
            };
            return;
        }
        // Somebody has changed it: theirs lies there, and the hand still has its own
        let mut band = there.cloned().unwrap_or_else(|| {
            let mut band = drag.of.score.bands[drag.then].clone();
            band.bodies.clear();
            band
        });
        (drag.now, drag.body) = (None, None);
        if drag.pull != Some(Pull::Track) {
            let mut mine = Body { step: usize::MAX, ..drag.was.clone() };
            if let Some(edit) = drag.edit {
                bend(&mut mine, edit, drag.was.note, band.drums);
            }
            drag.body = Some(band.bodies.len());
            band.bodies.push(mine);
            band.gather();
        }
        band.flow(&self.score.time);
        drag.now = Some(band);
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
        let drums = band.drums;
        for b in band.bodies.iter_mut().filter(|b| steps[b.step].place == place) {
            if let Edit::Pitch { note, .. } = edit {
                bend(b, edit, note, drums);
            } else if !matches!(edit, Edit::Note { .. }) {
                bend(b, edit, b.note, drums);
            }
        }
        band.gather();
        band.flow(&self.score.time);
        band
    }

    /// The change goes to everybody. Until it is in the song, the note stays where the
    /// hand has put it.
    fn let_go(&mut self, drag: Drag) {
        let Some(edit) = drag.edit else { return };
        let spot = Some((drag.was.beat, drag.track.clone(), drag.was.high));
        self.errand(Errand::Edit { of: drag.of.clone(), step: drag.was.step, edit }, spot);
        self.landing = Some(drag);
    }

    // ---- the drawing

    fn draw(&mut self, ui: &egui::Ui, view: &View, pointer: Option<Pos2>, plate: Option<TextureId>) {
        let painter = ui.painter_at(view.field);
        if let Some(plate) = plate {
            painter.add(Shape::mesh(paint::plate(plate, view.field)));
        }
        // (the song that is heard may have another tempo than the text that is on its way)
        let now = self.now().map(|secs| self.heard.time.beat(secs));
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

        let cools = self.cool(ui, view);
        let pictures = self.paint(view, &cools);
        let lanes = || pictures.lanes.iter().flatten();
        for mesh in lanes().map(|lane| &lane.copper).chain(lanes().map(|lane| &lane.notes)) {
            painter.add(Shape::mesh(paint::lit(mesh, &light)));
        }

        let mut over = Mesh::default();
        if let Some(now) = now {
            self.draw_now(&mut over, view, &light, now);
        }
        let front = self.front(view, pointer);
        let quiet = self.held().is_none();
        if let Some((lane, i)) = front.filter(|_| quiet && view.note > HINTED) {
            let band = &self.score.bands[lane];
            let b = &band.bodies[i];
            let sounds = now.is_some_and(|now| self.sounds(b, now));
            let metal = if sounds { blend(SOUND, SOUND, 0.0) } else { self.ink().metal(b.step) };
            paint::note(&mut over, view, &light, &view.form(band, lane, b, &self.score), metal);
        }
        painter.add(Shape::mesh(over));
        self.draw_hand(&painter, view);
        self.draw_voice(&painter, view, now);
        self.draw_names(&painter, view, front, &pictures);
        self.pictures = Some(pictures);
        if let Some(plate) = plate {
            painter.add(Shape::mesh(paint::upper_edge(plate, view.field)));
        }
        self.draw_parts(&painter, view);
        self.draw_said(&painter, view);
        self.draw_space(&painter, view);
        self.draw_say(&painter, view);
        self.draw_others(&painter, view);
        self.point(ui, view, pointer);

        let moves = now != self.played;
        self.played = now;
        if moves || self.told || !quiet || self.is_sung_to() {
            // (egui's own clock wakes the window once a second at the latest)
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if !cools.is_empty() {
            ui.ctx().request_repaint_after(COOLS_EVERY);
        }
    }

    /// What is new gets older while it is in view, and only then: whoever was away finds
    /// it as it was. The lanes in which something in view still changes its colour.
    fn cool(&mut self, ui: &egui::Ui, view: &View) -> HashSet<usize> {
        let (dt, looks) = ui.input(|i| (i.unstable_dt.clamp(0.0, 1.0), i.focused));
        let (from, to) = (view.from, view.beat(view.field.right()));
        let bands = &self.score.bands;
        let mut cools = HashSet::new();
        self.glow.retain(|sign, glow| {
            let lane = bands.iter().position(|b| b.channel == sign.0);
            let lane = lane.filter(|lane| view.field.y_range().contains(view.lane_y(*lane)));
            if let Some(lane) = lane.filter(|_| (from..to).contains(&(sign.1 as f64 * 1e-4))) {
                cools.insert(lane);
                glow.age += if looks { dt } else { 0.0 };
            }
            glow.age < COLD_S
        });
        cools
    }

    /// The line stays in view while the song plays, if it was in view.
    fn run_along(&mut self, view: &View, now: Option<f64>) {
        let (Some(now), Some(before)) = (now, self.played) else { return };
        let right = view.beat(view.field.right() - 24.0);
        let goes_on = before < right && now >= right && now - before < 2.0;
        // (or a round is over, and the next one begins)
        let begins = self.hand.song.clock.round.is_some() && (view.from..right).contains(&before) && now < view.from;
        if self.drag.is_none() && (goes_on || begins) && self.closer > 0.0 {
            let mut there = *view;
            there.go(now - LEFT as f64 / view.zoom, self.top, self.loose, &self.score);
            self.along.left = there.from - self.from;
        }
    }

    /// The band of a lane, as it is or as the hand would have it.
    fn band(&self, lane: usize) -> &Band {
        let held = self.held().filter(|drag| drag.lane == lane && drag.track == self.score.bands[lane].name);
        held.and_then(|drag| drag.now.as_ref()).unwrap_or(&self.score.bands[lane])
    }

    /// The note in the hand, as it is drawn now.
    fn in_hand(&self, view: &View) -> Option<paint::Form> {
        let drag = self.held()?;
        let band = drag.now.as_ref().unwrap_or(drag.band(&self.score));
        Some(view.form(band, drag.lane, band.bodies.get(drag.body?)?, &self.score))
    }

    fn ink(&self) -> Ink<'_> {
        Ink { hand: &self.hand, score: &self.score, glow: &self.glow, others: &self.others }
    }

    /// Does it sound on this beat?
    fn sounds(&self, b: &Body, now: f64) -> bool {
        let time = &self.score.time;
        b.beat <= now && now < b.end.max(time.beat(time.secs(b.beat) + SHINE_S))
    }

    /// The note in the hand or under the pointer: it lies in front, and its name with it.
    fn front(&self, view: &View, pointer: Option<Pos2>) -> Option<(usize, usize)> {
        if let Some(drag) = self.held() {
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

    /// The lanes in view. Only what looks different now is painted anew.
    fn paint(&mut self, view: &View, cools: &HashSet<usize>) -> Pictures {
        let was = self.pictures.take().filter(|was| was.of == *view);
        let mut was = was.map_or_else(Vec::new, |was| was.lanes);
        let count = self.score.bands.len();
        was.resize_with(count, || None);
        let mut lanes: Vec<Option<Painted>> = (0..count).map(|_| None).collect();
        let mut anew = Vec::new();
        for lane in self.lanes(view) {
            let (band, touch, cooling) = (self.band(lane), self.touch(lane), cools.contains(&lane));
            let was = was[lane].take().filter(|was| was.of.looks_like(band));
            let rests = |was: &Painted| !cooling && !was.cooling || was.at.elapsed() < COOLS_EVERY;
            match was {
                Some(was) if was.touch == touch && rests(&was) => lanes[lane] = Some(was),
                was => anew.push(Anew { lane, band, touch, cooling, was }),
            }
        }
        // (the one with the most notes first, so that nobody waits for it at the end)
        anew.sort_by_key(|anew| std::cmp::Reverse(anew.band.bodies.len()));
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = anew.len().min(cores).min(AT_ONCE);
        let (ink, next, done) = (self.ink(), Mutex::new(anew.into_iter()), Mutex::new(Vec::new()));
        let work = || loop {
            let one = next.lock().next();
            let Some(one) = one else { return };
            let painted = (one.lane, ink.paint_lane(view, one));
            done.lock().push(painted);
        };
        std::thread::scope(|scope| {
            (1..threads).for_each(|_| drop(scope.spawn(work)));
            work();
        });
        done.into_inner().into_iter().for_each(|(lane, painted)| lanes[lane] = Some(painted));
        Pictures { of: *view, lanes }
    }

    fn touch(&self, lane: usize) -> Touch {
        let Some(drag) = self.held() else { return Touch::default() };
        let note = Some(drag).filter(|drag| drag.pull != Some(Pull::Track));
        let place = note.and_then(|drag| Some(self.hand.steps[drag.here?].place));
        // (of a chord pulled higher only the one note moves)
        let alone = matches!(drag.pull, None | Some(Pull::Pitch));
        // (one that somebody has changed under the hand has no step any more)
        let there = |b: &Body| self.hand.steps.get(b.step).is_some_and(|step| Some(step.place) == place);
        let moves = |b: &Body| (!alone || b.note == drag.was.note) && there(b);
        let bodies = self.band(lane).bodies.iter().enumerate();
        Touch {
            holds: drag.body.filter(|_| drag.lane == lane),
            along: bodies.filter(|(_, b)| moves(b)).map(|(i, _)| i).collect(),
        }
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
        let alone = self.hand.song.tracks.iter().any(|track| self.alone.contains(&track.0));
        let heard = |band: &Band| !alone || self.tracks(band).any(|track| self.alone.contains(track));
        for (lane, band) in self.score.bands.iter().enumerate().filter(|(_, band)| heard(band)) {
            let from = band.bodies.partition_point(|b| b.beat < now - 64.0);
            for b in band.bodies[from..].iter().take_while(|b| b.beat <= now).filter(|b| self.sounds(b, now)) {
                let form = self.ink().form(view, band, lane, b);
                if form.right() < view.field.left() || form.left() > view.field.right() || self.held().is_some() {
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
        let Some((drag, form)) = self.held().zip(self.in_hand(view)) else { return };
        if drag.edit.is_some() && drag.pull != Some(Pull::New) {
            let was = view.form(drag.band(&self.score), drag.lane, &drag.was, &self.score);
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
    fn draw_names(&self, painter: &Painter, view: &View, front: Option<(usize, usize)>, pictures: &Pictures) {
        let field = view.field;
        for lane in self.lanes(view) {
            let band = self.band(lane);
            draw_track(painter, view, band, lane, pictures.edges(lane).and_then(Edges::top));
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
                let ink = if band.hears(b) { INK } else { TXT.gamma_multiply(2.0 * paint::UNHEARD) };
                let (mut size, mut color, mut y) = ((0.62 * r.height()).round().min(21.0), ink, r.center().y);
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
            (Some(said), _) => (&said.text, said.at.as_ref()),
            (None, Some(broken)) => (broken, None),
            _ => return,
        };
        let size = 16.0 + 4.0 * view.z;
        let text = painter.layout(text.clone(), FontId::proportional(size), YOU, 340.0);
        let field = view.field.shrink(14.0);
        // (the note may have been the last one of its track, and then there is no band)
        let there = at.and_then(|(beat, track, high)| {
            let lane = self.score.bands.iter().position(|band| band.name == *track)?;
            Some((*beat, lane, high - self.score.bands[lane].middle))
        });
        let place = match there {
            Some((beat, lane, high)) => {
                let y = view.lane_y(lane) - high as f32 * view.semi_of(&self.score.bands[lane]);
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
            let words = if self.can_listen { "Space to play, hold Tab to sing" } else { "Space to play" };
            painter.text(at, Align2::CENTER_CENTER, words, FontId::proportional(16.0), TXT_LOW);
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

/// The beats between a note and those before and behind it, wherever it plays.
fn room(hand: &Hand, step: usize) -> (f64, f64) {
    let steps = &hand.steps;
    let plays = |s: &&Step| notes_of(s).is_some();
    let (mut before, mut behind) = (f64::INFINITY, f64::INFINITY);
    for i in hand.copies(step) {
        let part = steps[i].part;
        let left = steps[..i].iter().rev().take_while(|s| s.part == part).find(plays);
        let right = steps[i + 1..].iter().take_while(|s| s.part == part).find(plays);
        before = before.min(steps[i].beat - left.map_or(0.0, |s| s.end));
        behind = behind.min(right.map_or(f64::INFINITY, |s| s.beat - steps[i].end));
    }
    (before.max(0.0), behind.max(0.0))
}

/// What an edit makes of a body: of a chord only the one `note` goes up or down.
fn bend(b: &mut Body, edit: Edit, note: usize, drums: bool) {
    match edit {
        Edit::Pitch { by, .. } if b.note == note && b.key.is_some() && !drums => {
            b.key = b.key.map(|key| key + by as f64);
            b.high += by as f64;
        }
        Edit::Later(by) => (b.beat, b.end) = (b.beat + by, b.end + by),
        Edit::Longer(by) => b.end = (b.end + by).max(b.beat),
        Edit::Velocity(to) => b.vel = to,
        // (a new one, where somebody else has just put something)
        Edit::Note { beats, key, .. } => {
            b.end = b.beat + beats;
            if !drums {
                (b.key, b.high) = (Some(key as f64), key as f64);
            }
        }
        _ => {}
    }
}

/// With a capital letter.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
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
