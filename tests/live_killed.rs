//! Somebody's program is killed, and the next one of that name finds what it left in its
//! file. Nobody's work is taken back by that, and what was saved there comes in.

use patina::hand::Splice;
use patina::live::{called, hash, Adopted, Song};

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

/// The program writes the song in its file, and is killed. This note stays there.
fn killed(song: &mut Song) -> String {
    song.save();
    song.note(None)
}

/// The next program of that name writes the song in a new file, and then looks at what the
/// old one says. False: nobody can tell what had been read there, so it's set aside where
/// everybody sees it.
fn finds(next: &mut Song, note: &str, left: &str) -> bool {
    let stood = next.recall(note).first().copied().filter(|stood| next.goes_on_from(left, *stood));
    next.save().unwrap();
    stood.map(|stood| next.outside_before(left, stood).unwrap()).is_some()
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
        let note = killed(&mut three.songs[CROW]);
        for (who, new) in [(LARK, ""), (WREN, instead)] {
            let new = three.songs[who].text().replace("# two\n", new);
            writes(&mut three.songs[who], new);
        }
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# two\n"), "{now}");
        assert!(finds(&mut next, &note, &left));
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
    let note = killed(&mut three.songs[CROW]);
    let new = three.songs[WREN].text().replace("# lark\n", "");
    writes(&mut three.songs[WREN], new);
    says(&mut three.songs[LARK], "# one\n", "# later\n");
    let mut next = three.next("crow.bbbbb");
    let now = next.text().to_string();
    assert!(!now.contains("# lark\n") && now.contains("# later\n"), "{now}");
    assert!(finds(&mut next, &note, &left));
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
        let note = killed(&mut three.songs[CROW]);
        let new = three.songs[WREN].text().replace("# lark\n", "# wren\n");
        writes(&mut three.songs[WREN], new);
        (0..many).for_each(|n| says(&mut three.songs[LARK], "# one\n", &format!("# later {n}\n")));
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# lark\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, &note, &left));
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
        let note = killed(&mut three.songs[CROW]);
        let new = three.songs[WREN].text().replace("# lark\n", "# wren\n");
        writes(&mut three.songs[WREN], new);
        (0..many).for_each(|n| says(&mut three.songs[LARK], "# one\n", &format!("# later {n}\n")));
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(!now.contains("# lark\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, &note, &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"), "{many}");
    }
}

/// 1. crow writes a line, and everybody hears it.
/// 2. wren changes a note and writes a line. In everyone's order that comes before most of
///    lark's, but it's long on its way.
/// 3. lark writes five lines, and crow hears them.
/// 4. crow's program is killed, and only then wren's edit arrives.
///
/// So crow's file, the text here, says what the song never said to anybody else.
fn killed_before_it_heard_of_one() -> (Three, String, String) {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    let new = with(three.songs[WREN].text(), "# two\n", "# wren\n").replace("C4", "E4");
    writes(&mut three.songs[WREN], new);
    for n in 1..=5 {
        says(&mut three.songs[LARK], "# three\n", &format!("# lark {n}\n"));
    }
    three.meet(&[LARK, CROW]);
    let (left, note) = (three.songs[CROW].text().to_string(), killed(&mut three.songs[CROW]));
    three.meet(&EVERYBODY);
    assert!(left.contains("# lark 5\n") && !left.contains("# wren\n") && three.file.text().contains("# wren\n"));
    (three, left, note)
}

const ALL: [&str; 8] =
    ["E4:1 D4\n", "# crow\n", "# wren\n", "# lark 1\n", "# lark 2\n", "# lark 3\n", "# lark 4\n", "# lark 5\n"];

/// What crow's file says is nothing new, so the next one changes nothing. An editor that has
/// had it open since before the kill saves it with one line more: only that comes in.
#[test]
fn who_had_not_heard_of_an_edit_does_not_take_it_back() {
    let (mut three, left, note) = killed_before_it_heard_of_one();
    let mut next = three.next("crow.bbbbb");
    let now = next.text().to_string();
    assert!(finds(&mut next, &note, &left));
    assert_eq!(next.text(), now);
    next.outside(&with(&left, "# one\n", "# more\n")).unwrap().unwrap();
    all_there(&next, &ALL);
    all_there(&next, &["# more\n"]);
}

