// Sing it, and it's in the song.
//
//   patina sing x.song take.wav --track lead --at m5
//
// While the song plays somebody hums a line, or does the drums with their mouth, and it
// stands under the track as notes, in the key and on the beat of the song unless they
// meant otherwise:
//
//   the take      without what the loudspeakers played (sing/echo.rs)
//   its notes     tune/pyin.rs and tune/notes.rs; or its hits, sing/hits.rs
//   what is meant sing/sung.rs: a key, a beat, and how exactly this voice sings, at once
//   the text      hand/line.rs: one line, one splice, one step back
//
// A take only needs to say on which second of the song it begins. If the song goes
// round, that counts on through the rounds, and so do the notes: what is sung over the
// end of the round stands at its start.

pub mod cli;
#[cfg(feature = "app")]
pub mod ear;
pub mod echo;
pub mod hits;
#[cfg(feature = "app")]
pub mod leave;
pub mod sung;

use crate::hand::{Hand, Tone};
use crate::song::places::{By, Step, What};
use crate::tune;
use std::f64::consts::TAU;
use std::sync::Arc;
use sung::{Clock, Sung};

/// Only for this trial: with the rule about leftovers or without.
pub static RULE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// What was sung.
pub struct Take<'a> {
    pub x: &'a [f32],
    pub rate: u32,
    /// What the loudspeakers played meanwhile, left and right, at the same rate.
    pub played: Option<[&'a [f32]; 2]>,
    /// The second of the song that was heard when the take begins.
    pub from: f64,
    /// How late takes are here, seconds, as far as anyone knows.
    pub late: f64,
}

/// What was meant: the notes, for `Hand::write_line`.
pub struct Heard {
    pub tones: Vec<Tone>,
    /// Seconds by which all of it was late: the next take is likely to be, too.
    pub late: f64,
}

/// A note this far under the loudest is somebody in the next room, dB.
const NEXT_ROOM: f64 = 25.0;
/// A note that stands less than this over what was taken out at its own pitch is what is
/// left of the song there, dB.
const LEFT_OVER: f64 = -8.0;
/// A note is compared with the song in pieces this long, seconds.
const PIECE_S: f64 = 0.064;
/// The notes around a take say more about its key than those far away, beats.
const NEARBY: f64 = 32.0;
/// A held note counts as this many beats at most.
const HELD: f64 = 2.0;
/// A hit is written this long at most, in twelfths of a beat.
const HIT: i64 = 12;

/// The song's beats, looked up both ways.
struct Beats(Arc<dyn Fn(f64) -> f64 + Send + Sync>);

impl Clock for Beats {
    fn secs(&self, beat: f64) -> f64 {
        (self.0)(beat)
    }

    fn beat(&self, secs: f64) -> f64 {
        let (mut low, mut high) = (0.0, 1.0);
        while self.secs(high) < secs && high < 1e6 {
            (low, high) = (high, 2.0 * high);
        }
        for _ in 0..48 {
            let middle = 0.5 * (low + high);
            if self.secs(middle) < secs {
                low = middle;
            } else {
                high = middle;
            }
        }
        0.5 * (low + high)
    }
}

/// The notes that were meant for `track`. `row`: on a drum track, the drum that was pointed at.
pub fn hear(hand: &Hand, take: &Take, track: &str, row: Option<i32>) -> Result<Heard, String> {
    let none = || format!("there is no track {track}");
    let (block, by) = (hand.block(track).ok_or_else(none)?, hand.player(track).ok_or_else(none)?);
    let clock = Beats(hand.song.clock.time_of.clone().ok_or("this song has no beats")?);
    let (swing, vel) = (block.option("swing").unwrap_or(0.5), block.option("vel").unwrap_or(0.8) as f32);
    let voice = take.played.map(|played| echo::without(take.x, played, take.rate));
    let x = voice.as_deref().unwrap_or(take.x);
    let (sung, mut keys): (Vec<Sung>, Vec<i32>) = match by {
        By::Drums => {
            let hits = hits::hits(x, take.rate);
            let one = |hit: &hits::Hit| Sung { start: take.from + hit.at, end: take.from + hit.at + 0.05, pitch: 0.0, level: hit.level };
            (hits.iter().map(one).collect(), hits::drums(&hits, row))
        }
        _ => {
            let mut notes = Sung::all(&tune::analyze(x, take.rate), take.from);
            let loudest = notes.iter().map(|n| n.level).fold(f64::NEG_INFINITY, f64::max);
            notes.retain(|n| n.level > loudest - NEXT_ROOM);
            if let Some(voice) = voice.as_ref().filter(|_| RULE.load(std::sync::atomic::Ordering::Relaxed)) {
                notes.retain(|n| over_the_song(take, voice, n) > LEFT_OVER);
            }
            (notes, Vec::new())
        }
    };
    let beats = sung::beats(&sung, &clock, swing, take.late);
    let mut lengths = sung::lengths(&sung, &beats, &clock);
    let levels = sung::levels(&sung, vel);
    let round = hand.song.clock.round.map(|round| round.beats);
    let place = |beat: f64| round.map_or(beat, |round| beat % round);

    if by == By::Drums {
        let on: Vec<i64> = beats.places.iter().flatten().copied().collect();
        for (length, place) in lengths.iter_mut().zip(&beats.places) {
            let next = place.and_then(|place| on.iter().find(|p| **p > place).map(|next| next - place));
            *length = next.unwrap_or(HIT).min(HIT);
        }
    } else {
        // (a scoop that is left out says nothing about the key)
        let kept: Vec<bool> = beats.places.iter().map(Option::is_some).collect();
        let sings: Vec<Sung> = sung.iter().zip(&kept).filter(|(_, kept)| **kept).map(|(s, _)| *s).collect();
        let middle = |s: &Sung| place(clock.beat(0.5 * (s.start + s.end) - beats.late));
        let at: Vec<f64> = sings.iter().map(middle).collect();
        let sounding: Vec<Vec<i32>> = at.iter().map(|beat| sounding(hand, block.part, *beat)).collect();
        let meant = sung::keys(&sings, &classes(hand, &at), &sounding).keys;
        let up = sung::octave(&meant, range(hand, block.part));
        let mut meant = meant.into_iter();
        keys = kept.iter().map(|kept| if *kept { meant.next().unwrap_or(0) + up } else { 0 }).collect();
    }

    let mut tones: Vec<Tone> = Vec::with_capacity(keys.len());
    for (k, on) in beats.places.iter().enumerate() {
        let Some(on) = on else { continue };
        let beat = place(*on as f64 / 12.0);
        let tone = Tone { beat, beats: lengths[k] as f64 / 12.0, key: keys[k], level: levels[k] };
        // (sung again in the next round: the later one counts)
        tones.retain(|t| (t.beat - beat).abs() > 1e-6 || t.key != tone.key);
        tones.push(tone);
    }
    if tones.is_empty() {
        return Err("there was no note in that".into());
    }
    Ok(Heard { tones, late: beats.late })
}

