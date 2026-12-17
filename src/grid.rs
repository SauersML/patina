// Drum step grids: one row a drum, one character a step.
//
//   track beat kit=909
//   BD=x...
//   SD=....6..2....6...
//   HH@0.4=x5x5x5o.x5x5x5x5
//   |
//   SD@0.2>0.7=xxxxxxxxxxxxxxxx
//
// A piece of the song format (song.rs) that, like phrases (compose.rs),
// only turns tokens into other tokens: a hit becomes the `BD:0.25` and a gap
// the `R:0.25` one would have typed, so a grid has no sound of its own. The
// rows of a bar play together, and only `|` (or anything that is no row)
// starts the next bar. A mistake is refused, not played.

use crate::compose::{Played, Step};
use crate::drums::DrumVoice;
use crate::song::places::Place;

/// The longest row of a bar, its repeats included.
const MAX_STEPS: usize = 1024;

/// Ends a bar without being a bar line: put around a repeated group.
pub(crate) const BREAK: &str = "||";

/// The bar being written: the rows it has so far.
pub(crate) struct Bar {
    /// Beats a step, in a row that does not give its length.
    step: f64,
    length: f64,
    rows: Vec<Row>,
}

struct Row {
    /// As written, with its pitch: `BD+5`.
    name: String,
    drum: DrumVoice,
    pitch: String,
    /// In beats, as are the places of its hits.
    length: f64,
    hits: Vec<f64>,
    steps: Vec<Step>,
}

impl Default for Bar {
    fn default() -> Self {
        Self::new(0.25)
    }
}

impl Bar {
    pub fn new(step: f64) -> Self {
        Self { step, length: 0.0, rows: Vec::new() }
    }

    pub fn close(&mut self) {
        self.length = 0.0;
        self.rows.clear();
    }

    /// Add a row: the tokens that play it, and what earlier rows still have
    /// to play if this one makes the bar longer.
    pub fn row(&mut self, token: &str, place: Place) -> Result<Vec<Step>, String> {
        let mut row = Row::parse(token, self.step)?;
        for (_, played) in &mut row.steps {
            played.place = place;
        }
        let name = &row.name;
        if let Some(r) = self.rows.iter().find(|r| (r.drum, &r.pitch) == (row.drum, &row.pitch)) {
            return Err(format!("{name}= after {}= in one bar: put a | before it to start the next bar", r.name));
        }
        let before = self.length;
        let bar = before.max(row.length);
        let times = |length: f64| (bar / length).round() as usize;
        let fits = |length: f64| (bar / length - (bar / length).round()).abs() < 1e-6;
        if !self.rows.is_empty() && !(fits(row.length) && fits(before)) {
            return Err(format!(
                "{name}= is {} beats long in a bar of {}: the rows of a bar are as long as each other, or \
                 fit a whole number of times",
                rounded(row.length),
                rounded(before)
            ));
        }
        let too_long = |r: &Row| r.steps.len().saturating_mul(times(r.length)) > MAX_STEPS;
        if self.rows.iter().chain([&row]).any(too_long) {
            return Err(format!("{name}= makes a bar of over {MAX_STEPS} steps"));
        }
        // one drum, or one pair of hats, is struck once at a time
        let hits = |r: &Row| -> Vec<f64> {
            (0..times(r.length)).flat_map(|k| r.hits.iter().map(move |h| h + k as f64 * r.length)).collect()
        };
        for r in self.rows.iter().filter(|r| struck(r.drum) == struck(row.drum)) {
            let theirs = hits(r);
            if let Some(at) = hits(&row).iter().find(|a| theirs.iter().any(|b| (*a - b).abs() < 1e-6)) {
                return Err(format!(
                    "{name}= and {}= both hit {} beats into the bar, and they are one instrument",
                    r.name,
                    rounded(*at)
                ));
            }
        }

        let mut out: Vec<Step> = Vec::new();
        let mut play = |steps: &[Step], times: usize, back: f64| {
            let first = out.len();
            for _ in 0..times {
                out.extend_from_slice(steps);
            }
            if let Some((_, played)) = out.get_mut(first) {
                played.back = back;
            }
        };
        play(&row.steps, times(row.length), before);
        for r in &self.rows {
            play(&r.steps, times(r.length) - (before / r.length).round() as usize, bar - before);
        }
        self.rows.push(row);
        self.length = bar;
        Ok(out)
    }
}

