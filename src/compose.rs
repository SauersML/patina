// Writing a part once and playing it many times: the piece of the song
// format (song.rs) that turns one token into several before any of them
// is played. Nothing here knows about sound. What comes out is ordinary
// tokens, so a phrase plays exactly as if its notes had been written out.
//
//   phrase riff len=0.5
//   C4 D4 E4:1 | G4 E4 D4:1
//   track lead
//   riff riff+5 riff@0.6 riff*2

use crate::grid::{self, Bar};
use crate::song::places::Place;
use std::collections::HashMap;

/// A phrase may play others, so its length can grow by powers.
const MAX_STEPS: usize = 100_000;

/// How a phrase's token is played, next to how it is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Played {
    /// Added to every note.
    pub semitones: i32,
    /// Times every velocity.
    pub vel: f32,
    /// Times every length.
    pub stretch: f64,
    /// The phrase's own `vel=` and `len=`, in place of the track's.
    pub default_vel: Option<f32>,
    pub default_len: Option<f64>,
    /// The line it is written on, if that is in a phrase (else 0).
    pub line: usize,
    /// Beats to go back first: the next row of a grid (grid.rs).
    pub back: f64,
    /// Where it stands in the song's text, if anybody asked.
    pub place: Place,
}

impl Played {
    pub const AS_WRITTEN: Self = Self {
        semitones: 0,
        vel: 1.0,
        stretch: 1.0,
        default_vel: None,
        default_len: None,
        line: 0,
        back: 0.0,
        place: Place { from: 0, to: 0 },
    };

    /// Whether the notes themselves are moved, scaled or stretched.
    pub fn is_changed(&self) -> bool {
        self.semitones != 0 || self.vel != 1.0 || self.stretch != 1.0
    }

    /// This step, inside a phrase that is itself played as `outer`.
    fn within(self, outer: Self) -> Self {
        Self {
            semitones: self.semitones.saturating_add(outer.semitones),
            vel: self.vel * outer.vel,
            stretch: self.stretch * outer.stretch,
            ..self
        }
    }

    /// The suffixes of `riff+5*2@0.6`, in any order, each at most once.
    fn parse(mut s: &str) -> Result<Self, String> {
        let mut p = Self::AS_WRITTEN;
        let mut seen = Vec::new();
        while let Some(mark) = s.chars().next() {
            let kind = if mark == '-' { '+' } else { mark };
            if !"+*@".contains(kind) || seen.contains(&kind) {
                return Err(format!("'{s}': after a phrase come +5 or -5 (semitones), *2 (length), @0.6 (velocity)"));
            }
            seen.push(kind);
            let end = s[1..].find(['+', '-', '*', '@']).map_or(s.len(), |i| i + 1);
            let (number, rest) = (&s[1..end], &s[end..]);
            let bad = || format!("'{mark}{number}' is not a number a phrase can take");
            if kind == '+' {
                let n = number.parse::<u8>().ok().filter(|n| *n <= 127).ok_or_else(bad)? as i32;
                p.semitones = if mark == '-' { -n } else { n };
            } else {
                let x = number.parse::<f64>().ok().filter(|x| *x > 0.0 && *x <= 64.0).ok_or_else(bad)?;
                match kind {
                    '*' => p.stretch = x,
                    _ => p.vel = x as f32,
                }
            }
            s = rest;
        }
        Ok(p)
    }
}

/// One token to play, and how.
pub(crate) type Step = (String, Played);

/// The `phrase` blocks of a song, each already spelled out.
#[derive(Default)]
pub(crate) struct Phrases(HashMap<String, Phrase>);

#[derive(Default)]
struct Phrase {
    /// Where it is defined, and whether anything plays it.
    line: usize,
    played: bool,
    vel: Option<f32>,
    len: Option<f64>,
    steps: Vec<Step>,
    bar: Bar,
}