/// crow has saved something just before the kill, and nobody has heard of it. It comes in,
/// and nothing else changes. If it's the note that wren has changed too, wren was first.
#[test]
fn what_was_saved_just_before_a_kill_takes_nothing_back() {
    let (_, left, note) = killed_before_it_heard_of_one();
    let line = with(&left, "# one\n", "# more\n");
    for (saved, more, aside) in [(line, &["# more\n"][..], 0), (left.replace("C4", "G4"), &[][..], 1)] {
        let mut next = killed_before_it_heard_of_one().0.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &saved));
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
    let (left, note) = (three.songs[WREN].text().to_string(), killed(&mut three.songs[WREN]));
    let mut next = three.next("wren.bbbbb");
    assert!(finds(&mut next, &note, &left));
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
    let (left, note) = (three.songs[CROW].text().to_string(), killed(&mut three.songs[CROW]));
    says(&mut three.songs[LARK], "# three\n", "# lark\n");
    let mut next = three.next("crow.bbbbb");
    let saved = with(&left.replace("# wren and crow\n", ""), "# one\n", "# more\n");
    assert!(finds(&mut next, &note, &saved));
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
        let note = killed(&mut three.songs[CROW]);
        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &saved));
        let all = (1..=6).map(|n| format!("# lark {n}\n")).chain((1..=wrens).map(|n| format!("# wren {n}\n")));
        all_there(&next, &all.collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
        all_there(&next, &["# crow\n", "# more\n"]);
        assert!(next.aside().is_empty(), "{:?}", next.aside());
    }
}

/// crow has worked without a cable, and lark has written many lines meanwhile. They meet, and
/// crow's program is killed before crow's file has any of that. crow's own edit is the last in
/// everyone's order. All of lark's stay, however many they are.
#[test]
fn who_was_away_for_long_takes_nothing_back() {
    for many in [40, 140] {
        let long = SONG.to_string() + &(1..=many).map(|n| format!("# line {n}\n")).collect::<String>();
        let mut three = Three::new(&long);
        let larks: Vec<String> = (1..=many).map(|n| format!("# lark {n}\n")).collect();
        larks.iter().for_each(|line| says(&mut three.songs[LARK], "# three\n", line));
        let mut alone = Song::open("crow.ccccc", &long).unwrap();
        says(&mut alone, "# one\n", "# crow\n");
        let (saved, note) = (with(alone.text(), "# two\n", "# more\n"), killed(&mut alone));
        three.meet(&[LARK]);
        let ends = [three.file.connect(), alone.connect()];
        talk(&mut three.file, &mut alone, ends);
        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &saved), "{many}");
        all_there(&next, &larks.iter().map(String::as_str).collect::<Vec<_>>());
        all_there(&next, &["# crow\n", "# more\n"]);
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
    let note = killed(&mut three.songs[CROW]);
    says(&mut three.songs[WREN], "# wren 1\n", "# wren 2\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, &note, &saved));
    all_there(&next, &["# crow\n", "# more\n", "# wren 1\n", "# wren 2\n", "# lark 1\n", "# lark 140\n"]);
}

/// Before crow's next program comes, wren's editor trips and empties wren's file. That is only
/// set aside, but it's the last edit of the song then. crow's old file is none the newer for it.
#[test]
fn what_only_asked_in_between_makes_no_old_file_newer() {
    let (mut three, left, note) = killed_before_it_heard_of_one();
    three.songs[WREN].ask("", false).unwrap().unwrap();
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, &note, &with(&left, "# one\n", "# more\n")));
    all_there(&next, &ALL);
    all_there(&next, &["# more\n"]);
}

/// crow takes out wren's line, and is killed before anybody has heard of that. crow had read it,
/// so it goes. What lark has written since stays, and so does what crow had not heard of.
#[test]
fn a_line_taken_out_just_before_a_kill_goes() {
    let mut three = Three::new(SONG);
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&EVERYBODY);
    says(&mut three.songs[WREN], "# two\n", "# wren\n");
    three.meet(&EVERYBODY);
    let saved = with(&three.songs[CROW].text().replace("# wren\n", ""), "# one\n", "# more\n");
    let note = killed(&mut three.songs[CROW]);
    says(&mut three.songs[LARK], "# wren\n", "# lark\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, &note, &saved));
    all_there(&next, &["# crow\n", "# lark\n", "# more\n"]);
    assert!(!next.text().contains("# wren"), "{}", next.text());
}

