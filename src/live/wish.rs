// Wishes: what somebody would like to hear, written where they would like it.
//
//   #? 17-18 less busy
//   C2:1 [C2 G2]:0.5 R:2.5
//
// The song reader takes it for a comment. Everybody else reads it like this, a
// person, an agent and git alike:
//
// - Bars come first and count from 1, and both are meant: `17-18` are two, `17` is
//   one. Without them it is about all that it stands above.
// - It is about the line right under it: notes and `track` lines mean their track, a
//   `section` line its part. Over an empty line, or at the end, it is about the whole
//   song. Comments and other wishes in between don't count.
//
// So the line says whose it is, and the numbers say when, also where that track is still
// silent. Whatever is put in above it, it stays with its line. The numbers are those of
// `m17` in a `section` line: whoever puts in bars before them counts on in both.
//
// Whoever does it does all of it, takes the line out and puts the new notes in, in one
// change: with the line gone nobody sees that something is missing. Of two who do, the
// second finds the line gone, and the rule of live.rs sets all of that change aside.

use crate::hand::{put, Splice};
use crate::song::{strip_comment, DIRECTIVES};
use std::fmt;
use std::ops::Range;

const MARK: &str = "#?";

/// What a wish is about.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum About {
    #[default]
    Song,
    /// A `section`.
    Part(String),
    Track(String),
    /// A phrase, wherever it is played.
    Phrase(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    /// Its line in the text, with the line's end.
    pub at: Range<usize>,
    /// The first bar and the last.
    pub bars: Option<(u32, u32)>,
    pub words: String,
    pub about: About,
    /// The line it is about. Empty: there is none.
    pub under: Range<usize>,
}

impl fmt::Display for Wish {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", said(self.bars, &self.words))?;
        match &self.about {
            About::Song => Ok(()),
            About::Part(name) => write!(f, " (section {name})"),
            About::Track(name) => write!(f, " (track {name})"),
            About::Phrase(name) => write!(f, " (phrase {name})"),
        }
    }
}

/// `17-18 less busy`, on one line whatever the words are.
fn said(bars: Option<(u32, u32)>, words: &str) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match bars {
        Some((a, b)) if a == b => format!("{a} {words}"),
        Some((a, b)) => format!("{a}-{b} {words}"),
        None => words,
    }
}

fn bars(word: &str) -> Option<(u32, u32)> {
    let (a, b) = word.split_once(['-', '–']).unwrap_or((word, word));
    let bar = |s: &str| s.parse::<u32>().ok().filter(|bar| *bar > 0 && s.starts_with(|c: char| c.is_ascii_digit()));
    Some((bar(a)?, bar(b)?)).filter(|(a, b)| a <= b)
}

/// The bars and the words, if this line is a wish.
fn read(line: &str) -> Option<(Option<(u32, u32)>, &str)> {
    let said = line.trim().strip_prefix(MARK)?.trim();
    let (first, rest) = said.split_once(char::is_whitespace).unwrap_or((said, ""));
    match bars(first) {
        Some(bars) if !rest.is_empty() => Some((Some(bars), rest.trim_start())),
        _ => Some((None, said)).filter(|_| !said.is_empty()),
    }
}

/// The wishes in a song's text, from top to bottom.
pub fn wishes(text: &str) -> Vec<Wish> {
    let mut found: Vec<Wish> = Vec::new();
    // Those from here on have not come to their line yet
    let mut open = 0;
    // Whose notes a line of notes is, and the last track, for a lane without a name
    let (mut block, mut track) = (About::Song, About::Song);
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let at = end..end + line.len();
        end = at.end;
        if let Some((bars, words)) = read(line) {
            let words = words.to_string();
            found.push(Wish { at, bars, words, about: About::Song, under: end..end });
            continue;
        }
        let mut words = strip_comment(line).split_whitespace();
        let Some(first) = words.next() else {
            if line.trim().is_empty() {
                open = found.len();
            }
            continue;
        };
        let mut name = || words.next().unwrap_or("").to_string();
        let about = match first {
            "track" => {
                track = About::Track(name());
                block = track.clone();
                block.clone()
            }
            "phrase" => {
                block = About::Phrase(name());
                block.clone()
            }
            "automate" => {
                block = match name().split_once('.') {
                    Some((of, _)) => About::Track(of.to_string()),
                    None => track.clone(),
                };
                block.clone()
            }
            "section" => About::Part(name()),
            _ if DIRECTIVES.contains(&first) => {
                // (their own lines come after these)
                if matches!(first, "bounce" | "bus" | "synth") {
                    block = About::Song;
                }
                About::Song
            }
            _ => block.clone(),
        };
        for wish in &mut found[open..] {
            (wish.about, wish.under) = (about.clone(), at.clone());
        }
        open = found.len();
    }
    found
}

