// The others in the song: whose a change is, and where somebody is at work.
//
// Everyone has a colour. What is new of theirs glows in it, and their name stands
// beside what they changed last, for ten seconds. If that is out of sight, the name
// stands at that edge of the window and points there: the view is yours, and nobody
// moves it.
//
// What was set aside stands in words where it would be. Yours is there as an outline
// too, and Enter puts it in; it goes when something else comes there, or when you have
// had time to read it and have gone on.
//
// Words lie on no note that a hand could take, and not on each other: they go to the
// nearest free place, and a hair leads from there to the note. The strip over the names
// of the parts is always free, so there is a place in a full song too.

use super::band::{notes_of, Band, Body, Score};
use super::paint::{self, Lamp, Metal, View, BRASS, LEFT};
use super::{sign, Gap, Sign, LEAST, YOU};
use crate::hand::{put, Hand};
use crate::live::house::News;
use crate::live::{called, Aside, Change};
use crate::metal::{mix, rgb};
use crate::panel::TXT_LOW;
use crate::song::places::{Place, Step};
use eframe::egui::{
    epaint::TextShape, pos2, text::LayoutJob, vec2, Color32, CornerRadius, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape,
    Stroke, TextFormat, Vec2,
};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// Whoever writes in the file with an editor is called so (live/house.rs).
const FILE: &str = "file";
/// A name stands so long, and is gone so much later. Seconds.
const STAYS: f64 = 10.0;
const FADES: f64 = 1.5;
/// Free places are looked for in squares of so many points.
const SQUARE: f32 = 4.0;
/// Words may lie so high up: over the names of the parts, where there is no note.
const STRIP: f32 = 28.0;
/// A name stays where it is, if another place is not nearer by so much.
const NEARER: f32 = 24.0;

/// What somebody's own changes look like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Color {
    pub metal: Metal,
    /// The light around what is new.
    pub light: u32,
}

impl Color {
    pub const YOURS: Color = Color { metal: BRASS, light: 0xFFD98A };

    const fn of(metal: Metal) -> Color {
        Color { metal, light: metal[1] }
    }

    fn ink(&self) -> Color32 {
        let [r, g, b] = mix(rgb(self.metal[1]), rgb(self.metal[2]), 0.3).map(|c| (c * 255.0) as u8);
        Color32::from_rgb(r, g, b)
    }
}

/// The others' colours. They differ from each other, from brass and from what sounds in
/// how light they are and in how blue, and so also for those who see red and green alike.
const COLORS: [Color; 6] = [
    Color::of([0x4FA9D6, 0xA3E1FF, 0xF0FBFF]),
    Color::of([0x7A2E9E, 0xC77DFF, 0xF3E2FF]),
    Color::of([0xB03A6B, 0xFF8FB8, 0xFFE6EF]),
    Color::of([0x2448B8, 0x5B8CFF, 0xDDE8FF]),
    Color::of([0xA82A1C, 0xFF6A4D, 0xFFE0D8]),
    Color::of([0x9C9CB8, 0xE9E6FF, 0xFFFFFF]),
];

/// What a change has touched: a note, a stretch of a track, or all of the song.
#[derive(Clone, Debug)]
struct Spot {
    /// None: all of the song.
    channel: Option<u16>,
    body: Body,
    /// It was there, and is no more.
    gone: bool,
}

/// Where somebody was last.
struct Name {
    who: String,
    color: Color,
    spots: Vec<Spot>,
    /// What became of it, if it was set aside.
    but: Option<String>,
    /// Since when it stands there. Not said yet before it is first drawn.
    since: Option<f64>,
    /// How far from the note, so that it stays there.
    beside: Option<Vec2>,
}

/// A change of yours that was set aside, or (without a number) one that can't be taken
/// back.
struct Held {
    edit: Option<usize>,
    /// By whom, in their colour, and what else there is to say.
    by: (String, Color),
    says: String,
    spots: Vec<Spot>,
    /// What it would be, if it can be put in at all.
    would: Option<Vec<Spot>>,
    /// What stood there instead of it.
    stood: Vec<String>,
    since: Option<f64>,
    beside: Option<Vec2>,
}

/// The others, and what of theirs one still sees.
pub(super) struct Others {
    me: String,
    colors: Vec<(String, usize)>,
    names: Vec<Name>,
    held: Vec<Held>,
    /// The changes that were set aside and are known. None: before the first look.
    known: Option<HashSet<usize>>,
    now: f64,
}

