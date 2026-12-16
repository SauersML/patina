// The hands of somebody who plays the guitar from a keyboard: which string and
// fret each key is played on, and what MIDI's wheels and switches do on a
// guitar. (A song goes through score.rs, whose rules of fingering these are.)
//
// Keys that come at the same moment are one grip, so nothing is decided before
// the next sample is due. All of it runs on the audio thread and asks for no
// memory.

use super::STRINGS;

/// The lowest string. (String 0 is the highest.)
const LOWEST: usize = STRINGS - 1;

/// The highest fret a key is played on.
const LAST_FRET: f32 = 19.0;
/// Semitones the lowest string is let down for a key below it: guitarists tune
/// it to D for just these notes.
const LET_DOWN: f32 = 2.0;
/// Frets between the lowest and the highest finger of a grip.
const STRETCH: f32 = 4.0;
/// Semitones a finger hammers on or pulls off without the hand moving.
const REACH: f32 = 5.0;
/// Keys that can come at the same moment.
const KEYS: usize = 16;
/// Semitones of vibrato with the modulation wheel all the way up.
const WHEEL_VIBRATO: f32 = 0.35;

/// How a player moves an instrument besides pressing keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// The pitch wheel, semitones: the strings are pushed aside.
    Bend(f32),
    /// The modulation wheel, 0..1.
    Vibrato(f32),
    /// CC68: a key that follows the last one without a gap is hammered on or
    /// pulled off on its string, not plucked. (Keys that overlap are no sign
    /// of it: in every arpeggio they do.)
    Legato(bool),
    /// CC65: the same, sliding there.
    Slide(bool),
}

/// What happens on one string.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Pluck { fret: f32, vel: f32 },
    Hammer { fret: f32, vel: f32 },
    Pull { fret: f32, vel: f32 },
    Slide { fret: f32 },
    /// The note ends.
    Lift,
}

/// What a string is doing.
#[derive(Clone, Copy, Default)]
struct Held {
    key: Option<u8>,
    /// The key it was hammered on from, while that one is still down.
    under: Option<u8>,
    /// How hard `key` was struck.
    vel: f32,
    /// `key` went up at this moment.
    up: bool,
    /// The grip it was last played in.
    grip: u32,
}

#[derive(Default)]
pub struct Hands {
    strings: [Held; STRINGS],
    /// The keys of this moment and their velocities.
    new: [(u8, f32); KEYS],
    count: usize,
    waiting: bool,
    /// Where the first finger is, a fret.
    hand: f32,
    /// The string played last.
    last: usize,
    /// Semitones the lowest string is let down now.
    down: f32,
    grips: u32,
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

    /// How far string `s` is bent and how far it swings, in semitones.
    pub fn sway(&self, s: usize) -> (f32, f32) {
        (self.bend - self.down_on(s), self.vibrato)
    }

    fn down_on(&self, s: usize) -> f32 {
        if s == LOWEST { self.down } else { 0.0 }
    }

    /// The key string `s` sounds.
    pub fn key(&self, s: usize) -> Option<u8> {
        self.strings[s].key
    }

    pub fn press(&mut self, key: u8, vel: f32) {
        if self.count < KEYS {
            self.new[self.count] = (key, vel);
            self.count += 1;
            self.waiting = true;
        }
    }

    pub fn lift(&mut self, key: u8) {
        // (down and up at the same moment)
        if let Some(i) = self.new[..self.count].iter().position(|n| n.0 == key) {
            self.count -= 1;
            self.new.swap(i, self.count);
        }
        for string in &mut self.strings {
            if string.under == Some(key) {
                string.under = None;
            }
            if string.key == Some(key) {
                string.up = true;
                self.waiting = true;
            }
        }
    }