/// How far a note stands over what was taken out of the take at its own pitch, dB. Whoever
/// wears headphones stands far over it: there was nothing to take out.
pub fn over_the_song(take: &Take, voice: &[f32], note: &Sung) -> f64 {
    let rate = take.rate as f64;
    let at = |secs: f64| (((secs - take.from) * rate).max(0.0) as usize).min(voice.len());
    let (from, to, long) = (at(note.start), at(note.end), (PIECE_S * rate) as usize);
    let hz = 440.0 * 2f64.powf((note.pitch - 69.0) / 12.0);
    let (mut own, mut song) = (0.0, 0.0);
    for begin in (from..to.saturating_sub(long).max(from + 1)).step_by(long / 2) {
        for h in 1..=4 {
            let turn = TAU * h as f64 * hz / rate;
            let mut sums = [0.0f64; 4];
            for i in begin..(begin + long).min(voice.len()) {
                let ease = 0.5 - 0.5 * (TAU * (i - begin) as f64 / long as f64).cos();
                let (sin, cos) = (turn * (i - begin) as f64).sin_cos();
                let (left, gone) = (ease * voice[i] as f64, ease * (take.x[i] - voice[i]) as f64);
                let parts = [left * sin, left * cos, gone * sin, gone * cos];
                sums.iter_mut().zip(parts).for_each(|(sum, part)| *sum += part);
            }
            own += sums[0].powi(2) + sums[1].powi(2);
            song += sums[2].powi(2) + sums[3].powi(2);
        }
    }
    10.0 * (own.max(f64::MIN_POSITIVE) / song.max(f64::MIN_POSITIVE)).log10()
}

/// What has a pitch in the song, but not the drums.
fn pitched(hand: &Hand) -> impl Iterator<Item = (&Step, &[f64])> {
    fn own(step: &Step) -> Option<(&Step, &[f64])> {
        match &step.what {
            What::Notes { pitches, .. } | What::Played { pitches, .. } if !matches!(step.by, By::Drums | By::Slices) => {
                Some((step, pitches))
            }
            _ => None,
        }
    }
    hand.steps.iter().filter_map(own)
}

fn class(pitch: f64) -> usize {
    (pitch.round() as i64).rem_euclid(12) as usize
}

/// How much there is of each pitch class around these beats.
fn classes(hand: &Hand, at: &[f64]) -> [f64; 12] {
    let middle = at.iter().sum::<f64>() / at.len().max(1) as f64;
    let mut classes = [0.0; 12];
    for (step, pitches) in pitched(hand) {
        let near = 1.0 / (1.0 + ((step.beat - middle) / NEARBY).powi(2));
        let held = (step.end - step.beat).clamp(0.0, HELD);
        pitches.iter().for_each(|pitch| classes[class(*pitch)] += near * held);
    }
    classes
}

/// What the other tracks play on this beat.
fn sounding(hand: &Hand, part: usize, beat: f64) -> Vec<i32> {
    let now = pitched(hand).filter(|(step, _)| step.part != part && step.beat <= beat && beat < step.end);
    now.flat_map(|(_, pitches)| pitches.iter().map(|pitch| pitch.round() as i32)).collect()
}

