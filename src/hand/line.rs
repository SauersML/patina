// A line of notes under a track: what somebody sang or tapped in one go.
//
//   track lead patch=sunlead       track lead patch=sunlead
//   C4:1 D4:1 R:2             ->   C4:1 D4:1 R:2
//                                  >16 E4:0.5 G4:0.5 R:1 A4:2@0.6
//
// One breath is one line and one splice, so one step takes it back. It says
// itself where it begins, so it may lie over what the track plays already, and
// what stood there before is played as it was.

use super::text::{named, number, round};
use super::{put, Hand, Splice, SAME};
use crate::drums::kit_for_channel;
use crate::song::places::{By, Step, What};
use crate::song::{strip_comment, DIRECTIVES};

/// A rest longer than this is a place to go to.
const LONG_REST: f64 = 4.0;
/// And one shorter than this is only a number that was rounded.
const NO_REST: f64 = 5e-4;
/// A note this close to the track's own velocity doesn't say its own.
const AS_THE_TRACK: f32 = 0.04;

/// A note to be written. Beats are the song's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub beat: f64,
    pub beats: f64,
    pub key: i32,
    pub level: f32,
}

/// A line that was written.
pub struct Line {
    /// The song now.
    pub hand: Hand,
    pub splices: Vec<Splice>,
}

/// A track in the text.
pub(crate) struct Block<'a> {
    /// Its first line, with everything it is set to.
    pub head: &'a str,
    /// That line's number, which its steps have as their part.
    pub part: usize,
    /// Where its last line of notes ends (or its first line, without any).
    end: usize,
    /// From its first line to there.
    text: &'a str,
}

impl Block<'_> {
    /// `swing` in `swing=0.6`, if the track says it.
    pub fn option(&self, name: &str) -> Option<f64> {
        let value = |word: &str| word.strip_prefix(name)?.strip_prefix('=')?.parse().ok();
        self.head.split_whitespace().find_map(value)
    }
}

