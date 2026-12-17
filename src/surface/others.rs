// The others in the song: whose a change is, and where somebody is at work.
//
// Everyone has a colour. What is new of theirs glows in it, and their name stands
// beside what they changed last, for ten seconds, or until nothing of that stands any
// more. It rests while a sentence there says it already. If that is out of sight, the
// name stands at that edge of the window and points there: the view is yours, and nobody
// moves it. A line without a note stands for its whole track, and for what lies nowhere in
// the picture (a tempo, a comment) no name is shown.
//
// What was set aside stands in words where it would be. Yours is there as an outline
// too, just as Enter would put it in; it goes when something else comes there, or when you
// have had time to read it and have gone on. If its place isn't there any more, the words
// say so, and there is no outline.
//
// If somebody saves the file from an old copy, what others had changed since stays. That is
// said there, for as long as a name, and with the pointer on these words Backspace brings
// back what the copy still had.
//
// If two changes fit one by one and nobody can read them together, Enter throws the last
// one back, whoever made it. The words at the top say so.
//
// Words lie on no note that a hand could take, and not on each other: they go to the
// nearest free place, and a hair leads from there to the note. The strip over the names
// of the parts is always free, so there is a place in a full song too.

use super::band::{notes_of, Band, Body, Score};
use super::paint::{self, Lamp, Metal, View, BRASS, LEFT};
use super::{say, sign, Page, Sign, LEAST, YOU};
use crate::hand::{put, Hand, Splice};
use crate::live::wish::{abouts, About};
use crate::live::{called, Aside, Change, Stays};
use crate::look;
use crate::metal::{mix, rgb};
use crate::panel::TXT_LOW;
use crate::song::places::{By, Step};
use eframe::egui::{
    self, epaint::TextShape, pos2, text::LayoutJob, vec2, Color32, CornerRadius, Event, FontId, Galley, Key, Mesh, Modifiers,
    Painter, Pos2, Rect, Shape, Stroke, TextFormat, Vec2,
};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Whoever writes in the file with an editor is called so.
pub(super) const FILE: &str = "file";
/// A name stands so long, and is gone so much later. Seconds.
const STAYS: f64 = 10.0;
const FADES: f64 = 1.5;
/// Free places are looked for in squares of so many points.
const SQUARE: f32 = 4.0;
/// Words may lie so high up: over the names of the parts, where there is no note.
const STRIP: f32 = 28.0;
/// A name stays where it is, if another place is not nearer by so much.
const NEARER: f32 = 24.0;
const NOWHERE: &str = " Yours has no place there any more.";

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

    /// For words.
    pub fn ink(&self) -> Color32 {
        let [r, g, b] = mix(rgb(self.metal[1]), rgb(self.metal[2]), 0.3).map(|c| (c * 255.0) as u8);
        Color32::from_rgb(r, g, b)
    }
}

/// The others' colours. They were searched for: each is far from the others, from brass,
/// from a note at rest and from what sounds, also for those who see red and green alike.
/// None is warm: that is always your own hand.
const COLORS: [Color; 6] = [
    Color::of([0x1B87A8, 0x2BD5FF, 0xE0F8FF]),
    Color::of([0x6E129A, 0xB41DFC, 0xF0D4FF]),
    Color::of([0xA8506F, 0xFF8FB3, 0xFFE9F0]),
    Color::of([0x4063A6, 0x6FA4FC, 0xE2EDFF]),
    Color::of([0x5C3B75, 0x9A66BE, 0xEBDDF5]),
    Color::of([0x704A5C, 0xB87E99, 0xF5E6ED]),
];
/// So many of them are taken first: the last ones are quieter.
const FIRST: usize = 4;

/// What a change has touched: a note, a stretch of a track, or all of the song.
#[derive(Clone, Debug)]
struct Spot {
    /// None: all of the song.
    track: Option<String>,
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
    /// The notes it would bring, once they have been read. None: it can't be put in.
    would: Option<Arc<OnceLock<Vec<Spot>>>>,
    /// What stood there instead of it.
    stood: Vec<String>,
    since: Option<f64>,
    beside: Option<Vec2>,
}

