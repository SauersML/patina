//! A computer was off, or without a cable, while others went on with the song. Its x.song is
//! from then. However long that is, it takes nothing out of the song when it comes back, and
//! what was written in it meanwhile isn't lost.

use patina::hand::Splice;
use patina::live::{Adopted, Song};

const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\n# one\n# two\n# three\n";

/// Somebody writes a line there.
fn says(song: &mut Song, after: &str, line: &str) {
    let old = song.text().to_string();
    assert!(old.contains(after), "{after:?} is not in {old:?}");
    let new = old.replace(after, &format!("{after}{line}"));
    song.edit(song.version(), &[Splice { at: 0, old, new }]).unwrap().unwrap();
}

/// Somebody finds this in the song's file, and what had been written down of it.
fn adopt(song: &mut Song, note: &str, file: &str) -> Adopted {
    let stood = song.recall(note).first().copied();
    song.adopt(file, stood.unwrap_or(0))
}

/// Everything that is said gets across, until nobody says anything more.
fn talk(a: &mut Song, b: &mut Song, ends: [usize; 2]) {
    loop {
        let (to_b, to_a) = (a.lines(ends[0]), b.lines(ends[1]));
        if to_a.is_empty() && to_b.is_empty() {
            return;
        }
        a.hear(ends[0], &to_a.join("\n")).unwrap();
        b.hear(ends[1], &to_b.join("\n")).unwrap();
    }
}

/// So many lines by three in turns: lark, wren, and whoever writes in the x.song that is here.
/// Gives back the song for the next one that has the file, the note that lay with the file from
/// before, and all the lines.
fn went_on(many: usize, turns: usize) -> (Song, String, Vec<String>) {
    let mut file = Song::open("file.aaaaa", SONG).unwrap();
    let mut others = ["lark.aaaaa", "wren.aaaaa"].map(Song::join);
    let ends = [0, 1].map(|i| [file.connect(), others[i].connect()]);
    (0..2).for_each(|i| talk(&mut file, &mut others[i], ends[i]));
    others[0].save();
    let note = others[0].note(None);
    let mut all = Vec::new();
    for n in 0..many {
        let who = n % turns;
        let line = format!("# {} {n}\n", ["lark", "wren", "file"][who]);
        let after = ["# one\n", "# two\n", "# three\n"][who];
        says(if who == 2 { &mut file } else { &mut others[who] }, after, &line);
        (0..2).for_each(|i| talk(&mut file, &mut others[i], ends[i]));
        all.push(line);
    }
    let mut next = Song::join("file.bbbbb");
    let ends = [file.connect(), next.connect()];
    talk(&mut file, &mut next, ends);
    assert_eq!(next.text(), file.text());
    (next, note, all)
}

/// The file as it was then, or with one line more, or with one more and one less: always the
/// same, whether it was a moment ago or a week.
#[test]
fn an_old_file_takes_nothing_out_however_old_it_is() {
    for many in [3, 40, 200, 600] {
        for (old, new) in [("", ""), ("# two\n", "# two\n# there\n"), ("# two\n", "# there\n")] {
            let (mut next, note, all) = went_on(many, 3);
            let file = SONG.replacen(old, new, 1);
            if next.has_said(&file) {
                next.is_behind(&file);
            } else {
                let is = if new.is_empty() { Adopted::Behind } else { Adopted::New };
                assert_eq!(adopt(&mut next, &note, &file), is, "{many}");
            }
            next.outside(&file).unwrap();
            let says = |line: &str| next.text().matches(line).count();
            let lost: Vec<_> = all.iter().filter(|line| says(line) != 1).collect();
            assert!(lost.is_empty(), "{many}, {new:?}: not there once: {lost:?} in\n{}", next.text());
            assert_eq!(says("# there\n"), usize::from(!new.is_empty()), "{many}, {new:?}");
            // Whoever still has it open saves once more
            next.save();
            next.outside(&format!("{file}# later\n")).unwrap().unwrap();
            let says = |line: &str| next.text().matches(line).count();
            assert!(all.iter().all(|line| says(line) == 1) && says("# later\n") == 1, "{many}:\n{}", next.text());
        }
    }
}

