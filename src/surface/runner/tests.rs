use super::super::tests::{three_notes, File, Player, SCREEN, SONG};
use super::super::Glow;
use super::*;
use crate::live::called;
use eframe::egui::{pos2, vec2, Event, Key, Modifiers, Shape};
use std::time::Instant;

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
    file.can_be_read();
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
    let torn = player.page.runner.house.edit(whole.number, &[splice(at, "section B 16..20", "section B 16..x")]).unwrap();
    player.until("the last of the two", |page| page.torn.is_some());
    assert_eq!((player.page.torn, player.page.hand.text.as_str()), (torn, SONG));
    assert!(player.find("can't be read with the rest. Enter takes it back.").is_some());
    assert_eq!(player.line().said(), None);
    player.press(Modifiers::NONE, Key::Enter);
    assert_eq!((player.page.torn, player.page.broken.clone(), file.text()), (None, None, SONG.to_string()));
}

/// The next song is there at once, while the window is still leaving the last one. What an
/// editor saves there just then stays, and the window closes only once all of it is done.
#[test]
fn a_song_is_left_beside_the_next_one() {
    let (file, next) = (File::new("left", SONG), File::new("left-for", SONG));
    let engine = crate::voice_manager::VoiceManager::new(24000.0, 2);
    let mut ui = crate::ui::SynthUI::over_a_song(Arc::new(parking_lot::Mutex::new(engine)));
    let page = file.page();
    change(&page.runner.house, "A4:1 R:1", "B4:1 R:1");
    let mine = SONG.replace("A4:1 R:1", "B4:1 R:1");
    let since = Instant::now();
    // (it is gone for an instant while the new one takes its place)
    while !std::fs::read_to_string(file.path()).is_ok_and(|text| text == mine) {
        assert!(since.elapsed().as_secs() < 10, "it never came into the file");
        std::thread::sleep(Duration::from_millis(5));
    }
    ui.set_surface(page);
    let next = next.page();
    let since = Instant::now();
    ui.turn_to_a_song(Some(next), None, None);
    assert!(since.elapsed() < Duration::from_millis(500), "it took {:?}", since.elapsed());
    file.write(&format!("{mine}# late\n"));
    ui.leave();
    assert_eq!(file.text(), format!("{mine}# late\n"));
    let mut beside = std::fs::read_dir(file.path().parent().unwrap()).unwrap().map(|file| file.unwrap().path());
    assert!(!beside.any(|file| file.extension().is_some_and(|e| e == "was")), "it wasn't done yet");
}

