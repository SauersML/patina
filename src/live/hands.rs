//! A song's file changes hands, and whoever saves there has read what stood there
//! before. Nobody's line is taken out by that. (Every order of the steps at the
//! file itself is in house/orders.rs.)

use super::{hash, Song};

const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\n# one\n# two\n# three\n";

/// This text, and one line more after that one.
fn with(text: &str, after: &str, line: &str) -> String {
    assert!(text.contains(after), "{after:?} is not in {text:?}");
    text.replace(after, &format!("{after}{line}"))
}

/// Somebody writes a line there.
fn says(song: &mut Song, after: &str, line: &str) {
    let text = song.text().to_string();
    let splice = crate::hand::Splice { at: 0, new: with(&text, after, line), old: text };
    song.edit(song.version(), &[splice]).unwrap().unwrap();
}

/// A way between two of them, and what is still on it.
struct Way {
    ends: [usize; 2],
    to: [Vec<String>; 2],
}

impl Way {
    fn between(a: &mut Song, b: &mut Song) -> Self {
        Self { ends: [a.connect(), b.connect()], to: Default::default() }
    }

    /// What they have said is on its way.
    fn set_out(&mut self, a: &mut Song, b: &mut Song) {
        self.to[1].extend(a.lines(self.ends[0]));
        self.to[0].extend(b.lines(self.ends[1]));
    }

    /// It arrives, until nobody has anything to say.
    fn arrive(&mut self, a: &mut Song, b: &mut Song) {
        loop {
            self.set_out(a, b);
            if self.to.iter().all(Vec::is_empty) {
                return;
            }
            let [to_a, to_b] = std::mem::take(&mut self.to);
            a.hear(self.ends[0], &to_a.join("\n")).unwrap();
            b.hear(self.ends[1], &to_b.join("\n")).unwrap();
        }
    }
}

fn all_there(song: &Song, lines: &[&str]) {
    let lost: Vec<_> = lines.iter().filter(|line| song.text().matches(**line).count() != 1).collect();
    assert!(lost.is_empty(), "not there once: {lost:?} in\n{}\nset aside: {:?}", song.text(), song.aside());
}

/// 1. lark's line comes to the one that has the file, and is written there.
/// 2. crow writes one before it has heard of that. In everyone's order it is the
///    first of the two: they count the same, and then the name decides.
/// 3. The one that has the file goes, without crow's line. crow's place is next.
///
/// So the file says what the song did in no version that the next one hears of.
/// Gives back that one, and what the file says.
fn the_file_changes_hands() -> (Song, String) {
    let mut file = Song::open("file.aaaaa", SONG).unwrap();
    let (mut lark, mut crow) = (Song::join("lark.aaaaa"), Song::join("crow.aaaaa"));
    let mut to_lark = Way::between(&mut file, &mut lark);
    to_lark.arrive(&mut file, &mut lark);
    let mut to_crow = Way::between(&mut file, &mut crow);
    to_crow.arrive(&mut file, &mut crow);
    to_lark.arrive(&mut file, &mut lark);

    says(&mut lark, "# one\n", "# lark\n");
    to_lark.arrive(&mut file, &mut lark);
    let written = file.save().unwrap().to_string();
    says(&mut crow, "# two\n", "# crow\n");
    to_crow.set_out(&mut file, &mut crow);
    let larks = std::mem::take(&mut to_crow.to[1]).join("\n");
    crow.hear(to_crow.ends[1], &larks).unwrap();
    crow.leave(to_crow.ends[1]);
    let known = crow.known();
    all_there(&crow, &["# lark\n", "# crow\n"]);
    assert_eq!(written, with(SONG, "# one\n", "# lark\n"));

    let mut next = Song::join("file.bbbbb");
    Way::between(&mut next, &mut crow).arrive(&mut next, &mut crow);
    assert_eq!(next.text(), crow.text());
    next.take_over(&known);
    assert!(next.has_said(&written), "it is only behind");
    (next, written)
}