/// What stands though a save in the file still had what was there before.
struct Stood {
    makers: Vec<String>,
    edits: Vec<usize>,
    /// Whose it is, in their colour, and what there is to say.
    by: (String, Color),
    says: String,
    spots: Vec<Spot>,
    since: Option<f64>,
    beside: Option<Vec2>,
    /// Where the words are.
    seen: Option<Rect>,
}

/// The others, and what of theirs one still sees.
pub(super) struct Others {
    me: String,
    /// Everyone who was ever here, and their colour.
    colors: Vec<(String, usize)>,
    names: Vec<Name>,
    held: Vec<Held>,
    stood: Vec<Stood>,
    pointer: Option<Pos2>,
    /// The changes that were set aside and are known.
    known: HashSet<usize>,
    /// The song before the last change.
    was: (Arc<Hand>, Arc<Score>),
    now: f64,
}

impl Page {
    /// Something was done, and the page has it: every `Change.at` counts in the text that is
    /// drawn now. The hand's own changes come here too.
    pub(super) fn others_did(&mut self, changes: &[Change]) {
        self.others.did(changes, &self.here, &self.aside, &self.hand, &self.score);
    }

    /// Over everything else that has words, and beside it.
    pub(super) fn draw_others(&mut self, painter: &Painter, view: &View) {
        let window = painter.ctx();
        let mut keep_off: Vec<Rect> = window.graphics(|layers| {
            let there = layers.get(painter.layer_id()).into_iter().flat_map(|layer| layer.all_entries());
            // (words may have a ground, which is a little larger)
            let words = there.filter(|s| matches!(s.shape, Shape::Text(_)));
            words.map(|s| s.shape.visual_bounding_rect().expand2(vec2(6.0, 2.0))).collect()
        });
        keep_off.extend(self.in_hand(view).map(|form| Rect::from_points(&form.outline())));
        let now = window.input(|i| i.time);
        self.others.pointer = self.pointed.filter(|_| self.drag.is_none());
        // (Enter is for one at a time)
        let enter = self.others.again().filter(|_| self.torn.is_none());
        if let Some(next) = self.others.draw(painter, view, &self.score, &keep_off, enter, now) {
            window.request_repaint_after(next);
        }
    }

    /// Before Space and Cmd-Z, never while a note is in the hand. True: the key was for this.
    pub(super) fn others_keys(&mut self, ui: &egui::Ui) -> bool {
        let (torn, again) = (self.torn, self.others.again());
        if torn.or(again).is_none() {
            return false;
        }
        // (held for longer it comes again and again, and what it was for is done by then)
        let first = |e: &Event| matches!(e, Event::Key { key: Key::Enter, pressed: true, repeat: false, .. });
        let enter = ui.input_mut(|i| i.events.iter().any(first) && i.consume_key(Modifiers::NONE, Key::Enter));
        match (torn, again) {
            (Some(edit), _) if enter => self.take_back(edit),
            (None, Some(edit)) if enter => self.again(edit),
            _ => {}
        }
        enter
    }
}

