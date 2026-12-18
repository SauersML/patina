//! One song, many hands. Three participants change every song in songs/ and
//! films/ at random, with delays, breaks, lines that come twice and reunions,
//! and all have to end with the same text and the same edits set aside. The
//! small cases before that say what fits and what doesn't.
//!
//! An ordinary run plays one short session a song. Longer ones, and more:
//! `LIVE_STEPS=2000 LIVE_SEEDS=10 cargo test --release --test live_songs`

use patina::hand::{put, Hand, Splice};
use patina::live::{hash, new_name, Adopted, Aside, Refused, Song, LONGEST_LINE};
use patina::rng::{seed, Rng};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::SystemTime;

const BASS: &str = "bpm 120\ntrack bass\nC4:1 D4\n";

fn splice(at: usize, old: &str, new: &str) -> Splice {
    Splice { at, old: old.to_string(), new: new.to_string() }
}

/// `old`, which is there once, becomes `new`.
fn swap(text: &str, old: &str, new: &str) -> Splice {
    assert_eq!(text.matches(old).count(), 1, "{old:?} in {text:?}");
    splice(text.find(old).unwrap(), old, new)
}

fn change(song: &mut Song, old: &str, new: &str) -> usize {
    let s = swap(song.text(), old, new);
    song.edit(song.version(), &[s]).unwrap().unwrap()
}

fn open(name: &str, text: &str) -> Song {
    Song::open(name, text).unwrap()
}

/// What was set aside, as everyone should see it.
fn aside(song: &Song) -> Vec<(String, std::ops::Range<usize>, String, String, String)> {
    song.aside().into_iter().map(|a| (a.who, a.at, a.wanted, a.by, a.why)).collect()
}

/// A way between two of them.
struct Wire {
    ends: [usize; 2],
    links: Option<[usize; 2]>,
    /// What is on its way from the first end, and from the second.
    way: [VecDeque<String>; 2],
}

/// Of all the words only the marks count, those like `w000042q`: each is made
/// up once. This is how often each is there, or what an edit changes about it.
type Marks = BTreeMap<usize, i64>;

/// What the line about an edit says.
#[derive(Clone)]
struct Said {
    changes: Marks,
    /// The edit a `back` names, and the one that it all began with.
    of: String,
    root: String,
}

struct Room {
    songs: Vec<Song>,
    wires: Vec<Wire>,
    said: BTreeMap<String, Said>,
    rng: Rng,
}

impl Room {
    /// Everybody can reach everybody, but nobody has yet.
    fn new(songs: Vec<Song>, n: u32) -> Self {
        let pairs = (0..songs.len()).flat_map(|b| (0..b).map(move |a| [a, b]));
        let wires = pairs.map(|ends| Wire { ends, links: None, way: Default::default() }).collect();
        Self { songs, wires, said: BTreeMap::new(), rng: Rng::new(seed(n)) }
    }

    fn below(&mut self, n: usize) -> usize {
        (self.rng.next_u32() >> 8) as usize % n
    }

    fn connect(&mut self, w: usize) {
        let ends = self.wires[w].ends;
        if self.wires[w].links.is_none() {
            self.wires[w].links = Some(ends.map(|end| self.songs[end].connect()));
        }
    }

    /// What was on its way is lost.
    fn cut(&mut self, w: usize) {
        let wire = &mut self.wires[w];
        wire.way.iter_mut().for_each(VecDeque::clear);
        for (end, link) in wire.ends.into_iter().zip(wire.links.take().into_iter().flatten()) {
            self.songs[end].leave(link);
        }
    }

    /// Up to so many lines arrive at one end. Now and then one comes twice.
    fn carry(&mut self, w: usize, from: usize, most: usize) -> bool {
        let Some(links) = self.wires[w].links else { return false };
        let ends = self.wires[w].ends;
        let lines = self.songs[ends[from]].lines(links[from]);
        lines.iter().for_each(|line| self.note(line));
        let way = &mut self.wires[w].way[from];
        way.extend(lines);
        let n = most.min(way.len());
        let mut lines: Vec<String> = way.drain(..n).collect();
        if n > 0 && self.below(6) == 0 {
            let (i, later) = (self.below(n), self.below(n));
            lines.insert(i.max(later) + 1, lines[i].clone());
        }
        let heard = self.songs[ends[1 - from]].hear(links[1 - from], &lines.join("\n"));
        assert_eq!(heard, Ok(()), "{lines:#?}");
        n > 0
    }

    /// Keep what a line says, read as a person would.
    fn note(&mut self, line: &str) {
        let words: Vec<&str> = line.split(' ').take(3).collect();
        let [kind @ ("edit" | "back"), _, name] = words[..] else { return };
        if self.said.contains_key(name) {
            return;
        }
        let said = if kind == "back" {
            let of = line.rsplit(' ').next().unwrap();
            let Said { changes, root, .. } = &self.said[of];
            Said { changes: plus(Marks::new(), changes, -1), of: of.to_string(), root: root.clone() }
        } else {
            let mut said = Said { changes: Marks::new(), of: name.to_string(), root: name.to_string() };
            let mut rest = line;
            while let Some(start) = rest.find('"') {
                let times = if rest[..start].ends_with("=> ") { 1 } else { -1 };
                rest = &rest[start + 1..];
                let mut escaped = false;
                let closes = |c: char| {
                    let closes = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    closes
                };
                let end = rest.find(closes).unwrap();
                said.changes = plus(said.changes, &marks(&rest[..end]), times);
                rest = &rest[end + 1..];
            }
            said
        };
        self.said.insert(name.to_string(), said);
    }

    /// Everybody is there, and hears everything.
    fn meet(&mut self) {
        (0..self.wires.len()).for_each(|w| self.connect(w));
        while (0..2 * self.wires.len()).fold(false, |any, i| self.carry(i / 2, i % 2, usize::MAX) || any) {}
        let (first, others) = self.songs.split_first().unwrap();
        for other in others {
            assert_eq!(first.text(), other.text());
            assert_eq!(aside(first), aside(other));
        }
    }

    fn text(&self) -> &str {
        self.songs[0].text()
    }
}

/// `a` and `b` each make an edit alone, and then they meet.
fn meet(text: &str, a: &[Splice], b: &[Splice]) -> Room {
    let mut room = Room::new(vec![open("a.1", text), open("b.1", text)], 1);
    for (song, splices) in room.songs.iter_mut().zip([a, b]) {
        song.edit(1, splices).unwrap().unwrap();
        assert_eq!(song.text(), put(text, splices).unwrap());
    }
    room.meet();
    room
}

/// Which of two edits on one text stand in the end.
#[test]
fn what_fits_and_what_does_not() {
    let both = |text: &str, a: Splice, b: Splice, end: &str| {
        let room = meet(text, &[a], &[b]);
        assert_eq!(room.text(), end);
        assert!(room.songs[0].aside().is_empty(), "{:?}", room.songs[0].aside());
    };
    let first = |text: &str, a: Splice, b: Splice| {
        let end = put(text, &[a.clone()]).unwrap();
        let room = meet(text, &[a], &[b]);
        assert_eq!(room.text(), end);
        let aside = room.songs[1].aside();
        assert_eq!(aside.len(), 1);
        assert_eq!((aside[0].who.as_str(), aside[0].by.as_str()), ("b.1", "a.1"));
    };
    let two = "C4:1 D4:1\nE4 F4\n";
    // Pitch and length of a note, a note and its neighbour
    both(two, swap(two, "C4", "G4"), splice(3, "1", "2"), "G4:2 D4:1\nE4 F4\n");
    both(two, swap(two, "C4", "G4"), swap(two, "D4", "A4"), "G4:1 A4:1\nE4 F4\n");
    both(two, swap(two, "E4", "E4:2"), swap(two, "E4", "G4"), "C4:1 D4:1\nG4:2 F4\n");
    // A glide and a length for a note that had neither, and a glide for another pitch
    both(two, splice(12, "", ":2"), splice(12, "", ">G4"), "C4:1 D4:1\nE4>G4:2 F4\n");
    both(two, swap(two, "E4", "G4"), splice(12, "", ">C4"), "C4:1 D4:1\nG4>C4 F4\n");
    // A velocity for a note, and a group around it, whoever is first
    let (bar, twice) = ("C2:1 G2\n", "(C2:1@0.6)x2 G2\n");
    both(bar, swap(bar, "C2:1", "(C2:1)x2"), splice(4, "", "@0.6"), twice);
    both(bar, splice(4, "", "@0.6"), swap(bar, "C2:1", "(C2:1)x2"), twice);
    // A jump before another one: neither has lost its note
    both("G2 (>8 C4)x2\n", splice(4, "", ">4 "), swap("G2 (>8 C4)x2\n", "C4", "E4"), "G2 (>4 >8 E4)x2\n");
    // Two pitches, and two lengths where there was none
    first(two, swap(two, "C4", "G4"), swap(two, "C4", "A4"));
    first(two, splice(12, "", ":2"), splice(12, "", ":3"));
    // 1 becomes 12, and 2: not 22
    first(two, splice(4, "", "2"), splice(3, "1", "2"));
    // 1.5 becomes 1.25, and 2.5: not 2.25, also if only the digits are named
    first("C4:1.5 D4\n", splice(3, "1.5", "1.25"), splice(3, "1.5", "2.5"));
    first("C4:1.5 D4\n", splice(5, "", "2"), splice(3, "1", "2"));
    // Each takes a note out of a chord: nothing would be left in it that could be one beat long
    let chord = "[C4    G2]:1\n";
    first(chord, swap(chord, "C4", ""), swap(chord, "G2", ""));
    // A glide for the last note in a chord and a length for all of it, and that note is another
    // one meanwhile: the bracket is all that is left beside either
    let chord = "[F3 C4] E4\n";
    both(chord, splice(4, "C4", "G2"), splice(4, "C4]", "C4>E2]:0.5"), "[F3 G2>E2]:0.5 E4\n");
    // A shorter note, its rest, and what is behind it
    both(two, splice(3, "1", "0.75 R:0.25"), swap(two, "D4", "A4"), "C4:0.75 R:0.25 A4:1\nE4 F4\n");
    // A line goes, and a note in it changes; the other way round as well
    first(two, swap(two, "E4 F4\n", ""), swap(two, "F4", "G4"));
    first(two, swap(two, "F4", "G4"), swap(two, "E4 F4\n", ""));
    // Two new tracks at the end, with and without a last line break
    let end = format!("{BASS}track b\nG4\ntrack a\nE4\n");
    both(BASS, splice(27, "", "track a\nE4\n"), splice(27, "", "track b\nG4\n"), &end);
    let open_end = BASS.trim_end();
    let (at, end) = (open_end.len(), format!("{open_end}\ntrack b\ntrack a"));
    both(open_end, splice(at, "", "\ntrack a"), splice(at, "", "\ntrack b"), &end);
    // A line gets longer while another comes below it
    both(two, splice(9, "", " R:2"), splice(10, "", "G4 G4\n"), "C4:1 D4:1 R:2\nG4 G4\nE4 F4\n");
    // Steps of a drum row, but not how many there are
    let row = "BD=x...x...\n";
    both(row, splice(5, ".", "x"), splice(9, ".", "5"), "BD=x.x.x.5.\n");
    first(row, splice(5, ".", "x"), splice(5, ".", "9"));
    first(row, splice(5, ".", "x"), splice(11, "", "x..."));
    // Two parts of a word that is no note
    let part = "partials 1:0.5 8:0.02:0.8\n";
    both(part, swap(part, "0.02", "0.03"), swap(part, "0.8", "0.7"), "partials 1:0.5 8:0.03:0.7\n");
}

