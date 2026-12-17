use super::*;
use crate::tune::{booth, cli};
use eframe::egui::{Event, FullOutput, MouseWheelUnit, PointerButton, RawInput, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 700.0) };

/// Four bars of keys written once and played four times, a note after them, and
/// drums.
pub(super) const SONG: &str = "bpm 120\nsection A 0..16\nsection B 16..20\n\
                    track keys\n(C4:1 [E4 G4]:1@0.5 R:2)x4 R:2 A4:1 R:1\n\
                    track beat kit=909\n(BD SD:0.5 CH:0.5)x8\n";

/// A song file in a folder of its own that goes with it.
pub(crate) struct File(PathBuf);

impl File {
    pub(crate) fn new(name: &str, text: &str) -> File {
        // (numbered, since two tests at the same time may choose the same name)
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("patina-surface-{name}-{}-{n}", std::process::id()));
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
    /// Long enough for whoever saves next to have read what stands there: two seconds. A disk
    /// that counts whole ones doesn't say it so exactly, and there it's up to four more.
    pub(super) fn can_be_read(&self) {
        let when = std::fs::metadata(self.path()).unwrap().modified().unwrap();
        let is_coarse = when.duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() == 0;
        std::thread::sleep(Duration::from_millis(if is_coarse { 6000 } else { 2100 }));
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
    pub torn: bool,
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
    pub fn is_at(&mut self, second: f64) {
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
        self.tap(modifiers, key);
        self.look();
    }

    /// And nothing has to have come of it yet.
    pub fn tap(&mut self, modifiers: Modifiers, key: Key) {
        let old = std::mem::replace(&mut self.keys, modifiers);
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.keys = old;
    }

    /// How many texts say just this.
    pub fn count(&mut self, words: &str) -> usize {
        let output = self.frame(vec![]);
        let says = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if t.galley.text() == words);
        output.shapes.iter().filter(says).count()
    }

    /// Where a text with these words begins on the surface.
    pub fn find(&mut self, words: &str) -> Option<Pos2> {
        self.sign(words).map(|sign| sign.min)
    }

    /// And how far it goes.
    pub fn sign(&mut self, words: &str) -> Option<Rect> {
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
            let (page, drawn) = (&self.page, self.page.hand.text.as_str());
            let file = self.torn || std::fs::read_to_string(&self.file).is_ok_and(|text| text == drawn);
            if file && page.broken.is_some() == self.torn && page.runner.rests(drawn, self.torn) {
                return;
            }
            assert!(since.elapsed() < Duration::from_secs(10), "it never came: {drawn}");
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

/// The song's only note is gone, by the hand.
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
        }
        (0..25).for_each(|_| drop(player.frame(vec![])));
        let from = player.view().from;
        assert!(if goes { from < 0.2 } else { from > 5.0 }, "from {second}: {from}");
    }
}

/// Somebody's name is where something of theirs lies. A line without a note is its
/// track's; a tempo and a comment lie nowhere, and no name hangs over the first beat.
#[test]
fn nobody_is_where_nothing_is() {
    let file = File::new("nowhere", SONG);
    let mut player = Player::new(&file);
    let fast = SONG.replace("bpm 120\n", "bpm 124\n# faster\n");
    file.write(&fast);
    player.look();
    assert_eq!(player.page.hand.text, fast);
    assert_eq!(player.find("The file"), None);

    let louder = SONG.replace("track keys\n", "track keys gain=0.8\n");
    for text in [louder, SONG.to_string() + "automate keys.cutoff\n500 R:8 900:8\n"] {
        let file = File::new("somewhere", SONG);
        let mut player = Player::new(&file);
        file.write(&text);
        player.look();
        let lane = player.page.score.bands.iter().position(|band| band.name == "keys").unwrap();
        let (view, name) = (player.view(), player.sign("The file").expect("a name"));
        let off = (name.center().y - view.lane_y(lane)).abs();
        assert!(off < view.lane, "the name is {off} from the track");
    }
}

