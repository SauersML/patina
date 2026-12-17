// Which note was meant, and on which beat.
//
// A voice is never quite on a key nor quite on the beat, and nobody wants to be asked.
// But how far its notes lie from the song's places says how exactly this voice sings,
// and that decides:
//
//   sung = meant + what all notes are off by + an error of this singer's size
//
// All three are looked for at once, with what the song says about what is likely: its
// scale and what sounds at that moment, the beat before the eighth before the sixteenth.
// Someone who sings exactly gets what they sang, a note outside the key too; of someone who
// sings roughly the song decides more. Nothing here is a switch.

use crate::tune::Analysis;

/// A note as it was sung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sung {
    /// Seconds of the song.
    pub start: f64,
    pub end: f64,
    /// A MIDI note, in fractions.
    pub pitch: f64,
    /// dB.
    pub level: f64,
}

impl Sung {
    /// The notes of a take that begins on second `from` of the song.
    pub fn all(take: &Analysis, from: f64) -> Vec<Sung> {
        let one = |note: &crate::tune::notes::Note| {
            // Where the voice wanted to go, and not how it came there: a scoop and the
            // slide to the next note are no part of that
            let len = (note.b - note.a) as f64;
            let core = note.a + (INTO * len) as usize..note.a + (UP_TO * len).ceil() as usize;
            let mut pitch: Vec<f64> = take.curves.pitch[core].iter().copied().filter(|p| !p.is_nan()).collect();
            pitch.sort_by(f64::total_cmp);
            let pitch = pitch.get(pitch.len() / 2).copied().unwrap_or(note.center) / 100.0;
            Sung { start: from + note.start, end: from + note.end, pitch, level: note.level_db }
        };
        take.notes.iter().map(one).collect()
    }

    fn len(&self) -> f64 {
        self.end - self.start
    }
}

/// The part of a note that is on its pitch.
const INTO: f64 = 0.35;
const UP_TO: f64 = 0.9;

// ---- keys

/// How sure a scale is of its own notes: so much is left for the five others together.
const OUTSIDE: f64 = 0.06;
/// A minor key's raised seventh is rarer than the plain one.
const RAISED: f64 = 0.3;
/// What sounds at the same moment is as likely as this against the scale.
const SOUNDING: f64 = 0.25;
/// The song's notes count as this many at most: a long song is not surer than that.
const MOST_NOTES: f64 = 40.0;
/// How exactly people sing, in semitones, and how common that is.
const PITCH_ERRORS: [(f64, f64); 5] = [(0.10, 0.10), (0.16, 0.30), (0.24, 0.35), (0.34, 0.18), (0.45, 0.07)];
/// Along with a song nobody is off by much as a whole.
const PITCH_OFF: f64 = 0.15;
/// A slip is anywhere.
const SLIP: f64 = 0.01;
/// A note this short has twice the variance.
const SHORT_S: f64 = 0.1;

/// The 24 scales, as the chance of each pitch class.
fn scales() -> Vec<(f64, [f64; 12])> {
    let mut all = Vec::with_capacity(24);
    for (steps, common) in [([0, 2, 4, 5, 7, 9, 11], 1.0 - RAISED), ([0, 2, 3, 5, 7, 8, 11], RAISED)] {
        for root in 0..12 {
            let mut chance = [OUTSIDE / 5.0; 12];
            steps.iter().for_each(|step| chance[(root + step) % 12] = (1.0 - OUTSIDE) / 7.0);
            all.push((f64::ln(common / 12.0), chance));
        }
    }
    all
}

fn bell(x: f64, sigma: f64) -> f64 {
    (-0.5 * (x / sigma).powi(2)).exp() / (sigma * std::f64::consts::TAU.sqrt())
}

fn sum_of_exps(all: &[f64]) -> f64 {
    let most = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    most + all.iter().map(|x| (x - most).exp()).sum::<f64>().ln()
}

/// What the notes were meant to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub keys: Vec<i32>,
    /// How far all of them are off, and how exactly it was sung, in semitones.
    pub off: f64,
    pub error: f64,
}

