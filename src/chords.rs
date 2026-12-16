// Chords by name, and the hands that play them: `Am7:4`, `strum=0.02`,
// `arp=up`.
//
//   track keys patch=wurly strum=0.015
//   Dm7:4 G_7:2 G_7/B:2@0.5 | [C4 E4 G4 D5]:4
//   track box patch=musicbox arp=updown arp_octaves=2
//   Dm7:4 G_7:4
//
// Like phrases (compose.rs) this only turns tokens into other tokens: a name
// becomes the `[A3 C4 E4 G4]` one would have typed, and an arpeggio the
// single notes. The names are the guitar's. A chord is voiced on its own,
// near one place on the keyboard: the next one is then never far away, and
// changing a bar changes no chord after it.

use crate::compose::{Played, Step};
use crate::guitar::score::{parse_chord_name, ChordName};
use crate::song::parse_note;

/// An arpeggio of one line grows no longer than this.
const MAX_STEPS: usize = 100_000;

/// How a keyboard track plays its chords.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hands {
    /// The key a named chord sits around.
    around: i32,
    /// Seconds from one note of a chord to the next, low to high (below 0:
    /// high to low).
    pub strum: f64,
    arp: Option<Arp>,
    /// An arpeggio's note, in beats, and the octaves it runs through.
    step: f64,
    octaves: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Arp {
    Up,
    Down,
    UpDown,
}

impl Hands {
    /// The hands of a track that says nothing about them. (B3 is the middle
    /// of the chords in songs/.)
    pub const PLAIN: Self = Self { around: 59, strum: 0.0, arp: None, step: 0.25, octaves: 1 };

