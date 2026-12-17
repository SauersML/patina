use super::*;
use crate::live::called;
use crate::tune::{booth, cli};
use eframe::egui::{Event, FullOutput, MouseWheelUnit, PointerButton, RawInput, Vec2};
use std::path::PathBuf;

const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 700.0) };

/// Four bars of keys written once and played four times, a note after them, and
/// drums.
const SONG: &str = "bpm 120\nsection A 0..16\nsection B 16..20\n\
                    track keys\n(C4:1 [E4 G4]:1@0.5 R:2)x4 R:2 A4:1 R:1\n\
                    track beat kit=909\n(BD SD:0.5 CH:0.5)x8\n";

/// A song file in a folder of its own that goes with it.
pub(crate) struct File(PathBuf);

impl File {
    pub(crate) fn new(name: &str, text: &str) -> File {
        let dir = std::env::temp_dir().join(format!("patina-surface-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = File(dir);
        file.write(text);
        file
    }
    pub(super) fn path(&self) -> PathBuf {
        self.0.join("a.song")
    }
    pub(crate) fn text(&self) -> String {
        std::fs::read_to_string(self.path()).unwrap()
    }
    pub(super) fn write(&self, text: &str) {
        std::fs::write(self.path(), text).unwrap();
    }
    /// The surface for it, beside a song that stands still.
    pub(crate) fn page(&self) -> Page {
        let (booth, speaker) = booth::open(24000.0, Arc::default());
        std::mem::forget(speaker);
        Page::open(self.path().to_str().unwrap(), booth, Line::idle(false)).unwrap()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Somebody at the surface, in a window that is never drawn.
pub(super) struct Player {
    ctx: egui::Context,
    pub page: Page,
    file: PathBuf,
    time: f64,
    keys: Modifiers,
    /// What stands in the file now can't be read.
    torn: bool,
}

impl Player {
    pub fn new(file: &File) -> Player {
        let (page, file) = (file.page(), file.path());
        let mut player = Player { ctx: egui::Context::default(), page, file, time: 0.0, keys: Modifiers::NONE, torn: false };
        player.frame(vec![]);
        player
    }

    /// At a song that Space plays already.
    pub fn playing(file: &File) -> Player {
        let mut player = Player::new(file);
        player.press(Modifiers::NONE, Key::Space);
        assert!(player.line().said().is_some(), "Space plays nothing");
        player.is_at(1.0);
        player
    }

    /// What was asked for is heard now, from this second on.
    fn is_at(&mut self, second: f64) {
        self.line().say_became(Ok(()));
        self.page.booth.song_is_at(second);
        self.frame(vec![]);
    }

    pub fn frame(&mut self, events: Vec<Event>) -> FullOutput {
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
            page.keep_up();
            let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
            bare.show(ctx, |ui| page.show(ui, None));
        })
    }

    pub fn view(&self) -> View {
        self.page.view(SCREEN, 1.0)
    }

    /// Go close to where the note stands that begins on `beat` with this key.
    pub fn note(&mut self, beat: f64, key: f64) -> Rect {
        let is_it = |b: &Body| (b.beat - beat).abs() < 1e-6 && b.key.is_some_and(|k| (k - key).abs() < 1e-3);
        let bands = &self.page.score.bands;
        let found = bands.iter().enumerate().find_map(|(lane, band)| Some((lane, band.bodies.iter().find(|b| is_it(b))?.clone())));
        let (lane, body) = found.unwrap_or_else(|| panic!("no {key} on beat {beat}"));
        self.page.closer = paint::closest(SCREEN, self.page.score.end) - 1.4;
        let near = View::new(SCREEN, self.page.extent, self.page.closer, 1.0);
        // (as if nobody had looked yet, so that it is a place in the song)
        (self.page.from, self.page.top, self.page.seen) = (beat - 3.0, 350.0 - lane as f32 * near.lane, None);
        self.view().around(&self.page.score.bands[lane], lane, &body)
    }

    pub fn button(&mut self, pos: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, self.keys);
        self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers }]);
        if !pressed {
            self.look();
        }
    }

    /// Take what is at `from` along.
    pub fn take(&mut self, from: Pos2, by: Vec2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for i in 1..=10 {
            self.frame(vec![Event::PointerMoved(from + by * (i as f32 / 10.0))]);
        }
    }

    /// And let go there.
    pub fn drag(&mut self, from: Pos2, by: Vec2) {
        self.take(from, by);
        self.button(from + by, false);
    }

    pub fn press(&mut self, modifiers: Modifiers, key: Key) {
        let old = std::mem::replace(&mut self.keys, modifiers);
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.keys = old;
        self.look();
    }

    /// How many texts say just this.
    fn count(&mut self, words: &str) -> usize {
        let output = self.frame(vec![]);
        let says = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if t.galley.text() == words);
        output.shapes.iter().filter(says).count()
    }

    /// Where a text with these words begins on the surface.
    pub fn find(&mut self, words: &str) -> Option<Pos2> {
        self.sign(words).map(|sign| sign.min)
    }

    /// And how far it goes.
    fn sign(&mut self, words: &str) -> Option<Rect> {
        let output = self.frame(vec![]);
        output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains(words) => Some(Rect::from_min_size(t.pos, t.galley.size())),
            _ => None,
        })
    }

    pub fn line(&self) -> &Line {
        &self.page.line
    }

    /// So late that what the hand and others did is everywhere: on the surface, in the
    /// song that all have, and in its file, if that can be read.
    pub fn look(&mut self) {
        let since = Instant::now();
        loop {
            self.frame(vec![]);
            let (page, news) = (&self.page, self.page.house.news(0));
            let there = !page.runner.is_out() && news.version == page.looked && news.text == page.hand.text;
            let file = std::fs::read_to_string(&self.file).is_ok_and(|text| text == news.text);
            let known = [news.broken.is_some(), page.broken.is_some()] == [self.torn; 2];
            if there && known && (file || self.torn) {
                return;
            }
            assert!(since.elapsed() < Duration::from_secs(10), "it never came: {}", news.text);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Until this is so.
    pub fn until(&mut self, what: &str, is_so: impl Fn(&Page) -> bool) {
        let since = Instant::now();
        while !is_so(&self.page) {
            assert!(since.elapsed() < Duration::from_secs(10), "{what}: it never came");
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Up by so many semitones, for the keys.
    pub fn up(&self, semitones: f32) -> Vec2 {
        vec2(0.0, -semitones * self.view().semi_of(&self.page.score.bands[1]))
    }
}

/// From afar all of the song is there, with the names of its parts and tracks; a
/// wheel goes closer to where the pointer is, and there the notes have names.
#[test]
fn a_wheel_goes_from_the_whole_song_to_one_note() {
    let file = File::new("closer", SONG);
    let mut player = Player::new(&file);
    for name in ["A", "B", "keys", "beat"] {
        assert!(player.find(name).is_some(), "{name} is not there");
    }
    assert_eq!(player.find("A4"), None);
    let whole = player.view();
    assert!(whole.x(0.0) >= 0.0 && whole.x(20.0) <= SCREEN.right());

    // The one A4 is under the pointer, and stays there
    let lane = 1;
    let band = &player.page.score.bands[lane];
    let body = band.bodies.iter().find(|b| b.key == Some(69.0)).unwrap().clone();
    let at = whole.around(band, lane, &body).center();
    player.frame(vec![Event::PointerMoved(at)]);
    let notch = || Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, 3.0), modifiers: Modifiers::NONE };
    for _ in 0..6 {
        player.frame(vec![notch()]);
        for _ in 0..30 {
            player.frame(vec![]);
        }
    }
    let near = player.view();
    assert!(near.zoom > 100.0 && near.z == 1.0, "{near:?}");
    assert!((near.beat(at.x) - whole.beat(at.x)).abs() < 1e-3);
    // (the song's edges push the lane aside on the way, and it comes back)
    let now = near.around(&player.page.score.bands[lane], lane, &body);
    assert!(now.contains(at), "{at:?} is not in {now:?}");
    assert!(player.find("A4").is_some());

    // two fingers along: later
    player.frame(vec![Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(50.0, 0.0), modifiers: Modifiers::NONE }]);
    assert!((player.view().from - (near.from - 50.0 / near.zoom)).abs() < 1e-3);
    // and all the way back
    for _ in 0..12 {
        player.frame(vec![Event::Zoom(0.5)]);
    }
    let back = player.view();
    assert!(back.zoom == whole.zoom && (back.from - whole.from).abs() < 1e-6 && back.top == whole.top, "{back:?}");
}