/// Somebody's name as one says it.
pub(super) fn named(who: &str) -> String {
    capital(if called(who) == FILE { "the file" } else { called(who) })
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

/// The colour somebody has if nobody else has it.
fn wish(who: &str) -> usize {
    called(who).bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % FIRST
}

impl Others {
    /// What is set aside already is nobody's news.
    pub fn new(me: &str, aside: &[Aside], hand: &Arc<Hand>, score: &Arc<Score>) -> Others {
        Others {
            me: me.to_string(),
            colors: Vec::new(),
            names: Vec::new(),
            held: Vec::new(),
            stood: Vec::new(),
            pointer: None,
            known: aside.iter().map(|aside| aside.edit).collect(),
            was: (Arc::clone(hand), Arc::clone(score)),
            now: 0.0,
        }
    }

    /// Everyone's own colour, and yours is brass.
    pub fn color(&self, who: &str) -> Color {
        if who == self.me {
            return Color::YOURS;
        }
        COLORS[self.colors.iter().find(|known| known.0 == who).map_or_else(|| wish(who), |known| known.1)]
    }

    /// Give them a colour. It follows from the name, so that it is mostly the same in every
    /// window and every time; but as long as there are enough, no two who are `here` share one.
    fn meet(&mut self, who: &str, here: &[String]) {
        if who == self.me {
            return;
        }
        let used = |color: usize| {
            let others = self.colors.iter().filter(|known| known.0 != who && known.1 == color);
            let (there, left): (Vec<_>, Vec<_>) = others.partition(|known| here.contains(&known.0));
            (there.len(), left.len())
        };
        let from_there = (0..COLORS.len()).map(|i| if i < FIRST { (wish(who) + i) % FIRST } else { i });
        let free = from_there.min_by_key(|color| used(*color)).unwrap_or(0);
        let known = self.colors.iter().position(|known| known.0 == who);
        let shares = known.is_some_and(|i| used(self.colors[i].1).0 > used(free).0);
        match known {
            Some(i) if shares => self.colors[i].1 = free,
            Some(_) => {}
            None => self.colors.push((who.to_string(), free)),
        }
    }

    fn did(&mut self, changes: &[Change], here: &[String], aside: &[Aside], hand: &Arc<Hand>, score: &Arc<Score>) {
        for who in here.iter().chain(changes.iter().map(|change| &change.who)) {
            self.meet(who, here);
        }
        if changes.iter().any(|change| change.yours) {
            // (who goes on after so long has read it)
            let now = self.now;
            self.held.retain(|held| held.edit.is_some() && held.since.map_or(true, |since| now - since < STAYS));
        }
        if self.was.0.text != hand.text && !self.names.is_empty() {
            let notes = hand.steps.iter().filter(|step| notes_of(step).is_some());
            let there: HashSet<_> = notes.flat_map(|step| spots_of(step, score, false)).map(|spot| spot.id()).collect();
            // (what is no note, a name just stands at)
            let stands = |spot: &Spot| spot.body.key.is_none() || there.contains(&spot.id()) != spot.gone;
            self.names.retain(|name| name.spots.iter().any(stands));
        }
        let gaps = gaps(changes, &self.was.0.text, &hand.text);
        for (change, gaps) in changes.iter().zip(&gaps).filter(|(change, _)| !change.yours) {
            let there = spots(&change.at, gaps, &self.was, hand, score);
            self.stand(&change.who, there, None);
        }
        self.set_aside(aside, hand, score);
        self.was = (Arc::clone(hand), Arc::clone(score));
    }

    fn stand(&mut self, who: &str, spots: Vec<Spot>, but: Option<String>) {
        if spots.iter().all(|spot| spot.track.is_none()) {
            return;
        }
        self.names.retain(|name| name.who != who);
        self.names.push(Name { who: who.to_string(), color: self.color(who), spots, but, since: None, beside: None });
    }

    fn set_aside(&mut self, all: &[Aside], hand: &Arc<Hand>, score: &Arc<Score>) {
        let stands = |aside: &Aside| aside.puts.iter().map(|s| s.old.clone()).collect::<Vec<_>>();
        let there = |aside: &Aside| spots(&[aside.at.clone()], &[], &(Arc::clone(hand), Arc::clone(score)), hand, score);
        // (what I took back can't be put in: it is no change of its own. Nor can a note
        // whose place isn't there any more)
        let would = |aside: &Aside| {
            let text = put(&hand.text, &aside.puts).filter(|_| !aside.puts.is_empty() && aside.lost.is_empty())?;
            Some(read(text, own(&aside.puts), Arc::clone(hand), Arc::clone(score)))
        };
        let is_new = self.was.0.text != hand.text;
        self.held.retain_mut(|held| {
            let Some(edit) = held.edit else { return true };
            let Some(aside) = all.iter().find(|aside| aside.edit == edit) else { return false };
            held.spots = there(aside);
            if held.would.is_none() || !is_new {
                return stands(aside) == held.stood || !aside.lost.is_empty();
            }
            held.would = would(aside);
            if !aside.lost.is_empty() {
                (held.says, held.since) = (first(&held.says).to_string() + NOWHERE, None);
                return true;
            }
            stands(aside) == held.stood
        });
        for aside in all {
            // (who wanted the same has it)
            let same = aside.lost.is_empty() && !aside.puts.is_empty() && aside.puts.iter().all(|s| s.old == s.new);
            if !self.known.insert(aside.edit) || same {
                continue;
            }
            // (mostly it begins with who was faster)
            let (by, why) = match aside.why.strip_prefix(called(&aside.by)) {
                Some(why) if !aside.by.is_empty() => (named(&aside.by), why.to_string()),
                _ => (String::new(), capital(&aside.why)),
            };
            if aside.who != self.me {
                let why = match aside.by == self.me {
                    true => "you were first".to_string(),
                    false if by.is_empty() => aside.why.clone(),
                    false => by + &why,
                };
                self.stand(&aside.who, there(aside), Some(why));
                continue;
            }
            let would = would(aside);
            let says = match would {
                Some(_) => format!("{why}. Enter puts {} there.", yours(&aside.puts, hand)),
                None if !aside.lost.is_empty() => why + "." + NOWHERE,
                None if by.is_empty() => why + ".",
                None => " has changed this since.".into(),
            };
            self.held.push(Held {
                edit: Some(aside.edit),
                by: (by, self.color(&aside.by)),
                says,
                spots: there(aside),
                would,
                stood: stands(aside),
                since: None,
                beside: None,
            });
        }
    }

    /// Your last change can't be taken back, because somebody has changed it since
    /// (`Refused::Changed`).
    pub fn stays(&mut self, by: &str, at: Range<usize>, hand: &Arc<Hand>, score: &Arc<Score>) {
        self.held.retain(|held| held.edit.is_some());
        self.held.push(Held {
            edit: None,
            by: (named(by), self.color(by)),
            says: " has changed this since. Cmd-Z again for the one before.".into(),
            spots: spots(&[at], &[], &(Arc::clone(hand), Arc::clone(score)), hand, score),
            would: None,
            stood: Vec::new(),
            since: None,
            beside: None,
        });
    }

    /// All that stands though the last save in the file still had what was there before. If
    /// that save `is_new` it is said, for as long as a name stands, and not once more. What
    /// isn't among it any more has been changed since: then there is nothing to choose.
    pub fn stand_by(&mut self, all: &[Stays], is_new: bool, hand: &Arc<Hand>, score: &Arc<Score>) {
        let mut before = std::mem::take(&mut self.stood);
        for stays in all {
            let known = before.iter().position(|stood| !is_new && stood.makers == stays.makers).map(|k| before.remove(k));
            if known.is_none() && !is_new {
                continue;
            }
            let (since, beside, seen) = known.map_or((None, None, None), |stood| (stood.since, stood.beside, stood.seen));
            let ink = stays.makers.iter().find(|who| **who != self.me).unwrap_or(&self.me);
            self.stood.push(Stood {
                makers: stays.makers.clone(),
                edits: stays.edits.clone(),
                by: (self.owners(&stays.makers), self.color(ink)),
                says: what_stays(&stays.at, hand),
                spots: spots(&stays.at, &[], &(Arc::clone(hand), Arc::clone(score)), hand, score),
                since,
                beside,
                seen,
            });
        }
    }

    /// `Lark's`, `Lark's and Wren's`, `Your`
    fn owners(&self, makers: &[String]) -> String {
        let owner = |who: &String| if *who == self.me { "your".to_string() } else { named(who) + "'s" };
        capital(&and(&makers.iter().map(owner).collect::<Vec<_>>()))
    }

    /// The changes that the words at this place are about.
    pub fn stays_at(&self, at: Pos2) -> Option<Vec<usize>> {
        let stood = self.stood.iter().find(|stood| stood.seen.is_some_and(|r| r.contains(at)))?;
        Some(stood.edits.clone())
    }

    /// Does a change of yours wait on this track, between these beats? What is said about it
    /// comes first there. (Without a track it is about all of them.)
    pub fn waits(&self, track: Option<&str>, (from, to): (f64, f64)) -> bool {
        let there = |spot: &Spot| {
            let on_it = track.is_none() || spot.track.is_none() || spot.track.as_deref() == track;
            on_it && spot.body.beat < to && (spot.body.end > from || spot.body.beat >= from)
        };
        self.held.iter().flat_map(|held| &held.spots).any(there)
    }

    /// What Enter puts in: your last change that was set aside.
    pub fn again(&self) -> Option<usize> {
        self.held.iter().rev().find(|held| held.would.is_some())?.edit
    }

    /// The others over the song, `now` seconds into the window's life. They keep off
    /// these places too, and `enter` is for this change. When to draw them again, if
    /// nothing else happens.
    fn draw(
        &mut self,
        painter: &Painter,
        view: &View,
        score: &Score,
        keep_off: &[Rect],
        enter: Option<usize>,
        now: f64,
    ) -> Option<Duration> {
        self.now = now;
        for name in &mut self.names {
            name.since.get_or_insert(now);
        }
        let over = |since: Option<f64>| since.is_some_and(|since| now - since >= STAYS + FADES);
        self.names.retain(|name| !over(name.since));
        self.held.retain(|held| held.would.is_some() || !over(held.since));
        self.stood.retain(|stood| !over(stood.since));
        if self.names.is_empty() && self.held.is_empty() && self.stood.is_empty() {
            return None;
        }
        let mut next = f64::INFINITY;
        let mut shows = |since: Option<f64>| {
            let left = since.map_or(STAYS, |since| since + STAYS - now);
            next = next.min(if left > 0.0 { left } else { 0.033 });
            (1.0 + left / FADES).clamp(0.0, 1.0) as f32
        };
        let mut room = Room::around(view, score, keep_off);
        let mut reads = false;
        // (who is named in a sentence already, and where)
        let mut said = Vec::new();
        for held in &mut self.held {
            let Some(goal) = Goal::of(&held.spots, view, score) else { continue };
            if goal.away.is_none() {
                held.since.get_or_insert(now);
            }
            reads |= held.would.as_ref().is_some_and(|would| would.get().is_none());
            for spot in held.would.iter().filter_map(|would| would.get()).flatten() {
                spot.outline(painter, view, score, YOU.gamma_multiply(0.8));
            }
            let waits = held.would.is_some() && enter != held.edit;
            let says = if waits { first(&held.says) } else { &held.says };
            let words = words(painter, &[(&held.by.0, held.by.1.ink()), (says, YOU)], 16.0 + 4.0 * view.z);
            let shows = if held.would.is_some() { 1.0 } else { shows(held.since) };
            let seen = goal.say(painter, &mut room, words, held.by.1.ink(), shows, held.beside);
            held.beside = seen.map(|r| goal.beside(r));
            if seen.is_some() {
                said.push((held.by.0.clone(), goal.to.expand(SQUARE)));
            }
        }
        for stood in &mut self.stood {
            let is_pointed = stood.seen.take().zip(self.pointer).is_some_and(|(r, at)| r.contains(at));
            let Some(goal) = Goal::of(&stood.spots, view, score) else { continue };
            if goal.away.is_none() {
                stood.since.get_or_insert(now);
            }
            // (they don't go from under the pointer: the key would be for something else then)
            if is_pointed {
                stood.since = stood.since.map(|since| since.max(now - STAYS + 0.5));
            }
            let words = words(painter, &[(&stood.by.0, stood.by.1.ink()), (&stood.says, YOU)], 16.0 + 2.0 * view.z);
            stood.seen = goal.say(painter, &mut room, words, stood.by.1.ink(), shows(stood.since), stood.beside);
            stood.beside = stood.seen.map(|r| goal.beside(r));
            if stood.seen.is_some() {
                said.extend(stood.makers.iter().map(|who| (named(who), goal.to.expand(SQUARE))));
            }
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
            let who = named(&name.who);
            if name.but.is_none() && said.iter().any(|(by, there)| *by == who && there.intersects(goal.to)) {
                continue;
            }
            let but = name.but.as_ref().map_or(String::new(), |but| format!(", but {but}"));
            let words = words(painter, &[(&who, ink), (&but, TXT_LOW)], 16.0 + 2.0 * view.z);
            let seen = goal.say(painter, &mut room, words, ink, shows, name.beside);
            name.beside = seen.map(|r| goal.beside(r));
        }
        if reads {
            next = next.min(0.033);
        }
        next.is_finite().then(|| Duration::from_secs_f64(next))
    }
}

/// How much of yours waits, in notes: whoever pulls at the end of one changes two words, its
/// length and the rest behind it. What is no note is just yours.
fn yours(puts: &[Splice], hand: &Hand) -> String {
    let touched = |step: &&Step| {
        let on = |s: &Splice| s.old != s.new && s.at < step.place.to && step.place.from < s.at + s.old.len();
        notes_of(step).is_some() && puts.iter().any(on)
    };
    // (a bar that is repeated has its notes several times)
    let notes: HashSet<usize> = hand.steps.iter().filter(touched).map(|step| step.place.from).collect();
    match notes.len() {
        0 | 1 => "yours".to_string(),
        2 => "both of yours".to_string(),
        n => format!("all {n} of yours"),
    }
}

/// ` bar 8 stays: the file's save still had the old one. Delete brings the old one back.`
fn what_stays(at: &[Range<usize>], hand: &Hand) -> String {
    let bars = bars_in(at, hand);
    let (all, one) = match bars.len() {
        0 => return format!(" change stays: the file's save didn't have it. {} takes it out.", say::BACK),
        1 => ("bar", "the old one"),
        _ => ("bars", "the old ones"),
    };
    let stay = if bars.len() == 1 { "stays" } else { "stay" };
    format!(" {all} {} {stay}: the file's save still had {one}. {} brings {one} back.", runs(&bars), say::BACK)
}

/// The bars in which these places of the text play. Where something went, it is the step
/// behind it, or else the one before.
fn bars_in(at: &[Range<usize>], hand: &Hand) -> BTreeSet<u32> {
    let steps = || hand.steps.iter().filter(|step| step.by != By::Lane);
    let mut bars = BTreeSet::new();
    for at in at {
        let mut there: Vec<&Step> = steps().filter(|step| at.start < step.place.to && step.place.from < at.end).collect();
        if there.is_empty() {
            let line = |place: usize| hand.text[..place].matches('\n').count();
            let near = steps().filter(|step| line(step.place.from) == line(at.start));
            let far = |step: &&Step| (step.place.from < at.start, step.place.from.abs_diff(at.start));
            there.extend(near.min_by_key(far));
        }
        bars.extend(there.iter().map(|step| look::bar(&hand.song.clock.bars, step.beat)));
    }
    bars
}

/// `3`, `1-4 and 8`
fn runs(bars: &BTreeSet<u32>) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for bar in bars {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == *bar => *last = *bar,
            _ => runs.push((*bar, *bar)),
        }
    }
    let run = |(from, to): &(u32, u32)| if from == to { from.to_string() } else { format!("{from}-{to}") };
    and(&runs.iter().map(run).collect::<Vec<_>>())
}

