use super::*;
use std::sync::Arc;

fn read(song: &str) -> Result<Hand, String> {
    Hand::read(song, None)
}

/// `song` after `edit` on the `nth` step written as `token`. Taken back,
/// it is the same text again.
fn edited(song: &str, token: &str, nth: usize, edit: Edit) -> Result<String, String> {
    let hand = read(song).unwrap_or_else(|e| panic!("{song:?}: {e}"));
    let mut found = (0..hand.steps.len()).filter(|&i| hand.written(i) == token);
    let i = found.nth(nth).unwrap_or_else(|| panic!("no {token} in {song:?}"));
    let moved = hand.edit(i, edit).map_err(|e| e.to_string())?;
    let left = if moved.edit == (Edit::Out { note: None }) { 0 } else { hand.copies(i).len() };
    assert_eq!(moved.steps.len(), left, "{song:?}");
    assert_eq!(put(&moved.hand.text, &back(&moved.splices)).as_deref(), Some(song));
    Ok(moved.hand.text)
}

#[test]
fn a_note_moves_and_what_follows_it_stays() {
    use Edit::*;
    for (line, token, edit, then) in [
        ("C4:1 R:1 D4:1", "C4:1", Longer(0.5), "C4:1.5 R:0.5 D4:1"),
        ("C4:1 R:1 D4:1", "C4:1", Longer(9.0), "C4:2 D4:1"),
        ("C4:1 R:1 D4:1", "C4:1", Longer(-0.5), "C4:0.5 R:1.5 D4:1"),
        ("C4:1 D4:1", "C4:1", Longer(-0.25), "C4:0.75 R:0.25 D4:1"),
        ("C4 R D4", "C4", Longer(0.5), "C4:1.5 R:0.5 D4"),
        ("C4:1 R:1 D4:1", "C4:1", Later(0.5), "R:0.5 C4:1 R:0.5 D4:1"),
        ("C4:1 R:1 D4:1", "D4:1", Later(-9.0), "C4:1 D4:1"),
        ("C4:1 R:1 D4:1", "D4:1", Later(0.5), "C4:1 R:1.5 D4:1"),
        ("R:1 C4:1 D4:1", "C4:1", Later(-1.0), "C4:1 R:1 D4:1"),
        // the place in the song moves, and nothing has to make room
        (">16 E4:2 >20 C4:1", "E4:2", Later(1.0), ">17 E4:2 >20 C4:1"),
        (">16 E4:2 >20 C4:1", "E4:2", Longer(9.0), ">16 E4:4 >20 C4:1"),
        (">m3 E4:2 >m5-1 C4:1", "C4:1", Later(-0.5), ">m3 E4:2 >m5-1.5 C4:1"),
        (">m3 E4:2 >m5-1 C4:1", "E4:2", Later(0.5), ">m3+0.5 E4:2 >m5-1 C4:1"),
        // all copies at once
        ("(C4:1 R:1)x8", "C4:1", Pitch { note: 0, by: 2 }, "(D4:1 R:1)x8"),
        ("(C4:1 R:1)x8", "C4:1", Later(0.5), "(R:0.5 C4:1 R:0.5)x8"),
        ("((C4:1 R:1)x2 D4:1)x2", "D4:1", Pitch { note: 0, by: 12 }, "((C4:1 R:1)x2 D5:1)x2"),
        // spelled as it was, or as its neighbours are
        ("C4 Bb3", "C4", Pitch { note: 0, by: 1 }, "Db4 Bb3"),
        ("C4 A3", "C4", Pitch { note: 0, by: 1 }, "C#4 A3"),
        ("Db4 F#4", "Db4", Pitch { note: 0, by: 2 }, "Eb4 F#4"),
        ("Db4 F#4", "Db4", Pitch { note: 0, by: -1 }, "C4 F#4"),
        ("C4:0.50 R:0.50 D4", "C4:0.50", Longer(0.25), "C4:0.75 R:0.25 D4"),
        ("60 c4", "60", Pitch { note: 0, by: -1 }, "59 c4"),
        ("60 c4", "c4", Pitch { note: 0, by: 2 }, "60 d4"),
        ("A4+13.7c:2", "A4+13.7c:2", Pitch { note: 0, by: 3 }, "C5+13.7c:2"),
        ("[C4 E4 G4]:2@0.5", "[C4 E4 G4]:2@0.5", Pitch { note: 1, by: -1 }, "[C4 D#4 G4]:2@0.5"),
        ("[C4>D4 E4]:2", "[C4>D4 E4]:2", Pitch { note: 0, by: -1 }, "[B3>D4 E4]:2"),
        ("[C4 E4 G4]:2@0.5", "[C4 E4 G4]:2@0.5", Velocity(0.7), "[C4 E4 G4]:2@0.7"),
        ("C4:2>G3 D4", "C4:2>G3", Velocity(0.25), "C4:2>G3@0.25 D4"),
        ("C4~0.02 R", "C4~0.02", Longer(0.5), "C4:1.5~0.02 R:0.5"),
        ("C4~0.02 R", "C4~0.02", Velocity(0.5), "C4@0.5~0.02 R"),
    ] {
        // what stands around it stays, comments and odd spaces too
        let song = |line: &str| format!("\u{feff}# C4:1\r\ntrack a  # C4\r\n   {line}   # C4:1 R:1\r\n\r\n# the end\r\n");
        let got = edited(&song(line), token, 0, edit);
        assert_eq!(got, Ok(song(then)), "{line}: {token} {edit:?}");
    }
}