/// The keys that were meant. `song`: how much there is of each pitch class around the
/// take. `sounding`: what the song plays while each note is sung.
pub fn keys(sung: &[Sung], song: &[f64; 12], sounding: &[Vec<i32>]) -> Keys {
    let all: f64 = song.iter().sum();
    let less = if all > MOST_NOTES { MOST_NOTES / all } else { 1.0 };
    let scales: Vec<(f64, [f64; 12])> = scales()
        .into_iter()
        .map(|(common, chance)| {
            let fits: f64 = song.iter().zip(&chance).map(|(n, p)| n * less * p.ln()).sum();
            (common + fits, chance)
        })
        .collect();
    // The chance of a key for note `k` in a scale
    let likely = |k: usize, chance: &[f64; 12], key: i32| {
        let class = key.rem_euclid(12);
        let now = sounding.get(k).map_or(&[][..], Vec::as_slice);
        let own = chance[class as usize];
        if now.is_empty() {
            return own;
        }
        let there = now.iter().filter(|p| p.rem_euclid(12) == class).count() as f64 / now.len() as f64;
        (1.0 - SOUNDING) * own + SOUNDING * there
    };
    let near = |x: f64| (x.round() as i32 - 1)..=(x.round() as i32 + 1);
    let width = |s: &Sung, error: f64| error * (1.0 + (SHORT_S / s.len().max(0.02)).powi(2)).sqrt();
    let heard = |s: &Sung, off: f64, error: f64, key: i32| bell(s.pitch - off - key as f64, width(s, error)) + SLIP;

    let mut best = (f64::NEG_INFINITY, 0.0, 0.24);
    for step in -25..=25 {
        let off = step as f64 * 0.02;
        for (error, common) in PITCH_ERRORS {
            let of_scale = |(fits, chance): &(f64, [f64; 12])| {
                let note = |(k, s): (usize, &Sung)| {
                    let x = s.pitch - off;
                    near(x).map(|key| heard(s, off, error, key) * likely(k, chance, key)).sum::<f64>().ln()
                };
                fits + sung.iter().enumerate().map(note).sum::<f64>()
            };
            let fits: Vec<f64> = scales.iter().map(of_scale).collect();
            let total = sum_of_exps(&fits) + bell(off, PITCH_OFF).ln() + f64::ln(common);
            if total > best.0 {
                best = (total, off, error);
            }
        }
    }
    let (_, off, error) = best;

    // How well each scale fits, the voice heard too: then each note for itself
    let of_scale = |(fits, chance): &(f64, [f64; 12])| {
        let note = |(k, s): (usize, &Sung)| {
            near(s.pitch - off).map(|key| heard(s, off, error, key) * likely(k, chance, key)).sum::<f64>().ln()
        };
        fits + sung.iter().enumerate().map(note).sum::<f64>()
    };
    let fits: Vec<f64> = scales.iter().map(of_scale).collect();
    let sum = sum_of_exps(&fits);
    let meant = |(k, s): (usize, &Sung)| {
        let chance = |key: i32| {
            let in_scales = scales.iter().zip(&fits).map(|((_, chance), fit)| (fit - sum).exp() * likely(k, chance, key));
            heard(s, off, error, key) * in_scales.sum::<f64>()
        };
        let x = s.pitch - off;
        near(x).max_by(|a, b| chance(*a).total_cmp(&chance(*b))).unwrap_or(x.round() as i32)
    };
    Keys { keys: sung.iter().enumerate().map(meant).collect(), off, error }
}

/// How many semitones up the line belongs on a track that plays from `low` to `high`:
/// none if it lies there already, else to the nearest octave that does. Someone who hums a
/// bass line hums it where they can.
pub fn octave(keys: &[i32], range: Option<(i32, i32)>) -> i32 {
    const BESIDE: i32 = 5;
    let Some((low, high)) = range.filter(|_| !keys.is_empty()) else { return 0 };
    let mut sorted = keys.to_vec();
    sorted.sort_unstable();
    let middle = sorted[sorted.len() / 2];
    if (low - BESIDE..=high + BESIDE).contains(&middle) {
        return 0;
    }
    // (the nearest one that lies in it; a track of a few notes may have none)
    let to = if middle > high { high } else { low };
    let near = 12 * ((to - middle) as f64 / 12.0).round() as i32;
    let into = near + if middle > high { -12 } else { 12 };
    if (low..=high).contains(&(middle + near)) || !(low..=high).contains(&(middle + into)) { near } else { into }
}

// ---- beats

