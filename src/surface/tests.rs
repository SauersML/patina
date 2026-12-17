use super::*;
use crate::tune::{booth, cli};
use eframe::egui::{Event, FullOutput, MouseWheelUnit, PointerButton, RawInput, Vec2};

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
    fn path(&self) -> PathBuf {
        self.0.join("a.song")
    }
    pub(crate) fn text(&self) -> String {
        std::fs::read_to_string(self.path()).unwrap()
    }
    fn write(&self, text: &str) {
        // (a file system's clock may be so coarse)
        std::thread::sleep(Duration::from_millis(20));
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
struct Player {
    ctx: egui::Context,
    page: Page,
    time: f64,
    keys: Modifiers,
}

impl Player {
    fn new(page: Page) -> Player {
        let mut player = Player { ctx: egui::Context::default(), page, time: 0.0, keys: Modifiers::NONE };
        player.frame(vec![]);
        player
    }

    /// At a song that Space plays already.
    fn playing(page: Page) -> Player {
        let mut player = Player::new(page);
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
            page.keep_up();
            let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
            bare.show(ctx, |ui| page.show(ui, None));
        })
    }

    fn view(&self) -> View {
        self.page.view(SCREEN, 1.0)
    }

    /// Go close to where the note stands that begins on `beat` with this key.
    fn note(&mut self, beat: f64, key: f64) -> Rect {
        let is_it = |b: &Body| (b.beat - beat).abs() < 1e-6 && b.key.is_some_and(|k| (k - key).abs() < 1e-3);
        let bands = &self.page.score.bands;
        let found = bands.iter().enumerate().find_map(|(lane, band)| Some((lane, band.bodies.iter().find(|b| is_it(b))?.clone())));
        let (lane, body) = found.unwrap_or_else(|| panic!("no {key} on beat {beat}"));
        self.page.closer = paint::closest(SCREEN, self.page.score.end) - 1.4;
        let near = View::new(SCREEN, &self.page.score, self.page.closer, 1.0);
        (self.page.from, self.page.top) = (beat - 3.0, 350.0 - lane as f32 * near.lane);
        self.view().around(&self.page.score.bands[lane], lane, &body)
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, self.keys);
        self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers }]);
    }

    /// Take what is at `from` along.
    fn take(&mut self, from: Pos2, by: Vec2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for i in 1..=10 {
            self.frame(vec![Event::PointerMoved(from + by * (i as f32 / 10.0))]);
        }
    }

    /// And let go there.
    fn drag(&mut self, from: Pos2, by: Vec2) {
        self.take(from, by);
        self.button(from + by, false);
    }

    fn press(&mut self, modifiers: Modifiers, key: Key) {
        let old = std::mem::replace(&mut self.keys, modifiers);
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.keys = old;
    }

    /// How many texts say just this.
    fn count(&mut self, words: &str) -> usize {
        let output = self.frame(vec![]);
        let says = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, Shape::Text(t) if t.galley.text() == words);
        output.shapes.iter().filter(says).count()
    }

    /// Where a text with these words stands on the surface.
    fn find(&mut self, words: &str) -> Option<Pos2> {
        let output = self.frame(vec![]);
        output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains(words) => Some(t.pos),
            _ => None,
        })
    }

    fn line(&self) -> &Line {
        &self.page.line
    }

    /// So late that the surface looks at its file again.
    fn look(&mut self) {
        std::thread::sleep(LOOK_EVERY + Duration::from_millis(20));
        self.frame(vec![]);
    }

    /// Up by so many semitones, for the keys.
    fn up(&self, semitones: f32) -> Vec2 {
        vec2(0.0, -semitones * self.view().semi_of(&self.page.score.bands[1]))
    }
}