impl Row {
    /// `BD+5:4@0.7=x..x..x.`: pitch, beats and level can each be left out.
    /// `@0.2>0.7` swells (or fades) from the row's first step to its last.
    fn parse(token: &str, step: f64) -> Result<Self, String> {
        let (head, written) = token.split_once('=').unwrap_or((token, ""));
        let (name, level) = head.split_once('@').unwrap_or((head, "1"));
        let (name, beats) = name.split_once(':').map_or((name, None), |(n, b)| (n, Some(b)));
        let (drum, pitch) = drum(name).ok_or_else(|| format!("'{name}' is not a drum"))?;
        let above_0 = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0);
        let loud = |v: &str| {
            let refused = || format!("{name}@{level}=: a row's level is above 0, up to 1, or two of them: @0.2>0.7");
            above_0(v).filter(|l| *l <= 1.0).ok_or_else(refused)
        };
        let (first, last) = level.split_once('>').unwrap_or((level, level));
        let (first, last) = (loud(first)?, loud(last)?);

        let pattern = if written.contains('/') {
            even(written).ok_or_else(|| {
                format!("{name}={written}: hits/steps, e.g. 5/16, or 5/16+2 to start two steps later")
            })?
        } else {
            written.chars().filter(|c| *c != '\'').collect()
        };
        if pattern.is_empty() {
            return Err(format!("{name}= has no steps: x is a hit, . a gap"));
        }
        let length = match beats {
            Some(b) => above_0(b).ok_or_else(|| format!("{name}:{b}=: the row's length in beats"))?,
            None => step * pattern.len() as f64,
        };
        let step = length / pattern.len() as f64;
        let swell = (last - first) / (pattern.len() - 1).max(1) as f64;

        let both_hats = name.to_ascii_uppercase().starts_with("HH");
        let open = format!("OH{pitch}");
        let mut hits = Vec::new();
        let mut steps = Vec::with_capacity(pattern.len());
        for (i, c) in pattern.into_iter().enumerate() {
            let what = if "oO".contains(c) { open.as_str() } else { name };
            let token = match c {
                '.' => format!("R:{step}"),
                'o' | 'O' if !both_hats => {
                    return Err(format!("{name}=: '{c}' is an open hat, and goes in a row named HH="));
                }
                'x' | 'o' => format!("{what}:{step}"),
                'X' | 'O' => format!("{what}:{step}@1"),
                '1'..='9' => format!("{what}:{step}@{}", (c as u8 - b'0') as f32 / 9.0),
                _ => {
                    return Err(format!(
                        "{name}=: '{c}' is not a step. x is a hit, X an accent, 1 to 9 a hit at that many \
                         ninths, . a gap, and ' only groups them"
                    ));
                }
            };
            if c != '.' {
                hits.push(i as f64 * step);
            }
            let level = first + swell * i as f64;
            steps.push((token, Played { vel: level as f32, ..Played::AS_WRITTEN }));
        }
        Ok(Self { name: name.to_string(), drum, pitch: pitch.to_string(), length, hits, steps })
    }
}

/// Whether a token is a row: a drum's name, and a `=`.
pub(crate) fn is_row(token: &str) -> bool {
    token.split_once('=').is_some_and(|(head, _)| drum(head).is_some())
}

/// The drum that `BD+5` begins with, and what follows its name.
fn drum(head: &str) -> Option<(DrumVoice, &str)> {
    let end = head.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(head.len());
    Some((DrumVoice::from_name(&head[..end])?, &head[end..]))
}

/// The instrument behind a drum's name: both hats are one pair of cymbals.
fn struck(drum: DrumVoice) -> DrumVoice {
    if drum == DrumVoice::OpenHat { DrumVoice::ClosedHat } else { drum }
}

