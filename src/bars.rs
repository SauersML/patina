// Counting in bars: the song format's `meter` lines, and places like `m17`.
//
//   meter 7/8                  # from the start
//   meter 4/4 from m9          # a change, at a bar (or a beat on a bar line)
//   section CHORUS m9..m17     # eight bars, m17 not included
//
// Bars count from m1, which starts on beat 0. A beat stays a quarter note in
// every meter, as it is for `bpm` and note lengths: a bar of 7/8 is 3.5 beats.
// A song with no meter line counts in 4/4.

/// How far from a bar line, in beats, still counts as on it: three notes
/// of 0.333 do not quite make one beat.
const NEAR: f64 = 0.02;

/// The meters of a song, first to last.
#[derive(Clone, Debug)]
pub struct Bars {
    meters: Vec<Meter>,
    /// The song has a meter line, so its `|` have to be bar lines.
    written: bool,
}

#[derive(Clone, Copy, Debug)]
struct Meter {
    /// The first bar in this meter, and the beat it starts on.
    bar: u32,
    beat: f64,
    /// Beats in a bar.
    length: f64,
    /// 7/8 as (7, 8).
    signature: (u32, u32),
}

impl Default for Bars {
    fn default() -> Self {
        Self { meters: vec![Meter { bar: 1, beat: 0.0, length: 4.0, signature: (4, 4) }], written: false }
    }
}