/// A note that is pulled takes its copies along at once; let go, it is in the file,
/// and the song that plays gets the text.
#[test]
fn a_note_pulled_up_moves_everywhere_and_is_heard() {
    let file = File::new("up", SONG);
    let mut player = Player::playing(&file);
    let at = player.note(4.0, 60.0).center();
    let up = player.up(2.0);
    player.take(at, up);
    let now = player.page.drag.as_ref().unwrap().now.as_ref().unwrap();
    let there: Vec<f64> = now.bodies.iter().filter(|b| b.key == Some(62.0)).map(|b| b.beat).collect();
    assert_eq!(there, [0.0, 4.0, 8.0, 12.0]);
    assert_eq!(player.page.finger().map(|f| f.1), Some(62));
    assert!(player.find("D4").is_some());
    assert_eq!(file.text(), SONG, "written before it was let go");
    assert!(player.line().said().is_none());

    player.button(at + up, false);
    let text = SONG.replace("(C4:1", "(D4:1");
    assert_eq!(file.text(), text);
    assert_eq!(player.line().said(), Some((text.clone(), None)));
    assert!(player.page.finger().is_none());
    assert_eq!(player.page.glow.len(), 4);

    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
    assert_eq!(player.line().said(), Some((SONG.to_string(), None)));
    player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(file.text(), text);
}

/// A note lies where it was let go, and the others of its band where they were. Only
/// notes that have gone out of their lane bring it along.
#[test]
fn a_band_stays_where_it_lies() {
    let file = File::new("stays", SONG);
    let mut player = Player::new(&file);
    let high = |view: &View, band: &Band, beat: f64, key: f64| {
        let is_it = |b: &&Body| (b.beat - beat).abs() < 1e-6 && b.key == Some(key);
        view.y(band, 1, band.bodies.iter().find(is_it).unwrap_or_else(|| panic!("no {key} on {beat}")))
    };
    let at = player.note(4.0, 60.0).center();
    let up = player.up(-3.0);
    let before = high(&player.view(), &player.page.score.bands[1], 5.0, 64.0);
    player.take(at, up);
    let in_hand = high(&player.view(), player.page.drag.as_ref().unwrap().now.as_ref().unwrap(), 4.0, 57.0);
    player.button(at + up, false);
    assert_eq!(file.text(), SONG.replace("(C4:1", "(A3:1"));
    let band = &player.page.score.bands[1];
    assert_eq!(high(&player.view(), band, 4.0, 57.0), in_hand);
    assert_eq!(high(&player.view(), band, 5.0, 64.0), before);

    player.press(Modifiers::COMMAND, Key::Z);
    let far = SONG.replace("(C4:1", "(C6:1").replace("[E4 G4]", "[E6 G6]").replace("A4:1", "A6:1");
    file.write(&far);
    player.look();
    assert_eq!(player.page.hand.text, far);
    assert_eq!(player.page.score.bands[1].middle, 87.5);
}

#[test]
fn sideways_by_its_end_by_its_edge_and_shut() {
    for (name, then) in [
        ("later", "R:2.5 A4:1 R:0.5"),
        ("longer", "R:2 A4:1.5 R:0.5"),
        ("harder", "R:2 A4:1@1 R:1"),
        ("shut", "R:4"),
    ] {
        let file = File::new(name, SONG);
        let mut player = Player::new(&file);
        let r = player.note(18.0, 69.0);
        let beat = player.view().zoom as f32;
        let end = pos2(r.right() - 2.0, r.center().y);
        match name {
            "later" => player.drag(r.center(), vec2(0.5 * beat, 0.0)),
            "longer" => player.drag(end, vec2(0.5 * beat, 0.0)),
            "shut" => player.drag(end, vec2(-1.4 * beat, 0.0)),
            _ => {
                // (0.8 is how hard a note is struck that doesn't say)
                let was = player.page.score.bands[1].bodies.iter().find(|b| b.key == Some(69.0)).unwrap().vel;
                let edge = pos2(r.center().x, r.top() + 2.0);
                player.drag(edge, vec2(0.0, -0.5 * (1.0 - was) * player.view().note));
            }
        }
        let text = file.text();
        let line = text.lines().nth(4).unwrap();
        let line = line.trim_end();
        assert!(line.ends_with(then) || (name == "shut" && !line.contains("A4")), "{name}: {line}");
    }
}

/// In a rest one pulls up a new note, as long as one pulls, and its copies with it.
#[test]
fn a_rest_gives_a_new_note() {
    let file = File::new("new", SONG);
    let mut player = Player::new(&file);
    let r = player.note(4.0, 60.0);
    let (beat, up) = (player.view().zoom as f32, player.up(4.0));
    // (the rest begins two beats later)
    let at = pos2(r.left() + 2.1 * beat, r.center().y) + up;
    player.take(at, vec2(0.9 * beat, 0.0));
    let drag = player.page.drag.as_ref().unwrap();
    let now = drag.now.as_ref().unwrap();
    let new: Vec<_> = now.bodies.iter().filter(|b| b.key == Some(64.0) && b.beat % 4.0 == 2.0).collect();
    assert_eq!(new.len(), 4);
    assert_eq!(now.bodies[drag.body.unwrap()].beat, 6.0);
    assert_eq!(player.page.finger().map(|f| f.1), Some(64));
    player.button(at + vec2(0.9 * beat, 0.0), false);
    assert_eq!(file.text(), SONG.replace("@0.5 R:2)", "@0.5 E4:1 R:1)"));
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
    // a click is not a note
    player.drag(at, Vec2::ZERO);
    assert_eq!(file.text(), SONG);
}

/// A band pulled up by its edge is a louder track, on its line in the text.
#[test]
fn a_bands_edge_is_its_level() {
    let file = File::new("level", SONG);
    let mut player = Player::new(&file);
    player.note(4.0, 60.0);
    let (view, x) = (player.view(), player.view().x(4.6));
    let thick = |player: &Player| {
        let [top, bottom] = Edges::of(&view, &player.page.score.bands[1], 1).at(&view, x);
        (top, 0.5 * (bottom - top))
    };
    let (top, half) = thick(&player);
    player.drag(pos2(x, top), vec2(0.0, -0.5 * half));
    assert_eq!(file.text(), SONG.replace("track keys\n", "track keys gain=1.5\n"));
    let now = thick(&player).1;
    assert!((now / half - 1.5).abs() < 0.02, "{now} {half}");
}