/// Somebody else has taken the note away that the hand holds: theirs was first.
#[test]
fn a_note_that_is_gone_when_the_hand_lets_go_waits() {
    let text = "bpm 100\nsection A 0..32\nautomate volume\n0.5\ntrack g guitar=steel\nE3:4\n";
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

/// Somebody else saves the song while a line is being sung: both are in it, and only the
/// line is taken back.
#[test]
fn a_save_while_somebody_sings_is_kept() {
    let file = File::new("sung-saved", SONG);
    let mut player = Player::playing(&file);
    let theirs = SONG.replace("SD:0.5", "SD:0.25 SD:0.25");
    file.write(&theirs);
    three_notes(&mut player, "keys");
    let both = theirs.replace("A4:1 R:1\n", "A4:1 R:1\n>6 C4:1 D4:1 E4:1\n");
    let since = Instant::now();
    while file.text() != both && since.elapsed() < Duration::from_secs(10) {
        player.frame(vec![]);
    }
    assert_eq!(file.text(), both);
    player.look();
    player.press(Modifiers::COMMAND, Key::Z);
    player.look();
    assert_eq!(file.text(), theirs);
}

/// What is done for a wish, by whom, and thrown back again.
mod wishes {
    use super::super::super::say::tests::{click, place, point, strike, wishes, with, SONG};
    use super::super::super::say::BACK;
    use super::*;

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
            assert_eq!(wishes(&player), (flags, answers), "{now}");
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
        assert!(wishes(&player).1 == 0 && player.find("less busy").is_some());
        // (and that was your own change)
        player.press(Modifiers::COMMAND, Key::Z);
        assert_eq!(file.text(), done);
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
        assert_eq!((file.text(), wishes(&player).1), (done.clone(), 1));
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

    /// Two wishes with the same words, done one after the other and heard at once: each is thrown
    /// back at its own place.
    #[test]
    fn of_two_wishes_with_the_same_words_each_is_thrown_back_at_its_place() {
        let wished = with("(C4", "#? 2 less").replace("(BD", "#? 2 less\n(BD");
        let beat = with("(C4", "#? 2 less").replace("(BD SD:0.5 CH:0.5)x12", "(BD:2)x12");
        let both = beat.replace("#? 2 less\n(C4:1 [E4 G4]:1 R:2)x4", "(C4:4)x4");
        let file = File::new("twins", &wished);
        let mut player = Player::new(&file);
        for text in [&beat, &both] {
            let before = player.page.runner.house.version();
            file.write(text);
            let since = Instant::now();
            while player.page.runner.house.version() == before {
                assert!(since.elapsed() < Duration::from_secs(10), "it never came");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        player.look();
        assert_eq!(wishes(&player).1, 2);
        point(&mut player, Some("keys"), 5.0);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), beat);
        point(&mut player, Some("beat"), 5.0);
        player.press(Modifiers::NONE, Key::Backspace);
        assert_eq!(file.text(), wished);
    }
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
    while player.page.runner.house.news(0).text != newer {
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

/// A note that somebody else changes while it is in the hand has no place in the text any
/// more, and is drawn all the same.
#[test]
fn a_note_changed_under_the_hand_is_still_drawn() {
    let file = File::new("under", SONG);
    let mut player = Player::new(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.take(at, down);
    file.write(&SONG.replace("A4:1", "B4:1"));
    player.look();
    let drag = player.page.held().unwrap();
    assert!(drag.here.is_none() && drag.body.is_some());
    assert!(player.page.in_hand(&player.view()).is_some());
}

/// A real `patina join`, and what it says.
struct Program {
    child: std::process::Child,
    out: std::path::PathBuf,
}

impl Program {
    fn start(song: &Path, name: &str) -> Program {
        use std::process::{Command, Stdio};
        let out = song.with_file_name(format!("{name}.out"));
        let to = std::fs::File::create(&out).unwrap();
        let mut command = Command::new(std::env::var("PATINA").expect("PATINA has to say where the program is"));
        command.arg("join").arg(song).args(["--as", name]).env("PATINA_CACHE", song.with_file_name("cache"));
        command.stdin(Stdio::piped()).stdout(to.try_clone().unwrap()).stderr(to);
        Program { child: command.spawn().unwrap(), out }
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.out).unwrap_or_default()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Until each of these files says what the window says, for a while.
fn all_say_the_same(player: &mut Player, files: &[std::path::PathBuf], when: &str) -> Result<String, String> {
    let (start, mut same, mut was) = (Instant::now(), Instant::now(), String::new());
    while same.elapsed() < Duration::from_millis(600) {
        player.frame(vec![]);
        let text = player.page.hand.text.clone();
        let says = |file: &std::path::PathBuf| std::fs::read_to_string(file).is_ok_and(|its| its == text);
        if text != was || !player.page.runner.rests(&text, false) || !files.iter().all(says) {
            same = Instant::now();
        }
        was = text;
        if start.elapsed() > Duration::from_secs(20) {
            let files: Vec<_> = files.iter().map(|file| (file.file_name(), std::fs::read_to_string(file))).collect();
            return Err(format!("{when}: they never say the same. The window: {was:?}, the files: {files:#?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(was)
}

/// Lark's note is over the one that an old copy still has, and the key that brings the old one
/// back comes in the same moment as somebody's next save. What came of it.
fn the_key_in_a_round(n: u32) -> Result<(&'static str, &'static str, i64), String> {
    let mut rng = crate::rng::Rng::new(crate::rng::seed(n));
    let mut below = |n: usize| (rng.next_u32() >> 8) as usize % n;
    let file = File::new("under-fire", SONG);
    let mut player = Player::new(&file);
    let names = ["lark", "wren"];
    let programs = names.map(|name| Program::start(&file.path(), name));
    let own = names.map(|name| file.path().with_file_name(format!("a.{name}.song")));
    let files = [file.path(), own[0].clone(), own[1].clone()];
    all_say_the_same(&mut player, &files, "at the beginning")?;
    std::fs::write(&own[0], SONG.replace("A4:1", "B4:1")).unwrap();
    all_say_the_same(&mut player, &files, "after Lark's note")?;
    file.write(&SONG.replace("(C4:1", "(D4:1"));
    let start = Instant::now();
    let words = loop {
        match player.sign(LARKS_STAYS) {
            Some(words) => break words.center(),
            None if start.elapsed() > Duration::from_secs(20) => return Err("nobody says that Lark's note stays".into()),
            None => std::thread::sleep(Duration::from_millis(2)),
        }
    };
    let both = SONG.replace("(C4:1", "(D4:1").replace("A4:1", "B4:1");
    let edits = player.page.others.stays_at(words).ok_or("the words aren't where they are")?;

    // (each time another who, another way to save, and another moment)
    let (place, old, new) = [
        ("the same note", "B4:1", "C5:1"),
        ("the same note", "B4:1", "C5:1"),
        ("another note of that bar", "R:2 B4:1", "G4:2 B4:1"),
        ("another line", "(BD SD:0.5", "(BD BD:0.5"),
    ][n as usize % 4];
    let mark = new.split(" B4").next().unwrap();
    let (who, in_place, by_hand) = (below(2), below(2) == 0, below(2) == 0);
    let (saves, presses) = (below(200) as u64, 60 + below(120) as u64);
    // How long whoever saves has had that text open: what comes in meanwhile isn't in it
    let writes = if below(2) == 0 { 0 } else { below(60) as u64 };
    let its = own[who].clone();
    let said_before = programs[0].said().len();
    let start = Instant::now();
    let saver = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(saves));
        // (a disk that can't let two files change places has none there for an instant)
        let since = Instant::now();
        let text = loop {
            match std::fs::read_to_string(&its) {
                Ok(text) => break text,
                Err(e) if since.elapsed() > Duration::from_secs(1) => panic!("{its:?}: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        std::thread::sleep(Duration::from_millis(writes));
        // (where the key was so early that the old one is in there again, over that)
        let (was, is) = (old.replace("B4", "A4"), new.replace("B4", "A4"));
        let saved = if text.contains(old) { text.replace(old, new) } else { text.replace(&was, &is) };
        assert!(saved != text, "neither {old} nor {was} is in {text}");
        if in_place {
            std::fs::write(&its, &saved).unwrap();
        } else {
            let beside = its.with_extension("new");
            std::fs::write(&beside, &saved).unwrap();
            std::fs::rename(&beside, &its).unwrap();
        }
        saved
    });
    player.frame(vec![Event::PointerMoved(words)]);
    while start.elapsed() < Duration::from_millis(presses) {
        player.frame(vec![]);
        std::thread::sleep(Duration::from_millis(1));
    }
    if by_hand {
        player.tap(Modifiers::NONE, Key::Backspace);
    } else {
        player.page.errand(Errand::PutBack(edits), None);
    }
    let saved = saver.join().map_err(|_| "the save itself failed".to_string())?;
    let text = all_say_the_same(&mut player, &files, "after the key")?;

    // Is it beside the song, and has whoever wrote it been told?
    let lies_beside = |player: &Player| {
        let said = programs[who].said();
        // (it holds only what is new, down to the name of a note)
        let wants = |aside: &Aside| {
            let news = aside.puts.iter().any(|splice| !splice.new.is_empty() && mark.contains(&splice.new));
            aside.who.starts_with(names[who]) && news
        };
        let folder = std::fs::read_dir(file.path().parent().unwrap()).unwrap().map(|file| file.unwrap().path());
        let left = |path: &std::path::PathBuf| [".before", ".tmp", ".was"].iter().any(|what| path.to_string_lossy().contains(what));
        let has = |path: std::path::PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            std::fs::read_to_string(&path).is_ok_and(|text| text.contains(mark)) && said.contains(&name)
        };
        let told = said.rfind("set aside").is_some_and(|at| said[at..].contains(mark));
        (player.page.aside.iter().any(wants) && told) || folder.filter(left).any(has)
    };
    let story = |player: &Player, what: &str, text: &str| {
        let how = format!("{} saves {new} at {saves} ms after {writes} ms of writing, the key at {presses} ms, by hand: {by_hand}", names[who]);
        let said = programs.each_ref().map(Program::said);
        Err(format!("{what} ({place}; {how}): {text:?}\naside: {:#?}\nthey said: {said:#?}", player.page.aside))
    };
    let back = both.replace("B4:1", "A4:1");
    let with = |text: &str| text.replace(&old.replace("B4", "A4"), &new.replace("B4", "A4")).replace(old, new);
    let came = match &text {
        text if *text == with(&both) && place == "the same note" => "the newer save stands",
        text if *text == with(&both) && by_hand => "the words were gone from under the key, and all stands",
        text if place != "the same note" && *text == with(&back) => "the old one is back, and the save is in the song",
        text if *text == back && lies_beside(&player) => "the old one is back, and the save lies beside the song",
        // (whose text is older than the old copy's save may not have read Lark's note either)
        text if *text == both && by_hand && !saved.contains("(D4:1") && lies_beside(&player) => "the words were gone from under the key, and the save lies beside the song",
        text => return story(&player, "that is none of what it may be", text),
    };
    let is_back = text.contains("A4:1");
    if is_back && !programs[0].said()[said_before..].contains("A4:1") {
        return story(&player, "Lark has not been told that the note is gone", &text);
    }

    // One step back takes that back, for everybody. If the key did nothing, nor does this
    player.tap(Modifiers::COMMAND, Key::Z);
    let after = all_say_the_same(&mut player, &files, "after the step back")?;
    let is = if is_back { text.replace("A4:1", "B4:1") } else { text.clone() };
    if after != is {
        return story(&player, "one step back gave something else", &after);
    }
    if !after.contains(mark) && !lies_beside(&player) {
        return story(&player, "after the step back the save is nowhere", &after);
    }
    Ok((place, came, presses as i64 - (saves + writes) as i64))
}

/// Two real programs are in the song with the window. Whatever comes first, the key or the
/// next save, nothing that anybody saved is gone without a word, and one step back takes back
/// for everybody what the key did.
/// `cargo build --bin patina`, and then
/// `PATINA=target/debug/patina cargo test --lib -- --ignored --nocapture the_key_while_others_save`
#[test]
#[ignore = "starts real programs, and takes minutes"]
fn the_key_while_others_save() {
    use std::collections::BTreeMap;
    let number = |name: &str, or: u32| std::env::var(name).map_or(or, |n| n.parse().unwrap());
    let (rounds, seed) = (number("LIVE_ROUNDS", 240), number("LIVE_SEED", 1));
    let next = std::sync::atomic::AtomicU32::new(0);
    let came: Mutex<BTreeMap<(&str, &str), Vec<i64>>> = Mutex::default();
    let wrong: Mutex<Vec<String>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= rounds {
                    return;
                }
                match std::panic::catch_unwind(|| the_key_in_a_round(seed * 10_000 + n)) {
                    Ok(Ok((place, what, ms))) => came.lock().entry((place, what)).or_default().push(ms),
                    Ok(Err(why)) => wrong.lock().push(format!("round {n}: {why}")),
                    Err(_) => wrong.lock().push(format!("round {n} broke off, see above")),
                }
            });
        }
    });
    println!("{rounds} rounds, and the key came so many ms after the save (from, middle, to):");
    for ((place, what), mut ms) in came.into_inner() {
        ms.sort_unstable();
        println!("  {:>4}  {place}: {what} ({}, {}, {})", ms.len(), ms[0], ms[ms.len() / 2], ms[ms.len() - 1]);
    }
    // How often each thing went wrong, and the first two stories of each
    let wrong = wrong.into_inner();
    let mut kinds: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for why in &wrong {
        let what = why.split_once(": ").map_or("broke off", |(_, what)| what);
        kinds.entry(what.split(['(', ':']).next().unwrap()).or_default().push(why);
    }
    for (what, all) in &kinds {
        println!("WRONG {} times: {what}", all.len());
        all.iter().take(2).for_each(|why| println!("  {why}\n"));
    }
    assert!(wrong.is_empty(), "{} of {rounds} rounds went wrong", wrong.len());
}