fn new(after: f64, beats: f64, key: i32) -> Edit {
    Edit::Note { after, beats, key, level: None }
}

#[test]
fn a_new_note_takes_its_time_from_the_rest() {
    for (line, token, edit, then) in [
        ("C4:1 R:4 D4:1", "R:4", new(1.0, 0.5, 64), "C4:1 R:1 E4:0.5 R:2.5 D4:1"),
        ("C4:1 R:4 D4:1", "R:4", new(0.0, 0.5, 64), "C4:1 E4:0.5 R:3.5 D4:1"),
        ("C4:1 R:4 D4:1", "R:4", new(3.0, 9.0, 64), "C4:1 R:3 E4:1 D4:1"),
        ("C4:1 R:4 D4:1", "R:4", new(0.0, 4.0, 64), "C4:1 E4:4 D4:1"),
        ("(C4:1 R:3)x8", "R:3", new(1.0, 1.0, 64), "(C4:1 R:1 E4:1 R:1)x8"),
        // called and spelled as the notes around it are
        ("C4 . D4", ".", new(0.5, 0.5, 63), "C4 .:0.5 D#4:0.5 D4"),
        ("Bb3:1 R:4", "R:4", new(1.0, 1.0, 63), "Bb3:1 R:1 Eb4:1 R:2"),
        ("60:1 R:4", "R:4", new(1.0, 1.0, 64), "60:1 R:1 64:1 R:2"),
        ("[c4 g4]:1 R:4", "R:4", new(1.0, 1.0, 64), "[c4 g4]:1 R:1 e4:1 R:2"),
        // on the way to a place in the song
        ("C4:1 >8 D4:1", ">8", new(1.0, 0.5, 64), "C4:1 >2 E4:0.5 >8 D4:1"),
        ("C4:1 >8 D4:1", ">8", new(0.0, 9.0, 64), "C4:1 E4:7 >8 D4:1"),
        ("C4:1 >m3 D4:1", ">m3", new(4.0, 1.0, 64), "C4:1 >m3-3 E4:1 >m3 D4:1"),
        // behind the last one
        ("C4:1 D4:1", "D4:1", new(3.0, 1.0, 64), "C4:1 D4:1 R:2 E4:1"),
        ("C4:1 D4:1", "D4:1", new(1.0, 1.0, 64), "C4:1 D4:1 E4:1"),
        ("C4:1 R:1", "R:1", new(2.0, 1.0, 64), "C4:1 R:1 R:1 E4:1"),
    ] {
        let song = |line: &str| format!("track a  # C4\n   {line}   # C4:1 R:1\n\n# the end\ntrack z\nC2\n");
        assert_eq!(edited(&song(line), token, 0, edit), Ok(song(then)), "{line}: {token} {edit:?}");
    }
    // the last note is in a repeat, or in a phrase that is played twice
    let hand = read("track a\n(C4:1 D4:1)x2  # twice\ntrack z\nC2\n").unwrap();
    let moved = hand.edit(3, new(2.0, 1.0, 64)).unwrap();
    assert_eq!(moved.hand.text, "track a\n(C4:1 D4:1)x2 R:1 E4:1  # twice\ntrack z\nC2\n");
    assert_eq!(moved.steps, [5]);
    let hand = read("phrase p\nC4:1\ntrack a\np p").unwrap();
    assert_eq!(hand.edit(1, new(1.0, 1.0, 64)).err().map(|e| e.why), Some(Why::Phrase));
    let level = Edit::Note { after: 1.0, beats: 0.5, key: 64, level: Some(0.3) };
    for (played, nth, edit, then) in [
        ("p p+5", 1, new(1.0, 0.5, 69), "C4:1 R:1 E4:0.5 R:1.5"),
        ("p p+5", 0, new(1.0, 0.5, 64), "C4:1 R:1 E4:0.5 R:1.5"),
        ("p p*2", 1, new(2.0, 1.0, 64), "C4:1 R:1 E4:0.5 R:1.5"),
        ("p@0.5", 0, level, "C4:1 R:1 E4:0.5@0.6 R:1.5"),
    ] {
        let song = |phrase: &str| format!("phrase p\n{phrase}\ntrack a\n{played}\n");
        assert_eq!(edited(&song("C4:1 R:3"), "R:3", nth, edit), Ok(song(then)), "{played} {edit:?}");
    }
    // for players: a drum's own name, and nothing that would lift the bow
    for (track, line, token, edit, then) in [
        ("kit=909", "BD:1 R:3", "R:3", new(1.0, 1.0, 38), "BD:1 R:1 SD:1 R:1"),
        ("guitar", "E4:1 R:3", "R:3", new(1.0, 1.0, 52), "E4:1 R:1 E3:1 R:1"),
        ("violin", "G4:2 >8 A4:2", ">8", new(2.0, 1.0, 71), "G4:2 >4 B4:1 >8 A4:2"),
        ("violin players=8", "G4:2", "G4:2", new(4.0, 1.0, 71), "G4:2 >4 B4:1"),
    ] {
        let song = |line: &str| format!("track g {track}\n{line}\n");
        assert_eq!(edited(&song(line), token, 0, edit), Ok(song(then)), "{track}: {line} {edit:?}");
    }
}