/// Places are counted in twelfths of a beat: three are a sixteenth, four a triplet eighth.
const TWELVE: i64 = 12;
/// How unlikely a place is, against one on the beat.
const EIGHTH: f64 = 0.5;
const SIXTEENTH: f64 = 1.4;
const TRIPLET: f64 = 2.6;
/// Straight and triplets in one beat.
const MIXED: f64 = 3.0;
/// How exactly people sing on the beat, seconds, and how common that is.
const TIME_ERRORS: [(f64, f64); 4] = [(0.014, 0.15), (0.024, 0.35), (0.038, 0.35), (0.060, 0.15)];
/// How late all of it is, around what is known: seconds.
const LATE: f64 = 0.035;
const EARLIEST: i32 = -90;
const LATEST: i32 = 180;
/// No note is further from its place than this many errors: it is a slip.
const FAR: f64 = 3.0;
/// To leave a note out costs this, and more for each second it lasts: a scoop that
/// became a note of its own.
const LEFT_OUT: f64 = 3.5;
const LEFT_OUT_S: f64 = 25.0;

/// The seconds of the song's beats, both ways.
pub trait Clock {
    fn secs(&self, beat: f64) -> f64;
    fn beat(&self, secs: f64) -> f64;
}

/// Where the notes begin.
#[derive(Clone, Debug, PartialEq)]
pub struct Beats {
    /// For each note its place in twelfths of a beat, or None: it is left out.
    pub places: Vec<Option<i64>>,
    /// Seconds by which all of it was late, and how exactly it was sung.
    pub late: f64,
    pub error: f64,
}

/// The beat of a place. `swing` is the track's own: it plays every second sixteenth late.
pub fn beat_of(place: i64, swing: f64) -> f64 {
    let beat = place as f64 / TWELVE as f64;
    if place.rem_euclid(6) == 3 { beat + 0.5 * (swing - 0.5) } else { beat }
}

fn rare(place: i64) -> f64 {
    match place.rem_euclid(TWELVE) {
        0 => 0.0,
        6 => EIGHTH,
        3 | 9 => SIXTEENTH,
        _ => TRIPLET,
    }
}

/// Whether two notes in one beat are on places that don't go together.
fn mixed(a: i64, b: i64) -> bool {
    let is_triplet = |p: i64| p.rem_euclid(4) == 0 && p.rem_euclid(TWELVE) != 0;
    let is_straight = |p: i64| p.rem_euclid(3) == 0 && p.rem_euclid(TWELVE) != 0;
    a.div_euclid(TWELVE) == b.div_euclid(TWELVE) && (is_triplet(a) && is_straight(b) || is_straight(a) && is_triplet(b))
}

/// The places on which the notes were meant to begin. `habit`: how late takes are here, as
/// far as anyone knows.
pub fn beats(sung: &[Sung], clock: &dyn Clock, swing: f64, habit: f64) -> Beats {
    // Every place a note could mean, and its second
    let around = |s: &Sung| {
        let from = clock.beat(s.start - habit - 0.001 * LATEST as f64) * TWELVE as f64;
        let to = clock.beat(s.start - habit - 0.001 * EARLIEST as f64) * TWELVE as f64;
        let all = from.floor() as i64 - 3..=to.ceil() as i64 + 3;
        let known = all.filter(|p| *p >= 0 && (p.rem_euclid(3) == 0 || p.rem_euclid(4) == 0));
        known.map(|p| (p, clock.secs(beat_of(p, swing)))).collect::<Vec<_>>()
    };
    let around: Vec<Vec<(i64, f64)>> = sung.iter().map(around).collect();
    let out: Vec<f64> = sung.iter().map(|s| LEFT_OUT + LEFT_OUT_S * s.len()).collect();

    let mut best = (f64::INFINITY, Beats { places: vec![None; sung.len()], late: habit, error: 0.024 });
    for ms in (EARLIEST..=LATEST).step_by(5) {
        let late = habit + 0.001 * ms as f64;
        for (error, common) in TIME_ERRORS {
            let own = 0.5 * ((late - habit) / LATE).powi(2) - f64::ln(common) + sung.len() as f64 * f64::ln(error / 0.024);
            if own >= best.0 {
                continue;
            }
            let (cost, places) = path(sung, &around, &out, late, error);
            if own + cost < best.0 {
                best = (own + cost, Beats { places, late, error });
            }
        }
    }
    best.1
}