impl Phrases {
    /// The `phrase NAME [vel=V] [len=L] [grid=G]` line; its tokens follow (`write`).
    pub fn define(&mut self, name: &str, options: &[&str], line: usize) -> Result<(), String> {
        let plain = word(name) == name && !name.contains('#');
        if !plain || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err(format!("phrase '{name}': a name is letters, digits and _, a letter first"));
        }
        let mut phrase = Phrase { line, ..Phrase::default() };
        for opt in options {
            let number = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0);
            match opt.split_once('=').map(|(k, v)| (k, number(v))) {
                Some(("vel", Some(v))) if v <= 1.0 => phrase.vel = Some(v as f32),
                Some(("len", Some(l))) => phrase.len = Some(l),
                Some(("grid", Some(g))) => phrase.bar = Bar::new(g),
                _ => return Err(format!("phrase {name}: '{opt}' is not vel=0..1, len=BEATS or grid=BEATS")),
            }
        }
        if self.0.insert(name.to_string(), phrase).is_some() {
            return Err(format!("phrase '{name}' defined twice"));
        }
        Ok(())
    }

    /// Add line number `line`, these tokens, to phrase `name`.
    pub fn write(&mut self, name: &str, tokens: Vec<(String, Place)>, line: usize) -> Result<(), String> {
        if let Some((seek, _)) = tokens.iter().find(|t| t.0.starts_with('>')) {
            return Err(format!(
                "phrase {name}: '{seek}' is a place in the song, and a phrase plays wherever it is \
                 written; put the seek on the track"
            ));
        }
        // (a part whose `track` line was forgotten)
        if tokens.iter().any(|t| word(&t.0) == name) {
            return Err(format!(
                "phrase {name}: a phrase cannot play itself; the part that plays it starts with a track line"
            ));
        }
        // (its bar goes on from the line before)
        let mut bar = self.0.get_mut(name).map(|p| std::mem::take(&mut p.bar)).unwrap_or_default();
        let mut steps = self.steps(tokens, &mut bar)?;
        let phrase = self.0.get_mut(name).expect("defined by its phrase line");
        phrase.bar = bar;
        for (_, p) in &mut steps {
            p.default_vel = p.default_vel.or(phrase.vel);
            p.default_len = p.default_len.or(phrase.len);
            p.line = if p.line == 0 { line } else { p.line };
        }
        phrase.steps.append(&mut steps);
        if phrase.steps.len() > MAX_STEPS {
            return Err(format!("phrase {name} is over {MAX_STEPS} tokens long"));
        }
        Ok(())
    }

    /// `tokens` with every phrase and every grid row spelled out; `bar` holds
    /// the rows of the lines before.
    pub fn steps(&mut self, tokens: Vec<(String, Place)>, bar: &mut Bar) -> Result<Vec<Step>, String> {
        let mut out = Vec::with_capacity(tokens.len());
        for (token, place) in tokens {
            if out.len() > MAX_STEPS {
                return Err(format!("over {MAX_STEPS} tokens on one line"));
            }
            if grid::is_row(&token) {
                out.extend(bar.row(&token, place)?);
                continue;
            }
            bar.close();
            if token == grid::BREAK {
                continue;
            }
            let name = word(&token);
            match self.0.get_mut(name) {
                None => out.push((token, Played { place, ..Played::AS_WRITTEN })),
                Some(phrase) => {
                    phrase.played = true;
                    let outer = Played::parse(&token[name.len()..])
                        .map_err(|m| format!("phrase {name}: {m}"))?;
                    out.extend(phrase.steps.iter().map(|(t, p)| (t.clone(), p.within(outer))));
                }
            }
        }
        Ok(out)
    }

    /// What stands behind the name in a token that plays a phrase.
    pub fn suffix<'a>(&self, token: &'a str) -> Option<&'a str> {
        let name = word(token);
        self.0.contains_key(name).then(|| &token[name.len()..])
    }

    /// The phrases nothing plays: (line, name), first to last.
    pub fn unplayed(&self) -> Vec<(usize, &str)> {
        let mut left: Vec<_> =
            self.0.iter().filter(|(_, p)| !p.played).map(|(name, p)| (p.line, name.as_str())).collect();
        left.sort_unstable();
        left
    }
}