#[test]
fn a_new_note_finds_its_room() {
    let hand = read("track a\nC4:1 R:4 D4:1 >8 E4:1\ntrack b\nR:16\n").unwrap();
    let room = |beat: f64| hand.room_at(1, beat).map(|k| hand.written(k));
    assert_eq!(room(0.5), None);
    assert_eq!(room(1.0), Some("R:4"));
    assert_eq!(room(4.9), Some("R:4"));
    assert_eq!(room(5.0), None);
    assert_eq!(room(7.0), Some(">8"));
    assert_eq!(room(8.5), None);
    assert_eq!(room(9.0), Some("E4:1"));
    assert_eq!(room(20.0), Some("E4:1"));
}

#[test]
fn a_note_taken_out_gives_its_time_back() {
    let all = Edit::Out { note: None };
    let one = |note: usize| Edit::Out { note: Some(note) };
    for (line, token, edit, then) in [
        ("C4:1 R:1 E4:0.5 R:2.5 D4:1", "E4:0.5", all, "C4:1 R:4 D4:1"),
        ("C4:1 E4:0.5 R:2.5 D4:1", "E4:0.5", all, "C4:1 R:3 D4:1"),
        ("C4:1 R:1 E4:0.5 D4:1", "E4:0.5", all, "C4:1 R:1.5 D4:1"),
        ("C4 R E4:0.5 D4", "E4:0.5", all, "C4 R:1.5 D4"),
        ("C4:1 E4:0.50@0.3 D4:1", "E4:0.50@0.3", all, "C4:1 R:0.50 D4:1"),
        ("C4@0.4 D4", "C4@0.4", all, "R D4"),
        ("C4:1 R:2 E4:1", "E4:1", all, "C4:1 R:3"),
        ("(C4:1 R:3)x8", "C4:1", all, "(R:4)x8"),
        ("C4:1 >2 E4:0.5 >8 D4:1", "E4:0.5", all, "C4:1 >2 >8 D4:1"),
        ("C4:1 R:1 E4:0.5 >8 D4:1", "E4:0.5", all, "C4:1 >8 D4:1"),
        // a rest behind a bracket or a bar line stays as it is
        ("(R:1 E4:1)x1 R:2", "E4:1", all, "(R:2)x1 R:2"),
        ("C4:4 | R:4 |", "C4:4", all, "R:4 | R:4 |"),
        // one note of a chord
        ("[C4 E4 G4]:2@0.5", "[C4 E4 G4]:2@0.5", one(0), "[E4 G4]:2@0.5"),
        ("[C4 E4 G4]:2@0.5", "[C4 E4 G4]:2@0.5", one(1), "[C4 G4]:2@0.5"),
        ("[C4 E4 G4]:2@0.5", "[C4 E4 G4]:2@0.5", one(2), "[C4 E4]:2@0.5"),
        ("[C4 E4]:2 D4", "[C4 E4]:2", one(1), "[C4]:2 D4"),
        ("[C4 E4]:2 D4", "[C4 E4]:2", all, "R:2 D4"),
        ("C4:1 D4:1", "C4:1", one(0), "R:1 D4:1"),
        // pulled shut
        ("C4:1 E4:0.5 R:2.5 D4:1", "E4:0.5", Edit::Longer(-0.5), "C4:1 R:3 D4:1"),
        ("C4:1 E4:0.5 R:2.5 D4:1", "E4:0.5", Edit::Longer(-9.0), "C4:1 R:3 D4:1"),
    ] {
        let song = |line: &str| format!("track a  # C4\n   {line}   # C4:1 R:1\n\n# the end\ntrack z\nC2\n");
        assert_eq!(edited(&song(line), token, 0, edit), Ok(song(then)), "{line}: {token} {edit:?}");
    }
    // a rest on another line stays there
    let song = |first: &str| format!("track a\nC4:1 {first}  # one\n  R:2 D4:1\n");
    assert_eq!(edited(&song("E4:2"), "E4:2", 0, all), Ok(song("R:2")));
    // a point's way goes to the next point, which arrives when it did
    let lane = |points: &str| format!("track a\nC4:16\nautomate a.cutoff\n{points}\n");
    for (line, token, then) in [
        ("400 900:4@exp 500:2", "900:4@exp", "400 500:6"),
        ("400 R:2 700:1 500:3", "700:1", "400 R:2 500:4"),
        ("400 R:2 700:1 R:4", "700:1", "400 R:7"),
        ("400 R:2 700 R:4", "700", "400 R:6"),
        ("400 >8 700 >12 500", "700", "400 >8 >12 500"),
        ("400 900:4", "900:4", "400 R:4"),
    ] {
        assert_eq!(edited(&lane(line), token, 0, all), Ok(lane(then)), "{line}: {token}");
    }
}