/// A wheel and the next page don't jump: the view sets off softly, comes to rest softly,
/// and is there at the same moment on a slow screen and on a fast one.
#[test]
fn the_view_glides() {
    let way = |frames: usize| {
        let mut glide = Glide { left: 1.0, speed: 0.0 };
        (0..frames).map(|_| glide.go(0.4 / frames as f64, FOLLOWS, 1e-4)).collect::<Vec<f64>>()
    };
    let sum = |steps: &[f64]| steps.iter().sum::<f64>();
    let early = sum(&way(12)[..3]);
    for frames in [12, 24, 48] {
        let steps = way(frames);
        let most = steps.iter().copied().fold(0.0, f64::max);
        assert!(steps[0] < 0.7 * most && steps[frames - 1] < 0.1 * most, "{steps:?}");
        assert!((sum(&steps[..frames / 4]) - early).abs() < 1e-9 && (sum(&steps) - 1.0).abs() < 2e-3, "{steps:?}");
    }

    // The line that plays gets to the right edge: the page stands still until then, turns,
    // and stands still again
    let file = File::new("glides", "bpm 120\ntrack a patch=init\n(A3:1 B3:1)x16\n");
    let mut player = Player::playing(&file);
    player.note(4.0, 57.0);
    let was = player.view();
    let right = was.beat(SCREEN.right() - 24.0);
    for beat in [right - 0.2, right + 0.1] {
        player.page.booth.song_is_at(beat / 2.0);
        player.frame(vec![]);
        assert_eq!(player.view().from, was.from);
    }
    let from: Vec<f64> = (0..40).map(|_| (player.frame(vec![]), player.view().from).1).collect();
    let far = from[39] - was.from;
    let begins = std::iter::once(was.from).chain(from.iter().copied());
    assert!(far > 5.0 && begins.zip(&from).all(|(a, b)| (0.0..0.2 * far).contains(&(b - a))), "{from:?}");
    assert!(from[15] - was.from > 0.9 * far && from[38] == from[39], "{from:?}");
    assert!((player.view().x(right + 0.1) - LEFT).abs() < 1.0, "{from:?}");
}