/// The name a token starts with. (`A#3` is one word, not the phrase A.)
pub(crate) fn word(token: &str) -> &str {
    let end = token.find(|c: char| !c.is_ascii_alphanumeric() && !"_#".contains(c)).unwrap_or(token.len());
    &token[..end]
}

#[cfg(test)]
mod tests {
    use crate::song::parse_song_text;

    /// A phrase plays exactly as its notes written out, moved, scaled and
    /// stretched as asked, on keys and drums, inside groups and phrases.
    #[test]
    fn phrases_play_as_if_written_out() {
        let events = |s: &str| format!("{:?}", parse_song_text(s).unwrap_or_else(|e| panic!("{e}")).events);
        for (phrase, played, written) in [
            ("phrase p\nC4 [E4 G4]:2@0.5 R", "track a\np D4", "track a\nC4 [E4 G4]:2@0.5 R D4"),
            ("phrase p\nC4:1>G4 A4+10c\n440hz", "track a\np+12", "track a\nC5:1>G5 A5+10c 880hz"),
            ("phrase p\nC4>-2 D4", "track a\np-3", "track a\nA3>-2 B3"),
            ("phrase p\nC4 D4:0.5@0.5", "track a vel=0.5\n(p@0.5*2)x2", "track a\n(C4:2@0.25 D4:1@0.25)x2"),
            ("phrase p len=0.5 vel=1\nC4 | D4", "track a\nE4 p", "track a\nE4 C4:0.5@1 D4:0.5@1"),
            (
                "phrase p\nC4 D4\nphrase q len=2\np+2 E4",
                "track a\nq-1*0.5",
                "track a\nC#4:1 D#4:1 D#4:1",
            ),
            ("phrase p len=0.5\nBD [SD CH]", "track a kit=909\n(p)x2", "track a kit=909 len=0.5\n(BD [SD CH])x2"),
            ("phrase p\nAm:4=d.du", "track a guitar\np", "track a guitar\nAm:4=d.du"),
            (
                "stroke thumb pos=0.3\nphrase p\n6/0:1'thumb C:1=d.'thumb",
                "track a guitar\np",
                "stroke thumb pos=0.3\ntrack a guitar\n6/0:1'thumb C:1=d.'thumb",
            ),
            ("phrase A\nC4", "track a\nA A#3 Ab3", "track a\nC4 A#3 Ab3"),
        ] {
            assert_eq!(events(&format!("{phrase}\n{played}\n")), events(&format!("{written}\n")), "{played}");
        }
    }

    /// What phrases refuse, on the line that asks for it.
    #[test]
    fn phrases_refuse_what_they_cannot_mean() {
        for (song, said) in [
            ("phrase", "line 1: phrase needs a name"),
            ("phrase C4\nD4", "line 1: phrase 'C4': that is already a note"),
            ("phrase track", "line 1: phrase 'track': that is already the word a line"),
            ("phrase SD", "line 1: phrase 'SD': that is already a drum"),
            ("phrase r", "line 1: phrase 'r': that is already a rest"),
            ("phrase p-1", "line 1: phrase 'p-1': a name is"),
            ("phrase p#", "line 1: phrase 'p#': a name is"),
            ("phrase p\nC4\np p+5", "line 3: phrase p: a phrase cannot play itself"),
            ("phrase p loud=1", "line 1: phrase p: 'loud=1' is not"),
            ("phrase p\nC4\nphrase p", "line 3: phrase 'p' defined twice"),
            ("phrase p\n>4 C4", "line 2: phrase p: '>4' is a place in the song"),
            ("phrase p\nC4\ntrack a\np:2", "line 4: phrase p: ':2'"),
            ("phrase p\nC4\ntrack a\np+2+3", "line 4: phrase p: '+3'"),
            ("phrase p\nC4\ntrack a\np*0", "line 4: phrase p: '*0' is not a number"),
            ("phrase p\nC4\ntrack a\np+90", "line 4: token 'C4': +90 semitones takes it off the keyboard"),
            ("phrase p\nBD\ntrack a kit=909\np+2", "line 4: token 'BD': a drum hit has no pitch to move"),
            ("phrase p\nAm:4\ntrack a guitar\np+2", "line 4: token 'Am:4': guitar, violin and slice tracks"),
        ] {
            let e = parse_song_text(song).err().unwrap_or_else(|| panic!("{song:?} was accepted"));
            assert!(e.starts_with(said), "{song:?}: {e}");
        }
        // a mistake inside a phrase names both lines
        let e = parse_song_text("phrase p\nC4 H4\nphrase q\np\ntrack a\nq").err().unwrap();
        assert!(e.starts_with("line 6: token 'H4'") && e.ends_with("(written on line 2)"), "{e}");
        // phrases of phrases stop growing before they fill the memory
        let mut song = String::from("phrase p0\n(C4)x256\n");
        for i in 1..5 {
            song += &format!("phrase p{i}\n(p{})x256\n", i - 1);
        }
        assert!(parse_song_text(&song).err().unwrap().contains("over 100000 tokens"));
    }