/// Somebody has read the file while nobody had it, and saves it later.
#[test]
fn who_read_the_file_before_it_changed_hands_takes_nothing_out() {
    let (mut next, written) = the_file_changes_hands();
    next.is_behind(&written);
    next.save().unwrap();
    next.outside(&with(&written, "# three\n", "# editor\n")).unwrap();
    all_there(&next, &["# crow\n", "# lark\n", "# editor\n"]);
}

/// Somebody has saved it before the next one looks.
#[test]
fn who_saved_the_file_before_it_changed_hands_takes_nothing_out() {
    let (mut next, written) = the_file_changes_hands();
    let saved = with(&written, "# three\n", "# editor\n");
    assert!(next.adopt(&saved));
    next.outside(&saved).unwrap();
    all_there(&next, &["# crow\n", "# lark\n", "# editor\n"]);
}

/// 1. An editor opens the file. crow's line is written there: a new file.
/// 2. The editor writes in the old one, and then reads the new one.
/// 3. lark's line is written there.
/// 4. The editor saves what it has read, with one line more.
#[test]
fn who_saves_twice_while_others_write_takes_nothing_out() {
    let mut song = Song::open("file.aaaaa", SONG).unwrap();
    says(&mut song, "# one\n", "# crow\n");
    let read = song.save().unwrap().to_string();
    says(&mut song, "# two\n", "# lark\n");
    song.save().unwrap();
    song.outside_before(&with(SONG, "# three\n", "# editor\n"), hash(SONG.as_bytes())).unwrap();
    song.outside(&with(&read, "# three\n", "# again\n")).unwrap();
    all_there(&song, &["# crow\n", "# lark\n", "# editor\n", "# again\n"]);
}

/// The one that has the file finds what an editor has saved there, tells lark, and is
/// killed. crow's place is next, and there it's heard from lark only.
#[test]
fn what_only_somebody_else_has_heard_from_the_file_is_not_new_there() {
    let mut file = Song::open("file.aaaaa", SONG).unwrap();
    let (mut lark, mut crow) = (Song::join("lark.aaaaa"), Song::join("crow.aaaaa"));
    let mut to_lark = Way::between(&mut file, &mut lark);
    to_lark.arrive(&mut file, &mut lark);
    let mut to_crow = Way::between(&mut file, &mut crow);
    to_crow.arrive(&mut file, &mut crow);
    to_lark.arrive(&mut file, &mut lark);

    says(&mut lark, "# one\n", "# lark\n");
    to_lark.arrive(&mut file, &mut lark);
    to_crow.arrive(&mut file, &mut crow);
    let saved = with(SONG, "# three\n", "# editor\n");
    file.outside(&saved).unwrap().unwrap();
    to_lark.arrive(&mut file, &mut lark);
    lark.leave(to_lark.ends[1]);
    crow.leave(to_crow.ends[1]);

    let mut next = Song::join("file.bbbbb");
    Way::between(&mut next, &mut crow).arrive(&mut next, &mut crow);
    Way::between(&mut next, &mut lark).arrive(&mut next, &mut lark);
    next.take_over(&crow.known());
    assert!(next.has_said(&saved), "it is only behind");
    next.is_behind(&saved);
    all_there(&next, &["# lark\n", "# editor\n"]);
}

/// Three who have the song open, and whoever has the file.
struct Three {
    file: Song,
    songs: [Song; 3],
    ways: Vec<Way>,
}

const CROW: usize = 0;
const LARK: usize = 1;
const WREN: usize = 2;

impl Three {
    fn new() -> Self {
        let mut file = Song::open("file.aaaaa", SONG).unwrap();
        let mut songs = ["crow.aaaaa", "lark.aaaaa", "wren.aaaaa"].map(Song::join);
        let ways = songs.iter_mut().map(|song| Way::between(&mut file, song)).collect();
        let mut three = Self { file, songs, ways };
        three.meet(&[CROW, LARK, WREN]);
        three
    }

