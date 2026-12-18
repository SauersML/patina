//! Somebody's program is killed, and the next one of that name has what was written down and the
//! file, where an editor may have saved something since. Nobody's work is taken back by that,
//! however much others have done meanwhile, and what was saved there comes in once.

use super::journal::{Book, Stood};
use super::{called, hash, Saved, Song};
use crate::hand::Splice;
use std::path::PathBuf;

const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\n# one\n# two\n# three\n";
const CROW: usize = 0;
const LARK: usize = 1;
const WREN: usize = 2;
const MORE: (&str, &str) = ("# three\n", "# three\n# more\n");

/// This text with one place changed that is there.
fn with(text: &str, (old, new): (&str, &str)) -> String {
    assert!(text.contains(old), "{old:?} is not in {text:?}");
    text.replacen(old, new, 1)
}

fn there_once<'a>(song: &Song, lines: impl IntoIterator<Item = &'a str>) {
    let lost: Vec<_> = lines.into_iter().filter(|line| song.text().matches(line).count() != 1).collect();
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

/// Three who have the song open, and whoever has the song's file. crow has a file of its own too,
/// and what happens there is written down.
struct Table {
    file: Song,
    songs: Vec<Song>,
    ends: Vec<[usize; 2]>,
    book: Book,
    crows: PathBuf,
    folder: PathBuf,
    /// So many programs crow has had.
    programs: usize,
    clock: u64,
}

impl Table {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("patina-killed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut table = Self {
            file: Song::open("file.aaaaa", SONG).unwrap(),
            songs: ["crow.a", "lark.a", "wren.a"].map(Song::join).into(),
            ends: Vec::new(),
            book: Book::default(),
            crows: folder.join("x.crow.song"),
            folder,
            programs: 0,
            clock: 1,
        };
        for song in &mut table.songs {
            table.ends.push([table.file.connect(), song.connect()]);
        }
        table.open();
        table.meet(&[CROW, LARK, WREN]);
        table.writes();
        table
    }

    /// These hear everything that has come to the file, and the file hears them.
    fn meet(&mut self, who: &[usize]) {
        for i in [who, who].concat() {
            talk(&mut self.file, &mut self.songs[i], self.ends[i]);
        }
        self.write_down();
    }

    /// Somebody changes this in the song.
    fn does(&mut self, who: usize, what: (&str, &str)) {
        let song = &mut self.songs[who];
        let splice = Splice { at: 0, old: song.text().to_string(), new: with(song.text(), what) };
        song.edit(song.version(), &[splice]).unwrap().unwrap();
        self.write_down();
    }

    fn write_down(&mut self) {
        if !self.songs[CROW].text().is_empty() {
            self.book.record(&self.songs[CROW]);
            self.book.flush();
            assert_eq!(self.book.why, None);
        }
    }

    /// The song stands in crow's file as it is now. This is what it says.
    fn writes(&mut self) -> String {
        let song = &mut self.songs[CROW];
        song.save();
        self.clock += 1000;
        let stood = Stood { is: hash(song.text().as_bytes()), when: self.clock };
        self.book.came(song, song.version(), stood, self.clock);
        let says = song.text().to_string();
        self.write_down();
        says
    }

    /// Somebody has saved this in crow's file, or where it lay before the text with this number came.
    fn saves(&mut self, says: &str, aside: Option<u64>) {
        self.clock += 1000;
        let song = &mut self.songs[CROW];
        let stood = Stood { is: hash(says.as_bytes()), when: self.clock };
        let last = self.book.known.last.as_ref().unwrap().1.is;
        if aside.is_none() && last == stood.is {
            return song.stands(says.to_string());
        }
        let took = song.takes(says, Saved { when: self.clock, aside, cut: true, ..Saved::default() }).unwrap();
        self.book.read(song, stood, None, &took, says);
        self.write_down();
    }

    /// crow's program is gone from one moment to the next.
    fn kill(&mut self) {
        (self.book, self.songs[CROW]) = (Book::default(), Song::join("nobody.a"));
        self.file.leave(self.ends[CROW][0]);
    }

    /// The next one reads what is written down.
    fn open(&mut self) {
        self.programs += 1;
        (self.songs[CROW], self.book) = Book::open(&format!("crow.{}", self.programs), &self.crows);
        self.book.begin(&mut self.songs[CROW], &format!("k3f9a{}", self.programs));
        self.ends[CROW] = [self.file.connect(), self.songs[CROW].connect()];
    }

    /// The next one finds this in its file, and then hears the others. Gives back what they all say.
    fn next(&mut self, says: &str) -> String {
        self.open();
        self.saves(says, None);
        self.meet(&[CROW, LARK, WREN]);
        self.meet(&[CROW, LARK, WREN]);
        self.same()
    }

    fn same(&self) -> String {
        let all: Vec<_> = self.songs.iter().map(|song| (song.text(), song.aside().len())).collect();
        assert!(all.iter().all(|it| *it == (self.file.text(), self.file.aside().len())), "{all:?}");
        self.file.text().to_string()
    }

    fn clear(self) {
        let file = super::journal::of(&self.crows).unwrap();
        drop(self.book);
        std::fs::remove_file(file.with_extension("patina-lock")).unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(&self.folder).unwrap();
    }
}