/// Somebody's name as one says it.
fn named(who: &str) -> String {
    let mut letters = match called(who) {
        FILE => "the file",
        name => name,
    }
    .chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

impl Others {
    pub fn new(me: &str) -> Others {
        Others { me: me.to_string(), colors: Vec::new(), names: Vec::new(), held: Vec::new(), known: None, now: 0.0 }
    }

    /// `is` is the song with this news, and `was` the one before. Gives back what is new in
    /// it, and in whose colour.
    pub fn hear(&mut self, news: &News, was: &Hand, is: &Hand, score: &Score) -> Vec<(Sign, Color)> {
        self.here(&news.here);
        let fresh = self.changed(&news.changes, was, is, score);
        self.set_aside(&news.aside, is, score);
        fresh
    }

    /// Who has the song open now. The colour of somebody who has left is free.
    fn here(&mut self, names: &[String]) {
        self.colors.retain(|(who, _)| names.contains(who));
        for who in names {
            self.color(who);
        }
    }

    /// Everyone's own colour. It follows from the name, so that it is the same in every
    /// window, unless somebody has it already.
    fn color(&mut self, who: &str) -> Color {
        if who == self.me {
            return Color::YOURS;
        }
        let known = self.colors.iter().find(|known| known.0 == who).map(|known| known.1);
        let color = known.unwrap_or_else(|| {
            let wish = who.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % COLORS.len();
            let from_there = (0..COLORS.len()).map(|i| (wish + i) % COLORS.len());
            let color = from_there.min_by_key(|i| self.colors.iter().filter(|known| known.1 == *i).count()).unwrap_or(wish);
            self.colors.push((who.to_string(), color));
            color
        });
        COLORS[color]
    }

    fn changed(&mut self, changes: &[Change], was: &Hand, is: &Hand, score: &Score) -> Vec<(Sign, Color)> {
        if changes.iter().any(|change| change.yours) {
            // (who goes on after so long has read it)
            let now = self.now;
            self.held.retain(|held| held.edit.is_some() && held.since.map_or(true, |since| now - since < STAYS));
        }
        let mut whose = Vec::new();
        for change in changes {
            let color = if change.yours { Color::YOURS } else { self.color(&change.who) };
            whose.push(color);
            if !change.yours {
                self.stand(&change.who, color, spots(&change.at, was, is, score), None);
            }
        }
        let before: HashSet<Sign> = was.steps.iter().filter_map(sign).collect();
        let fresh = is.steps.iter().filter_map(|step| Some((step.place, sign(step)?))).filter(|new| !before.contains(&new.1));
        let whose_is = |place: Place| {
            // (of two just as near the later one)
            let far = |i: &usize| changes[*i].at.iter().map(|at| apart(at, place)).min().unwrap_or(usize::MAX);
            (0..changes.len()).rev().min_by_key(far)
        };
        fresh.filter_map(|(place, sign)| Some((sign, whose[whose_is(place)?]))).collect()
    }

    fn stand(&mut self, who: &str, color: Color, spots: Vec<Spot>, but: Option<String>) {
        self.names.retain(|name| name.who != who);
        self.names.push(Name { who: who.to_string(), color, spots, but, since: None, beside: None });
    }

    /// All that is set aside, and the song as it is. What was so before the first look is
    /// nobody's news.
    fn set_aside(&mut self, all: &[Aside], is: &Hand, score: &Score) {
        let first = self.known.is_none();
        let mut known = self.known.take().unwrap_or_default();
        let stands = |aside: &Aside| aside.puts.iter().map(|s| s.old.clone()).collect::<Vec<_>>();
        self.held.retain_mut(|held| {
            let Some(edit) = held.edit else { return true };
            let Some(aside) = all.iter().find(|aside| aside.edit == edit) else { return false };
            held.spots = spots(&[aside.at.clone()], is, is, score);
            stands(aside) == held.stood
        });
        for aside in all {
            let new = known.insert(aside.edit) && !first;
            // (who wanted the same has it)
            let same = !aside.puts.is_empty() && aside.puts.iter().all(|s| s.old == s.new);
            if !new || same {
                continue;
            }
            let there = spots(&[aside.at.clone()], is, is, score);
            let why = aside.why.strip_prefix(called(&aside.by)).unwrap_or(&aside.why);
            if aside.who != self.me {
                let why = if aside.by == self.me { "you were first".into() } else { format!("{}{why}", named(&aside.by)) };
                let color = self.color(&aside.who);
                self.stand(&aside.who, color, there, Some(why));
                continue;
            }
            // (what I took back can't be put in: it is no change of its own)
            let text = put(&is.text, &aside.puts).filter(|_| !aside.puts.is_empty());
            let says = if text.is_some() { format!("{why}. Enter puts yours there.") } else { " has changed this since.".into() };
            let would = text.and_then(|text| is.again(&text).ok()).map(|would| {
                let before: HashSet<Sign> = is.steps.iter().filter_map(sign).collect();
                let new = would.steps.iter().filter(|step| sign(step).is_some_and(|sign| !before.contains(&sign)));
                new.flat_map(|step| spots_of(step, score, false)).collect()
            });
            let by = (named(&aside.by), self.color(&aside.by));
            let (stood, since) = (stands(aside), None);
            self.held.push(Held { edit: Some(aside.edit), by, says, spots: there, would, stood, since, beside: None });
        }
        self.known = Some(known);
    }

    /// Your last change can't be taken back, because somebody has changed it since
    /// (`Refused::Changed`).
    pub fn stays(&mut self, by: &str, at: Range<usize>, is: &Hand, score: &Score) {
        let (by, spots) = ((named(by), self.color(by)), spots(&[at], is, is, score));
        let says = " has changed this since. Cmd-Z again for the one before.".into();
        self.held.retain(|held| held.edit.is_some());
        self.held.push(Held { edit: None, by, says, spots, would: None, stood: Vec::new(), since: None, beside: None });
    }

    /// What Enter puts in (`House::again`): your last change that was set aside.
    pub fn again(&self) -> Option<usize> {
        self.held.iter().rev().find(|held| held.would.is_some())?.edit
    }

    /// The others over the song, `now` seconds into the window's life. They keep off
    /// these places too. When to draw them again, if nothing else happens.
    pub fn draw(&mut self, painter: &Painter, view: &View, score: &Score, keep_off: &[Rect], now: f64) -> Option<Duration> {
        self.now = now;
        self.names.iter_mut().for_each(|name| _ = name.since.get_or_insert(now));
        let over = |since: Option<f64>| since.is_some_and(|since| now - since >= STAYS + FADES);
        self.names.retain(|name| !over(name.since));
        self.held.retain(|held| held.would.is_some() || !over(held.since));
        if self.names.is_empty() && self.held.is_empty() {
            return None;
        }
        let mut next = f64::INFINITY;
        let mut shows = |since: Option<f64>| {
            let left = since.map_or(STAYS, |since| since + STAYS - now);
            next = next.min(if left > 0.0 { left } else { 0.033 });
            (1.0 + left / FADES).clamp(0.0, 1.0) as f32
        };
        let mut room = Room::around(view, score, keep_off);
        let enter = self.again();
        for held in &mut self.held {
            let Some(goal) = Goal::of(&held.spots, view, score) else { continue };
            if goal.away.is_none() {
                held.since.get_or_insert(now);
            }
            for spot in held.would.iter().flatten() {
                spot.outline(painter, view, score, YOU.gamma_multiply(0.8));
            }
            // (Enter is for one at a time)
            let waits = held.would.is_some() && enter != held.edit;
            let says = if waits { held.says.split_inclusive('.').next().unwrap_or("") } else { &held.says };
            let words = words(painter, &[(&held.by.0, held.by.1.ink()), (says, YOU)], 16.0 + 4.0 * view.z);
            let shows = if held.would.is_some() { 1.0 } else { shows(held.since) };
            held.beside = goal.say(painter, &mut room, words, held.by.1.ink(), shows, held.beside);
        }
        for name in &mut self.names {
            let shows = shows(name.since);
            let Some(goal) = Goal::of(&name.spots, view, score) else { continue };
            let ink = name.color.ink();
            if goal.away.is_none() {
                let at = goal.to.clamp(goal.to.left_center() + vec2(12.0, 0.0));
                let (reach, color) = (44.0 + 90.0 * view.z, name.color.light);
                let mut mesh = Mesh::default();
                paint::shine(&mut mesh, &Lamp { at, reach, color, strength: 1.5 * shows });
                painter.add(Shape::mesh(mesh));
            }
            for spot in name.spots.iter().filter(|spot| spot.gone) {
                spot.outline(painter, view, score, ink.gamma_multiply(0.7 * shows));
            }
            let but = name.but.as_ref().map_or(String::new(), |but| format!(", but {but}"));
            let words = words(painter, &[(&named(&name.who), ink), (&but, TXT_LOW)], 16.0 + 2.0 * view.z);
            name.beside = goal.say(painter, &mut room, words, ink, shows, name.beside);
        }
        next.is_finite().then(|| Duration::from_secs_f64(next))
    }
}

/// How many bytes lie between a change and a token.
fn apart(at: &Range<usize>, place: Place) -> usize {
    at.start.saturating_sub(place.to).max(place.from.saturating_sub(at.end))
}

/// A step's notes, or the time it takes.
fn spots_of(step: &Step, score: &Score, gone: bool) -> Vec<Spot> {
    let Some(band) = score.bands.iter().find(|band| band.channel == step.channel) else { return Vec::new() };
    let body = |note, beat: f64, key: Option<f64>, vel| {
        let row = |key: f64| band.rows.iter().find(|row| row.0 == key).map_or(band.middle, |row| row.1);
        let high = key.map_or(band.middle, |key| if band.drums { row(key) } else { key });
        let like = band.bodies.iter().find(|b| band.drums && (key.is_none() || b.key == key)).or(band.bodies.first());
        let end = if step.end.is_finite() { step.end.max(beat + 0.02) } else { beat + 1.0 };
        Body { step: 0, note, beat, end, key, high, chord: (high, high), vel, tail: like.and_then(|b| b.tail) }
    };
    let mut bodies = match notes_of(step) {
        Some((on, vel, pitches)) => pitches.iter().enumerate().map(|(i, key)| body(i, on, Some(*key), vel)).collect(),
        None => vec![body(0, step.beat, None, 0.0)],
    };
    let ends = bodies.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), body| (body.high.min(a), body.high.max(b)));
    bodies.iter_mut().for_each(|body| body.chord = ends);
    bodies.into_iter().map(|body| Spot { channel: Some(step.channel), body, gone }).collect()
}

