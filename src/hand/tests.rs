use super::*;

/// `song` after `edit` on the `nth` step written as `token`. Taken back,
/// it is the same text again.
fn edited(song: &str, token: &str, nth: usize, edit: Edit) -> Result<String, String> {
    let hand = Hand::read(song).unwrap_or_else(|e| panic!("{song:?}: {e}"));
    let mut found = (0..hand.steps.len()).filter(|&i| hand.written(i) == token);
    let i = found.nth(nth).unwrap_or_else(|| panic!("no {token} in {song:?}"));
    let moved = hand.edit(i, edit).map_err(|e| e.to_string())?;
    assert_eq!(moved.steps.len(), hand.copies(i).len(), "{song:?}");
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
        ("track a\nC4:1 D4:1", "C4:1", Longer(-1.0), "line 2: nothing would be left"),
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
        ("track k kit=909\nBD SD", "BD", up, "line 2: a drum hit or a slice has no pitch"),
        ("track k kit=909\nBD=x...", "BD=x...", Later(1.0), "line 2: this hit is one character"),
        ("track g guitar\nAm:4=d.du", "Am:4=d.du", up, "line 2: a chord's name, a shape or a harmonic"),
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
        let hand = Hand::read(song).unwrap_or_else(|e| panic!("{song:?}: {e}"));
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

#[test]
fn somebody_elses_text_is_left_alone() {
    let splice = Splice { at: 8, old: "C4".into(), new: "D4".into() };
    assert_eq!(put("track a\nC4 E4", &[splice.clone()]).as_deref(), Some("track a\nD4 E4"));
    assert_eq!(put("track a\nG4 E4", &[splice.clone()]), None);
    assert_eq!(put("track", &[splice]), None);
}
