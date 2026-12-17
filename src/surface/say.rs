// Say what you would like to hear, where you would like it.
//
//   a letter             begins a wish for the bar under the pointer, on that track;
//                        along the upper edge or beside them, for all. From afar, where no
//                        bars are to be seen, it is for the part
//   Enter                says it. It stands there as a flag, for everybody
//   Escape               nothing was said
//   along the upper edge holds some bars, and then it is for those; a click there
//                        holds the part, or lets go
//   a click on a flag    to say it in other words. With none left it is gone
//   Backspace            on a flag takes it away. Where somebody has done a wish it
//                        throws that back: the old notes return, and so does the wish
//
// While words are being typed every key is theirs, Space and Enter too, and the rest
// of the surface doesn't hear of it. They never begin with those two, so without words
// Space plays as ever. The mouse does what it always does.
//
// In the text a wish is one line, `#? 17-18 less busy`, right above what it is about
// (live/wish.rs). Whoever does it takes that line out and puts the new notes in, in one
// change, and that is how it is known which change answered which wish.

use super::*;
use crate::live::wish::{self, About, Wish};
use crate::live::{called, Change};
use crate::song::places::By;
use eframe::egui::{Event, Id, LayerId, Margin, Order, TextEdit, UiBuilder};

/// The words of a wish are so large, and it takes so much room from top to bottom.
const SIZE: f32 = 16.0;
const ROW: f32 = 24.0;
/// So wide a flag may be, even if its bars are narrower.
const WIDE: f32 = 260.0;
/// And so much of its words is there in any case.
const WORDS: f32 = 90.0;
/// What the key that throws back is called.
const BACK: &str = if cfg!(target_os = "macos") { "Delete" } else { "Backspace" };
const LONGEST: usize = 200;
/// Longer than `Bars` takes for a bar line, and shorter than any bar.
const INTO_BAR: f64 = 0.05;

type Span = (f64, f64);

/// A wish that is in the text, and where it stands on the surface.
#[derive(Clone, Debug)]
struct Flag {
    wish: Wish,
    /// Its line, and with what it is about there are hardly two of them.
    line: String,
    key: String,
    /// Its band, by name: channels are counted anew with every track. None: for all.
    band: Option<String>,
    span: Span,
}

/// Words that nobody has seen yet.
struct Typing {
    words: String,
    band: Option<String>,
    span: Span,
    /// They are for this flag (its `key`).
    of: Option<String>,
}

/// A wish that somebody has done.
struct Answer {
    edit: usize,
    who: String,
    yours: bool,
    flag: Flag,
    /// It can still be thrown back: nobody has changed since what was done.
    stands: bool,
}

/// A press along the upper edge.
struct Along {
    from: Pos2,
    moved: bool,
}

#[derive(Default)]
pub(super) struct Say {
    typing: Option<Typing>,
    held: Option<Span>,
    along: Option<Along>,
    flags: Vec<Flag>,
    /// Those of the text before this one.
    were: Vec<Flag>,
    /// Who has said it, by its `key`, and whether that was you.
    who: HashMap<String, (String, bool)>,
    answers: Vec<Answer>,
    /// Enter was struck, and the song hasn't got it yet.
    sent: Option<Typing>,
    /// Where the flags were painted, and the words that are being typed.
    seen: Vec<(Rect, usize)>,
    typed: Option<Rect>,
}

impl Say {
    /// The flag at this place.
    fn at(&self, at: Pos2) -> Option<usize> {
        self.seen.iter().find(|(r, _)| r.contains(at)).map(|(_, k)| *k)
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Are there words at this place? Then the hand takes no note there.
    pub fn is_at(&self, at: Pos2) -> bool {
        self.at(at).is_some() || self.typed.is_some_and(|r| r.contains(at))
    }
}

impl Page {
    /// Which wishes are in the text, and where?
    fn hoist(&mut self) {
        let text = &self.hand.text;
        let flag = |wish: Wish| {
            let (band, own) = self.about(&wish);
            let bars = wish.bars.map(|(a, b)| (self.bar(a), self.bar(b.saturating_add(1))));
            // (what is past the end is wished for there)
            let last = self.bars_at(self.score.end - INTO_BAR, false);
            let span = bars.map_or(own, |(a, b)| (a.min(last.0), b.min(last.1)));
            let (line, key) = (text[wish.at.clone()].trim().to_string(), wish.to_string());
            Flag { wish, line, key, band, span }
        };
        let flags = wish::wishes(text).into_iter().map(flag).collect();
        self.saying.were = std::mem::replace(&mut self.saying.flags, flags);
        self.saying.seen.clear();
    }

    /// These changes have made this text of the one before: which wishes are in it, who
    /// has said them, and who has done one?
    pub(super) fn heard_wishes(&mut self, changes: &[Change]) {
        self.hoist();
        self.saying.sent = None;
        let text = &self.hand.text;
        let Say { flags, were, who, answers, .. } = &mut self.saying;
        let mut done: Vec<&Flag> = were.iter().filter(|w| flags.iter().all(|f| f.key != w.key)).collect();
        for change in changes {
            let touches = |flag: &Flag| {
                let line = &flag.wish.at;
                change.at.iter().any(|at| at.start < line.end && line.start < at.end)
            };
            for flag in flags.iter().filter(|flag| touches(flag)) {
                who.insert(flag.key.clone(), (change.who.clone(), change.yours));
            }
            let gone = || change.gone.iter().flat_map(|gone| gone.lines()).map(str::trim).filter(|line| !line.is_empty());
            // (who only takes it out doesn't want it any more)
            if change.at.iter().all(Range::is_empty) && gone().all(|line| line.starts_with("#?")) {
                continue;
            }
            // Two may have the same words: then it is the one for what the change is about
            let begins = |at: &Range<usize>| text[..at.start].rfind('\n').map_or(0, |i| i + 1);
            let abouts: Vec<About> = change.at.iter().map(|at| wish::about_line(text, begins(at))).collect();
            let moved = |line: &str| flags.iter().any(|flag| flag.line == line && touches(flag));
            for line in gone().filter(|line| line.starts_with("#?")) {
                // (its end is missing if what came in its place ends as it did)
                let fits = |flag: &&Flag| flag.line.starts_with(line) && !moved(&flag.line);
                let here = done.iter().position(|flag| fits(flag) && abouts.contains(&flag.wish.about));
                if let Some(k) = here.or_else(|| done.iter().position(fits)) {
                    let flag = done.remove(k).clone();
                    let who = change.who.clone();
                    answers.push(Answer { edit: change.edit, who, yours: change.yours, flag, stands: true });
                }
            }
        }
        // Thrown back by somebody, or by who did it
        answers.retain(|answer| flags.iter().all(|flag| flag.key != answer.flag.key));
        for answer in answers.iter_mut() {
            answer.stands = self.house.can_take_back(answer.edit);
        }
        were.clear();
    }

    // ---- bars, tracks and lines

    fn bar(&self, bar: u32) -> f64 {
        self.hand.song.clock.bars.beat(&format!("m{bar}")).unwrap_or(0.0)
    }