/// A track whose beginning is out of sight keeps its name, a note has one only where
/// there is room, and the upper edge belongs to the parts.
#[test]
fn names_have_their_places() {
    let file = File::new("names", &SONG.replace("A4:1", "[A4 A#4]:1"));
    let mut player = Player::new(&file);
    let r = player.note(4.0, 60.0);
    assert!(player.find("C4").is_some());
    let at = player.find("keys").expect("the track has lost its name");
    assert!((0.0..40.0).contains(&at.x) && at.y < r.top(), "{at:?}, and C4 is at {r:?}");
    let r = player.note(18.0, 69.0);
    assert!(r.height() >= NAMED && player.find("A4").is_none() && player.find("A#4").is_none());
    // (under the pointer a note lies in front)
    player.frame(vec![Event::PointerMoved(r.center() + vec2(0.0, 0.3 * r.height()))]);
    assert!(player.find("A4").is_some() && player.find("A#4").is_none());

    // a drum has its name once, in its row, and once more on the hit under the pointer
    let hat = player.note(5.5, 42.0).center();
    for (at, count) in [(pos2(600.0, 95.0), 1), (hat, 2)] {
        player.frame(vec![Event::PointerMoved(at)]);
        assert_eq!(player.count("CH"), count, "{at:?}");
    }
    assert!((0.0..40.0).contains(&player.find("BD").unwrap().x));
    let (track, row) = (player.find("beat").unwrap(), player.find("CH").unwrap());
    assert!(track.y + 18.0 < row.y, "{track:?} lies on {row:?}");

    // a snare that has gone under the names of the parts can't be taken there
    player.note(4.0, 60.0);
    player.page.top = 30.0;
    let (view, band) = (player.view(), &player.page.score.bands[0]);
    let snare = band.bodies.iter().find(|b| b.beat == 3.0).unwrap();
    let at = view.around(band, 0, snare).center();
    assert!((5.0..60.0).contains(&at.y), "{at:?}");
    player.take(at, vec2(0.0, -20.0));
    assert!(player.page.drag.is_none());
}

/// Of a chord all notes have their names, or none of them.
#[test]
fn a_chord_has_all_its_names_or_none() {
    let file = File::new("chord", &SONG.replace("A4:1", "[A3 C4 C#4 F4]:1"));
    let mut player = Player::new(&file);
    player.note(18.0, 57.0);
    for name in ["A3", "C#4", "F4"] {
        assert_eq!(player.find(name), None, "{name}");
    }
    player.note(5.0, 64.0);
    assert!(player.find("E4").is_some() && player.find("G4").is_some());
}

/// However quiet a track is and however far apart its notes are: at every distance they
/// all lie on its band, and each drum in a straight row.
#[test]
fn a_band_holds_its_notes() {
    let text = "bpm 100\ntrack a\n[C2 G5]:4@0.1 R:4 [C4 C6]:0.5@0.9 R:7.5 C3:16@0.2\n\
                track b kit=909\nBD:4@0.2 CH:4 [BD CR]:4@0.05 R:4 (CH:0.25)x16\n";
    let file = File::new("holds", text);
    let mut player = Player::new(&file);
    for part in 0..=8 {
        player.page.closer = part as f64 / 8.0 * paint::closest(SCREEN, player.page.score.end);
        let view = player.view();
        for (lane, band) in player.page.score.bands.iter().enumerate() {
            let edges = Edges::of(&view, band, lane);
            for b in &band.bodies {
                let r = view.around(band, lane, b);
                let row = band.bodies.iter().find(|other| band.drums && other.key == b.key);
                assert!(row.map_or(true, |other| view.y(band, lane, other) == view.y(band, lane, b)), "{b:?} from {part}");
                for i in 0..=8 {
                    let x = r.left() + i as f32 / 8.0 * r.width();
                    if view.field.x_range().contains(x) {
                        let [top, bottom] = edges.at(&view, x);
                        assert!(top < r.top() && bottom > r.bottom(), "{b:?} at {x} from {part}: {r:?}, {top} {bottom}");
                    }
                }
            }
        }
    }
}

/// A guitar's chord lies on its band as the notes it plays, however it is written, and
/// one of its own notes can be pulled up like any other.
#[test]
fn a_guitar_has_notes_too() {
    let text = "bpm 100\ntrack g guitar=steel\nAm:4 E3:4 R:4 [E2 B2]:4\n";
    let file = File::new("guitar", text);
    let mut player = Player::new(&file);
    let band = &player.page.score.bands[0];
    let chord: Vec<f64> = band.bodies.iter().filter(|b| b.beat == 0.0).filter_map(|b| b.key).collect();
    assert!(chord.len() > 3 && chord.windows(2).all(|two| two[0] < two[1]), "{chord:?}");
    let mut pull = |beat: f64, key: f64, by: f32| {
        let at = player.note(beat, key).center();
        let up = vec2(0.0, -by * player.view().semi_of(&player.page.score.bands[0]));
        player.drag(at, up);
        player.find("A chord's name").is_some()
    };
    assert!(!pull(4.0, 52.0, 3.0));
    let text = text.replace("E3:4", "G3:4");
    assert_eq!(file.text(), text);
    // (it is the higher one of the two then, and still itself)
    for (key, by, then) in [(40.0, 10.0, "[D3 B2]"), (50.0, 2.0, "[E3 B2]")] {
        assert!(!pull(12.0, key, by));
        assert_eq!(file.text(), text.replace("[E2 B2]", then));
    }
    // a chord that is written by its name has no single note to move, and says so
    assert!(pull(0.0, chord[0], 1.0));
    assert_eq!(file.text(), text.replace("[E2 B2]", "[E3 B2]"));
}

/// What can't be moved says why, beside the note, and nothing is written.
#[test]
fn what_cannot_be_moved_says_why_beside_it() {
    let text = SONG.replace("(C4:1", "(440hz:1");
    let file = File::new("why", &text);
    let mut player = Player::playing(&file);
    let r = player.note(0.0, 69.0);
    let up = player.up(1.0);
    player.drag(r.center(), up);
    let why = player.find("This note is written in hertz").expect("it doesn't say why");
    assert!((why.x - r.left()).abs() < 40.0 && (why.y - r.bottom()).abs() < 80.0, "{why:?} beside {r:?}");
    assert_eq!(file.text(), text);
    assert!(player.line().said().is_none());

    // a drum lies as high as it does to be told from the others
    let r = player.note(0.0, 36.0);
    player.drag(r.center(), vec2(0.0, -30.0));
    assert!(player.find("A drum hit or a slice has no pitch to move").is_some());
    assert_eq!(file.text(), text);
}