type Does<'a> = &'a [(usize, (&'a str, &'a str))];

/// Everybody hears of what is done before. Then crow's program is killed, and others do something
/// that it never hears of. Its file says what it had read, with something changed there, and just
/// that comes into the song.
#[test]
fn only_what_was_saved_there_is_new() {
    const CROWS: (usize, (&str, &str)) = (CROW, ("# one\n", "# one\n# crow\n"));
    let rows: [(Does, Does, &[(&str, &str)]); 9] = [
        // two take the same line out, or one of them writes something else there
        (&[CROWS], &[(LARK, ("# two\n", "")), (WREN, ("# two\n", ""))], &[MORE]),
        (&[CROWS], &[(LARK, ("# two\n", "")), (WREN, ("# two\n", "# wren\n"))], &[MORE]),
        // a line that crow had read is taken out since, or changed
        (
            &[CROWS, (LARK, ("# two\n", "# two\n# lark\n"))],
            &[(WREN, ("# lark\n", "")), (LARK, ("# one\n", "# one\n# later\n"))],
            &[MORE],
        ),
        (
            &[CROWS, (LARK, ("# two\n", "# two\n# lark\n"))],
            &[(WREN, ("# lark\n", "# wren\n")), (LARK, ("# one\n", "# one\n# later\n"))],
            &[MORE],
        ),
        // it stands where another one had gone before
        (
            &[
                (LARK, ("# two\n", "# two\n# gone\n")),
                (WREN, ("# gone\n", "")),
                (LARK, ("# two\n", "# two\n# lark\n")),
            ],
            &[(WREN, ("# lark\n", "# wren\n"))],
            &[MORE],
        ),
        // crow takes out what it had read, also what it had changed before
        (
            &[CROWS, (WREN, ("# two\n", "# two\n# wren\n"))],
            &[(LARK, ("# wren\n", "# wren\n# lark\n"))],
            &[("# wren\n", ""), MORE],
        ),
        (
            &[(WREN, ("# two\n", "# two\n# wren\n")), (CROW, ("# wren", "# wren and crow"))],
            &[(LARK, ("# one\n", "# one\n# lark\n"))],
            &[("# wren and crow\n", ""), MORE],
        ),
        // crow goes on from somebody's new notes
        (
            &[(WREN, ("C4:1 D4", "E4:1 F4")), (CROW, ("E4", "A4"))],
            &[(LARK, ("# one\n", "# one\n# lark\n"))],
            &[("F4", "G4"), MORE],
        ),
        // and nothing was saved
        (&[CROWS], &[(LARK, ("# two\n", "# lark\n"))], &[]),
    ];
    for (n, (before, after, saved)) in rows.into_iter().enumerate() {
        let mut table = Table::new("rows");
        for (who, what) in before {
            table.does(*who, *what);
            table.meet(&[CROW, LARK, WREN]);
        }
        let saves = |text: String| saved.iter().fold(text, |text, what| with(&text, *what));
        let left = saves(table.writes());
        table.kill();
        after.iter().for_each(|(who, what)| table.does(*who, *what));
        table.meet(&[LARK, WREN]);
        table.meet(&[LARK, WREN]);
        let (now, aside) = (table.file.text().to_string(), table.file.aside().len());
        assert_eq!((table.next(&left), table.file.aside().len()), (saves(now), aside), "row {n}");
        table.clear();
    }
}

