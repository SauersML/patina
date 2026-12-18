//! A song's file changes hands or is made anew, and whoever saves there has read what stood
//! there before. Nobody's line is taken out by that. (Every order of the steps at the file
//! itself is in house/orders.rs.)

use super::journal::{Line, Stood};
use super::{hash, Saved, Song};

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
/// Gives back that one, which knows what the first has written down, and what the file says.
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
    let mut lines = file.said_since(0);
    let stood = Stood { is: hash(written.as_bytes()), when: 1 };
    lines.extend([Line::By("k3f9a7".into()), Line::Came { version: file.version(), number: 1, stood, seen: 1 }]);
    says(&mut crow, "# two\n", "# crow\n");
    to_crow.set_out(&mut file, &mut crow);
    let larks = std::mem::take(&mut to_crow.to[1]).join("\n");
    crow.hear(to_crow.ends[1], &larks).unwrap();
    crow.leave(to_crow.ends[1]);
    all_there(&crow, &["# lark\n", "# crow\n"]);
    assert_eq!(written, with(SONG, "# one\n", "# lark\n"));

    let mut next = Song::recalled("file.bbbbb", lines).unwrap().0;
    assert_eq!(next.text(), written);
    Way::between(&mut next, &mut crow).arrive(&mut next, &mut crow);
    assert_eq!(next.text(), crow.text());
    (next, written)
}

/// Somebody has read the file while nobody had it, and saves it later.
#[test]
fn who_read_the_file_before_it_changed_hands_takes_nothing_out() {
    let (mut next, written) = the_file_changes_hands();
    next.stands(written.clone());
    next.save().unwrap();
    next.outside(&with(&written, "# three\n", "# editor\n")).unwrap();
    all_there(&next, &["# crow\n", "# lark\n", "# editor\n"]);
}

/// Somebody has saved it before the next one looks.
#[test]
fn who_saved_the_file_before_it_changed_hands_takes_nothing_out() {
    let (mut next, written) = the_file_changes_hands();
    next.takes(&with(&written, "# three\n", "# editor\n"), Saved { when: 2, cut: true, ..Saved::default() }).unwrap();
    all_there(&next, &["# crow\n", "# lark\n", "# editor\n"]);
}

/// Somebody's own file has gone with them. They come back, a new one is there, and an
/// editor saves what it had read in the old one.
#[test]
fn who_had_the_old_file_open_takes_nothing_out_of_the_new_one() {
    let mut song = Song::open("crow.aaaaa", SONG).unwrap();
    says(&mut song, "# one\n", "# crow\n");
    let mut own = Song::join("lark.bbbbb");
    Way::between(&mut song, &mut own).arrive(&mut song, &mut own);
    own.may_have_come(..);
    own.save().unwrap();
    own.outside(&with(SONG, "# three\n", "# editor\n")).unwrap();
    all_there(&own, &["# crow\n", "# editor\n"]);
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
    song.outside_before(&with(SONG, "# three\n", "# editor\n"), 1).unwrap();
    song.outside(&with(&read, "# three\n", "# again\n")).unwrap();
    all_there(&song, &["# crow\n", "# lark\n", "# editor\n", "# again\n"]);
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
/// they had read before lark's line came, with one line more: there, or in the old file.
#[test]
fn who_empties_the_file_and_writes_later_takes_nothing_out() {
    for in_the_old_one in [false, true] {
        let mut song = others_write("# one\n", "# one\n# lark\n");
        song.ask("").unwrap().unwrap();
        song.save().unwrap();
        let text = with(SONG, "# three\n", "# editor\n");
        let made = if in_the_old_one { song.outside_before(&text, 2) } else { song.outside(&text) };
        made.unwrap().unwrap();
        all_there(&song, &["# lark\n", "# editor\n"]);
    }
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
