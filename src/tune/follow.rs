// src/tune/follow.rs
//
// `follow=lead` on a double's or a harmony's track line: its words land where
// the lead's do, and the voices end a word together.
//
// A word's place is the start of its vowel. The consonant hangs in front of it
// and is never stretched, so an "s" or a "str" comes before the beat as it was
// sung. The other places that are matched are the ends of the voice and the
// steps to another note on the same vowel.
//
// How late is a word? Both takes are heard every 5 ms: the shape of the
// spectrum in 12 bands, the level, whether there is a voice, and how its pitch
// moves, everything without its mean, so that another throat, level or note of
// the chord doesn't count. One take is then warped onto the other, as Bloom did
// for film dialogue (ICASSP 1984), up to 300 ms either way. But instead of the
// one best way through, all ways are weighed by how well they fit
// (forward-backward over the same lattice). That gives every word its lateness
// and how sure it is: where many ways fit equally well, it says so.
//
// Does the lead sing this at all? The sound on the way has to fit much better
// than the lead's other sounds within two seconds do. A word that isn't in the
// lead goes with its neighbours, and where few words are shared, nothing moves.
//
// What is moved. A word within 15 ms of the lead stays; of what is more, those
// 15 ms are left. Two voices never start in the same millisecond, and nobody
// hears 15.
//
// Where the time goes. Between two words the difference is spread over what
// can take it: silence most, held vowels some, breaths hardly, consonants and
// the first 40 ms of a vowel not at all.

use super::resynth::TimeMap;
use super::Analysis;
use crate::spectral::fft;

/// Seconds between the frames that are compared.
const HOP: f64 = 0.005;
const BANDS: usize = 12;
/// What is heard of a frame: the bands, the level, the voice, the pitch's way.
const HEARD: usize = BANDS + 3;
/// How far from the lead a word is looked for, frames.
const REACH: isize = 60;
/// How far a word may stay from the lead, seconds.
const NEAR: f64 = 0.015;

/// Set while the numbers are being chosen.
fn knob(name: &str, or: f64) -> f64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The start of a vowel.
    Vowel,
    /// A step to another note without a new vowel.
    Step,
    /// The end of the voice.
    End,
}

/// A place of a take that is laid onto the lead's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Take seconds.
    pub at: f64,
    pub kind: Kind,
    /// How much later than the lead it was sung, and how sure that is
    /// (a standard deviation), seconds.
    pub late: f64,
    pub give: f64,
    /// The chance that the lead sings this here at all.
    pub known: f64,
    /// How much earlier it is played, seconds.
    pub moved: f64,
    /// LAB
    pub fit: f64,
}

impl Place {
    /// Not sure enough to be laid by itself: it goes with its neighbours.
    pub fn unsure(&self) -> bool {
        self.known < 0.5 || self.give > 0.025
    }
}

/// What came of following: the places, and the way that lays them onto the lead's
/// (seconds of the output, seconds of the take). By default it follows nobody.
#[derive(Clone, Debug, Default)]
pub struct Follow {
    pub places: Vec<Place>,
    pub map: TimeMap,
}

impl Follow {
    /// The same for the part of the take from this second on.
    pub fn after(&self, secs: f64) -> Follow {
        let knots = self.map.knots.iter().map(|&(o, t)| (o - secs, t - secs)).collect();
        let places = self.places.iter().map(|p| Place { at: p.at - secs, ..*p }).collect();
        Follow { places, map: TimeMap { knots } }
    }

    /// The places that aren't sure, as `tune` lines name them; None if all are.
    pub fn doubts(&self) -> Option<String> {
        let at: Vec<String> = self.places.iter().filter(|p| p.unsure()).map(|p| format!("@{:.2}s", p.at)).collect();
        let more = if at.len() > 8 { format!(" and {} more", at.len() - 8) } else { String::new() };
        (!at.is_empty()).then(|| {
            format!(
                "tune: {} of {} places can't be laid onto the lead's by themselves and go with their neighbours: {}{}",
                at.len(),
                self.places.len(),
                at[..at.len().min(8)].join(" "),
                more
            )
        })
    }

