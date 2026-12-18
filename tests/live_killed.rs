//! Somebody's program is killed, and the next one of that name finds what it left in its
//! file. Nobody's work is taken back by that, and what was saved there comes in.

use patina::hand::Splice;
use patina::live::Song;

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
    let stood = next.recall(note).first().copied();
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

/// Two change the same note, or the same line, and crow's program is killed before crow's file
/// has wren's. wren was first, and that stays. If crow's change was heard before the kill it's
/// in the song like any other, and otherwise the next one is told.
#[test]
fn who_changed_the_same_place_takes_nothing_back() {
    for (old, crows, wrens) in [("C4", "E4", "G4"), ("# two", "# crow", "# wren")] {
        for was_heard in [false, true] {
            let mut three = Three::new(SONG);
            says(&mut three.songs[CROW], "# one\n", "# first\n");
            three.meet(&EVERYBODY);
            let left = three.songs[CROW].text().replacen(old, crows, 1);
            if was_heard {
                writes(&mut three.songs[CROW], left.clone());
            }
            let note = killed(&mut three.songs[CROW]);
            let new = three.songs[WREN].text().replacen(old, wrens, 1);
            writes(&mut three.songs[WREN], new);
            let mut next = three.next("crow.bbbbb");
            let now = next.text().to_string();
            assert!(finds(&mut next, &note, &left));
            assert_eq!(next.text(), now, "{old} {was_heard}");
            assert_eq!(next.aside().len(), 1, "{old} {was_heard}: {:?}", next.aside());
        }
    }
}

/// crow writes by hand, and may save something else, and all of it is heard. Then crow's program
/// is killed before it has written the song in the file again, so the file still says what stood
/// there before, or what crow had saved, and by now another line. Nothing of crow's own goes, and
/// that line comes in.
#[test]
fn what_was_heard_and_not_written_down_before_a_kill_stays() {
    for has_saved in [false, true] {
        let mut three = Three::new(SONG);
        three.songs[CROW].save();
        let mut file = SONG.to_string();
        says(&mut three.songs[CROW], "# one\n", "# by hand\n");
        three.meet(&EVERYBODY);
        if has_saved {
            file = with(&file, "# two\n", "# saved\n");
            three.songs[CROW].outside(&file).unwrap().unwrap();
        }
        let note = three.songs[CROW].note(None);
        says(&mut three.songs[LARK], "# three\n", "# lark\n");
        let mut next = three.next("crow.bbbbb");
        assert!(finds(&mut next, &note, &with(&file, "# three\n", "# more\n")));
        all_there(&next, &["# by hand\n", "# lark\n", "# more\n"]);
        all_there(&next, if has_saved { &["# saved\n"][..] } else { &[] });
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

#[test]
fn how_long_after_a_kill() {
    let mut said = String::new();
    for (lines, edits) in [(300, 400), (4000, 400), (4000, 3000)] {
        let long: String = (0..lines).map(|n| format!("C4:1 D4 E4 F4 # {n} la la la la la la la la la la\n")).collect();
        let mut three = Three::new(&(SONG.to_string() + &long));
        let mut note = String::new();
        for n in 0..edits {
            let who = n % 3;
            says(&mut three.songs[who], &format!("# {} la la", (n * 7) % lines), &format!(" new {n}"));
            if n + 40 > edits {
                three.meet(&EVERYBODY);
                let since = std::time::Instant::now();
                note = killed(&mut three.songs[CROW]);
                if n + 1 == edits {
                    said += &format!("note of {} bytes: {:?}; ", note.len(), since.elapsed());
                }
            }
        }
        let saved = with(three.songs[CROW].text(), "# one\n", "# more\n");
        for n in 0..12 {
            says(&mut three.songs[1 + n % 2], "# two\n", &format!("# late {n}\n"));
        }
        let mut next = three.next("crow.bbbbb");
        let since = std::time::Instant::now();
        let stood = next.recall(&note)[0];
        said += &format!("{} kB, {edits} edits, recall: {:?}; ", saved.len() / 1000, since.elapsed());
        next.save().unwrap();
        let since = std::time::Instant::now();
        next.outside_before(&saved, stood).unwrap().unwrap();
        said += &format!("outside_before: {:?}\n", since.elapsed());
        all_there(&next, &["# more\n", "# late 0\n", "# late 11\n"]);
    }
    panic!("{said}");
}