/// From afar all of the song is there, with the names of its parts and tracks; a
/// wheel goes closer to where the pointer is, and there the notes have names.
#[test]
fn a_wheel_goes_from_the_whole_song_to_one_note() {
    let file = File::new("closer", SONG);
    let mut player = Player::new(file.page());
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
    let mut player = Player::playing(file.page());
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
    let mut player = Player::new(file.page());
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
        let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::playing(file.page());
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
    let mut player = Player::new(file.page());
    let r = player.note(0.0, 52.0);
    player.drag(pos2(r.right() - 2.0, r.center().y), vec2(-1.2 * r.width(), 0.0));
    assert!(player.page.score.bands.is_empty() && !file.text().contains("E3"), "{}", file.text());
    assert!(player.find("The player looks for the strings anew").is_some());
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), text);

    let at = player.note(0.0, 52.0).center();
    let up = vec2(0.0, -2.0 * player.view().semi_of(&player.page.score.bands[0]));
    player.take(at, up);
    let theirs = text.replace("E3:4", "R:4");
    file.write(&theirs);
    player.button(at + up, false);
    assert!(player.page.score.bands.is_empty());
    assert!(player.find("Somebody else has just changed this note").is_some());
    assert_eq!(file.text(), theirs);
}

/// An edit that can't be taken back right now can be later.
#[test]
fn an_edit_is_kept_until_it_is_taken_back() {
    let file = File::new("kept", SONG);
    let mut player = Player::new(file.page());
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.drag(at, down);
    let text = SONG.replace("A4:1", "G4:1");
    assert_eq!(file.text(), text);
    // (a folder where the new text would be written first)
    let taken = file.0.join(format!(".a.song.{}.tmp", std::process::id()));
    std::fs::create_dir(&taken).unwrap();
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), text);
    assert!(player.page.said.is_some(), "it doesn't say that nothing was written");
    std::fs::remove_dir(&taken).unwrap();
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
    player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(file.text(), text);
}

/// A disk may count in whole seconds, and another note is no longer than the one
/// before it: then only the text tells that somebody has written there.
#[test]
fn a_change_within_a_tick_of_the_disks_clock_is_seen() {
    let file = File::new("tick", SONG);
    let mut player = Player::new(file.page());
    let then = std::fs::metadata(file.path()).unwrap().modified().unwrap();
    let write = |text: &str, at: SystemTime| {
        file.write(text);
        std::fs::File::options().write(true).open(file.path()).unwrap().set_modified(at).unwrap();
    };
    let theirs = SONG.replace("A4:1", "B4:1");
    write(&theirs, then);
    assert_eq!(stamp(file.path().to_str().unwrap()), player.page.seen);
    player.look();
    assert_eq!(player.page.hand.text, theirs);

    // later nothing is read any more until the file has another time
    player.page.new_since -= TICK;
    player.look();
    assert!(player.page.sure);
    write(SONG, then + 2 * TICK);
    player.look();
    assert!(player.page.hand.text == SONG && !player.page.sure);
}

/// Somebody else has written in the file while the hand was on a note: both are
/// in the file, theirs glows, and the pull can still be taken back.
#[test]
fn two_can_write_in_one_song() {
    let file = File::new("two", SONG);
    let mut player = Player::playing(file.page());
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
    assert_eq!(file.text(), more.replace("G4:1 R:1", "A4:1 R:1"));

    // a text that can't be read is neither shown nor written over
    file.write("track keys\nH4");
    player.look();
    assert!(player.find("The file can't be read right now").is_some());
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-1.0);
    player.drag(at, down);
    assert_eq!(file.text(), "track keys\nH4");
}

/// An editor still has the song from before two pulls, and saves it with a change of its
/// own. The file is as it was saved, the window says what is missing, and both pulls can
/// be made again in the new text, and taken back.
#[test]
fn a_save_from_before_your_changes_is_said_and_they_come_back() {
    let file = File::new("stale", SONG);
    let mut player = Player::new(file.page());
    let pull = |player: &mut Player, beat: f64, key: f64, by: f32| {
        let (at, by) = (player.note(beat, key).center(), player.up(by));
        player.drag(at, by);
    };
    pull(&mut player, 18.0, 69.0, -2.0);
    pull(&mut player, 4.0, 60.0, 2.0);
    let with_mine = |text: &str| text.replace("A4:1", "G4:1").replace("(C4:1", "(D4:1");
    assert_eq!(file.text(), with_mine(SONG));

    let theirs = format!("{}# the end\n", SONG.replace("bpm 120", "bpm 100"));
    file.write(&theirs);
    player.look();
    assert_eq!(file.text(), theirs);
    assert_eq!(player.page.hand.text, theirs);
    assert!(player.find("The file was saved without your last 2 changes.").is_some());
    let again = Modifiers::COMMAND | Modifiers::SHIFT;
    player.press(again, Key::Z);
    assert_eq!(file.text(), theirs.replace("A4:1", "G4:1"));
    player.press(again, Key::Z);
    assert_eq!(file.text(), with_mine(&theirs));
    for text in [theirs.replace("A4:1", "G4:1"), theirs.clone()] {
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(file.text(), text);
    }

    // a text that has them is saved without a word
    player.press(again, Key::Z);
    file.write(&file.text().replace("bpm 100", "bpm 90"));
    player.look();
    assert_eq!(player.find("The file was saved"), None);
    player.press(again, Key::Z);
    assert_eq!(file.text(), with_mine(&theirs).replace("bpm 100", "bpm 90"));
}