/// The song's only note is gone, by the hand or by somebody else while the hand had it.
/// What there is to say about it stands where words for the whole song do, and the note
/// can come back.
#[test]
fn a_song_without_a_note_is_still_a_song() {
    let text = "bpm 100\nsection A 0..32\nautomate volume\n0.5\ntrack g guitar=steel\nE3:4\n";
    let file = File::new("last", text);
    let mut player = Player::new(&file);
    let r = player.note(0.0, 52.0);
    player.drag(pos2(r.right() - 2.0, r.center().y), vec2(-1.2 * r.width(), 0.0));
    assert!(player.page.score.bands.is_empty() && !file.text().contains("E3"), "{}", file.text());
    assert!(player.find("The player looks for the strings anew").is_some());
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), text);

    let file = File::new("last-of-two", text);
    let mut player = Player::new(&file);
    let at = player.note(0.0, 52.0).center();
    let up = vec2(0.0, -2.0 * player.view().semi_of(&player.page.score.bands[0]));
    player.take(at, up);
    let theirs = text.replace("E3:4", "R:4");
    file.write(&theirs);
    player.look();
    player.button(at + up, false);
    assert!(player.page.score.bands.is_empty());
    assert_eq!((file.text(), player.page.aside.len()), (theirs, 1));
}

/// Somebody else has written in the file while the hand was on a note: both are
/// in the file, theirs glows, and one step back takes back only one's own.
#[test]
fn two_can_write_in_one_song() {
    let file = File::new("two", SONG);
    let mut player = Player::playing(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.take(at, down);
    let theirs = format!("# theirs\n{}", SONG.replace("(C4:1", "(C5:1"));
    file.write(&theirs);
    player.button(at + down, false);
    let both = theirs.replace("A4:1 R:1", "G4:1 R:1");
    assert_eq!(file.text(), both);
    assert_eq!(player.line().said(), Some((both.clone(), None)));
    let count = |player: &Player, yours: bool| player.page.glow.values().filter(|g| g.yours == yours).count();
    assert_eq!((count(&player, false), count(&player, true)), (4, 1), "the four C5, and the G4");

    // they write once more, in front of my note
    let more = both.replace("(C5:1", "(B4:1");
    file.write(&more);
    player.look();
    assert_eq!(player.page.hand.text, more);
    assert_eq!(player.line().said(), Some((more.clone(), None)));
    player.press(Modifiers::COMMAND, Key::Z);
    let without = more.replace("G4:1 R:1", "A4:1 R:1");
    assert_eq!(file.text(), without);

    // a file that can't be read is shown to nobody and not written over, and what the hand
    // does meanwhile is there when it can be read again
    let torn = without.replace("(B4:1", "(H4:1");
    file.write(&torn);
    player.torn = true;
    player.look();
    assert!(player.find("The file can't be read right now").is_some());
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-1.0);
    player.drag(at, down);
    assert_eq!((file.text(), player.page.hand.text.clone()), (torn, without.replace("A4:1 R:1", "G#4:1 R:1")));
    file.write(&without.replace("(B4:1", "(C4:1"));
    player.torn = false;
    player.look();
    assert_eq!(file.text(), without.replace("A4:1 R:1", "G#4:1 R:1").replace("(B4:1", "(C4:1"));
    assert_eq!(player.find("The file can't be read right now"), None);
}

/// While the hand holds a note, others put a track over it, one under it, and notes on
/// either side: all of that is there at once, and the note in the hand, its key and what
/// one looks at stay where they are.
#[test]
fn a_note_in_the_hand_stays_there_while_others_work() {
    let file = File::new("holding", SONG);
    let mut player = Player::playing(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.take(at, down);
    let place = |player: &Player| {
        let (view, page) = (player.view(), &player.page);
        let form = page.in_hand(&view).expect("the hand is empty");
        let lane = page.drag.as_ref().unwrap().lane;
        let looks = [view.zoom as f32, view.lane, view.lane_y(lane), form.left(), form.right(), form.y];
        (looks, page.finger().map(|finger| finger.1))
    };
    let (before, key) = place(&player);
    let mut theirs = SONG.to_string();
    for (old, new) in [
        ("(C4:1", "(C2:1"),
        ("track keys\n", "track low\nC2:4 G2:4\ntrack keys\n"),
        ("A4:1 R:1", "A4:1 B4:1"),
        ("x8\n", "x8\ntrack high\nR:16 C6:16\n"),
        ("bpm 120", "bpm 90"),
    ] {
        theirs = theirs.replace(old, new);
        file.write(&theirs);
        player.look();
        assert_eq!(player.page.hand.text, theirs);
        assert_eq!(player.line().said(), Some((theirs.clone(), None)), "what they did isn't heard");
        let (now, finger) = place(&player);
        let moved = now.iter().zip(&before).any(|(now, before)| (now - before).abs() > 0.1);
        assert!(!moved && finger == key, "{new:?} has moved it: {before:?} {now:?}, {finger:?}");
        let keys = player.page.drag.as_ref().unwrap().now.as_ref().unwrap();
        assert!(keys.bodies.iter().any(|b| b.beat == 18.0 && b.key == Some(67.0)));
    }
    let names: Vec<_> = player.page.score.bands.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["high", "beat", "keys", "low"]);
    player.button(at + down, false);
    assert_eq!(file.text(), theirs.replace("A4:1 B4:1", "G4:1 B4:1"));
    assert!(player.page.aside.is_empty() && player.page.landing.is_none());
}

/// Two take the same note, and the other one is first: theirs lies there, the hand still
/// has its own, and that is set aside when it lets go. Asked for once more, it is there.
#[test]
fn of_two_who_take_one_note_the_first_has_it() {
    let file = File::new("same", SONG);
    let mut player = Player::new(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.take(at, down);
    let y = player.page.in_hand(&player.view()).unwrap().y;
    let theirs = SONG.replace("A4:1", "B4:1");
    file.write(&theirs);
    player.look();
    let drag = player.page.drag.as_ref().unwrap();
    let keys: Vec<_> = drag.now.as_ref().unwrap().bodies.iter().filter(|b| b.beat == 18.0).filter_map(|b| b.key).collect();
    assert_eq!((drag.here, keys), (None, vec![71.0, 67.0]));
    assert!((player.page.in_hand(&player.view()).unwrap().y - y).abs() < 0.5);
    assert_eq!(player.page.finger().map(|finger| finger.1), Some(67));

    player.button(at + down, false);
    assert_eq!(file.text(), theirs);
    let [aside] = &player.page.aside[..] else { panic!("{:?}", player.page.aside) };
    assert_eq!((aside.wanted.as_str(), &theirs[aside.at.clone()]), ("G4", "B4"));
    let says = "The file was first. Enter puts yours there.";
    let words = player.sign(says).expect("nothing says so");
    assert!(words.distance_to_pos(at) < 160.0, "{words:?}, and the note is at {at:?}");
    player.press(Modifiers::NONE, Key::Enter);
    assert_eq!(file.text(), SONG.replace("A4:1", "G4:1"));
    assert_eq!(player.find(says), None);
}

/// What somebody has changed since stays when one goes back, and that is said once, at its
/// note. Then it is the change before.
#[test]
fn going_back_leaves_what_others_have_changed_since() {
    let file = File::new("since", SONG);
    let mut player = Player::new(&file);
    let at = player.note(4.0, 60.0).center();
    let up = player.up(2.0);
    player.drag(at, up);
    let at = player.note(18.0, 69.0).center();
    player.drag(at, up);
    let theirs = file.text().replace("B4:1", "C5:1");
    file.write(&theirs);
    player.look();
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);
    let words = player.sign("The file has changed this since. Cmd-Z again for the one before.").expect("nothing says so");
    assert!(words.distance_to_pos(at) < 160.0, "{words:?}, and the note is at {at:?}");
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs.replace("(D4:1", "(C4:1"));
    assert_eq!(player.find("has changed this since"), None);
}