/// `5/16`: five hits over 16 steps, as evenly as they go (Bjorklund's way,
/// so 3/8 is x..x..x.), and with `+2` two steps later.
fn even(spec: &str) -> Option<Vec<char>> {
    let (hits, rest) = spec.split_once('/')?;
    let (steps, later) = rest.split_once('+').unwrap_or((rest, "0"));
    let (hits, steps, later): (usize, usize, usize) =
        (hits.parse().ok()?, steps.parse().ok()?, later.parse().ok()?);
    if hits == 0 || hits > steps || steps > MAX_STEPS || later >= steps {
        return None;
    }
    let (mut heads, mut tails) = (vec![vec!['x']; hits], vec![vec!['.']; steps - hits]);
    while tails.len() > 1 {
        let pairs = heads.len().min(tails.len());
        let rest = if heads.len() > pairs { heads.split_off(pairs) } else { tails.split_off(pairs) };
        for (head, tail) in heads.iter_mut().zip(tails) {
            head.extend(tail);
        }
        tails = rest;
    }
    heads.append(&mut tails);
    let mut row = heads.concat();
    row.rotate_right(later);
    Some(row)
}

fn rounded(beats: f64) -> f64 {
    (beats * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use crate::song::parse_song_text;

    /// A grid plays the same events as its notes written out, with swing, in
    /// groups and in phrases. (Sorted: drums that hit together may trade
    /// places in the list.)
    #[test]
    fn a_grid_plays_as_if_written_out() {
        let events = |before: &str, options: &str, notes: &str| {
            let song = format!("{before}\ntrack k kit=909 vel=0.5 {options}\n{notes}\n");
            let song = parse_song_text(&song).unwrap_or_else(|e| panic!("{notes}: {e}"));
            let mut events: Vec<String> = song.events.iter().map(|e| format!("{:.6} {:?}", e.time, e.kind)).collect();
            events.sort();
            events
        };
        let fifths = 5.0f32 / 9.0;
        let long = format!(
            "BD:0.25 R:0.5 BD:0.25@1 >0 HH:0.25 HH:0.25@{fifths} OH:0.25 R:0.25 \
             BD:0.25 R:0.75 >1 R:0.5 SD:0.25 R:0.25"
        );
        let two_bars = "BD=x..X\nHH=x5o.\n|\nBD=x...\nSD=..x.";
        for swing in ["", "swing=0.62"] {
            assert_eq!(events("", swing, two_bars), events("", swing, &long));
            for (grid, written) in [
                (
                    "(BD=x... SD=..x.)x2 BD=x",
                    "BD:0.25 R:0.75 >0 R:0.5 SD:0.25 R:0.25 BD:0.25 R:0.75 >1 R:0.5 SD:0.25 R:0.25 BD:0.25",
                ),
                ("BD:2=x.x. CP:1", "BD:0.5 R:0.5 BD:0.5 R:0.5 CP:1"),
                ("HT=x...\nLT=..x.", "HT:0.25 R:0.75 >0 R:0.5 LT:0.25 R:0.25"),
                // from the first step to the last, each time it plays
                ("SD@0.25>1=x.xX\nBD=x.......", "SD:0.25@0.125 R:0.25 SD:0.25@0.375 SD:0.25@1 >0 BD:0.25 R:0.75 SD:0.25@0.125 R:0.25 SD:0.25@0.375 SD:0.25@1"),
                ("SD@1>0.5=x", "SD:0.25@0.5"),
                ("HH@0.5=xXoO", "CH:0.25@0.25 CH:0.25@0.5 OH:0.25@0.25 OH:0.25@0.5"),
                ("BD=x...'x.x.", "BD:0.25 R:0.75 BD:0.25 R:0.25 BD:0.25 R:0.25"),
                // a short row fills the bar, whichever comes first
                ("BD=x...\nHH=..x...x.", "BD=x...x...\nHH=..x...x."),
                ("HH=..x...x.\nBD=x...", "BD=x...x...\nHH=..x...x."),
                ("BD=x.\nSD=.x\nHH=xxxxxx CP", "BD=x.x.x.\nSD=.x.x.x\nHH=xxxxxx\n| CP"),
                ("BD=3/8", "BD=x..x..x."),
                ("BD=3/8+1", "BD=.x..x..x"),
                // twelve steps beside sixteen, both four beats
                ("BD:4=x..x..x..x..\nSD=....x.......x...", "BD=x...x...x...x...\nSD=....x.......x..."),
            ] {
                assert_eq!(starts(&events("", swing, grid)), starts(&events("", swing, written)), "{grid}");
            }
        }
        let phrase = "phrase p\nBD=x...\nSD=..x.\n|\nBD=.x";
        assert_eq!(
            events(phrase, "", "p p*2@0.5"),
            events(
                "",
                "",
                "BD:0.25 R:0.75 >0 R:0.5 SD:0.25 R:0.25 R:0.25 BD:0.25 \
                 BD:0.5@0.25 R:1.5 >1.5 R:1 SD:0.5@0.25 R:0.5 R:0.5 BD:0.5@0.25"
            )
        );
        assert_eq!(events("", "grid=0.5", "BD=xx"), events("", "", "BD:0.5 BD:0.5"));
        assert_eq!(events("phrase p grid=0.5\nBD=xx", "", "p"), events("", "", "BD:0.5 BD:0.5"));
    }

    /// The note-ons alone (a triplet's hits end sooner).
    fn starts(events: &[String]) -> Vec<&String> {
        events.iter().filter(|e| e.contains("NoteOn")).collect()
    }

    #[test]
    fn a_grid_refuses_what_would_play_wrong() {
        for (rows, said) in [
            ("BD=x...\nBD=x...", "line 3: BD= after BD= in one bar: put a |"),
            ("BD=x...\nKICK=..x.", "line 3: KICK= after BD= in one bar"),
            ("CH=x...\nHH=..o.", "line 3: HH= after CH= in one bar"),
            ("BD=x...x...x...x..\nSD=....x.......x...", "line 3: SD= is 4 beats long in a bar of 3.75"),
            ("HH=x.x.\nOH=..x.", "line 3: OH= and HH= both hit 0.5 beats into the bar"),
            ("HH=x...\nOH=....x...", "line 3: OH= and HH= both hit 1 beats into the bar"),
            ("CH=x.o.", "line 2: CH=: 'o' is an open hat, and goes in a row named HH="),
            ("BD=x.o.", "line 2: BD=: 'o' is an open hat"),
            ("SD=x..f", "line 2: SD=: 'f' is not a step"),
            ("HH=x.p.", "line 2: HH=: 'p' is not a step"),
            ("LEFT=x...", "line 2: token 'LEFT'"),
            ("BD=", "line 2: BD= has no steps"),
            ("BD@2=x", "line 2: BD@2=: a row's level"),
            ("BD@0.2>2=x", "line 2: BD@0.2>2=: a row's level"),
            ("BD@0.2>=x", "line 2: BD@0.2>=: a row's level"),
            ("BD:0=x", "line 2: BD:0=: the row's length"),
            ("BD=9/8", "line 2: BD=9/8: hits/steps"),
            ("BD=x\nSD:1000=x", "line 3: SD= makes a bar of over 1024 steps"),
        ] {
            let song = format!("track k kit=909\n{rows}\n");
            let e = parse_song_text(&song).err().unwrap_or_else(|| panic!("{rows:?} was taken"));
            assert!(e.starts_with(said), "{rows:?}: {e}");
        }
        // typed notes may still do both at once
        assert!(parse_song_text("track k kit=909\n[CH OH] BD\n").is_ok());
    }

    #[test]
    fn hits_spread_evenly() {
        for (spec, row) in [
            ("3/8", "x..x..x."),
            ("5/8", "x.xx.xx."),
            ("5/16", "x..x..x..x..x..."),
            ("7/16", "x..x.x.x..x.x.x."),
            ("4/16", "x...x...x...x..."),
            ("4/4", "xxxx"),
            ("1/4+3", "...x"),
        ] {
            assert_eq!(super::even(spec).unwrap().iter().collect::<String>(), row, "{spec}");
        }
    }
}