/// `a`, `a and b`, `a, b and c`
fn and(all: &[String]) -> String {
    match all {
        [before @ .., last] if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => all.concat(),
    }
}

/// The first sentence of it.
fn first(says: &str) -> &str {
    says.split_inclusive('.').next().unwrap_or("")
}

/// Where these changes are in the text that they make.
fn own(puts: &[Splice]) -> Vec<Range<usize>> {
    let (mut come, mut gone) = (0, 0);
    let mut place = |put: &Splice| {
        let from = put.at + come - gone;
        (come, gone) = (come + put.new.len(), gone + put.old.len());
        (put.old != put.new).then(|| from..from + put.new.len())
    };
    puts.iter().filter_map(&mut place).collect()
}

/// The notes in these places of the text that the song hasn't got. (What only moves along
/// with them is nobody's change.) A long song takes a while to read, so that is done beside
/// the window.
fn read(text: String, own: Vec<Range<usize>>, hand: Arc<Hand>, score: Arc<Score>) -> Arc<OnceLock<Vec<Spot>>> {
    let there = Arc::new(OnceLock::new());
    let put = Arc::clone(&there);
    std::thread::spawn(move || {
        let before: HashSet<Sign> = hand.steps.iter().filter_map(sign).collect();
        let Ok(would) = hand.again(&text) else {
            let _ = put.set(Vec::new());
            return;
        };
        let is_own = |step: &Step| {
            let (from, to) = (step.place.from, step.place.to);
            // (what has lost its length or its velocity has changed too)
            own.iter().any(|at| from < at.end && (at.start < to || at.is_empty() && at.start == to))
        };
        let new = |step: &Step| is_own(step) && sign(step).is_some_and(|sign| !before.contains(&sign));
        // (when each is let go, the drawn song knows)
        let drawn = Score::of(&would, None, None);
        let ends = |k: usize, spot: &Spot| {
            let mut all = drawn.bands.iter().flat_map(|band| &band.bodies);
            all.find(|body| (body.step, body.note) == (k, spot.body.note)).map_or(spot.body.end, |body| body.end)
        };
        let mut all = Vec::new();
        for (k, step) in would.steps.iter().enumerate().filter(|(_, step)| new(step)) {
            for mut spot in spots_of(step, &score, false) {
                spot.body.end = ends(k, &spot);
                all.push(spot);
            }
        }
        let _ = put.set(all);
    });
    there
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
    bodies.into_iter().map(|body| Spot { track: Some(band.name.clone()), body, gone }).collect()
}