impl Hand {
    /// The track called `name` as it is written: the first, if there are two.
    pub(crate) fn block(&self, name: &str) -> Option<Block<'_>> {
        let from = |line: &str| line.as_ptr() as usize - self.text.as_ptr() as usize;
        let mut found: Option<(&str, usize, usize)> = None;
        for (i, line) in self.text.lines().enumerate() {
            let mut words = strip_comment(line).split_whitespace();
            let Some(first) = words.next() else { continue };
            let end = from(line) + line.len();
            found = match found {
                None if first == "track" && words.next() == Some(name) => Some((line, i + 1, end)),
                None => None,
                Some(_) if matches!(first, "track" | "automate" | "phrase" | "bus" | "synth") => break,
                Some(track) if DIRECTIVES.contains(&first) => Some(track),
                Some((head, part, _)) => Some((head, part, end)),
            };
        }
        let (head, part, end) = found?;
        Some(Block { head: strip_comment(head), part, end, text: &self.text[from(head)..end] })
    }

    /// Who plays the track: as its notes say, or its channel while it has none.
    pub(crate) fn player(&self, name: &str) -> Option<By> {
        let part = self.block(name)?.part;
        let channel = self.song.tracks.iter().find(|track| track.0 == name)?.1;
        let bare = if kit_for_channel(channel).is_some() { By::Drums } else { By::Keys };
        Some(self.steps.iter().find(|step| step.part == part).map_or(bare, |step| step.by))
    }

    /// Write these notes, in the order of their beats, as a line of their own under
    /// `track`. They may go round: one that comes before the last one is gone back to. Notes
    /// on one beat may each have their own length and strength.
    pub fn write_line(&self, track: &str, tones: &[Tone]) -> Result<Line, String> {
        let by = self.player(track).ok_or_else(|| format!("there is no track {track}"))?;
        if !matches!(by, By::Keys | By::Drums) {
            return Err(format!("{track} is played by hand, and what is sung can't be written for it yet"));
        }
        let block = self.block(track).ok_or_else(|| format!("there is no track {track} in the text"))?;
        let own = block.option("vel").unwrap_or(0.8) as f32;
        let notes = block.text[block.head.len().min(block.text.len())..].to_string();

        let mut words: Vec<String> = Vec::new();
        // Where the text stands. Each number is counted from there, so that three thirds
        // of a beat are one
        let mut now: Option<f64> = None;
        let mut rest = tones;
        while let Some(first) = rest.first() {
            let many = rest.iter().take_while(|t| (t.beat - first.beat).abs() < SAME).count();
            let (chord, later) = rest.split_at(many);
            rest = later;
            for (beats, level, keys) in together(chord) {
                let at = match now.map(|now| (now, round(first.beat - now, 1e4))) {
                    Some((now, gap)) if gap.abs() < NO_REST => now,
                    Some((now, gap)) if gap > 0.0 && gap <= LONG_REST => {
                        words.push(format!("R:{}", number(gap)));
                        now + gap
                    }
                    _ => {
                        let to = round(first.beat, 1e4);
                        words.push(format!(">{}", number(to)));
                        to
                    }
                };
                let name = |key: &i32| named(by, *key, "C", &notes).map_err(|_| "that is off the keyboard".to_string());
                let names = keys.iter().map(name).collect::<Result<Vec<_>, _>>()?;
                let name = if names.len() == 1 { names[0].clone() } else { format!("[{}]", names.join(" ")) };
                let beats = round(first.beat + beats - at, 1e4);
                let level = if (level - own).abs() < AS_THE_TRACK { String::new() } else { format!("@{}", number(round(level as f64, 1e2))) };
                words.push(format!("{name}:{}{level}", number(beats)));
                now = Some(at + beats);
            }
        }
        if words.is_empty() {
            return Err("there is no note to write".into());
        }

        let new_line = if self.text.contains("\r\n") { "\r\n" } else { "\n" };
        let splices = vec![Splice { at: block.end, old: String::new(), new: format!("{new_line}{}", words.join(" ")) }];
        let text = put(&self.text, &splices).ok_or("the text has changed")?;
        let hand = self.again(&text)?;
        self.only_new(&hand, &splices[0], tones)?;
        Ok(Line { hand, splices })
    }

    /// Are the new notes in `new` what was meant, and is all else played as before?
    fn only_new(&self, new: &Hand, line: &Splice, tones: &[Tone]) -> Result<(), String> {
        let (said, says) = (&self.song.warnings, &new.song.warnings);
        if says.len() > said.len() {
            let news = says.iter().find(|w| !said.contains(w)).unwrap_or(&says[0]);
            return Err(news.clone());
        }
        let range = line.at..line.at + line.new.len();
        let is_new = |k: &usize| range.contains(&new.steps[*k].place.from);
        let (mine, others): (Vec<usize>, Vec<usize>) = (0..new.steps.len()).partition(is_new);
        let same = others.len() == self.steps.len() && self.steps.iter().zip(&others).all(|(a, k)| plays_as(a, &new.steps[*k]));
        if !same {
            return Err("something else in the song would change with it".into());
        }
        // (a key can't be struck twice at once)
        let is_first = |(i, t): (usize, &Tone)| {
            let again = tones[..i].iter().any(|o| (o.beat - t.beat).abs() < SAME && o.key == t.key);
            (!again).then_some((place(t.beat), t.key, t.beats, t.level.clamp(0.0, 1.0)))
        };
        let mut want: Vec<(i64, i32, f64, f32)> = tones.iter().enumerate().filter_map(is_first).collect();
        let mut got = Vec::with_capacity(want.len());
        for k in mine {
            let step = &new.steps[k];
            if let What::Notes { pitches, vel, .. } = &step.what {
                got.extend(pitches.iter().map(|p| (place(step.beat), p.round() as i32, step.end - step.beat, *vel)));
            }
        }
        want.sort_by_key(|note| (note.0, note.1));
        got.sort_by_key(|note| (note.0, note.1));
        let same = |(a, b): (&(i64, i32, f64, f32), &(i64, i32, f64, f32))| {
            (a.0, a.1) == (b.0, b.1) && (a.2 - b.2).abs() < 1e-3 && (a.3 - b.3).abs() < 1.5 * AS_THE_TRACK
        };
        if want.len() != got.len() || !want.iter().zip(&got).all(same) {
            return Err("the song would read these notes differently".into());
        }
        Ok(())
    }
}

