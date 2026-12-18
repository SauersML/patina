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

/// Somebody finds this in the song's file.
fn adopt(song: &mut Song, file: &str) -> Adopted {
    let placed = song.copy().place(file);
    song.adopt(file, placed)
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
/// Gives back the song for the next one that has the file, and all the lines.
fn went_on(many: usize, turns: usize) -> (Song, Vec<String>) {
    let mut file = Song::open("file.aaaaa", SONG).unwrap();
    let mut others = ["lark.aaaaa", "wren.aaaaa"].map(Song::join);
    let ends = [0, 1].map(|i| [file.connect(), others[i].connect()]);
    (0..2).for_each(|i| talk(&mut file, &mut others[i], ends[i]));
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
    (next, all)
}

/// The file as it was then, or with one line more, or with one more and one less: always the
/// same, whether it was a moment ago or a week.
#[test]
fn an_old_file_takes_nothing_out_however_old_it_is() {
    for many in [3, 40, 200, 600] {
        for (old, new) in [("", ""), ("# two\n", "# two\n# there\n"), ("# two\n", "# there\n")] {
            let (mut next, all) = went_on(many, 3);
            let file = SONG.replacen(old, new, 1);
            if next.has_said(&file) {
                next.is_behind(&file);
            } else {
                let is = if new.is_empty() { Adopted::Behind } else { Adopted::New };
                assert_eq!(adopt(&mut next, &file), is, "{many}");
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

/// Somebody has changed the same place in the file that wren has changed in the song since, and
/// chose some of the same words. Nobody can tell whether wren's was read there, so it stays, and
/// the other lies beside it. It comes in if all of wren's is still there, or if what it changes
/// was saved in this file itself.
#[test]
fn who_changed_the_same_place_there_takes_nothing_back() {
    for (who, theirs, comes_in) in [("wren", "E4:1 G4", false), ("wren", "E4:1 F4:2", true), ("file", "E4:1 G4", true)] {
        let mut file = Song::open("file.aaaaa", SONG).unwrap();
        let mut wren = Song::join("wren.aaaaa");
        let ends = [file.connect(), wren.connect()];
        talk(&mut file, &mut wren, ends);
        let writes = if who == "wren" { &mut wren } else { &mut file };
        let (old, new) = (SONG.to_string(), SONG.replace("C4:1 D4", "E4:1 F4"));
        writes.edit(writes.version(), &[Splice { at: 0, old, new }]).unwrap().unwrap();
        talk(&mut file, &mut wren, ends);
        let mut next = Song::join("file.bbbbb");
        let ends = [file.connect(), next.connect()];
        talk(&mut file, &mut next, ends);
        let found = SONG.replace("C4:1 D4", theirs) + "# there\n";
        let now = next.text().to_string();
        assert_eq!(adopt(&mut next, &found), Adopted::New);
        next.outside(&found).unwrap().unwrap();
        let then = if comes_in { &found } else { &now };
        assert_eq!((next.text(), next.aside().is_empty()), (then.as_str(), comes_in), "{who}, {theirs}");
    }
}

/// It has all that lark has written, and nothing of 150 lines that wren wrote between those.
/// Nobody can tell whether they were taken out there or had never come. So nothing changes, and
/// whoever has the file puts it beside the song. The same if it's still open somewhere and is
/// saved once more, but not for who has read the song there by then.
#[test]
fn a_file_that_nobody_can_place_changes_nothing() {
    let (mut next, all) = went_on(300, 2);
    let now = next.text().to_string();
    let file: String = now.split_inclusive('\n').filter(|line| !line.contains("wren")).collect();
    assert_eq!(adopt(&mut next, &format!("{file}# there\n")), Adopted::Unclear);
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
    let (mut next, _) = went_on(200, 3);
    assert_eq!(adopt(&mut next, "bpm 77\nkey F minor\ntrack lead\nA5:4 B5:4 | R:8\n"), Adopted::Another);
}

/// Three have 128 edits each in a song of 200 kB, or it has 3000 in all. (It fails so that the
/// trial shows what it says.)
#[test]
fn how_long_an_old_file_takes() {
    let long: String = (0..6000).map(|n| format!("C4:1 D4 E4 F4 G4 A4 # {n} la la\n")).collect();
    let long = SONG.to_string() + &long;
    let mut all = String::new();
    for many in [384, 3000] {
        let mut song = Song::open("file.aaaaa", &long).unwrap();
        let mut others = ["lark.aaaaa", "wren.aaaaa"].map(Song::join);
        let ends = [0, 1].map(|i| [song.connect(), others[i].connect()]);
        (0..2).for_each(|i| talk(&mut song, &mut others[i], ends[i]));
        for n in 0..many {
            let line = format!("# new {n}\n");
            says(if n % 3 == 2 { &mut song } else { &mut others[n % 3] }, &format!(" # {} la la\n", n * 2), &line);
            (0..2).for_each(|i| talk(&mut song, &mut others[i], ends[i]));
        }
        let mut n = 0;
        let mut is_there = |line: &&str| {
            n += usize::from(line.starts_with("# new"));
            !line.starts_with("# new") || n % 2 == 0
        };
        let half: String = song.text().split_inclusive('\n').filter(|line| is_there(line)).collect();
        for (what, file) in [("as it was", long.clone()), ("a line more", format!("{long}# there\n")), ("half", half)] {
            let mut next = Song::join("file.bbbbb");
            let ends = [song.connect(), next.connect()];
            talk(&mut song, &mut next, ends);
            let since = std::time::Instant::now();
            let known = next.has_said(&file);
            let first = since.elapsed();
            let since = std::time::Instant::now();
            let is = adopt(&mut next, &file);
            let second = since.elapsed();
            all += &format!("{} kB, {many}, {what}: has_said {first:?} {known}, adopt {second:?} {is:?}; ", long.len() / 1000);
        }
    }
    panic!("{all}");
}