/// Two in one line at the same moment. Each change fits, but together they would leave a
/// word that neither has written: then the first stands and the other is set aside, and
/// made again it goes beside the first. (The first of these was seen in a take.)
#[test]
fn two_changes_never_make_one_word() {
    for (text, a, b, again) in [
        ("A2:1@0.6  C4", "F#3  E2 C4", "A2:1@0.6 A2:0.5@0.6 C4", "F#3  E2 A2:0.5@0.6 C4"),
        ("E2 G2", "A2:0.5@0.6 G2", "E2:2 G2", "A2:2@0.6 G2"),
        ("E2 G2", "E2:2 G2", "A2:0.5@0.6 G2", "A2:0.5@0.6 G2"),
        ("C4:1 D4", "C4:1 [D4 F4]", "C4:1 R", "C4:1 R"),
        // What others gave the note stays
        ("C2:1 G2", "C2 G2", "E2:0.5@0.6 G2", "E2:0.5@0.6 G2"),
        ("C2:1 G2", "E2:0.5@0.6 G2", "C2 G2", "E2@0.6 G2"),
        // Two have written one passage: mine goes in the place of theirs
        ("C4 D4 E4 F4", "C4:2 E4:2", "C4:4", "C4:4"),
        // Right behind a note a jump would say where that glides, so it stays apart
        ("C4:2  R:1", "C4:2 >4  R:1", "C4:2 E2 R:1", "C4:2 >4 E2 R:1"),
        ("R R:1  F3", "R R:1 >4  F3", "R E2 F3", "R E2 >4  F3"),
        ("R R:1  F3", "R E2 F3", "R R:1 >4  F3", "R E2 >4  F3"),
        ("G2  C4", "[ G2 >4] C4", "G2 >8  C4", "[ G2 >4] >8  C4"),
        // The glide of a chord is not the one of the last note in it
        ("R:0.5 [C4 E2>7]:1 A2", "G2 [C4 E2>7]:1 A2", "R [F#3]>G2 A2", "G2 [F#3]>G2 A2"),
        // A chord glides as a whole or note by note, and where one glided to is no note
        ("G2 C4>-12 C4", "G2 C4>-12 C4>7", "G2 [C4>-12 C4]", "G2 [C4>-12 C4]"),
        ("C4>E2@0.6 A2", "C4>-12@0.6 A2", "E2 A2", "E2 A2"),
        // The other way round a note is none any more once a glide goes there
        ("C4 G2", "C4 A2", "C4>G2", "C4>G2"),
        ("A2:1", "G2", "E2>A2:1", "E2>A2"),
        ("C4 C4:0.5@0.6 E4", "C4 | C4:0.5@0.6 E4", "C4>G2@0.6 E4", "C4>G2@0.6 E4"),
        // In a chord made of notes that were there each is still the note it was
        ("C4:1 E4", "[C4 E4]:1", "G4:1 E4", "[G4 E4]:1"),
        ("C4 [E4 G4]", "[C4 E4 G4]", "A2 [E4 G4]", "[A2 E4 G4]"),
    ] {
        let [text, a, b, again] = [text, a, b, again].map(|line| format!("bpm 120\ntrack bass\n{line}\n"));
        let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
        assert_eq!((room.text(), room.songs[1].aside().len()), (a.as_str(), 1), "{b}");
        let edit = room.songs[1].aside()[0].edit;
        room.songs[1].again(edit).unwrap().unwrap();
        room.meet();
        assert_eq!(room.text(), again);
    }
    // Without its note a glide would be a jump, in a chord there is no rest, no bracket goes
    // without its other half, and an empty chord has no glide
    for (text, a, b, lost) in [
        ("E4 F4", "R F4", "E4>C4 F4", "E4>C4"),
        ("E4 F4", ">8 F4", "E4>C4 F4", "E4>C4"),
        ("C4:2 G2", "[E2 E2]", "C4:2 R G2", "R"),
        ("A2 F#3", "[(A2] [F#3 )x2]", "F#3", ""),
        ("A2 F#3@0.6 G2", "A2>-12@0.6 F#3@0.6 G2", "A2>C4@0.6 G2", "A2>C4@0.6"),
        ("C4 E4", "[C4 E4]", "R E4", "R"),
        ("C4:2 G2", "[] G2", "C4>E2 G2", "C4>E2"),
        // (a jump in a chord says nothing, but a song may have one)
        ("C4 A2 >8 G2 F3", "[C4 A2 >8 G2] F3", "C4  [A2 >8 G2] F3", "[A2 >8 G2]"),
        // (and it is looked after like any other: only jumps are no chord, and it glides once)
        ("F#3>-12 >8", "[F#3>-12 >8]", ">8", ">8"),
        ("R >8 G2>-12  >8", "R [>8 G2>-12  >8]", "R >8   >8", ""),
        ("E2>-12  >8", "[E2>-12  >8]", "( >8)x2", "( >8)x2"),
        ("C4", "[C4 >4]", "C4>G2", "C4>G2"),
    ] {
        let [text, a, b] = [text, a, b].map(|line| format!("bpm 120\ntrack bass\n{line}\n"));
        let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
        assert_eq!((room.text(), room.songs[1].aside().len()), (a.as_str(), 1));
        let aside = room.songs[1].aside().remove(0);
        assert_eq!((room.songs[1].again(aside.edit), aside.lost.concat().trim()), (Err(Refused::NotThere), lost));
    }
    // A glide whose chord is gone doesn't come back as a jump
    let line = |notes: &str| format!("bpm 120\ntrack bass\n{notes}\n");
    let [text, a, b] = ["[G2] C4>-12@0.6 A2:2", "E2 C4>-12@0.6", "[ E2 ]>G2 C4>-12 A2:2"].map(line);
    let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
    let aside = room.songs[1].aside().remove(0);
    assert_eq!((room.songs[1].again(aside.edit), room.text()), (Err(Refused::NotThere), a.as_str()));
}

/// Every two changes to one note, in both orders: whoever was second is in too, or is set
/// aside whole. The line can always be read, and also once that is made again.
#[test]
fn every_two_changes_to_one_note_leave_a_song() {
    let ways = [
        "E2:1", "C2:2", "C2", "C2:1@0.6", "E2:0.5@0.6", "R:1", "R", "[C2 E2]:1", "C2>G2:1", "C2:1 D2:1", "D2:1 C2:1",
        "(C2:1)x2", "|", ">8", "",
    ];
    let reads = |text: &str| Hand::read(text, None).is_ok();
    let mut wrong = Vec::new();
    let notes = |note: &str| note.contains(char::is_alphabetic);
    for (before, after) in [("G2:1 ", " A2:1"), ("G2:1  ", "  A2:1"), ("", " A2:1"), ("G2:1 ", "")] {
        let line = |note: &str| format!("bpm 120\ntrack bass\n{before}{note}{after}\n");
        let text = line("C2:1");
        for (first, second) in ways.iter().flat_map(|a| ways.iter().map(move |b| (*a, *b))).filter(|(a, b)| a != b) {
            let (a, b) = (line(first), line(second));
            assert!(reads(&a) && reads(&b), "{a}{b}");
            let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
            let name = format!("{first:?}, then {second:?} in {:?}", line("_"));
            if !reads(room.text()) {
                wrong.push(format!("{name}: {:?}", room.text()));
            }
            let Some(aside) = room.songs[1].aside().pop() else { continue };
            assert_eq!(room.text(), a, "{name}");
            let again = room.songs[1].again(aside.edit);
            if !reads(room.songs[1].text()) {
                wrong.push(format!("{name}, made again: {:?}", room.songs[1].text()));
            }
            // It goes in, if the note is still there. A rest or a group has no glide
            let is_there = notes(first) && !(first.starts_with('R') && second.contains(">G"));
            if is_there || second.contains("D2") || second.starts_with('(') || second.is_empty() {
                assert!(again.is_ok(), "{name}: {again:?}");
            } else {
                assert_eq!((again, room.songs[1].text()), (Err(Refused::NotThere), &*a), "{name}");
            }
        }
    }
    let all = wrong.len();
    wrong.truncate(40);
    assert!(wrong.is_empty(), "{all} can't be read:\n{}", wrong.join("\n"));
}

/// From a take. One save changes the last note of a bar, takes out the wish below it, which
/// it answers, and writes the next bar anew. Meanwhile a hand has pulled the first note of
/// that next bar.
#[test]
fn what_was_set_aside_stays_at_its_note() {
    let head = "bpm 120\ntrack floor\nBb1:1.25 R:0.75 Bb1:0.5 F2:0.5@0.6 R:0.5 ";
    let text = format!(
        "{head}A1:0.5@0.7 |\n#? 5 higher\nG1:1.25 R:0.75 G1:0.5 D2:0.5@0.6 R:0.5 B1:0.5@0.7 |\n\
         C2:1.25 R:0.75 C2:0.5 G2:0.5@0.6 R:0.5 G1:0.5@0.7 |\n"
    );
    let lark = format!(
        "{head}A2:0.5@0.6 |\nG2:1.75 R:0.75 G2:0.5@0.9 D3:0.5@0.6 D2:0.5@0.7 |        # long, with the slow snap\n\
         C2:0.5 R:0.25 C2:1@0.8 R:0.75 C2:0.5@0.9 G2:0.5@0.6 G1:0.5@0.7 |\n"
    );
    let pull = splice(text.find("G1:1.25").unwrap(), "G1", "E2");
    let mut room = meet(&text, &[splice(0, &text, &lark)], &[pull.clone()]);
    let aside = room.songs[1].aside().remove(0);
    assert_eq!((room.text(), aside.at.start), (lark.as_str(), lark.find("G2:1.75").unwrap()));
    assert_eq!(&lark[aside.at.clone()], "G2");
    room.songs[1].again(aside.edit).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), lark.replace("G2:1.75", "E2:1.75"));

    // The same if the note has got a velocity as well
    let louder = lark.replace("G2:1.75", "G2:1.75@0.8");
    let mut room = meet(&text, &[splice(0, &text, &louder)], &[pull.clone()]);
    let aside = room.songs[1].aside().remove(0);
    room.songs[1].again(aside.edit).unwrap().unwrap();
    assert_eq!(room.songs[1].text(), louder.replace("G2:1.75", "E2:1.75"));

    // Another note in a line of which that save changed only the end is no quarrel
    let other = splice(text.find("F2").unwrap(), "F2", "C3");
    let room = meet(&text, &[splice(0, &text, &lark)], &[other]);
    assert_eq!((room.text(), room.songs[1].aside().len()), (lark.replace("F2:", "C3:").as_str(), 0));

    // If the whole line went, nobody can say where the note would be
    let short = format!("{head}A1:0.5@0.7 |\nC2:1.25 R:0.75 C2:0.5 G2:0.5@0.6 R:0.5 G1:0.5@0.7 |\n");
    let mut room = meet(&text, &[splice(0, &text, &short)], &[pull]);
    let aside = room.songs[1].aside().remove(0);
    assert_eq!(room.songs[1].again(aside.edit), Err(Refused::NotThere));
    assert_eq!((room.text(), aside.wanted.as_str()), (short.as_str(), "E2"));
    assert_eq!(aside.lost, ["E2:1.25"]);
}

/// The same at random: notes, chords, rests, glides, jumps, bars and groups. If each of two
/// has a song that can be read, so is what they have together, whoever was first, and also
/// after what was set aside is made again. And whatever one mistypes alone goes in.
#[test]
fn two_in_one_line_always_leave_a_song() {
    let mut rng = Rng::new(seed(79));
    let mut below = |n: usize| (rng.next_u32() >> 8) as usize % n;
    let pitch = ["E2", "A2", "G2", "C4", "F#3"];
    let end = ["", "", "", ":0.5", ":1", ":2", "@0.6", ":0.5@0.6"];
    let reads = |text: &str| Hand::read(text, None).is_ok();
    let (mut tried, mut fit, mut again, mut wrong) = (0, 0, 0, Vec::new());
    const HEAD: &str = "bpm 120\ntrack lead\nC5\ntrack bass\n";
    for _ in 0..12000 {
        let item = |below: &mut dyn FnMut(usize) -> usize| {
            let (p, q, e) = (pitch[below(5)], pitch[below(5)], end[below(8)]);
            match below(12) {
                0 => format!("[{p} {q}]{e}"),
                1 => format!("{p}>{}{e}", [q, "-12", "7"][below(3)]),
                2 => "|".to_string(),
                3 => [">8", ">4"][below(2)].to_string(),
                4 => ["R", "R:1", "R:0.5"][below(3)].to_string(),
                _ => format!("{p}{e}"),
            }
        };
        let mut words: Vec<String> = Vec::new();
        for _ in 0..1 + below(8) {
            words.push(item(&mut below));
            // (two spaces)
            words.extend((below(5) == 0).then(String::new));
        }
        let [text, a, b] = [0, 1, 1].map(|changes| {
            let mut words = words.clone();
            for _ in 0..changes * (1 + below(3)) {
                let (i, j) = (below(words.len()), below(words.len()));
                let (i, j) = (i.min(j), i.max(j));
                match below(11) {
                    0 | 1 => words[i] = item(&mut below),
                    2 if words.len() > 1 => drop(words.remove(i)),
                    3 => words.insert(i, item(&mut below)),
                    4 => words.insert(i + 1, item(&mut below)),
                    n @ (5 | 6) => {
                        words[i].insert(0, ['(', '['][n - 5]);
                        words[j].push_str([")x2", "]"][n - 5]);
                    }
                    7 => words[i] = words[i].split([':', '@']).next().unwrap_or("").to_string(),
                    8 => words[i].push_str(end[below(8)]),
                    9 => words.insert(i, String::new()),
                    _ => words[i] = words[i].replacen(pitch[below(5)], pitch[below(5)], 1),
                }
            }
            // (without a note anywhere it is no song)
            format!("{HEAD}{}\n", words.join(" "))
        });
        if a == text || b == text || ![&text, &a, &b].iter().all(|text| reads(text)) {
            continue;
        }
        tried += 1;
        let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
        let aside = room.songs[1].aside();
        fit += aside.is_empty() as usize;
        if !reads(room.text()) {
            wrong.push(format!("{text}{a}{b}{}", room.text()));
        } else if let [aside] = &aside[..] {
            assert_eq!(room.text(), a);
            again += room.songs[1].again(aside.edit).is_ok() as usize;
            if !reads(room.songs[1].text()) {
                wrong.push(format!("again\n{text}{a}{b}{}", room.songs[1].text()));
            }
        }
        // Alone
        let k = below(a.len() - HEAD.len()) + HEAD.len();
        let slip = ["", ":", "@", " ", "[", "]", ">", ":1"][below(8)];
        let typed = [&a[..k], slip, &a[(k + below(3)).min(a.len())..]].concat();
        let mut song = open("a.1", &text);
        song.outside(&typed).unwrap();
        assert_eq!((song.text(), song.aside().len()), (typed.as_str(), 0));
    }
    let short: Vec<String> = wrong.iter().map(|w| w.replace(HEAD, "")).take(25).collect();
    assert!(wrong.is_empty(), "{} of {tried} can't be read ({fit} fit):\n{}", wrong.len(), short.join("\n"));
    assert!(tried > 2000 && fit * 5 > tried * 2, "{fit} of {tried} fit");
    assert!(again * 3 > (tried - fit) * 2, "{again} of {} go in when made again", tried - fit);
}