/// Somebody else who has the song open puts `new` in the place of the first `old`.
fn change(house: &House, old: &str, new: &str) {
    let news = house.news(0);
    let at = news.text.find(old).unwrap();
    house.edit(news.version, &[Splice { at, old: old.to_string(), new: new.to_string() }]).unwrap();
}

/// The hand has pulled Lark's note and takes that back: the note is Lark's again.
#[test]
fn what_a_step_back_brings_back_is_its_writers() {
    let file = File::new("whose", SONG);
    let mut player = Player::playing(&file);
    let lark = House::open(&file.path(), Some("lark")).unwrap();
    change(&lark, "A4:1 R:1", "B4:1 R:1");
    let theirs = SONG.replace("A4:1 R:1", "B4:1 R:1");
    player.until("Lark's note", |page| page.hand.text == theirs);
    let whose = |player: &Player| {
        let glow = player.page.glow.values().map(|glow| (called(&glow.who).to_string(), glow.yours));
        glow.collect::<Vec<_>>()
    };
    assert_eq!(whose(&player), [("lark".to_string(), false)]);

    let at = player.note(18.0, 71.0).center();
    let down = player.up(-4.0);
    player.drag(at, down);
    assert_eq!(file.text(), theirs.replace("B4:1 R:1", "G4:1 R:1"));
    assert!(whose(&player).iter().any(|(_, yours)| *yours));
    player.page.glow.clear();
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);
    assert_eq!(whose(&player), [("lark".to_string(), false)]);
}

/// The next song is there at once, while the window is still leaving the last one. What an
/// editor saves there just then stays, and the window closes only once all of it is done.
#[test]
fn a_song_is_left_beside_the_next_one() {
    let (file, next) = (File::new("left", SONG), File::new("left-for", SONG));
    let engine = crate::voice_manager::VoiceManager::new(24000.0, 2);
    let mut ui = crate::ui::SynthUI::over_a_song(Arc::new(parking_lot::Mutex::new(engine)));
    let page = file.page();
    change(&page.house, "A4:1 R:1", "B4:1 R:1");
    let mine = SONG.replace("A4:1 R:1", "B4:1 R:1");
    let since = Instant::now();
    while file.text() != mine {
        assert!(since.elapsed().as_secs() < 10, "it never came into the file");
        std::thread::sleep(Duration::from_millis(5));
    }
    ui.set_surface(page);
    let next = next.page();
    let since = Instant::now();
    ui.turn_to_a_song(Some(next), None);
    assert!(since.elapsed() < Duration::from_millis(500), "it took {:?}", since.elapsed());
    file.write(&format!("{mine}# late\n"));
    ui.leave();
    assert_eq!(file.text(), format!("{mine}# late\n"));
    let mut beside = std::fs::read_dir(&file.0).unwrap().map(|file| file.unwrap().path());
    assert!(!beside.any(|file| file.extension().is_some_and(|e| e == "was")), "it wasn't done yet");
}

/// Lark has written a B4 for the A4, and then somebody saves an old copy of the file, with
/// something new in it. Both are in the song, and the surface says that the B4 stays.
fn with_an_old_copy(name: &str) -> (File, Player, House, String) {
    let file = File::new(name, SONG);
    let mut player = Player::new(&file);
    let lark = House::open(&file.path(), Some("lark")).unwrap();
    player.until("Lark", |page| page.here.iter().any(|who| called(who) == "lark"));
    change(&lark, "A4:1", "B4:1");
    let theirs = SONG.replace("A4:1", "B4:1");
    player.until("Lark's note", |page| page.hand.text == theirs);
    player.look();
    file.write(&SONG.replace("(C4:1", "(D4:1"));
    let both = theirs.replace("(C4:1", "(D4:1");
    player.until("both", |page| page.hand.text == both);
    player.look();
    (file, player, lark, both)
}

const LARKS_STAYS: &str = "Lark's bar 5 stays: the file's save still had the old one.";

/// Backspace on these words, and only there, brings back what the save had. That is a change
/// of my own, and one step back takes it back.
#[test]
fn what_an_old_copy_had_comes_back_by_a_key_on_the_words() {
    let (file, mut player, _lark, both) = with_an_old_copy("old-copy");
    let note = player.note(18.0, 71.0).center();
    player.frame(vec![Event::PointerMoved(note)]);
    let words = player.sign(LARKS_STAYS).expect("nobody says that it stays");
    let looks = player.view();
    player.press(Modifiers::NONE, Key::Backspace);
    assert_eq!(file.text(), both, "the key was for the note");

    player.frame(vec![Event::PointerMoved(words.center())]);
    player.press(Modifiers::NONE, Key::Backspace);
    assert_eq!(file.text(), both.replace("B4:1", "A4:1"));
    assert!(player.sign(LARKS_STAYS).is_none());
    let mine = |player: &Player| player.page.glow.iter().filter(|(_, glow)| glow.yours).map(|(sign, _)| sign.1).collect::<Vec<_>>();
    assert_eq!(mine(&player), [180000]);
    assert_eq!(player.view(), looks, "the view has moved");

    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), both);
    assert!(player.sign(LARKS_STAYS).is_none(), "it is said twice");
}

/// Once somebody goes on with that bar there is nothing to choose any more: the words go at
/// once, and if the key comes in the same instant, what is newer stays.
#[test]
fn what_is_newer_stays_whatever_the_key_was_for() {
    let (file, mut player, lark, both) = with_an_old_copy("newer");
    let words = player.sign(LARKS_STAYS).expect("nobody says that it stays");
    player.frame(vec![Event::PointerMoved(words.center())]);
    change(&lark, "B4:1", "C5:1");
    let newer = both.replace("B4:1", "C5:1");
    let since = Instant::now();
    while player.page.house.news(0).text != newer {
        assert!(since.elapsed() < Duration::from_secs(10), "the C5 never comes");
        std::thread::sleep(Duration::from_millis(2));
    }
    // (the surface hasn't looked yet, and still says it)
    assert!(!player.page.others.stays_at(words.center()).unwrap().is_empty());
    player.press(Modifiers::NONE, Key::Backspace);
    assert_eq!((file.text(), &player.page.hand.text), (newer.clone(), &newer));
    assert!(player.page.said.is_none() && player.page.aside.is_empty());
    assert!(player.sign(LARKS_STAYS).is_none());
}

/// Somebody comes in by the song's door, while the hand holds a note: what they do is
/// theirs by name, one step back is the hand's own, and when they go they are gone.
#[test]
fn lark_is_here_too() {
    let file = File::new("lark", SONG);
    let mut player = Player::playing(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.take(at, down);
    let lark = House::open(&file.path(), Some("lark")).unwrap();
    player.until("Lark", |page| page.here.iter().any(|who| called(who) == "lark"));
    change(&lark, "(C4:1", "(D4:1");
    let theirs = SONG.replace("(C4:1", "(D4:1");
    player.until("Lark's note", |page| page.hand.text == theirs);
    let of_lark = |glow: &&Glow| called(&glow.who) == "lark" && !glow.yours;
    assert_eq!(player.page.glow.values().filter(of_lark).count(), 4);
    assert!(player.page.in_hand(&player.view()).is_some());

    player.button(at + down, false);
    let both = theirs.replace("A4:1 R:1", "G4:1 R:1");
    assert_eq!(file.text(), both);
    let since = Instant::now();
    while lark.news(0).text != both {
        assert!(since.elapsed() < Duration::from_secs(10), "Lark never hears of the G4");
        std::thread::sleep(Duration::from_millis(2));
    }
    // (theirs is the last change, and mine the one that goes)
    change(&lark, "SD:0.5", "SD:0.25 SD:0.25");
    let last = both.replace("SD:0.5", "SD:0.25 SD:0.25");
    player.until("Lark's drum", |page| page.hand.text == last);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), last.replace("G4:1 R:1", "A4:1 R:1"));
    drop(lark);
    player.until("that Lark goes", |page| page.here.is_empty());
}