/// The same, and before the window has looked at the file the hand pulls another note, or
/// takes the last one back: the new pull is in the file, the lost one waits, and Cmd-Z
/// takes nothing else.
#[test]
fn a_change_that_was_saved_over_outlives_the_next_one() {
    let theirs = SONG.replace("bpm 120", "bpm 100");
    for undo in [false, true] {
        let file = File::new(&format!("over-{undo}"), SONG);
        let mut player = Player::new(file.page());
        let first = player.note(5.0, 64.0).center();
        let up = player.up(1.0);
        player.drag(first, up);
        let second = player.note(18.0, 69.0).center();
        let down = player.up(-2.0);
        player.drag(second, down);
        let after_one = SONG.replace("[E4", "[F4");
        assert_eq!(file.text(), after_one.replace("A4:1", "G4:1"));
        if undo {
            let theirs = after_one.replace("bpm 120", "bpm 100");
            file.write(&theirs);
            player.page.looked = Instant::now();
            player.press(Modifiers::COMMAND, Key::Z);
            assert_eq!(file.text(), theirs, "Cmd-Z took the pull before it");
            player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            assert_eq!(file.text(), theirs.replace("A4:1", "G4:1"));
            continue;
        }
        file.write(&theirs);
        let third = player.note(4.0, 60.0).center();
        let up = player.up(2.0);
        player.drag(third, up);
        let theirs = theirs.replace("(C4:1", "(D4:1");
        assert_eq!(file.text(), theirs);
        for text in [theirs.replace("[E4", "[F4"), theirs.replace("[E4", "[F4").replace("A4:1", "G4:1")] {
            player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            assert_eq!(file.text(), text);
        }
    }
}

/// Some editors empty a file and then write it. A look in between is no change.
#[test]
fn a_file_that_is_being_written_has_lost_nothing() {
    let file = File::new("empty", SONG);
    let mut player = Player::new(file.page());
    let (at, down) = (player.note(18.0, 69.0).center(), player.up(-2.0));
    player.drag(at, down);
    let mine = file.text();
    file.write("");
    player.look();
    assert_eq!(player.page.hand.text, mine);
    file.write(&mine.replace("bpm 120", "bpm 100"));
    player.look();
    assert_eq!(player.find("The file was saved"), None);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG.replace("bpm 120", "bpm 100"));
}