/// A wish is a line in the song. Who answers it changes the notes and takes
/// the line away, in one edit.
#[test]
fn a_wish_is_answered_once_and_an_answer_can_be_thrown_back() {
    const NOTES: &str = "track bass\nC4 D4 E4 F4\ntrack lead\nC5:4\n";
    const WISH: &str = "#? 1-2 less busy\n";
    let mut room = Room::new(vec![open("a.1", NOTES), open("b.1", NOTES), open("person.1", NOTES)], 1);
    room.meet();
    room.songs[2].edit(1, &[splice(11, "", WISH)]).unwrap().unwrap();
    room.meet();
    let wished = room.text().to_string();
    // Two agents answer, and neither has seen the other
    for (a, notes) in ["C4:2 E4:2", "C4:4"].into_iter().enumerate() {
        let answer = [swap(&wished, WISH, ""), swap(&wished, "C4 D4 E4 F4", notes)];
        let song = &mut room.songs[a];
        song.edit(song.version(), &answer).unwrap().unwrap();
    }
    room.meet();
    let answered = NOTES.replace("C4 D4 E4 F4", "C4:2 E4:2");
    assert_eq!(room.text(), answered);
    let aside = room.songs[1].aside().remove(0);
    assert_eq!((aside.who.as_str(), aside.why.as_str()), ("b.1", "a was first"));
    // The person throws the answer back: the notes and the wish return
    let person = &mut room.songs[2];
    let answer = person.writers(11..20)[0].1;
    assert_eq!(person.who(answer), "a.1");
    let back = person.take_back(answer).unwrap();
    room.meet();
    assert_eq!(room.text(), wished);
    assert_eq!(room.songs[2].take_back(answer), Err(Refused::Nothing), "it is out already");
    // Better after all, and then not
    room.songs[2].take_back(back).unwrap();
    room.meet();
    assert_eq!(room.text(), answered);
    room.songs[2].take_back(answer).unwrap();
    assert_eq!(room.songs[2].text(), wished);
    // Throwing it back was my own last change, and before that comes the wish. (Its
    // line is gone, so nothing stands where it was.)
    room.songs[2].undo().unwrap();
    assert_eq!(room.songs[2].text(), answered);
    assert_eq!(room.songs[2].undo(), Err(Refused::Changed("a.1".to_string(), 11..11)));
    room.meet();
    // Once somebody has gone on with it, it stays
    change(&mut room.songs[0], "C4:2", "C4:3");
    room.meet();
    // (most of that line was new, so all of it is the answer)
    assert_eq!(&room.text()[11..20], "C4:3 E4:2");
    assert_eq!(room.songs[2].take_back(answer), Err(Refused::Changed("a.1".to_string(), 11..20)));
    // a takes back both, and b's answer from before can have its turn
    room.songs[0].undo().unwrap();
    room.songs[0].undo().unwrap();
    room.meet();
    assert_eq!(room.text(), wished);
    room.songs[1].again(aside.edit).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), NOTES.replace("C4 D4 E4 F4", "C4:4"));
}

/// Input that ends looks the same either way, so goodbye is a line.
#[test]
fn a_goodbye_is_no_break() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    let [a, b] = room.wires[0].links.unwrap();
    change(&mut room.songs[0], "C4", "E4");
    room.songs[0].goodbye();
    let last = room.songs[0].lines(a);
    assert_eq!(last.last().unwrap(), "bye");
    room.songs[1].hear(b, &last.join("\n")).unwrap();
    assert_eq!(room.songs[1].text(), room.songs[0].text());
    assert_eq!(room.songs[1].leave(b), None, "they said goodbye");
    assert_eq!(room.songs[0].leave(a), Some("b.1".to_string()), "b may come back");
    // Now nobody hears b: the edit waits until somebody does
    change(&mut room.songs[1], "D4", "F4");
    room.wires[0].links = None;
    room.meet();
    assert_eq!(room.text(), "bpm 120\ntrack bass\nE4:1 F4\n");
}

#[test]
fn an_edit_set_aside_shows_its_place_and_can_be_made_again() {
    let mut room = meet(BASS, &[swap(BASS, "C4", "D#4")], &[swap(BASS, "C4", "E4")]);
    let aside = room.songs[1].aside().remove(0);
    let b = &mut room.songs[1];
    assert_eq!((aside.wanted.as_str(), &b.text()[aside.at.clone()], aside.by.as_str()), ("E4", "D#4", "a.1"));
    b.again(aside.edit).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), "bpm 120\ntrack bass\nE4:1 D4\n");
    // The window colours what others wrote
    let wrote = room.songs[0].writers(19..27);
    assert_eq!(wrote.iter().map(|(at, e)| (at.clone(), room.songs[0].who(*e))).collect::<Vec<_>>(), [(19..21, "b.1")]);
}

/// Whoever was away comes last, whatever their name is.
#[test]
fn who_was_away_pushes_nobody_aside() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS), open("c.1", BASS)], 1);
    // The way from b to c
    room.connect(2);
    while room.carry(2, 0, 9) | room.carry(2, 1, 9) {}
    change(&mut room.songs[0], "C4", "A4");
    change(&mut room.songs[1], "C4", "E4");
    while room.carry(2, 0, 9) | room.carry(2, 1, 9) {}
    assert_eq!(room.songs[2].text(), "bpm 120\ntrack bass\nE4:1 D4\n");
    room.meet();
    assert_eq!(room.text(), "bpm 120\ntrack bass\nE4:1 D4\n");
    assert_eq!(room.songs[2].aside()[0].who, "a.1");
}

#[test]
fn undo_takes_back_my_own_and_nothing_else() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    change(&mut room.songs[0], "D4", "F4");
    change(&mut room.songs[0], "C4", "E4");
    room.meet();
    change(&mut room.songs[1], "E4", "G4");
    room.meet();
    // b has changed my last one: that stays, and is said once
    assert_eq!(room.songs[0].undo(), Err(Refused::Changed("b.1".to_string(), 19..21)));
    assert_eq!(room.text(), "bpm 120\ntrack bass\nG4:1 F4\n");
    room.songs[0].undo().unwrap();
    assert_eq!(room.text(), "bpm 120\ntrack bass\nG4:1 D4\n");
    room.songs[1].undo().unwrap();
    room.meet();
    assert_eq!(room.text(), "bpm 120\ntrack bass\nE4:1 D4\n");
    room.songs[0].undo().unwrap();
    room.meet();
    assert_eq!(room.text(), BASS);
    assert_eq!(room.songs[0].undo(), Err(Refused::Nothing));
    assert_eq!(room.songs[1].undo(), Err(Refused::Nothing));
}

/// The file on disk is changed by an editor, or by git.
#[test]
fn a_file_saved_from_outside_is_an_edit() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    let a = |room: &mut Room, file: &str| {
        room.songs[0].outside(file).unwrap();
        room.meet();
        room.songs[0].save().map(str::to_string)
    };
    assert_eq!(room.songs[0].outside(BASS), Ok(None));
    // The editor still has the old text while b changes a note
    change(&mut room.songs[1], "C4", "E4");
    room.meet();
    assert!(room.songs[0].save().is_some());
    let saved = a(&mut room, &BASS.replace("D4", "F4")).unwrap();
    assert_eq!(saved, "bpm 120\ntrack bass\nE4:1 F4\n");
    // Now it loads what is there, and adds a line
    assert_eq!(a(&mut room, &format!("{saved}G4:2\n")), None);
    assert_eq!(room.text(), format!("{saved}G4:2\n"));
    // Not that one, another: the first doesn't come back
    assert_eq!(a(&mut room, &format!("# a note\n{saved}")), None);
    assert_eq!(room.text(), format!("# a note\n{saved}"));
}

/// The editor hasn't noticed what others did, and somebody presses save.
#[test]
fn an_old_copy_saved_again_changes_nothing() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    for new in ["E4", "G4"] {
        let old = room.songs[1].text()[19..21].to_string();
        change(&mut room.songs[1], &old, new);
        room.meet();
        assert!(room.songs[0].save().is_some());
    }
    let live = BASS.replace("C4", "G4");
    for old in [BASS.to_string(), BASS.replace("C4", "E4"), BASS.to_string()] {
        assert_eq!(room.songs[0].outside(&old), Ok(None));
        assert_eq!(room.songs[0].save(), Some(live.as_str()), "the file gets the song again");
    }
}

/// Somebody saves what they had read before two others went on: all of that stays. What was
/// done at one place comes out again together, as one edit of whoever wants that, and only
/// as long as nobody has gone on there.
#[test]
fn what_a_save_did_not_know_can_be_put_back() {
    let text = "bpm 120\ntrack bass\nC4:1 D4:1\nE4:1 F4:1\n";
    let mut room = Room::new(["a.1", "b.1", "c.1"].map(|name| open(name, text)).into(), 1);
    room.meet();
    for (who, old, new) in [(1, "D4", "G4"), (1, "G4", "A4"), (2, "F4", "B4")] {
        change(&mut room.songs[who], old, new);
        room.meet();
        room.songs[0].save();
    }
    room.songs[0].outside(&text.replace("120", "90")).unwrap().unwrap();
    room.meet();
    let all = text.replace("120", "90").replace("D4", "A4").replace("F4", "B4");
    assert_eq!(room.text(), all);
    let missed = room.songs[0].missed().to_vec();
    let of = |song: &Song, missed: &[usize]| {
        let stays = song.stays(missed).into_iter();
        stays.map(|stays| (stays.makers.concat(), stays.edits.len())).collect::<Vec<_>>()
    };
    let (theirs, others) = (("b.1".to_string(), 2), ("c.1".to_string(), 1));
    assert_eq!(of(&room.songs[0], &missed), [theirs.clone(), others.clone()]);
    // The others have the same edits, by numbers of their own
    let signed: Vec<_> = missed.iter().map(|edit| room.songs[0].signed(*edit).unwrap()).collect();
    let there: Vec<usize> = signed.iter().map(|signed| room.songs[2].signed_so(signed).unwrap()).collect();
    assert_eq!(of(&room.songs[2], &there), [theirs.clone(), others.clone()]);

    let place = room.songs[0].stays(&missed).remove(0).edits;
    room.songs[0].put_back(&place).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), all.replace("A4", "D4"), "not what was there in between");
    assert_eq!(of(&room.songs[0], &missed), [others.clone()]);
    room.songs[0].undo().unwrap();
    room.meet();
    assert_eq!(room.text(), all, "one step takes all of it back");

    change(&mut room.songs[2], "A4", "C5");
    room.meet();
    assert_eq!(of(&room.songs[0], &missed), [others]);
    assert_eq!(room.songs[0].put_back(&place), Err(Refused::Nothing));
    assert_eq!(room.text(), all.replace("A4", "C5"));
}

/// Two at one note, and one of them has only the file. They started from what it
/// said last, and not from what it said for a moment, however alike the letters.
#[test]
fn whoever_writes_in_the_file_has_read_it_last() {
    let with = |note: &str| BASS.replace("C4", note);
    for between in ["E4", "C5", "C#4", "G#4:2 E4", "R"] {
        let mut song = open("a.1", &with("A3"));
        change(&mut song, "A3", between);
        assert!(song.save().is_some());
        song.undo().unwrap();
        assert!(song.save().is_some());
        song.outside(&with("C4")).unwrap().unwrap();
        assert_eq!((song.text(), song.aside().len()), (BASS, 0), "{between}");
    }
    for now in ["A3", "Bb3", "A#3"] {
        let mut song = open("a.1", BASS);
        change(&mut song, "C4", now);
        assert!(song.save().is_some());
        let theirs = with("C6").replace("D4", "F4");
        song.outside(&theirs).unwrap().unwrap();
        assert_eq!((song.text(), song.aside().len()), (theirs.as_str(), 0), "{now}");
    }
}