/// wren changes something, and crow something else in the same place. Then crow's program is killed.
/// If wren's had come to crow's file, crow has gone on from there. If not, wren was first, and
/// crow's lies beside it for everybody to see, also if both chose some of the same words.
#[test]
fn who_changed_the_same_place_before_a_kill_had_read_it_or_not() {
    let two = [("C4", "E4", "G4"), ("# two", "# x y", "# x z"), ("C4:1 D4", "E4:1 F4", "E4:1 G4")];
    for (place, wrens, crows) in two {
        for had_heard in [false, true] {
            let mut table = Table::new("place");
            table.does(WREN, (place, wrens));
            table.meet(if had_heard { &[WREN, CROW] } else { &[WREN] });
            let left = with(&table.writes(), (if had_heard { wrens } else { place }, crows));
            table.kill();
            let now = table.file.text().to_string();
            let text = table.next(&left);
            let is = if had_heard { (left, 0) } else { (now, 1) };
            assert_eq!((text, table.file.aside().len()), is, "{wrens} and {crows}, {had_heard}");
            table.clear();
        }
    }
}

/// crow and lark change the same line. crow's program hears of lark's, or doesn't, and is killed
/// before anybody has heard of crow's. The next one says it. One of the two stands, and the other
/// one lies beside it with the name of who wrote it.
#[test]
fn two_changes_of_a_line_meet_though_one_was_never_heard() {
    for had_heard in [false, true] {
        let mut table = Table::new("never");
        table.does(CROW, ("# two\n", "# crow\n"));
        table.does(LARK, ("# two\n", "# lark\n"));
        table.meet(&[LARK]);
        if had_heard {
            let said = table.file.lines(table.ends[CROW][0]).join("\n");
            table.songs[CROW].hear(table.ends[CROW][1], &said).unwrap();
            table.write_down();
        }
        let left = with(&table.writes(), MORE);
        table.kill();
        let text = table.next(&left);
        let aside: Vec<_> = table.file.aside().into_iter().map(|aside| [aside.who, aside.by]).collect();
        let [first, second] = if text.contains("# crow\n") { ["crow", "lark"] } else { ["lark", "crow"] };
        assert_eq!(aside.iter().map(|[who, by]| [called(who), called(by)]).collect::<Vec<_>>(), [[second, first]]);
        assert_eq!(text, with(&with(SONG, ("# two", &format!("# {first}"))), MORE));
        table.clear();
    }
}

/// crow has done much since the song was written in its file, by hand or by a save, and all of it is
/// written down. Then the program is killed, and the file still says what it did before all that,
/// or one line more. crow has taken nothing back, whether the others have heard of it or not.
#[test]
fn an_old_file_takes_nothing_back_that_was_done_later() {
    for n in 0..8 {
        let [is_heard, is_new, has_saved] = [1, 2, 4].map(|bit| n & bit > 0);
        let mut table = Table::new("later");
        table.does(CROW, ("# one\n", "# one\n# crow\n"));
        table.meet(&[CROW, LARK, WREN]);
        let mut left = table.writes();
        if has_saved {
            left = with(&left, ("# two\n", "# two\n# saved\n"));
            table.saves(&left, None);
        }
        table.does(CROW, ("# crow\n", "# last\n"));
        table.does(CROW, ("C4:1 D4", "C4:1 G4"));
        if is_heard {
            table.meet(&[CROW, LARK]);
        }
        let mut all = table.songs[CROW].text().to_string();
        table.kill();
        table.does(LARK, ("bpm 120\n", "bpm 120\n# lark\n"));
        table.meet(&[LARK]);
        all = with(&all, ("bpm 120\n", "bpm 120\n# lark\n"));
        if is_new {
            (left, all) = (with(&left, MORE), with(&all, MORE));
        }
        assert_eq!((table.next(&left), table.file.aside().len()), (all, 0), "{is_heard} {is_new} {has_saved}");
        table.clear();
    }
}