    /// Whether keys have moved since `moves`.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// What the keys of this moment do on each string. `open` is what the
    /// strings play at fret 0.
    pub fn moves(&mut self, open: &[f32; STRINGS]) -> [Option<Move>; STRINGS] {
        let mut moves = [None; STRINGS];
        let mut keys = self.new;
        let mut keys = &mut keys[..self.count];
        (self.count, self.waiting) = (0, false);

        if let ([(key, vel)], true) = (&*keys, self.legato || self.slide) {
            if let Some(to) = self.follow(*key, *vel, open) {
                moves[self.last] = Some(to);
                keys = &mut [];
            }
        }
        for s in 0..STRINGS {
            if std::mem::take(&mut self.strings[s].up) {
                let (was, vel) = (self.strings[s].key, self.strings[s].vel);
                self.strings[s].key = self.strings[s].under.take();
                moves[s] = Some(match (was, self.strings[s].key) {
                    // (as loud as the line it belongs to)
                    (Some(was), Some(back)) => finger(was, back, back as f32 - open[s] + self.down_on(s), vel),
                    _ => Move::Lift,
                });
            }
        }
        // Those a guitar has, and no more than its strings: the lowest five
        // and the tune on top.
        keys.sort_unstable_by_key(|k| k.0);
        let mut count = 0;
        for i in 0..keys.len() {
            if (0..STRINGS).any(|s| above(keys[i].0, s, open).is_some()) {
                keys[count] = keys[i];
                count += 1;
            }
        }
        if count > STRINGS {
            keys[STRINGS - 1] = keys[count - 1];
            count = STRINGS;
        }
        let keys = &keys[..count];
        if keys.is_empty() {
            return moves;
        }

        self.grips += 1;
        let mut taken = 0;
        // (what no hand can hold is still played: over any stretch, or else
        // note by note, wherever there is room)
        let whole = [STRETCH, LAST_FRET].iter().find_map(|&stretch| self.grip(keys, open, stretch, 0));
        for i in 0..keys.len() {
            let on = match whole {
                Some(grip) => nth(grip, i),
                None => match self.grip(&keys[i..=i], open, STRETCH, taken) {
                    Some(one) => nth(one, 0),
                    None => continue,
                },
            };
            taken |= 1 << on;
            let (key, vel) = keys[i];
            let above = key as f32 - open[on];
            if on == LOWEST {
                self.down = (-above).max(0.0);
            }
            let fret = above.max(0.0);
            self.strings[on] = Held { key: Some(key), under: None, vel, up: false, grip: self.grips };
            self.last = on;
            self.reach_to(fret);
            moves[on] = Some(Move::Pluck { fret, vel });
        }
        moves
    }

    /// `key` on the string played last, without the other hand, if that string
    /// still sounds and the finger gets there.
    fn follow(&mut self, key: u8, vel: f32, open: &[f32; STRINGS]) -> Option<Move> {
        let nut = open[self.last] - self.down_on(self.last);
        let string = &mut self.strings[self.last];
        let (old, fret) = (string.key?, key as f32 - nut);
        let near = (key as f32 - old as f32).abs() <= REACH;
        if key == old || !(0.0..=LAST_FRET).contains(&fret) || !(self.slide || near) {
            return None;
        }
        string.under = (!string.up).then_some(old);
        (string.key, string.vel, string.up) = (Some(key), vel, false);
        self.reach_to(fret);
        Some(if self.slide { Move::Slide { fret } } else { finger(old, key, fret, vel) })
    }

    /// The strings on which the hand holds `keys` (rising) best, a bit each;
    /// the lowest key goes on the lowest of them. None of `barred`.
    fn grip(&self, keys: &[(u8, f32)], open: &[f32; STRINGS], stretch: f32, barred: u8) -> Option<u8> {
        let mut best: Option<(f32, u8)> = None;
        'grips: for grip in 1..1u8 << STRINGS {
            if grip.count_ones() as usize != keys.len() || grip & barred != 0 {
                continue;
            }
            let (mut cost, mut low, mut high) = (0.0, f32::MAX, 0.0f32);
            for (i, &(key, _)) in keys.iter().enumerate() {
                let s = nth(grip, i);
                let Some(fret) = above(key, s, open).map(|f| f.max(0.0)) else { continue 'grips };
                if fret > 0.0 {
                    (low, high) = (low.min(fret), high.max(fret));
                }
                cost += self.cost(fret) + self.price(s, key);
                if i > 0 {
                    cost += 0.3 * (nth(grip, i - 1) - s - 1) as f32;
                }
            }
            if high - low <= stretch && best.map_or(true, |b| cost < b.0) {
                best = Some((cost, grip));
            }
        }
        best.map(|b| b.1)
    }

