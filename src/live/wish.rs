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
// One that ends with a question mark asks for an answer and not for notes. The answer
// goes behind it, in the same line, and whoever asked takes the line out.
//
//   #? 7 is the D5 meant to be here? yes, it answers the bass
//
// Whoever does it does all of it, takes the line out and puts the new notes in, in one
// change: with the line gone nobody sees that something is missing. Of two who do, the
// second finds the line gone, and the rule of live.rs sets all of that change aside.
// A file that only lacks the line is an older copy, and the wish stays (past.rs).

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
            About::Song => write!(f, " (whole song)"),
            About::Part(name) => write!(f, " (section {name})"),
            About::Track(name) => write!(f, " (track {name})"),
            About::Phrase(name) => write!(f, " (phrase {name})"),
        }
    }
}

impl Wish {
    pub fn asks(&self) -> bool {
        self.words.ends_with('?')
    }

    /// What is said behind this question.
    pub fn answer(&self, question: &str) -> Option<&str> {
        let said = self.words.strip_prefix(question)?.trim();
        (question.ends_with('?') && !said.is_empty()).then_some(said)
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

/// Goes through a song's lines, from the first on.
#[derive(Default)]
struct Reader {
    /// Whose notes a line of notes is.
    block: About,
    /// The last track, for a lane without a name.
    track: About,
}

impl Reader {
    /// What the next line is about. None: the song reader finds nothing there.
    fn about(&mut self, line: &str) -> Option<About> {
        let mut words = strip_comment(line).split_whitespace();
        let first = words.next()?;
        let mut name = || words.next().unwrap_or("").to_string();
        match first {
            "track" => {
                self.track = About::Track(name());
                self.block = self.track.clone();
            }
            "phrase" => self.block = About::Phrase(name()),
            "automate" => {
                self.block = match name().split_once('.') {
                    Some((of, _)) => About::Track(of.to_string()),
                    None => self.track.clone(),
                };
            }
            "section" => return Some(About::Part(name())),
            _ if DIRECTIVES.contains(&first) => {
                // (their own lines come after these)
                if matches!(first, "bounce" | "bus" | "synth") {
                    self.block = About::Song;
                }
                return Some(About::Song);
            }
            _ => {}
        }
        Some(self.block.clone())
    }
}

/// The wishes in a song's text, from top to bottom.
pub fn wishes(text: &str) -> Vec<Wish> {
    let mut found: Vec<Wish> = Vec::new();
    // Those from here on have not come to their line yet
    let mut open = 0;
    let mut reader = Reader::default();
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let at = end..end + line.len();
        end = at.end;
        if let Some((bars, words)) = read(line) {
            let words = words.to_string();
            found.push(Wish { at, bars, words, about: About::Song, under: end..end });
            continue;
        }
        let Some(about) = reader.about(line) else {
            if line.trim().is_empty() {
                open = found.len();
            }
            continue;
        };
        for wish in &mut found[open..] {
            (wish.about, wish.under) = (about.clone(), at.clone());
        }
        open = found.len();
    }
    found
}

/// What the lines at this place are about, each once. Comments are about nothing.
pub fn abouts(text: &str, at: &Range<usize>) -> Vec<About> {
    let (mut reader, mut end, mut all) = (Reader::default(), 0, Vec::new());
    for line in text.split_inclusive('\n') {
        let from = end;
        end += line.len();
        if from >= at.end.max(at.start + 1) {
            break;
        }
        let about = reader.about(line).filter(|_| at.start < end);
        all.extend(about.filter(|about| !all.contains(about)));
    }
    all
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

pub(super) fn is_wish(line: &str) -> bool {
    read(line).is_some()
}

/// `text` without the wishes that `file` has done: their lines are gone there, and what
/// each of them is about is another. None: it has done none, or one is only missing. A
/// question changes no note: it is done with if nothing but such lines is gone.
pub(super) fn done(text: &str, file: &str) -> Option<String> {
    let line = |wish: &Wish| text[wish.at.clone()].trim_end_matches(['\r', '\n']);
    let mut gone = wishes(text);
    gone.retain(|wish| !file.lines().any(|there| there == line(wish)));
    let out: Vec<Splice> = gone.iter().filter_map(|wish| unsay(text, wish)).collect();
    let rest = put(text, &out)?;
    let is_done = |wish: &Wish| {
        matter(text, &wish.about) != matter(file, &wish.about) || wish.words.contains('?') && rest == file
    };
    if gone.is_empty() || !gone.iter().all(is_done) {
        return None;
    }
    Some(rest)
}

/// The lines that decide how this sounds. A track may play any phrase, and to a part or
/// the whole song everything belongs.
fn matter<'a>(text: &'a str, what: &About) -> Vec<&'a str> {
    let mut reader = Reader::default();
    let belongs = |about: About| match what {
        About::Song | About::Part(_) => true,
        About::Track(_) => about == *what || matches!(about, About::Phrase(_)),
        About::Phrase(_) => about == *what,
    };
    let lines = text.lines().filter(|line| reader.about(line).is_some_and(belongs));
    lines.map(|line| strip_comment(line).trim()).collect()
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