/// The cheapest way through the notes, each on a later place than the one before.
fn path(sung: &[Sung], around: &[Vec<(i64, f64)>], out: &[f64], late: f64, error: f64) -> (f64, Vec<Option<i64>>) {
    /// So many notes in a row may be left out.
    const IN_A_ROW: usize = 3;
    // for each note and place: the cost up to there, and the note and place before
    let mut ways: Vec<Vec<(f64, Option<(usize, usize)>)>> = Vec::with_capacity(sung.len());
    let mut skipped = 0.0;
    for (k, s) in sung.iter().enumerate() {
        let mut row = Vec::with_capacity(around[k].len());
        for &(place, secs) in &around[k] {
            let off = ((s.start - late - secs) / error).abs().min(FAR);
            // (the first note, or all before it left out)
            let mut way = (if k <= IN_A_ROW { skipped } else { f64::INFINITY }, None);
            let mut left_out = 0.0;
            for before in (k.saturating_sub(IN_A_ROW + 1)..k).rev() {
                for (i, &(earlier, _)) in around[before].iter().enumerate() {
                    if earlier >= place {
                        break;
                    }
                    let cost = ways[before][i].0 + left_out + if mixed(earlier, place) { MIXED } else { 0.0 };
                    if cost < way.0 {
                        way = (cost, Some((before, i)));
                    }
                }
                left_out += out[before];
            }
            row.push((way.0 + 0.5 * off * off + rare(place), way.1));
        }
        ways.push(row);
        skipped += out[k];
    }
    let mut end = (skipped, None);
    let mut left_out = 0.0;
    for k in (0..sung.len()).rev().take(IN_A_ROW + 1) {
        for (i, way) in ways[k].iter().enumerate() {
            if way.0 + left_out < end.0 {
                end = (way.0 + left_out, Some((k, i)));
            }
        }
        left_out += out[k];
    }
    let mut places = vec![None; sung.len()];
    let mut at = end.1;
    while let Some((k, i)) = at {
        places[k] = Some(around[k][i].0);
        at = ways[k][i].1;
    }
    (end.0, places)
}

/// How long each note is, in twelfths, once it is known where they begin. A breath or a
/// consonant between two notes is no rest.
pub fn lengths(sung: &[Sung], beats: &Beats, clock: &dyn Clock) -> Vec<i64> {
    const NO_REST_S: f64 = 0.16;
    let twelfths = |secs: f64| clock.beat(secs - beats.late) * TWELVE as f64;
    let length = |k: usize| {
        let Some(from) = beats.places[k] else { return 0 };
        let next = (k + 1..sung.len()).find_map(|n| Some((n, beats.places[n]?)));
        // (in the steps of the beat it begins in)
        let step = if from.rem_euclid(TWELVE) != 0 && from.rem_euclid(4) == 0 { 4 } else { 3 };
        let end = twelfths(sung[k].end);
        let own = (((end - from as f64) / step as f64).round() as i64).max(1) * step;
        match next {
            Some((n, to)) if to > from => {
                let slurred = sung[n].start - sung[k].end < NO_REST_S;
                if slurred || from + own > to { to - from } else { own }
            }
            _ => own,
        }
    };
    (0..sung.len()).map(length).collect()
}