    /// How far a fret is from the hand (score.rs, `fret_cost`).
    fn cost(&self, fret: f32) -> f32 {
        let hand = self.hand.max(1.0);
        if fret == 0.0 {
            return if hand <= 5.0 { 0.0 } else { 1.5 };
        }
        (hand - fret).max(fret - hand - 3.0).max(0.0) + 0.1 * fret
    }

    /// What it costs to take string `s` away from the note it sounds: most for
    /// the newest, nothing for the same note once more.
    fn price(&self, s: usize, key: u8) -> f32 {
        let string = &self.strings[s];
        match string.key {
            None => 0.0,
            Some(old) if old == key => -20.0,
            Some(_) => 20.0 + 20.0 / (self.grips - string.grip + 1) as f32,
        }
    }

    /// The hand moves only as far as it must (score.rs).
    fn reach_to(&mut self, fret: f32) {
        if fret > 0.0 {
            self.hand = self.hand.min(fret).max(fret - 3.0).max(1.0);
        }
    }
}

/// The string of the `i`th note from below in `grip`. (String 0 is the
/// highest.)
fn nth(grip: u8, i: usize) -> usize {
    (0..STRINGS).rev().filter(|s| grip >> s & 1 == 1).nth(i).unwrap_or(0)
}

/// How many frets `key` lies above the open string `s`, if it is played there.
/// (Below 0: the lowest string is let down for it.)
fn above(key: u8, s: usize, open: &[f32; STRINGS]) -> Option<f32> {
    let least = if s == LOWEST { -LET_DOWN } else { 0.0 };
    Some(key as f32 - open[s]).filter(|fret| (least..=LAST_FRET).contains(fret))
}

/// Up the neck a finger comes down, down the neck one leaves.
fn finger(from: u8, to: u8, fret: f32, vel: f32) -> Move {
    if to > from { Move::Hammer { fret, vel } } else { Move::Pull { fret, vel } }
}

