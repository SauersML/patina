// How loud each track is beside the others, a line for each part of the song, in the
// words a player would use:
//
//   bars 1-4: beat in front, bass close behind (2 dB), hum far behind (11 dB)
//   bars 5-8: hum in front, beat behind (5 dB), bell not heard, beat covers it
//
// The words are for the numbers of the report (say.rs): how far a track is under the
// loudest one there, LUFS while it plays, and whether enough of it gets through the
// others. Where the lines between them are drawn is a choice, no measurement.

use super::*;

/// Up to so far under the loudest, dB, a track is close behind it, and up to so far
/// behind it.
const CLOSE_DB: f32 = 3.0;
const BEHIND_DB: f32 = 8.0;
/// A song without sections is asked in stretches of so many bars. Neighbours that say
/// the same become one.
const STRETCH: usize = 4;
/// A note that goes on for less than this belongs to the stretch before, seconds.
const RINGS_S: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stands {
    Silent,
    Front,
    Close,
    Behind,
    Far,
    /// The others leave too little of it, this one most of all.
    Covered(usize),
}

pub fn beside(song: &Song) -> Vec<String> {
    let shelf = Shelf::open();
    let heard = hear(song, &Cut::default(), shelf.as_ref());
    if let Some(shelf) = shelf {
        shelf.tidy_up();
    }
    heard.beside()
}

impl Heard {
    fn beside(&self) -> Vec<String> {
        // (behind the last note it only rings out)
        let end = self.notes.iter().map(|n| n.end).fold(0.0, f64::max);
        let all = self.places.len().min(self.place(end - RINGS_S) + 1);
        if self.notes.is_empty() || all == 0 {
            return vec!["silent".to_string()];
        }
        if !self.sections.is_empty() {
            let places = |at: &Range<f64>| self.place(at.start)..self.place(at.end - RINGS_S) + 1;
            return self.sections.iter().map(|(name, at)| self.in_words(name, &self.stand(&places(at)))).collect();
        }
        let mut parts: Vec<(Range<usize>, Vec<(Stands, f32)>)> = Vec::new();
        for from in (0..all).step_by(STRETCH) {
            let here = from..(from + STRETCH).min(all);
            let stand = self.stand(&here);
            let alike = |a: &[(Stands, f32)]| a.iter().zip(&stand).all(|(a, b)| a.0 == b.0);
            match parts.last_mut().filter(|(_, last)| alike(last)) {
                Some((places, _)) => places.end = here.end,
                None => parts.push((here, stand)),
            }
        }
        let name = |at: &Range<usize>| match (self.beats, at.len()) {
            (true, 1) => format!("bar {}", at.end),
            (true, _) => format!("bars {}-{}", at.start + 1, at.end),
            _ => self.span(at),
        };
        // (the numbers are those of the whole stretch)
        parts.iter().map(|(at, _)| self.in_words(&name(at), &self.stand(at))).collect()
    }

    /// Every track in these places, and how far it is under the loudest, dB.
    fn stand(&self, places: &Range<usize>) -> Vec<(Stands, f32)> {
        let frames = self.frames(places.clone());
        // (what is left of a note from before is loud too, for an instant)
        let at = |k: usize| self.places.get(k).map_or(f64::INFINITY, |p| p.0);
        let (from, to) = (at(places.start), at(places.end));
        let plays = |t: &Track| {
            let mut own = self.notes.iter().filter(|n| n.channel == t.channel).peekable();
            own.peek().is_none() || own.any(|n| n.start < to - 1e-3 && n.end > from + RINGS_S)
        };
        let level = |t: &Track| self.lufs(t, frames.clone()).filter(|_| plays(t));
        let lufs: Vec<Option<f32>> = self.tracks.iter().map(level).collect();
        let top = lufs.iter().flatten().fold(f32::NEG_INFINITY, |m, l| m.max(*l));
        let one = |(t, lufs): (usize, &Option<f32>)| {
            let Some(lufs) = lufs else { return (Stands::Silent, 0.0) };
            let under = top - lufs;
            let stands = match under {
                0.0 => Stands::Front,
                _ if self.share_if(t, places, NOTHING) < HEARD_LEAST => Stands::Covered(self.who_hides(t, places.clone()).0),
                u if u <= CLOSE_DB => Stands::Close,
                u if u <= BEHIND_DB => Stands::Behind,
                _ => Stands::Far,
            };
            (stands, under)
        };
        lufs.iter().enumerate().map(one).collect()
    }

    fn in_words(&self, place: &str, stand: &[(Stands, f32)]) -> String {
        let mut order: Vec<usize> = (0..stand.len()).filter(|t| stand[*t].0 != Stands::Silent).collect();
        order.sort_by(|a, b| stand[*a].1.total_cmp(&stand[*b].1));
        if let [only] = order[..] {
            return format!("{place}: {} alone", self.tracks[only].name);
        }
        let says = order.iter().map(|&t| {
            let (name, db) = (&self.tracks[t].name, tidy(stand[t].1, 1.0));
            match stand[t].0 {
                Stands::Front | Stands::Silent => format!("{name} in front"),
                Stands::Close => format!("{name} close behind ({db} dB)"),
                Stands::Behind => format!("{name} behind ({db} dB)"),
                Stands::Far => format!("{name} far behind ({db} dB)"),
                Stands::Covered(by) => format!("{name} hardly heard ({db} dB), {} covers it", self.tracks[by].name),
            }
        });
        match order.is_empty() {
            true => format!("{place}: silent"),
            false => format!("{place}: {}", says.collect::<Vec<_>>().join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::beside;
    use crate::song::parse_song_text;

    fn said(text: &str) -> Vec<String> {
        beside(&parse_song_text(text).unwrap_or_else(|e| panic!("{e}")))
    }

    /// Two of the same sound, two octaves apart, one of them with a fifth of the gain:
    /// 14 dB less.
    #[test]
    fn who_is_in_front_changes_with_the_bars() {
        let song = |low: &str| {
            format!(
                "bpm 120\ntail 0.5\nset reverb_wet=0\ntrack low patch=init gain=0.1\n{low}\n\
                 track high patch=init gain=0.5\n(C5:1)x16 R:16\n"
            )
        };
        let both = said(&song("(C3:1)x32"));
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both[0].starts_with("bars 1-4: high in front, low "), "{both:?}");
        assert_eq!(both[1], "bars 5-8: low alone");
        assert_eq!(said(&song("R:32")), ["bars 1-4: high alone"]);
    }

    #[test]
    fn a_section_has_its_name() {
        let song = "bpm 120\ntail 0.5\nset reverb_wet=0\nsection A m1..m3\nsection B m3..m5\n\
                    track one patch=init gain=0.5\n(C4:1)x16\ntrack two patch=init gain=0.5\nR:8 (G5:1)x8\n";
        let both = said(song);
        assert_eq!(both[0], "A: one alone");
        assert!(both[1].starts_with("B: ") && both[1].contains("in front"), "{both:?}");
    }
}