/// The notes of one beat, those together that are as long and as strong as each other. The
/// longest come first, so that the line goes on from where the shortest end.
fn together(chord: &[Tone]) -> Vec<(f64, f32, Vec<i32>)> {
    let mut all: Vec<(f64, f32, Vec<i32>)> = Vec::new();
    for (i, tone) in chord.iter().enumerate() {
        if chord[..i].iter().any(|other| other.key == tone.key) {
            continue;
        }
        let level = round(tone.level.clamp(0.0, 1.0) as f64, 1e2) as f32;
        match all.iter_mut().find(|one| (one.0 - tone.beats).abs() < SAME && one.1 == level) {
            Some(one) => one.2.push(tone.key),
            None => all.push((tone.beats, level, vec![tone.key])),
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all
}

/// A beat, so that two that are the same are equal.
fn place(beat: f64) -> i64 {
    (beat * 1e3).round() as i64
}

/// Whether both are heard alike. (Lines below a new one have other numbers, and a lane's
/// formula may run to the song's new end.)
fn plays_as(a: &Step, b: &Step) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < SAME || (a.is_nan() && b.is_nan());
    (a.channel, a.by) == (b.channel, b.by)
        && near(a.beat, b.beat)
        && (a.by == By::Lane || near(a.end, b.end))
        && a.what == b.what
}

#[cfg(test)]
mod tests {
    use super::super::back;
    use super::*;

    fn tone(beat: f64, beats: f64, key: i32, level: f32) -> Tone {
        Tone { beat, beats, key, level }
    }

    fn written(song: &str, track: &str, tones: &[Tone]) -> Result<String, String> {
        let hand = Hand::read(song, None).unwrap_or_else(|e| panic!("{song:?}: {e}"));
        let line = hand.write_line(track, tones)?;
        assert_eq!(put(&line.hand.text, &back(&line.splices)).as_deref(), Some(song), "it can't be taken back");
        Ok(line.hand.text)
    }

    #[test]
    fn one_breath_is_one_line() {
        let song = "bpm 120\ntrack lead vel=0.7\nC4:1 D4:1 # so far\n\nset reverb_wet=0.1\ntrack bass\nC2:4\n";
        let tones = [tone(16.0, 0.5, 64, 0.7), tone(16.5, 0.5, 67, 0.7), tone(18.0, 2.0, 69, 0.6)];
        let then = song.replace("# so far", "# so far\n>16 E4:0.5 G4:0.5 R:1 A4:2@0.6");
        assert_eq!(written(song, "lead", &tones), Ok(then));
        // the last track of a file that ends without a new line, and one with no note yet
        assert_eq!(written("track a\nC4", "a", &tones[..1]), Ok("track a\nC4\n>16 E4:0.5@0.7".into()));
        assert_eq!(written("track a\r\ntrack b\r\nC4\r\n", "a", &tones[..1]), Ok("track a\r\n>16 E4:0.5@0.7\r\ntrack b\r\nC4\r\n".into()));
    }

    #[test]
    fn it_lies_over_what_is_there_and_goes_round() {
        let song = "round 2 bars\ntrack lead\n(C4:1 R:1)x4\ntrack z\nC2\nautomate z.cutoff\n500 900:8\n";
        let tones = [tone(7.0, 1.0, 72, 0.8), tone(0.0, 1.0, 71, 0.8), tone(6.0, 0.5, 60, 0.8)];
        let then = song.replace(")x4", ")x4\n>7 C5:1 >0 B4:1 >6 C4:0.5");
        assert_eq!(written(song, "lead", &tones), Ok(then));
    }

    #[test]
    fn each_note_of_a_chord_has_its_own_length() {
        let chord = [tone(0.0, 2.0, 58, 0.7), tone(0.0, 2.0, 61, 0.7), tone(0.0, 3.5, 64, 0.5), tone(2.0, 1.5, 63, 0.7)];
        let song = "track z\nC2\ntrack a\n";
        assert_eq!(written(song, "a", &chord), Ok(format!("{song}>0 E4:3.5@0.5 >0 [A#3 C#4]:2@0.7 D#4:1.5@0.7\n")));
        // and the same key twice at once is one note
        let twice = [tone(4.0, 1.0, 60, 0.8), tone(4.0, 2.0, 60, 0.8)];
        assert_eq!(written(song, "a", &twice), Ok(format!("{song}>4 C4:1\n")));
    }

    #[test]
    fn three_thirds_are_a_beat() {
        let third = |k: i32| tone(4.0 + k as f64 / 3.0, 1.0 / 3.0, 60 + k, 0.8);
        let tones: Vec<Tone> = (0..6).map(third).collect();
        let then = "track a\n>4 C4:0.3333 C#4:0.3334 D4:0.3333 D#4:0.3333 E4:0.3334 F4:0.3333\ntrack z\nC2\n";
        assert_eq!(written("track a\ntrack z\nC2\n", "a", &tones), Ok(then.into()));
    }

    #[test]
    fn it_is_spelled_as_the_track_is() {
        let tones = [tone(4.0, 1.0, 63, 0.8)];
        assert_eq!(written("track a\nBb3:1\n", "a", &tones), Ok("track a\nBb3:1\n>4 Eb4:1\n".into()));
        assert_eq!(written("track a\nF#3:1\n", "a", &tones), Ok("track a\nF#3:1\n>4 D#4:1\n".into()));
        let hits = [tone(0.0, 0.5, 36, 0.8), tone(0.0, 0.5, 42, 0.8), tone(1.0, 0.5, 38, 0.8)];
        let song = |line: &str| format!("track k kit=909\n{line}track z\nC2\n");
        assert_eq!(written(&song(""), "k", &hits), Ok(song(">0 [BD CH]:0.5 R:0.5 SD:0.5\n")));
    }

    #[test]
    fn it_says_why_not() {
        let tones = [tone(4.0, 1.0, 63, 0.8)];
        let says = |song: &str, track: &str, tones: &[Tone]| written(song, track, tones).unwrap_err();
        assert!(says("track a\nC4\n", "b", &tones).contains("no track b"));
        assert!(says("track a\nC4\n", "a", &[]).contains("no note"));
        assert!(says("track a violin\nG4\n", "a", &tones).contains("by hand"));
        assert!(says("track a\nC4\n", "a", &[tone(4.0, 1.0, 130, 0.8)]).contains("keyboard"));
    }
}