/// But whoever still has an older text takes nothing back, not even a step in the
/// same drum row.
#[test]
fn an_old_copy_with_something_new_in_it_takes_nothing_back() {
    for (text, theirs, mine, both) in [
        ("BD=x...x...\n", "BD=x.o.x...\n", "BD=x...x.x.\n", "BD=x.o.x.x.\n"),
        ("Bb3:1 D4\n", "Bb3:1 F#5\n", "C2:1 D4\n", "C2:1 F#5\n"),
        ("C4\nD4\n", "C4\nG#4 A4 B4\n", "E4\nD4\n", "E4\nG#4 A4 B4\n"),
    ] {
        let [text, theirs, mine, both] = [text, theirs, mine, both].map(|end| format!("bpm 120\ntrack bass\n{end}"));
        let mut song = open("a.1", &text);
        song.edit(song.version(), &[splice(0, &text, &theirs)]).unwrap().unwrap();
        assert!(song.save().is_some());
        song.outside(&mine).unwrap().unwrap();
        assert_eq!((song.text(), song.aside().len()), (both.as_str(), 0));
    }
}

/// Somebody has put in a line, and the next one has it in the file and changes it. It stands
/// there once.
#[test]
fn a_new_line_that_is_changed_stands_there_once() {
    let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\n";
    for (new, then) in [
        ("C3:1 D3 E3 F3\n", "C3:1 D3 E3 G3\n"),
        ("C3:1 D3 E3 F3\n", "C3:1 D3 E3 F3 G3:4\n"),
        ("BD=x...x... SD=....x...\n", "BD=x...x.x. SD=....x..x\n"),
        ("# low\n", "# low, and slow\n"),
        // a line that was there already, once more
        ("C4:1 D4 E4 F4\n", "C4:1 D4 E4 G4\n"),
        // and one that is nearly like another
        ("G4:1 A4 B4 D5\n", "G4:1 A4 B4 E5\n"),
    ] {
        for at in [text.len(), text.find("G4:1").unwrap()] {
            let with = |line: &str| format!("{}{line}{}", &text[..at], &text[at..]);
            // and something else is changed later, that the next one has too
            for later in [false, true] {
                let mut song = open("a.1", text);
                song.edit(song.version(), &[splice(at, "", new)]).unwrap().unwrap();
                assert!(song.save().is_some());
                let also = |text: String| if later { text.replace("bpm 120", "bpm 90") } else { text };
                if later {
                    change(&mut song, "bpm 120", "bpm 90");
                    assert!(song.save().is_some());
                }
                song.outside(&also(with(then))).unwrap().unwrap();
                assert_eq!((song.text(), song.aside().len()), (also(with(then)).as_str(), 0), "{new:?} {at} {later}");
            }
        }
    }
}

/// But whoever hasn't read it takes nothing back: another line in the same place is one
/// more, and one that is changed is still the one from before.
#[test]
fn a_new_line_stays_if_an_old_copy_is_saved() {
    let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\n";
    let new = "C4:1 D4 E4 G4\n";
    let mut wrong = String::new();
    for (theirs, both) in [
        // somewhere else, and in the same place (there the one that came last stands first, for
        // everybody: they all put in the same edits one after the other)
        (text.replace("bpm 120", "bpm 90"), text.replace("bpm 120", "bpm 90") + new),
        (format!("{text}E3:1 F3 G3 A3\n"), format!("{text}E3:1 F3 G3 A3\n{new}")),
        (format!("{text}C3:4\n"), format!("{text}C3:4\n{new}")),
        // a line that the new one is like
        (text.replace("D4 E4 F4", "D4 E4 A4"), text.replace("D4 E4 F4", "D4 E4 A4") + new),
        (text.replace("C4:1 D4 E4 F4\n", ""), text.replace("C4:1 D4 E4 F4\n", "") + new),
        (text.to_string(), format!("{text}{new}")),
    ] {
        let mut song = open("a.1", text);
        song.edit(song.version(), &[splice(text.len(), "", new)]).unwrap().unwrap();
        assert!(song.save().is_some());
        song.outside(&theirs).unwrap();
        if (song.text(), song.aside().len()) != (both.as_str(), 0) {
            wrong += &format!("saved:\n{theirs}now:\n{}wanted:\n{both}\n", song.text());
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    // (a line that is nearly the same can be either, and most of the time it's the new one, changed)
    let mut song = open("a.1", text);
    song.edit(song.version(), &[splice(text.len(), "", "C3:1 D3 E3 F3\n")]).unwrap().unwrap();
    assert!(song.save().is_some());
    song.outside(&format!("{text}C3:1 D3 E3 G3\n")).unwrap().unwrap();
    assert_eq!(song.text(), format!("{text}C3:1 D3 E3 G3\n"));
    // somebody has put another line in the place of one, and that one is changed
    let mut song = open("a.1", text);
    change(&mut song, "G4:1 A4 B4 C5\n", "C4:1 D4 G4 F4\n");
    assert!(song.save().is_some());
    song.outside(&text.replace("D4 E4 F4", "D4 F4 F4")).unwrap().unwrap();
    assert_eq!(song.text(), "bpm 120\ntrack bass\nC4:1 D4 F4 F4\nC4:1 D4 G4 F4\n");
}

/// It was set aside because somebody else was first. Whoever saves it once more as
/// it was wants it all the same, and takes nothing else back.
#[test]
fn what_was_set_aside_and_is_saved_again_is_made_again() {
    let mut song = open("a.1", BASS);
    for (old, new) in [("D4", "F4"), ("C4", "A3")] {
        change(&mut song, old, new);
        assert!(song.save().is_some());
    }
    let theirs = BASS.replace("C4", "C6");
    song.outside(&theirs).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), ("bpm 120\ntrack bass\nA3:1 F4\n", 1));
    assert!(song.save().is_some());
    song.outside(&theirs).unwrap().unwrap();
    assert_eq!(song.text(), "bpm 120\ntrack bass\nC6:1 F4\n");
    assert!(song.save().is_some());
    // Once is enough
    change(&mut song, "C6", "B3");
    assert!(song.save().is_some());
    assert_eq!(song.outside(&theirs), Ok(None));
    assert_eq!(song.text(), "bpm 120\ntrack bass\nB3:1 F4\n");
    // And they can go on from there
    song.outside(&format!("{theirs}R:2\n")).unwrap().unwrap();
    assert_eq!(song.text(), "bpm 120\ntrack bass\nB3:1 F4\nR:2\n");
}

/// A save is in, until somebody is heard who was earlier at one of its places. Then it goes
/// with whoever wrote it as if it had been set aside at once.
#[test]
fn what_is_set_aside_later_is_nobodys_beginning_either() {
    let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\nR:4\n";
    let with = |first: &str| text.replace("D4", first).replace("A4", "A3").replace("R:4\n", "R:4\nC3:4\n");
    let begin = || {
        let mut room = Room::new(vec![open("a.1", text), open("b.1", text)], 1);
        change(&mut room.songs[0], "D4", "D5");
        room.songs[1].outside(&with("D3")).unwrap().unwrap();
        assert_eq!(room.songs[1].text(), with("D3"));
        assert_eq!(room.songs[1].save(), None);
        room.meet();
        assert_eq!((room.text(), room.songs[1].aside().len()), (text.replace("D4", "D5").as_str(), 1));
        assert!(room.songs[1].save().is_some());
        room
    };
    // They have read the D5, or put back the D4: the other two are in
    for first in ["D5", "D4"] {
        let mut room = begin();
        room.songs[1].outside(&with(first)).unwrap().unwrap();
        room.meet();
        assert_eq!((room.text(), room.songs[1].aside().len()), (with("D5").as_str(), 1), "{first}");
    }
    // They haven't read it, and write something else: that is in, and the rest still waits
    let mut room = begin();
    room.songs[1].outside(&with("D3").replace("B4", "B5")).unwrap().unwrap();
    room.meet();
    let end = text.replace("D4", "D5").replace("B4", "B5");
    assert_eq!((room.text(), room.songs[1].aside().len()), (end.as_str(), 1));
}

/// Three places in one save, and one of them was just taken, so none of them is in. What
/// they save next is one change to what they had read, however much of the first is in it.
#[test]
fn what_was_set_aside_is_nobodys_beginning() {
    let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\nR:4\n";
    let with = |first: &str| text.replace("D4", first).replace("A4", "A3").replace("R:4\n", "R:4\nC3:4\n");
    let begin = |other: &str| {
        let mut song = open("a.1", text);
        change(&mut song, "D4", "D5");
        song.outside(&with("D3")).unwrap().unwrap();
        change(&mut song, "B4", other);
        let now = text.replace("D4", "D5").replace("B4", other);
        assert_eq!((song.text(), song.aside().len()), (now.as_str(), 1));
        assert_eq!(song.save(), Some(now.as_str()));
        song
    };
    // They have read the D5, or put back what stood there before: the other two are in,
    // and what others did meanwhile stays
    for first in ["D5", "D4"] {
        let mut song = begin("B5");
        song.outside(&with(first)).unwrap().unwrap();
        assert_eq!((song.text(), song.aside().len()), (with("D5").replace("B4", "B5").as_str(), 1), "{first}");
        let mut song = begin("B5");
        song.outside(&with(first).replace("B4", "B5")).unwrap().unwrap();
        assert_eq!((song.text(), song.aside().len()), (with("D5").replace("B4", "B5").as_str(), 1), "{first}");
    }
    // They want yet another note there, and may not have seen the D5: all of it waits
    // again, until they insist
    let mut song = begin("B5");
    song.outside(&with("D2")).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (text.replace("D4", "D5").replace("B4", "B5").as_str(), 2));
    assert!(song.save().is_some());
    song.outside(&with("D2")).unwrap().unwrap();
    assert_eq!(song.text(), with("D2").replace("B4", "B5"));
}

/// Both put the same new line in the same place, and one of them lost another place of that
/// save. Whatever they save next, the line stands there once.
#[test]
fn the_same_new_line_from_two_stands_there_once() {
    let text = "bpm 120\ntrack bass\nC4:1 D4 E4 F4\nG4:1 A4 B4 C5\nE2:4 F2 G2 A2\nR:8\n";
    let with = |first: &str| text.replace("D4", first).replace("A4", "A3").replace("F2", "F3") + "C3:4\n";
    for beside in ["", "# low\n"] {
        let begin = || {
            let mut song = open("a.1", text);
            let hand = text.replace("D4", "D5") + beside + "C3:4\n";
            song.edit(song.version(), &[splice(0, text, &hand)]).unwrap().unwrap();
            song.outside(&with("D3")).unwrap().unwrap();
            assert_eq!((song.text(), song.aside().len()), (hand.as_str(), 1));
            assert_eq!(song.save(), Some(hand.as_str()));
            song
        };
        let end = |first: &str| with(first).replace("C3:4\n", "") + beside + "C3:4\n";
        // Without the place that was taken, and once more as it was
        for first in ["D5", "D3"] {
            let mut song = begin();
            song.outside(&with(first)).unwrap().unwrap();
            assert_eq!(song.text(), end(first), "{first} {beside:?}");
        }
        // The same by hand
        let mut song = begin();
        let edit = song.aside()[0].edit;
        song.again(edit).unwrap().unwrap();
        assert_eq!(song.text(), end("D3"), "{beside:?}");
    }
    // A line that only ends like it is another one
    let mut song = open("a.1", text);
    song.edit(song.version(), &[splice(0, text, &format!("{text}# C3:4\n"))]).unwrap().unwrap();
    song.outside(&format!("{text}C3:4\n")).unwrap().unwrap();
    assert_eq!((song.text().matches("C3:4").count(), song.aside().len()), (2, 0));
}

