// Drums with the mouth: boom, kah, ts. Or a pen on the table.
//
// A hit begins where many bands get louder at once. Which drum it was is asked of the
// whole take: everybody's boom is another one, but it is the lowest thing they do. So
// the four drums begin where most people's lie and move to where this mouth has them,
// as far as its own hits pull.
//
// If all hits sound alike there is nothing to tell apart: then they are one drum, the
// one that was pointed at.

use crate::spectral::fft;

/// Bass drum, snare, closed and open hat, as MIDI notes.
pub const DRUMS: [i32; 4] = [36, 38, 42, 46];

const HOP_S: f64 = 0.005;
const WINDOW_S: f64 = 0.0232;
/// Where the bands meet, Hz.
const EDGES: [f64; 12] = [60.0, 120.0, 200.0, 350.0, 600.0, 1000.0, 1700.0, 2800.0, 4500.0, 7000.0, 10000.0, 16000.0];
const BANDS: usize = EDGES.len() - 1;
/// The bands up to here are the boom's own.
const LOW: usize = 2;
/// A band has to be so many times over its own quiet to count.
const OVER_QUIET: f64 = 10.0;
/// And nothing under the loudest by more than this does.
const DEEPEST: f64 = 1e-6;
/// How much louder all bands get where a hit begins, dB, and against the strongest hits.
const RISE_DB: f64 = 3.0;
const OF_STRONGEST: f64 = 0.22;
/// A t and its s are one hit.
const APART_S: f64 = 0.08;
/// A hit is known by its first moments.
const HEARD_S: f64 = 0.06;
/// It is over when it has fallen this far.
const FALLEN: f64 = 0.06;
const LONGEST_S: f64 = 0.4;

/// What a hit sounds like: how bright (octaves), how much of it is boom (tens of dB) and
/// how long (octaves of a millisecond).
pub type Sound = [f64; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Seconds in the take.
    pub at: f64,
    /// dB.
    pub level: f64,
    pub sound: Sound,
    pub all: Vec<f64>,
}

/// The power of each band, every HOP_S.
fn bands(x: &[f32], rate: f64) -> Vec<[f64; BANDS]> {
    let n = ((WINDOW_S * rate).log2().round() as u32).clamp(6, 13);
    let n = 1usize << n;
    let bin = |hz: f64| ((hz * n as f64 / rate).round() as usize).min(n / 2);
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    let frames = (x.len() as f64 / rate / HOP_S) as usize;
    let frame = |k: usize| {
        let from = (k as f64 * HOP_S * rate) as isize - (n / 2) as isize;
        for (i, w) in window.iter().enumerate() {
            re[i] = usize::try_from(from + i as isize).ok().and_then(|i| x.get(i)).map_or(0.0, |x| x * w);
        }
        im.fill(0.0);
        fft(&mut re, &mut im, false);
        let power = |i: usize| (re[i] as f64).powi(2) + (im[i] as f64).powi(2);
        std::array::from_fn(|b| (bin(EDGES[b])..bin(EDGES[b + 1])).map(power).sum::<f64>())
    };
    (0..frames).map(frame).collect()
}

/// The hits in a take.
pub fn hits(x: &[f32], rate: u32) -> Vec<Hit> {
    let power = bands(x, rate as f64);
    if power.len() < 4 {
        return Vec::new();
    }
    let loudest = power.iter().map(|p| p.iter().sum::<f64>()).fold(0.0, f64::max);
    if loudest <= 0.0 {
        return Vec::new();
    }
    let quiet: [f64; BANDS] = std::array::from_fn(|b| {
        let mut all: Vec<f64> = power.iter().map(|p| p[b]).collect();
        all.sort_by(f64::total_cmp);
        all[all.len() / 5]
    });
    let floor: [f64; BANDS] = quiet.map(|q| OVER_QUIET * q + DEEPEST * loudest);
    let loud = |k: usize, b: usize| 10.0 * (1.0 + power[k][b] / floor[b]).log10();
    let rise = |k: usize| (0..BANDS).map(|b| (loud(k, b) - loud(k.saturating_sub(2), b)).max(0.0)).sum::<f64>() / BANDS as f64;
    let rises: Vec<f64> = (0..power.len()).map(rise).collect();

    let near = 3;
    let is_top = |k: &usize| {
        let around = &rises[k.saturating_sub(near)..(k + near + 1).min(rises.len())];
        rises[*k] >= RISE_DB && around.iter().all(|r| *r <= rises[*k])
    };
    let tops: Vec<usize> = (0..rises.len()).filter(is_top).collect();
    let mut heights: Vec<f64> = tops.iter().map(|k| rises[*k]).collect();
    heights.sort_by(f64::total_cmp);
    let least = heights.get(heights.len() * 9 / 10).map_or(0.0, |strong| OF_STRONGEST * strong);
    let mut starts: Vec<usize> = Vec::new();
    for k in tops.into_iter().filter(|k| rises[*k] >= least) {
        if starts.last().map_or(true, |last| (k - last) as f64 * HOP_S >= APART_S) {
            starts.push(k);
        }
    }
    let of = |(i, &k): (usize, &usize)| {
        let next = starts.get(i + 1).copied().unwrap_or(power.len());
        hear(&power[k..next], &quiet, k as f64 * HOP_S)
    };
    starts.iter().enumerate().map(of).collect()
}