/// An editor has crow's file open while it gets a new text, and saves in the old one, that lies aside
/// then. Before anybody reads that, something else is saved in the new one, and the program is
/// killed. What lies aside is older than that, and takes nothing out.
#[test]
fn an_old_file_that_lies_aside_does_not_know_what_was_saved_later() {
    let mut table = Table::new("aside");
    let old = with(&table.writes(), ("# three\n", "# three\n# saved\n"));
    table.does(CROW, ("# two\n", "# two\n# by hand\n"));
    let new = table.writes();
    let number = table.songs[CROW].put;
    let later = with(&new, ("# one\n", "# one\n# later\n"));
    table.saves(&later, None);
    table.kill();
    table.open();
    table.saves(&old, Some(number));
    table.meet(&[CROW, LARK, WREN]);
    assert_eq!((table.same(), table.file.aside().len()), (with(&later, ("# three\n", "# three\n# saved\n")), 0));
    table.clear();
}

/// crow has worked without a cable, and the others have written many lines meanwhile. However many
/// that are and however long it was, crow's file takes none of them out when it comes back, and what
/// crow has done is there. An editor that had it open all the time saves once more.
#[test]
fn who_was_away_for_long_takes_nothing_back() {
    for (many, old, new) in
        [(3, "# two\n", "# two\n# there\n"), (3, "# two\n", "# there\n"), (300, "# two\n", "# there\n")]
    {
        let mut table = Table::new("away");
        table.does(CROW, ("# one\n", "# one\n# crow\n"));
        let left = with(&table.writes(), (old, new));
        table.kill();
        let all: Vec<String> = (0..many).map(|n| format!("# {} {n}\n", ["lark", "wren"][n % 2])).collect();
        for (n, line) in all.iter().enumerate() {
            let after = ["# one\n", "# three\n"][n % 2];
            table.does([LARK, WREN][n % 2], (after, &format!("{after}{line}")));
            table.meet(&[LARK, WREN]);
        }
        let text = table.next(&left);
        there_once(&table.file, all.iter().map(String::as_str).chain(["# crow\n", "# there\n"]));
        assert_eq!((text.contains("# two\n"), table.file.aside().len()), (new.contains("two"), 0), "{many} {new:?}");
        table.writes();
        table.saves(&format!("{left}# later\n"), None);
        table.meet(&[CROW, LARK, WREN]);
        there_once(&table.file, all.iter().map(String::as_str).chain(["# crow\n", "# there\n", "# later\n"]));
        table.clear();
    }
}

/// Only lark has heard of what crow did when crow's program is killed. The next one says it again,
/// and lark tells it too, before that or later. Everybody has it once.
#[test]
fn what_only_one_had_heard_before_a_kill_is_there_once() {
    for is_lark_first in [false, true] {
        let mut table = Table::new("only-one");
        table.file.leave(table.ends[CROW][0]);
        table.songs[CROW].leave(table.ends[CROW][1]);
        let (crow, others) = table.songs.split_first_mut().unwrap();
        let ends = [crow.connect(), others[0].connect()];
        talk(crow, &mut others[0], ends);
        table.does(CROW, ("# two\n", "# two\n# crow\n"));
        let left = with(&table.writes(), ("# one\n", "# one\n# more\n"));
        let (crow, others) = table.songs.split_first_mut().unwrap();
        let said = crow.lines(ends[0]).join("\n");
        table.book.record(crow);
        table.book.flush();
        others[0].hear(ends[1], &said).unwrap();
        others[0].leave(ends[1]);
        table.kill();
        assert!(table.songs[LARK].text().contains("# crow\n") && table.file.text() == SONG);
        if is_lark_first {
            table.meet(&[LARK, WREN]);
        }
        let all = with(&with(SONG, ("# two\n", "# two\n# crow\n")), ("# one\n", "# one\n# more\n"));
        assert_eq!((table.next(&left), table.file.aside().len()), (all, 0), "{is_lark_first}");
        table.clear();
    }
}