    /// These hear everything that has come to the file, and the file hears them.
    fn meet(&mut self, who: &[usize]) {
        for i in [who, who].concat() {
            self.ways[i].arrive(&mut self.file, &mut self.songs[i]);
        }
    }

    /// All of them have met, and somebody has come who has heard everything from the file. A
    /// new file of theirs says the song.
    fn next(mut self, name: &str) -> Song {
        self.meet(&[CROW, LARK, WREN]);
        let mut next = Song::join(name);
        Way::between(&mut self.file, &mut next).arrive(&mut self.file, &mut next);
        assert_eq!(next.text(), self.file.text());
        next.save_anew();
        next
    }
}

/// 1. crow writes a line, and everybody hears it.
/// 2. wren changes a note and writes a line. In everyone's order that comes before most of
///    lark's, but it's long on its way.
/// 3. lark writes five lines, and crow hears them.
/// 4. crow's program is killed, and only then wren's edit arrives.
///
/// So crow's file says what the song did in no version. Gives back the next one that is
/// called crow, and what that file says.
fn killed_before_it_heard_of_one() -> (Song, String) {
    let mut three = Three::new();
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    three.meet(&[CROW, LARK, WREN]);
    let wren = &mut three.songs[WREN];
    let text = wren.text().to_string();
    let new = with(&text, "# two\n", "# wren\n").replace("C4", "E4");
    let splice = crate::hand::Splice { at: 0, old: text, new };
    wren.edit(wren.version(), &[splice]).unwrap().unwrap();
    for n in 1..=5 {
        says(&mut three.songs[LARK], "# three\n", &format!("# lark {n}\n"));
    }
    three.meet(&[LARK, CROW]);
    let left = three.songs[CROW].text().to_string();
    let next = three.next("crow.bbbbb");
    assert!(left.contains("# lark 5\n") && !left.contains("# wren\n") && next.text().contains("# wren\n"));
    assert!(!next.has_said(&left), "the song has said that");
    (next, left)
}

const ALL: [&str; 8] =
    ["E4:1 D4\n", "# crow\n", "# wren\n", "# lark 1\n", "# lark 2\n", "# lark 3\n", "# lark 4\n", "# lark 5\n"];

/// What crow's file says is nothing new, so the next one changes nothing. An editor that has
/// it open since before the kill saves it with one line more: only that comes in.
#[test]
fn who_was_killed_before_it_heard_of_an_edit_does_not_take_it_back() {
    let (mut next, left) = killed_before_it_heard_of_one();
    let now = next.text().to_string();
    let read = next.read_by("crow", &left).unwrap();
    assert_eq!(read, hash(left.as_bytes()));
    assert_eq!(next.outside_before(&left, read), Ok(None));
    assert_eq!(next.text(), now);
    next.outside(&with(&left, "# one\n", "# more\n")).unwrap().unwrap();
    all_there(&next, &ALL);
    all_there(&next, &["# more\n"]);
}

/// crow has saved something just before the kill, and nobody has heard of it. It comes in,
/// and nothing else changes. If it's the note that wren has changed too, wren was first.
#[test]
fn what_was_saved_just_before_a_kill_comes_in_and_takes_nothing_back() {
    let (_, left) = killed_before_it_heard_of_one();
    let line = with(&left, "# one\n", "# more\n");
    for (saved, more, aside) in [(line, &["# more\n"][..], 0), (left.replace("C4", "G4"), &[][..], 1)] {
        let (mut next, _) = killed_before_it_heard_of_one();
        let read = next.read_by("crow", &saved).unwrap();
        assert_eq!(read, hash(left.as_bytes()));
        next.outside_before(&saved, read).unwrap().unwrap();
        all_there(&next, &ALL);
        all_there(&next, more);
        assert_eq!(next.aside().len(), aside, "{:?}", next.aside());
    }
}