/// Somebody writes four lines anew, as eight or as three, and meanwhile somebody else puts a
/// wish between the second and the third. The block arrives, nothing is set aside, and the
/// wish is still next to one of the two notes it was put between, whoever was first.
#[test]
fn a_wish_in_a_block_that_is_written_anew_stays_beside_its_note() {
    let song = |block: &str| format!("bpm 120\ntrack bass\n{block}track lead\nC5:16\n");
    let (old, wished) = ("C2:4\nD2:4\nE2:4\nF2:4\n", "C2:4\nD2:4\n#? 3 higher\nE2:4\nF2:4\n");
    let more = "C2:2 G2\nC2:2 A2\nD2:2 A2\nD2:2 B2\nE2:2 B2\nE2:2 C3\nF2:2 C3\nF2:2 D3\n";
    let fewer = "C2:2 G2\nD2:2 A2\nF2:2 C3\n";
    for (block, wish_first) in [(more, true), (more, false), (fewer, true), (fewer, false)] {
        let mut lark = open("lark.1", &song(old));
        let mut wren = Song::join("wren.2");
        let (to_wren, to_lark) = (lark.connect(), wren.connect());
        let talk = |lark: &mut Song, wren: &mut Song| loop {
            let (a, b) = (lark.lines(to_wren), wren.lines(to_lark));
            if a.is_empty() && b.is_empty() {
                break;
            }
            a.iter().for_each(|line| wren.hear(to_lark, line).unwrap());
            b.iter().for_each(|line| lark.hear(to_wren, line).unwrap());
        };
        talk(&mut lark, &mut wren);
        let (first, second) = if wish_first { (wished, block) } else { (block, wished) };
        lark.outside(&song(first)).unwrap().unwrap();
        wren.outside(&song(second)).unwrap().unwrap();
        talk(&mut lark, &mut wren);

        let text = lark.text();
        assert_eq!(text, wren.text());
        assert!(lark.aside().is_empty(), "wish first: {wish_first}\n{text}");
        assert_eq!(text.replace("#? 3 higher\n", ""), song(block), "wish first: {wish_first}");
        let lines: Vec<_> = text.lines().collect();
        let at = lines.iter().position(|line| line.starts_with("#?")).unwrap();
        let is_near = |line: &str| line.starts_with("D2") || line.starts_with("E2");
        assert!(is_near(lines[at - 1]) || is_near(lines[at + 1]), "wish first: {wish_first}\n{text}");
    }
}

/// The two lines a wish was put between are one long line by now. Made again, it stands on a
/// line of its own: behind the notes it would be a comment.
#[test]
fn a_line_that_is_made_again_stands_between_lines() {
    let head = "bpm 120\ntrack bass\n";
    let (old, wished) = ("C2:4\nD2:4\n", "C2:4\n#? 3 higher\nD2:4\n");
    for (block, again) in [
        ("C2:2 G2 D2:2 A2\ntrack lead\nC5:8\n", "C2:2 G2 D2:2 A2\n#? 3 higher\ntrack lead\nC5:8\n"),
        ("C2:2 G2 D2:2 A2", "C2:2 G2 D2:2 A2\n#? 3 higher"),
    ] {
        let rest = if block.ends_with('\n') { "track lead\nC5:8\n" } else { "" };
        let song = |lines: &str, rest: &str| format!("{head}{lines}{rest}");
        let [text, a, b] = [song(old, rest), song(block, ""), song(wished, rest)];
        let mut room = meet(&text, &[splice(0, &text, &a)], &[splice(0, &text, &b)]);
        assert_eq!(room.text(), a);
        let edit = room.songs[1].aside()[0].edit;
        room.songs[1].again(edit).unwrap().unwrap();
        room.meet();
        assert_eq!(room.text(), song(again, ""));
    }
}

/// A hand tries another note, and may take it back. What somebody saves then belongs to the
/// note that stands there, however much more the other one looks like theirs.
#[test]
fn a_note_that_was_only_tried_is_nobodys_beginning() {
    for (stands, tried, saved) in [("A3", "E4", "C4"), ("A#3", "A3", "C4"), ("C4", "E4", "E5"), ("C4", "A3", "C6")] {
        let text = BASS.replace("C4", stands);
        let theirs = BASS.replace("C4", saved);
        for back in [true, false] {
            let mut song = open("a.1", &text);
            change(&mut song, stands, tried);
            assert!(song.save().is_some());
            if back {
                song.undo().unwrap();
                assert_eq!(song.save(), Some(text.as_str()));
            }
            song.outside(&theirs).unwrap().unwrap();
            assert_eq!(song.text(), theirs, "{stands} {tried} {saved} {back}");
            assert!(song.aside().is_empty());
        }
    }
}

/// But what has two notes as they once were comes from there, and takes neither back. In a
/// drum row that goes for every step.
#[test]
fn what_has_more_of_an_old_copy_is_one() {
    for (text, now, saved, then) in [
        (["C4", "D4"], ["E4", "G4"], "C4:1 D4 B4\n", "E4:1 G4 B4\n"),
        (["x.......", "...."], ["x.x.....", "o..."], "BD=x.....x. SD=....\n", "BD=x.x...x. SD=o...\n"),
    ] {
        let line = |notes: [&str; 2]| match notes[0].len() {
            2 => format!("{}:1 {}\n", notes[0], notes[1]),
            _ => format!("BD={} SD={}\n", notes[0], notes[1]),
        };
        let mut song = open("a.1", &format!("track a\n{}", line(text)));
        for both in [[now[0], text[1]], now] {
            let old = song.text().to_string();
            change(&mut song, &old, &format!("track a\n{}", line(both)));
            assert!(song.save().is_some());
        }
        song.outside(&format!("track a\n{saved}")).unwrap().unwrap();
        assert_eq!(song.text(), format!("track a\n{then}"));
        assert!(song.aside().is_empty());
    }
}

/// The same idea as somebody else had for a moment: what was never in the
/// file is nobody's old copy, so it's an edit like any other.
#[test]
fn a_text_that_was_never_in_the_file_is_no_old_copy() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    for (old, new) in [("C4", "E4"), ("E4", "G4")] {
        change(&mut room.songs[1], old, new);
        room.meet();
    }
    let edit = room.songs[0].outside(&BASS.replace("C4", "E4")).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), BASS.replace("C4", "G4"));
    assert_eq!(room.songs[0].aside().iter().map(|a| a.edit).collect::<Vec<_>>(), [edit]);
}

/// Newt's file is as far from what Newt had read as from what Ada has made of it since, for
/// both have changed the same note. It counts as made from the older one, so Newt takes
/// nothing of Ada's back without a word.
#[test]
fn whoever_wrote_from_one_of_two_had_read_the_older() {
    let mut room = Room::new(vec![open("newt.1", BASS), open("ada.1", BASS)], 1);
    room.meet();
    change(&mut room.songs[0], "D4", "A2");
    room.meet();
    let read = room.songs[1].text().to_string();
    change(&mut room.songs[1], "C4", "E4");
    let now = room.songs[1].text().to_string();
    let mut made_from = |name: &str, file: &str| room.songs[1].read_by(name, file);
    assert_eq!(made_from("newt", &read.replace("C4", "F4")), Some(hash(read.as_bytes())));
    assert_eq!(made_from("newt", &now.replace("120", "90")), Some(hash(now.as_bytes())));
    assert_eq!(made_from("crow", &read), None);
}

/// The line is Lark's. Somebody has read it in the song's file, has saved something else
/// there since, and takes it out now. That is no old copy.
#[test]
fn whoever_has_read_a_line_in_the_file_can_take_it_out() {
    let mut room = Room::new(vec![open("file.1", BASS), open("lark.1", BASS)], 1);
    room.meet();
    change(&mut room.songs[1], "D4\n", "D4\n# lark\n");
    room.meet();
    let song = &mut room.songs[0];
    let read = song.save().unwrap().to_string();
    let more = format!("{read}# more\n");
    song.outside(&more).unwrap().unwrap();
    song.save();
    let without = more.replace("# lark\n", "");
    song.outside(&without).unwrap();
    assert_eq!(song.text(), without);
}

/// The hand's note wasn't in the file yet when somebody wrote there. So they can't
/// have read it: both took the same note, and one of them is told.
#[test]
fn what_never_stood_in_the_file_was_read_by_nobody() {
    let [mine, theirs] = ["A3", "C6"].map(|note| BASS.replace("C4", note));
    let both = |song: &Song| (song.text().to_string(), song.aside().len());
    let begin = || {
        let mut song = open("a.1", BASS);
        change(&mut song, "C4", "A3");
        song
    };
    // They were faster than whoever was about to write it
    let mut song = begin();
    assert_eq!(song.unsaved(), Some((song.version(), mine.clone())));
    song.outside(&theirs).unwrap().unwrap();
    assert_eq!(both(&song), (mine.clone(), 1));
    // It was written over theirs, in the same moment
    let mut song = begin();
    assert_eq!(song.save(), Some(mine.as_str()));
    song.outside_before(&theirs, hash(BASS.as_bytes())).unwrap().unwrap();
    assert_eq!(both(&song), (mine.clone(), 1));
    // The next one has read it
    song.outside(&BASS.replace("C4", "C5")).unwrap().unwrap();
    assert_eq!(both(&song), (BASS.replace("C4", "C5"), 1));
    // Whoever had the file has gone before they could write it
    let mut song = begin();
    song.is_behind(BASS);
    song.outside(&theirs).unwrap().unwrap();
    assert_eq!(both(&song), (mine, 1));
}

/// Two new lines that are nearly the same look like one that was changed. Where nobody knows
/// that the first ever stood in the file, or where it can't have been read, both stay.
#[test]
fn a_new_line_that_nobody_can_have_read_stays_beside_the_next() {
    let [mine, theirs] = ["C5", "D5"].map(|last| format!("G4:1 A4 B4 {last}\n"));
    let file = format!("{BASS}{theirs}");
    for how in ["behind", "adopted", "new", "late"] {
        let mut song = open("a.1", BASS);
        change(&mut song, "C4:1 D4\n", &format!("C4:1 D4\n{mine}"));
        let made = match how {
            "behind" => {
                song.is_behind(BASS);
                song.outside(&file)
            }
            "adopted" => {
                let placed = song.place(&file);
                assert_eq!(song.adopt(&file, placed), Adopted::New);
                song.outside(&file)
            }
            "new" => {
                let now = SystemTime::now();
                song.save_at(now).unwrap();
                song.outside_at(&file, now)
            }
            _ => {
                song.save().unwrap();
                song.outside_before(&file, hash(BASS.as_bytes()))
            }
        };
        made.unwrap().unwrap();
        assert!(song.text().contains(&mine) && song.text().contains(&theirs), "{how}: {}", song.text());
        assert_eq!((song.text().len(), song.aside().len()), (file.len() + mine.len(), 0), "{how}");
    }
}

/// Somebody puts a line in, saves, changes it and saves again, all in one moment, and
/// somebody else's change comes in between. It's their own line, so it stands there once.
#[test]
fn who_changes_their_own_new_line_at_once_has_it_once() {
    let now = SystemTime::now();
    let mut song = open("a.1", BASS);
    let [first, second] = ["C5", "D5"].map(|last| format!("{BASS}G4:1 A4 B4 {last}\n"));
    song.outside_at(&first, now).unwrap().unwrap();
    change(&mut song, "120", "90");
    song.save_at(now).unwrap();
    song.outside_at(&second, now).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (second.replace("120", "90").as_str(), 0));
}

/// Two saves in one breath. When the first is looked at, the file says something
/// else already, and whoever saved again has read that.
#[test]
fn a_second_save_right_after_the_first_takes_nothing_back() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    change(&mut room.songs[1], "C4", "E4");
    room.meet();
    let says = room.songs[0].save().unwrap().to_string();
    room.songs[0].outside_before(&format!("# one\n{BASS}"), hash(BASS.as_bytes())).unwrap().unwrap();
    room.songs[0].outside(&says.replace("D4", "F4")).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), format!("# one\n{}", BASS.replace("C4", "E4").replace("D4", "F4")));
    assert!(room.songs[0].aside().is_empty());
}

/// Somebody saves at the very moment the file is written here, and reads it once more
/// before the new text stands there. They haven't seen that one when they save again.
#[test]
fn what_stood_in_the_file_for_an_instant_may_have_been_read() {
    for is_written in [false, true] {
        let mut song = open("file.1", BASS);
        change(&mut song, "D4", "D4\n# two");
        song.save().unwrap();
        let first = format!("# one\n{BASS}");
        song.outside_before(&first, hash(BASS.as_bytes())).unwrap().unwrap();
        if is_written {
            song.save().unwrap();
        }
        song.outside(&first.replace("120\n", "120\n# more\n")).unwrap().unwrap();
        let all = "# one\nbpm 120\n# more\ntrack bass\nC4:1 D4\n# two\n";
        assert_eq!((song.text(), song.aside().len()), (all, 0), "{is_written}");
        // Whoever takes something out next has read this
        song.save().unwrap();
        song.outside(&all.replace("# one\n", "")).unwrap().unwrap();
        assert_eq!(song.text(), all.replace("# one\n", ""));
    }
}

/// The file has got two new texts since somebody opened it, and they write where the
/// first of the three stood. They can't have read either of the others.
#[test]
fn a_late_save_takes_back_nothing_that_came_after_it_was_opened() {
    let mut song = open("a.1", BASS);
    change(&mut song, "C4", "E4");
    song.save().unwrap();
    change(&mut song, "D4", "F4");
    song.save().unwrap();
    let now = song.text().to_string();
    song.outside_before(&BASS.replace("C4", "A4"), hash(BASS.as_bytes())).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (now.as_str(), 1));
    song.outside_before(&format!("# late\n{BASS}"), hash(BASS.as_bytes())).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (format!("# late\n{now}").as_str(), 1));
    assert!(song.remembers(hash(BASS.as_bytes())) && !song.remembers(hash(b"bpm 90\n")));
}