#[test]
fn a_track_gets_louder_on_its_own_line() {
    let level = |track: &str, to: f32| {
        let song = |track: &str| format!("bpm 100\n{track}\nC4:1 D4:1\ntrack b\nE4\n");
        let hand = read(&song(track)).unwrap_or_else(|e| panic!("{track}: {e}"));
        let moved = hand.edit(0, Edit::Level(to)).map_err(|e| e.to_string())?;
        assert_eq!(put(&moved.hand.text, &back(&moved.splices)), Some(song(track)));
        let line = moved.hand.text.lines().nth(1).unwrap().to_string();
        assert_eq!(moved.hand.text, song(&line));
        assert!((moved.hand.level(2).unwrap() - to.min(4.0)).abs() < 1e-5, "{line}");
        Ok::<_, String>((line, moved.also))
    };
    for (track, to, then) in [
        ("track p violin gain=0.60 pan=0.2  # gain=1", 0.75, "track p violin gain=0.75 pan=0.2  # gain=1"),
        ("track p violin  # soft", 0.5, "track p violin gain=0.5  # soft"),
        ("track p violin", 9.0, "track p violin gain=4"),
        ("track p guitar gain=0", 1.25, "track p guitar gain=1.25"),
    ] {
        assert_eq!(level(track, to), Ok((then.to_string(), vec![])), "{track} {to}");
    }
    // two tracks, one drum board, one strip: the last one that says it counts
    let two = |a: &str, b: &str| format!("track p kit=909{a}\nBD\ntrack q kit=p{b}\nSD\n");
    for (a, b, i, then_a, then_b) in [(" gain=0.6", "", 0, " gain=0.3", ""), (" gain=0.6", "", 1, " gain=0.6", " gain=0.3")] {
        let moved = read(&two(a, b)).unwrap().edit(i, Edit::Level(0.3)).unwrap();
        assert_eq!((moved.hand.text, moved.also), (two(then_a, then_b), vec![Also::SharedLevel]));
    }
    let moves = "line 1: a lane, a macro or another track on the same strip sets this track's gain";
    let e = read(&two("", " gain=0.6")).unwrap().edit(0, Edit::Level(0.3)).err().map(|e| e.to_string());
    assert_eq!(e.as_deref(), Some(moves));
    for lane in ["0.5", "0.5 1:2"] {
        let hand = read(&format!("track p violin\nC4:4\nautomate p.gain\n{lane}\n")).unwrap();
        let e = hand.edit(0, Edit::Level(0.3)).err().expect(lane).to_string();
        assert_eq!(e, moves, "{lane}");
        assert_eq!(hand.edit(1, Edit::Level(0.3)).err().map(|e| e.why), Some(Why::Nothing));
    }
}