/// All of them write at once, wren's is the last in everyone's order, and wren's program is
/// killed before it has heard of the others. Having written the last one says nothing about
/// what wren had read.
#[test]
fn who_was_killed_after_the_last_edit_had_not_read_the_others() {
    let mut three = Three::new();
    says(&mut three.songs[CROW], "# one\n", "# crow\n");
    says(&mut three.songs[LARK], "# two\n", "# lark\n");
    says(&mut three.songs[WREN], "# three\n", "# wren\n");
    let left = three.songs[WREN].text().to_string();
    let mut next = three.next("wren.bbbbb");
    let read = next.read_by("wren", &left).unwrap();
    assert_eq!(next.outside_before(&left, read), Ok(None));
    all_there(&next, &["# crow\n", "# lark\n", "# wren\n"]);
}

/// crow has changed wren's line, so crow had read it. Then crow takes it out and is killed.
/// It goes, but lark's stays, for crow hadn't heard of that one.
#[test]
fn what_somebody_had_changed_they_can_take_out_before_a_kill() {
    let mut three = Three::new();
    says(&mut three.songs[WREN], "# two\n", "# wren\n");
    three.meet(&[CROW, LARK, WREN]);
    says(&mut three.songs[CROW], "# wren", " and crow");
    three.meet(&[CROW, WREN]);
    let left = three.songs[CROW].text().to_string();
    says(&mut three.songs[LARK], "# three\n", "# lark\n");
    let mut next = three.next("crow.bbbbb");
    let saved = with(&left.replace("# wren and crow\n", ""), "# one\n", "# more\n");
    let read = next.read_by("crow", &saved).unwrap();
    assert_eq!(read, hash(left.as_bytes()));
    next.outside_before(&saved, read).unwrap().unwrap();
    assert_eq!(next.text(), with(&saved, "# three\n", "# lark\n"));
}

/// moth has never changed anything. If its old file says nothing new there is nothing to
/// find out, and otherwise nobody can tell what moth had read.
#[test]
fn who_has_changed_nothing_is_only_known_by_what_the_song_has() {
    let (mut next, left) = killed_before_it_heard_of_one();
    assert_eq!(next.read_by("moth", &left), Some(hash(left.as_bytes())));
    assert_eq!(next.read_by("moth", &with(&left, "# one\n", "# moth\n")), None);
}

/// crow has worked alone, and lark has written 140 lines meanwhile. They meet, and crow's
/// program is killed before anything of that is in crow's file. It lacks more than anybody
/// goes back to, so nobody can tell. (It's set aside then, and nothing of lark's goes.)
#[test]
fn what_is_older_than_anybody_goes_back_to_is_not_guessed() {
    let mut three = Three::new();
    for n in 1..=140 {
        says(&mut three.songs[LARK], "# three\n", &format!("# lark {n}\n"));
    }
    let mut alone = Song::open("crow.ccccc", SONG).unwrap();
    says(&mut alone, "# one\n", "# crow\n");
    let left = alone.text().to_string();
    three.meet(&[LARK]);
    Way::between(&mut three.file, &mut alone).arrive(&mut three.file, &mut alone);
    let mut next = three.next("crow.bbbbb");
    all_there(&next, &["# crow\n", "# lark 1\n", "# lark 140\n"]);
    for saved in [with(&left, "# two\n", "# more\n"), left] {
        assert_eq!(next.read_by("crow", &saved), None);
    }
}

/// Somebody's own file has gone with them. They come back, a new one is there, and an
/// editor saves what it had read in the old one.
#[test]
fn who_had_the_old_file_open_takes_nothing_out_of_the_new_one() {
    let mut song = Song::open("crow.aaaaa", SONG).unwrap();
    says(&mut song, "# one\n", "# crow\n");
    let mut own = Song::join("lark.bbbbb");
    Way::between(&mut song, &mut own).arrive(&mut song, &mut own);
    own.save_anew();
    own.outside(&with(SONG, "# three\n", "# editor\n")).unwrap();
    all_there(&own, &["# crow\n", "# editor\n"]);
}