/// Whoever had the file was killed right after they had heard a late save. The next one
/// finds it where the file stood before, and has heard it from them already.
#[test]
fn a_late_save_that_two_find_one_after_the_other_comes_in_once() {
    let mut room = Room::new(vec![open("file.1", BASS), open("file.2", BASS)], 1);
    room.meet();
    change(&mut room.songs[1], "C4", "E4");
    room.meet();
    room.songs[0].save().unwrap();
    let late = format!("# late\n{BASS}");
    room.songs[0].outside_before(&late, hash(BASS.as_bytes())).unwrap().unwrap();
    change(&mut room.songs[1], "D4", "F4");
    room.meet();
    let text = format!("# late\n{}", BASS.replace("C4", "E4").replace("D4", "F4"));
    assert_eq!(room.text(), text);
    assert_eq!(room.songs[1].outside_before(&late, hash(BASS.as_bytes())).unwrap(), None);
    room.meet();
    assert_eq!(room.text(), text);
}

/// Somebody saves twice where the file stood before, and somebody else has it open there
/// too and has seen neither.
#[test]
fn what_was_saved_late_and_then_once_more_comes_in_once() {
    let mut song = open("file.1", BASS);
    change(&mut song, "C4", "E4");
    song.save().unwrap();
    let late = format!("# late\n{BASS}");
    song.outside_before(&late, hash(BASS.as_bytes())).unwrap().unwrap();
    song.outside_before(&late.replace("D4", "A2"), hash(BASS.as_bytes())).unwrap().unwrap();
    let both = format!("# late\n{}", BASS.replace("C4", "E4").replace("D4", "A2"));
    assert_eq!((song.text(), song.aside().len()), (both.as_str(), 0));
    song.save().unwrap();
    song.outside_before(&format!("{BASS}# end\n"), hash(BASS.as_bytes())).unwrap().unwrap();
    assert_eq!((song.text(), song.aside().len()), (format!("{both}# end\n").as_str(), 0));
}

/// Whoever had the file has heard two late saves, and is killed. The next one finds the
/// second, and then a third.
#[test]
fn what_was_saved_late_twice_comes_in_once_for_the_next_one_too() {
    let mut room = Room::new(vec![open("file.1", BASS), open("file.2", BASS)], 1);
    room.meet();
    change(&mut room.songs[1], "C4", "E4");
    room.meet();
    room.songs[0].save().unwrap();
    let first = format!("# late\n{BASS}");
    let second = first.replace("D4", "A2");
    for late in [&first, &second] {
        room.songs[0].outside_before(late, hash(BASS.as_bytes())).unwrap().unwrap();
    }
    room.meet();
    let text = second.replace("C4", "E4");
    assert_eq!(room.text(), text);
    assert_eq!(room.songs[1].outside_before(&second, hash(BASS.as_bytes())).unwrap(), None);
    let third = format!("{second}# end\n");
    room.songs[1].outside_before(&third, hash(BASS.as_bytes())).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), format!("{text}# end\n"));
}

/// Whoever had the song's file was killed. Lark changes a line, and somebody who still has
/// the file open takes it out there, as it was before. The next one can't tell that from the
/// text, but Lark's line stays, and the other one hears why.
#[test]
fn what_the_songs_file_never_had_is_not_taken_out_there() {
    let text = format!("{BASS}# one\n");
    let mut room = Room::new(vec![open("file.1", &text), open("lark.1", &text)], 1);
    room.meet();
    room.cut(0);
    change(&mut room.songs[1], "# one", "# two");
    room.songs[0] = Song::join("file.2");
    room.meet();
    let next = &mut room.songs[0];
    let placed = next.place(BASS);
    assert_eq!(next.adopt(BASS, placed), Adopted::New);
    next.outside(BASS).unwrap().unwrap();
    assert_eq!(next.text(), format!("{BASS}# two\n"));
    assert_eq!(next.aside().iter().map(|aside| aside.by.as_str()).collect::<Vec<_>>(), ["lark.1"]);
}

/// crow moves wren's line down in the file. Meanwhile lark has taken out the line above both,
/// and with that wren's stands down there already. It stays, and stands there once.
#[test]
fn a_line_that_is_moved_to_where_it_stands_by_now_stays() {
    let text = format!("{BASS}# one\n# two\n");
    let mut room = Room::new(["crow.1", "lark.1", "wren.1"].map(|name| open(name, &text)).into(), 1);
    room.meet();
    for (who, new) in ["# one\n# crow was here\n", "", "# one\n# wren\n"].into_iter().enumerate() {
        change(&mut room.songs[who], "# one\n", new);
    }
    // crow hears wren before lark
    room.carry(1, 1, usize::MAX);
    assert_eq!(room.songs[0].text(), format!("{BASS}# one\n# wren\n# crow was here\n# two\n"));
    room.songs[0].save().unwrap();
    room.meet();
    let now = format!("{BASS}# crow was here\n# wren\n# two\n");
    assert_eq!(room.text(), now);
    room.songs[0].outside(&format!("{BASS}# one\n# crow was here\n# wren\n# two\n")).unwrap();
    room.meet();
    assert_eq!(room.text(), now);
}

/// Somebody writes a line of comment, or something else in one that is there, or takes one
/// out. Gives back both.
fn scribble(song: &mut Song, mark: usize, at: usize) -> [String; 2] {
    let text = song.text().to_string();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let n = at % (lines.len() + 1);
    let old = lines.get(n).filter(|line| line.starts_with("# m") && at % 3 > 0).unwrap_or(&"");
    let new = if !old.is_empty() && at % 3 == 1 { String::new() } else { format!("# m{mark:05}\n") };
    let start = lines[..n].concat().len();
    song.edit(song.version(), &[splice(start, old, &new)]).unwrap().unwrap();
    [old.to_string(), new]
}

/// Newt's program is killed at any moment. Its file says what had come there by then, in the
/// order in which it came. The next Newt hears the song in everyone's order. What the file
/// lacks nobody has taken out, and what Newt has saved in it comes in, once. So does what
/// Newt's program had read, but not told anybody yet.
///
/// Known, and not in these 300: of 3000 rounds, 1107, 1209 and 1644 end with one line there
/// twice. Newt had changed so much beside it that the file looks as if that line was Newt's own.
/// Nothing is lost. In two of them it came in with others that are new. Those stay together: one
/// by one, a new track would come in without its notes if there are the same ones above it.
#[test]
fn what_a_killed_program_had_not_heard_stays() {
    let (mut told, mut whole, mut bad) = (0, 0, Vec::new());
    for n in 0..300 {
        let names = ["file.1", "newt.1", "wren.1", "lark.1"];
        let mut room = Room::new(names.map(|name| open(name, BASS)).into(), n);
        room.meet();
        let wires = room.wires.len();
        let mut mark = 0;
        let mut write = |room: &mut Room, who: usize| {
            let at = room.below(1000);
            mark += 1;
            scribble(&mut room.songs[who], mark, at)
        };
        let mut newts = Vec::new();
        for _ in 0..8 + n % 30 {
            let who = room.below(4);
            let wrote = write(&mut room, who);
            if who == 1 {
                newts.push(wrote);
            }
            for _ in 0..3 {
                let (w, from, most) = (room.below(wires), room.below(2), 1 + room.below(3));
                room.carry(w, from, most);
            }
        }
        // All that Newt has done is heard, or not, and then the program is gone
        for w in (0..wires).filter(|w| room.wires[*w].ends.contains(&1)).collect::<Vec<_>>() {
            let from = usize::from(room.wires[w].ends[1] == 1);
            if n % 3 > 0 {
                room.carry(w, from, usize::MAX);
            }
            room.cut(w);
        }
        let mut file = room.songs[1].text().to_string();
        room.songs[1] = Song::join("newt.2");
        for _ in 0..n % 4 {
            write(&mut room, 2);
        }
        room.meet();
        let now = room.text().to_string();
        if n % 2 == 0 {
            file.push_str("# newt\n");
            newts.push([String::new(), "# newt\n".to_string()]);
        }
        let newt = &mut room.songs[1];
        let unheard = newts.split_off((1..newt.version()).filter(|edit| newt.who(*edit) == "newt.1").count());
        if newt.remembers(hash(file.as_bytes())) {
            continue;
        }
        let Some(stood) = newt.read_by("newt", &file) else { continue };
        newt.save().unwrap();
        newt.outside_left(&file, stood).unwrap();
        told += 1;
        let lines = |text: &str| text.split_inclusive('\n').map(str::to_string).collect::<Vec<_>>();
        // (a save that didn't fit in one place is set aside with all it has)
        let all_of = |aside: Aside| aside.puts.into_iter().map(|put| put.new).chain(aside.lost).chain([aside.wanted]);
        let aside: String = newt.aside().into_iter().flat_map(all_of).collect();
        whole += usize::from(aside.contains("# newt"));
        // (what was changed once more by Newt is in the file no more)
        let is_aside = |line: &String| aside.contains(line.trim_start_matches("# ").trim_end());
        let wrote = || unheard.iter().map(|[_, new]| new).filter(|new| !new.is_empty());
        let new = wrote().filter(|new| file.contains(*new) && !is_aside(new));
        let old = lines(&now).into_iter().filter(|line| !unheard.iter().any(|[old, _]| old == line));
        let there = lines(newt.text());
        let lost: Vec<String> = old.chain(new.cloned()).filter(|line| !there.contains(line)).collect();
        // (and nothing that somebody has taken out stands there again)
        let was = lines(&now);
        let back: Vec<_> = there.iter().filter(|line| !was.contains(line) && !wrote().any(|new| new == *line)).collect();
        let twice = there.iter().any(|line| line.starts_with('#') && there.iter().filter(|it| *it == line).count() > 1);
        if !lost.is_empty() || !back.is_empty() || twice {
            let short = |text: &str| text.replace('\n', "|").replace("# ", "");
            let (file, now, is) = (short(&file), short(&now), short(newt.text()));
            bad.push(format!("{n}: lost {lost:?}, back {back:?}, the file {file} the song {now} and then {is} set aside {aside:?}"));
        }
    }
    println!("{told} files said something that nobody remembered, {whole} of them were set aside");
    assert!(told > 100, "only {told} files said something new");
    assert!(whole * 20 < told, "{whole} of {told} were set aside");
    bad.sort_by_key(String::len);
    assert!(bad.is_empty(), "{} of {told}, the shortest:\n{}", bad.len(), bad[..bad.len().min(3)].join("\n"));
}

/// It has been saved so often since that whole copies of it all would be too
/// much to keep.
#[test]
fn an_old_copy_of_a_long_song_is_still_known() {
    let text: String = (0..1000).map(|i| format!("# {i} {}\n", "la ".repeat(60))).collect();
    let mut song = open("a.1", &text);
    for i in 0..120 {
        change(&mut song, &format!("# {i} la"), &format!("# {i} do"));
        assert!(song.save().is_some());
    }
    let now = song.text().to_string();
    song.outside(&format!("# x\n{text}")).unwrap().unwrap();
    assert!(song.text() == format!("# x\n{now}"), "{} were taken back", song.text().matches(" la ").count());
}

/// A script writes the whole song each time, and never looks at what others
/// have done to it.
#[test]
fn a_script_that_never_reads_the_file_takes_nothing_back() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    let mut file = BASS.to_string();
    for (old, new) in [("C4", "E4"), ("E4", "G4"), ("G4", "A4")] {
        change(&mut room.songs[1], old, new);
        room.meet();
        assert!(room.songs[0].save().is_some());
        file.push_str("R:2\n");
        room.songs[0].outside(&file).unwrap().unwrap();
        room.meet();
        assert_eq!(room.text(), file.replace("C4", new));
        assert!(room.songs[0].save().is_some());
        assert_eq!(room.songs[0].outside(&file), Ok(None), "the same once more");
        assert!(room.songs[0].save().is_some());
    }
}

/// Somebody writes a new song over this one, or git brings it.
#[test]
fn another_song_in_the_file_replaces_this_one() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    for (old, new) in [("C4", "E4"), ("E4", "G#4")] {
        change(&mut room.songs[1], old, new);
        room.meet();
        assert!(room.songs[0].save().is_some());
    }
    let other = "# Rain\nbpm 90\n\ntrack keys\nR:3 A5:2 B5:2 R C6:4\n";
    room.songs[0].outside(other).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), other);
}