/// A line that is longer than the round: what isn't heard is in view with it, pale. Of a
/// long song there is a little, and one can go on to all of it.
#[test]
fn what_lies_behind_the_round_is_pale() {
    let file = File::new("behind", "bpm 120\nround 2 bars\ntrack a patch=init\nA3:4 B3:4 C4:2\n");
    let mut player = Player::new(&file);
    let shows = |player: &Player, i: usize| {
        let (view, band) = (player.view(), &player.page.score.bands[0]);
        let form = player.page.ink().form(&view, band, 0, &band.bodies[i]);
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
    player.page.glow.clear();
    let at = file.text().find("G3:4 ").unwrap();
    player.page.change(vec![Splice { at, old: "G3:4 ".into(), new: String::new() }]);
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
    player.drag(pos2(whole.x(13.4), 300.0), Vec2::ZERO);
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
pub(super) fn three_notes(player: &mut Player, track: &str) {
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
    player.tap(Modifiers::NONE, Key::Tab);
    assert!(player.page.is_sung_to());
    player.tap(Modifiers::NONE, Key::Tab);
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

    // (they said no when macOS asked)
    player.page.is_sung(Ear::open_if(|| Err(leave::REFUSED)), "keys");
    for _ in 0..1000 {
        std::thread::sleep(Duration::from_millis(10));
        player.look();
        if !player.page.is_sung_to() {
            break;
        }
    }
    assert!(said(&player).contains("Privacy & Security, Microphone"), "{}", said(&player));
    assert_eq!(file.text(), SONG);
}

/// Where Patina can't listen it doesn't promise it, and Tab says so and starts nothing.
#[test]
fn an_app_that_cannot_listen_says_so() {
    let file = File::new("sung-nowhere", SONG);
    let mut player = Player::new(&file);
    assert!(player.find("hold Tab to sing").is_some());
    player.page.can_listen = false;
    player.frame(vec![]);
    assert!(player.find("Space to play").is_some() && player.find("Tab").is_none());
    player.press(Modifiers::NONE, Key::Tab);
    assert!(!player.page.is_sung_to() && player.line().said().is_none());
    assert_eq!(player.page.said.as_ref().map(|said| said.text.as_str()), Some("The Mac app can't listen yet"));
    player.press(Modifiers::NONE, Key::Space);
    assert!(player.line().said().is_some());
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

/// A song that was just opened plays from its beginning, wherever the double-click has
/// left the pointer, until somebody touches it.
#[test]
fn space_starts_at_the_beginning_until_somebody_touches_the_song() {
    let file = File::new("untouched", SONG);
    let mut player = Player::new(&file);
    let there = pos2(player.view().x(13.4), 300.0);
    let from = |player: &Player| player.line().said().expect("nothing was said").1;
    player.frame(vec![Event::PointerMoved(there)]);
    for _ in 0..2 {
        player.press(Modifiers::NONE, Key::Space);
        assert_eq!(from(&player), Some(0.0));
        player.is_at(1.0);
        player.press(Modifiers::NONE, Key::Space);
        assert_eq!(player.line().wished().map(|(_, from)| from), Some(None));
        player.is_at(0.1);
    }
    player.drag(there, Vec2::ZERO);
    player.press(Modifiers::NONE, Key::Space);
    assert!(from(&player).is_some_and(|from| (from - (6.0 - BEFORE_BAR_S)).abs() < 1e-6), "it was clicked");
}

/// A lane's picture stays as long as it is what painting it anew would give: with a note in
/// the hand, after a change, in another tempo, and if only the lines have moved.
#[test]
fn a_picture_that_stays_is_as_if_painted_anew() {
    let file = File::new("pictures", SONG);
    let mut player = Player::new(&file);
    let meshes = |player: &mut Player| -> Vec<Shape> {
        let shapes = player.frame(vec![]).shapes.into_iter().map(|clipped| clipped.shape);
        shapes.filter(|shape| matches!(shape, Shape::Mesh(_))).collect()
    };
    let same = |player: &mut Player, when: &str| {
        player.page.glow.clear();
        std::thread::sleep(COOLS_EVERY);
        player.frame(vec![]);
        let kept = meshes(player);
        player.page.pictures = None;
        assert!(kept == meshes(player), "{when}");
    };
    same(&mut player, "from afar");
    let at = player.note(18.0, 69.0).center();
    player.frame(vec![Event::PointerMoved(at)]);
    same(&mut player, "close up");

    let beat = player.page.score.bands.iter().position(|band| band.drums).unwrap();
    let drums = |player: &Player| {
        let lane = player.page.pictures.as_ref().unwrap().lanes[beat].as_ref().expect("the drums aren't in view");
        (Arc::clone(&lane.copper), Arc::clone(&lane.notes))
    };
    let before = drums(&player);
    let by = player.up(3.0);
    player.take(at, by);
    let after = drums(&player);
    assert!(Arc::ptr_eq(&before.0, &after.0) && Arc::ptr_eq(&before.1, &after.1), "the drums were painted again");
    same(&mut player, "in the hand");
    player.button(at + by, false);
    assert_ne!(file.text(), SONG);
    same(&mut player, "let go");
    for (when, text) in [
        ("another tempo", file.text().replace("bpm 120", "bpm 90")),
        ("the lines have moved", file.text().replace("bpm 120", "bpm 90\n# a remark")),
    ] {
        file.write(&text);
        player.look();
        same(&mut player, when);
    }
}

/// A note has no two rows in one place, however short it is and from however far: the light
/// around it had a spike there, and the card got corners for nothing. Only where one end is
/// higher than the other there are two, one for each.
#[test]
fn no_two_rows_of_a_note_lie_in_one_place() {
    let file = File::new("rows", "bpm 120\ntrack keys\nC4:0.125 D4:0.25 E4:0.5 F4:1 G4:2 A4:4 B4:8\n");
    let player = Player::new(&file);
    let (score, extent) = (&player.page.score, player.page.extent);
    let band = &score.bands[0];
    assert_eq!(band.bodies.len(), 7);
    for part in 0..=20 {
        let closer = paint::closest(SCREEN, score.end) * part as f64 / 20.0;
        let view = View::new(SCREEN, extent, closer, 1.0);
        for b in &band.bodies {
            let rows = view.form(band, 0, b, score).rows;
            let apart = |a: &[f32; 3], b: &[f32; 3]| b[0] - a[0] > 0.01;
            assert!(rows.windows(2).all(|two| apart(&two[0], &two[1]) || (two[1][1] - two[0][1]).abs() > 0.09), "{part}: {rows:?}");
            assert!(rows.windows(3).all(|three| apart(&three[0], &three[2])), "{part}: {rows:?}");
        }
    }
}

/// A note that ends on its way up looks like that: it goes into its round end without a step,
/// as high and as bright as it got, and one can always see it. Whoever pulls its end across the
/// place where it comes to its height sees nothing jump.
#[test]
fn a_note_that_ends_on_its_way_up_grows_up_to_its_end() {
    let file = File::new("slow", "bpm 100\ntrack slow\nA4:2 R:6\n");
    let player = Player::new(&file);
    let (score, extent) = (&player.page.score, player.page.extent);
    // (a beat until it comes to its height)
    let mut band = score.bands[0].clone();
    (band.envelope.attack, band.envelope.decay, band.envelope.sustain) = (0.6, 1.0, 0.8);
    let closest = paint::closest(SCREEN, score.end);
    for closer in [0.0, 0.5 * closest, closest] {
        let view = View::new(SCREEN, extent, closer, 1.0);
        let form = |cents: u32| {
            let mut b = band.bodies[0].clone();
            b.end = b.beat + cents as f64 / 100.0;
            view.form(&band, 0, &b, score).rows
        };
        // How high and how bright it is at so much of its length
        let at = |rows: &[[f32; 3]], part: f32| {
            let x = rows[0][0] + part * (rows[rows.len() - 1][0] - rows[0][0]);
            let i = rows.iter().position(|row| row[0] >= x).unwrap().max(1);
            let (a, b) = (rows[i - 1], rows[i]);
            let t = ((x - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0);
            [1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
        };
        let mut before = form(10);
        for cents in 11..200 {
            let rows = form(cents);
            let bright = rows[rows.len() - 1][2];
            assert!(bright >= 0.4 && rows.iter().all(|row| row[2] <= bright + 1e-4), "{cents}: {rows:?}");
            if cents <= 100 {
                let steps = |two: &[[f32; 3]]| two[1][0] - two[0][0] < 0.01 && (two[1][1] - two[0][1]).abs() > 0.1;
                assert!(!rows.windows(2).any(steps), "{cents}: {rows:?}");
            }
            for part in [0.2, 0.4, 0.6, 0.8] {
                let ([high, bright], [was_high, was_bright]) = (at(&rows, part), at(&before, part));
                let jumps = (high - was_high).abs() > 0.8 || (bright - was_bright).abs() > 0.05;
                assert!(!jumps, "{cents} at {part}: {was_high} to {high}, {was_bright} to {bright}");
            }
            before = rows;
        }
    }
}

/// The hand's light over a picture is what painting in that light gives.
#[test]
fn the_light_of_a_hand_comes_over_a_picture() {
    let file = File::new("light", SONG);
    let mut player = Player::new(&file);
    let at = player.note(18.0, 69.0).center();
    let (view, bands) = (player.view(), &player.page.score.bands);
    let lane = bands.iter().position(|band| !band.drums).unwrap();
    let lamps = [Lamp { at, reach: 190.0, color: WARM, strength: 0.3 }];
    let painted = |lamps: &[Lamp]| {
        let mut mesh = Mesh::default();
        let edges = Edges::of(&view, &bands[lane], lane);
        paint::band(&mut mesh, &view, &Light { screen: view.field, lamps }, &edges, lane);
        Arc::new(mesh)
    };
    let (dark, bright) = (painted(&[]), painted(&lamps));
    let over = paint::lit(&dark, &Light { screen: view.field, lamps: &lamps });
    let far = |a: &Mesh, b: &Mesh| {
        let colors = a.vertices.iter().zip(&b.vertices).flat_map(|(a, b)| a.color.to_array().into_iter().zip(b.color.to_array()));
        colors.map(|(a, b)| a.abs_diff(b)).max().unwrap()
    };
    assert!(far(&dark, &bright) > 20, "the light does nothing");
    assert!(far(&over, &bright) <= 2, "{}", far(&over, &bright));
    assert!(Arc::ptr_eq(&dark, &paint::lit(&dark, &Light { screen: view.field, lamps: &[] })));
}

/// How long a frame takes in a long song, from afar and close up: after a change, with
/// nothing new, and with a note in the hand. And what the graphics card gets from it.
#[test]
#[ignore = "a clock"]
fn how_long_a_frame_takes() {
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1e3;
    let told = |name: &str, mut took: Vec<f64>| {
        took.sort_by(f64::total_cmp);
        println!("  {name:<40} {:>8.3} {:>8.3}", took[took.len() / 2], took[took.len() - 1]);
    };
    let song = std::fs::read_to_string("songs/one-note-at-a-time.song").unwrap();
    let file = File::new("clock", &song);
    let player = Player::new(&file);
    let bands = &player.page.score.bands;
    println!("{} notes, {} bands", bands.iter().map(|band| band.bodies.len()).sum::<usize>(), bands.len());
    println!("  {:<40} {:>8} {:>8}", "ms", "median", "longest");
    let lane = (0..bands.len()).filter(|lane| !bands[*lane].drums).max_by_key(|lane| bands[*lane].bodies.len()).unwrap();
    let middle = bands[lane].bodies[bands[lane].bodies.len() / 2].beat;
    let closest = paint::closest(SCREEN, player.page.score.end);
    let extent = player.page.extent;
    drop(player);

    for closer in [0.0, 0.25 * closest, 0.5 * closest, closest - 1.4] {
        let near = View::new(SCREEN, extent, closer, 1.0);
        let there = |file: &File| {
            let mut player = Player::new(file);
            player.page.closer = closer;
            let wide = (SCREEN.width() as f64 / near.zoom).min(player.page.score.end);
            player.page.from = (middle - 0.5 * wide).max(0.0);
            (player.page.top, player.page.seen) = (350.0 - lane as f32 * near.lane, None);
            player.frame(vec![]);
            player.frame(vec![]);
            player
        };
        let file = File::new("clock", &song);
        let mut player = there(&file);
        println!("closer {closer:.2} of {closest:.2}");
        let view = player.view();
        let band = &player.page.score.bands[lane];
        let spots = band.bodies.iter().map(|b| view.around(band, lane, b).center()).filter(|at| SCREEN.contains(*at));
        let taken = |at: &Pos2| player.page.taken(&view, *at).is_some_and(|drag| drag.body.is_some());
        let at = spots.into_iter().find(taken).expect("no note can be taken");
        let semi = view.semi_of(band).max(4.0);

        player.frame(vec![Event::PointerMoved(at)]);
        player.button(at, true);
        for (name, by) in [("another key in every frame", 1.0), ("the pointer moves, not the note", 0.1)] {
            let pull = |i: usize| {
                let to = at - vec2(0.0, semi * (2.0 + by * (i % 2) as f32));
                let start = Instant::now();
                player.frame(vec![Event::PointerMoved(to)]);
                ms(start)
            };
            told(name, (0..60).map(pull).collect());
        }
        player.button(at - vec2(0.0, 2.0 * semi), false);
        let pulled = file.text();
        assert_ne!(pulled, song);

        // (to write what the song said before the hand came would be no change)
        let file = File::new("clock", &song);
        let mut player = there(&file);
        for (name, other) in [("a note was changed", pulled.clone()), ("a remark was changed", format!("{song}# x\n"))] {
            let change = |i: usize| {
                let text = if i % 2 == 0 { &other } else { &song };
                file.write(text);
                let since = Instant::now();
                while player.page.hand.text != *text {
                    assert!(since.elapsed() < Duration::from_secs(10), "it never came");
                    player.page.keep_up();
                    std::thread::sleep(Duration::from_millis(1));
                }
                let start = Instant::now();
                player.frame(vec![]);
                ms(start)
            };
            told(name, (0..20).map(change).collect());
        }
        file.write(&song);
        player.look();
        player.page.glow.clear();
        std::thread::sleep(2 * COOLS_EVERY);
        player.frame(vec![]);
        let (mut still, mut card, mut corners) = (Vec::new(), Vec::new(), 0);
        for _ in 0..60 {
            let start = Instant::now();
            let output = player.frame(vec![]);
            still.push(ms(start));
            let start = Instant::now();
            let jobs = player.ctx.tessellate(output.shapes, output.pixels_per_point);
            card.push(ms(start));
            let count = |job: &egui::ClippedPrimitive| match &job.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            };
            corners = jobs.iter().map(count).sum();
        }
        told("nothing new", still);
        told("for the card, in every frame", card);
        let lanes = || player.page.pictures.iter().flat_map(|pictures| pictures.lanes.iter().flatten());
        let copper: usize = lanes().map(|lane| lane.copper.vertices.len()).sum();
        let notes: usize = lanes().map(|lane| lane.notes.vertices.len()).sum();
        println!("  {corners} corners, {copper} of them copper and {notes} notes");

        for (name, along, nearer) in [("it goes along", 8.0 / near.zoom, 0.0), ("it goes closer", 0.0, 0.01)] {
            let go = |i: usize| {
                let way = if i % 2 == 0 { 1.0 } else { -1.0 };
                player.page.from += way * along;
                player.page.closer += way * nearer;
                let start = Instant::now();
                player.frame(vec![]);
                ms(start)
            };
            told(name, (0..60).map(go).collect());
        }
    }
}