    #[test]
    fn lines_are_about_their_track() {
        let about = |line: &str| {
            let at = SONG.find(line).unwrap();
            abouts(SONG, &(at..at + line.len()))
        };
        let track = |name: &str| About::Track(name.into());
        assert_eq!(about("automate"), [track("keys")]);
        assert_eq!(about("C2:2"), [track("bass")]);
        assert_eq!(about("bpm"), [About::Song]);
        assert!(about("# low").is_empty() && abouts(SONG, &(SONG.len()..SONG.len())).is_empty());
        assert!(abouts(SONG, &(0..SONG.len())).contains(&track("bass")));
    }

    /// Wherever it stands, nothing sounds different, and a hand that moves the note
    /// under it leaves it alone.
    #[test]
    fn the_song_reader_and_the_hand_pass_it_by() {
        let read = |text: &str| parse_song_text(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        let events = |text: &str| format!("{:?}", read(text).events);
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

    /// Somebody else was at that note first, and not for the wish: what was written for it is
    /// set aside, and with it that the line is gone. So it's still wished.
    #[test]
    fn a_wish_whose_notes_are_set_aside_stays() {
        let wished = over("C2:2", "#? 1 lower");
        let (mut songs, links) = together(&wished);
        songs[0].outside(&wished.replace("C2:2 G2", "C2:2 A2")).unwrap().unwrap();
        songs[1].outside(&SONG.replace("C2:2 G2", "C2:2 F2")).unwrap().unwrap();
        talk(&mut songs, links);
        let aside = songs[0].aside();
        assert!(aside.len() == 1 && aside[0].who == "wren.1", "{aside:?}");
        assert_eq!(songs[0].text(), wished.replace("C2:2 G2", "C2:2 A2"));
    }

    /// Somebody has only the file. With the line gone and other notes there, it is done; a
    /// copy from before it was said takes nothing away, whatever else is new in it.
    #[test]
    fn whoever_takes_it_out_of_the_file_has_done_it() {
        let wished = |above: &str, about: &str| {
            let mut song = Song::open("lark.1", SONG).unwrap();
            let wish = wish(SONG, SONG.find(above).unwrap(), (1, 1), "less busy", &About::Track(about.into()));
            song.edit(song.version(), &[wish]).unwrap().unwrap();
            let file = song.save().unwrap().to_string();
            assert_eq!(one(&file).to_string(), format!("1 less busy (track {about})"));
            (song, file)
        };
        for (above, about, old, new) in [
            ("C2:2", "bass", "C2:2 G2\n", "C2:4\n"),
            ("C2:2", "bass", "C#2:2 G2", "C#2:4"),
            // what the track plays there is a phrase
            ("riff riff", "keys", "E4:1 G4", "E4:2"),
        ] {
            let (mut song, _) = wished(above, about);
            let done = SONG.replace(old, new);
            let made = song.outside(&done).unwrap().unwrap();
            assert_eq!(song.text(), done);
            // and thrown back, both are there again
            song.take_back(made).unwrap();
            assert_eq!(song.text(), over(above, "#? 1 less busy"));
        }

        let (mut song, file) = wished("C2:2", "bass");
        let keys = |text: &str| text.replace("D4 E4 F4", "D4:3");
        song.outside(&keys(SONG)).unwrap().unwrap();
        assert_eq!(song.text(), keys(&file));
        let (mut song, file) = wished("C2:2", "bass");
        assert_eq!(song.outside(SONG).unwrap(), None);
        assert_eq!(song.text(), file);
    }

    /// Asked, answered in the same line, and gone, with not a note changed.
    #[test]
    fn a_question_is_answered_behind_it() {
        let asked = over("C2:2", "#? 1 is the C2 meant to be here?");
        let question = one(&asked);
        assert!(question.asks() && question.answer(&question.words).is_none());
        let (mut songs, links) = together(SONG);
        songs[0].outside(&asked).unwrap().unwrap();
        talk(&mut songs, links);
        let file = songs[1].save().unwrap().to_string();
        songs[1].outside(&file.replace("here?", "here? yes, it is")).unwrap().unwrap();
        talk(&mut songs, links);
        let there = one(songs[0].text());
        assert_eq!((there.answer(&question.words), there.asks()), (Some("yes, it is"), false));
        // whoever asked takes it out, and that is no old copy
        songs[0].save().unwrap();
        songs[0].outside(SONG).unwrap().unwrap();
        talk(&mut songs, links);
        assert_eq!(songs[1].text(), SONG);

        // and so may somebody who has only read it, whose file said just that before
        let (mut songs, links) = together(SONG);
        songs[0].outside(&asked).unwrap().unwrap();
        talk(&mut songs, links);
        songs[1].save().unwrap();
        songs[1].outside(SONG).unwrap().unwrap();
        assert_eq!(songs[1].text(), SONG);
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