/// From where to where the track plays, its few highest and lowest notes left out.
fn range(hand: &Hand, part: usize) -> Option<(i32, i32)> {
    let own = pitched(hand).filter(|(step, _)| step.part == part);
    let mut all: Vec<i32> = own.flat_map(|(_, pitches)| pitches.iter().map(|pitch| pitch.round() as i32)).collect();
    all.sort_unstable();
    let few = all.len() / 10;
    Some((*all.get(few)?, *all.get(all.len().checked_sub(1 + few)?)?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: u32 = 24000;

    /// A plain voice: (second, seconds, MIDI note).
    pub(crate) fn voice(notes: &[(f64, f64, f64)], secs: f64) -> Vec<f32> {
        let mut phase = 0.0f64;
        let sample = |i: usize| {
            let t = i as f64 / RATE as f64;
            let Some(&(at, len, key)) = notes.iter().find(|n| t >= n.0 && t < n.0 + n.1) else { return 0.0 };
            phase = (phase + 440.0 * 2f64.powf((key - 69.0) / 12.0) / RATE as f64).fract();
            let ease = ((t - at) / 0.01).min((at + len - t) / 0.02).clamp(0.0, 1.0);
            let tone: f64 = (1..=6).map(|h| (std::f64::consts::TAU * h as f64 * phase).sin() / h as f64).sum();
            (0.2 * ease * tone) as f32
        };
        (0..(secs * RATE as f64) as usize).map(sample).collect()
    }

    fn sung(song: &str, track: &str, notes: &[(f64, f64, f64)], from: f64) -> Result<String, String> {
        let hand = Hand::read(song, None).unwrap();
        let secs = notes.last().map_or(1.0, |n| n.0 + n.1 + 0.3);
        let x = voice(notes, secs);
        let heard = hear(&hand, &Take { x: &x, rate: RATE, played: None, from, late: 0.0 }, track, None)?;
        let text = hand.write_line(track, &heard.tones)?.hand.text;
        let line = text.lines().find(|line| line.starts_with('>'));
        Ok(line.unwrap_or("").to_string())
    }

    const SONG: &str = "bpm 120\ntrack chords patch=init\n([C3 E3 G3]:4 [F3 A3 C4]:4 [G3 B3 D4]:4 [C3 E3 G3]:4)x2\n\
                        track lead patch=init\n(C5:1 E5:1 G5:2)x2\n";

    #[test]
    fn a_line_is_in_the_key_on_the_beat_and_where_the_track_plays() {
        // from beat 16 on, 60 ms late, an octave down, as well as one can
        let notes = [(0.07, 0.4, 60.2), (0.55, 0.22, 61.85), (0.82, 0.2, 64.15), (1.07, 0.97, 66.9)];
        assert_eq!(sung(SONG, "lead", &notes, 8.0).as_deref(), Ok(">16 C5:1 D5:0.5 E5:0.5 G5:2"));
    }

    #[test]
    fn over_the_end_of_a_round_it_goes_on_at_the_start() {
        let song = format!("round 4 bars\n{SONG}");
        // the second round's last beat, and two of the third
        let notes = [(0.0, 0.45, 72.0), (0.5, 0.45, 74.0), (1.0, 0.45, 76.0)];
        assert_eq!(sung(&song, "lead", &notes, 15.5).as_deref(), Ok(">15 C5:1 >0 D5:1 E5:1"));
    }

    #[test]
    fn a_song_can_begin_with_what_is_sung() {
        let notes = [(0.5, 0.45, 60.0), (1.0, 0.45, 64.0), (1.5, 0.97, 67.0)];
        let song = "bpm 120\nround 8 bars\ntrack lead\n";
        assert_eq!(sung(song, "lead", &notes, 4.0).as_deref(), Ok(">9 C4:1 E4:1 G4:2"));
    }

    #[test]
    fn what_is_left_of_the_song_is_no_note() {
        // both sound at once: the song's note is louder, and a fifth of it is left
        let (sings, song) = (voice(&[(0.0, 1.0, 64.0)], 1.0), voice(&[(0.0, 1.0, 55.0)], 1.0));
        let mixed = |much: f32| -> Vec<f32> { sings.iter().zip(&song).map(|(v, s)| v + much * s).collect() };
        let (x, left) = (mixed(2.0), mixed(0.4));
        let take = Take { x: &x, rate: RATE, played: None, from: 3.0, late: 0.0 };
        let over = |pitch: f64| over_the_song(&take, &left, &Sung { start: 3.0, end: 4.0, pitch, level: 0.0 });
        assert!(over(55.0) < LEFT_OVER && over(64.0) > LEFT_OVER, "{:.1} {:.1}", over(55.0), over(64.0));
    }

    #[test]
    fn it_says_when_there_was_nothing() {
        let hand = Hand::read(SONG, None).unwrap();
        let silence = Take { x: &vec![0.0; RATE as usize], rate: RATE, played: None, from: 0.0, late: 0.0 };
        assert!(hear(&hand, &silence, "lead", None).err().is_some_and(|e| e.contains("no note")));
        assert!(hear(&hand, &silence, "nobody", None).err().is_some_and(|e| e.contains("no track")));
    }
}
