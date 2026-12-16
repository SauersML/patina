// Chance and the hand: `C4?0.3` and `human=0.3`.
//
//   track hats kit=909 human=0.4
//   CH:0.5 CH:0.5?0.3 OH:0.5@0.6? R:0.5
//
// Neither draws a random number while the song loads or plays. A throw is a
// hash of the track, the beat and the note, so a song file is the same music
// every time it is rendered, and changing one bar leaves the luck of the
// others alone. `seed=2` on the track is another throw of everything.

use crate::strings::HumanSeed;

/// What `human=1` does at most: seconds off the beat, share of the velocity.
const LATE_S: f64 = 0.03;
const TOUCH: f64 = 0.4;

/// One track's luck.
#[derive(Clone, Copy)]
pub(crate) struct Dice {
    seed: u64,
    human: f64,
}

impl Dice {
    /// Tracks with the same `seed=` lean off the beat together.
    pub fn new(track: &str, seed: Option<u32>, human: f64) -> Self {
        let seed = seed.map_or(HumanSeed::for_track(track).track, |n| HumanSeed::mix(0, n as u64));
        Self { seed, human }
    }

    /// 0 up to 1, for `what` at this beat.
    fn roll(&self, beat: f64, what: &str) -> f64 {
        // (rounded: triplets reach a beat a hair beside it)
        let at = HumanSeed::mix(self.seed, (beat * 4096.0).round() as u64);
        (HumanSeed::mix(at, HumanSeed::for_track(what).track) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// -1 to 1, most often near 0.
    fn wobble(&self, beat: f64, what: [&str; 2]) -> f64 {
        self.roll(beat, what[0]) - self.roll(beat, what[1])
    }

    /// `C4:2?0.3`: the token without its chance, and whether it sits out here.
    pub fn throw(&self, token: String, beat: f64) -> Result<(String, bool), String> {
        // (a lyric has question marks of its own: `=Y-UW?`)
        let note = &token[..token.find('=').unwrap_or(token.len())];
        let Some((head, tail)) = note.split_once('?') else {
            return Ok((token, false));
        };
        let end = tail.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(tail.len());
        let odds = if end == 0 { Some(0.5) } else { odds(&tail[..end]) };
        // (one a token, and a chord is played or not as a whole)
        let misplaced = tail[end..].contains('?') || head.rfind('[') > head.rfind(']');
        let odds = odds.filter(|_| !misplaced).ok_or_else(|| {
            format!(
                "token '{token}': ? is even odds and ?0.3 is 3 times in 10, above 0 and below 1, once \
                 a note, and after the ] of a chord"
            )
        })?;
        let plain = format!("{head}{}{}", &tail[end..], &token[note.len()..]);
        let sits_out = self.roll(beat, &plain) >= odds;
        Ok((plain, sits_out))
    }

    /// Beats this track is late at a beat (early below 0). It belongs to the
    /// beat, not to the note: what is written together stays together, and a
    /// note ends as much off its beat as the next one starts, so legato and
    /// gaps stay as they were.
    pub fn late(&self, beat: f64, bpm: f64) -> f64 {
        // (nothing starts before the song does)
        (self.human * LATE_S * bpm / 60.0 * self.wobble(beat, ["late", "early"])).max(-beat)
    }

    /// Times a note's velocity.
    pub fn touch(&self, beat: f64, note: &str) -> f32 {
        (1.0 + self.human * TOUCH * self.wobble(beat, [note, "touch"])) as f32
    }
}

/// How often a `?` plays: above 0, below 1.
pub(crate) fn odds(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|p| *p > 0.0 && *p < 1.0)
}

#[cfg(test)]
mod tests {
    use super::Dice;
    use crate::song::{parse_song_text, EventKind};

    /// (time, note, velocity) of every note a song starts.
    fn notes(song: &str) -> Vec<(f64, u8, f32)> {
        let song = parse_song_text(song).unwrap_or_else(|e| panic!("{song}: {e}"));
        let on = |e: &crate::song::SongEvent| match e.kind {
            EventKind::NoteOn { note, velocity, .. } => Some((e.time, note, velocity)),
            _ => None,
        };
        song.events.iter().filter_map(on).collect()
    }

    /// A note that sits out is the rest one would have written, on every
    /// kind of track, and the others play as if they had no `?`.
    #[test]
    fn a_note_that_sits_out_is_a_rest() {
        let events = |s: &str| format!("{:?}", parse_song_text(s).unwrap_or_else(|e| panic!("{s}: {e}")).events);
        let dice = Dice::new("a", None, 0.0);
        for (track, note, chance) in [
            ("", "A4:0.5@0.7", "?0.4"),
            ("swing=0.6", "[A4 C5>D5]:0.5", "?"),
            ("guitar", "A2:0.5", "?0.6"),
            ("guitar", "Am:0.5", "?"),
            ("violin", "A4:0.5", "?0.4"),
            ("kit=909", "BD:0.5", "?0.4"),
        ] {
            let (mut asked, mut written, mut out) = (String::new(), String::new(), 0);
            for i in 0..32 {
                let (plain, sits_out) = dice.throw(format!("{note}{chance}"), i as f64 * 0.5).unwrap();
                assert_eq!(plain, note);
                asked += &format!("{note}{chance} ");
                written += if sits_out { "R:0.5" } else { note };
                written += " ";
                out += sits_out as usize;
            }
            assert!((4..=28).contains(&out), "{note}{chance}: {out} of 32 sit out");
            assert_eq!(events(&format!("track a {track}\n{asked}")), events(&format!("track a {track}\n{written}")));
        }
        // a lyric keeps its own question mark
        assert_eq!(dice.throw("A2:2=Y-UW?".into(), 0.0).unwrap(), ("A2:2=Y-UW?".into(), false));
        assert_eq!(dice.throw("A2?0.5:2=Y-UW?".into(), 0.0).unwrap().0, "A2:2=Y-UW?");
    }