/// How hard a finger comes down or leaves, times the plain hammer-on. A
/// pluck's force goes with the velocity to the power 1.5 as well, so both stay
/// in proportion. (That 0.6 is the plain one is a choice, pluck-pixie's.)
pub fn force(vel: f32) -> f32 {
    (vel / 0.6).powf(1.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: [f32; STRINGS] = [64.0, 59.0, 55.0, 50.0, 45.0, 40.0];

    /// The frets of a grip, low E first as a chord is written, x for a string
    /// that isn't played.
    fn grip(hands: &mut Hands, keys: &[u8]) -> String {
        keys.iter().for_each(|&k| hands.press(k, 0.8));
        let moves = hands.moves(&OPEN);
        let fret = |m: &Option<Move>| match m {
            Some(Move::Pluck { fret, .. }) => fret.to_string(),
            _ => "x".into(),
        };
        moves.iter().rev().map(fret).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn chords_lie_as_guitarists_hold_them() {
        for (keys, shape) in [
            (&[48, 52, 55, 60, 64][..], "x 3 2 0 1 0"),
            (&[40, 47, 52, 55, 59, 64], "0 2 2 0 0 0"),
            (&[43, 47, 50, 55, 59, 67], "3 2 0 0 0 3"),
            (&[50, 57, 62, 66], "x x 0 2 3 2"),
            (&[41, 48, 53, 57, 60, 65], "1 3 3 2 1 1"),
        ] {
            assert_eq!(grip(&mut Hands::default(), keys), shape);
            // (in any order: they come at once)
            let back: Vec<u8> = keys.iter().rev().copied().collect();
            assert_eq!(grip(&mut Hands::default(), &back), shape);
        }
    }

    /// What no hand can hold still sounds as far as there are strings, and
    /// what lies below the guitar doesn't.
    #[test]
    fn a_grip_for_two_pianists_keeps_what_it_can() {
        let mut hands = Hands::default();
        assert_eq!(grip(&mut hands, &[37]), "x x x x x x");
        let far = grip(&mut hands, &[41, 58, 76, 83]);
        assert_eq!(far.split(' ').filter(|f| *f != "x").count(), 4, "{far}");

        // Ten fingers: the bass, what lies over it, and the tune
        let mut ten = [40, 47, 52, 55, 59, 64, 67, 71, 76, 79];
        assert_eq!(grip(&mut Hands::default(), &ten), "0 2 2 0 0 15");
        ten.reverse();
        assert_eq!(grip(&mut Hands::default(), &ten), "0 2 2 0 0 15");
        // A key no guitar has doesn't spoil the chord
        assert_eq!(grip(&mut Hands::default(), &[30, 48, 52, 55, 60, 64]), "x 3 2 0 1 0");
    }

    /// D and D sharp lie below the low E. Its string is let down for them, stays
    /// there while fingers move on it, and is up again for the next pluck.
    #[test]
    fn the_lowest_string_goes_down_to_d() {
        let mut hands = Hands::default();
        assert_eq!(grip(&mut hands, &[38, 45, 50, 57, 62, 66]), "0 0 0 2 3 2");
        hands.set(Gesture::Bend(0.5));
        assert_eq!((hands.sway(5).0, hands.sway(4).0), (-1.5, 0.5));
        assert_eq!(grip(&mut hands, &[40]), "0 x x x x x");
        assert_eq!(hands.sway(5).0, 0.5);

        // (no finger gets below an open string, so this one is plucked)
        hands.set(Gesture::Legato(true));
        assert_eq!(grip(&mut hands, &[39]), "0 x x x x x");
        hands.press(41, 0.4);
        assert_eq!(hands.moves(&OPEN)[5], Some(Move::Hammer { fret: 2.0, vel: 0.4 }));
        assert_eq!(hands.sway(5).0, -0.5);
        hands.lift(41);
        assert_eq!(hands.moves(&OPEN)[5], Some(Move::Pull { fret: 0.0, vel: 0.4 }));
    }

    /// The same key lies elsewhere when the hand is up the neck.
    #[test]
    fn the_hand_stays_in_its_place() {
        let mut hands = Hands::default();
        assert_eq!(grip(&mut hands, &[67]), "x x x x x 3");
        hands.lift(67);
        assert_eq!(grip(&mut hands, &[72, 76, 81]), "x x x 17 17 17");
        for key in [72, 76, 81] {
            hands.lift(key);
        }
        assert_eq!(hands.moves(&OPEN).iter().flatten().count(), 3);
        assert_eq!(grip(&mut hands, &[67]), "x x 17 x x x");
    }

    #[test]
    fn only_the_switch_makes_it_legato() {
        let mut hands = Hands::default();
        assert_eq!(grip(&mut hands, &[60]), "x x x x 1 x");
        assert_eq!(grip(&mut hands, &[62]), "x x x 7 x x");

        let mut hands = Hands::default();
        hands.set(Gesture::Legato(true));
        assert_eq!(grip(&mut hands, &[60]), "x x x x 1 x");
        hands.press(62, 0.4);
        assert_eq!(hands.moves(&OPEN)[1], Some(Move::Hammer { fret: 3.0, vel: 0.4 }));
        hands.lift(62);
        assert_eq!(hands.moves(&OPEN)[1], Some(Move::Pull { fret: 1.0, vel: 0.4 }), "60 is still down");
        // (one key up and the next down at the same moment)
        hands.lift(60);
        hands.press(63, 0.8);
        assert_eq!(hands.moves(&OPEN), [None, Some(Move::Hammer { fret: 4.0, vel: 0.8 }), None, None, None, None]);
        hands.lift(63);
        assert_eq!(hands.moves(&OPEN)[1], Some(Move::Lift));
        assert!(!hands.waiting() && hands.key(1).is_none());

        // Too far for a finger, not for a slide
        assert_eq!(grip(&mut hands, &[60]), "x x x x 1 x");
        assert_eq!(grip(&mut hands, &[67]), "x x x x x 3");
        hands.set(Gesture::Slide(true));
        hands.press(74, 0.8);
        assert_eq!(hands.moves(&OPEN)[0], Some(Move::Slide { fret: 10.0 }));
    }

    /// Under the pedal keys are up and strings ring on. The same note again is
    /// the same string, and a new one takes a free string while there is one.
    #[test]
    fn ringing_strings_are_left_alone() {
        let mut hands = Hands::default();
        assert_eq!(grip(&mut hands, &[60]), grip(&mut hands, &[60]));
        let mut hands = Hands::default();
        grip(&mut hands, &[40, 45, 50, 55, 59]);
        assert_eq!(grip(&mut hands, &[64]), "x x x x x 0");
        assert_eq!(grip(&mut hands, &[65]).matches('x').count(), 5, "a full guitar still answers");
    }
}