/// A hit from its first frame up to the next hit.
fn hear(power: &[[f64; BANDS]], quiet: &[f64; BANDS], at: f64) -> Hit {
    let first = &power[..power.len().min((HEARD_S / HOP_S) as usize)];
    let own: [f64; BANDS] = std::array::from_fn(|b| {
        (first.iter().map(|p| p[b]).sum::<f64>() / first.len() as f64 - quiet[b]).max(0.0)
    });
    let all = own.iter().sum::<f64>().max(f64::MIN_POSITIVE);
    let middle = |b: usize| 0.5 * (EDGES[b].log2() + EDGES[b + 1].log2());
    let bright = (0..BANDS).map(|b| own[b] * middle(b)).sum::<f64>() / all;
    let boom = own[..LOW].iter().sum::<f64>() / all;
    let sum = |p: &[f64; BANDS]| p.iter().zip(quiet).map(|(p, q)| (p - q).max(0.0)).sum::<f64>();
    let (top, most) = first.iter().map(sum).enumerate().fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    let longest = (LONGEST_S / HOP_S) as usize;
    let over = power[top..].iter().take(longest).position(|p| sum(p) < FALLEN * most);
    let frames = top + over.unwrap_or(power[top..].len().min(longest));
    let every = {
        let slice = |from: usize, to: usize, b: usize| {
            let part = &power[from.min(power.len() - 1)..to.min(power.len()).max(from.min(power.len() - 1) + 1)];
            (part.iter().map(|p| p[b]).sum::<f64>() / part.len() as f64 - quiet[b]).max(0.0)
        };
        let mut every = Vec::new();
        for (from, to) in [(0, 4), (4, 10), (10, 20)] {
            for b in 0..BANDS {
                every.push(10.0 * (slice(from, to, b) / all + 1e-4).log10());
            }
        }
        every.push((frames.max(1) as f64 * HOP_S * 1e3).log2());
        every
    };
    Hit { at, level: 10.0 * all.log10(), all: every, sound: [bright, (boom + 1e-3).log10(), (frames.max(1) as f64 * HOP_S * 1e3).log2()] }
}

/// Where most people's drums lie, in the order of DRUMS.
const MOST: [Sound; 4] = [[8.4, -0.3, 6.4], [11.0, -1.3, 6.4], [12.7, -2.4, 6.0], [12.7, -2.4, 7.8]];
/// How far one person's hits lie apart from each other.
const SPREAD: Sound = [0.7, 0.45, 0.6];
/// A drum moves to where this mouth has it as if most people's were so many hits.
const HOLDS: f64 = 3.0;
/// Hits closer together than this, in spreads, are all one sound.
const ALIKE: f64 = 0.8;

fn far(a: &Sound, b: &Sound) -> f64 {
    (0..3).map(|i| ((a[i] - b[i]) / SPREAD[i]).powi(2)).sum()
}