/// What stands in these places of the text; if there are no notes, those that were there;
/// and otherwise the track that the line belongs to, or the song.
fn spots(at: &[Range<usize>], was: &Hand, is: &Hand, score: &Score) -> Vec<Spot> {
    let touched = |step: &&Step| at.iter().any(|at| at.start < step.place.to && step.place.from < at.end);
    let there: Vec<&Step> = is.steps.iter().filter(touched).collect();
    let all = |steps: &[&Step], gone| steps.iter().flat_map(|step| spots_of(step, score, gone)).collect::<Vec<_>>();
    let notes: Vec<&Step> = there.iter().copied().filter(|step| notes_of(step).is_some()).collect();
    if !notes.is_empty() {
        return all(&notes, false);
    }
    if was.text != is.text {
        let gap = Gap::between(&was.text, &is.text);
        let still: HashSet<Sign> = is.steps.iter().filter_map(sign).collect();
        let lost = |step: &&Step| {
            let was_there = gap.from < step.place.to && step.place.from < gap.from + gap.was;
            was_there && sign(step).is_some_and(|sign| !still.contains(&sign))
        };
        let gone = all(&was.steps.iter().filter(lost).collect::<Vec<_>>(), true);
        if !gone.is_empty() {
            return gone;
        }
    }
    if !there.is_empty() {
        return all(&there, false);
    }
    let whole = |channel, beat, high| {
        let body = Body { step: 0, note: 0, beat, end: score.end, key: None, high, chord: (high, high), vel: 0.0, tail: None };
        Spot { channel, body, gone: false }
    };
    let track = |at: &Range<usize>| {
        let line = 1 + is.text.as_bytes().iter().take(at.start).filter(|b| **b == b'\n').count();
        let channel = is.steps.iter().find(|step| step.part == line)?.channel;
        let band = score.bands.iter().find(|band| band.channel == channel)?;
        Some(whole(Some(channel), band.begins().max(0.0), band.middle))
    };
    let tracks: Vec<Spot> = at.iter().filter_map(track).collect();
    if tracks.is_empty() { vec![whole(None, 0.0, 0.0)] } else { tracks }
}

