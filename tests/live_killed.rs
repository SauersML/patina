//! Somebody's program is killed, and the next one of that name finds what it left in its
//! file. Nobody's work is taken back by that, and what was saved there comes in.

use patina::hand::Splice;
use patina::live::{hash, Song};

const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\n# one\n# two\n# three\n";

/// This text, and one line more after that one.
fn with(text: &str, after: &str, line: &str) -> String {
    assert!(text.contains(after), "{after:?} is not in {text:?}");
    text.replace(after, &format!("{after}{line}"))
}

/// Somebody makes the song say this.
fn writes(song: &mut Song, new: String) {
    let splice = Splice { at: 0, old: song.text().to_string(), new };
    song.edit(song.version(), &[splice]).unwrap().unwrap();
}

/// Somebody writes a line there.
fn says(song: &mut Song, after: &str, line: &str) {
    let new = with(song.text(), after, line);
    writes(song, new);
}

fn all_there(song: &Song, lines: &[&str]) {
    let lost: Vec<_> = lines.iter().filter(|line| song.text().matches(**line).count() != 1).collect();
    assert!(lost.is_empty(), "not there once: {lost:?} in\n{}\nset aside: {:?}", song.text(), song.aside());
}

/// Both hear everything from each other.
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

/// Three who have the song open, and whoever has the file.
struct Three {
    file: Song,
    songs: Vec<Song>,
    ends: Vec<[usize; 2]>,
}

const CROW: usize = 0;
const LARK: usize = 1;
const WREN: usize = 2;
const EVERYBODY: [usize; 3] = [CROW, LARK, WREN];

impl Three {
    fn new(text: &str) -> Self {
        let mut three = Self { file: Song::open("file.aaaaa", text).unwrap(), songs: Vec::new(), ends: Vec::new() };
        for name in ["crow.aaaaa", "lark.aaaaa", "wren.aaaaa"] {
            let mut song = Song::join(name);
            three.ends.push([three.file.connect(), song.connect()]);
            three.songs.push(song);
        }
        three.meet(&EVERYBODY);
        three
    }

    /// These hear everything that has come to the file, and the file hears them.
    fn meet(&mut self, who: &[usize]) {
        for i in [who, who].concat() {
            talk(&mut self.file, &mut self.songs[i], self.ends[i]);
        }
    }

    /// All of them have met, and somebody has come who has heard everything from the file.
    fn next(&mut self, name: &str) -> Song {
        self.meet(&EVERYBODY);
        let mut next = Song::join(name);
        let ends = [self.file.connect(), next.connect()];
        talk(&mut self.file, &mut next, ends);
        assert_eq!(next.text(), self.file.text());
        next
    }
}

/// The next program of that name writes the song in a new file, and then looks at what the
/// old one says. False: nobody can tell what had been read there, so it's set aside where
/// everybody sees it.
fn finds(next: &mut Song, name: &str, left: &str) -> bool {
    next.save().unwrap();
    let is = hash(left.as_bytes());
    let stood = if next.remembers(is) { Some(is) } else { next.read_by(name, left) };
    stood.map(|stood| next.outside_left(left, stood).unwrap()).is_some()
}