/// It has all that lark has written, and nothing of 150 lines that wren wrote between those, and
/// there is no note. Nobody can tell whether they were taken out there or had never come. The same
/// if it lacks only one that was written long ago. So nothing changes, and
/// whoever has the file puts it beside the song. The same if it's still open somewhere and is
/// saved once more, but not for who has read the song there by then.
#[test]
fn a_file_that_nobody_can_place_changes_nothing() {
    let (mut next, _, all) = went_on(300, 2);
    let now = next.text().to_string();
    let file: String = now.split_inclusive('\n').filter(|line| !line.contains("wren")).collect();
    for old in [now.replacen("# lark 0\n", "", 1), format!("{file}# there\n")] {
        assert_eq!(adopt(&mut next, "", &old), Adopted::Unclear);
    }
    assert_eq!((next.text(), all.len()), (now.as_str(), 300));
    assert_eq!(next.unsaved().map(|(_, text)| text), Some(now.clone()));
    next.save();
    for more in ["", "# there\n", "# there\n# later\n"] {
        assert!(next.is_from_unclear(&format!("{file}{more}")), "{more:?}");
    }
    for new in [now.clone() + "# later\n", now.replacen("# lark 0\n", "", 1), now.replace("C4", "E4"), String::new()] {
        assert!(!next.is_from_unclear(&new), "{new}");
    }
    next.outside(&(now.clone() + "# later\n")).unwrap().unwrap();
    assert_eq!(next.text(), now + "# later\n");
}

/// Another song of the same name is still another one.
#[test]
fn another_song_is_not_an_old_file() {
    let (mut next, note, _) = went_on(200, 3);
    assert_eq!(adopt(&mut next, &note, "bpm 77\nkey F minor\ntrack lead\nA5:4 B5:4 | R:8\n"), Adopted::Another);
}

/// Without a cable somebody has worked on it alone meanwhile, twice. Each time that was a song of
/// its own, which began with the file. The note still says what the file was before, so what they
/// have done comes in, and nothing goes.
#[test]
fn what_somebody_did_alone_comes_in() {
    let (mut next, mut note, all) = went_on(100, 3);
    let mut file = SONG.to_string();
    for line in ["# alone\n", "# again\n"] {
        let mut alone = Song::join("file.ccccc");
        alone.start(&file).unwrap();
        alone.began_with(note);
        says(&mut alone, "# two\n", line);
        alone.save();
        (file, note) = (alone.text().to_string(), alone.note(None));
    }
    file = file.replace("C4", "E4");
    assert_eq!(adopt(&mut next, &note, &file), Adopted::New);
    next.outside(&file).unwrap().unwrap();
    let says = |line: &str| next.text().matches(line).count();
    let lost: Vec<_> = all.iter().filter(|line| says(line) != 1).collect();
    assert!(lost.is_empty(), "not there once: {lost:?} in\n{}", next.text());
    assert_eq!(["# alone\n", "# again\n", "E4:1 D4\n"].map(says), [1, 1, 1], "{}", next.text());
}

/// Somebody has got their x.song back from a friend, by mail or through git, and there is no note
/// for it. It lacks nothing that others have written in the song. So the file is the song, and one
/// step back takes that back.
#[test]
fn a_file_that_lacks_nothing_of_the_others_is_the_song() {
    let (mut next, _, all) = went_on(300, 2);
    let now = next.text().to_string();
    let file = now.replace("C4:1 D4\n", "C4:1 F4\nE4 G4\n").replace("bpm 120", "bpm 90") + "# back\n";
    assert_eq!(adopt(&mut next, "", &file), Adopted::New);
    next.outside(&file).unwrap().unwrap();
    assert_eq!((next.text(), all.len()), (file.as_str(), 300));
    next.undo().unwrap();
    assert_eq!(next.text(), now);
}