/// wren changes something, and crow something else in the same place, or a whole line instead of
/// it. Then crow's program is killed. If wren's had come to crow's file, crow has gone on from there,
/// and crow's comes in. If not, wren was first, and crow's lies beside it for everybody to see, also
/// if both chose some of the same words.
#[test]
fn who_changed_the_same_place_before_a_kill_had_read_it_or_not() {
    let two = [("C4", "E4", "G4"), ("# two", "# x y", "# x z"), ("C4:1 D4", "E4:1 F4", "E4:1 G4")];
    for (place, wrens, crows) in two {
        for had_heard in [false, true] {
            let mut three = Three::new(SONG);
            says(&mut three.songs[CROW], "# one\n", "# crow\n");
            three.meet(&EVERYBODY);
            let mut note = killed(&mut three.songs[CROW]);
            let new = three.songs[WREN].text().replace(place, wrens);
            writes(&mut three.songs[WREN], new);
            if had_heard {
                three.meet(&EVERYBODY);
                note = killed(&mut three.songs[CROW]);
            }
            let left = three.songs[CROW].text().replace(if had_heard { wrens } else { place }, crows);
            let left = with(&left, "# three\n", "# more\n");
            let mut next = three.next("crow.bbbbb");
            let now = next.text().to_string();
            assert!(finds(&mut next, &note, &left));
            let (text, beside) = if had_heard { (&left, 0) } else { (&now, 1) };
            assert_eq!((next.text(), next.aside().len()), (text.as_str(), beside), "{wrens} and {crows}, {had_heard}");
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
    let note = killed(&mut three.songs[CROW]);
    let left = with(&three.songs[CROW].text().replace("F4", "G4"), "# three\n", "# more\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, &note, &left));
    assert_eq!((next.text(), next.aside().len()), (left.as_str(), 0));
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
            let stood = patina::live::hash(left.as_bytes());
            left = with(&left, "# two\n", "# saved\n");
            crow.outside_before(&left, stood).unwrap().unwrap();
        }
        let note = crow.note(None);
        let left = with(&left, "# three\n", "# more\n");
        let mut next = three.next("crow.bbbbb");
        let now = next.text().to_string();
        assert!(now.contains("# last\n") && now.contains("C4:1 G4\n") && now.contains("# wren\n"), "{now}");
        assert!(finds(&mut next, &note, &left));
        assert_eq!(next.text(), with(&now, "# three\n", "# more\n"), "saves again: {saves_again}");
    }
}

/// crow has saved something from a text that nobody else has ever seen, and changed it again since,
/// and everybody has heard that. Then crow's program is killed. The file still says what it did
/// before all that, or the first save, or one of these with a new line. crow has taken nothing back,
/// and only what is new comes in.
#[test]
fn an_old_file_of_theirs_takes_nothing_back_that_they_did_later() {
    for (is_save, is_new) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut three = Three::new(SONG);
        says(&mut three.songs[CROW], "# one\n", "# crow\n");
        says(&mut three.songs[LARK], "# two\n", "# lark\n");
        let crow = &mut three.songs[CROW];
        let stood = crow.save().unwrap().to_string();
        let saved = with(&stood, "# three\n", "# saved\n");
        let before = crow.note(None);
        crow.outside(&saved).unwrap().unwrap();
        let note = if is_save { crow.note(None) } else { before };
        three.meet(&[LARK]);
        three.meet(&EVERYBODY);
        let better = three.songs[CROW].text().replace("# saved\n", "# better\n");
        writes(&mut three.songs[CROW], better);
        says(&mut three.songs[CROW], "# crow\n", "# later\n");
        let mut next = three.next("crow.bbbbb");
        let old = if is_save { saved } else { stood };
        let left = if is_new { with(&old, "# one\n", "# more\n") } else { old };
        let now = next.text().to_string();
        assert!(finds(&mut next, &note, &left), "{is_save} {is_new}");
        let more = if is_new { with(&now, "# one\n", "# more\n") } else { now };
        assert_eq!(next.text(), more, "{is_save} {is_new}");
    }
}