    /// The bar this beat is in, or the part, if there is one.
    fn bars_at(&self, beat: f64, part: bool) -> Span {
        let clock = &self.hand.song.clock;
        let parts = clock.sections.values().filter(|s| part && s.0 <= beat && beat < s.1);
        let part = parts.min_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        part.copied().unwrap_or_else(|| {
            let from = clock.bars.line_before(beat);
            (from, clock.bars.line_after(from + INTO_BAR).1)
        })
    }

    /// The numbers of these bars, the first and the last.
    fn count(&self, span: Span) -> (u32, u32) {
        let bars = &self.hand.song.clock.bars;
        let first = bars.line_after(bars.line_before(span.0)).0;
        (first, bars.line_after(span.1).0.max(first + 1) - 1)
    }

    /// The band of what a wish is about, and from where to where that plays.
    fn about(&self, wish: &Wish) -> (Option<String>, Span) {
        let (song, steps, all) = (&self.hand.song, &self.hand.steps, (0.0, self.score.end));
        let under = |s: &&Step| wish.under.contains(&s.place.from);
        let channel = match &wish.about {
            About::Song => return (None, all),
            About::Part(name) => return (None, song.clock.sections.get(name).copied().unwrap_or(all)),
            About::Track(name) => song.tracks.iter().find(|track| track.0 == *name).map(|track| track.1),
            About::Phrase(_) => steps.iter().find(under).map(|s| s.channel),
        };
        let line = 1 + self.hand.text[..wish.under.start].matches('\n').count();
        let ours = |s: &&Step| under(s) || s.part == line && Some(s.channel) == channel;
        let spans = steps.iter().filter(ours).filter(|s| s.end.is_finite()).map(|s| (s.beat, s.end));
        let own = spans.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        let bars = &song.clock.bars;
        let own = own.map(|(a, b)| (bars.line_before(a), bars.line_after(b).1)).filter(|own| own.0 < own.1);
        let band = self.score.bands.iter().find(|band| Some(band.channel) == channel);
        (band.map(|band| band.name.clone()), own.unwrap_or(all))
    }

    /// Where a wish for this goes in the text: the line it stands above, and what that
    /// is about.
    fn above(&self, band: Option<&str>, span: Span) -> (usize, About) {
        let text = &self.hand.text;
        let band = band.and_then(|name| self.score.bands.iter().find(|band| band.name == name));
        let Some(channel) = band.map(|band| band.channel) else {
            let sections = &self.hand.song.clock.sections;
            let mut at = 0;
            for line in text.split_inclusive('\n') {
                let mut words = line.split_whitespace();
                if let (Some("section"), Some(name)) = (words.next(), words.next()) {
                    if sections.get(name).is_some_and(|part| self.count(*part) == self.count(span)) {
                        return (at, About::Part(name.to_string()));
                    }
                }
                at += line.len();
            }
            return (0, About::Song);
        };
        let ours = |at: usize| match wish::about_line(text, at) {
            About::Track(name) => self.hand.song.tracks.iter().any(|t| t.0 == name && t.1 == channel),
            _ => false,
        };
        let begins = |at: usize| text[..at].rfind('\n').map_or(0, |i| i + 1);
        // The line that plays there, if it is one of the track's own. A phrase stands
        // somewhere else, and then it is the first line of the track
        let steps = || self.hand.steps.iter().filter(|s| s.channel == channel && s.by != By::Lane);
        let there = steps().filter(|s| s.beat < span.1 - INTO_BAR && s.end > span.0 + INTO_BAR);
        let there = there.min_by(|a, b| a.beat.total_cmp(&b.beat)).map(|s| begins(s.place.from));
        let near = steps().min_by(|a, b| (a.beat - span.0).abs().total_cmp(&(b.beat - span.0).abs()));
        let part: usize = near.map_or(0, |s| text.split_inclusive('\n').take(s.part - 1).map(str::len).sum());
        let first = text[part..].find('\n').map(|i| part + i + 1);
        let at = there.into_iter().chain(first).find(|at| ours(*at)).unwrap_or(part);
        (at, wish::about_line(text, at))
    }

    // ---- the keys, and the upper edge

    /// Before all other keys, and with a note in the hand only while somebody is typing.
    /// True: that is so, and every key is for this.
    pub(super) fn say_keys(&mut self, ui: &mut egui::Ui, view: &View) -> bool {
        if self.drag.is_none() {
            self.hold_bars(ui, view);
        }
        if self.saying.typing.is_none() {
            if ui.ctx().wants_keyboard_input() {
                return false;
            }
            let letter = |e: &Event| matches!(e, Event::Text(t) if t.starts_with(|c: char| !c.is_whitespace() && !c.is_control()));
            // (held for long it is still one stroke, or a pile of flags would go one by one)
            let back = |e: &Event| matches!(e, Event::Key { key: Key::Backspace | Key::Delete, pressed: true, repeat: false, .. });
            let (letter, back, escape) = ui.input(|i| {
                let command = i.modifiers.command || i.modifiers.ctrl && !i.modifiers.alt;
                let any = |what: &dyn Fn(&Event) -> bool| !command && i.events.iter().any(what);
                (any(&letter), any(&back), i.key_pressed(Key::Escape))
            });
            if back {
                self.throw_back_there(view);
            }
            if escape {
                self.saying.held = None;
            }
            if !letter {
                return false;
            }
            self.said = None;
            let (band, span) = self.meant(view);
            self.saying.typing = Some(Typing { words: String::new(), band, span, of: None });
        }
        self.type_on(ui, view);
        true
    }

    /// The track and the bars that the pointer means.
    fn meant(&self, view: &View) -> (Option<String>, Span) {
        let at = self.pointed.unwrap_or(view.field.left_top() + vec2(LEFT, 0.0));
        let above = at.y <= view.edge();
        let band = self.band_at(view, at);
        let beat = self.beat_at(view, at);
        let bar = self.bars_at(beat, false);
        let seen = view.zoom * (bar.1 - bar.0) >= BAR_SEEN as f64;
        let span = self.saying.held.unwrap_or_else(|| self.bars_at(beat, above || !seen));
        (band.map(|band| band.name.clone()), span)
    }

    /// The band there. Along the upper edge, and beside all of them, there is none.
    fn band_at(&self, view: &View, at: Pos2) -> Option<&Band> {
        let lane = view.lane_at(at.y, &self.score);
        let on_it = at.y > view.edge() && (at.y - view.lane_y(lane)).abs() <= 0.5 * view.lane;
        self.score.bands.get(lane).filter(|_| on_it)
    }

    fn beat_at(&self, view: &View, at: Pos2) -> f64 {
        view.beat(at.x).min(self.score.end - INTO_BAR).max(0.0)
    }