    /// Every place: how late it was sung, and how much earlier it is played.
    pub fn table(&self) -> String {
        let mut s = format!("{:>9}  {:<9} {:>8} {:>6} {:>8}\n", "at", "", "late", "+/-", "moved");
        for p in &self.places {
            s.push_str(&format!(
                "{:>9}  {:<9} {:>5.0} ms {:>6.0} {:>5.0} ms{}\n",
                format!("@{:.2}s", p.at),
                match p.kind {
                    Kind::Vowel => "vowel",
                    Kind::Step => "step",
                    Kind::End => "voice end",
                },
                1000.0 * p.late,
                1000.0 * p.give,
                -1000.0 * p.moved,
                if p.unsure() { "  unsure" } else { "" }
            ));
        }
        s
    }
}

/// A take with its analysis, on the clock of the take that follows.
#[derive(Clone, Copy)]
pub struct Take<'a> {
    pub mono: &'a [f32],
    pub an: &'a Analysis,
    /// Where its first sample lies, in seconds of the follower.
    pub from: f64,
}

/// What a take sounds like, per frame.
struct Sound {
    heard: Vec<[f64; HEARD]>,
    /// The level where vowels are loud and an m or an l is not, 300 to 3000 Hz.
    vowel: Vec<f64>,
    /// dB, down to 60 under the loudest.
    level: Vec<f64>,
    sung: Vec<bool>,
}

fn listen(take: Take, frames: usize) -> Sound {
    let rate = take.an.rate as f64;
    let len = (0.02 * rate) as usize;
    let size = len.next_power_of_two();
    let mel = |k: usize| {
        let (lo, hi) = (218.0, 2840.0);
        700.0 * (((lo + (hi - lo) * k as f64 / BANDS as f64) / 1127.0f64).exp() - 1.0)
    };
    let bin = |hz: f64| ((hz / rate * size as f64).round() as usize).min(size / 2);
    let edges: Vec<usize> = (0..=BANDS).map(|k| bin(mel(k))).collect();
    let (mut re, mut im) = (vec![0.0f32; size], vec![0.0f32; size]);
    let mut rows = Vec::with_capacity(frames);
    for j in 0..frames {
        let first = ((j as f64 * HOP - take.from) * rate) as isize - len as isize / 2;
        re.fill(0.0);
        im.fill(0.0);
        for (i, x) in re.iter_mut().take(len).enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / len as f32).cos();
            *x = w * take.mono.get((first + i as isize) as usize).unwrap_or(&0.0);
        }
        fft(&mut re, &mut im, false);
        let power = |a: usize, b: usize| (a..b).map(|k| (re[k] * re[k] + im[k] * im[k]) as f64).sum::<f64>();
        let bands: [f64; BANDS] = std::array::from_fn(|k| power(edges[k], edges[k + 1]));
        rows.push((bands, power(bin(300.0), bin(3000.0)), power(bin(80.0), size / 2)));
    }
    let loudest = rows.iter().fold(1e-9, |m, r| r.2.max(m));
    let db = |p: f64| 10.0 * (p / loudest + 1e-6).log10();
    let pitch = |j: usize| {
        let at = (j as f64 * HOP - take.from) / take.an.track.hop;
        take.an.curves.pitch.get(at.round() as usize).filter(|_| at > -0.5).map_or(f64::NAN, |p| *p)
    };
    let (by_level, by_voice, by_step) = (knob("LEVEL", 1.5), knob("VOICE", 10.0), knob("PITCH", 3.0));
    let mut heard: Vec<[f64; HEARD]> = Vec::with_capacity(frames);
    for (j, r) in rows.iter().enumerate() {
        let bands = r.0.map(db);
        let mean = bands.iter().sum::<f64>() / BANDS as f64;
        let step = pitch(j + 4) - pitch(j.saturating_sub(4));
        heard.push(std::array::from_fn(|k| match k {
            k if k < BANDS => bands[k] - mean,
            BANDS => by_level * mean,
            k if k == BANDS + 1 => by_voice * !pitch(j).is_nan() as u8 as f64,
            _ if step.is_nan() => 0.0,
            _ => by_step * (step / 100.0).clamp(-3.0, 3.0),
        }));
    }
    let level: Vec<f64> = rows.iter().map(|r| db(r.2)).collect();
    // without what is always there: the throat, the microphone, the level
    let loud: Vec<usize> = (0..frames).filter(|&j| level[j] > -40.0).collect();
    for k in 0..=BANDS {
        let mean = loud.iter().map(|&j| heard[j][k]).sum::<f64>() / loud.len().max(1) as f64;
        heard.iter_mut().for_each(|h| h[k] -= mean);
    }
    Sound {
        heard,
        vowel: rows.iter().map(|r| db(r.1)).collect(),
        level,
        sung: (0..frames).map(|j| !pitch(j).is_nan()).collect(),
    }
}