/// A new wish, right above the line that begins at `above`. If it would be about that
/// line and shouldn't, an empty line keeps them apart.
pub fn wish(text: &str, above: usize, bars: (u32, u32), words: &str, about: &About) -> Splice {
    let apart = *about == About::Song && about_line(text, above) != About::Song;
    let new = format!("{MARK} {}\n{}", said(Some(bars), words), if apart { "\n" } else { "" });
    Splice { at: above, old: String::new(), new }
}

/// What a wish would be about, right above the line that begins at `above`.
pub fn about_line(text: &str, above: usize) -> About {
    let probe = Splice { at: above, old: String::new(), new: format!("{MARK} ?\n") };
    let with = put(text, &[probe]).map_or(Vec::new(), |text| wishes(&text));
    with.into_iter().find(|wish| wish.at.start == above).map_or(About::Song, |wish| wish.about)
}

/// The same wish in other words. None: they say nothing.
pub fn reword(text: &str, wish: &Wish, bars: (u32, u32), words: &str) -> Option<Splice> {
    let old = text.get(wish.at.clone())?;
    let end = &old[old.trim_end_matches(['\r', '\n']).len()..];
    let new = format!("{MARK} {}{end}", said(Some(bars), words));
    (!words.trim().is_empty()).then(|| Splice { at: wish.at.start, old: old.to_string(), new })
}

/// Nobody wishes that any more.
pub fn unsay(text: &str, wish: &Wish) -> Option<Splice> {
    let old = text.get(wish.at.clone())?.to_string();
    Some(Splice { at: wish.at.start, old, new: String::new() })
}

