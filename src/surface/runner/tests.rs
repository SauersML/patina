use super::super::tests::{three_notes, File, Player, SONG};
use super::*;
use eframe::egui::{vec2, Key, Modifiers};

/// So late that the surface looks at its file again, and shows what is there.
fn later(player: &mut Player) {
    std::thread::sleep(LOOK_EVERY + Duration::from_millis(20));
    player.frame(vec![]);
    player.frame(vec![]);
}

/// An edit that can't be taken back right now can be later.
#[test]
fn an_edit_is_kept_until_it_is_taken_back() {
    let file = File::new("kept", SONG);
    let mut player = Player::new(&file);
    let at = player.note(18.0, 69.0).center();
    let down = player.up(-2.0);
    player.drag(at, down);
    let text = SONG.replace("A4:1", "G4:1");
    assert_eq!(file.text(), text);
    let may = std::fs::metadata(file.path()).unwrap().permissions();
    let mut locked = may.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(file.path(), locked).unwrap();
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), text);
    assert!(player.page.said.is_some(), "it doesn't say that nothing was written");
    std::fs::set_permissions(file.path(), may).unwrap();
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
    let mut player = Player::new(&file);
    let then = std::fs::metadata(file.path()).unwrap().modified().unwrap();
    let write = |text: &str, at: SystemTime| {
        file.write(text);
        std::fs::File::options().write(true).open(file.path()).unwrap().set_modified(at).unwrap();
    };
    let theirs = SONG.replace("A4:1", "B4:1");
    write(&theirs, then);
    assert_eq!(stamp(file.path().to_str().unwrap()), player.page.runner.seen);
    later(&mut player);
    assert_eq!(player.page.hand.text, theirs);

    // later nothing is read any more until the file has another time
    player.page.runner.new_since -= TICK;
    later(&mut player);
    assert!(player.page.runner.sure);
    write(SONG, then + 2 * TICK);
    later(&mut player);
    assert!(player.page.hand.text == SONG && !player.page.runner.sure);
}

/// Somebody else has written in the file while the hand was on a note: both are
/// in the file, theirs glows, and the pull can still be taken back.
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
    later(&mut player);
    assert_eq!(player.page.hand.text, more);
    assert_eq!(player.line().said(), Some((more.clone(), None)));
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), more.replace("G4:1 R:1", "A4:1 R:1"));

    // a text that can't be read is neither shown nor written over
    file.write("track keys\nH4");
    player.torn = true;
    later(&mut player);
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
    let mut player = Player::new(&file);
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
    later(&mut player);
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
    later(&mut player);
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
        let mut player = Player::new(&file);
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
            player.page.runner.looked = Instant::now();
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
    let mut player = Player::new(&file);
    let (at, down) = (player.note(18.0, 69.0).center(), player.up(-2.0));
    player.drag(at, down);
    let mine = file.text();
    file.write("");
    later(&mut player);
    assert_eq!(player.page.hand.text, mine);
    file.write(&mine.replace("bpm 120", "bpm 100"));
    later(&mut player);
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

/// Somebody else has taken the note away that the hand holds. It is said, and nothing is
/// written.
#[test]
fn a_note_that_is_gone_when_the_hand_lets_go_stays_gone() {
    let text = "bpm 100\nsection A 0..32\nautomate volume\n0.5\ntrack g guitar=steel\nE3:4\n";
    let file = File::new("last-of-two", text);
    let mut player = Player::new(&file);
    let at = player.note(0.0, 52.0).center();
    let up = vec2(0.0, -2.0 * player.view().semi_of(&player.page.score.bands[0]));
    player.take(at, up);
    let theirs = text.replace("E3:4", "R:4");
    file.write(&theirs);
    player.button(at + up, false);
    assert!(player.page.score.bands.is_empty());
    let says = "Somebody else has just changed this note";
    assert!(player.find(says).is_some());
    assert_eq!(file.text(), theirs);
}

/// A wish comes into the text that stands in the file by now, above the same line.
#[test]
fn a_line_finds_its_place_in_what_somebody_else_has_saved() {
    let file = File::new("line", SONG);
    let mut player = Player::new(&file);
    let theirs = format!("# theirs\n{}", SONG.replace("bpm 120", "bpm 100"));
    file.write(&theirs);
    let at = SONG.find("track beat").unwrap();
    player.page.change(vec![Splice { at, old: String::new(), new: "#? less\n".into() }]);
    assert_eq!(file.text(), theirs.replace("track beat", "#? less\ntrack beat"));
    later(&mut player);
    assert_eq!(player.page.hand.text, file.text());
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);

    // (what stood there is something else now, and then nothing is written)
    let now = theirs.replace("beat kit", "drums kit");
    file.write(&now);
    let at = theirs.find("beat kit").unwrap();
    player.page.change(vec![Splice { at, old: "beat".into(), new: "bass".into() }]);
    later(&mut player);
    assert_eq!(file.text(), now);
    assert!(player.find("Somebody else has just changed that place").is_some());
}

/// Somebody else saves the song while a line is being sung: both are in it, and only the
/// line is taken back.
#[test]
fn a_save_while_somebody_sings_is_kept() {
    let file = File::new("sung-saved", SONG);
    let mut player = Player::playing(&file);
    let theirs = SONG.replace("SD:0.5", "SD:0.25 SD:0.25");
    // (the window doesn't look at its file before the line is there)
    player.page.runner.looked = Instant::now() + Duration::from_secs(60);
    file.write(&theirs);
    three_notes(&mut player, "keys");
    assert_eq!(file.text(), theirs.replace("A4:1 R:1\n", "A4:1 R:1\n>6 C4:1 D4:1 E4:1\n"));
    player.press(Modifiers::COMMAND, Key::Z);
    assert_eq!(file.text(), theirs);
}