#[test]
fn a_phrase_changes_where_it_is_written() {
    use Edit::*;
    for (phrase, played, nth, edit, then) in [
        ("C4:1 R:1", "p p+5*2", 1, Longer(1.0), "C4:1.5 R:0.5"),
        ("C4:1 R:1", "p p+5*2", 0, Longer(0.5), "C4:1.5 R:0.5"),
        ("C4:1 R:1", "p+5 p", 0, Pitch { note: 0, by: 1 }, "C#4:1 R:1"),
        ("C4:1 R:1", "p@0.5", 0, Velocity(0.3), "C4:1@0.6 R:1"),
    ] {
        let song = |phrase: &str| format!("phrase p\n{phrase}\ntrack a\n{played}\n");
        assert_eq!(edited(&song(phrase), "C4:1", nth, edit), Ok(song(then)), "{phrase}: {played} {edit:?}");
    }
}

#[test]
fn a_point_moves_between_its_neighbours() {
    use Edit::*;
    let lane = |points: &str| format!("track a\nC4:16\nautomate a.cutoff\n{points}\n");
    for (line, token, edit, then) in [
        ("400 900:4@exp R:2 500:2", "900:4@exp", Later(1.0), "400 900:5@exp R:1 500:2"),
        ("400 900:4@exp R:2 500:2", "900:4@exp", Later(-1.0), "400 900:3@exp R:3 500:2"),
        ("400 900:4@exp R:2 500:2", "900:4@exp", Value(812.5), "400 812.5:4@exp R:2 500:2"),
        ("400 900:4 500:2", "900:4", Later(1.5), "400 900:5.5 500:0.5"),
        ("400 900:4 500:2", "400", Later(1.0), "R:1 400 900:3 500:2"),
        ("400 900:4 500:2", "500:2", Later(5.0), "400 900:4 500:7"),
        ("400 >8 700 >12 500", "700", Later(-2.0), "400 >6 700 >12 500"),
        ("400 {500 + 100 * sine(b)}:4 600:2", "600:2", Value(700.0), "400 {500 + 100 * sine(b)}:4 700:2"),
    ] {
        assert_eq!(edited(&lane(line), token, 0, edit), Ok(lane(then)), "{line}: {token} {edit:?}");
    }
    for (line, token, edit, said) in [
        ("400 900:4 500:2", "900:4", Later(2.0), "line 4: its neighbour is right beside it"),
        ("400 900:4 500:2", "900:4", Later(-4.0), "line 4: its neighbour is right beside it"),
        ("400 900:4", "900:4", Longer(1.0), "line 4: there is nothing here"),
        ("400 {b * 9}:4", "{b * 9}:4", Value(1.0), "line 4: a formula writes this"),
        ("400 {b * 9}:4", "400", Later(1.0), "line 4: its neighbour is right beside it"),
        ("400 900:4", "900:4", Value(9e9), "line 4: then the song would say: line 4: "),
    ] {
        let e = edited(&lane(line), token, 0, edit).expect_err(line);
        assert!(e.starts_with(said), "{line}: {token} {edit:?}: {e}");
    }
}