/// Whatever others add to the song, from afar and close up everything stays where it is
/// and as large as it is. Who goes further away sees all of it.
#[test]
fn others_do_not_move_what_one_looks_at() {
    let file = File::new("still", SONG);
    let mut player = Player::new(&file);
    let place = |player: &Player| {
        let (view, bands) = (player.view(), &player.page.score.bands);
        let lane = bands.iter().position(|band| band.name == "keys").unwrap();
        let note = bands[lane].bodies.iter().find(|b| b.beat == 18.0).unwrap();
        (view.around(&bands[lane], lane, note), view.zoom)
    };
    let mut text = SONG.to_string();
    for (name, close) in [("one", false), ("two", true)] {
        if close {
            let at = place(&player).0.center();
            player.frame(vec![Event::PointerMoved(at)]);
            for _ in 0..8 {
                player.frame(vec![Event::Zoom(1.5)]);
            }
        }
        let before = place(&player);
        text += &format!("track {name}\n(C3:8 G3:8)x3\n");
        file.write(&text);
        player.look();
        let now = place(&player);
        let moved = (now.0.min - before.0.min).length().max((now.0.max - before.0.max).length());
        assert!(moved < 0.1 && now.1 == before.1, "close up: {close}, {before:?} {now:?}");
    }
    for _ in 0..16 {
        player.frame(vec![Event::Zoom(0.5)]);
    }
    let view = player.view();
    assert!(view.x(48.0) <= SCREEN.right() && view.lane_y(3) < SCREEN.bottom() && view.lane_y(0) > OVER, "{view:?}");
    assert_eq!(player.page.score.bands.len(), 4);
}

/// Others make the song faster: until that is heard, the line runs in the song that is.
#[test]
fn the_line_is_where_the_song_that_is_heard_is() {
    let file = File::new("tempo", SONG);
    let mut player = Player::playing(&file);
    let place = |player: &Player| player.page.now().map(|now| player.page.heard.time.beat(now));
    assert_eq!(place(&player), Some(2.0));
    file.write(&SONG.replace("bpm 120", "bpm 240"));
    player.look();
    assert_eq!((player.page.score.time.beat(1.0), place(&player)), (4.0, Some(2.0)));
    player.is_at(0.5);
    assert_eq!(place(&player), Some(2.0));
}

/// Two changes fit one by one, but nobody can read them together: what is there stays,
/// it is said whose the last one is, and without that everything goes on.
#[test]
fn what_cannot_be_read_together_is_nobodys_loss() {
    let file = File::new("torn", SONG);
    let mut player = Player::playing(&file);
    let whole = player.page.now_drawn();
    let at = SONG.find("section B").unwrap();
    let splice = |at: usize, old: &str, new: &str| Splice { at, old: old.to_string(), new: new.to_string() };
    // (the hand's own way asks first whether it can be read: this goes past it)
    let torn = player.page.house.edit(whole.number, &[splice(at, "section B 16..20", "section B 16..x")]).unwrap();
    player.until("the last of the two", |page| page.torn.is_some());
    assert_eq!((player.page.torn, player.page.hand.text.as_str()), (torn, SONG));
    assert!(player.find("can't be read with the rest. Enter takes it back.").is_some());
    assert_eq!(player.line().said(), None);
    player.press(Modifiers::NONE, Key::Enter);
    assert_eq!((player.page.torn, player.page.broken.clone(), file.text()), (None, None, SONG.to_string()));
}

/// Who hears one track alone goes on hearing that, whatever others add.
#[test]
fn what_is_heard_alone_stays_alone() {
    let file = File::new("alone", SONG);
    let mut player = Player::new(&file);
    let whole = player.view();
    player.frame(vec![Event::PointerMoved(pos2(whole.x(2.0), whole.lane_y(1)))]);
    player.press(Modifiers::SHIFT, Key::Space);
    player.is_at(1.0);
    for theirs in [format!("{SONG}track more\nC3:4\n"), SONG.replace("track keys", "track other"), SONG.to_string()] {
        file.write(&theirs);
        player.look();
        assert_eq!(player.line().chosen(), ["keys"]);
        assert_eq!(player.page.alone, ["keys"]);
    }
}

/// A recording the song names is opened once, whoever writes in the song after that.
#[test]
fn a_recording_stays_open() {
    let file = File::new("tape", SONG);
    let tape = [0.1; 4410];
    cli::write_wav(file.0.join("tape.wav").to_str().unwrap(), &tape, &tape, 44_100).unwrap();
    let song = format!("{SONG}track tape sample=tape.wav root=C3\nC3:1\n");
    file.write(&song);
    let mut player = Player::new(&file);
    let tape = |player: &Player| Arc::clone(&player.page.hand.song.samplers.last().unwrap().data);
    let opened = tape(&player);

    let theirs = song.replace("C3:1", "D3:1");
    file.write(&theirs);
    player.look();
    assert_eq!(player.page.hand.text, theirs);
    assert!(Arc::ptr_eq(&opened, &tape(&player)), "opened again for their change");

    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.drag(at, down);
    assert_ne!(file.text(), theirs);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);
    assert!(Arc::ptr_eq(&opened, &tape(&player)), "opened again for Cmd-Z");
}

/// The song stands still until Space, whoever writes in it, and one line says so. It is
/// gone with the first Space and stays away.
#[test]
fn it_opens_silent_and_says_how_to_play() {
    let file = File::new("silent", SONG);
    let mut player = Player::new(&file);
    player.page.booth.song_is_at(0.5);
    assert!(player.find("Space to play").is_some());
    file.write(&SONG.replace("A4:1", "B4:1"));
    player.look();
    let at = player.note(18.0, 71.0).center();
    let down = player.up(-2.0);
    player.drag(at, down);
    assert_eq!(file.text(), SONG);
    assert_eq!(player.line().said(), None);
    assert!(player.page.now().is_none() && player.find("Space to play").is_some());

    player.press(Modifiers::NONE, Key::Space);
    assert!(player.line().said().is_some_and(|(text, from)| text == SONG && from.is_some()));
    assert_eq!(player.find("Space to play"), None);
    player.is_at(8.0);
    assert_eq!(player.page.now(), Some(8.0));

    // the song is over: an edit doesn't start it again, and Space does
    std::thread::sleep(SETTLES);
    player.page.booth.song_is_at(1000.0);
    player.frame(vec![]);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(player.line().said(), None);
    assert_eq!(player.find("Space to play"), None);
    player.press(Modifiers::NONE, Key::Space);
    assert!(player.line().said().is_some());
    // (the window may hear of it before the sound output has said where it is now)
    player.is_at(1000.0);
    assert_eq!(player.page.now(), None);
    player.page.booth.song_is_at(8.0);
    player.frame(vec![]);
    assert_eq!(player.page.now(), Some(8.0));
}