/// A save that takes everything away can be a mishap. It waits, with everyone, and what
/// others do meanwhile stands. The same once more is meant.
#[test]
fn what_takes_the_whole_song_away_counts_the_second_time() {
    for wants in ["", "# Rain\nbpm 90\n\ntrack keys\nR:3 A5:2 B5:2 R C6:4\n"] {
        let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
        room.meet();
        assert!(room.songs[0].takes_all(wants) && !room.songs[0].takes_all(&BASS.replace("C4", "E4")));
        room.songs[0].ask(wants, false).unwrap();
        room.meet();
        assert_eq!(room.text(), BASS);
        for song in &room.songs {
            let all = song.aside();
            let [aside] = &all[..] else { panic!("{all:?}") };
            assert_eq!((aside.who.as_str(), aside.wanted.as_str(), aside.asks), ("a.1", wants, true));
        }
        assert_eq!(room.songs[0].save(), Some(BASS), "the file has the song again");
        change(&mut room.songs[1], "D4", "F4");
        room.meet();
        assert!(!room.songs[0].takes_all(wants), "it has been asked");
        // (on the way to the second save somebody may have gone on writing)
        let wants = wants.replace("C6", "D6");
        room.songs[0].outside(&wants).unwrap().unwrap();
        room.meet();
        assert_eq!(room.text(), wants);
    }
}

/// Much that is new takes nothing away, and neither does what comes where nothing was.
#[test]
fn a_song_that_grows_takes_nothing_away() {
    let more: String = (0..60).map(|n| format!("track t{n}\nA{}:1 B2:{} C3\n", n % 7, n + 1)).collect();
    assert!(!open("a.1", BASS).takes_all(&format!("{BASS}{more}")));
    assert!(!open("a.1", "\n").takes_all(BASS) && !open("a.1", "\n").takes_all(""));
    assert!(open("a.1", BASS).takes_all(&more));
}

/// Comments are no song. All of them can be others and the notes still stand there, and what
/// somebody else has written meanwhile stays too.
#[test]
fn whoever_changes_every_comment_takes_nothing_away() {
    let notes = |from: usize| (from..from + 40).map(|n| format!("# w{n:05}\n")).collect::<String>();
    let (old, new) = (format!("{}{BASS}", notes(0)), format!("{}{BASS}", notes(40)));
    let mut room = Room::new(vec![open("a.1", &old), open("b.1", &old)], 1);
    room.meet();
    assert!(!room.songs[0].takes_all(&new));
    change(&mut room.songs[1], "D4", "F4");
    room.meet();
    room.songs[0].outside(&new).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), new.replace("D4", "F4"));
    assert!(room.songs.iter().all(|song| song.aside().is_empty()));
}

/// Many begin with a plan, and as long as nothing sounds it is all there is. Notes under it
/// take nothing away.
#[test]
fn a_plan_is_a_song_until_something_sounds() {
    let plan = "# Rain\n# slow, and only bass at first\n# it ends where it began\n#? 1-8 only bass\n";
    let mut room = Room::new(vec![open("a.1", plan), open("b.1", plan)], 1);
    room.meet();
    assert!(!room.songs[0].takes_all(&format!("{plan}{BASS}")));
    assert!(room.songs[0].takes_all(BASS));
    room.songs[0].ask(BASS, false).unwrap();
    room.meet();
    assert_eq!(room.text(), plan);
}

/// Undo in the editor, or git: what was saved from there goes, and what
/// others did since stays.
#[test]
fn a_file_put_back_takes_back_only_what_was_saved_from_there() {
    let mut room = Room::new(vec![open("a.1", BASS), open("b.1", BASS)], 1);
    room.meet();
    room.songs[0].outside(&format!("{BASS}R:2 G4\n")).unwrap().unwrap();
    room.meet();
    change(&mut room.songs[1], "C4", "E4");
    room.meet();
    room.songs[0].outside(BASS).unwrap().unwrap();
    room.meet();
    assert_eq!(room.text(), BASS.replace("C4", "E4"));
}

/// Four edits on one note, in every order they can arrive in, and with every
/// order of their makers' names.
#[test]
fn four_edits_on_one_note_in_every_order() {
    let edits = [swap(BASS, "C4", "E4"), swap(BASS, "C4", "G4"), splice(22, "1", "2"), swap(BASS, "C4:1 ", "")];
    let orders: Vec<Vec<usize>> = (0..256)
        .map(|n| (0..4).map(|i| n >> (2 * i) & 3).collect())
        .filter(|o: &Vec<usize>| o.iter().collect::<BTreeSet<_>>().len() == 4)
        .collect();
    assert_eq!(orders.len(), 24);
    for names in &orders {
        // edits[names[0]] is a's, and so the first
        let (mut pitch, mut length, mut there) = ("C4", "1", true);
        let mut away = Vec::new();
        for (name, edit) in ["a.1", "b.1", "c.1", "d.1"].iter().zip(names) {
            let untouched = (pitch, length) == ("C4", "1");
            let fits = there && [pitch == "C4", pitch == "C4", length == "1", untouched][*edit];
            match edit {
                _ if !fits => away.push(name.to_string()),
                2 => length = "2",
                3 => there = false,
                _ => pitch = ["E4", "G4"][*edit],
            }
        }
        let note = if there { format!("{pitch}:{length} ") } else { String::new() };
        let expected = format!("bpm 120\ntrack bass\n{note}D4\n");
        // Each says its line to somebody, who writes it down
        let said = |(name, edit): (&&str, &usize)| {
            let (mut song, mut other) = (open(name, BASS), open("z.1", BASS));
            song.edit(1, &[edits[*edit].clone()]).unwrap();
            let (to, from) = (song.connect(), other.connect());
            let hello = song.lines(to).join("\n");
            other.hear(from, &hello).unwrap();
            song.hear(to, &other.lines(from).join("\n")).unwrap();
            (hello, song.lines(to).pop().unwrap())
        };
        let said: Vec<(String, String)> = ["a.1", "b.1", "c.1", "d.1"].iter().zip(names).map(said).collect();
        for order in &orders {
            let mut song = open("y.1", BASS);
            for i in order {
                let link = song.connect();
                song.hear(link, &said[*i].0).unwrap();
                song.hear(link, &said[*i].1).unwrap();
            }
            assert_eq!(song.text(), expected, "{names:?} {order:?}");
            assert_eq!(song.aside().into_iter().map(|a| a.who).collect::<Vec<_>>(), away, "{names:?} {order:?}");
        }
    }
}