#[test]
fn what_cannot_be_moved_says_why() {
    use Edit::*;
    let up = Pitch { note: 0, by: 1 };
    for (song, token, edit, said) in [
        ("track a\nC4:1 D4:1", "C4:1", Longer(0.5), "line 2: its neighbour is right beside it"),
        ("track a\nC4:1 D4:1", "C4:1", Later(-1.0), "line 2: it stands at the very start"),
        ("track a\n(C4:1 D4:1)x2 R:2", "D4:1", Longer(0.5), "line 2: taken by the next round; write this round out"),
        ("track a\n(R:1 C4:1)x2", "C4:1", Longer(0.5), "line 2: taken by the next round; write this round out"),
        ("track a\nR:1 (C4:1 R:1)x2", "C4:1", Later(-0.5), "line 2: taken by the round before; write this round out"),
        ("track a\nR:1 (C4:1)x4", "C4:1", Later(-0.5), "line 2: taken by the round before; write this round out"),
        ("phrase p\nC4:1\ntrack a\np D4 p R:1", "C4:1", Longer(0.5), "line 2: this phrase goes on differently"),
        ("phrase p\nR:1 D4:1\ntrack a\nC4:1 p E4:1 p", "C4:1", Longer(0.5), "line 4: the rest beside it is not only"),
        ("track a\nC4:4 | R:4 |", "C4:4", Longer(1.0), "line 2: a bar line stands between"),
        ("track a\n[C4 (E4)x1]:1", "[C4 (E4)x1]:1", up, "line 2: this chord has a repeat inside"),
        ("track a\n[C4 C#4]", "[C4 C#4]", up, "line 2: the chord has that note already"),
        ("track a\n440hz", "440hz", up, "line 2: this note is written in hertz"),
        ("track a\n127", "127", up, "line 2: that is off the keyboard"),
        ("track a\nC4", "C4", Velocity(1.5), "line 2: a velocity lies between"),
        ("track a\nC4 R", "R", Longer(1.0), "line 2: there is nothing here"),
        ("track a\nC4:1 D4:1", "C4:1", new(0.5, 0.5, 64), "line 2: there is no rest here"),
        ("track a\n(C4:1)x2", "C4:1", new(1.0, 1.0, 64), "line 2: there is no rest here"),
        ("track a\nC4:1 R:4", "R:4", new(-0.5, 1.0, 64), "line 2: there is no rest here"),
        ("track a\nC4:1 R:4", "R:4", new(1.0, 0.0, 64), "line 2: a note needs some length"),
        ("track a\nC4:1 R:4", "R:4", new(1.0, 1.0, 128), "line 2: that is off the keyboard"),
        ("track g guitar\nE4:1 R:4", "R:4", new(1.0, 1.0, 88), "line 2: that is off the keyboard"),
        ("track a\nC4 R", "R", Out { note: None }, "line 2: there is nothing here"),
        ("track a\nC4 R", "C4", Out { note: None }, "line 2: then the song would say: song contains no events"),
        ("track a\n[C4 E4]", "[C4 E4]", Out { note: Some(2) }, "line 2: there is nothing here"),
        ("track k kit=909\nBD=x...", "BD=x...", Out { note: None }, "line 2: this hit is one character"),
        ("track k kit=909\nBD SD", "BD", up, "line 2: a drum hit or a slice has no pitch"),
        ("track k kit=909\nBD=x...", "BD=x...", Later(1.0), "line 2: this hit is one character"),
        ("track g guitar\nAm:4=d.du", "Am:4=d.du", up, "line 2: a chord's name, a shape or a harmonic"),
        ("track g guitar\nAm:4 E4", "Am:4", Out { note: Some(0) }, "line 2: a chord's name, a shape or a harmonic"),
        ("track g guitar\nAm:4 E4", "Am:4", Out { note: Some(2) }, "line 2: a chord's name, a shape or a harmonic"),
        ("track g guitar\nA7:1", "A7:1", up, "line 2: a chord's name, a shape or a harmonic"),
        ("track g guitar\nx32010:1", "x32010:1", up, "line 2: a chord's name, a shape or a harmonic"),
        ("phrase p\nG9\ntrack a\np", "G9", up, "line 2: that is off the keyboard"),
        ("phrase p\nC9\ntrack a\np+7", "C9", up, "line 2: then the song would say: line 4: token 'C#9'"),
    ] {
        let e = edited(song, token, 0, edit).expect_err(song);
        assert!(e.starts_with(said), "{song:?}: {token} {edit:?}: {e}");
    }
}