/// A song that goes round is never over: the place is where in the round the music is,
/// and the picture has the round once, also where nobody has written yet.
#[test]
fn a_round_comes_round() {
    let file = File::new("round", "bpm 120\nround 2 bars\ntrack a patch=init\nA3:1\n");
    let mut player = Player::playing(&file);
    assert_eq!((player.page.now(), player.page.score.end), (Some(1.0), 8.0));
    player.page.booth.song_is_at(4.0 * 25.0 + 1.5);
    player.frame(vec![]);
    assert_eq!(player.page.now(), Some(1.5));

    // close up, the view goes back to the beginning with the line, if that was in view
    for (second, goes) in [(3.9, true), (1.5, false)] {
        player.note(0.0, 57.0);
        player.page.from = 7.0;
        for at in [second, 4.05] {
            player.page.booth.song_is_at(at);
            player.frame(vec![]);
            player.frame(vec![]);
        }
        let from = player.view().from;
        assert!(if goes { from < 0.2 } else { from > 5.0 }, "from {second}: {from}");
    }
}

/// A line that is longer than the round: what isn't heard is in view with it, pale. Of a
/// long song there is a little, and one can go on to all of it.
#[test]
fn what_lies_behind_the_round_is_pale() {
    let file = File::new("behind", "bpm 120\nround 2 bars\ntrack a patch=init\nA3:4 B3:4 C4:2\n");
    let mut player = Player::new(&file);
    let shows = |player: &Player, i: usize| {
        let (view, band) = (player.view(), &player.page.score.bands[0]);
        let form = player.page.form(&view, band, 0, &band.bodies[i]);
        (form.right() < SCREEN.right(), form.rows.iter().map(|row| row[2]).fold(0.0, f32::max))
    };
    assert_eq!([0, 1, 2].map(|i| shows(&player, i)), [(true, 1.0), (true, 1.0), (true, paint::UNHEARD)]);

    // one more bar in the round, and it is heard
    file.write(&file.text().replace("2 bars", "3 bars"));
    player.look();
    assert_eq!(shows(&player, 2), (true, 1.0));

    let long = File::new("far-behind", "bpm 120\nround 2 bars\ntrack a patch=init\n(A3:4)x40\n");
    let mut player = Player::new(&long);
    let begins = player.view().x(0.0);
    assert!((begins - LEFT).abs() < 0.1, "the song begins at {begins}");
    let round = (player.view().x(8.0) - player.view().x(0.0)) / SCREEN.width();
    assert!(round > 0.6, "the round is {round} of the window");
    (player.page.from, player.page.seen) = (1e6, None);
    let end = player.view().x(160.0);
    assert!((SCREEN.center().x..SCREEN.right()).contains(&end), "{end}");
}