    /// Some bars are held along the upper edge, and a flag is taken by a click.
    fn hold_bars(&mut self, ui: &egui::Ui, view: &View) {
        let (down, pressed, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.latest_pos()));
        let Some(at) = at else { return };
        // (a click into the words that are being typed is for them, whatever lies under them)
        let words = self.saying.typed.is_some_and(|r| r.contains(at));
        if pressed && view.field.contains(at) && !words {
            if let Some(flag) = self.saying.at(at).map(|k| self.saying.flags[k].clone()) {
                let Flag { wish, key, band, span, .. } = flag;
                self.saying.typing = Some(Typing { words: wish.words, band, span, of: Some(key) });
            } else if at.y <= view.edge() {
                self.saying.along = Some(Along { from: at, moved: false });
            } else {
                self.saying.held = None;
            }
        }
        let Some(mut along) = self.saying.along.take() else { return };
        along.moved |= (at.x - along.from.x).abs() > STILL;
        let ends = [along.from, at].map(|at| self.beat_at(view, at));
        if along.moved {
            let [a, b] = ends.map(|beat| self.bars_at(beat, false));
            self.saying.held = Some((a.0.min(b.0), a.1.max(b.1)));
        }
        if down {
            self.saying.along = Some(along);
        } else if !along.moved {
            let part = self.bars_at(ends[0], true);
            self.saying.held = self.saying.held.is_none().then_some(part);
        }
    }

    /// The words get this frame's keys, and all of them.
    fn type_on(&mut self, ui: &mut egui::Ui, view: &View) {
        let Some(mut typing) = self.saying.typing.take() else { return };
        let id = Id::new("a wish");
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (left, y, [from, to]) = self.stands(view, typing.band.as_deref(), typing.span).unwrap_or_else(|| {
            let at = view.field.left_top() + vec2(LEFT, 0.75 * OVER);
            (at.x, at.y, [at.x; 2])
        });
        ui.memory_mut(|m| m.request_focus(id));
        let field = view.field.shrink(8.0);
        let wide = (to - from).max(1.5 * WIDE).min(field.right() - left);
        let rect = Rect::from_min_size(pos2(left, y), vec2(wide, ROW));
        let mut over = ui.new_child(UiBuilder::new().layer_id(LayerId::new(Order::Foreground, id)).max_rect(rect));
        let painter = over.painter().clone();
        // (it lies under the words, and is only as wide as they are: beside it others say something)
        let ground = painter.add(Shape::Noop);
        pole(&painter, rect, [from, to], YOU);
        let words = TextEdit::singleline(&mut typing.words).id(id).font(FontId::proportional(SIZE)).text_color(YOU);
        over.add(words.frame(false).margin(Margin::ZERO).char_limit(LONGEST).desired_width(wide));
        let long = painter.layout_no_wrap(typing.words.clone(), FontId::proportional(SIZE), YOU).size().x;
        let typed = Rect::from_min_size(rect.min, vec2((long + 4.0).min(wide), ROW)).expand2(vec2(8.0, 2.0));
        painter.set(ground, Shape::rect_filled(typed, CornerRadius::same(6), Color32::from_black_alpha(215)));
        self.saying.typed = Some(typed);
        ui.input_mut(|i| {
            i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut));
        });
        if !enter && !escape {
            self.saying.typing = Some(typing);
            return;
        }
        ui.memory_mut(|m| m.surrender_focus(id));
        self.saying.typed = None;
        if enter {
            self.saying.held = None;
            self.wish_it(typing);
        }
    }

    /// Enter.
    fn wish_it(&mut self, typing: Typing) {
        let (text, bars) = (&self.hand.text, self.count(typing.span));
        let splice = if let Some(key) = &typing.of {
            let Some(flag) = self.saying.flags.iter().find(|flag| flag.key == *key) else {
                return self.remark("somebody has just done that, or said it in other words", None);
            };
            let old = &flag.wish;
            wish::reword(text, old, old.bars.unwrap_or(bars), &typing.words).or_else(|| wish::unsay(text, old))
        } else if typing.words.trim().is_empty() {
            None
        } else {
            let (above, about) = self.above(typing.band.as_deref(), typing.span);
            Some(wish::wish(text, above, bars, &typing.words, &about))
        };
        if let Some(splice) = splice.filter(|s| s.old != s.new) {
            self.change(vec![splice]);
            self.saying.sent = Some(typing).filter(|typing| typing.of.is_none());
        }
    }

    /// Backspace: a flag goes, or what was done for one.
    fn throw_back_there(&mut self, view: &View) {
        let Some(at) = self.pointed else { return };
        if let Some(k) = self.saying.at(at) {
            if let Some(splice) = wish::unsay(&self.hand.text, &self.saying.flags[k].wish) {
                self.change(vec![splice]);
            }
        } else if let Some(k) = self.done_at(view, at) {
            // (it is an answer until the wish is back)
            self.take_back(self.saying.answers[k].edit);
        }
    }

    /// The last wish that was done here.
    fn done_at(&self, view: &View, at: Pos2) -> Option<usize> {
        let beat = view.beat(at.x);
        let band = self.band_at(view, at);
        let here = |answer: &Answer| {
            let Flag { band: its, span, .. } = &answer.flag;
            let on_it = its.is_none() || band.map(|band| &band.name) == its.as_ref();
            answer.stands && on_it && span.0 <= beat && beat < span.1
        };
        let k = self.saying.answers.iter().rposition(here)?;
        // (one sign at a time, and a key does only what is written there)
        let flag = &self.saying.answers[k].flag;
        (!self.others.waits(flag.band.as_deref(), flag.span)).then_some(k)
    }

    // ---- the drawing

    /// Where words for these bars stand: how far left, their upper edge, and the bars.
    /// None: out of sight.
    fn stands(&self, view: &View, band: Option<&str>, span: Span) -> Option<(f32, f32, [f32; 2])> {
        let (field, ends) = (view.field, [view.x(span.0), view.x(span.1)]);
        if ends[1] < field.left() || ends[0] > field.right() {
            return None;
        }
        let lane = band.and_then(|name| self.score.bands.iter().position(|band| band.name == name));
        let y = match lane {
            Some(lane) => view.lane_y(lane) - 0.5 * view.lane,
            None => view.edge() - 2.0,
        };
        let seen = (view.edge()..field.bottom() - ROW).contains(&y) || lane.is_none();
        let still = lane.is_some_and(|lane| view.lane_y(lane) + 0.5 * view.lane > view.edge() + ROW) && y < view.edge();
        (seen || still).then(|| (ends[0].max(field.left() + 14.0) + 6.0, y.max(view.edge() - 2.0), ends))
    }

    fn color(&self, key: &str) -> Color32 {
        match self.saying.who.get(key) {
            Some((_, true)) => YOU,
            Some((who, false)) => self.others.color(who).ink(),
            None => TXT_LOW,
        }
    }

    /// Whose wish that was, said of who did it.
    fn whose(&self, answer: &Answer) -> String {
        match self.saying.who.get(&answer.flag.key) {
            Some((_, true)) if answer.yours => "your own".into(),
            Some((_, true)) => "your".into(),
            Some((who, _)) if called(who) == others::FILE => "a".into(),
            Some((who, _)) if *who == answer.who => "their own".into(),
            Some((who, _)) => format!("{}'s", others::named(who)),
            None => "a".into(),
        }
    }

    /// The flags, the bars that are held, and what was done where the pointer is.
    pub(super) fn draw_say(&mut self, painter: &Painter, view: &View) {
        if let Some(held) = self.saying.held {
            let (from, to) = (view.x(held.0), view.x(held.1));
            let bars = Rect::from_x_y_ranges(from..=to, view.field.y_range());
            painter.rect_filled(bars, CornerRadius::ZERO, YOU.gamma_multiply(0.07));
            painter.hline(from..=to, view.edge(), Stroke::new(2.0_f32, YOU));
        }
        let mut seen: Vec<(Rect, usize)> = Vec::new();
        let typed = self.saying.typing.as_ref().and_then(|typing| typing.of.as_ref());
        for (k, flag) in self.saying.flags.iter().enumerate().filter(|(_, flag)| Some(&flag.key) != typed) {
            let who = match self.saying.who.get(&flag.key) {
                Some((who, false)) => others::named(who) + ": ",
                _ => String::new(),
            };
            let words = [who.as_str(), &flag.wish.words, ""];
            let taken: Vec<Rect> = seen.iter().map(|(r, _)| *r).collect();
            if let Some(rect) = self.draw_words(painter, view, (flag.band.as_deref(), flag.span), words, self.color(&flag.key), &taken) {
                seen.push((rect, k));
            }
        }
        let taken: Vec<Rect> = seen.iter().map(|(r, _)| *r).collect();
        if let Some(sent) = &self.saying.sent {
            self.draw_words(painter, view, (sent.band.as_deref(), sent.span), ["", &sent.words, ""], YOU, &taken);
        }
        // What nobody can see: that it can be thrown back
        let done = self.pointed.filter(|_| self.saying.typing.is_none() && self.drag.is_none());
        let done = done.filter(|at| seen.iter().all(|(r, _)| !r.contains(*at)));
        if let Some(answer) = done.and_then(|at| self.done_at(view, at)).map(|k| &self.saying.answers[k]) {
            let who = if answer.yours { "You".to_string() } else { others::named(&answer.who) };
            let wish = answer.flag.wish.words.as_str();
            let stop = if wish.ends_with(['.', '!', '?', '…']) { "" } else { "." };
            let (who, key) = (format!("{who} did {} wish: ", self.whose(answer)), format!("{stop} {BACK} undoes it."));
            let words = [who.as_str(), wish, &key];
            self.draw_words(painter, view, (answer.flag.band.as_deref(), answer.flag.span), words, TXT_LOW, &taken);
        }
        self.saying.seen = seen;
    }

    /// A flag with these words, under those that are there already. If there is no room for
    /// all of them, the ones in the middle are cut short.
    fn draw_words(
        &self,
        painter: &Painter,
        view: &View,
        (band, span): (Option<&str>, Span),
        [front, words, back]: [&str; 3],
        color: Color32,
        taken: &[Rect],
    ) -> Option<Rect> {
        let (left, mut y, ends) = self.stands(view, band, span)?;
        let (font, right) = (FontId::proportional(SIZE), view.field.right() - 8.0);
        let long = |text: &str| painter.fonts(|fonts| text.chars().map(|c| fonts.glyph_width(&font, c)).sum::<f32>());
        let most = (ends[1] - left).max(WIDE).min(right - left);
        let mut room = (most - long(front) - long(back)).max(WORDS);
        let mut words = words.to_string();
        if long(&words) > room {
            room -= long("…");
            let fits = |c: &char| {
                room -= long(&c.to_string());
                room >= 0.0
            };
            words = words.chars().take_while(fits).collect::<String>().trim_end().to_string() + "…";
        }
        let text = painter.layout_no_wrap([front, &words, back].concat(), font.clone(), color);
        let left = left.min(right - text.size().x).max(view.field.left() + 8.0);
        let place = |y: f32| Rect::from_min_size(pos2(left, y), vec2(text.size().x, ROW));
        while taken.iter().any(|r| r.expand2(vec2(8.0, -1.0)).intersects(place(y))) {
            y += ROW;
        }
        let rect = place(y);
        painter.rect_filled(rect.expand2(vec2(6.0, -1.0)), CornerRadius::same(5), Color32::from_black_alpha(130));
        pole(painter, rect, ends, color);
        painter.galley(pos2(left, rect.center().y - 0.5 * text.size().y), text, color);
        Some(rect)
    }
}