/// The characters of `was` that `is` doesn't have, from the first of them to the last.
fn lost(was: &str, is: &str) -> Range<usize> {
    let from = was.bytes().zip(is.bytes()).take_while(|(a, b)| a == b).count();
    let most = was.len().min(is.len()) - from;
    let behind = was.bytes().rev().zip(is.bytes().rev()).take(most).take_while(|(a, b)| a == b).count();
    from..was.len() - behind
}

/// Where each of these changes took something out of the text that `was`.
fn gaps(changes: &[Change], was: &str, is: &str) -> Vec<Vec<Range<usize>>> {
    // (one of them has changed what another one brought: that never stood here)
    let all_of_it = || vec![vec![lost(was, is)]; changes.len()];
    if changes.iter().any(|change| change.at.len() != change.gone.len()) {
        return all_of_it();
    }
    let pieces = |(i, change): (usize, &Change)| {
        let all = change.at.iter().cloned().zip(change.gone.iter().cloned());
        all.map(|(at, gone)| (i, at, gone)).collect::<Vec<_>>()
    };
    let mut all: Vec<_> = changes.iter().enumerate().flat_map(pieces).collect();
    all.sort_by_key(|(_, at, _)| (at.start, at.end));
    let (mut gaps, mut come, mut went) = (vec![Vec::new(); changes.len()], 0, 0);
    for (i, at, gone) in all {
        let from = (at.start + went).checked_sub(come);
        (come, went) = (come + at.len(), went + gone.len());
        let gap = from.map(|from| from..from + gone.len()).filter(|gap| was.get(gap.clone()) == Some(&gone[..]));
        let Some(gap) = gap else { return all_of_it() };
        gaps[i].push(with_its_group(was, gap));
    }
    gaps
}