/// A side effect that is part of the music is said, not refused.
#[test]
fn what_comes_along_is_said() {
    let said = |song: &str, token: &str, edit: Edit| {
        let hand = read(song).unwrap_or_else(|e| panic!("{song:?}: {e}"));
        let i = (0..hand.steps.len()).find(|&i| hand.written(i) == token).unwrap();
        let moved = hand.edit(i, edit).unwrap_or_else(|e| panic!("{song:?}: {e}"));
        (moved.hand.text, moved.also)
    };
    let up = |by| Edit::Pitch { note: 0, by };
    let strings = || vec![Also::Strings];
    for (track, token, by, then, says) in [
        ("guitar", "E4:1", 1, "F4:1", strings()),
        ("guitar", "3/5:1@0.7", 2, "3/7:1@0.7", strings()),
        ("guitar", "[E2 B2]:2", 3, "[G2 B2]:2", strings()),
        ("violin", "G4:2@0.5>0.8", 2, "A4:2@0.5>0.8", strings()),
        ("violin players=1", "G4:2", 2, "A4:2", strings()),
        // each note of a section finds its string by itself
        ("violin players=10", "G4:2L", 2, "A4:2L", vec![]),
    ] {
        let song = |token: &str| format!("track g {track}\n{token} R:1\n");
        assert_eq!(said(&song(token), token, up(by)), (song(then), says), "{track}: {token}");
        let (_, also) = said(&song(token), token, Edit::Longer(0.5));
        assert!(also.is_empty(), "{track}: {token}");
    }
    let song = |end: &str| format!("track a\nC4:8 D4:{end}\nautomate a.cutoff\n400 {{500 + 10 * b}}\n");
    assert_eq!(
        said(&song("4"), "D4:4", Edit::Longer(4.0)),
        (song("8"), vec![Also::LongerFormula { line: 4 }])
    );
}