/// lark takes a line out, and so does wren, or wren writes something else there. crow's program
/// is killed before it has heard of either. Its file still has the line, and one more: only that
/// one is new.
#[test]
fn what_two_took_out_before_a_kill_stays_out() {
    for instead in ["", "# wren\n"] {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        three.meet(&EVERYBODY);
        let left = with(three.songs[CROW].text(), "# three\n", "# more\n");
        for (who, new) in [(LARK, ""), (WREN, instead)] {
            let new = three.songs[who].text().replace("# two\n", new);
            writes(&mut three.songs[who], new);
        }
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# two\n"), "{now}");
        assert!(finds(&mut next, "crow", &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"));
    }
}

/// Everybody has heard of lark's line. Then wren takes it out, lark writes another one, and
/// crow's program is killed before it has heard of that. Its file still has lark's first line.
#[test]
fn a_line_that_was_read_and_taken_out_since_stays_out() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    says(&mut three.songs[LARK], "# two\n", "# lark\n");
    three.meet(&EVERYBODY);
    let left = with(three.songs[CROW].text(), "# three\n", "# more\n");
    let new = three.songs[WREN].text().replace("# lark\n", "");
    writes(&mut three.songs[WREN], new);
    says(&mut three.songs[LARK], "# one\n", "# later\n");
    let mut next = three.next("crow.bbbbb");
    let now = next.text().to_string();
    assert!(!now.contains("# lark\n") && now.contains("# later\n"), "{now}");
    assert!(finds(&mut next, "crow", &left));
    assert_eq!(next.text(), with(&now, "# three\n", "# more\n"));
}

/// Everybody has heard of lark's line. Then wren writes something else there, lark writes more
/// lines, and crow's program is killed before it has heard of any of that. Its file still has
/// lark's first line, and one more: only that one is new.
#[test]
fn a_line_that_was_read_and_changed_since_does_not_come_back() {
    for many in 1..=4 {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        says(&mut three.songs[LARK], "# two\n", "# lark\n");
        three.meet(&EVERYBODY);
        let left = with(three.songs[CROW].text(), "# three\n", "# more\n");
        let new = three.songs[WREN].text().replace("# lark\n", "# wren\n");
        writes(&mut three.songs[WREN], new);
        (0..many).for_each(|n| says(&mut three.songs[LARK], "# one\n", &format!("# later {n}\n")));
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# lark\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, "crow", &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"), "{many}");
    }
}

/// lark writes a line, wren takes it out, and lark writes another one. crow hears all that. Then
/// both change something below, and crow's program is killed before it has heard of that. So its
/// file has lark's second line, and no more than that says that crow had heard of the first.
#[test]
fn a_line_that_was_read_after_one_that_is_gone_does_not_come_back() {
    for many in 1..=3 {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        three.meet(&EVERYBODY);
        says(&mut three.songs[LARK], "# two\n", "# gone\n");
        three.meet(&EVERYBODY);
        let new = three.songs[WREN].text().replace("# gone\n", "");
        writes(&mut three.songs[WREN], new);
        three.meet(&EVERYBODY);
        says(&mut three.songs[LARK], "# two\n", "# lark\n");
        three.meet(&EVERYBODY);
        let left = with(three.songs[CROW].text(), "# three\n", "# more\n");
        let new = three.songs[WREN].text().replace("# lark\n", "# wren\n");
        writes(&mut three.songs[WREN], new);
        (0..many).for_each(|n| says(&mut three.songs[LARK], "# one\n", &format!("# later {n}\n")));
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# lark\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, "crow", &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"), "{many}");
    }
}

/// wren changes something. crow hasn't heard of that yet, saves something else in the same place,
/// and is killed. wren's stands, and crow's lies beside it for everybody to see, also if both
/// chose some of the same words. If crow had heard of wren's and went on from there, crow's may
/// come in, but nobody can tell that for sure. So it may lie beside it as well.
#[test]
fn who_changed_the_same_place_before_a_kill_had_not_read_the_new_one() {
    let two = [("C4", "E4", "G4"), ("# two", "# x y", "# x z"), ("C4:1 D4", "E4:1 F4", "E4:1 G4")];
    let mut wrong = Vec::new();
    for ((place, wrens, crows), had_heard) in two.iter().flat_map(|it| [(*it, false), (*it, true)]) {
        let (mut next, left) = both_change(place, wrens, crows, had_heard);
        let now = next.text().to_string();
        assert!(finds(&mut next, "crow", &left));
        let is_beside = next.text() == now && next.aside().len() == 1;
        if !is_beside && !(had_heard && next.text() == left && next.aside().is_empty()) {
            wrong.push(format!("{wrens} and {crows}, had heard: {had_heard}, {:?}, {:?}", next.text(), next.aside()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// All that wren wrote there is still in crow's file, and something beside it. So that comes in,
/// whether crow had heard of wren's or not.
#[test]
fn what_was_added_beside_a_new_one_before_a_kill_comes_in() {
    for (place, wrens, crows) in [("D4", "E4", "E4:2"), ("D4", "E4", "E4 G4"), ("# two", "# x y", "# x y z")] {
        for had_heard in [false, true] {
            let (mut next, left) = both_change(place, wrens, crows, had_heard);
            let then = with(&next.text().replace(wrens, crows), "# three\n", "# more\n");
            assert!(finds(&mut next, "crow", &left));
            assert_eq!((next.text(), next.aside().len()), (then.as_str(), 0), "{crows}, had heard: {had_heard}");
        }
    }
}

/// crow has changed one of wren's new notes before, and everybody knows that. So crow had read
/// wren's for sure, and may change the other one as well.
#[test]
fn who_went_on_from_a_new_one_before_a_kill_may_change_it() {
    let mut three = Three::new(SONG);
    let new = three.songs[WREN].text().replace("C4:1 D4", "E4:1 F4");
    writes(&mut three.songs[WREN], new);
    three.meet(&EVERYBODY);
    let new = three.songs[CROW].text().replace("E4", "A4");
    writes(&mut three.songs[CROW], new);
    let left = with(&three.songs[CROW].text().replace("F4", "G4"), "# three\n", "# more\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, "crow", &left));
    assert_eq!((next.text(), next.aside().len()), (left.as_str(), 0));
}

/// wren writes two lines, one of them in place of another, and nobody knows whether crow has
/// heard of that. crow's file has the one, and something else instead of the other. A whole line
/// of wren's is there, so crow had read both.
#[test]
fn a_whole_line_that_came_with_it_says_that_it_was_read() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    let new = three.songs[WREN].text().replace("# two\n", "# wren\n");
    writes(&mut three.songs[WREN], new);
    says(&mut three.songs[WREN], "# crow\n", "# beside\n");
    three.meet(&EVERYBODY);
    let left = with(&three.songs[CROW].text().replace("# wren\n", "# mine\n"), "# three\n", "# more\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, "crow", &left));
    assert_eq!((next.text(), next.aside().len()), (left.as_str(), 0));
}

/// wren writes something else in this place, and so does crow, whose program is killed: the next
/// one of that name, and what crow's file says.
fn both_change(place: &str, wrens: &str, crows: &str, had_heard: bool) -> (Song, String) {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    let new = three.songs[WREN].text().replace(place, wrens);
    writes(&mut three.songs[WREN], new);
    if had_heard {
        three.meet(&EVERYBODY);
    }
    let left = three.songs[CROW].text().replace(if had_heard { wrens } else { place }, crows);
    (three.next("crow.bbbbb"), with(&left, "# three\n", "# more\n"))
}

/// crow saves a line, and everybody hears it. But crow's program is killed before it has written
/// the song down again, so its file is from before that. Or crow had just saved one more from
/// there, and everybody has heard that too. Neither says that crow took the first one out.
#[test]
fn what_was_saved_last_and_not_written_down_before_a_kill_stays() {
    for saves_again in [false, true] {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        three.meet(&EVERYBODY);
        says(&mut three.songs[WREN], "# two\n", "# wren\n");
        let crow = &mut three.songs[CROW];
        crow.save().unwrap();
        let mut left = crow.text().to_string();
        says(crow, "# crow\n", "# last\n");
        let new = crow.text().replace("C4:1 D4", "C4:1 G4");
        writes(crow, new);
        if saves_again {
            let stood = hash(left.as_bytes());
            left = with(&left, "# two\n", "# saved\n");
            crow.outside_before(&left, stood).unwrap().unwrap();
        }
        let left = with(&left, "# three\n", "# more\n");
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(now.contains("# last\n") && now.contains("C4:1 G4\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, "crow", &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"), "saves again: {saves_again}");
    }
}

/// 1. crow writes a line, and everybody hears it.
/// 2. wren changes a note and writes a line. In everyone's order that comes before most of
///    lark's, but it's long on its way.
/// 3. lark writes five lines, and crow hears them.
/// 4. crow's program is killed, and only then wren's edit arrives.
///
/// So crow's file, the text here, says what the song never said to anybody else.
fn killed_before_it_heard_of_one() -> (Three, String) {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    let new = with(three.songs[WREN].text(), "# two\n", "# wren\n").replace("C4", "E4");
    writes(&mut three.songs[WREN], new);
    for n in 1..=5 {
        says(&mut three.songs[LARK], "# three\n", &format!("# lark {n}\n"));
    }
    three.meet(&[LARK, CROW]);
    let left = three.songs[CROW].text().to_string();
    three.meet(&EVERYBODY);
    assert!(left.contains("# lark 5\n") && !left.contains("# wren\n") && three.file.text().contains("# wren\n"));
    (three, left)
}

const ALL: [&str; 8] =
    ["E4:1 D4\n", "# crow\n", "# wren\n", "# lark 1\n", "# lark 2\n", "# lark 3\n", "# lark 4\n", "# lark 5\n"];

/// What crow's file says is nothing new, so the next one changes nothing. An editor that has
/// had it open since before the kill saves it with one line more: only that comes in.
#[test]
fn who_had_not_heard_of_an_edit_does_not_take_it_back() {
    let (mut three, left) = killed_before_it_heard_of_one();
    let mut next = three.next("crow.bbbbb");
    let now = next.text().to_string();
    assert!(finds(&mut next, "crow", &left));
    assert_eq!(next.text(), now);
    next.outside(&with(&left, "# one\n", "# more\n")).unwrap().unwrap();
    all_there(&next, &ALL);
    all_there(&next, &["# more\n"]);
}

/// crow has saved something just before the kill, and nobody has heard of it. It comes in,
/// and nothing else changes. If it's the note that wren has changed too, wren was first.
#[test]
fn what_was_saved_just_before_a_kill_takes_nothing_back() {
    let (_, left) = killed_before_it_heard_of_one();
    let line = with(&left, "# one\n", "# more\n");
    for (saved, more, aside) in [(line, &["# more\n"][..], 0), (left.replace("C4", "G4"), &[][..], 1)] {
        let mut next = killed_before_it_heard_of_one().0.next("crow.bbbbb");
        assert!(finds(&mut next, "crow", &saved));
        all_there(&next, &ALL);
        all_there(&next, more);
        assert_eq!(next.aside().len(), aside, "{:?}", next.aside());
    }
}

/// All of them write at once, wren's is the last in everyone's order, and wren's program is
/// killed before it has heard of the others. Having written the last one says nothing about
/// what wren had read.
#[test]
fn who_wrote_the_last_edit_had_not_read_the_others() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    says(&mut three.songs[LARK], "# two\n", "# lark\n");
    says(&mut three.songs[WREN], "# three\n", "# wren\n");
    let left = three.songs[WREN].text().to_string();
    let mut next = three.next("wren.bbbbb");
    assert!(finds(&mut next, "wren", &left));
    all_there(&next, &["# crow\n", "# lark\n", "# wren\n"]);
}

/// crow has changed wren's line, so crow had read it. Then crow takes it out and is killed
/// before anybody has heard of that. It goes, for there is no doubt. lark's stays: crow had
/// not heard of that one.
#[test]
fn what_somebody_had_changed_they_can_take_out_before_a_kill() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[WREN], "# two\n", "# wren\n");
    three.meet(&EVERYBODY);
    says(&mut three.songs[CROW], "# wren", " and crow");
    three.meet(&[CROW, WREN]);
    let left = three.songs[CROW].text().to_string();
    says(&mut three.songs[LARK], "# three\n", "# lark\n");
    let mut next = three.next("crow.bbbbb");
    let saved = with(&left.replace("# wren and crow\n", ""), "# one\n", "# more\n");
    assert!(finds(&mut next, "crow", &saved));
    assert_eq!(next.text(), with(&saved, "# three\n", "# lark\n"));
}

/// wren's edit is long on its way, and crow is killed before it arrives. But crow had heard
/// what lark wrote later, and had it in the file. That isn't new there, so it doesn't come
/// in a second time, wherever others have put something beside it since.
#[test]
fn what_was_heard_before_an_earlier_edit_comes_in_once() {
    for wrens in 1..=6 {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        three.meet(&EVERYBODY);
        (1..=wrens).for_each(|n| says(&mut three.songs[WREN], "# two\n", &format!("# wren {n}\n")));
        (1..=6).for_each(|n| says(&mut three.songs[LARK], "# two\n", &format!("# lark {n}\n")));
        three.meet(&[LARK, CROW]);
        let saved = with(three.songs[CROW].text(), "# one\n", "# more\n");
        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, "crow", &saved));
        let all = (1..=6).map(|n| format!("# lark {n}\n")).chain((1..=wrens).map(|n| format!("# wren {n}\n")));
        all_there(&next, &all.collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
        all_there(&next, &["# crow\n", "# more\n"]);
        assert!(next.aside().is_empty(), "{:?}", next.aside());
    }
}

/// crow has worked without a cable, and lark has written many lines meanwhile. They meet, and
/// crow's program is killed before crow's file has any of that. crow's own edit is the last in
/// everyone's order. All of lark's stay. If they are so many that nobody can tell what crow
/// had read, crow's file is set aside.
#[test]
fn who_was_away_for_long_takes_nothing_back() {
    for (many, can_be_told) in [(40, true), (140, false)] {
        let long = SONG.to_string() + &(1..=many).map(|n| format!("# line {n}\n")).collect::<String>();
        let mut three = Three::new(&long);
        let larks: Vec<String> = (1..=many).map(|n| format!("# lark {n}\n")).collect();
        larks.iter().for_each(|line| says(&mut three.songs[LARK], "# three\n", line));
        let mut alone = Song::open("crow.ccccc", &long).unwrap();
        says(&mut alone, "# one\n", "# crow\n");
        let saved = with(alone.text(), "# two\n", "# more\n");
        three.meet(&[LARK]);
        let ends = [three.file.connect(), alone.connect()];
        talk(&mut three.file, &mut alone, ends);
        let mut next = three.next("crow.bbbbb");
        assert_eq!(finds(&mut next, "crow", &saved), can_be_told, "{many}");
        all_there(&next, &larks.iter().map(String::as_str).collect::<Vec<_>>());
        all_there(&next, if can_be_told { &["# crow\n", "# more\n"][..] } else { &["# crow\n"][..] });
    }
}

/// wren writes a line and lark 140, and everybody hears them all. Then wren writes one more,
/// and crow's program is killed before it has heard of that. The file lacks only this one,
/// so what crow has saved last comes in, however much of the song is older.
#[test]
fn what_was_heard_long_ago_leaves_no_doubt() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[WREN], "# two\n", "# wren 1\n");
    three.meet(&EVERYBODY);
    (1..=140).for_each(|n| says(&mut three.songs[LARK], "# three\n", &format!("# lark {n}\n")));
    three.meet(&EVERYBODY);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    let saved = with(three.songs[CROW].text(), "# one\n", "# more\n");
    says(&mut three.songs[WREN], "# wren 1\n", "# wren 2\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, "crow", &saved));
    all_there(&next, &["# crow\n", "# more\n", "# wren 1\n", "# wren 2\n", "# lark 1\n", "# lark 140\n"]);
}

/// Before crow's next program comes, wren's editor trips and empties wren's file. That is only
/// set aside, but it's the last edit of the song then. crow's old file is none the newer for it.
#[test]
fn what_only_asked_in_between_makes_no_old_file_newer() {
    let (mut three, left) = killed_before_it_heard_of_one();
    three.songs[WREN].ask("", false).unwrap().unwrap();
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, "crow", &with(&left, "# one\n", "# more\n")));
    all_there(&next, &ALL);
    all_there(&next, &["# more\n"]);
}