/// crow writes much by hand, and may save something else, and all of it is heard. Then crow's program
/// is killed before it has written the song in the file again, so the file still says what stood
/// there before, or what crow had saved, and by now another line. Nothing of crow's own goes, and
/// that line comes in.
#[test]
fn what_was_heard_and_not_written_down_before_a_kill_stays() {
    for has_saved in [false, true] {
        let mut three = Three::new(SONG);
        three.songs[CROW].save();
        let mut file = SONG.to_string();
        let by_hand: Vec<String> = (1..=40).map(|n| format!("# by hand {n}\n")).collect();
        by_hand.iter().for_each(|line| says(&mut three.songs[CROW], "# one\n", line));
        three.meet(&EVERYBODY);
        if has_saved {
            file = with(&file, "# two\n", "# saved\n");
            three.songs[CROW].outside(&file).unwrap().unwrap();
        }
        let note = three.songs[CROW].note(None);
        says(&mut three.songs[LARK], "# three\n", "# lark\n");
        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &with(&file, "# three\n", "# more\n")));
        all_there(&next, &by_hand.iter().map(String::as_str).collect::<Vec<_>>());
        all_there(&next, &["# lark\n", "# more\n"]);
        all_there(&next, if has_saved { &["# saved\n"][..] } else { &[] });
    }
}

/// crow saves in the file while it gets a new text, so that save stands in the old one. It is
/// heard, or not yet. Then crow saves another line in the new one, and the program is killed. Whoever
/// has the file next finds the old one once more. That is older than the other line, and takes
/// nothing out.
#[test]
fn an_old_file_found_after_a_kill_does_not_know_what_was_saved_later() {
    let nobody_yet = ["crow.bbbbb", "robin.bbbbb"].map(|name| (false, name));
    for (was_heard, name) in nobody_yet.into_iter().chain(nobody_yet.map(|(_, name)| (true, name))) {
        let mut three = Three::new(SONG);
        let crow = &mut three.songs[CROW];
        let stood = crow.save().unwrap().to_string();
        says(crow, "# two\n", "# by hand\n");
        crow.save().unwrap();
        let saved = with(&stood, "# three\n", "# saved\n");
        if was_heard {
            crow.outside_before(&saved, hash(stood.as_bytes())).unwrap().unwrap();
            crow.save().unwrap();
        }
        let later = with(crow.text(), "# one\n", "# later\n");
        crow.outside(&later).unwrap().unwrap();
        let note = crow.note(None);
        let mut next = three.next(name);
        let now = next.text().to_string();
        assert_eq!(next.recall(&note).first(), Some(&hash(later.as_bytes())));
        next.save_anew(std::time::SystemTime::now());
        next.outside_before(&saved, hash(stood.as_bytes())).unwrap();
        let all = if was_heard { now } else { with(&now, "# three\n", "# saved\n") };
        assert_eq!(next.text(), all, "{was_heard} {name}");
    }
}

/// crow and lark change the same line. crow's program hears of lark's, and is killed before
/// anybody has heard of crow's. The next one says it from the note. One of the two stands, the
/// other one lies beside it with the name of who wrote it, and what crow saved since comes in.
#[test]
fn two_changes_of_a_line_meet_though_one_was_never_heard() {
    for (first, second) in [("crow", "lark"), ("lark", "crow")] {
        let mut three = Three::new(SONG);
        let mut alone = Song::join("crow.ccccc");
        let ends = [three.file.connect(), alone.connect()];
        talk(&mut three.file, &mut alone, ends);
        alone.save();
        // (whoever has done something else before comes second)
        let mut file = SONG.to_string();
        if first == "lark" {
            file = with(&file, "# three\n", "# before\n");
            alone.outside(&file).unwrap().unwrap();
        } else {
            says(&mut three.songs[LARK], "# three\n", "# before\n");
        }
        alone.outside(&file.replace("# two\n", "# crow\n")).unwrap().unwrap();
        let new = three.songs[LARK].text().replace("# two\n", "# lark\n");
        writes(&mut three.songs[LARK], new);
        three.meet(&[LARK]);
        let said = three.file.lines(ends[0]).join("\n");
        alone.hear(ends[1], &said).unwrap();
        let left = with(alone.save().unwrap(), "# one\n", "# more\n");
        let note = alone.note(None);

        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &left));
        all_there(&next, &["# before\n", "# more\n", &format!("# {first}\n")]);
        assert!(!next.text().contains(&format!("# {second}\n")), "{}", next.text());
        let aside: Vec<_> = next.aside().into_iter().map(|aside| [aside.who, aside.by]).collect();
        assert_eq!(aside.iter().map(|[who, by]| [called(who), called(by)]).collect::<Vec<_>>(), [[second, first]]);
    }
}