impl Spot {
    fn band<'a>(&self, score: &'a Score) -> Option<(usize, &'a Band)> {
        score.bands.iter().enumerate().find(|(_, band)| Some(band.channel) == self.channel)
    }

    /// Where it lies, if its track is still there.
    fn rect(&self, view: &View, score: &Score) -> Option<Rect> {
        if self.channel.is_none() {
            let (from, to) = (view.field.left() + LEFT, view.field.right() - LEFT);
            return Some(Rect::from_x_y_ranges(from..=to, view.field.top() + STRIP..=view.edge()));
        }
        let (lane, band) = self.band(score)?;
        let r = view.around(band, lane, &self.body);
        Some(Rect::from_center_size(r.center(), vec2(r.width(), r.height().max(LEAST))))
    }

    fn outline(&self, painter: &Painter, view: &View, score: &Score, color: Color32) {
        let Some((lane, band)) = self.band(score).filter(|_| self.body.key.is_some()) else { return };
        let r = view.around(band, lane, &self.body);
        if r.intersects(view.field) {
            let form = view.form(band, lane, &self.body, score);
            painter.add(Shape::closed_line(form.outline(), Stroke::new(1.5_f32, color)));
        }
    }
}

/// The words, each part in its colour.
fn words(painter: &Painter, parts: &[(&str, Color32)], size: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = 460.0;
    for (text, color) in parts {
        job.append(text, 0.0, TextFormat::simple(FontId::proportional(size), *color));
    }
    painter.layout_job(job)
}

