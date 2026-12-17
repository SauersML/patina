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
    /// The new notes in it.
    pub steps: Vec<usize>,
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
    /// `track`. They may go round: one that comes before the last one is gone back to.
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
            // (notes on one beat are a chord)
            let many = rest.iter().take_while(|t| (t.beat - first.beat).abs() < SAME).count();
            let (chord, later) = rest.split_at(many);
            rest = later;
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
            let mut names: Vec<String> = Vec::with_capacity(many);
            for tone in chord {
                let name = named(by, tone.key, "C", &notes).map_err(|_| "that is off the keyboard".to_string())?;
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let name = if names.len() == 1 { names.remove(0) } else { format!("[{}]", names.join(" ")) };
            let end = first.beat + chord.iter().map(|t| t.beats).fold(0.0, f64::max);
            let beats = round(end - at, 1e4);
            let level = chord.iter().map(|t| t.level).fold(0.0, f32::max).clamp(0.0, 1.0);
            let level = if (level - own).abs() < AS_THE_TRACK { String::new() } else { format!("@{}", number(round(level as f64, 1e2))) };
            words.push(format!("{name}:{}{level}", number(beats)));
            now = Some(at + beats);
        }
        if words.is_empty() {
            return Err("there is no note to write".into());
        }

        let new_line = if self.text.contains("\r\n") { "\r\n" } else { "\n" };
        let splices = vec![Splice { at: block.end, old: String::new(), new: format!("{new_line}{}", words.join(" ")) }];
        let text = put(&self.text, &splices).ok_or("the text has changed")?;
        let hand = self.again(&text)?;
        let steps = self.only_new(&hand, &splices[0], tones)?;
        Ok(Line { hand, steps, splices })
    }

    /// The new notes in `new`, if they are what was meant and all else is played as before.
    fn only_new(&self, new: &Hand, line: &Splice, tones: &[Tone]) -> Result<Vec<usize>, String> {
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
        let mut want: Vec<(i64, i32)> = tones.iter().map(|t| (place(t.beat), t.key)).collect();
        let mut got = Vec::with_capacity(want.len());
        let mut steps = Vec::new();
        for k in mine {
            if let What::Notes { pitches, .. } = &new.steps[k].what {
                got.extend(pitches.iter().map(|p| (place(new.steps[k].beat), p.round() as i32)));
                if !pitches.is_empty() {
                    steps.push(k);
                }
            }
        }
        want.sort_unstable();
        want.dedup();
        got.sort_unstable();
        if want != got {
            return Err("the song would read these notes differently".into());
        }
        Ok(steps)
    }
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