/// Whoever has the song's file is killed when it has heard lark's line, or written one itself, and
/// nobody else has. An editor saves in that file. crow has it next: it can tell what is new there,
/// and brings both. lark is gone too, or tells it later. It's there once.
#[test]
fn whoever_has_the_songs_file_next_brings_what_nobody_else_had_heard() {
    for (is_larks, comes_back) in [(false, false), (true, false), (true, true)] {
        let mut three = Three::new(SONG);
        three.file.save();
        says(&mut three.songs[WREN], "# one\n", "# before\n");
        three.meet(&EVERYBODY);
        three.file.save();
        says(if is_larks { &mut three.songs[LARK] } else { &mut three.file }, "# two\n", "# late\n");
        if is_larks {
            three.meet(&[LARK]);
        }
        let left = with(three.file.save().unwrap(), "# three\n", "# saved\n");
        let note = three.file.note(None);
        let (crow, others) = three.songs.split_first_mut().unwrap();
        assert!(!crow.text().contains("# late\n"));
        crow.leave(three.ends[CROW][1]);
        let stood = crow.recall(&note)[0];
        assert!(matches!(crow.adopt(&left, stood), Adopted::New), "{is_larks}");
        crow.outside(&left).unwrap().unwrap();
        all_there(crow, &["# before\n", "# late\n", "# saved\n"]);
        let who = usize::from(!comes_back);
        others[who].leave(three.ends[who + 1][1]);
        let ends = [crow.connect(), others[who].connect()];
        talk(crow, &mut others[who], ends);
        let all = SONG.replace("# two\n", "# before\n# two\n# late\n") + "# saved\n";
        for song in [&*crow, &others[who]] {
            assert_eq!((song.text(), song.aside().len()), (all.as_str(), 0), "{is_larks} {comes_back}");
        }
    }
}

/// Somebody alone began a new song with the file, bob came, and both are gone. lark still has the
/// song that the file was before, and has it next. What was said in the new song isn't said in that
/// one, where it would land somewhere else. It's in the file, and comes in as it stands there.
#[test]
fn what_was_said_in_a_song_that_began_with_the_file_is_not_said_in_the_one_before() {
    let mut three = Three::new(SONG);
    // (as long as the line after it, so in the new song's places something fits here too)
    says(&mut three.songs[LARK], "# one\n", "# six\n");
    three.meet(&EVERYBODY);
    let text = three.file.save().unwrap().to_string();
    let mut alone = Song::open("file.bbbbb", &text).unwrap();
    alone.began_with(three.file.note(None));
    alone.save();
    let mut bob = Song::join("bob.aaaaa");
    let ends = [alone.connect(), bob.connect()];
    talk(&mut alone, &mut bob, ends);
    let new = with(&text, "# six\n", "# new\n");
    alone.outside(&new).unwrap().unwrap();
    talk(&mut alone, &mut bob, ends);
    let note = alone.note(None);
    assert!(bob.text() == new && note.contains("edit "), "{note}");

    let lark = &mut three.songs[LARK];
    let stood = lark.recall(&note);
    assert_eq!((lark.text(), stood[0]), (text.as_str(), hash(text.as_bytes())));
    assert!(matches!(lark.adopt(&new, stood[0]), Adopted::New));
    lark.outside(&new).unwrap().unwrap();
    assert_eq!((lark.text(), lark.aside().len()), (new.as_str(), 0));
}

/// The song's file was another song before, and only an editor had changed something there. Whoever
/// has it next doesn't know those edits, nor anybody else here. That makes none of its texts one of
/// this song, also if this one began with the last of them.
#[test]
fn a_text_of_the_song_before_is_none_of_this_one() {
    let between = with(SONG, "# one\n", "# between\n");
    let last = with(&between, "# two\n", "# last\n");
    for text in [&SONG.replace("120", "90"), &last] {
        let mut before = Song::open("file.bbbbb", SONG).unwrap();
        before.save();
        before.outside(&between).unwrap().unwrap();
        before.outside(&last).unwrap().unwrap();
        let mut three = Three::new(text);
        three.file.began_with(before.note(None));
        three.file.save();
        let note = three.file.note(None);
        let mut next = three.next("file.ccccc");
        let stood = next.recall(&note);
        assert!(!stood.is_empty() && stood.iter().all(|is| *is == hash(text.as_bytes())), "{text}{note}");
        assert!(!next.remembers(hash(between.as_bytes())), "{text}{note}");
    }
}