/// Somebody has got a newer x.song from a friend, by mail or through git, and the note that lies
/// here is from before. The file has all that the others wrote, and one line more.
#[test]
fn a_note_that_is_older_than_the_file_doubles_no_line() {
    let mut bad = Vec::new();
    for many in [3, 20, 60, 300] {
        let (mut next, note, all) = went_on(many, 3);
        let file = next.text().to_string() + "# back\n";
        let what = adopt(&mut next, &note, &file);
        let done = next.outside(&file).is_ok();
        let twice = all.iter().filter(|line| next.text().matches(line.as_str()).count() != 1).count();
        println!("{many} lines: {what:?} {done}, {twice} not there once");
        if twice > 0 {
            bad.push((many, twice));
        }
    }
    assert!(bad.is_empty(), "lines, and how many of them aren't there once: {bad:?}");
}

/// Without a cable somebody works on it alone, evening after evening, with forty saves in each.
/// Then the friend is there again. What was done alone comes in, however long that took.
#[test]
fn what_somebody_did_alone_for_many_evenings_comes_in() {
    let mut bad = Vec::new();
    for evenings in [10, 40, 80, 120] {
        let (mut next, mut note, _) = went_on(30, 3);
        let mut file = format!("{SONG}# take 0\n");
        for evening in 0..evenings {
            let mut alone = Song::join(&format!("file.{evening:05}"));
            alone.start(&file).unwrap();
            alone.began_with(note);
            for n in 1..=40 {
                let old = alone.text().to_string();
                let at = old.find("# take").unwrap();
                let new = format!("{}# take {}\n", &old[..at], evening * 40 + n);
                alone.edit(alone.version(), &[Splice { at: 0, old, new }]).unwrap().unwrap();
                alone.save();
            }
            (file, note) = (alone.text().to_string(), alone.note(None));
        }
        let long = note.len();
        let what = adopt(&mut next, &note, &file);
        println!("{evenings} evenings: a note of {long} bytes, {what:?}");
        if what != Adopted::New {
            bad.push(evenings);
        }
    }
    assert!(bad.is_empty(), "not after so many evenings: {bad:?}");
}

/// The cable breaks. Somebody goes on in the same song, and then works on it alone for many
/// evenings. The friend's program has been running all the time, and has never heard of any of
/// that. All of it comes in, once.
#[test]
fn what_was_done_after_the_cable_broke_comes_in() {
    for evenings in [1, 40, 90] {
        let (mut here, mut friend) = (Song::open("file.aaaaa", SONG).unwrap(), Song::join("lark.aaaaa"));
        let ends = [here.connect(), friend.connect()];
        talk(&mut here, &mut friend, ends);
        says(&mut friend, "# one\n", "# lark\n");
        talk(&mut here, &mut friend, ends);
        here.save();
        let mut all = vec!["# lark\n".to_string()];
        for n in 0..10 {
            all.push(format!("# broken {n}\n"));
            says(&mut here, "# two\n", &all[all.len() - 1]);
            here.save();
        }
        let (mut file, mut note) = (here.text().to_string(), here.note(None));
        for evening in 0..evenings {
            let mut alone = Song::join(&format!("file.{evening:05}"));
            alone.start(&file).unwrap();
            alone.began_with(note);
            all.push(format!("# evening {evening}\n"));
            says(&mut alone, "# three\n", &all[all.len() - 1]);
            alone.save();
            for n in 0..40 {
                let old = alone.text().to_string();
                let new = old.replacen(if n % 2 == 0 { "C4" } else { "E4" }, if n % 2 == 0 { "E4" } else { "C4" }, 1);
                alone.edit(alone.version(), &[Splice { at: 0, old, new }]).unwrap().unwrap();
                alone.save();
            }
            (file, note) = (alone.text().to_string(), alone.note(None));
        }
        let mut next = Song::join("file.bbbbb");
        let ends = [friend.connect(), next.connect()];
        talk(&mut friend, &mut next, ends);
        assert_eq!(adopt(&mut next, &note, &file), Adopted::New, "{evenings}: a note of {} bytes", note.len());
        next.outside(&file).unwrap().unwrap();
        assert_eq!(next.text(), file, "{evenings}");
        let twice: Vec<_> = all.iter().filter(|line| next.text().matches(line.as_str()).count() != 1).collect();
        assert!(twice.is_empty(), "{evenings}: {twice:?}");
    }
}