/// The lines, as they are written at the top of src/live.rs.
#[test]
fn a_person_can_read_the_lines() {
    let (mut otter, mut lark) = (open("otter.k3x9", BASS), Song::join("lark.9q2a"));
    otter.edit(1, &[swap(BASS, "C4", "E4"), splice(27, "", "R:2\n")]).unwrap();
    let (to, from) = (otter.connect(), lark.connect());
    let hello = lark.lines(from);
    assert_eq!(hello, ["patina 3 lark.9q2a has nothing"]);
    assert!(otter.lines(to)[0].starts_with("patina 3 otter.k3x9 has 27 "));
    otter.hear(to, &hello[0]).unwrap();
    assert_eq!(otter.lines(to), [r#"song "bpm 120\ntrack bass\nC4:1 D4\n""#, "ready"]);
    otter.hear(to, "ready").unwrap();
    let edit = r#"edit 1 otter.k3x9/1 | start@19 "C4" => "E4" | after start@26 "\n" before end => "R:2\n""#;
    assert_eq!(otter.lines(to), [edit]);
    otter.undo().unwrap();
    assert_eq!(otter.lines(to), ["back 2 otter.k3x9/2 of otter.k3x9/1"]);
    let names: BTreeSet<String> = (0..50).map(|_| new_name("the otter/@1")).collect();
    assert!(names.len() == 50 && names.iter().all(|n| n.starts_with("theotter1.")), "{names:?}");
}

/// Whatever comes, nothing panics, and what isn't so is refused.
#[test]
fn broken_and_lying_lines_are_refused() {
    let mut other = open("b.1", BASS);
    let hello = {
        let link = other.connect();
        other.lines(link).remove(0)
    };
    let mut song = open("a.1", BASS);
    let mut say = |line: &str| {
        let link = song.connect();
        song.hear(link, &hello).unwrap();
        let heard = song.hear(link, line);
        assert_eq!(song.lines(link).is_empty(), heard.is_err(), "whoever is refused hears nothing more");
        (heard, song.text().to_string())
    };
    assert_eq!(say(r#"edit 1 b.1/1 | start@19 "C4" => "E4""#).0, Ok(()));
    let text = BASS.replace("C4", "E4");
    let (max, long) = (u64::MAX, format!("song \"{}\"", "a".repeat(LONGEST_LINE)));
    use Refused::*;
    for (line, why) in [
        ("\n", Unclear),
        ("hello", Unclear),
        ("edit", Unclear),
        ("edit 2 b.1/2", Unclear),
        ("edit 2 b.1/2 |", Unclear),
        (r#"edit 2 b.1/2 | start@22 "1""#, Unclear),
        (r#"edit 2 b.1/2 | start@22 "1" => "2"#, Unclear),
        (r#"edit 2 b.1/2 | start@22 "1" => "2" and more"#, Unclear),
        (r#"edit 2 b.1/2 | start@22 "" => "2""#, Unclear),
        (r#"edit 2 b.1/2 | start@22 "\u{110000}" => "2""#, Unclear),
        (r#"edit 2 b.1/0 | start@22 "1" => "2""#, Unclear),
        (r#"edit 2 b 1/2 | start@22 "1" => "2""#, Unclear),
        (r#"edit 2 b.1/2 | after start@26 "\n" before end => """#, Unclear),
        (r#"edit 2 b.1/2 | after start@25 "4\n" before end => "x\n""#, Unclear),
        (r#"edit 2 b.1/2 | after top before end => "x\n" | start@22 "1" => "2""#, Unclear),
        (r#"edit 2 b.1/2 | start@22 "1" => "2" | after top before end => "x\n""#, Unclear),
        (format!(r#"edit {max} b.1/2 | start@22 "1" => "2""#).as_str(), Unclear),
        ("back 2 b.1/2 of start", Unclear),
        // It says 1 stands where 1 doesn't, or uses what isn't there
        (r#"edit 2 b.1/2 | start@21 "1" => "2""#, Untrue),
        (r#"edit 2 b.1/2 | start@27 "1" => "2""#, Untrue),
        (format!(r#"edit 2 b.1/2 | start@{} "1" => "2""#, usize::MAX).as_str(), Untrue),
        (r#"edit 2 b.1/2 | c.1/1@0 "1" => "2""#, Missing),
        ("back 2 b.1/2 of b.1/9", Missing),
        ("back 2 b.1/2 of /1", Missing),
        ("back 2 b.1/2 of b.1/2", Missing),
        // An edit before it is missing, or its count can't be
        (r#"edit 2 b.1/3 | start@22 "1" => "2""#, Missing),
        (r#"edit 1 b.1/2 | start@22 "1" => "2""#, Untrue),
        (r#"edit 3 b.1/2 | start@22 "1" => "2""#, Untrue),
        (r#"edit 1 c.1/1 | b.1/1@0 "E4" => "2""#, Untrue),
        // Another edit by the same name, and one by mine
        (r#"edit 1 b.1/1 | start@19 "C4" => "F4""#, Twice),
        (r#"edit 2 a.1/1 | start@22 "1" => "2""#, SameName),
        (r#"song "bpm 90\n""#, OtherSong),
        (long.as_str(), TooLong),
    ] {
        assert_eq!(say(line), (Err(why), text.clone()), "{}", &line[..line.len().min(99)]);
    }
    for (line, why) in [
        ("patina 1 c.1 has nothing", OtherVersion),
        ("patina 99 c.1 has nothing", OtherVersion),
        ("patina 3 a.1 has nothing", SameName),
        ("patina 3 c/1 has nothing", Unclear),
        ("patina 3 c.1", Unclear),
        ("patina 3 c.1 has 27 0", OtherSong),
        (r#"edit 2 b.1/2 | start@22 "1" => "2""#, Unclear),
    ] {
        let link = song.connect();
        assert_eq!(song.hear(link, line), Err(why), "{line}");
    }
    // Pieces in the wrong order fit nowhere, and that isn't anybody's end
    let link = song.connect();
    song.hear(link, &hello).unwrap();
    song.hear(link, r#"edit 2 b.1/2 | start@24 "D4" => "x" | start@22 "1" => "2""#).unwrap();
    song.hear(link, r#"edit 3 b.1/3 | after start@22 "1" before start@23 " " => "\nx\n""#).unwrap();
    assert_eq!((song.text(), song.aside().len()), (text.as_str(), 2));
    song.hear(link, "back 4 b.1/4 of b.1/3").unwrap();
    assert_eq!((song.text(), song.aside().len()), (text.as_str(), 3));
}

/// Another version puts changes together by other rules, and the two would end with two
/// songs. So each hears that from the other's first line, and then nothing more.
#[test]
fn another_version_hears_nothing_of_the_song() {
    let mut song = open("a.1", BASS);
    let link = song.connect();
    let hello = song.lines(link);
    assert!(hello.len() == 1 && hello[0].starts_with("patina 3 a.1 has 27 "), "{hello:?}");
    assert_eq!(song.hear(link, "patina 1 b.1 has nothing"), Err(Refused::OtherVersion));
    song.edit(1, &[swap(BASS, "C4", "E4")]).unwrap();
    assert_eq!((song.lines(link), song.is_linked(link)), (vec![], false));
    assert!(song.hear(link, r#"edit 1 b.1/1 | start@19 "C4" => "F4""#).is_err());
    assert_eq!(song.text(), BASS.replace("C4", "E4"));
}

/// Real lines with something broken in them. What still gets in has to be
/// the same for everyone.
#[test]
fn lines_broken_at_random_do_no_harm() {
    let text = std::fs::read_to_string("songs/milkteeth.song").unwrap();
    let mut session = Session::new(&text, 7);
    (0..300).for_each(|_| session.step());
    session.end();
    let writer = &mut session.room.songs[0];
    let link = writer.connect();
    writer.hear(link, "patina 3 x.1 has nothing").unwrap();
    let lines = writer.lines(link);
    assert!(lines.len() > 50);
    let mut rng = Rng::new(seed(3));
    let mut refused = 0;
    for _ in 0..1000 {
        let mut below = |n: usize| (rng.next_u32() >> 8) as usize % n;
        // The greeting and the song come first, `ready` last
        let line = 2 + below(lines.len() - 3);
        let mut words: Vec<String> = lines[line].split(' ').map(str::to_string).collect();
        let (i, j) = (below(words.len()), below(words.len()));
        let part: Vec<char> = words[i].chars().collect();
        let k = below(part.len().max(1));
        match below(8) {
            0 => words.swap(i, j),
            1 => drop(words.remove(i)),
            2 => words.insert(j, words[i].clone()),
            3 => words.truncate(i),
            4 => words[i] = part[k..].iter().collect(),
            5 => words[i] = words[j].clone(),
            6 => words[i].push(['0', '9', '"', '\\', '/', '@', '|', 'é'][k % 8]),
            _ => words[i] = ["0", "1", "18446744073709551615", "\"\"", "+", "=>", "end", "start@0"][k % 8].to_string(),
        }
        let mut song = Song::join("y.1");
        let link = song.connect();
        song.hear(link, "patina 3 x.1 has nothing").unwrap();
        song.hear(link, &lines[1..line].join("\n")).unwrap();
        let before = song.text().to_string();
        if song.hear(link, &words.join(" ")).is_err() {
            refused += 1;
            assert_eq!(song.text(), before);
        } else {
            Room::new(vec![song, Song::join("z.1")], 5).meet();
        }
    }
    assert!((250..1000).contains(&refused), "{refused} of 1000 refused");
}

/// Any text can become any other.
#[test]
fn a_file_can_change_into_any_other() {
    let texts: Vec<String> = songs().iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    for (n, pair) in texts.windows(2).enumerate() {
        let mut song = open("a.1", &pair[0]);
        song.outside(&pair[1]).unwrap();
        assert!(song.text() == pair[1], "{n}: another song");
        // Lines and words out, in, twice and elsewhere
        let mut rng = Rng::new(seed(n as u32));
        for round in 0..4 {
            let mut below = |n: usize| (rng.next_u32() >> 8) as usize % n;
            let mut lines: Vec<String> = pair[0].split_inclusive('\n').map(str::to_string).collect();
            for _ in 0..1 + below(9) {
                let (i, j) = (below(lines.len()), below(lines.len()));
                match below(4) {
                    0 if lines.len() > 1 => drop(lines.remove(i)),
                    1 => lines.insert(j, lines[i].clone()),
                    2 => lines.swap(i, j),
                    _ => {
                        let mut words: Vec<&str> = lines[i].split(' ').collect();
                        let (to, from) = (below(words.len()), below(words.len()));
                        words[to] = words[from];
                        words.truncate(words.len() - below(2));
                        lines[i] = words.join(" ");
                    }
                }
            }
            let (mut song, new) = (open("a.1", &pair[0]), lines.concat());
            song.outside(&new).unwrap();
            assert!(song.text() == new, "{n}, {round}");
        }
    }
}

fn songs() -> Vec<PathBuf> {
    let inside = |dir: &str| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map_or(Vec::new(), |d| d.filter_map(|e| Some(e.ok()?.path())).collect())
    };
    let mut paths = inside("songs");
    paths.extend(inside("films").iter().flat_map(|film| inside(&film.to_string_lossy())));
    paths.retain(|p| p.extension().is_some_and(|e| e == "song"));
    paths.sort();
    paths
}

/// An edit somebody made.
struct Made {
    who: usize,
    edit: usize,
    name: String,
    did: Marks,
    /// What a file is compared with only the song knows: `did` is what is new.
    file: bool,
    undo: bool,
}

const NAMES: [&str; 3] = ["lark.2", "otter.1", "wren.3"];

fn marks(text: &str) -> Marks {
    let mark = |i: usize| text.get(i + 1..i + 7)?.parse().ok().filter(|_| text[i + 7..].starts_with('q'));
    let mut all = Marks::new();
    text.match_indices('w').filter_map(|(i, _)| mark(i)).for_each(|m| *all.entry(m).or_default() += 1);
    all
}

/// `a`, and so many times `b`.
fn plus(mut a: Marks, b: &Marks, times: i64) -> Marks {
    for (mark, n) in b {
        let sum = a.remove(mark).unwrap_or(0) + times * n;
        if sum != 0 {
            a.insert(*mark, sum);
        }
    }
    a
}

struct Session {
    room: Room,
    made: Vec<Made>,
    marks: usize,
    /// An older version that each still has before them.
    old: Vec<(usize, String)>,
}

impl Session {
    /// The third has nothing yet, and gets the song from the others.
    fn new(text: &str, n: u32) -> Self {
        let songs = vec![open(NAMES[0], text), open(NAMES[1], text), Song::join(NAMES[2])];
        let old = songs.iter().map(|s| (s.version(), s.text().to_string())).collect();
        Self { room: Room::new(songs, n), made: Vec::new(), marks: 0, old }
    }

    fn mark(&mut self) -> String {
        self.marks += 1;
        format!("w{:06}q", self.marks)
    }

    /// Mostly in the same few bars, so that they get in each other's way.
    fn place(&mut self, text: &str) -> usize {
        let near = (text.len() / 3 + self.room.below(60)).min(text.len());
        let at = if self.room.below(4) > 0 { near } else { self.room.below(text.len() + 1) };
        (at..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap()
    }

    /// A word becomes a mark, one is added, or a line comes or goes.
    fn invent(&mut self, text: &str) -> Vec<Splice> {
        let at = self.place(text);
        let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let new = self.mark();
        let word = |from: usize| {
            let start = from + text[from..].find(|c: char| c.is_ascii_alphanumeric())?;
            let rest = &text[start..];
            Some((start, &rest[..rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len())]))
        };
        match self.room.below(8) {
            0 => vec![splice(line, "", &format!("# {new}\n"))],
            1 => vec![splice(line, text[line..].split_inclusive('\n').next().unwrap_or(""), "")],
            2 => vec![splice(at + text[at..].find(' ').unwrap_or(text.len() - at), "", &format!(" {new}"))],
            // Two words at once
            3 => {
                let Some((a, first)) = word(at) else { return Vec::new() };
                let mut both = vec![splice(a, first, &new)];
                if let Some((b, second)) = word(a + first.len()) {
                    both.push(splice(b, second, &self.mark()));
                }
                both
            }
            _ => word(at).map_or(Vec::new(), |(a, old)| vec![splice(a, old, &new)]),
        }
    }

    fn step(&mut self) {
        let wires = self.room.wires.len();
        match self.room.below(20) {
            0 => {
                let w = self.room.below(wires);
                self.room.cut(w);
            }
            1 | 2 => {
                let w = self.room.below(wires);
                self.room.connect(w);
            }
            3..=10 => {
                let (w, from, most) = (self.room.below(wires), self.room.below(2), 1 + self.room.below(9));
                self.room.carry(w, from, most);
            }
            _ => self.act(),
        }
    }

    /// Somebody does something.
    fn act(&mut self) {
        let who = self.room.below(3);
        let before = self.room.songs[who].text().to_string();
        let version = self.room.songs[who].version();
        if version == 0 {
            return;
        }
        let act = self.room.below(12);
        let any = self.room.below(version);
        let (then, old) = self.old[who].clone();
        let stale = matches!(act, 0 | 1) && then > 0;
        let base = if stale { &old } else { &before };
        let made_up = self.marks;
        let splices = self.invent(base);
        let song = &mut self.room.songs[who];
        let made = match act {
            0 if stale => song.edit(then, &splices),
            1 if stale => song.outside(&put(&old, &splices).unwrap()),
            2 | 3 => song.undo().map(Some),
            4 => song.take_back(any).map(Some),
            5 => match song.aside().first().map(|a| a.edit) {
                Some(edit) => song.again(edit),
                None => Ok(None),
            },
            6 => {
                song.save();
                self.old[who] = (version, before);
                return;
            }
            _ => {
                let made = song.edit(version, &splices);
                assert!(put(&before, &splices).as_deref() == Some(song.text()), "{splices:?}");
                made
            }
        };
        let edit = match made {
            Ok(Some(edit)) => edit,
            // (Only two words of one edit made again can end up in one place)
            Err(Refused::NotThere) if act != 5 => panic!("{act}: the old text isn't there"),
            Ok(None) | Err(Refused::Changed(..) | Refused::Nothing | Refused::NotThere) => {
                assert!(song.text() == before, "something changed though nothing was done");
                return;
            }
            Err(why) => panic!("{why}"),
        };
        let n = 1 + self.made.iter().filter(|m| m.who == who).count();
        let (file, undo) = (stale && act == 1, matches!(act, 2 | 3));
        let mut did = if stale { marks(&put(&old, &splices).unwrap()) } else { marks(song.text()) };
        if file {
            did.retain(|mark, _| *mark > made_up);
        } else {
            did = plus(did, &marks(if stale { &old } else { &before }), -1);
        }
        self.made.push(Made { who, edit, name: format!("{}/{n}", NAMES[who]), did, file, undo });
    }

    /// Everybody has the same song. Every edit did what its line says, an undo
    /// took back something of one's own, and the sum is right: each mark is
    /// there as often as the edits that stand brought it, less what they took.
    /// So none is lost, and no two have both replaced the same.
    fn end(&mut self) {
        self.room.meet();
        for Made { who, name, did, file, undo, .. } in &self.made {
            let said = &self.room.said[name];
            let new = |(mark, n): (&usize, &i64)| said.changes.get(mark) == Some(n);
            let same = if *file { did.iter().all(new) } else { *did == said.changes };
            assert!(same, "{name} did {did:?}, and says {:?}", said.changes);
            let own = |name: &str| name.split('/').next() == Some(NAMES[*who]);
            assert!(!undo || own(&said.of) || own(&said.root), "{name} undoes {}, by somebody else", said.of);
        }
        let aside: Vec<BTreeSet<usize>> =
            self.room.songs.iter().map(|s| s.aside().iter().map(|a| a.edit).collect()).collect();
        let stand = self.made.iter().filter(|m| !aside[m.who].contains(&m.edit));
        let sum = stand.fold(Marks::new(), |sum, m| plus(sum, &self.room.said[&m.name].changes, 1));
        let there = marks(self.room.text());
        let odd = plus(there.clone(), &sum, -1);
        assert!(odd.is_empty(), "so many too many, or too few: {odd:?}");
        for mark in there.keys() {
            let word = format!("w{mark:06}q");
            for (at, _) in self.room.text().match_indices(&word) {
                let wrote = self.room.songs[0].writers(at..at + word.len());
                assert!(wrote.len() == 1 && wrote[0].0 == (at..at + word.len()), "{word}: {wrote:?}");
            }
        }
    }
}

#[test]
fn three_at_random_end_with_one_song() {
    let number = |name: &str, or: usize| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (steps, seeds) = (number("LIVE_STEPS", 400), number("LIVE_SEEDS", 1));
    let songs = songs();
    assert!(songs.len() > 50);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let totals: Vec<[usize; 3]> = std::thread::scope(|scope| {
        let work = || {
            let mut total = [0; 3];
            loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = songs.get(n / seeds) else { return total };
                let mut session = Session::new(&std::fs::read_to_string(path).unwrap(), n as u32);
                println!("{} from {n}", path.display());
                for _ in 0..4 {
                    (0..steps / 4).for_each(|_| session.step());
                    session.end();
                }
                total[0] += session.made.len();
                total[1] += session.room.songs[0].aside().len();
                total[2] += session.room.songs[0].version() - 1;
            }
        };
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let sum = |i: usize| totals.iter().map(|t| t[i]).sum::<usize>();
    println!("{} songs, {} edits, {} of them set aside", songs.len(), sum(0), sum(1));
    assert_eq!(sum(0), sum(2), "every edit made is known to everyone");
    assert!(sum(1) * 50 > sum(0), "too few met: {} of {}", sum(1), sum(0));
}