    /// Take one option of a track line; false if it is about something else.
    pub fn option(&mut self, opt: &str) -> Result<bool, String> {
        let Some((name, v)) = opt.split_once('=') else { return Ok(false) };
        let number = |lo: f64, hi: f64| v.parse::<f64>().ok().filter(|x| (lo..=hi).contains(x));
        let wrong = |what: &str| format!("{opt}: {what}");
        match name {
            "around" => {
                let key = parse_note(v).ok().filter(|k| (24..=108).contains(k));
                self.around = key.ok_or_else(|| wrong("the note chords sit around, C1 to C8"))? as i32;
            }
            "strum" => {
                self.strum = number(-0.2, 0.2).ok_or_else(|| wrong("seconds from note to note, -0.2 to 0.2"))?;
            }
            "arp" => {
                self.arp = Some(match v {
                    "up" => Arp::Up,
                    "down" => Arp::Down,
                    "updown" => Arp::UpDown,
                    _ => return Err(wrong("up, down or updown")),
                });
            }
            "arp_step" => self.step = number(0.03125, 16.0).ok_or_else(|| wrong("beats a note, 1/32 to 16"))?,
            "arp_octaves" => {
                self.octaves = number(1.0, 4.0).filter(|o| o.fract() == 0.0).ok_or_else(|| wrong("1 to 4"))? as i32;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Spell out the chord names among `steps` and break chords if `arp=`
    /// asks for it. `len` is the track's own. Also a likely slip, in words.
    pub fn spell(&self, steps: Vec<Step>, len: f64) -> Result<(Vec<Step>, Option<String>), String> {
        let mut out = Vec::with_capacity(steps.len());
        let (mut named, mut seventh) = (false, None);
        for (token, played) in steps {
            let end = match token.find(']') {
                Some(i) => i + 1,
                None => token.find([':', '@', '~', '?', '>', '=']).unwrap_or(token.len()),
            };
            let (head, tail) = token.split_at(end);
            let is_note = parse_note(head).is_ok();
            let notes: Vec<String> = match head.strip_prefix('[') {
                Some(notes) => notes.trim_end_matches(']').split_whitespace().map(String::from).collect(),
                None if is_note => Vec::new(),
                None => match parse_chord_name(head) {
                    Ok(chord) if chord.pos.is_none() => self.voice(&chord),
                    _ => Vec::new(),
                },
            };
            let by_name = !notes.is_empty() && !head.starts_with('[');
            named |= by_name;
            // (a letter first: 67 is a key's number)
            if is_note && seventh.is_none() && head.as_bytes()[0] > b'9' && head.ends_with(['7', '9']) {
                seventh = Some(head.to_string());
            }
            let Some(arp) = self.arp.filter(|_| !notes.is_empty()) else {
                out.push((if by_name { format!("[{}]{tail}", notes.join(" ")) } else { token }, played));
                continue;
            };

            if token.contains(['>', '=']) {
                return Err(format!("token '{token}': arp= plays the notes one by one, without a bend or a lyric"));
            }
            let (before, after) = tail.split_once(':').unwrap_or((tail, ""));
            let cut = after.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(after.len());
            let beats = match tail.contains(':') {
                true => after[..cut].parse::<f64>().ok().filter(|b| *b > 0.0),
                false => Some(played.default_len.unwrap_or(len)),
            };
            let beats = beats.ok_or_else(|| format!("token '{token}': invalid duration"))?;
            // (a stretched phrase has longer chords, not slower arpeggios)
            let step = self.step / played.stretch;
            for (k, (note, octave)) in self.order(arp, notes.len()).into_iter().cycle().enumerate() {
                let left = beats - k as f64 * step;
                if left < 1e-6 {
                    break;
                }
                if out.len() > MAX_STEPS {
                    return Err(format!("token '{token}': an arpeggio of over {MAX_STEPS} notes"));
                }
                let note = format!("{}:{}{before}{}", notes[note], step.min(left), &after[cut..]);
                let semitones = played.semitones.saturating_add(12 * octave);
                out.push((note, Played { semitones, ..played }));
            }
        }
        let slip = seventh.filter(|_| named).map(|n| {
            let (root, number) = n.split_at(n.len() - 1);
            format!("'{n}' is the note {root} in octave {number}; the chord is {root}_{number}")
        });
        Ok((out, slip))
    }

    /// A chord's notes, close together and as near to `around` as they go
    /// without two of them a semitone apart (or a fifth upside down).
    fn voice(&self, chord: &ChordName) -> Vec<String> {
        const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let is_tone = |key: &i32| chord.ivs.contains(&(key - chord.root).rem_euclid(12));
        let tones: Vec<i32> = (0..128).filter(is_tone).collect();
        let size = chord.ivs.len();
        let clash = |w: &[i32]| w.windows(2).any(|p| p[1] - p[0] == 1) || (size == 2 && w[1] - w[0] == 5);
        let far = |w: &[i32]| (w.iter().sum::<i32>() - self.around * size as i32).abs();
        let mut keys = tones.windows(size).min_by_key(|w| (clash(w), far(w))).unwrap_or(&[]).to_vec();
        let below = |&low: &i32| ((low - 12).max(0)..low).find(|k| k % 12 == chord.bass);
        if let Some(bass) = keys.first().and_then(below).filter(|_| chord.slash) {
            keys.insert(0, bass);
        }
        keys.iter().map(|&k| format!("{}{}", NAMES[k as usize % 12], k / 12 - 1)).collect()
    }

    /// The order an arpeggio goes in: which note, and how many octaves up.
    fn order(&self, arp: Arp, notes: usize) -> Vec<(usize, i32)> {
        let mut order: Vec<_> = (0..self.octaves).flat_map(|o| (0..notes).map(move |n| (n, o))).collect();
        match arp {
            Arp::Up => {}
            Arp::Down => order.reverse(),
            // (the top and the bottom once each)
            Arp::UpDown => {
                let back: Vec<_> = order.iter().copied().skip(1).rev().skip(1).collect();
                order.extend(back);
            }
        }
        order
    }
}

#[cfg(test)]
mod tests {
    use crate::song::{parse_song_text, EventKind};

    /// A named chord, a broken one and a strummed one play the events of
    /// their notes written out.
    #[test]
    fn chords_play_as_if_written_out() {
        let events = |options: &str, notes: &str| {
            let song = format!("phrase p\nC:1\ntrack a {options}\nR:0 {notes}\n");
            let song = parse_song_text(&song).unwrap_or_else(|e| panic!("{notes}: {e}"));
            let mut events: Vec<String> = song.events.iter().map(|e| format!("{:.6} {:?}", e.time, e.kind)).collect();
            events.sort();
            events
        };
        for (options, asked, written) in [
            ("", "Am7 Dm7:2@0.5", "[G3 A3 C4 E4] [F3 A3 C4 D4]:2@0.5"),
            ("", "G_7:4 Cmaj7~0.01", "[G3 B3 D4 F4]:4 [C3 E3 G3 B3]~0.01"),
            ("", "C F#m Bb C_5", "[G3 C4 E4] [F#3 A3 C#4] [F3 Bb3 D4] [C4 G4]"),
            ("", "G_7/B Am/A", "[B2 G3 B3 D4 F4] [A2 A3 C4 E4]"),
            ("", "C>+2 p-2", "[G3 C4 E4]>+2 [F3 Bb3 D4]:1"),
            ("around=C5", "Am C", "[A4 C5 E5] [G4 C5 E5]"),
            // C7 is a note, as it always was
            ("", "C7 A4 67", "[C7] [A4] [G4]"),
            ("arp=up", "[C4 E4 G4]:1@0.5", "(C4:0.25@0.5 E4:0.25@0.5 G4:0.25@0.5 C4:0.25@0.5)"),
            ("arp=up swing=0.6", "C:0.6 D4", "G3:0.25 C4:0.25 E4:0.1 D4"),
            ("arp=updown arp_step=0.5", "[C4 E4 G4]:3", "(C4 E4 G4 E4 C4 E4)*"),
            ("arp=down arp_octaves=2 arp_step=0.5", "[C4 E4]:2", "(E5 C5 E4 C4)*"),
            // a stretched phrase holds the chord longer, at the same pace
            ("arp=up", "p*2+12", "(G4 C5 E5 G4 C5 E5 G4 C5)/"),
        ] {
            // (* and / : all of them eighths, or sixteenths)
            let written = match written.strip_suffix(['*', '/']) {
                Some(w) if written.ends_with('*') => w.replace(' ', ":0.5 ").replace(')', ":0.5)"),
                Some(w) => w.replace(' ', ":0.25 ").replace(')', ":0.25)"),
                None => written.to_string(),
            };
            let plain = options.split(' ').filter(|o| o.starts_with("swing")).collect::<String>();
            // (a sum of steps is a hair off the beat it adds up to)
            assert_eq!(events(options, asked), events(&plain, &written), "{options} {asked}");
        }
    }

    #[test]
    fn a_strum_goes_from_low_to_high() {
        let ons = |line: &str| -> Vec<(u8, i32)> {
            let song = parse_song_text(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            let on = |e: &crate::song::SongEvent| match e.kind {
                EventKind::NoteOn { note, .. } => Some((note, (e.time * 1e4).round() as i32)),
                _ => None,
            };
            song.events.iter().filter_map(on).collect()
        };
        assert_eq!(ons("track a strum=0.02\nC:4"), [(55, 0), (60, 200), (64, 400)]);
        assert_eq!(ons("track a strum=-0.02\nC:4"), [(64, 0), (60, 200), (55, 400)]);
        // no later than halfway through the 90 ms this one is held
        assert_eq!(ons("track a strum=0.1\n[C4 E4 G4]:0.2"), [(60, 0), (64, 225), (67, 450)]);
        assert_eq!(ons("track a strum=0.1\nC4 E4"), [(60, 0), (64, 5000)]);
    }

    #[test]
    fn chords_refuse_and_warn() {
        for (song, said) in [
            ("track a\nCfoo:2", "line 2: token 'Cfoo:2': invalid octave"),
            ("track a\nC^5", "line 2: token 'C^5'"),
            ("track a kit=909\nC", "line 2: token 'C'"),
            ("track a arp=sideways\nC", "line 1: arp=sideways: up, down or updown"),
            ("track a strum=1\nC", "line 1: strum=1: seconds"),
            ("track a around=E9\nC", "line 1: around=E9: the note"),
            ("track a arp_octaves=1.5\nC", "line 1: arp_octaves=1.5: 1 to 4"),
            ("track a guitar arp=up\nC", "line 1: around=, strum= and arp= are for"),
            ("track a kit=909 strum=0.01\nBD", "line 1: around=, strum= and arp= are for"),
            ("track a arp=up\nC:2>+2", "line 2: token 'C:2>+2': arp= plays"),
            ("track a arp=up\nC:0", "line 2: token 'C:0': invalid duration"),
            ("track a arp=up\nC:100000", "line 2: token 'C:100000': an arpeggio of over"),
        ] {
            let e = parse_song_text(song).err().unwrap_or_else(|| panic!("{song:?} was taken"));
            assert!(e.starts_with(said), "{song:?}: {e}");
        }
        let warned = |notes: &str| parse_song_text(&format!("track a\n{notes}")).unwrap().warnings;
        assert_eq!(warned("Dm7 G7 C"), ["line 2: 'G7' is the note G in octave 7; the chord is G_7"]);
        assert!(warned("Dm7 G_7 C 67").is_empty() && warned("C6 G7 E7").is_empty());
    }
}