/// The starts of vowels, the steps between notes and the ends of the voice, take
/// seconds.
///
/// A vowel starts where the level of its band rises fastest: by 6 dB or more
/// over 40 ms, to within 25 dB of the loudest second around, and into a voice.
fn places(sound: &Sound, an: &Analysis) -> Vec<(f64, Kind)> {
    let n = sound.vowel.len();
    let hop = an.track.hop;
    let v = super::notes::moving_average(&sound.vowel, 3);
    let rise = |j: usize| if j < 4 || j + 4 >= n { 0.0 } else { v[j + 4] - v[j - 4] };
    let top = |a: usize, b: usize| v[a.min(n)..b.min(n)].iter().fold(-60.0f64, |m, &x| m.max(x));
    let mut found: Vec<(f64, Kind)> = Vec::new();
    for j in 4..n.saturating_sub(6) {
        let r = rise(j);
        let near = j.saturating_sub(10)..(j + 11).min(n);
        if r < knob("RISE", 6.0) || near.clone().any(|i| rise(i) > r || (rise(i) == r && i < j)) {
            continue;
        }
        if sound.sung[j + 6] && top(j, j + 20) > top(j.saturating_sub(200), j + 200) - 25.0 {
            found.push((j as f64 * HOP, Kind::Vowel));
        }
    }
    let apart = |found: &[(f64, Kind)], t: f64, by: f64| found.iter().all(|f| (f.0 - t).abs() > by);
    for (k, &(_, end)) in an.runs.iter().enumerate() {
        let next = an.runs.get(k + 1).map_or(f64::MAX, |r| r.0 as f64 * hop);
        let end = end as f64 * hop;
        if next - end > 0.12 && apart(&found, end, 0.04) {
            found.push((end, Kind::End));
        }
    }
    for n in an.notes.iter().filter(|n| n.joined) {
        if apart(&found, n.start, 0.08) {
            found.push((n.start, Kind::Step));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// How much longer or shorter each frame can get, as a share of itself.
fn give(sound: &Sound, places: &[(f64, Kind)]) -> Vec<f64> {
    let n = sound.level.len();
    let quiet = |j: usize| sound.level[j] < -45.0;
    let mut out: Vec<f64> = (0..n)
        .map(|j| {
            let (a, b) = (&sound.heard[j.saturating_sub(3)], &sound.heard[(j + 3).min(n - 1)]);
            let change = (0..BANDS).map(|k| (b[k] - a[k]).powi(2)).sum::<f64>() / BANDS as f64;
            match (quiet(j), sound.sung[j]) {
                (true, _) => 0.8,
                (_, true) if change < 25.0 => 0.35,
                (_, false) if change < 9.0 => 0.1,
                _ => 0.0,
            }
        })
        .collect();
    // The start of a vowel, the end of the voice and the consonants beside them
    // are as they were sung.
    for &(at, kind) in places {
        let (before, whole, after, rest) = match kind {
            Kind::Vowel => (0.15, 0.06, 0.04, 0.04),
            Kind::Step => (0.02, 0.02, 0.02, 0.02),
            Kind::End => (0.03, 0.03, 0.02, 0.15),
        };
        for j in ((at - before) / HOP).max(0.0) as usize..(((at + rest) / HOP) as usize + 1).min(n) {
            let t = j as f64 * HOP - at;
            if (-whole..=after).contains(&t) || (!sound.sung[j] && !quiet(j)) {
                out[j] = 0.0;
            }
        }
    }
    out
}

/// What the warping says about one frame of a take.
struct Late {
    /// How much later than the lead, seconds, and the variance of that.
    mean: f64,
    var: f64,
    /// How far this sound is from the lead's on the way, and from the lead's
    /// within two seconds on average.
    near: f64,
    far: f64,
}

/// `a` warped onto the lead `b`, all ways weighed together.
///
/// From frame to frame of `a` the lead goes on by one frame, by none or by two
/// (which costs the frame twice), so every way is as long as the lead.
fn lateness(a: &Sound, b: &Sound) -> Vec<Late> {
    let n = a.heard.len();
    let states = (2 * REACH + 1) as usize;
    let (keen, turn) = (knob("KEEN", 0.1), knob("TURN", 1.0));
    let apart = |i: usize, j: isize| -> f64 {
        let other = &b.heard[j.clamp(0, n as isize - 1) as usize];
        a.heard[i].iter().zip(other).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
    };
    let costs = |i: usize| -> Vec<f64> { (0..states).map(|s| apart(i, i as isize + REACH - s as isize)).collect() };
    let fits = |costs: &[f64]| -> Vec<f64> {
        let least = costs.iter().fold(f64::MAX, |m, c| c.min(m));
        costs.iter().map(|c| (-keen * (c - least)).exp()).collect()
    };
    let level = |v: Vec<f64>| -> Vec<f64> {
        let sum: f64 = v.iter().sum();
        v.into_iter().map(|x| x / sum).collect()
    };
    let at = |v: &[f64], s: isize| if s < 0 { 0.0 } else { *v.get(s as usize).unwrap_or(&0.0) };
    let mut ahead: Vec<Vec<f32>> = Vec::with_capacity(n);
    let mut now = vec![1.0; states];
    for i in 0..n {
        let fit = fits(&costs(i));
        let to = |s: usize| fit[s] * (now[s] + turn * (at(&now, s as isize - 1) + fit[s] * at(&now, s as isize + 1)));
        now = level((0..states).map(to).collect());
        ahead.push(now.iter().map(|&p| p as f32).collect());
    }
    let mut behind = vec![1.0; states];
    let mut out: Vec<Late> = Vec::with_capacity(n);
    for i in (0..n).rev() {
        let cost = costs(i);
        let all = level(ahead[i].iter().zip(&behind).map(|(&p, q)| p as f64 * q).collect());
        let late = |s: usize| (s as isize - REACH) as f64 * HOP;
        let mean: f64 = all.iter().enumerate().map(|(s, p)| p * late(s)).sum();
        let var: f64 = all.iter().enumerate().map(|(s, p)| p * (late(s) - mean).powi(2)).sum();
        let near = all.iter().zip(&cost).map(|(p, c)| p * c).sum();
        let far = (-50..=50).map(|k| apart(i, i as isize + 8 * k)).sum::<f64>() / 101.0;
        out.push(Late { mean, var, near, far });
        let fit = fits(&cost);
        let on: Vec<f64> = fit.iter().zip(&behind).map(|(f, q)| f * q).collect();
        let from = |s: usize| on[s] + turn * (at(&on, s as isize + 1) + at(&fit, s as isize - 1) * at(&on, s as isize - 1));
        behind = level((0..states).map(from).collect());
    }
    out.reverse();
    out
}

/// Where the words of a take lie against the lead's, and the way there, `amount`
/// of it.
pub fn follow(take: Take, lead: Take, amount: f64) -> Follow {
    let frames = (take.mono.len() as f64 / take.an.rate as f64 / HOP) as usize + 1;
    let (mine, other) = (listen(take, frames), listen(lead, frames));
    let places = places(&mine, take.an);
    let gives = give(&mine, &places);
    let mut can = vec![0.0; frames + 1];
    for j in 0..frames {
        can[j + 1] = can[j] + HOP * gives[j];
    }
    let frame = |t: f64| ((t / HOP).round() as usize).min(frames);
    let heard = lateness(&mine, &other);
    let mut found: Vec<Place> = places
        .iter()
        .map(|&(at, kind)| {
            let j = frame(at).min(frames - 1);
            let around = &heard[j.saturating_sub(30)..(j + 31).min(frames)];
            let sum = |of: fn(&Late) -> f64| around.iter().map(of).sum::<f64>();
            let fit = sum(|l| l.near) / sum(|l| l.far).max(1e-9);
            let known = 1.0 / (1.0 + ((fit - knob("MATCH", 0.55)) / 0.04).exp());
            // (a frame is 5 ms, so nothing is surer than that)
            let give = (heard[j].var + HOP * HOP / 4.0).sqrt();
            Place { at, kind, late: heard[j].mean, give, known, moved: 0.0, fit }
        })
        .collect();
    // The surest first; the others as near to where they belong as the sound
    // between them and those allows.
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|&a, &b| found[a].give.total_cmp(&found[b].give));
    let ours: Vec<f64> = found
        .iter()
        .map(|p| {
            // how many of the words within two seconds the lead sings too
            let near = || found.iter().filter(|q| (q.at - p.at).abs() < 2.0);
            let shared = near().map(|q| q.known).sum::<f64>() / near().count() as f64;
            ((shared - knob("SHARED", 0.4)) / 0.2).clamp(0.0, 1.0)
        })
        .collect();
    let room = |a: &Place, b: &Place| (can[frame(a.at)] - can[frame(b.at)]).abs();
    for (n, &i) in order.iter().enumerate() {
        let p = found[i];
        let sure = ours[i] * (1.0 - (p.give / 0.06).powi(2)).max(0.0);
        let want = amount * sure * (p.late.abs() - knob("NEAR", NEAR)).max(0.0) * p.late.signum();
        let (lo, hi) = order[..n].iter().map(|&j| &found[j]).fold((f64::MIN, f64::MAX), |(lo, hi), q| {
            (lo.max(q.moved - room(q, &p)), hi.min(q.moved + room(q, &p)))
        });
        // (by whole samples, so that a consonant is the one that was sung, bit for bit)
        let rate = take.an.rate as f64;
        found[i].moved = (want.max(lo).min(hi) * rate).round() / rate;
    }
    let map = way(&found, &gives, &can);
    Follow { places: found, map }
}

// LAB: dynamic time warping over all frames. How late each frame is, seconds.
pub fn plain(take: Take, lead: Take) -> Vec<f64> {
    let frames = (take.mono.len() as f64 / take.an.rate as f64 / HOP) as usize + 1;
    let (a, b) = (listen(take, frames), listen(lead, frames));
    let flat = |s: &Sound| -> Vec<Vec<f64>> {
        let loud: Vec<usize> = (0..frames).filter(|&j| s.level[j] > -40.0).collect();
        let mean: Vec<f64> = (0..HEARD).map(|k| loud.iter().map(|&j| s.heard[j][k]).sum::<f64>() / loud.len().max(1) as f64).collect();
        (0..frames).map(|j| (0..HEARD).map(|k| s.heard[j][k] - mean[k]).collect()).collect()
    };
    let (a, b) = (flat(&a), flat(&b));
    let width = (2 * REACH + 1) as usize;
    let cost = |i: usize, s: usize| -> f64 {
        match b.get((i as isize - (s as isize - REACH)) as usize) {
            Some(b) => a[i].iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt(),
            None => 60.0,
        }
    };
    // state: how late. The same: both go on; one more: the take goes on alone; one less: the lead does.
    let mut sum = vec![vec![0.0f64; width]; frames];
    let mut from = vec![vec![0i8; width]; frames];
    sum[0] = (0..width).map(|s| cost(0, s)).collect();
    for i in 1..frames {
        for s in 0..width {
            let extra = knob("PLAIN", 1.0);
            let c = cost(i, s);
            let mut best = (sum[i - 1][s] + c, 0i8);
            if s > 0 && sum[i - 1][s - 1] + c * extra < best.0 {
                best = (sum[i - 1][s - 1] + c * extra, -1);
            }
            if s + 1 < width && sum[i - 1][s + 1] + c * (1.0 + extra) < best.0 {
                best = (sum[i - 1][s + 1] + c * (1.0 + extra), 1);
            }
            (sum[i][s], from[i][s]) = best;
        }
    }
    let mut s = (0..width).min_by(|&x, &y| sum[frames - 1][x].total_cmp(&sum[frames - 1][y])).unwrap();
    let mut late = vec![0.0; frames];
    for i in (0..frames).rev() {
        late[i] = (s as isize - REACH) as f64 * HOP;
        s = (s as isize + from[i][s] as isize) as usize;
    }
    late
}

/// The way through the moved places: the difference between two of them goes
/// where the sound gives.
fn way(places: &[Place], gives: &[f64], can: &[f64]) -> TimeMap {
    if places.iter().all(|p| p.moved == 0.0) {
        return TimeMap::identity();
    }
    let mut knots: Vec<(f64, f64)> = Vec::new();
    for pair in places.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let from = (a.at / HOP).round() as usize;
        let to = ((b.at / HOP).round() as usize).min(gives.len());
        knots.push((a.at - a.moved, a.at));
        let room = can[to] - can[from];
        if room <= 0.0 {
            continue;
        }
        let share = (a.moved - b.moved) / room;
        for j in from + 1..to {
            if gives[j] != gives[j - 1] {
                let t = j as f64 * HOP;
                knots.push((t - a.moved + share * (can[j] - can[from]), t));
            }
        }
    }
    knots.extend(places.last().map(|p| (p.at - p.moved, p.at)));
    TimeMap { knots }
}

#[cfg(test)]
mod tests {
    use super::super::cli::write_wav;
    use super::super::{analyze, correct, plan, NoteSettings, Pick, Request, Select};
    use super::*;
    use crate::vox::{onset_lead_ms, parse_lyric, VoxSource};

    const RATE: f64 = 24000.0;

    /// The voice box singing words: (syllable, MIDI note, the vowel's start, its end).
    fn sing(words: &[(&str, u8, f64, f64)], secs: f64) -> Vec<f32> {
        let mut calls: Vec<(f64, usize, usize)> = Vec::new();
        for (k, w) in words.iter().enumerate() {
            let before = onset_lead_ms(&parse_lyric(w.0).unwrap()) as f64 / 1000.0;
            calls.extend([(w.2 - before, 0, k), (w.2, 1, k), (w.3, 2, k)]);
        }
        calls.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut voice = VoxSource::new(RATE as f32);
        let mut calls = calls.into_iter().peekable();
        let mut x = Vec::new();
        for i in 0..(secs * RATE) as usize {
            while let Some((_, what, k)) = calls.next_if(|c| c.0 <= i as f64 / RATE) {
                let (text, note, ..) = words[k];
                match what {
                    0 => {
                        let said = parse_lyric(text).unwrap();
                        voice.speak(&said.phones, said.boundary, note, 0.8);
                    }
                    1 => voice.note_on(note, 0.8),
                    _ => voice.note_off(note),
                }
            }
            x.push(voice.render());
        }
        x
    }

    /// Eight words from 0.5 s on, each as much later as `late` says, `up` semitones higher.
    fn verse(late: [f64; 8], up: u8) -> Vec<f32> {
        let text = ["S-AA", "T-IY", "M-AA", "K-OW", "S-IY", "L-AA", "T-OW", "S-AA"];
        let notes = [57, 59, 60, 59, 57, 55, 57, 60];
        let words: Vec<(&str, u8, f64, f64)> = (0..8)
            .map(|k| {
                let at = 0.5 + 0.6 * k as f64 + late[k];
                (text[k], notes[k] + up, at, at + 0.4)
            })
            .collect();
        sing(&words, 6.0)
    }

    fn laid(x: &[f32], lead: &[f32]) -> Analysis {
        let mut an = analyze(x, RATE as u32);
        an.follow(x, Take { mono: lead, an: &analyze(lead, RATE as u32), from: 0.0 }, 1.0);
        an
    }

    const LATE: [f64; 8] = [0.0, 0.05, 0.09, 0.06, -0.04, -0.09, -0.05, 0.04];

    #[test]
    fn a_harmony_lands_on_the_leads_words() {
        let (lead, harmony) = (verse([0.0; 8], 0), verse(LATE, 4));
        let an = laid(&harmony, &lead);
        for (k, late) in LATE.iter().enumerate() {
            let vowel = 0.5 + 0.6 * k as f64;
            let after = an.follow.map.to_out(vowel + late) - vowel;
            assert!(after.abs() < NEAR + 0.01, "word {k}: {late} s late, {after:.3} s after\n{}", an.follow.table());
        }
    }

    #[test]
    fn a_consonant_is_never_stretched() {
        let (lead, harmony) = (verse([0.0; 8], 0), verse(LATE, 4));
        let an = laid(&harmony, &lead);
        let (plans, _) = plan(&an, &Request::default(), &|_| 0.5);
        let sung = correct(&harmony, &harmony, &an, &plans);
        // the s of the fifth and the eighth word, from 90 ms before the vowel
        for k in [4, 7] {
            let vowel = 0.5 + 0.6 * k as f64 + LATE[k];
            let (a, b) = (vowel - 0.09, vowel - 0.02);
            let at = |t: f64| (sung.map.to_out(t * RATE)).round() as usize + sung.lead;
            let len = ((b - a) * RATE).round() as usize;
            assert!((at(b) - at(a)).abs_diff(len) < 2, "word {k} is stretched");
            let was = &harmony[(a * RATE).round() as usize..][..(0.07 * RATE) as usize];
            let is = &sung.left[at(a)..][..was.len()];
            let sum = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a * b) as f64).sum::<f64>();
            let alike = sum(was, is) / (sum(was, was) * sum(is, is)).sqrt();
            assert!(alike > 0.95, "word {k}: its s is only {alike:.3} like the one that was sung");
        }
    }

    #[test]
    fn a_take_that_is_together_is_not_touched() {
        let lead = verse([0.0; 8], 0);
        let near = [0.0, 0.005, -0.005, 0.005, 0.0, -0.005, 0.005, 0.0];
        for double in [lead.clone(), verse(near, 0)] {
            let (an, alone) = (laid(&double, &lead), analyze(&double, RATE as u32));
            let tuned = |an: &Analysis| {
                let (plans, _) = plan(an, &Request::default(), &|_| 0.5);
                correct(&double, &double, an, &plans).left
            };
            assert!(tuned(&an) == tuned(&alone), "{}", an.follow.table());
        }
    }

    #[test]
    fn a_word_the_lead_does_not_sing_is_unsure() {
        // the lead rests in the second half
        let mut lead = verse([0.0; 8], 0);
        lead[(2.7 * RATE) as usize..].fill(0.0);
        let harmony = verse(LATE, 4);
        let an = laid(&harmony, &lead);
        let places = &an.follow.places;
        assert!(places.iter().filter(|p| p.at > 3.0).all(|p| p.unsure()), "{places:?}");
        assert!(places.iter().filter(|p| p.at < 2.2 && p.kind == Kind::Vowel).all(|p| !p.unsure()), "{places:?}");
        assert!(an.follow.doubts().unwrap().contains("go with their neighbours"));
    }

    #[test]
    fn an_edit_by_hand_comes_on_top() {
        let (lead, harmony) = (verse([0.0; 8], 0), verse(LATE, 4));
        let an = laid(&harmony, &lead);
        let shift = NoteSettings { shift: Some(0.1), ..Default::default() };
        let at = 0.5 + 0.6 * 7.0 + LATE[7] + 0.2;
        let edits = vec![(Select::Some(vec![Pick::Time(at, at)]), shift)];
        let asked = |edits| Request { edits, ..Default::default() };
        let place = |req: &Request, t: f64| {
            let plans = plan(&an, req, &|_| 0.5).0;
            correct(&harmony, &harmony, &an, &plans).map.to_out(t * RATE) / RATE
        };
        let (alone, by_hand) = (asked(Vec::new()), asked(edits));
        assert!((place(&by_hand, at) - place(&alone, at) - 0.05).abs() < 1e-3);
        assert!((place(&by_hand, 1.2) - place(&alone, 1.2)).abs() < 1e-6);
    }

    #[test]
    fn a_song_says_who_follows_whom() {
        let dir = std::env::temp_dir().join(format!("patina-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
        // the lead's file begins a quarter of a second into the verse
        let (lead, harmony) = (verse([0.0; 8], 0)[(0.25 * RATE) as usize..].to_vec(), verse(LATE, 4));
        write_wav(&path("lead.wav"), &lead, &lead, RATE as u32).unwrap();
        write_wav(&path("up.wav"), &harmony, &harmony, RATE as u32).unwrap();
        let read = |up: &str, lead: &str| {
            let text = format!("bpm 120\ntrack up vocal=up.wav at=4 {up}\ntrack lead vocal=lead.wav at=4.5 {lead}\n");
            std::fs::write(path("a.song"), text).unwrap();
            crate::song::load_song(&path("a.song"))
        };
        let song = read("follow=lead", "").unwrap();
        let laid = &song.vocals[0].result.as_ref().unwrap().analysis.follow;
        for (k, late) in LATE.iter().enumerate() {
            let vowel = 0.5 + 0.6 * k as f64;
            let after = laid.map.to_out(vowel + late) - vowel;
            assert!(after.abs() < NEAR + 0.01, "word {k}: {late} s late, {after:.3} s after");
        }
        for (up, lead) in [("follow=led", ""), ("follow=up", ""), ("follow=lead", "follow=up")] {
            let said = read(up, lead).err().unwrap_or_default();
            assert!(said.contains("name a vocal= track that follows nobody"), "{up} {lead}: {said}");
        }
        let said = read("follow=lead grid=0.5", "").err().unwrap_or_default();
        assert!(said.contains("grid= belongs on the lead"), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