/// Behind a group stands how often it is played, and whoever changes that takes out notes
/// of the group.
fn with_its_group(text: &str, gap: Range<usize>) -> Range<usize> {
    let before = text[..gap.start].trim_end_matches(|c: char| c.is_ascii_digit());
    let before = before.strip_suffix('x').unwrap_or(before);
    let mut open = 0;
    let bracket = before.char_indices().rev().find(|(_, c)| {
        open += (*c == ')') as i32 - (*c == '(') as i32;
        open == 0
    });
    match bracket.filter(|_| before.ends_with(')')) {
        Some((at, _)) => at..gap.end,
        None => gap,
    }
}

/// What stands in these places of the text; if there are no notes, those that stood in the
/// gaps; and otherwise the track that the line belongs to, or the song.
fn spots(at: &[Range<usize>], gaps: &[Range<usize>], was: &(Arc<Hand>, Arc<Score>), hand: &Hand, score: &Score) -> Vec<Spot> {
    let on = |step: &Step, at: &Range<usize>| at.start < step.place.to && step.place.from < at.end;
    let there: Vec<&Step> = hand.steps.iter().filter(|step| at.iter().any(|at| on(step, at))).collect();
    let all = |steps: &[&Step]| steps.iter().flat_map(|step| spots_of(step, score, false)).collect::<Vec<_>>();
    let notes: Vec<&Step> = there.iter().copied().filter(|step| notes_of(step).is_some()).collect();
    if !notes.is_empty() {
        return all(&notes);
    }
    let (before, lay) = was;
    if before.text != hand.text {
        let still: HashSet<Sign> = hand.steps.iter().filter_map(sign).collect();
        let went = before.steps.iter().filter(|step| gaps.iter().any(|gap| on(step, gap)));
        let went = went.filter(|step| sign(step).is_some_and(|sign| !still.contains(&sign)));
        let gone: Vec<Spot> = went.flat_map(|step| spots_of(step, lay, true)).filter(|spot| spot.band(score).is_some()).collect();
        if !gone.is_empty() {
            return gone;
        }
    }
    // (without a note a track has no band)
    let there = all(&there);
    if !there.is_empty() {
        return there;
    }
    let whole = |track, beat, high| {
        let body = Body { step: 0, note: 0, beat, end: score.end, key: None, high, chord: (high, high), vel: 0.0, tail: None };
        Spot { track, body, gone: false }
    };
    let about = |at: &Range<usize>| {
        // (a new line begins at the end of the one before)
        let new = hand.text.get(at.clone()).unwrap_or("");
        let from = at.start + new.len() - new.trim_start().len();
        abouts(&hand.text, &(from..at.end.max(from)))
    };
    let track = |about: About| {
        let About::Track(name) = about else { return None };
        let channel = hand.song.tracks.iter().find_map(|(of, channel)| (*of == name).then_some(*channel))?;
        let band = score.bands.iter().find(|band| band.channel == channel)?;
        Some(whole(Some(band.name.clone()), band.begins().max(0.0), band.middle))
    };
    let tracks: Vec<Spot> = at.iter().flat_map(about).filter_map(track).collect();
    if tracks.is_empty() { vec![whole(None, 0.0, 0.0)] } else { tracks }
}