#[test]
fn an_edit_is_made_again_only_where_its_place_is_certain() {
    let edit = |at: usize, old: &str, new: &str| vec![Splice { at, old: old.into(), new: new.into() }];
    let old = "a\nb c\nd\n";
    for (new, then) in [
        ("x\nb c\ny\n", Some("x\nb e\ny\n")),
        ("a\nz b c\nd\n", Some("a\nz b e\nd\n")),
        ("x\nb\ny\n", None),
        ("x\nb c\nb c\ny\n", None),
    ] {
        let made = again(old, new, &[edit(4, "c", "e")]);
        assert_eq!(made.map(|(_, text)| text).as_deref(), then, "{new}");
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
    let mut player = Player::new(file.page());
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

#[test]
fn an_edit_is_carried_over_what_somebody_else_writes() {
    let splice = |at: usize, old: &str, new: &str| Splice { at, old: old.into(), new: new.into() };
    let old = "aa bb cc dd ee";
    // made one after the other: cc to c, ee to eee; the text is then `old`
    let edits = || vec![vec![splice(6, "cc", "c")], vec![splice(12, "ee", "eee")]];
    for (new, kept) in [
        ("aaaa bb cc dd ee", vec![vec![splice(8, "cc", "c")], vec![splice(14, "ee", "eee")]]),
        ("aa bb cc dd ee ff", edits()),
        ("aa bb cc d ee", vec![vec![splice(6, "cc", "c")], vec![splice(11, "ee", "eee")]]),
        ("aa bb x dd ee", vec![vec![splice(11, "ee", "eee")]]),
        ("aa bb cc dd ff", vec![]),
    ] {
        let mut edits = edits();
        Gap::between(old, new).carry(&mut edits);
        assert_eq!(edits, kept, "{new}");
    }
}

/// The song stands still until Space, whoever writes in it, and one line says so. It is
/// gone with the first Space and stays away.
#[test]
fn it_opens_silent_and_says_how_to_play() {
    let file = File::new("silent", SONG);
    let mut player = Player::new(file.page());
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
    let mut player = Player::playing(file.page());
    assert_eq!((player.page.now(), player.page.score.end), (Some(1.0), 8.0));
    player.page.booth.song_is_at(4.0 * 25.0 + 1.5);
    player.frame(vec![]);
    assert_eq!(player.page.now(), Some(1.5));
}

/// Space plays from the bar the pointer is in, close up from the beat, with the
/// text as it is, and stops it.
#[test]
fn space_plays_from_where_the_pointer_is_and_stops() {
    let file = File::new("space", SONG);
    let mut player = Player::new(file.page());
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

/// A song that was just opened plays from its beginning, wherever the double-click has
/// left the pointer, until somebody touches it.
#[test]
fn space_starts_at_the_beginning_until_somebody_touches_the_song() {
    let file = File::new("untouched", SONG);
    let mut player = Player::new(file.page());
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

/// With Shift, Space plays only the track under the pointer. While the song plays it
/// goes on so where it is, and once more brings the others back.
#[test]
fn with_shift_one_track_is_heard() {
    let file = File::new("one-track", SONG);
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::playing(file.page());
    three_notes(&mut player, "keys");
    let text = SONG.replace("A4:1 R:1\n", "A4:1 R:1\n>6 C4:1 D4:1 E4:1\n");
    assert_eq!(file.text(), text);
    assert_eq!(player.line().said(), Some((text, None)));
    assert_eq!(player.page.glow.values().filter(|glow| glow.yours).count(), 3);
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
}

/// Somebody else saves the song while a line is being sung: both are in it, and only the
/// line is taken back.
#[test]
fn a_save_while_somebody_sings_is_kept() {
    let file = File::new("sung-saved", SONG);
    let mut player = Player::playing(file.page());
    let theirs = SONG.replace("SD:0.5", "SD:0.25 SD:0.25");
    // (the window doesn't look at its file before the line is there)
    player.page.looked = Instant::now() + Duration::from_secs(60);
    file.write(&theirs);
    three_notes(&mut player, "keys");
    assert_eq!(file.text(), theirs.replace("A4:1 R:1\n", "A4:1 R:1\n>6 C4:1 D4:1 E4:1\n"));
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);
}

/// As long as the microphone is open there is a light, also before the song is heard and
/// where one doesn't see the track; and Escape shuts it, with nothing written.
#[test]
fn nobody_is_listened_to_unseen() {
    use crate::sing::ear::Ear;
    let file = File::new("sung-light", SONG);
    let mut player = Player::new(file.page());
    player.page.is_sung(Ear::has_heard(vec![0.0; 100], 24000, Instant::now(), 0.0), "keys");
    let inside = |at: Option<Pos2>| at.is_some_and(|at| SCREEN.contains(at));
    assert!(player.page.now().is_none() && inside(player.find("let Tab go")));
    player.note(18.0, 69.0);
    player.page.top -= 2000.0;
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
    let mut player = Player::new(file.page());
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
    let mut player = Player::playing(file.page());
    assert!(player.find("new").is_some());
    three_notes(&mut player, "new");
    assert_eq!(file.text(), format!("{text}>6 C4:1 D4:1 E4:1\n"));
}

fn pyin_hz(key: f64) -> f64 {
    crate::tune::pyin::hz_of(100.0 * key)
}