/// What words belong to.
struct Goal {
    to: Rect,
    /// It is out of sight, and lies that way.
    away: Option<Vec2>,
}

impl Goal {
    /// Of all the places where a change is heard, the one nearest to the middle of what
    /// one sees.
    fn of(spots: &[Spot], view: &View, score: &Score) -> Option<Goal> {
        let middle = view.field.center();
        let all = spots.iter().filter_map(|spot| spot.rect(view, score));
        let r = all.min_by(|a, b| a.distance_sq_to_pos(middle).total_cmp(&b.distance_sq_to_pos(middle)))?;
        let sight = Rect::from_min_max(pos2(view.field.left(), view.field.top() + STRIP), view.field.max).shrink(8.0);
        let seen = r.intersect(sight);
        if seen.is_positive() {
            return Some(Goal { to: seen, away: None });
        }
        let edge = sight.clamp(r.center());
        Some(Goal { to: Rect::from_center_size(edge, Vec2::ZERO), away: Some((r.center() - edge).normalized()) })
    }

    /// How far words that lie there are from it. They rather begin where the note begins,
    /// and stand over it.
    fn far(&self, r: Rect) -> f32 {
        let beside = (self.to.left() - r.right()).max(r.left() - self.to.right()).max(0.0);
        let over = (self.to.top() - r.bottom()).max(r.top() - self.to.bottom()).max(0.0);
        let below = if r.center().y > self.to.center().y { 4.0 } else { 0.0 };
        beside.hypot(over) + 0.1 * (r.left() - self.to.left()).abs() + below
    }

    /// Say it at the nearest free place, or where it was. How far that is from here.
    fn say(&self, painter: &Painter, room: &mut Room, words: Arc<Galley>, ink: Color32, shows: f32, was: Option<Vec2>) -> Option<Vec2> {
        let (pad, arrow) = (vec2(8.0, 3.0), self.away.map_or(0.0, |_| 16.0));
        let size = words.size() + 2.0 * pad + vec2(arrow, 0.0);
        let was = was.map(|was| self.to.left_top() + was);
        let r = room.nearest(size, was, |r| self.far(r))?;
        room.take(r.expand(2.0));

        let near = self.to.clamp(r.center());
        let from = r.clamp(near);
        if (near - from).length() > 8.0 {
            painter.line_segment([from, near], Stroke::new(1.3_f32, ink.gamma_multiply(0.7 * shows)));
        }
        painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha((160.0 * shows) as u8));
        let mut left = r.left() + pad.x;
        if let Some(way) = self.away {
            let before = way.x < 0.0;
            let at = pos2(if before { left + 4.0 } else { r.right() - pad.x - 4.0 }, r.center().y);
            let points = vec![at + 6.0 * way, at - 4.0 * way + 5.0 * way.rot90(), at - 4.0 * way - 5.0 * way.rot90()];
            painter.add(Shape::convex_polygon(points, ink.gamma_multiply(shows), Stroke::NONE));
            left += if before { arrow } else { 0.0 };
        }
        let at = pos2(left, r.top() + pad.y);
        painter.add(TextShape::new(at, words, ink).with_opacity_factor(shows));
        Some(r.left_top() - self.to.left_top())
    }
}