/// A journal that has become too long begins anew. It says the same song and who wrote what in it. As
/// long as lark hasn't been told that a line of lark's went it stays as it is.
#[test]
fn a_long_journal_begins_anew() {
    let mut table = Table::new("long");
    for n in 0..60 {
        let (who, after) = (n % 3, ["# one\n", "# two\n", "# three\n"][n * 7 % 3]);
        table.does(who, (after, &format!("{after}# m{n}\n")));
        table.does((n + 1) % 3, (&format!("m{n}\n"), &format!("m{n} and more\n")));
        table.meet(&[CROW, LARK, WREN]);
    }
    table.does(WREN, ("C4:1 D4", "C4:1 E4 G4:2"));
    table.meet(&[WREN, CROW]);
    let begins = |table: &mut Table| {
        table.writes();
        let (text, written) = (table.songs[CROW].text().to_string(), table.songs[CROW].written());
        table.book.end();
        table.book.flush();
        table.book.shorten(&table.songs[CROW], 20);
        table.kill();
        table.open();
        let song = &table.songs[CROW];
        assert_eq!((song.text(), song.written()), (text.as_str(), written));
        song.version()
    };
    let version = table.songs[CROW].version();
    table.songs[CROW].told.insert("lark".to_string(), version);
    table.does(CROW, ("# m1 and more\n", ""));
    assert_eq!(begins(&mut table), version + 1, "lark doesn't know that this line went");
    table.songs[CROW].told.insert("lark".to_string(), version + 1);
    assert_eq!(begins(&mut table), 4);
    assert_eq!(table.songs[CROW].told["lark"], 4);
    table.clear();
}

/// Four write lines of comment, change them and take them out, the lines between them are late, and
/// crow's program is killed at any moment, again and again. Each line that nobody has changed or
/// taken out stands there once, and one that somebody has taken out stays out or is named.
#[test]
fn at_any_moment() {
    let mut below = {
        let mut n = 7u64;
        move |most: usize| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((n >> 33) % most as u64) as usize
        }
    };
    let (mut kills, mut saves) = (0, 0);
    for round in 0..60 {
        let mut table = Table::new("moment");
        // what was written, and whether somebody has wanted it to go
        let mut all: Vec<(String, bool)> = Vec::new();
        let mut file = table.writes();
        for step in 0..40 {
            let line = format!("# m{step:03}\n");
            let who = below(4);
            let text = if who == 3 { file.clone() } else { table.songs[who].text().to_string() };
            let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
            let at = 3 + below(lines.len() - 2);
            let old = lines.get(at).filter(|old| old.starts_with("# m") && below(3) == 0).map(|old| old.to_string());
            match &old {
                Some(old) => all.iter_mut().filter(|(line, _)| line == old).for_each(|(_, goes)| *goes = true),
                None => lines.insert(at, &line),
            }
            if old.is_some() {
                lines[at] = if below(2) == 0 { "" } else { &line };
            }
            let new = lines.concat();
            if new.contains(&line) {
                all.push((line.clone(), false));
            }
            if who == 3 {
                // an editor in crow's file, and half the time the program is killed before it looks
                saves += 1;
                file = new;
                if below(2) == 0 {
                    table.kill();
                    kills += 1;
                    table.open();
                }
                table.saves(&file, None);
            } else {
                table.does(who, (&text, &new));
            }
            for who in [CROW, LARK, WREN] {
                if below(3) == 0 {
                    table.meet(&[who]);
                }
            }
            if below(3) == 0 {
                file = table.writes();
            }
        }
        table.meet(&[CROW, LARK, WREN]);
        table.meet(&[CROW, LARK, WREN]);
        let text = table.same();
        let aside = format!("{:?}", table.file.aside());
        for (line, goes) in all {
            let is = (text.matches(&line).count(), aside.contains(line.trim_end()));
            let is_right = is == (1, false) || is.1 || goes && is.0 == 0;
            assert!(is_right, "round {round}: {line:?} is there {} times, goes: {goes}\n{text}\n{aside}", is.0);
        }
        table.clear();
    }
    assert!(kills > 100 && saves > 200, "{kills} kills, {saves} saves");
}
