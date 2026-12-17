use super::*;
use crate::tune::booth;
use eframe::egui::{Event, FullOutput, PointerButton, RawInput, Shape};

const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 600.0) };

/// Four bars of keys written once and played four times, a note after them, and
/// drums.
const SONG: &str = "bpm 120\nsection A 0..16\nsection B 16..20\n\
                    track keys\n(C4:1 [E4 G4]:1@0.5 R:2)x4 R:2 A4:1 R:1\n\
                    track beat kit=909\n(BD SD:0.5 CH:0.5)x8\n";

/// A song file in a folder of its own that goes with it.
pub(crate) struct File(PathBuf);

impl File {
    pub(crate) fn new(name: &str, text: &str) -> File {
        let dir = std::env::temp_dir().join(format!("patina-bench-{}-{}", name, std::process::id()));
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
    /// The page for it, beside a song that nobody plays.
    pub(crate) fn page(&self) -> Page {
        let (booth, speaker) = booth::open(24000.0, Arc::default());
        std::mem::forget(speaker);
        let path = self.path();
        Page::open(path.to_str().unwrap(), booth, Some(Line::idle(false))).unwrap().unwrap()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Somebody at the page, in a window that is never drawn.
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
            bare.show(ctx, |ui| page.show(ui));
        })
    }

    fn view(&mut self) -> View {
        let beside = Rect::from_min_max(pos2(LIST_W + GAP, 0.0), SCREEN.max);
        let field = self.page.places(beside).1;
        self.page.view(field)
    }

    /// Where the note stands that begins on `beat` with this key.
    fn note(&mut self, beat: f64, key: f64) -> Rect {
        self.page.from = beat - 8.0; // (in view, as far as the song goes)
        let view = self.view();
        let score = &self.page.score;
        let found = score.bodies.iter().find(|b| (b.beat - beat).abs() < 1e-6 && (b.key - key).abs() < 1e-3);
        view.body(score, found.unwrap_or_else(|| panic!("no {key} on beat {beat}: {:?}", score.bodies)))
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, self.keys);
        self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers }]);
    }

    /// Take what is at `from` to `to`.
    fn take(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for i in 1..=10 {
            self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 10.0))]);
        }
    }

    /// And let go there.
    fn drag(&mut self, from: Pos2, by: Vec2) {
        self.take(from, from + by);
        self.button(from + by, false);
    }

    fn press(&mut self, modifiers: Modifiers, key: Key) {
        let old = std::mem::replace(&mut self.keys, modifiers);
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.keys = old;
    }

    /// Whether a text on the page has these words.
    fn says(&mut self, words: &str) -> bool {
        let output = self.frame(vec![]);
        output.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(words)))
    }

    fn line(&self) -> &Line {
        self.page.line.as_ref().unwrap()
    }

    /// So late that the page looks at its file again.
    fn look(&mut self) {
        std::thread::sleep(LOOK_EVERY + Duration::from_millis(20));
        self.frame(vec![]);
    }
}

#[test]
fn what_is_written_once_stands_in_a_frame() {
    let hand = Hand::read(SONG).unwrap();
    let song = read_with_places(SONG).unwrap().0;
    let tracks = tracks(&hand, &song);
    assert_eq!(tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["keys", "beat"]);

    let keys = Score::of(&hand, tracks[0].channel);
    assert_eq!(keys.blocks, [Block { from: 0.0, to: 4.0, last: 16.0, times: 4 }]);
    let seen: Vec<_> = keys.bodies.iter().map(|b| (b.beat, b.key, b.copy)).collect();
    assert_eq!(seen[..4], [(0.0, 60.0, false), (1.0, 64.0, false), (1.0, 67.0, false), (4.0, 60.0, true)]);
    assert_eq!(seen.len(), 13);
    assert_eq!(seen[12], (18.0, 69.0, false));
    assert!(keys.drums.is_none());

    let beat = Score::of(&hand, tracks[1].channel);
    assert_eq!(beat.drums, Some(vec![36, 38, 42]), "from the floor up");
    assert_eq!(beat.bodies[..3].iter().map(|b| beat.row(b.key)).collect::<Vec<_>>(), [0.0, 1.0, 2.0]);
}

/// A pull shows at once where all copies go; let go, it is in the file, and the
/// song that plays gets the text.
#[test]
fn a_note_pulled_up_moves_everywhere_and_is_heard() {
    let file = File::new("up", SONG);
    let mut player = Player::new(file.page());
    let (at, row) = (player.note(4.0, 60.0), player.view().row);
    player.take(at.center(), at.center() - vec2(0.0, 2.0 * row));
    let moved = &player.page.drag.as_ref().unwrap().moved.as_ref().unwrap().1;
    let up: Vec<f64> = moved.bodies.iter().filter(|b| b.key == 62.0).map(|b| b.beat).collect();
    assert_eq!(up, [0.0, 4.0, 8.0, 12.0]);
    assert!(player.says("D4, was C4. All 4 move together"));
    assert_eq!(player.page.finger().map(|f| f.1), Some(62));
    assert_eq!(file.text(), SONG, "written before it was let go");
    assert!(player.line().said().is_none());

    let to = at.center() - vec2(0.0, 2.0 * row);
    player.button(to, false);
    let text = SONG.replace("(C4:1", "(D4:1");
    assert_eq!(file.text(), text);
    assert_eq!(player.line().said(), Some((text, None)));
    assert!(player.page.finger().is_none());
    // the same copy is in the hand still
    let held = player.page.held.unwrap();
    assert_eq!(player.page.hand.steps[held.0].beat, 4.0);

    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), SONG);
    assert_eq!(player.line().said(), Some((SONG.to_string(), None)));
    player.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(file.text(), SONG.replace("(C4:1", "(D4:1"));
}