impl Bars {
    /// What follows `meter` on its line: `7/8`, or `4/4 from m9`.
    pub fn change(&mut self, words: &[&str]) -> Result<(), String> {
        let (meter, from) = match words {
            [meter] => (*meter, None),
            [meter, "from", place] => (*meter, Some(*place)),
            _ => return Err("a meter is written meter 7/8, a later one meter 4/4 from m9".into()),
        };
        let signature = meter
            .split_once('/')
            .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)))
            .filter(|(n, d)| (1..=64).contains(n) && [1, 2, 4, 8, 16, 32].contains(d))
            .ok_or_else(|| format!("'{meter}' is not a meter, e.g. 4/4, 3/4 or 7/8"))?;
        let length = signature.0 as f64 * 4.0 / signature.1 as f64;
        let last = self.meters[self.meters.len() - 1];
        match from {
            None if self.written => {
                return Err(format!("the song has a meter already; say where it changes: meter {meter} from m9"));
            }
            None => self.meters[0] = Meter { length, signature, ..self.meters[0] },
            Some(place) => {
                let beat = self
                    .beat(place)
                    .or_else(|| place.parse().ok().filter(|b: &f64| b.is_finite()))
                    .ok_or_else(|| format!("'{place}' is not a bar like m9 or a beat"))?;
                let bars = (beat - last.beat) / last.length;
                if bars < 0.5 || (bars - bars.round()).abs() > 1e-6 {
                    return Err(format!(
                        "meter {meter} from {place}: a change comes on a bar line after m{}",
                        last.bar
                    ));
                }
                self.meters.push(Meter { bar: last.bar + bars.round() as u32, beat, length, signature });
            }
        }
        self.written = true;
        Ok(())
    }

    /// Whether the song has a `meter` line.
    pub fn written(&self) -> bool {
        self.written
    }

    /// The beat bar `m17` starts on (None: not a bar's name).
    pub fn beat(&self, place: &str) -> Option<f64> {
        let bar: u32 = place.strip_prefix('m')?.parse().ok()?;
        let m = self.meters.iter().rfind(|m| m.bar <= bar)?;
        Some(m.beat + (bar - m.bar) as f64 * m.length)
    }

    /// The meters, each with the beat it starts on: 7/8 is (7, 8).
    pub fn signatures(&self) -> impl Iterator<Item = (f64, (u32, u32))> + '_ {
        self.meters.iter().map(|m| (m.beat, m.signature))
    }

    /// The first bar line at or after `beat`: the bar it opens, and its beat.
    pub fn line_after(&self, beat: f64) -> (u32, f64) {
        let m = self.meters.iter().rfind(|m| m.beat <= beat + NEAR).unwrap_or(&self.meters[0]);
        let bars = ((beat - NEAR - m.beat) / m.length).ceil().max(0.0);
        (m.bar + bars as u32, m.beat + bars * m.length)
    }

    /// The beat to play from so that what comes on `beat` has a bar before it: the
    /// start of the bar before its own, or of the song.
    pub fn bar_before(&self, beat: f64) -> f64 {
        let own = self.line_before(beat);
        if own > 0.0 { self.line_before(own - 2.0 * NEAR) } else { 0.0 }
    }

    /// The beat of the last bar line at or before `beat`.
    pub fn line_before(&self, beat: f64) -> f64 {
        let at = (beat + NEAR).max(0.0);
        let m = self.meters.iter().rfind(|m| m.beat <= at).unwrap_or(&self.meters[0]);
        m.beat + ((at - m.beat) / m.length).floor() * m.length
    }

    /// What is wrong with a `|` on this beat, if the song has a meter line.
    pub fn misplaced(&self, beat: f64) -> Option<String> {
        let m = self.meters.iter().rfind(|m| m.beat <= beat + NEAR).filter(|_| self.written)?;
        let bar = ((beat + NEAR - m.beat) / m.length).floor();
        let into = beat - m.beat - bar * m.length;
        (into > NEAR).then(|| {
            let into = (into * 1000.0).round() / 1000.0;
            format!("`|` comes {into} beats into bar m{}, which has {}", m.bar + bar as u32, m.length)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::song::parse_song_text;

    /// Bars are only names for beats, wherever the meter lines stand.
    #[test]
    fn bars_are_names_for_beats() {
        let events = |s: &str| format!("{:?}", parse_song_text(s).unwrap_or_else(|e| panic!("{e}")).events);
        let in_bars = "section B m5..m7\ntrack a\n\
                       C4 >m3 D4 >B E4 >m5+1.5 F4 >B-0.5 G4 >B.end A4\n\
                       automate cutoff\n500 >m6 900\n\
                       meter 7/8\nmeter 4/4 from m5\n";
        let in_beats = "section B 14..22\ntrack a\n\
                        C4 >7 D4 >14 E4 >15.5 F4 >13.5 G4 >22 A4\n\
                        automate cutoff\n500 >18 900\n";
        assert_eq!(events(in_bars), events(in_beats));
        // no meter line is 4/4, and a section may be called what it likes
        assert_eq!(events("track a\n>m3 C4"), events("track a\n>8 C4"));
        assert_eq!(events("section m3 1..2\ntrack a\n>m3 C4"), events("track a\n>1 C4"));
    }

    #[test]
    fn a_place_to_play_from_is_a_bar_early() {
        let bars = |text: &str| parse_song_text(text).unwrap().clock.bars;
        // bars of 3.5 beats up to m5 on beat 14, then of 4
        let odd = bars("meter 7/8\nmeter 4/4 from m5\ntrack a\nC4\n");
        for (beat, from) in [(-1.0, 0.0), (3.0, 0.0), (3.6, 0.0), (7.0, 3.5), (13.9, 7.0), (13.99, 10.5), (17.0, 10.5), (18.0, 14.0)] {
            assert!((odd.bar_before(beat) - from).abs() < 1e-9, "beat {beat}: {}", odd.bar_before(beat));
        }
        assert_eq!(bars("track a\nC4\n").bar_before(9.0), 4.0);
        for (beat, line) in [(-1.0, 0.0), (3.4, 0.0), (3.5, 3.5), (13.9, 10.5), (14.0, 14.0), (19.0, 18.0)] {
            assert!((odd.line_before(beat) - line).abs() < 1e-9, "beat {beat}: {}", odd.line_before(beat));
        }
    }

    /// Without a meter line a song plays as it always has: a `|` may stand
    /// anywhere and says nothing, and `>m3` goes to the section of that name.
    #[test]
    fn a_song_without_a_meter_is_left_alone() {
        let song = parse_song_text(
            "bpm 120\nsection m3 1..2\nsection B 4..7.5\ntrack a\n\
             C4 | D4:0.5 | | E4 >B F4 | G4:3.3 |\n>m3 A4 | B4:0.7 |\n",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let notes: Vec<(u8, i32)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                crate::song::EventKind::NoteOn { note, .. } => Some((note, (e.time * 1e3).round() as i32)),
                _ => None,
            })
            .collect();
        // (ms: beats 0, 1 and 1, 1.5, 2, 4 and 5, half a second each)
        let want = [(60, 0), (62, 500), (69, 500), (64, 750), (71, 1000), (65, 2000), (67, 2500)];
        assert_eq!(notes, want);
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
    }

    #[test]
    fn a_meter_that_cannot_be_says_why() {
        for (song, why) in [
            ("meter 4/5", "not a meter"),
            ("meter 0/4", "not a meter"),
            ("meter", "is written"),
            ("meter 3/4\nmeter 4/4", "line 2: the song has a meter already"),
            ("meter 3/4 from 5", "on a bar line after m1"),
            ("meter 3/4 from m1", "on a bar line after m1"),
            ("meter 3/4 from m5\nmeter 4/4 from m3", "on a bar line after m5"),
            ("meter 3/4 from here", "not a bar like m9"),
            ("track a\n>m0 C4", "invalid seek '>m0'"),
            ("track a\n>m1-1 C4", "before the song starts"),
        ] {
            let e = parse_song_text(song).err().unwrap_or_else(|| panic!("{song:?} was taken"));
            assert!(e.contains(why), "{song:?}: {e}");
        }
    }

    /// With a meter line, a miscounted bar is reported once per track.
    #[test]
    fn a_bar_line_off_its_bar_is_reported() {
        let warnings = |s: &str| parse_song_text(s).unwrap_or_else(|e| panic!("{e}")).warnings;
        let short = "track a\nC4 D4 E4 F4 | C4 D4 E4 |\nC4 D4 E4 F4 |\ntrack b\n| C4:0.333 C4:0.333 C4:0.333 R:3 |\n";
        assert!(warnings(short).is_empty());
        let w = warnings(&format!("meter 4/4\n{short}"));
        assert_eq!(w, ["line 3: `|` comes 3 beats into bar m2, which has 4"]);
        assert!(warnings("meter 3/4\nmeter 7/8 from m2\ntrack a\nC4:3 | C4:3.5 |").is_empty());
        // in a phrase played twice as fast, a `|` falls inside a bar
        assert!(warnings("meter 4/4\nphrase p\nC4:4 | D4:4\ntrack a\np*0.5 | p |").is_empty());
    }
}