/// Which drum each hit was. `row`: the one that was pointed at.
pub fn drums(hits: &[Hit], row: Option<i32>) -> Vec<i32> {
    if let Some(row) = row.filter(|_| alike(hits)) {
        return vec![row; hits.len()];
    }
    let mut own = MOST;
    let share = |own: &[Sound; 4], hit: &Hit| -> [f64; 4] {
        let away = own.map(|drum| far(&drum, &hit.sound));
        let least = away.iter().copied().fold(f64::INFINITY, f64::min);
        let chance = away.map(|a| (-0.5 * (a - least)).exp());
        let sum: f64 = chance.iter().sum();
        chance.map(|c| c / sum)
    };
    for _ in 0..10 {
        let shares: Vec<[f64; 4]> = hits.iter().map(|hit| share(&own, hit)).collect();
        for (k, drum) in own.iter_mut().enumerate() {
            let count: f64 = shares.iter().map(|s| s[k]).sum();
            *drum = std::array::from_fn(|i| {
                let pull: f64 = hits.iter().zip(&shares).map(|(hit, s)| s[k] * hit.sound[i]).sum();
                (HOLDS * MOST[k][i] + pull) / (HOLDS + count)
            });
        }
    }
    let which = |hit: &Hit| {
        let share = share(&own, hit);
        (0..4).max_by(|a, b| share[*a].total_cmp(&share[*b])).map_or(DRUMS[0], |k| DRUMS[k])
    };
    hits.iter().map(which).collect()
}

fn alike(hits: &[Hit]) -> bool {
    let n = hits.len().max(1) as f64;
    let middle: Sound = std::array::from_fn(|i| hits.iter().map(|h| h.sound[i]).sum::<f64>() / n);
    let apart = hits.iter().map(|h| far(&middle, &h.sound)).sum::<f64>() / (3.0 * n);
    apart.sqrt() < ALIKE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    const RATE: u32 = 44100;

    /// Noise through one resonance, or a tone, that dies away.
    fn puff(x: &mut [f32], at: f64, hz: f64, width: f64, lasts: f64, level: f32, rng: &mut Rng) {
        let rate = RATE as f64;
        let r = (-std::f64::consts::PI * width / rate).exp();
        let (b, c) = (2.0 * r * (std::f64::consts::TAU * hz / rate).cos(), -r * r);
        let (mut y1, mut y2) = (0.0, 0.0);
        let from = (at * rate) as usize;
        for (i, out) in x[from..].iter_mut().take((4.0 * lasts * rate) as usize).enumerate() {
            let t = i as f64 / rate;
            let y = (1.0 - r) * rng.bipolar() as f64 + b * y1 + c * y2;
            (y2, y1) = (y1, y);
            *out += level * (y * (-t / lasts).exp() * (t / 0.002).min(1.0)) as f32;
        }
    }

    /// boom ts kah ts, boom ts kah tsss: at these times.
    fn mouth() -> (Vec<f32>, Vec<(f64, i32)>) {
        let mut rng = Rng::new(7);
        let mut x: Vec<f32> = (0..3 * RATE).map(|_| 1e-4 * rng.bipolar()).collect();
        let plan: Vec<(f64, i32)> =
            [36, 42, 38, 42, 36, 42, 38, 46].iter().enumerate().map(|(k, drum)| (0.3 + 0.25 * k as f64, *drum)).collect();
        for &(at, drum) in &plan {
            match drum {
                36 => puff(&mut x, at, 90.0, 60.0, 0.05, 6.0, &mut rng),
                38 => puff(&mut x, at, 2000.0, 1500.0, 0.03, 1.0, &mut rng),
                42 => puff(&mut x, at, 8000.0, 3000.0, 0.015, 0.8, &mut rng),
                _ => puff(&mut x, at, 8000.0, 3000.0, 0.15, 0.8, &mut rng),
            }
        }
        (x, plan)
    }

    #[test]
    fn boom_ts_kah_ts() {
        let (x, plan) = mouth();
        let heard = hits(&x, RATE);
        assert_eq!(heard.len(), plan.len(), "{heard:?}");
        assert!(heard.iter().zip(&plan).all(|(h, p)| (h.at - p.0).abs() < 0.015), "{heard:?}");
        assert_eq!(drums(&heard, Some(38)), plan.iter().map(|p| p.1).collect::<Vec<_>>(), "{heard:?}");
    }

    #[test]
    fn a_pen_on_the_table_is_the_drum_that_was_pointed_at() {
        let mut rng = Rng::new(3);
        let mut x: Vec<f32> = (0..2 * RATE).map(|_| 1e-4 * rng.bipolar()).collect();
        (0..6).for_each(|k| puff(&mut x, 0.2 + 0.25 * k as f64, 900.0, 500.0, 0.02, 1.0 - 0.1 * k as f32, &mut rng));
        let heard = hits(&x, RATE);
        assert_eq!(drums(&heard, Some(56)), [56; 6], "{heard:?}");
    }

    #[test]
    fn silence_has_no_hits() {
        assert!(hits(&[], RATE).is_empty());
        assert!(hits(&vec![0.0; RATE as usize], RATE).is_empty());
    }
}