/// The bars a flag is for, and its pole.
fn pole(painter: &Painter, words: Rect, [from, to]: [f32; 2], color: Color32) {
    let (thin, y) = (Stroke::new(1.5_f32, color.gamma_multiply(0.8)), words.bottom());
    painter.hline(from..=to, y, thin);
    painter.vline(from, y - ROW + 3.0..=y + 6.0, thin);
    painter.vline(to, y..=y + 6.0, thin);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{File, Player};
    use super::*;

    /// Four bars of keys in one line and two in another, and drums.
    const SONG: &str = "bpm 120\nsection A 0..16\nsection B 16..24\n\
                        track keys\n(C4:1 [E4 G4]:1 R:2)x4\nA4:4 G4:4\n\
                        track beat kit=909\n(BD SD:0.5 CH:0.5)x12\n";

    fn with(above: &str, line: &str) -> String {
        SONG.replace(above, &format!("{line}\n{above}"))
    }

    /// Where this beat is, on the lane of a track or over all of them.
    fn place(player: &Player, track: Option<&str>, beat: f64) -> Pos2 {
        let view = player.view();
        let bands = &player.page.score.bands;
        let y = track.map_or(view.edge() - 30.0, |name| view.lane_y(bands.iter().position(|b| b.name == name).unwrap()));
        pos2(view.x(beat), y)
    }

    fn point(player: &mut Player, track: Option<&str>, beat: f64) {
        let at = place(player, track, beat);
        player.frame(vec![Event::PointerMoved(at)]);
    }

    /// As a keyboard does it: each key with its letter.
    fn strike(player: &mut Player, words: &str) {
        for letter in words.chars() {
            let key = if letter == ' ' { Key::Space } else { Key::from_name(&letter.to_uppercase().to_string()).unwrap() };
            let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            player.frame(vec![event(true), Event::Text(letter.to_string())]);
            player.frame(vec![event(false)]);
        }
    }

    fn click(player: &mut Player, at: Pos2) {
        player.frame(vec![Event::PointerMoved(at)]);
        player.drag(at, vec2(0.0, 0.0));
    }

    /// Point, type, Enter: one line in the file, right above the notes, and a flag. The
    /// song stands still all the while, and Cmd-Z takes it back.
    #[test]
    fn words_become_a_line_above_the_notes() {
        let file = File::new("wish", SONG);
        let mut player = Player::new(&file);
        point(&mut player, Some("keys"), 5.0);
        strike(&mut player, "less busy");
        assert_eq!(player.page.saying.typing.as_ref().map(|t| t.words.as_str()), Some("less busy"));
        assert!(player.page.saying.typed.is_some_and(|r| r.width() < 120.0), "it covers what stands beside it");
        assert_eq!(file.text(), SONG, "it is said before Enter");
        assert!(player.line().said().is_none(), "a space between two words has played the song");
        player.press(Modifiers::NONE, Key::Enter);
        assert!(player.page.saying.typing.is_none());
        assert_eq!(file.text(), with("(C4", "#? 2 less busy"));
        assert!(player.find("less busy").is_some());
        // and another one for the line below that
        point(&mut player, Some("keys"), 18.0);
        strike(&mut player, "up");
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), with("(C4", "#? 2 less busy").replace("A4:4", "#? 5 up\nA4:4"));
        player.press(Modifiers::COMMAND, Key::Z);
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(file.text(), SONG);
        assert!(player.find("less busy").is_none());
        // without words Space is Space again
        player.press(Modifiers::NONE, Key::Space);
        assert!(player.line().said().is_some());
    }

    /// The bars always stand in front, so a number that is typed is a word like any other.
    #[test]
    fn a_number_that_is_typed_is_no_bar() {
        let file = File::new("number", SONG);
        let mut player = Player::new(&file);
        point(&mut player, Some("keys"), 5.0);
        strike(&mut player, "3 more notes");
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), with("(C4", "#? 2 3 more notes"));
        let wish = &player.page.saying.flags[0].wish;
        assert_eq!((wish.bars, wish.words.as_str()), (Some((2, 2)), "3 more notes"));
        assert!(player.find("3 more notes").is_some());
    }

    /// Nothing sounds different, so what plays gets no new text.
    #[test]
    fn a_song_that_plays_goes_on() {
        let file = File::new("goes-on", SONG);
        let mut player = Player::playing(&file);
        while player.line().said().is_some() {}
        point(&mut player, Some("keys"), 5.0);
        strike(&mut player, "less");
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), with("(C4", "#? 2 less"));
        assert!(player.line().said().is_none(), "the song was sent again for a comment");
        assert!(player.page.now().is_some());
    }

    #[test]
    fn escape_and_nothing_was_said() {
        let file = File::new("unsaid", SONG);
        let mut player = Player::new(&file);
        point(&mut player, Some("beat"), 1.0);
        strike(&mut player, "no");
        player.press(Modifiers::NONE, Key::Escape);
        assert!(player.page.saying.typing.is_none());
        // nor by Enter alone, or with nothing but spaces
        player.press(Modifiers::NONE, Key::Enter);
        strike(&mut player, "a");
        player.press(Modifiers::NONE, Key::Backspace);
        strike(&mut player, "  ");
        player.press(Modifiers::NONE, Key::Enter);
        assert!(player.page.saying.typing.is_none());
        assert_eq!(file.text(), SONG);
    }

    /// Bars held along the upper edge are for all tracks there, and for one track over
    /// its band. A click holds a part.
    #[test]
    fn some_bars_are_held_along_the_upper_edge() {
        let file = File::new("held", SONG);
        let mut player = Player::new(&file);
        let (from, to) = (place(&player, None, 5.0), place(&player, None, 11.0));
        player.drag(from, to - from);
        assert_eq!(player.page.saying.held, Some((4.0, 12.0)));
        strike(&mut player, "warmer");
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), format!("#? 2-3 warmer\n{SONG}"));
        assert_eq!(player.page.saying.held, None);

        let from = place(&player, None, 5.0);
        player.drag(from, to - from);
        point(&mut player, Some("beat"), 20.0);
        strike(&mut player, "less");
        player.press(Modifiers::NONE, Key::Enter);
        let beat = "(BD";
        assert_eq!(file.text(), format!("#? 2-3 warmer\n{}", with(beat, "#? 2-3 less")));

        let part = place(&player, None, 17.0);
        click(&mut player, part);
        assert_eq!(player.page.saying.held, Some((16.0, 24.0)));
        strike(&mut player, "big");
        player.press(Modifiers::NONE, Key::Enter);
        assert!(file.text().contains("#? 5-6 big\nsection B"), "{}", file.text());
    }

    /// A click opens a flag, and Backspace takes one away.
    #[test]
    fn a_flag_is_said_in_other_words_or_goes() {
        let file = File::new("reword", &with("(C4", "#? 2 less"));
        let mut player = Player::new(&file);
        let at = player.find("less").unwrap() + vec2(4.0, 6.0);
        click(&mut player, at);
        strike(&mut player, " busy");
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), with("(C4", "#? 2 less busy"));
        let at = player.find("less").unwrap() + vec2(4.0, 6.0);
        player.frame(vec![Event::PointerMoved(at)]);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), SONG);
    }

    /// Whoever takes the line out and writes something has done it, and there it can be
    /// thrown back: the notes and the wish return. Whoever only takes it out has not.
    #[test]
    fn what_was_done_for_a_wish_can_be_thrown_back() {
        let wished = with("(C4", "#? 2 less busy");
        let done = SONG.replace("(C4:1 [E4 G4]:1 R:2)x4", "(C4:4)x4");
        let file = File::new("done", &wished);
        let mut player = Player::new(&file);
        for (now, flags, answers) in [(SONG, 0, 0), (wished.as_str(), 1, 0), (done.as_str(), 0, 1)] {
            file.write(now);
            player.look();
            assert_eq!(player.page.hand.text, now);
            assert_eq!(player.page.saying.flags.len(), flags, "{now}");
            assert_eq!(player.page.saying.answers.len(), answers, "{now}");
            if flags > 0 {
                assert!(player.find("The file: less busy").is_some(), "nobody knows who has said it");
            }
            point(&mut player, Some("keys"), 6.0);
            let says = format!("The file did a wish: less busy. {BACK} undoes it.");
            assert_eq!(player.find(&says).is_some(), answers > 0);
        }
        // on another track, or in another bar, it is nobody's
        for (track, beat) in [("beat", 6.0), ("keys", 9.0)] {
            point(&mut player, Some(track), beat);
            assert_eq!(player.find("undoes it"), None);
            player.press(Modifiers::NONE, Key::Backspace);
            assert_eq!(file.text(), done);
        }
        point(&mut player, Some("keys"), 6.0);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), wished);
        assert!(player.page.saying.answers.is_empty() && player.find("less busy").is_some());
        // (and that was your own change)
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(file.text(), done);
    }

    /// It is known which change has done which wish.
    #[test]
    fn an_answer_belongs_to_its_wish() {
        let answers = |wished: &str, done: &str| {
            let file = File::new("answers", wished);
            let mut player = Player::new(&file);
            file.write(done);
            player.look();
            let bands = player.page.saying.answers.iter().map(|answer| answer.flag.band.clone().unwrap());
            bands.collect::<Vec<_>>()
        };
        // what comes in its place may end as it did
        let wished = with("A4:4", "#? 6 end on G4:4");
        assert_eq!(answers(&wished, &SONG.replace("A4:4 G4:4", "A4:2 B4:2 G4:4\nR:1 A4:3 G4:4")), ["keys"]);
        // in other words, or for somebody else, it is a wish as before
        assert_eq!(answers(&wished, &with("A4:4", "#? 6 end on E4:4")), [""; 0]);
        assert_eq!(answers(&with("(C4", "#? 2 less"), &with("(BD", "#? 2 less")), [""; 0]);

        // Two with the same words, done one after the other and heard at once: each is
        // thrown back at its own place
        let wished = with("(C4", "#? 2 less").replace("(BD", "#? 2 less\n(BD");
        let beat = with("(C4", "#? 2 less").replace("(BD SD:0.5 CH:0.5)x12", "(BD:2)x12");
        let both = beat.replace("#? 2 less\n(C4:1 [E4 G4]:1 R:2)x4", "(C4:4)x4");
        let file = File::new("twins", &wished);
        let mut player = Player::new(&file);
        for text in [&beat, &both] {
            let before = player.page.house.version();
            file.write(text);
            let since = Instant::now();
            while player.page.house.version() == before {
                assert!(since.elapsed() < Duration::from_secs(10), "it never came");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        player.look();
        assert_eq!(player.page.saying.answers.len(), 2);
        point(&mut player, Some("keys"), 5.0);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), beat);
        point(&mut player, Some("beat"), 5.0);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), wished);
    }

    /// You, Lark and Wren: it is said who did whose wish. However narrow the bars and long
    /// the wish, what the key does can be read.
    #[test]
    fn it_is_said_who_did_whose_wish() {
        let file = File::new("whose", SONG);
        let mut player = Player::new(&file);
        let [lark, wren] = ["lark", "wren"].map(|name| House::open(&file.path(), Some(name)).unwrap());
        player.until("Lark and Wren", |page| page.here.len() == 2);
        let does = |player: &mut Player, house: &House, old: &str, new: &str| {
            let since = Instant::now();
            while !house.news(0).text.contains(old) {
                assert!(since.elapsed() < Duration::from_secs(10), "{old:?} never came");
                std::thread::sleep(Duration::from_millis(2));
            }
            let news = house.news(0);
            let at = news.text.find(old).unwrap();
            house.edit(news.version, &[Splice { at, old: old.to_string(), new: new.to_string() }]).unwrap();
            player.until(new, |page| page.hand.text.contains(new) && (new.contains(old) || !page.hand.text.contains(old)));
        };
        point(&mut player, Some("keys"), 5.0);
        strike(&mut player, "less busy");
        player.press(Modifiers::NONE, Key::Enter);
        does(&mut player, &lark, "#? 2 less busy\n(C4:1 [E4 G4]:1 R:2)x4", "(C4:4)x4");
        let says = format!("Lark did your wish: less busy. {BACK} undoes it.");
        assert!(player.find(&says).is_some());

        does(&mut player, &wren, "A4:4 G4:4", "#? 5 and up?\nA4:4 G4:4");
        does(&mut player, &wren, "#? 5 and up?\nA4:4 G4:4", "C5:4 G4:4");
        point(&mut player, Some("keys"), 17.0);
        let says = format!("Wren did their own wish: and up? {BACK} undoes it.");
        assert!(player.find(&says).is_some());

        // in the last bar, at the edge of the window
        let long = "#? 6 fewer of them, and the last one rings until the song is over and everybody has gone home\n(BD";
        does(&mut player, &wren, "(BD", long);
        does(&mut player, &lark, &format!("{long} SD:0.5 CH:0.5)x12"), "(BD:2)x12");
        point(&mut player, Some("beat"), 21.0);
        let output = player.frame(vec![]);
        let says = |text: &str| text.starts_with("Lark did Wren's wish: fewer") && text.ends_with(&format!("…. {BACK} undoes it."));
        let sign = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if says(t.galley.text()) => Some(s.shape.visual_bounding_rect()),
            _ => None,
        });
        let (sign, field) = (sign.expect("nothing says so"), player.view().field);
        assert!(field.contains_rect(sign), "{sign:?} is not all in {field:?}");
    }

    /// Two signs would belong at one place: the one about your own note comes first, and as
    /// long as that waits the key of the other one does nothing.
    #[test]
    fn a_note_that_waits_comes_before_what_was_done() {
        let (wished, done) = (with("A4:4", "#? 5 higher"), SONG.replace("A4:4", "B4:4"));
        let file = File::new("order", &wished);
        let mut player = Player::new(&file);
        let at = player.note(16.0, 69.0).center();
        let down = player.up(-2.0);
        player.take(at, down);
        file.write(&done);
        player.look();
        player.button(at + down, false);
        assert_eq!((file.text(), player.page.saying.answers.len()), (done.clone(), 1));
        let mine = "The file was first. Enter puts yours there.";
        assert!(player.find(mine).is_some());
        assert_eq!(player.find("undoes it"), None);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), done, "a key did what is written nowhere");

        // Enter, and theirs is gone: there is nothing to undo. One step back, and it is there
        player.press(Modifiers::NONE, Key::Enter);
        assert_eq!(file.text(), SONG.replace("A4:4", "G4:4"));
        assert_eq!(player.find("undoes it"), None);
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(file.text(), done);
        assert_eq!(player.find(mine), None);
        assert!(player.find(&format!("The file did a wish: higher. {BACK} undoes it.")).is_some());
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), wished);
    }

    /// Backspace that is held takes one flag, not the pile. A click into words that lie
    /// over a flag is for the words.
    #[test]
    fn one_stroke_is_for_one_flag() {
        let file = File::new("pile", &with("(C4", "#? 2 less\n#? 2 warm"));
        let mut player = Player::new(&file);
        let at = player.find("less").unwrap() + vec2(4.0, 6.0);
        point(&mut player, Some("keys"), 5.0);
        strike(&mut player, "up");
        click(&mut player, at);
        assert_eq!(player.page.saying.typing.as_ref().map(|t| (t.words.as_str(), t.of.is_none())), Some(("up", true)));
        player.press(Modifiers::NONE, Key::Escape);

        player.frame(vec![Event::PointerMoved(at)]);
        for repeat in [false, true, true] {
            let (key, modifiers) = (Key::Backspace, Modifiers::NONE);
            player.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat, modifiers }]);
            player.look();
        }
        assert_eq!(file.text(), with("(C4", "#? 2 warm"));
    }

    /// A flag stands at the bars it names, also where its track is silent.
    #[test]
    fn a_flag_stands_where_its_line_plays() {
        for (above, line, track, span) in [
            ("(C4", "#? 2-3 a", Some("keys"), (4.0, 12.0)),
            ("(C4", "#? a", Some("keys"), (0.0, 16.0)),
            ("(C4", "#? 5 a", Some("keys"), (16.0, 20.0)),
            ("A4:4", "#? 6 a", Some("keys"), (20.0, 24.0)),
            ("track beat", "#? a", Some("beat"), (0.0, 24.0)),
            ("section B", "#? a", None, (16.0, 24.0)),
            ("bpm", "#? 3 a", None, (8.0, 12.0)),
            ("bpm", "#? 7-9 a", None, (20.0, 24.0)),
        ] {
            let file = File::new("stands", &with(above, line));
            let page = file.page();
            let flag = &page.saying.flags[0];
            assert_eq!((flag.band.as_deref(), flag.span), (track, span), "{line} above {above}");
        }
    }

    /// What a change costs the window when ten wishes are done and much has been written.
    #[test]
    #[ignore = "a clock"]
    fn how_long_ten_answers_take() {
        let song = std::fs::read_to_string("songs/one-note-at-a-time.song").unwrap();
        assert!(song.ends_with('\n'));
        let file = File::new("clock", &song);
        let mut player = Player::new(&file);
        let change = |player: &Player, at: usize, old: &str, new: &str| {
            let (house, splice) = (&player.page.house, Splice { at, old: old.to_string(), new: new.to_string() });
            house.edit(house.version(), &[splice]).unwrap().expect("nothing has changed");
        };
        let wishes: Vec<String> = (1..=10).map(|bar| format!("#? {bar} softer\n")).collect();
        change(&player, song.len(), "", &wishes.concat());
        player.look();
        for (k, wish) in wishes.iter().enumerate() {
            let at = player.page.hand.text.find(wish.as_str()).unwrap();
            change(&player, at, wish, &format!("# softer now: {k}\n"));
            player.look();
        }

        // One letter after the other in what the song says about itself
        let (mut letters, mut begins): (Vec<(usize, char)>, usize) = (Vec::new(), 0);
        for line in song.split_inclusive('\n') {
            let small = line.char_indices().filter(|(_, c)| line.starts_with("# ") && c.is_ascii_lowercase());
            letters.extend(small.map(|(at, c)| (begins + at, c)));
            begins += line.len();
        }
        let mut turn = 0;
        let mut write = |player: &Player| {
            let k = turn % letters.len();
            let (at, old) = letters[k];
            let new = if old == 'z' { 'a' } else { (old as u8 + 1) as char };
            change(player, at, &old.to_string(), &new.to_string());
            (letters[k].1, turn) = (new, turn + 1);
        };
        for all in [100, 1000, 10000] {
            while player.page.house.version() < all {
                write(&player);
            }
            while player.page.looked != player.page.house.version() {
                std::thread::sleep(Duration::from_millis(1));
                player.frame(vec![]);
            }
            let mut frames = |player: &mut Player| {
                let mut took = Vec::new();
                for _ in 0..100 {
                    write(player);
                    while player.page.looked != player.page.house.version() {
                        std::thread::sleep(Duration::from_millis(1));
                        let start = Instant::now();
                        player.frame(vec![]);
                        let time = start.elapsed().as_secs_f64() * 1e3;
                        if player.page.looked == player.page.house.version() {
                            took.push(time);
                        }
                    }
                }
                took.sort_by(f64::total_cmp);
                (took[took.len() / 2], took[took.len() - 1])
            };
            let answers = &player.page.saying.answers;
            assert!(answers.len() == 10 && answers.iter().all(|answer| answer.stands));
            let start = Instant::now();
            for answer in answers {
                assert!(std::hint::black_box(player.page.house.can_take_back(answer.edit)));
            }
            let asked = start.elapsed().as_secs_f64() * 1e3;
            let with = frames(&mut player);
            let answers = std::mem::take(&mut player.page.saying.answers);
            let without = frames(&mut player);
            player.page.saying.answers = answers;
            println!("{all} changes, ten answers: {asked:.3} ms to ask for them");
            println!("  a frame with a change: {:.2} ms, at most {:.2}", with.0, with.1);
            println!("  the same with no answers: {:.2} ms, at most {:.2}", without.0, without.1);
        }
    }

    /// Where the time of a frame goes, part by part: with a change, with none, and with a
    /// note in the hand, from afar and close up.
    #[test]
    #[ignore = "a clock"]
    fn where_a_frame_goes() {
        const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 700.0) };
        let ms = |start: Instant| start.elapsed().as_secs_f64() * 1e3;
        let told = |name: &str, mut took: Vec<f64>| {
            took.sort_by(f64::total_cmp);
            println!("  {name:<44} {:>8.3} {:>8.3}", took[took.len() / 2], took[took.len() - 1]);
        };
        let song = std::fs::read_to_string("songs/one-note-at-a-time.song").unwrap();
        let file = File::new("parts", &song);
        let mut player = Player::new(&file);
        let (hand, score) = (Arc::clone(&player.page.hand), Arc::clone(&player.page.score));
        let all: usize = score.bands.iter().map(|band| band.bodies.len()).sum();
        println!("{all} notes, {} bands, {} steps, {} bytes", score.bands.len(), hand.steps.len(), song.len());
        println!("  {:<44} {:>8} {:>8}", "ms", "median", "longest");

        // What the thread beside the window does
        let place = if song.starts_with("# ") { 2 } else { song.find("\n# ").unwrap() + 3 };
        let other = format!("{}x{}", &song[..place], &song[place..]);
        let (mut reads, mut lays, mut goes) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..40 {
            let start = Instant::now();
            let read = hand.again(&other).unwrap();
            reads.push(ms(start));
            let start = Instant::now();
            let laid = Score::of(&read, Some(&score), None);
            lays.push(ms(start));
            let start = Instant::now();
            drop((read, laid));
            goes.push(ms(start));
        }
        println!("beside the window");
        told("the text read again", reads);
        told("notes and bands laid out", lays);
        told("both let go again", goes);

        // The band with the most notes, and one of them from its middle
        let lane = (0..score.bands.len()).filter(|lane| !score.bands[*lane].drums);
        let lane = lane.max_by_key(|lane| score.bands[*lane].bodies.len()).unwrap();
        let body = score.bands[lane].bodies[score.bands[lane].bodies.len() / 2].clone();
        println!("the band in hand has {} notes", score.bands[lane].bodies.len());
        let closest = paint::closest(SCREEN, score.end);
        let mut letter = 'x';
        let house = &player.page.house;
        house.edit(house.version(), &[Splice { at: place, old: String::new(), new: letter.to_string() }]).unwrap();
        player.look();

        for closer in [0.0, 0.25 * closest, 0.5 * closest, closest - 1.4] {
            player.page.closer = closer;
            let near = View::new(SCREEN, player.page.extent, closer, 1.0);
            let wide = (SCREEN.width() as f64 / near.zoom).min(score.end);
            player.page.from = (body.beat - 0.5 * wide).max(0.0);
            (player.page.top, player.page.seen) = (350.0 - lane as f32 * near.lane, None);
            player.frame(vec![]);
            player.frame(vec![]);
            let view = player.view();
            let seen = |b: &&Body| view.x(b.end) >= -60.0 && view.x(b.beat) <= SCREEN.right() && b.end > b.beat;
            let count: usize = player.page.lanes(&view).map(|lane| score.bands[lane].bodies.iter().filter(seen).count()).sum();
            println!("closer {closer:.2} of {closest:.2}: {count} notes in view, {} lanes", player.page.lanes(&view).count());

            // A change that moves no note
            let (mut takes, mut frames, mut arrives) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..60 {
                let new = if letter == 'x' { 'y' } else { 'x' };
                let begin = Instant::now();
                let house = &player.page.house;
                let splice = Splice { at: place, old: letter.to_string(), new: new.to_string() };
                house.edit(house.version(), &[splice]).unwrap().expect("nothing has changed");
                letter = new;
                while player.page.looked != player.page.house.version() {
                    if let Some(came) = player.page.runner.came() {
                        arrives.push(ms(begin));
                        let start = Instant::now();
                        player.page.takes(came);
                        takes.push(ms(start));
                    } else if player.page.runner.is_out() {
                        std::thread::sleep(Duration::from_micros(100));
                    } else {
                        player.page.runner.send(Errand::Look);
                    }
                }
                let start = Instant::now();
                player.frame(vec![]);
                frames.push(ms(start));
            }
            told("a change: until the window has it", arrives);
            told("a change: the window takes it", takes);
            told("a change: the frame after it", frames);
            let still = |player: &mut Player| {
                let start = Instant::now();
                player.frame(vec![]);
                ms(start)
            };
            told("a frame with nothing new", (0..60).map(|_| still(&mut player)).collect());

            // The same frame, part by part
            let light = Light { screen: view.field, lamps: &[] };
            let page = &player.page;
            let lanes: Vec<usize> = page.lanes(&view).collect();
            let time = |what: &dyn Fn()| -> Vec<f64> {
                (0..40).map(|_| { let start = Instant::now(); what(); ms(start) }).collect()
            };
            told("  the bands: where their edges are", time(&|| {
                lanes.iter().for_each(|lane| drop(std::hint::black_box(Edges::of(&view, page.band(*lane), *lane))));
            }));
            told("  the bands: edges and triangles", time(&|| drop(std::hint::black_box(page.paint_copper(&view, &light)))));
            let forms = || -> Vec<paint::Form> {
                let there = lanes.iter().flat_map(|lane| page.band(*lane).bodies.iter().filter(seen).map(move |b| (*lane, b)));
                there.map(|(lane, b)| page.form(&view, page.band(lane), lane, b)).collect()
            };
            told("  the notes: their forms", time(&|| drop(std::hint::black_box(forms()))));
            let known = forms();
            told("  the notes: triangles of these forms", time(&|| {
                let mut mesh = Mesh::default();
                known.iter().for_each(|form| paint::note(&mut mesh, &view, &light, form, page.metal(0)));
                std::hint::black_box(mesh);
            }));
            told("  the notes: as the window does it", time(&|| drop(std::hint::black_box(page.paint_notes(&view, &light)))));

            let (mut names, mut parts, mut says, mut others) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let edges = player.page.paint_copper(&view, &light).edges;
            for _ in 0..40 {
                let page = &mut player.page;
                let input = eframe::egui::RawInput { screen_rect: Some(SCREEN), focused: true, ..Default::default() };
                let _ = player.ctx.run(input, |ctx| {
                    let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
                    bare.show(ctx, |ui| {
                        let painter = ui.painter_at(view.field);
                        let start = Instant::now();
                        page.draw_names(&painter, &view, None, &edges);
                        names.push(ms(start));
                        let start = Instant::now();
                        page.draw_parts(&painter, &view);
                        page.draw_said(&painter, &view);
                        page.draw_space(&painter, &view);
                        parts.push(ms(start));
                        let start = Instant::now();
                        page.draw_say(&painter, &view);
                        says.push(ms(start));
                        let start = Instant::now();
                        page.draw_others(&painter, &view);
                        others.push(ms(start));
                    });
                });
            }
            told("  texts: tracks and notes", names);
            told("  texts: parts, remarks, Space", parts);
            told("  texts: wishes", says);
            told("  the others", others);

            // For the graphics card
            let mut corners = 0;
            let mut turns = Vec::new();
            for _ in 0..40 {
                let output = player.frame(vec![]);
                let start = Instant::now();
                let jobs = player.ctx.tessellate(output.shapes, output.pixels_per_point);
                turns.push(ms(start));
                corners = jobs.iter().map(|job| match &job.primitive {
                    egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                    egui::epaint::Primitive::Callback(_) => 0,
                }).sum();
            }
            told("for the card: all shapes to triangles", turns);
            println!("  {corners} corners");

            // A note in the hand
            let spots = page_spots(&player.page, &view, lane);
            let Some(at) = spots.into_iter().find(|at| player.page.taken(&view, *at).is_some_and(|drag| drag.body.is_some())) else {
                println!("  no note can be taken from so far away");
                continue;
            };
            player.frame(vec![eframe::egui::Event::PointerMoved(at)]);
            player.button(at, true);
            assert!(player.page.drag.is_some(), "nothing in the hand");
            let semi = view.semi_of(&player.page.score.bands[lane]).max(4.0);
            let pull = |player: &mut Player, by: &dyn Fn(usize) -> f32| -> Vec<f64> {
                (0..60).map(|i| {
                    let to = at + vec2(0.0, by(i));
                    let start = Instant::now();
                    player.frame(vec![eframe::egui::Event::PointerMoved(to)]);
                    ms(start)
                }).collect()
            };
            let moved = pull(&mut player, &|i| -semi * (2 + i % 2) as f32);
            let edit = player.page.drag.as_ref().and_then(|drag| drag.edit);
            told("pulled: another key in every frame", moved);
            told("pulled: the pointer moves, not the note", pull(&mut player, &|i| -2.0 * semi - 0.2 * (i % 2) as f32));
            let page = &player.page;
            let drag = page.drag.as_ref().unwrap();
            println!("  (in the hand: {edit:?})");
            if let (Some(edit), Some(step)) = (edit, drag.here) {
                let band = &page.score.bands[drag.lane];
                told("  its band laid out anew", time_of(|| drop_it(page.with(band, step, edit))));
            }
            let lamps = [Lamp { at, reach: 60.0 + 130.0 * view.z, color: WARM, strength: 0.3 }];
            let lit = Light { screen: view.field, lamps: &lamps };
            told("  all bands, with its light", time_of(|| drop_it(page.paint_copper(&view, &lit))));
            told("  all notes, with its light", time_of(|| drop_it(page.paint_notes(&view, &lit))));
            told("  its own band, with its light", time_of(|| {
                let own = Edges::of(&view, page.band(lane), lane);
                let mut mesh = Mesh::default();
                paint::band(&mut mesh, &view, &lit, &own, lane);
                drop_it(mesh);
            }));
            player.press(Modifiers::NONE, Key::Escape);
            player.button(at, false);
            assert!(player.page.drag.is_none() && player.page.landing.is_none());
        }
    }

    fn drop_it<T>(what: T) {
        drop(std::hint::black_box(what));
    }

    fn time_of(what: impl Fn()) -> Vec<f64> {
        let once = |_| {
            let start = Instant::now();
            what();
            start.elapsed().as_secs_f64() * 1e3
        };
        (0..40).map(once).collect()
    }

    /// Where notes of this lane lie in view, those in its middle first.
    fn page_spots(page: &Page, view: &View, lane: usize) -> Vec<Pos2> {
        let band = &page.score.bands[lane];
        let mut spots: Vec<Pos2> = band.bodies.iter().map(|b| view.around(band, lane, b).center()).collect();
        spots.retain(|at| view.field.shrink(40.0).contains(*at));
        let middle = view.field.center().x;
        spots.sort_by(|a, b| (a.x - middle).abs().total_cmp(&(b.x - middle).abs()));
        spots
    }
}