/// crow has saved something, before lark was there or after, and only lark has heard of it when
/// crow's program is killed. The next one says it from the note, and lark tells it too, before that
/// or later. Everybody has it once, and what crow saved since.
#[test]
fn what_only_one_had_heard_before_a_kill_is_there_once() {
    for (was_alone, is_lark_first) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut three = Three::new(SONG);
        let mut alone = Song::join("crow.ccccc");
        let ends = [three.file.connect(), alone.connect()];
        talk(&mut three.file, &mut alone, ends);
        alone.save();
        (three.file.leave(ends[0]), alone.leave(ends[1]));
        let file = with(SONG, "# two\n", "# crow\n");
        if was_alone {
            alone.outside(&file).unwrap().unwrap();
        }
        let lark = &mut three.songs[LARK];
        let ends = [lark.connect(), alone.connect()];
        talk(lark, &mut alone, ends);
        if !was_alone {
            alone.outside(&file).unwrap().unwrap();
            talk(lark, &mut alone, ends);
        }
        assert!(lark.text() == file && three.file.text() == SONG);
        let note = alone.note(None);

        if is_lark_first {
            three.meet(&EVERYBODY);
        }
        let mut next = Song::join("crow.bbbbb");
        let ends = [three.file.connect(), next.connect()];
        talk(&mut three.file, &mut next, ends);
        assert!(finds(&mut next, &note, &with(&file, "# one\n", "# more\n")));
        talk(&mut three.file, &mut next, ends);
        three.meet(&EVERYBODY);
        talk(&mut three.file, &mut next, ends);
        for song in three.songs.iter().chain([&three.file, &next]) {
            all_there(song, &["# crow\n", "# more\n"]);
            assert_eq!((song.text(), song.aside().len()), (next.text(), 0), "{was_alone} {is_lark_first}");
        }
    }
}

/// crow saves something, and the program is killed before anybody hears of that. The note tells
/// of an edit that nobody knows, so what stood there before is what crow had read.
#[test]
fn what_only_the_note_knows_comes_in() {
    let mut three = Three::new(SONG);
    let file = with(SONG, "# two\n", "# saved\n");
    let mut alone = Song::join("crow.ccccc");
    let ends = [three.file.connect(), alone.connect()];
    talk(&mut three.file, &mut alone, ends);
    alone.save();
    alone.outside(&file).unwrap().unwrap();
    let note = alone.note(None);
    says(&mut three.songs[LARK], "# three\n", "# lark\n");
    let mut next = three.next("crow.bbbbb");
    assert!(finds(&mut next, &note, &file));
    all_there(&next, &["# saved\n", "# lark\n"]);
}

