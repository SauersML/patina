//! Every order in which a song, its file and those who have it open can do what
//! they do. Nothing here is left to chance: each order is written down, or all of
//! them are gone through one after the other.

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
    all_there(&crow, &["# lark\n", "# crow\n"]);
    assert_eq!(written, with(SONG, "# one\n", "# lark\n"));

    let mut next = Song::join("file.bbbbb");
    Way::between(&mut next, &mut crow).arrive(&mut next, &mut crow);
    assert_eq!(next.text(), crow.text());
    assert!(crow.has_said(&written), "so the next one knows that it is only behind");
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
