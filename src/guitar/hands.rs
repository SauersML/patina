// The hands of somebody who plays a guitar from a keyboard: which string a key
// is played on, and what the wheels and switches of MIDI do on a guitar. (A
// song names strings and frets itself.)

use super::STRINGS;

/// The highest fret.
const LAST_FRET: f32 = 19.0;
/// Frets a finger can hammer on or pull off without the hand moving.
const REACH: f32 = 5.0;

/// How a player moves an instrument besides pressing keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// The pitch wheel, semitones: the strings are pushed aside.
    Bend(f32),
    /// The modulation wheel, 0..1.
    Vibrato(f32),
    /// CC68: a key pressed while the last one is down is hammered on or
    /// pulled off on its string, not plucked.
    Legato(bool),
    /// CC65: the same, sliding there.
    Slide(bool),
}

/// Semitones of vibrato with the modulation wheel all the way up.
const WHEEL_VIBRATO: f32 = 0.35;

/// How a string gets to a key's fret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Pluck,
    Hammer,
    Pull,
    Slide,
}

#[derive(Default)]
pub struct Hands {
    /// The key each string plays, and the one still down that it was hammered
    /// on from.
    keys: [Option<u8>; STRINGS],
    under: [Option<u8>; STRINGS],
    /// The string played last.
    last: usize,
    legato: bool,
    slide: bool,
    bend: f32,
    vibrato: f32,
}

impl Hands {
    pub fn set(&mut self, gesture: Gesture) {
        match gesture {
            Gesture::Bend(semitones) => self.bend = semitones,
            Gesture::Vibrato(wheel) => self.vibrato = wheel * WHEEL_VIBRATO,
            Gesture::Legato(on) => self.legato = on,
            Gesture::Slide(on) => self.slide = on,
        }
    }

    /// How far the strings are bent and swing, in semitones.
    pub fn sway(&self) -> (f32, f32) {
        (self.bend, self.vibrato)
    }

    /// The strings that sound a key.
    pub fn on(&self, key: Option<u8>) -> impl Iterator<Item = usize> + '_ {
        (0..STRINGS).filter(move |&s| self.keys[s].is_some() && (key.is_none() || self.keys[s] == key))
    }

    /// A key goes down: its string, its fret, and how it gets there. `open` is
    /// what each string plays at fret 0. None: no string has this note.
    pub fn press(&mut self, key: u8, open: &[f32; STRINGS]) -> Option<(usize, f32, How)> {
        let fret = |s: usize| Some(key as f32 - open[s]).filter(|f| (0.0..=LAST_FRET).contains(f));
        if let (Some(old), Some(to)) = (self.keys[self.last], fret(self.last)) {
            let (s, step) = (self.last, key as f32 - old as f32);
            if step != 0.0 && (self.slide || self.legato && step.abs() <= REACH) {
                self.under[s] = Some(old);
                self.keys[s] = Some(key);
                return Some((s, to, if self.slide { How::Slide } else { by(step) }));
            }
        }
        // The string that rings with this very note, else a free one, else any;
        // and of those the one where it lies lowest on the neck
        let cost = |s: usize| match self.keys[s] {
            Some(k) if k == key => 0.0,
            None => 100.0,
            Some(_) => 200.0,
        };
        let (s, to) = (0..STRINGS)
            .filter_map(|s| fret(s).map(|f| (s, f)))
            .min_by(|a, b| (cost(a.0) + a.1).total_cmp(&(cost(b.0) + b.1)))?;
        (self.keys[s], self.under[s], self.last) = (Some(key), None, s);
        Some((s, to, How::Pluck))
    }

    /// A key goes up: the string it ends on, and the fret below that rings on
    /// from it, if the key it was hammered on from is still down.
    pub fn lift(&mut self, key: u8, open: &[f32; STRINGS]) -> Option<(usize, Option<(f32, How)>)> {
        for under in self.under.iter_mut().filter(|u| **u == Some(key)) {
            *under = None;
        }
        let s = self.keys.iter().position(|k| *k == Some(key))?;
        self.keys[s] = self.under[s].take();
        Some((s, self.keys[s].map(|back| (back as f32 - open[s], by(back as f32 - key as f32)))))
    }
}

/// Up the neck a finger comes down, down the neck one leaves.
fn by(step: f32) -> How {
    if step > 0.0 { How::Hammer } else { How::Pull }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// High e first, as everywhere in the guitar.
    const OPEN: [f32; STRINGS] = [64.0, 59.0, 55.0, 50.0, 45.0, 40.0];

    /// An open C chord, key by key, lies where a guitarist has it.
    #[test]
    fn a_chord_lies_as_a_guitarist_holds_it() {
        let mut hands = Hands::default();
        let at: Vec<_> = [48, 52, 55, 60, 64].iter().map(|&k| hands.press(k, &OPEN).unwrap()).collect();
        let want = [(4, 3.0), (3, 2.0), (2, 0.0), (1, 1.0), (0, 0.0)];
        assert_eq!(at, want.map(|(s, f)| (s, f, How::Pluck)));
        assert_eq!(hands.press(39, &OPEN), None, "below the lowest string");
    }

    /// Held keys alone make no hammer-on, or every arpeggio would be one.
    #[test]
    fn only_the_switch_makes_it_legato() {
        let mut hands = Hands::default();
        assert_eq!(hands.press(60, &OPEN), Some((1, 1.0, How::Pluck)));
        assert_eq!(hands.press(62, &OPEN), Some((2, 7.0, How::Pluck)));

        let mut hands = Hands::default();
        hands.set(Gesture::Legato(true));
        assert_eq!(hands.press(60, &OPEN), Some((1, 1.0, How::Pluck)));
        assert_eq!(hands.press(62, &OPEN), Some((1, 3.0, How::Hammer)));
        assert_eq!(hands.lift(62, &OPEN), Some((1, Some((1.0, How::Pull)))));
        assert_eq!(hands.press(67, &OPEN), Some((0, 3.0, How::Pluck)), "too far for a finger");
        hands.set(Gesture::Slide(true));
        assert_eq!(hands.press(74, &OPEN), Some((0, 10.0, How::Slide)));
    }

    /// Letting go of the first key of a hammer-on changes nothing; letting go
    /// of the second then ends the note.
    #[test]
    fn a_hammered_note_ends_with_its_own_key() {
        let mut hands = Hands::default();
        hands.set(Gesture::Legato(true));
        hands.press(60, &OPEN);
        hands.press(62, &OPEN);
        assert_eq!(hands.lift(60, &OPEN), None);
        assert_eq!(hands.on(None).collect::<Vec<_>>(), [1]);
        assert_eq!(hands.lift(62, &OPEN), Some((1, None)));
        assert_eq!(hands.on(None).count(), 0);
    }

    /// Under the pedal a note's key is up and its string rings on. Played
    /// again, it is the same string.
    #[test]
    fn a_ringing_note_is_plucked_on_its_own_string() {
        let mut hands = Hands::default();
        assert_eq!(hands.press(60, &OPEN), hands.press(60, &OPEN));
    }
}