impl Spot {
    /// The same for the same note, wherever it stands in the text.
    fn id(&self) -> (Option<String>, [i64; 3], u32) {
        let whole = |x: f64| (x * 1e4).round() as i64;
        let body = &self.body;
        (self.track.clone(), [body.beat, body.end, body.key.unwrap_or(-1.0)].map(whole), body.vel.to_bits())
    }

    fn band<'a>(&self, score: &'a Score) -> Option<(usize, &'a Band)> {
        score.bands.iter().enumerate().find(|(_, band)| self.track.as_ref() == Some(&band.name))
    }

    /// Where it lies, if its track is still there.
    fn rect(&self, view: &View, score: &Score) -> Option<Rect> {
        if self.track.is_none() {
            let (from, to) = (view.field.left() + LEFT, view.field.right() - LEFT);
            return Some(Rect::from_x_y_ranges(from..=to, view.field.top() + STRIP..=view.edge()));
        }
        let (lane, band) = self.band(score)?;
        let r = view.around(band, lane, &self.body);
        Some(Rect::from_center_size(r.center(), vec2(r.width(), r.height().max(LEAST))))
    }

    fn outline(&self, painter: &Painter, view: &View, score: &Score, color: Color32) {
        let Some((lane, band)) = self.band(score).filter(|_| self.body.key.is_some()) else { return };
        if view.around(band, lane, &self.body).intersects(view.field) {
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
        let (field, top) = (view.field.shrink(8.0), view.field.top() + STRIP);
        let sight = Rect::from_min_max(pos2(field.left(), top), field.max);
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

    /// How far that is from here.
    fn beside(&self, r: Rect) -> Vec2 {
        r.left_top() - self.to.left_top()
    }

    /// Say it at the nearest free place, or where it was.
    fn say(&self, painter: &Painter, room: &mut Room, words: Arc<Galley>, ink: Color32, shows: f32, was: Option<Vec2>) -> Option<Rect> {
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
        Some(r)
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