    #[test]
    fn luck_is_fair_and_stays_put() {
        for (odds, about) in [("0.1", 200), ("0.5", 1000), ("0.9", 1800)] {
            let n = notes(&format!("track a\n((C4:0.25?{odds})x200)x10\n")).len();
            assert!(n.abs_diff(about) < 90, "?{odds} plays {n} times in 2000");
        }
        // another first bar changes nothing after it, another seed does
        let from_bar_2 = |song: &str| -> Vec<_> { notes(song).into_iter().filter(|n| n.0 > 1.99).collect() };
        let rest = "(C4:0.25? D4:0.25?0.7)x32";
        let song = from_bar_2(&format!("track a\n(C4:0.25?)x16 {rest}"));
        assert_eq!(song, from_bar_2(&format!("track a\nG4 R [C4 E4]:2? {rest}")));
        assert_ne!(song, from_bar_2(&format!("track a seed=1\n(C4:0.25?)x16 {rest}")));
        // two rows of a grid, and two hits on one step, have dice of their own
        let grid = notes("track a kit=909\nBD=????????????????\nSD=????????????????\n");
        let both = grid.windows(2).filter(|w| w[0].0 == w[1].0).count();
        assert!((1..=9).contains(&both), "{both} of 16 steps have both");
        assert!(notes("track a kit=909\n(HH?0.9=????)x250").len().abs_diff(900) < 60);
    }

    #[test]
    fn a_hand_is_near_the_beat_and_keeps_legato() {
        // (120 bpm: half a second a beat)
        let straight = notes("track a vel=0.5\n(C4:0.5 E4:0.5)x100");
        let human = notes("track a vel=0.5 human=1\n(C4:0.5 E4:0.5)x100");
        assert_eq!(straight, notes("track a vel=0.5 human=0 seed=3\n(C4:0.5 E4:0.5)x100"));
        let (mut late, mut touch) = (0.0, 0.0);
        for (a, b) in straight.iter().zip(&human) {
            assert!(a.1 == b.1 && (a.0 - b.0).abs() <= 0.0301 && (b.2 / a.2 - 1.0).abs() <= 0.401, "{a:?} {b:?}");
            late += (a.0 - b.0).powi(2);
            touch += (b.2 / a.2 - 1.0).powi(2) as f64;
        }
        let (late, touch) = ((late / 200.0).sqrt(), (touch / 200.0).sqrt());
        assert!((0.009..0.016).contains(&late) && (0.12..0.21).contains(&touch), "{late} s, {touch}");
        // the gap before each next note is the one written
        let song = parse_song_text("gate 0.9\ntrack a human=1\n(C4:0.5 E4:0.5)x20").unwrap();
        let mut ends = song.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOff { .. })).map(|e| e.time);
        for next in notes("gate 0.9\ntrack a human=1\n(C4:0.5 E4:0.5)x20").iter().skip(1) {
            let gap = next.0 - ends.next().unwrap();
            assert!((gap - 0.025).abs() < 1e-3, "{gap}");
        }
        // one hand on a beat, and one on both tracks with one seed
        let pairs = notes(
            "track a kit=909 human=1 seed=7\nBD=xxxxxxxx\nCH=xxxxxxxx\n\
             track b human=1 seed=7\n(C4:0.25)x8",
        );
        assert!(pairs.chunks(3).all(|c| c.len() == 3 && c[0].0 == c[1].0 && c[1].0 == c[2].0), "{pairs:?}");
    }

    #[test]
    fn a_mistake_is_one_whatever_the_dice_say() {
        for (song, said) in [
            ("track a\nC4?0", "line 2: token 'C4?0': ? is even odds"),
            ("track a\nC4?1", "line 2: token 'C4?1': ? is even odds"),
            ("track a\nC4?0.5?0.5", "line 2: token 'C4?0.5?0.5': ? is even odds"),
            ("track a\n[C4 E4?]:2", "line 2: token '[C4 E4?]:2': ? is even odds"),
            ("track a\nH4?0.0001", "line 2: token 'H4'"),
            ("track a guitar\nH4?0.0001", "line 2: token 'H4'"),
            ("track a violin\nH4?0.0001", "line 2: token 'H4'"),
            ("track a kit=909\nBD?2=x?", "line 2: BD?2=: how often a ?"),
            ("track a human=2\nC4", "line 1: human=2: 0 (a machine) to 1"),
            ("track a seed=-1\nC4", "line 1: seed=-1: a whole number"),
            ("track a guitar human=0.3\nE2", "line 1: human= is for keys, drums and samples"),
        ] {
            let e = parse_song_text(song).err().unwrap_or_else(|| panic!("{song:?} was taken"));
            assert!(e.starts_with(said), "{song:?}: {e}");
        }
    }
}