/// The song's file with somebody else in the song, who changes `old` to `new` there. It's
/// written, and the file says it.
fn others_write(old: &str, new: &str) -> Song {
    let (mut song, mut lark) = (Song::open("file.aaaaa", SONG).unwrap(), Song::join("lark.aaaaa"));
    let mut way = Way::between(&mut song, &mut lark);
    way.arrive(&mut song, &mut lark);
    let splice = crate::hand::Splice { at: 0, old: SONG.to_string(), new: SONG.replace(old, new) };
    lark.edit(lark.version(), &[splice]).unwrap().unwrap();
    way.arrive(&mut song, &mut lark);
    song.save().unwrap();
    song
}

/// Two have nothing but the file open. One of them has read it before lark's line came,
/// and saves after the other one, who had it.
#[test]
fn of_two_in_the_file_neither_takes_out_what_it_has_not_read() {
    let mut song = others_write("# one\n", "# one\n# lark\n");
    let read = song.text().to_string();
    song.outside(&with(&read, "# two\n", "# first\n")).unwrap();
    song.outside(&with(SONG, "# three\n", "# second\n")).unwrap();
    all_there(&song, &["# lark\n", "# second\n"]);

    // What came from the file can be taken out there again, whoever put it in
    song.save().unwrap();
    song.outside(&read).unwrap().unwrap();
    assert_eq!(song.text(), read);
}

/// The same within one line. The second one changes the note that the first one has
/// changed too, and lark's stays.
#[test]
fn of_two_in_one_line_neither_takes_back_what_it_has_not_read() {
    let mut song = others_write("C4:1 D4", "E4:1 D4");
    song.outside(&SONG.replace("C4:1 D4", "E4:1 F4")).unwrap().unwrap();
    song.outside(&SONG.replace("C4:1 D4", "C4:1 A4")).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (&SONG.replace("C4:1 D4", "E4:1 A4")[..], 0));
}

/// The file is emptied, and the song comes back into it. Later whoever did that writes what
/// they had read before lark's line came, with one line more.
#[test]
fn who_empties_the_file_and_writes_later_takes_nothing_out() {
    let mut song = others_write("# one\n", "# one\n# lark\n");
    song.ask("", false).unwrap().unwrap();
    song.save().unwrap();
    song.outside(&with(SONG, "# three\n", "# editor\n")).unwrap().unwrap();
    all_there(&song, &["# lark\n", "# editor\n"]);
}

/// But whoever has read lark's line and saved something else can take it out then. That
/// isn't an old text with the other change in it: nobody ever had one like that.
#[test]
fn what_was_read_can_be_taken_out_after_another_save() {
    for more in ["# more\n", "# a few words more than lark's\n", "#\n"] {
        for is_written in [false, true] {
            let mut song = others_write("# one\n", "# one\n# lark\n");
            let text = with(song.text(), "# two\n", more);
            song.outside(&text).unwrap().unwrap();
            if is_written {
                song.save();
            }
            let without = text.replace("# lark\n", "");
            song.outside(&without).unwrap().unwrap();
            assert_eq!(song.text(), without, "{more:?}");
            // And with one more change in the same save
            let again = without.replace("# three\n", "# lark\n# three\n");
            song.outside(&again).unwrap().unwrap();
            assert_eq!(song.text(), again, "{more:?}");
        }
    }
}

/// Two change the same note, and lark's has only just come into the file when the other one
/// is saved there. So they hadn't read it: lark's stands, and theirs lies beside it. If it
/// has stood there for a while they had, and theirs takes its place.
#[test]
fn who_saves_the_same_note_at_once_has_not_read_the_new_one() {
    for (new, says, aside) in [(2, "E4", 1), (usize::MAX, "G4", 0)] {
        let mut song = Song::open("file.aaaaa", SONG).unwrap();
        let splice = crate::hand::Splice { at: 0, old: SONG.to_string(), new: SONG.replace("C4", "E4") };
        song.edit(song.version(), &[splice]).unwrap().unwrap();
        song.save().unwrap();
        song.is_new_from(new);
        song.outside(&SONG.replace("C4", "G4")).unwrap();
        assert_eq!((song.text(), song.aside().len()), (&SONG.replace("C4", says)[..], aside));
    }
}