    /// A lane plays a phrase as if its breakpoints were written out: a knob,
    /// the tempo and the phase, inside groups, longer, and with expressions.
    #[test]
    fn lanes_play_phrases_as_if_written_out() {
        let events = |s: &str| {
            let song = format!("track a\nC4:16\n{s}\ntrack b\nR C4:16\n");
            format!("{:?}", parse_song_text(&song).unwrap_or_else(|e| panic!("{e}")).events)
        };
        for (phrase, lane, played, written) in [
            ("400 900:1@exp R:0.5 400:0.5", "a.cutoff", "p >4 (p)x2 p*2", "400 900:1@exp R:0.5 400:0.5 >4 (400 900:1@exp R:0.5 400:0.5)x2 400 900:2@exp R:1 400:1"),
            ("{500 + 100 * sine(b)}:2@16 900", "a.cutoff", "300 R:1 p {b * 9 + 50}:1 p*0.5", "300 R:1 {500 + 100 * sine(b)}:2@16 900 {b * 9 + 50}:1 {500 + 100 * sine(b)}:1@16 900"),
            ("120 90:2", "bpm", "p p*2", "120 90:2 120 90:4"),
            ("0 0.5:4", "a.phase", "p R:1 p*2", "0 0.5:4 R:1 0 0.5:8"),
        ] {
            let by_name = events(&format!("phrase p\n{phrase}\nautomate {lane}\n{played}"));
            assert_eq!(by_name, events(&format!("automate {lane}\n{written}")), "{lane}: {played}");
        }
        for (song, said) in [
            ("phrase p\n400 x\nautomate cutoff\np", "line 4: token 'x': 'x' is not a number, and no phrase above this line has that name (written on line 2)"),
            ("automate cutoff\n400 brethe*2", "line 2: token 'brethe*2': 'brethe' is not a number, and no phrase above"),
            ("phrase p\n400\nautomate cutoff\np+200", "line 4: 'p+200': a lane's phrase takes only a length, like *2 or *0.5"),
            ("phrase p\n400\nautomate cutoff\np:4", "line 4: 'p:4': a lane's phrase takes only a length"),
            ("phrase p\n400\nphrase q\np+2\nautomate cutoff\nq", "line 6: this phrase plays another one with + - or @"),
            ("phrase p\n{b}:1\ntrack a\np", "line 4: an {expression} is for lanes, not for notes (written on line 2)"),
        ] {
            let e = parse_song_text(song).err().unwrap_or_else(|| panic!("{song:?} was accepted"));
            assert!(e.starts_with(said), "{song:?}: {e}");
        }
    }

    #[test]
    fn a_phrase_nobody_plays_is_reported() {
        let song = parse_song_text("phrase p\nC4\nphrase q\nD4\nphrase r2\nq\ntrack a\nq").unwrap();
        assert_eq!(song.warnings, ["line 1: phrase p is never played", "line 5: phrase r2 is never played"]);
    }
}