/// Somebody writes a bar in front of my notes: each is where it is heard now, in their
/// colour, and knows where it was. What they have written themselves was nowhere, and what
/// I push along myself I know.
#[test]
fn a_note_that_others_push_along_knows_where_it_was() {
    let mine = "bpm 120\nround 2 bars\ntrack a patch=init\nA3:1 B3:1 C4:2 (D4:0.5 E4:0.5)x2 F4:2\n";
    let file = File::new("pushed", mine);
    let mut player = Player::new(&file);
    let come_from = |player: &Player, yours: bool| {
        let all = player.page.glow.iter().filter(|(_, glow)| glow.yours == yours);
        let mut all: Vec<(f64, Option<f64>)> = all.map(|(sign, glow)| (sign.1 as f64 / 1e4, glow.from)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    };
    file.write(&mine.replace("A3:1", "G3:4 A3:1"));
    player.look();
    let pushed = [0.0, 1.0, 2.0, 4.0, 4.5, 5.0, 5.5, 6.0].map(|beat| (beat + 4.0, Some(beat)));
    assert_eq!(come_from(&player, false), [&[(0.0, None)][..], &pushed[..]].concat());
    let band = &player.page.score.bands[0];
    assert_eq!(band.bodies.iter().filter(|b| !band.hears(b)).count(), 5);

    // back again, by my own hand
    let version = player.page.version;
    player.page.glow.clear();
    let at = file.text().find("G3:4 ").unwrap();
    player.page.house.edit(version, &[Splice { at, old: "G3:4 ".into(), new: String::new() }]).unwrap();
    player.look();
    let back = come_from(&player, true);
    assert!(back.len() == 8 && back.iter().all(|(_, from)| from.is_none()), "{back:?}");
}

/// Space plays from the bar the pointer is in, close up from the beat, with the
/// text as it is, and stops it.
#[test]
fn space_plays_from_where_the_pointer_is_and_stops() {
    let file = File::new("space", SONG);
    let mut player = Player::new(&file);
    let from = |player: &Player, second: f64| {
        let (text, from) = player.line().said().expect("nothing was said");
        assert!((from.unwrap() - (second - BEFORE_BAR_S)).abs() < 1e-6, "{from:?}, not {second}");
        text
    };
    // (the beat 13.4 is in the bar that begins on 12, at 120 bpm)
    let whole = player.view();
    assert!(whole.zoom < BEAT_SEEN, "{whole:?}");
    player.frame(vec![Event::PointerMoved(pos2(whole.x(13.4), 300.0))]);
    player.press(Modifiers::NONE, Key::Space);
    assert_eq!(from(&player, 6.0), SONG);

    // a note let go before that is heard goes there too
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.drag(at, down);
    let text = SONG.replace("A4:1", "G4:1");
    assert_eq!(from(&player, 6.0), text);
    player.is_at(6.6);

    player.press(Modifiers::NONE, Key::Space);
    assert_eq!(player.line().wished().map(|(_, from)| from), Some(None));
    player.is_at(0.1);
    assert!(player.page.now().is_none(), "it is stopped, and the line goes on");
    // stopped, a pull doesn't start it
    let at = player.note(18.0, 67.0).center();
    let up = player.up(2.0);
    player.drag(at, up);
    assert_eq!(file.text(), SONG);
    assert_eq!(player.line().said(), None);

    // close up, from the beat under the pointer
    let at = pos2(player.view().x(17.3), 300.0);
    player.frame(vec![Event::PointerMoved(at)]);
    player.press(Modifiers::NONE, Key::Space);
    from(&player, 8.5);
}

/// With Shift, Space plays only the track under the pointer. While the song plays it
/// goes on so where it is, and once more brings the others back.
#[test]
fn with_shift_one_track_is_heard() {
    let file = File::new("one-track", SONG);
    let mut player = Player::new(&file);
    let whole = player.view();
    let at = |lane: usize| pos2(whole.x(13.4), whole.lane_y(lane));
    player.frame(vec![Event::PointerMoved(at(1))]);
    player.press(Modifiers::SHIFT, Key::Space);
    assert_eq!(player.line().chosen(), ["keys"]);
    assert_eq!(player.line().said().map(|(text, from)| (text, from.is_some())), Some((SONG.to_string(), true)));
    player.is_at(6.6);

    // the drums instead, without a stop; and then all of it again
    player.frame(vec![Event::PointerMoved(at(0))]);
    for chosen in [&["beat"][..], &[]] {
        player.press(Modifiers::SHIFT, Key::Space);
        assert_eq!(player.line().chosen(), chosen);
        assert_eq!(player.line().said(), Some((SONG.to_string(), None)));
        player.is_at(6.8);
    }

    // Space stops it, and then plays everything
    player.press(Modifiers::SHIFT, Key::Space);
    assert!(player.line().said().is_some() && player.line().chosen() == ["beat"]);
    player.is_at(7.0);
    player.press(Modifiers::NONE, Key::Space);
    assert_eq!(player.line().wished().map(|(_, from)| from), Some(None));
    player.is_at(0.1);
    player.press(Modifiers::NONE, Key::Space);
    assert!(player.line().said().is_some() && player.line().chosen().is_empty());
}

/// One note is a surface too, and beside it there is nothing to take.
#[test]
fn a_song_of_one_note_can_be_looked_at() {
    let text = "track a\nC4\n";
    let file = File::new("one", text);
    let mut player = Player::new(&file);
    player.drag(pos2(300.0, 200.0), vec2(40.0, 40.0));
    player.press(Modifiers::NONE, Key::Space);
    assert_eq!(file.text(), text);
    let r = player.note(0.0, 60.0);
    let up = vec2(0.0, -player.view().semi_of(&player.page.score.bands[0]));
    player.drag(r.center(), up);
    assert_eq!(file.text(), "track a\nC#4\n");
}

/// Close up any note of any band can be brought to the middle, and from afar the
/// song lies there itself.
#[test]
fn what_one_points_at_stays_under_the_pointer() {
    let tracks: String = (0..7).map(|i| format!("track t{i} patch=init\n(C{i}:1 G{i}:1 R:2)x4\n")).collect();
    let file = File::new("stays", &tracks);
    let mut player = Player::new(&file);
    let whole = player.view();
    for lane in 0..7 {
        let band = &player.page.score.bands[lane];
        let body = band.bodies[4].clone();
        let at = whole.around(band, lane, &body).center();
        player.frame(vec![Event::PointerMoved(at)]);
        for _ in 0..8 {
            player.frame(vec![Event::Zoom(1.5)]);
        }
        let near = player.view();
        let now = near.around(&player.page.score.bands[lane], lane, &body);
        assert!(near.z == 1.0 && now.contains(at), "lane {lane}: {at:?} is not in {now:?}");
        for _ in 0..12 {
            player.frame(vec![Event::Zoom(0.5)]);
        }
        assert_eq!(player.view().top, whole.top);
    }
}

/// Somebody sings C, D and E onto this track, from the song's third second on.
fn three_notes(player: &mut Player, track: &str) {
    use crate::sing::ear::{Ear, Played};
    const RATE: u32 = 24000;
    let mut phase = 0.0f64;
    // (the take begins half a second before)
    let sample = |i: usize| {
        let t = i as f64 / RATE as f64 - 0.5;
        let key = [60.0, 62.0, 64.0].get((t / 0.5) as usize).copied().filter(|_| t >= 0.0 && t % 0.5 < 0.45);
        let Some(key) = key else { return 0.0 };
        phase += pyin_hz(key) / RATE as f64;
        (1..6).map(|h| (std::f64::consts::TAU * h as f64 * phase).sin() / h as f64).sum::<f64>() as f32 * 0.2
    };
    let x: Vec<f32> = (0..(2.3 * RATE as f64) as usize).map(sample).collect();
    let began = Instant::now();
    player.page.is_sung(Ear::has_heard(x, RATE, began, 0.5), track);
    player.page.booth.song_is_at(4.8);
    player.frame(vec![]);
    assert!(player.page.is_sung_to() && player.find("let Tab go").is_some());

    let mut played = Played::new(24000.0);
    played.block(began, Some(2.0));
    (0..4 * RATE).for_each(|_| played.push((0.0, 0.0)));
    player.page.booth.has_played(played);
    // (tapped, it goes on until the next Tab)
    player.press(Modifiers::NONE, Key::Tab);
    assert!(player.page.is_sung_to());
    player.press(Modifiers::NONE, Key::Tab);
    player.page.is_written();
    player.look();
    assert_eq!(player.page.said.as_ref().map(|said| said.text.as_str()), None);
}

/// What somebody sings stands there: one line, one text for the song that plays, and one
/// step takes it back.
#[test]
fn what_is_sung_stands_in_the_song() {
    let file = File::new("sung", SONG);
    let mut player = Player::playing(&file);
    three_notes(&mut player, "keys");
    let text = SONG.replace("A4:1 R:1\n", "A4:1 R:1\n>6 C4:1 D4:1 E4:1\n");
    assert_eq!(file.text(), text);
    assert_eq!(player.line().said(), Some((text, None)));
    assert_eq!(player.page.glow.values().filter(|glow| glow.yours).count(), 3);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
}

/// As long as the microphone is open there is a light, also before the song is heard and
/// where one doesn't see the track; and Escape shuts it, with nothing written.
#[test]
fn nobody_is_listened_to_unseen() {
    use crate::sing::ear::Ear;
    let file = File::new("sung-light", SONG);
    let mut player = Player::new(&file);
    player.page.is_sung(Ear::has_heard(vec![0.0; 100], 24000, Instant::now(), 0.0), "keys");
    let inside = |at: Option<Pos2>| at.is_some_and(|at| SCREEN.contains(at));
    assert!(player.page.now().is_none() && inside(player.find("let Tab go")));
    player.note(18.0, 69.0);
    player.page.top -= 2000.0;
    player.page.seen = None;
    assert!(inside(player.find("let Tab go")));
    // (a tap, and it says how it ends)
    player.press(Modifiers::NONE, Key::Tab);
    assert!(inside(player.find("Tab when you are done")));
    player.press(Modifiers::NONE, Key::Escape);
    assert!(!player.page.is_sung_to() && player.find("Tab when").is_none());
    assert_eq!(file.text(), SONG);
    // and the keyboard is still the surface's own
    player.press(Modifiers::NONE, Key::Space);
    assert!(player.line().said().is_some());
}

/// A microphone may take its time to open, or not open at all: there is a light at once,
/// and a sentence when nothing came of it.
#[test]
fn a_microphone_may_take_its_time() {
    use crate::sing::ear::{Ear, Played};
    let file = File::new("sung-slow", SONG);
    let mut player = Player::new(&file);
    let said = |player: &Player| player.page.said.as_ref().map(|said| said.text.clone()).unwrap_or_default();
    player.page.is_sung(Ear::is_opening(), "keys");
    assert!(player.find("The microphone opens").is_some());
    // (they let go before it was open)
    let mut played = Played::new(24000.0);
    played.block(Instant::now(), Some(2.0));
    played.push((0.0, 0.0));
    player.page.booth.has_played(played);
    player.press(Modifiers::NONE, Key::Tab);
    player.press(Modifiers::NONE, Key::Tab);
    player.page.is_written();
    assert!(!player.page.is_sung_to() && said(&player).contains("wasn't open yet"), "{}", said(&player));

    player.page.is_sung(Ear::cannot("there is no microphone"), "keys");
    player.look();
    assert!(!player.page.is_sung_to() && said(&player).contains("no microphone"), "{}", said(&player));
    assert_eq!(file.text(), SONG);
}

/// A new track has nothing on it yet, and its first notes can be sung.
#[test]
fn an_empty_track_can_be_sung_into() {
    let text = format!("{SONG}track new patch=init\n");
    let file = File::new("sung-new", &text);
    let mut player = Player::playing(&file);
    assert!(player.find("new").is_some());
    three_notes(&mut player, "new");
    assert_eq!(file.text(), format!("{text}>6 C4:1 D4:1 E4:1\n"));
}

fn pyin_hz(key: f64) -> f64 {
    crate::tune::pyin::hz_of(100.0 * key)
}