/// Where words may lie: the field in squares, and for each how many are taken over it
/// and to its left.
struct Room {
    corner: Pos2,
    cols: usize,
    rows: usize,
    taken: Vec<bool>,
    sum: Vec<u32>,
}

impl Room {
    /// Notes and the names of the parts are in the way.
    fn around(view: &View, score: &Score, keep_off: &[Rect]) -> Room {
        let count = |points: f32| (points / SQUARE).floor().max(0.0) as usize;
        let (cols, rows) = (count(view.field.width()), count(view.field.height()));
        let sum = vec![0; (cols + 1) * (rows + 1)];
        let mut room = Room { corner: view.field.min, cols, rows, taken: vec![false; cols * rows], sum };
        for (lane, band) in score.bands.iter().enumerate() {
            let y = view.lane_y(lane);
            if y + view.lane < view.field.top() || y - view.lane > view.field.bottom() {
                continue;
            }
            for b in band.bodies.iter().filter(|b| b.end > b.beat && view.x(b.beat) < view.field.right()) {
                let r = view.around(band, lane, b);
                if r.right() > view.field.left() {
                    room.mark(Rect::from_center_size(r.center(), vec2(r.width() + 4.0, r.height().max(LEAST) + 4.0)));
                }
            }
        }
        let top = view.field.top();
        room.mark(Rect::from_x_y_ranges(view.field.x_range(), top + STRIP + 0.1..=view.edge()));
        keep_off.iter().for_each(|r| room.mark(*r));
        room.count();
        room
    }

    fn take(&mut self, r: Rect) {
        self.mark(r);
        self.count();
    }

    /// Every square that `r` touches is taken.
    fn mark(&mut self, r: Rect) {
        let (from, to) = ((r.min - self.corner) / SQUARE, (r.max - self.corner) / SQUARE);
        let span = |from: f32, to: f32, all: usize| from.floor().max(0.0) as usize..(to.ceil().max(0.0) as usize).min(all);
        let across = span(from.x, to.x, self.cols);
        for row in span(from.y, to.y, self.rows) {
            if across.start < across.end {
                self.taken[row * self.cols..][across.clone()].fill(true);
            }
        }
    }

    fn count(&mut self) {
        let wide = self.cols + 1;
        for row in 0..self.rows {
            let mut line = 0;
            for col in 0..self.cols {
                line += self.taken[row * self.cols + col] as u32;
                self.sum[(row + 1) * wide + col + 1] = self.sum[row * wide + col + 1] + line;
            }
        }
    }

    /// The free place of this size where `far` is least; `was`, if that is nearly as good.
    fn nearest(&self, size: Vec2, was: Option<Pos2>, far: impl Fn(Rect) -> f32) -> Option<Rect> {
        let (wide, high) = ((size.x / SQUARE).ceil() as usize, (size.y / SQUARE).ceil() as usize);
        let is_free = |col: usize, row: usize| {
            let at = |col: usize, row: usize| self.sum[row * (self.cols + 1) + col];
            at(col + wide, row + high) + at(col, row) == at(col, row + high) + at(col + wide, row)
        };
        let place = |col: usize, row: usize| Rect::from_min_size(self.corner + SQUARE * vec2(col as f32, row as f32), size);
        let (cols, rows) = ((self.cols + 1).saturating_sub(wide), (self.rows + 1).saturating_sub(high));
        let all = (0..rows).flat_map(|row| (0..cols).map(move |col| (col, row)));
        let free = all.filter(|(col, row)| is_free(*col, *row)).map(|(col, row)| (far(place(col, row)), place(col, row)));
        let best = free.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let kept = was.and_then(|was| {
            let [col, row] = [was.x - self.corner.x, was.y - self.corner.y].map(|x| (x / SQUARE).round());
            let inside = col >= 0.0 && row >= 0.0 && (col as usize) < cols && (row as usize) < rows;
            let r = place(col as usize, row as usize);
            (inside && is_free(col as usize, row as usize) && far(r) < best.0 + NEARER).then_some(r)
        });
        Some(kept.unwrap_or(best.1))
    }
}

#[cfg(test)]
mod tests;