/// crow takes out wren's line, and is killed before anybody has heard of that. Nothing says
/// that crow had read it, so it stands again, and crow can be told that it does.
#[test]
fn a_line_taken_out_just_before_a_kill_stands_again() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    says(&mut three.songs[WREN], "# two\n", "# wren\n");
    three.meet(&EVERYBODY);
    let saved = with(&three.songs[CROW].text().replace("# wren\n", ""), "# one\n", "# more\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, "crow", &saved));
    all_there(&next, &["# crow\n", "# wren\n", "# more\n"]);
    assert_eq!(next.lacks(&saved), [("wren.aaaaa".to_string(), "# wren".to_string())]);
}

/// Trial only: it fails so that its numbers are shown.
#[test]
fn how_long_after_a_kill() {
    let mut all = String::new();
    for (lines, before, late) in [(600, 60, 12), (600, 60, 60), (600, 60, 120), (600, 0, 120), (6000, 60, 12), (6000, 60, 60), (6000, 60, 120), (6000, 1000, 120)] {
        let long: String = (0..lines).map(|n| format!("C4:1 D4 E4 F4 G4 A4 # {n} la la\n")).collect();
        let mut three = Three::new(&(SONG.to_string() + &long));
        for n in 0..before {
            says(&mut three.songs[n % 3], &format!("# {} la la\n", n * 4 % lines), &format!("# new {n}\n"));
            three.meet(&EVERYBODY);
        }
        let [there, here] = three.ends[CROW];
        three.file.leave(there);
        three.songs[CROW].leave(here);
        for n in 0..late {
            let song = &mut three.songs[1 + n % 2];
            let text = song.text().to_string();
            match n % 4 {
                0 | 1 => says(song, &format!("# {} la la\n", 100 + n * 4), &format!("# late {n}\n")),
                2 => writes(song, text.replace(&format!("# late {}\n", n - 1), &format!("# changed {n}\n"))),
                _ => writes(song, text.replace(&format!("# late {}\n", n - 3), "")),
            }
            three.meet(&[LARK, WREN]);
        }
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        let left = with(three.songs[CROW].text(), "# three\n", "# more\n");
        three.ends[CROW] = [three.file.connect(), three.songs[CROW].connect()];
        let mut next = three.next("crow.bbbbb");
        let last = (0..next.version()).rev().position(|i| next.who(i) == "crow.aaaaa");
        let now = next.text().to_string();
        next.save().unwrap();
        let since = std::time::Instant::now();
        let stood = next.read_by("crow", &left);
        let first = since.elapsed();
        let since = std::time::Instant::now();
        let is = stood.map(|stood| next.outside_left(&left, stood).unwrap().is_some());
        let second = since.elapsed();
        let right = next.text() == if is.is_some() { with(&now, "# three\n", "# more\n") } else { now };
        all += &format!("\n{} kB, {before} before, {late} not heard of: read_by {first:?}, outside_left {second:?}, came in {is:?}, right {right}, crow's last is {last:?} from the end", left.len() / 1000);
    }
    panic!("{all}");
}