/// A guitar and a violin say what they play, from low to high.
#[test]
fn players_know_their_pitches() {
    for (track, token, pitches) in [
        ("guitar", "E4:1", vec![64.0]),
        ("guitar", "3/5:1", vec![60.0]),
        ("guitar capo=2", "3/5:1", vec![62.0]),
        ("guitar", "[B2 E2]:2", vec![40.0, 47.0]),
        ("guitar", "Am:4=d.du", vec![45.0, 52.0, 57.0, 60.0, 64.0]),
        ("violin", "G4:2@0.5>0.8", vec![67.0]),
        ("violin", "[A4 D4]:2", vec![62.0, 69.0]),
        ("violin players=8", "[B4 G4]:2", vec![67.0, 71.0]),
    ] {
        let hand = read(&format!("track g {track}\nR:1 {token} R:1\n")).unwrap();
        assert_eq!(hand.steps[0].what, What::Other, "{track}: a rest");
        let What::Played { pitches: got, vel } = &hand.steps[1].what else { panic!("{track}: {token}") };
        assert_eq!(*got, pitches, "{track}: {token}");
        assert!(*vel > 0.0);
    }
    // (the note that is meant is the lower one, and it is written second)
    let hand = read("track g guitar\n[B2 E2]:2 R:1\n").unwrap();
    let text = |edit| hand.edit(0, edit).unwrap().hand.text;
    assert_eq!(text(Edit::Pitch { note: 0, by: 3 }), "track g guitar\n[B2 G2]:2 R:1\n");
    assert_eq!(text(Edit::Out { note: Some(0) }), "track g guitar\n[B2]:2 R:1\n");
}

/// What somebody else writes beside a splice is never in doubt.
#[test]
fn splices_do_not_touch() {
    let hand = read("track a\nC4:1 D4:1 R:0.5 E4").unwrap();
    let shorter = hand.edit(0, Edit::Longer(-0.25)).unwrap();
    assert_eq!(shorter.splices, [Splice { at: 11, old: "1".into(), new: "0.75 R:0.25".into() }]);
    let longer = hand.edit(1, Edit::Longer(0.5)).unwrap();
    assert_eq!(longer.splices, [Splice { at: 16, old: "1 R:0.5".into(), new: "1.5".into() }]);
}

#[test]
fn somebody_elses_text_is_left_alone() {
    let splice = Splice { at: 8, old: "C4".into(), new: "D4".into() };
    assert_eq!(put("track a\nC4 E4", &[splice.clone()]).as_deref(), Some("track a\nD4 E4"));
    assert_eq!(put("track a\nG4 E4", &[splice.clone()]), None);
    assert_eq!(put("track", &[splice]), None);
}

/// A recording is opened again only when its file is another one, and it goes
/// when the song doesn't name it any more.
#[test]
fn recordings_are_kept() {
    let path = std::env::temp_dir().join("patina-kept-recording-test.wav");
    let write = |frames: u32| {
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + 2 * frames).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(44_100u32.to_le_bytes());
        wav.extend(88_200u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((2 * frames).to_le_bytes());
        wav.resize(44 + 2 * frames as usize, 40);
        std::fs::write(&path, wav).unwrap();
    };
    let keys = "bpm 120\ntrack keys\nC4:1 R:1\n";
    let tape = format!("sample={} root=C3", path.display());
    let text = format!("{keys}track a {tape}\nC3:1\ntrack b {tape} bits=12 rate=26040\nC3:1\n");
    let same = |a: &Hand, b: &Hand| {
        [0, 1].map(|k| Arc::ptr_eq(&a.song.samplers[k].data, &b.song.samplers[k].data))
    };

    write(4410);
    let hand = read(&text).unwrap();
    let moved = hand.edit(0, Edit::Longer(0.5)).unwrap().hand;
    assert_eq!(same(&hand, &moved), [true, true]);
    assert_eq!(same(&hand, &read(&text).unwrap()), [false, false], "read anew");
    let coarser = hand.again(&text.replace("bits=12", "bits=8")).unwrap();
    assert_eq!(same(&hand, &coarser), [true, false]);

    write(8820);
    let longer = moved.edit(0, Edit::Longer(0.25)).unwrap().hand;
    assert_eq!(same(&moved, &longer), [false, false]);
    assert_eq!(longer.song.samplers[0].data.frames(), 8820);

    let tapes = [0, 1].map(|k| Arc::downgrade(&longer.song.samplers[k].data));
    let without = longer.again(keys).unwrap();
    drop(longer);
    assert!(tapes.iter().all(|t| t.upgrade().is_none()), "nothing piles up");
    assert!(without.song.samplers.is_empty());
}