#[test]
fn sideways_by_its_end_and_how_hard() {
    for (name, keys, pull, then) in [
        ("later", Modifiers::NONE, "later", "R:2.5 A4:1 R:0.5"),
        ("longer", Modifiers::NONE, "longer", "R:2 A4:1.5 R:0.5"),
        ("harder", Modifiers::COMMAND, "up", "R:2 A4:1@0.9 R:1"),
    ] {
        let file = File::new(name, SONG);
        let mut player = Player::new(file.page());
        let (at, zoom) = (player.note(18.0, 69.0), player.view().zoom as f32);
        player.keys = keys;
        match pull {
            "later" => player.drag(at.center(), vec2(0.5 * zoom, 0.0)),
            "longer" => player.drag(pos2(at.right() - 2.0, at.center().y), vec2(0.5 * zoom, 0.0)),
            _ => {
                // (0.8 is how hard a note is struck that doesn't say)
                let was = player.page.score.bodies.iter().find(|b| b.key == 69.0).unwrap().vel;
                player.drag(at.center(), vec2(0.0, -(0.9 - was) * LEVEL_TRAVEL));
            }
        }
        assert_eq!(file.text(), SONG.replace("R:2 A4:1 R:1", then), "{name}");
    }
}

/// What can't be moved says so in the words of the hand, in the line's place, and
/// nothing is written.
#[test]
fn what_cannot_be_moved_says_why_and_stays() {
    let text = SONG.replace("(C4:1", "(440hz:1");
    let file = File::new("why", &text);
    let mut player = Player::new(file.page());
    let (at, row) = (player.note(0.0, 69.0), player.view().row);
    player.take(at.center(), at.center() - vec2(0.0, row));
    assert!(player.says("line 5: this note is written in hertz"));
    player.button(at.center() - vec2(0.0, row), false);
    assert_eq!(file.text(), text);
    assert!(player.line().said().is_none());

    // drums have rows, but no pitch
    player.page.turn_to(1);
    let (at, row) = (player.note(0.0, 36.0), player.view().row);
    player.take(at.center(), at.center() - vec2(0.0, row));
    assert!(player.says("a drum hit or a slice has no pitch to move"));
}

/// Somebody else has written in the file while the hand was on a note: both are
/// in the file, theirs glows, and the pull can still be taken back.
#[test]
fn two_can_write_in_one_song() {
    let file = File::new("two", SONG);
    let mut player = Player::new(file.page());
    let (at, row) = (player.note(18.0, 69.0), player.view().row);
    player.take(at.center(), at.center() + vec2(0.0, 2.0 * row));
    let theirs = format!("# theirs\n{}", SONG.replace("(C4:1", "(C5:1"));
    file.write(&theirs);
    player.button(at.center() + vec2(0.0, 2.0 * row), false);
    let both = theirs.replace("A4:1 R:1", "G4:1 R:1");
    assert_eq!(file.text(), both);
    assert_eq!(player.line().said(), Some((both.clone(), None)));
    assert_eq!(player.page.glow.len(), 4, "the four C5");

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
    assert!(player.says("The file can't be read right now"));
    let (at, row) = (player.note(18.0, 69.0), player.view().row);
    player.drag(at.center(), vec2(0.0, row));
    assert_eq!(file.text(), "track keys\nH4");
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

/// Space sends the song to the bar before the note in hand, with the text as it
/// is, and stops it.
#[test]
fn space_plays_from_the_bar_before_and_stops() {
    let file = File::new("space", SONG);
    let mut player = Player::new(file.page());
    let at = player.note(18.0, 69.0).center();
    player.drag(at, Vec2::ZERO);
    assert_eq!(player.line().said(), None, "a click has changed something");
    player.press(Modifiers::NONE, Key::Space);
    // (beat 12 at 120 bpm)
    let there = |said: Option<(String, Option<f64>)>| {
        let (text, from) = said.expect("nothing was said");
        assert!((from.unwrap() - (6.0 - BEFORE_BAR_S)).abs() < 1e-6, "{from:?}");
        text
    };
    assert_eq!(there(player.line().said()), SONG);
    assert!(player.says("Going to beat 12"));

    // a note let go before that is heard goes there too
    let row = player.view().row;
    player.drag(at, vec2(0.0, 2.0 * row));
    let text = SONG.replace("A4:1", "G4:1");
    assert_eq!(there(player.line().said()), text);
    player.line().say_became(Ok(()));
    player.page.booth.song_is_at(6.5);
    assert!(player.says("Plays from beat 12. Space stops it"));

    player.press(Modifiers::NONE, Key::Space);
    assert_eq!(player.line().wished().map(|(_, from)| from), Some(None));
    player.line().say_became(Ok(()));
    player.frame(vec![]);
    // stopped, a pull doesn't start it
    let at = player.note(18.0, 67.0).center();
    player.drag(at, vec2(0.0, -2.0 * row));
    assert_eq!(file.text(), SONG);
    assert_eq!(player.line().said(), None);
}