/// How hard each note is struck, around `own`: the loudest are not much more than that.
pub fn levels(sung: &[Sung], own: f32) -> Vec<f32> {
    let mut sorted: Vec<f64> = sung.iter().map(|s| s.level).collect();
    sorted.sort_by(f64::total_cmp);
    let Some(middle) = sorted.get(sorted.len() / 2) else { return Vec::new() };
    let level = |s: &Sung| {
        let louder = ((s.level - middle) / 40.0) as f32;
        let level = (own + louder).clamp(0.3, 1.0);
        (level * 20.0).round() / 20.0
    };
    sung.iter().map(level).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 120 beats a minute.
    struct Steady;
    impl Clock for Steady {
        fn secs(&self, beat: f64) -> f64 {
            0.5 * beat
        }
        fn beat(&self, secs: f64) -> f64 {
            2.0 * secs
        }
    }

    fn line(notes: &[(f64, f64, f64)]) -> Vec<Sung> {
        notes.iter().map(|&(start, end, pitch)| Sung { start, end, pitch, level: -20.0 }).collect()
    }

    /// Half a second each, one after the other.
    fn held(pitches: &[f64]) -> Vec<Sung> {
        let note = |(k, p): (usize, &f64)| (0.5 * k as f64, 0.5 * k as f64 + 0.45, *p);
        line(&pitches.iter().enumerate().map(note).collect::<Vec<_>>())
    }

    /// C major, as a song with some chords has it.
    fn c_major() -> [f64; 12] {
        let mut song = [0.0; 12];
        [0, 4, 7, 5, 9, 0, 7, 11, 2, 9, 0, 4].iter().for_each(|class| song[*class] += 1.0);
        song
    }

    #[test]
    fn a_rough_voice_is_in_the_key_and_an_exact_one_is_where_it_sings() {
        // C D E F G, each somewhere else beside its key; the E is nearly an E flat
        let rough = held(&[60.35, 61.7, 63.45, 65.4, 66.62, 64.3, 61.8]);
        assert_eq!(keys(&rough, &c_major(), &[]).keys, [60, 62, 64, 65, 67, 64, 62]);
        // the same places, but everything else is exact: that is a blue note
        let exact = held(&[60.02, 62.0, 63.08, 65.01, 66.98, 63.04, 62.03, 60.0]);
        assert_eq!(keys(&exact, &c_major(), &[]).keys, [60, 62, 63, 65, 67, 63, 62, 60]);
    }

    #[test]
    fn a_voice_that_is_flat_as_a_whole_is_not_wrong_as_a_whole() {
        let flat: Vec<f64> = [60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0].iter().map(|p| p - 0.38).collect();
        let meant = keys(&held(&flat), &c_major(), &[]);
        assert_eq!(meant.keys, [60, 62, 64, 65, 67, 69, 71, 72]);
        assert!((meant.off + 0.38).abs() < 0.08, "{meant:?}");
    }

    #[test]
    fn what_sounds_at_that_moment_counts() {
        // between F and F#, over a D major chord in C major
        let sung = held(&[62.1, 65.6, 69.05]);
        let chord = vec![vec![50, 54, 57]; 3];
        assert_eq!(keys(&sung, &c_major(), &chord).keys[1], 66);
        assert_eq!(keys(&sung, &c_major(), &[]).keys[1], 65);
    }

    #[test]
    fn a_bass_line_goes_down_where_the_bass_is() {
        assert_eq!(octave(&[57, 60, 55], Some((33, 45))), -12);
        assert_eq!(octave(&[60, 64, 67], Some((60, 72))), 0);
        assert_eq!(octave(&[62, 64, 67], None), 0);
        assert_eq!(octave(&[48, 52], Some((72, 84))), 24);
    }

    #[test]
    fn a_line_that_is_late_as_a_whole_is_on_the_beat() {
        // quarter, two eighths, a quarter and a half, 70 ms late and a little uneven
        let at = [0.0, 0.5, 0.75, 1.0, 1.5];
        let uneven = [0.012, -0.015, 0.008, -0.01, 0.014];
        let notes: Vec<_> = at.iter().zip(uneven).map(|(t, u)| (t + 2.0 + 0.07 + u, t + 2.2, 60.0)).collect();
        let got = beats(&line(&notes), &Steady, 0.5, 0.0);
        assert_eq!(got.places, [48, 60, 66, 72, 84].map(Some), "{got:?}");
        assert!((got.late - 0.07).abs() < 0.021, "{got:?}");
    }

    #[test]
    fn triplets_and_swing_are_heard() {
        let third = 0.5 / 3.0;
        let notes: Vec<_> = (0..9).map(|k| (1.0 + third * k as f64, 1.1 + third * k as f64, 60.0)).collect();
        let got = beats(&line(&notes), &Steady, 0.5, 0.0);
        assert_eq!(got.places, (0..9).map(|k| Some(24 + 4 * k)).collect::<Vec<_>>());
        // sixteenths that lean as the track does are sixteenths
        let at = |k: i64| Steady.secs(beat_of(24 + 3 * k, 0.62));
        let notes: Vec<_> = (0..12).map(|k| (at(k), at(k) + 0.09, 60.0)).collect();
        let got = beats(&line(&notes), &Steady, 0.62, 0.0);
        assert_eq!(got.places, (0..12).map(|k| Some(24 + 3 * k)).collect::<Vec<_>>());
    }

    #[test]
    fn a_scoop_is_no_note_and_a_breath_no_rest() {
        let sung = line(&[(1.0, 1.42, 60.0), (1.46, 1.49, 61.0), (1.5, 1.95, 62.0), (2.5, 3.4, 64.0)]);
        let got = beats(&sung, &Steady, 0.5, 0.0);
        assert_eq!(got.places, [Some(24), None, Some(36), Some(60)]);
        assert_eq!(lengths(&sung, &got, &Steady), [12, 0, 12, 21]);
    }
}