/// Do two texts differ only in what the song reader doesn't read? Then whatever plays
/// goes on as it is.
pub fn sounds_same(a: &str, b: &str) -> bool {
    fn heard(text: &str) -> impl Iterator<Item = &str> {
        text.lines().map(|line| strip_comment(line).trim()).filter(|line| !line.is_empty())
    }
    heard(a).eq(heard(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand::{Edit, Hand};
    use crate::live::Song;
    use crate::song::parse_song_text;

    const SONG: &str = "# a small song\nbpm 120\nsection A m1..m3\n\nphrase riff\nE4:1 G4\n\n\
                        track keys\nC4:1 D4 E4 F4\nriff riff\n\n# low\ntrack bass\nC2:2 G2\nC#2:2 G2\n\n\
                        automate keys.cutoff\n500 >4 900\n";

    /// SONG with this line above the one that says `above`.
    fn over(above: &str, line: &str) -> String {
        let at = SONG.find(above).unwrap();
        format!("{}{line}\n{}", &SONG[..at], &SONG[at..])
    }

    fn one(text: &str) -> Wish {
        let mut all = wishes(text);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    #[test]
    fn a_wish_has_bars_and_words() {
        let said = |line: &str| read(line).map(|(bars, words)| (bars, words.to_string()));
        let is = |bars, words: &str| Some((bars, words.to_string()));
        assert_eq!(said("#? 17-18 less busy\n"), is(Some((17, 18)), "less busy"));
        assert_eq!(said("  #?17   a fill,  please \r\n"), is(Some((17, 17)), "a fill,  please"));
        assert_eq!(said("#? 3–4 warmer"), is(Some((3, 4)), "warmer"));
        assert_eq!(said("#? less busy"), is(None, "less busy"));
        // what are no bars are words
        for words in ["18-17 what", "0 what", "+3 what", "4th up", "17", "17-18", "1-2-3 go", "4.5 dB more"] {
            assert_eq!(said(&format!("#? {words}")), is(None, words));
        }
        for none in ["#?", "#?  ", "# ? less", "C4 #? less busy", "# what is this?", ""] {
            assert_eq!(said(none), None, "{none:?}");
        }
    }

    #[test]
    fn it_is_about_the_line_under_it() {
        let about = |above: &str| one(&over(above, "#? 1 less")).about;
        let track = |name: &str| About::Track(name.into());
        assert_eq!(about("track keys"), track("keys"));
        assert_eq!(about("C4:1"), track("keys"));
        assert_eq!(about("riff riff"), track("keys"));
        assert_eq!(about("C2:2"), track("bass"));
        assert_eq!(about("C#2:2"), track("bass"));
        assert_eq!(about("# low"), track("bass"));
        assert_eq!(about("automate"), track("keys"));
        assert_eq!(about("500"), track("keys"));
        assert_eq!(about("E4:1"), About::Phrase("riff".into()));
        assert_eq!(about("section"), About::Part("A".into()));
        assert_eq!(about("bpm"), About::Song);
        assert_eq!(about("\nphrase"), About::Song);
        assert_eq!(one(&format!("{SONG}#? 1 less")).about, About::Song);
        // two for one line, and the line itself
        let text = over("C2:2", "#? 1 less\n#? 2 more");
        let both = wishes(&text);
        assert_eq!(both.iter().map(|w| w.about.clone()).collect::<Vec<_>>(), [track("bass"), track("bass")]);
        assert!(both.iter().all(|w| &text[w.under.clone()] == "C2:2 G2\n"));
        assert_eq!(&text[both[1].at.clone()], "#? 2 more\n");
        assert_eq!(both[1].to_string(), "2 more (track bass)");
    }

    /// Wherever it stands, nothing sounds different, and a hand that moves the note
    /// under it leaves it alone.
    #[test]
    fn the_song_reader_and_the_hand_pass_it_by() {
        let events = |text: &str| format!("{:?}", parse_song_text(text).unwrap_or_else(|e| panic!("{e}\n{text}")).events);
        let plain = events(SONG);
        let starts = SONG.match_indices('\n').map(|(i, _)| i + 1);
        for at in std::iter::once(0).chain(starts) {
            let text = format!("{}#? 1-2 C4 \"less busy {{x}} (\n{}", &SONG[..at], &SONG[at..]);
            assert_eq!(events(&text), plain, "{text}");
            assert!(sounds_same(SONG, &text));
        }
        assert!(!sounds_same(SONG, &SONG.replace("C#2", "D2")));

        let text = over("C2:2", "#? 1 less busy");
        let hand = Hand::read(&text, None).unwrap();
        let low = text.find("C2:2").unwrap();
        let step = hand.steps.iter().position(|s| s.place.from == low).unwrap();
        let moved = hand.edit(step, Edit::Pitch { note: 0, by: 2 }).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(moved.hand.text, text.replace("C2:2", "D2:2"));
    }

    #[test]
    fn what_is_said_is_read_the_same() {
        let above = |line: &str| SONG.find(line).unwrap();
        let bass = About::Track("bass".into());
        let splice = wish(SONG, above("C#2"), (2, 2), " less\n busy ", &bass);
        assert_eq!(splice.new, "#? 2 less busy\n");
        let text = put(SONG, &[splice]).unwrap();
        let said = one(&text);
        assert_eq!((said.bars, said.words.as_str(), &said.about), (Some((2, 2)), "less busy", &bass));
        // in other words, and not at all
        let other = put(&text, &[reword(&text, &said, (2, 3), "busier").unwrap()]).unwrap();
        assert_eq!(one(&other).to_string(), "2-3 busier (track bass)");
        assert_eq!(reword(&text, &said, (2, 3), "  "), None);
        assert_eq!(put(&text, &[unsay(&text, &said).unwrap()]).unwrap(), SONG);
        // about the whole song, above a line that isn't
        let song = "track a\nC4\n";
        let splice = wish(song, 0, (1, 1), "4 more bars", &About::Song);
        assert_eq!(splice.new, "#? 1 4 more bars\n\n");
        assert_eq!(one(&put(song, &[splice]).unwrap()).about, About::Song);
    }

    /// Bring everything from one to the other.
    fn talk(songs: &mut [Song; 2], links: [usize; 2]) {
        loop {
            let said = [songs[0].lines(links[0]), songs[1].lines(links[1])];
            if said.iter().all(Vec::is_empty) {
                break;
            }
            songs[1].hear(links[1], &said[0].join("\n")).unwrap();
            songs[0].hear(links[0], &said[1].join("\n")).unwrap();
        }
        assert_eq!(songs[0].text(), songs[1].text());
    }

    fn together(text: &str) -> ([Song; 2], [usize; 2]) {
        let mut songs = ["lark.1", "wren.1"].map(|name| Song::open(name, text).unwrap());
        let links = [songs[0].connect(), songs[1].connect()];
        talk(&mut songs, links);
        (songs, links)
    }

    /// Two do the same wish, each in one save of a file of their own. One of them has
    /// done it, for both, and nothing of the other's is in the song.
    #[test]
    fn of_two_who_do_it_one_has_done_it() {
        let wished = over("C2:2", "#? 1-2 less busy");
        for (lark, wren) in [
            // the notes under it, those below that, and somewhere else altogether
            ("C2:4\n", "G2:4\n"),
            ("C2:2 G2\nC2:4\n", "C2:4\nC#2:2 G2\n"),
            ("C2:4\nC#2:2 G2\n", "C2:2 G2\nD2:4\n"),
        ] {
            let (mut songs, links) = together(&wished);
            let saves = [lark, wren].map(|notes| SONG.replace("C2:2 G2\nC#2:2 G2\n", notes));
            let made: Vec<usize> =
                songs.iter_mut().zip(&saves).map(|(song, save)| song.outside(save).unwrap().unwrap()).collect();
            talk(&mut songs, links);
            let aside = songs[0].aside();
            assert_eq!(aside.len(), 1, "{lark:?} {wren:?}: {aside:?}");
            let first = usize::from(aside[0].who == "lark.1");
            assert_eq!(songs[0].text(), saves[first], "something of both is in it");
            assert_eq!(aside[0].by, ["lark.1", "wren.1"][first]);

            // thrown back: the old notes return, and so does the wish
            songs[first].take_back(made[first]).unwrap();
            talk(&mut songs, links);
            assert_eq!(songs[0].text(), wished);
        }
    }

    /// It stays with its line while somebody writes above it, and can still be done.
    #[test]
    fn what_is_put_in_above_it_moves_it_along() {
        let (mut songs, links) = together(SONG);
        let bass = About::Track("bass".into());
        let said = wish(SONG, SONG.find("C2:2").unwrap(), (1, 1), "less busy", &bass);
        songs[0].edit(songs[0].version(), &[said]).unwrap().unwrap();
        // at the same time a new track right above this one, and a new first line in it
        let new = SONG.replace("# low\n", "track pad\nC3:8\n\n# low\n").replace("C2:2 G2\n", "R:4\nC2:2 G2\n");
        songs[1].outside(&new).unwrap().unwrap();
        talk(&mut songs, links);
        assert!(songs[0].aside().is_empty());
        let there = one(songs[0].text());
        assert_eq!(there.to_string(), "1 less busy (track bass)");
        // the other one's file gets it, and there it is done
        let file = songs[1].save().unwrap().to_string();
        let done = put(&file, &[unsay(&file, &there).unwrap()]).unwrap().replace("C2:2 G2\n", "C2:4\n");
        songs[1].outside(&done).unwrap().unwrap();
        talk(&mut songs, links);
        assert!(songs[0].aside().is_empty() && wishes(songs[0].text()).is_empty());
        assert_eq!(songs[0].text(), done);
    }
}