/// crow has written a line, and the program was killed before anybody heard of it. Others have
/// written the same line meanwhile, in another place or behind another one, or have taken out what
/// crow has taken out too. That looks like something that crow had read later, but it isn't. (In the
/// very same place it's the same line, and there once.)
#[test]
fn who_wrote_the_same_line_elsewhere_before_a_kill_is_heard() {
    let line = "C4:1 D4\n";
    for (n, (crows, larks)) in [
        (with(SONG, "# three\n", line), vec![("# one\n", "# one\nC4:1 D4\n")]),
        (with(SONG, "# three\n", line), vec![("# three\n", "# three\nE4 F4\n"), ("E4 F4\n", "E4 F4\nC4:1 D4\n")]),
        (with(SONG, "# three\n", "# crow\n").replace("# two\n", ""), vec![("# two\n", "")]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut three = Three::new(SONG);
        let note = killed(&mut three.songs[CROW]);
        for (old, new) in larks {
            let new = three.songs[LARK].text().replacen(old, new, 1);
            writes(&mut three.songs[LARK], new);
        }
        let mut next = three.next("crow.bbbbb");
        let before = next.text().to_string();
        assert!(finds(&mut next, &note, &crows), "{n}: set aside");
        let more = [line, "", "# crow\n"][n];
        assert!(next.text().contains(more), "{n}: {}", next.text());
        assert_eq!(next.text().len(), before.len() + more.len(), "{n}: {}", next.text());
    }
}

/// crow's editor reads the file, and then takes a while. Meanwhile lark goes on, and each time that
/// comes into crow's file. Then crow's program is killed, crow's editor saves, and the next one comes.
/// Either it knows that crow had read none of what came since, or it knows that it can't tell.
#[test]
fn who_read_the_file_long_before_a_kill_takes_nothing_out() {
    for since in [0, 5, 31, 100, 300, 1100] {
        for changes in [false, true] {
            let (mut three, mut read) = (Three::new(SONG), String::new());
            for n in 0..20 + since {
                if changes && n > 0 {
                    let new = three.songs[LARK].text().replace(&format!("# at {}\n", n - 1), &format!("# at {n}\n"));
                    writes(&mut three.songs[LARK], new);
                } else {
                    says(&mut three.songs[LARK], "# one\n", &format!("# at {n}\n"));
                }
                three.meet(&EVERYBODY);
                three.songs[CROW].save();
                if n == 19 {
                    read = three.songs[CROW].text().to_string();
                }
            }
            let note = three.songs[CROW].note(None);
            let mut next = three.next("crow.bbbbb");
            let now = next.text().to_string();
            let is_known = finds(&mut next, &note, &with(&read, "# three\n", "# more\n"));
            assert_eq!(is_known, since < 900, "{since}, {changes}");
            let all = if is_known { with(&now, "# three\n", "# more\n") } else { now };
            assert_eq!(next.text(), all, "{since}, {changes}");
        }
    }
}

/// lark's editor reads the file. crow changes a line, and writes a passage that is gone again later,
/// so by now the song is nearly what lark had read. Then lark's program is killed, and lark saves one
/// line more. crow's change stays.
#[test]
fn what_looks_nearly_as_it_did_long_ago_is_not_taken_back() {
    let mut three = Three::new(SONG);
    let comes = |three: &mut Three, new: String| {
        writes(&mut three.songs[CROW], new);
        three.meet(&EVERYBODY);
        three.songs[LARK].save();
    };
    says(&mut three.songs[CROW], "# one\n", "# a\n");
    three.meet(&EVERYBODY);
    three.songs[LARK].save();
    let read = three.songs[LARK].text().to_string();
    let new = read.replace("# a\n", "# b\n");
    comes(&mut three, new.clone());
    for n in (0..20).chain((0..20).rev()) {
        let passage: String = (0..=n).map(|n| format!("E4 F4 # {n}\n")).collect();
        comes(&mut three, new.clone() + &passage);
    }
    comes(&mut three, new.clone());
    let note = three.songs[LARK].note(None);
    let mut next = three.next("lark.bbbbb");
    assert!(finds(&mut next, &note, &with(&read, "# three\n", "# more\n")));
    assert_eq!(next.text(), with(&new, "# three\n", "# more\n"));
}

#[test]
fn measure_a_long_note() {
    for (lines, texts, both) in [(300, 1000, false), (1000, 1000, false), (1000, 1000, true), (8000, 1000, false)] {
        let mut three = Three::new(&(SONG.to_string() + &"C4:1 D4 E4 F4 G4 A4\n".repeat(lines)));
        for n in 0..texts {
            says(&mut three.songs[LARK], "# one\n", &format!("# {n}\n"));
            if both {
                says(&mut three.songs[WREN], "# two\n", &format!("# w {n}\n"));
            }
            three.meet(&EVERYBODY);
            three.songs[CROW].save();
        }
        let t = std::time::Instant::now;
        let began = t();
        let note = three.songs[CROW].note(None);
        let written = began.elapsed();
        let left = with(three.songs[CROW].text(), "# three\n", "# crow\n");
        says(&mut three.songs[LARK], "# one\n", "# last\n");
        let mut next = three.next("crow.bbbbb");
        let began = t();
        let stood = next.recall(&note)[0];
        let recalled = began.elapsed();
        let began = t();
        next.save_anew(std::time::SystemTime::now());
        let anew = began.elapsed();
        let began = t();
        let goes_on = next.goes_on_from(&left, stood);
        let asked = began.elapsed();
        let began = t();
        next.outside_before(&left, stood).unwrap();
        let heard = began.elapsed();
        let began = t();
        let more = with(next.text(), "# two\n", "# late\n");
        next.outside(&more).unwrap();
        println!(
            "error: {lines} lines, {texts} texts, both {both}: note {} bytes {written:?}, recall {recalled:?}, anew {anew:?}, \
             goes_on_from {asked:?} {goes_on}, before {heard:?}, first save {:?}",
            note.len(),
            began.elapsed()
        );
    }
}
