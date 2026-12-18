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

/// The moments of a hit that are looked at one by one, in HOP_S.
const MOMENTS: [(usize, usize); 3] = [(0, 4), (4, 10), (10, 20)];
const PICTURE: usize = MOMENTS.len() * BANDS + 1;
/// What isn't there is this much under all of the hit, as a part of its power.
const NOTHING: f64 = 1e-4;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Seconds in the take.
    pub at: f64,
    /// dB.
    pub level: f64,
    /// Each band in each moment, dB against all of the hit, and how long it is, octaves
    /// of a millisecond.
    pub picture: [f64; PICTURE],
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
    let own = |from: usize, to: usize, b: usize| {
        let from = from.min(power.len() - 1);
        let part = &power[from..to.clamp(from + 1, power.len())];
        (part.iter().map(|p| p[b]).sum::<f64>() / part.len() as f64 - quiet[b]).max(0.0)
    };
    let first = (HEARD_S / HOP_S) as usize;
    let all = (0..BANDS).map(|b| own(0, first, b)).sum::<f64>().max(f64::MIN_POSITIVE);
    let sum = |p: &[f64; BANDS]| p.iter().zip(quiet).map(|(p, q)| (p - q).max(0.0)).sum::<f64>();
    let (top, most) = power.iter().take(first).map(sum).enumerate().fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    let longest = (LONGEST_S / HOP_S) as usize;
    let over = power[top..].iter().take(longest).position(|p| sum(p) < FALLEN * most);
    let frames = top + over.unwrap_or(power[top..].len().min(longest));
    let picture = std::array::from_fn(|i| match MOMENTS.get(i / BANDS) {
        Some(&(from, to)) => 10.0 * (own(from, to, i % BANDS) / all + NOTHING).log10(),
        None => (frames.max(1) as f64 * HOP_S * 1e3).log2(),
    });
    Hit { at, level: 10.0 * all.log10(), picture }
}

/// A picture seen from the three sides from which drums differ most and people least.
type Sound = [f64; 3];

// These come from examples/fit_drums.py: 28 people who can't beatbox, 9485 hits (the
// Amateur Vocal Percussion Dataset, Delgado et al., CC BY 4.0). Of people it hasn't heard
// it gets 75 % of the hits right, and 82 % if both hats are one.
#[rustfmt::skip]
const SEEN: [Sound; PICTURE] = [
    [0.0112, -0.0409, -0.0007],
    [0.0022, 0.0015, 0.0104],
    [0.0021, -0.0349, 0.0310],
    [0.0172, 0.0140, -0.0380],
    [-0.0013, 0.0229, -0.0383],
    [0.0114, -0.0241, 0.0093],
    [0.0146, 0.0118, -0.0362],
    [-0.0071, -0.0312, 0.1024],
    [-0.0009, 0.0173, -0.0179],
    [-0.0015, 0.0072, 0.0003],
    [-0.0089, 0.0370, -0.0461],
    [0.0133, 0.0006, 0.0071],
    [0.0080, -0.0193, 0.0204],
    [0.0067, 0.0369, -0.0323],
    [-0.0084, 0.0036, -0.0042],
    [0.0024, 0.0068, 0.0304],
    [0.0084, -0.0350, 0.0128],
    [-0.0285, 0.0030, -0.0196],
    [0.0073, 0.0242, 0.0281],
    [0.0009, -0.0119, -0.0264],
    [-0.0088, 0.0331, -0.0253],
    [0.0205, -0.0033, 0.0056],
    [0.0054, -0.0000, -0.0186],
    [0.0012, -0.0092, 0.0137],
    [0.0056, -0.0069, -0.0012],
    [-0.0152, -0.0412, -0.0522],
    [0.0124, 0.0571, 0.0571],
    [0.0641, 0.0325, 0.0049],
    [-0.0117, 0.0547, 0.0463],
    [-0.0390, -0.0201, -0.0361],
    [0.0060, 0.0310, 0.0194],
    [-0.0353, -0.0346, 0.0084],
    [0.0065, -0.0226, 0.0189],
    [-0.0563, -0.1790, 0.1093],
];
/// Where most people's drums lie, in the order of DRUMS.
const MOST: [Sound; 4] = [
    [-0.8880, -2.7343, -0.5196],
    [-2.3609, -0.3796, -0.1339],
    [-3.5753, -1.2524, -1.3750],
    [-4.2025, -1.4369, -0.0482],
];
/// How far one person's hits on one drum lie apart (variances). How far that drum lies
/// from other people's is the rest up to 1.
const OWN: Sound = [0.2873, 0.4838, 0.5510];
/// How common each drum is.
const COMMON: [f64; 4] = [0.372, 0.251, 0.208, 0.169];
/// Hits closer together than this, in what is usual for one drum, are all one sound: true
/// of 73 % of the takes with one drum and of 2 % of those with several (fit_drums.py).
const ALIKE: f64 = 1.3;
/// How often the drums move to where the hits are.
const MOVES: usize = 15;

fn sound(hit: &Hit) -> Sound {
    std::array::from_fn(|i| hit.picture.iter().zip(&SEEN).map(|(x, seen)| x * seen[i]).sum())
}

/// Where a drum of this mouth lies, and how sure that is (variances).
#[derive(Clone, Copy)]
struct Drum {
    at: Sound,
    unsure: Sound,
}

/// Which drum each hit was. `row`: the one that was pointed at.
pub fn drums(hits: &[Hit], row: Option<i32>) -> Vec<i32> {
    let sounds: Vec<Sound> = hits.iter().map(sound).collect();
    if let Some(row) = row.filter(|_| alike(&sounds)) {
        return vec![row; hits.len()];
    }
    let mut own = MOST.map(|at| Drum { at, unsure: OWN.map(|own| 1.0 - own) });
    for _ in 0..MOVES {
        let shares: Vec<[f64; 4]> = sounds.iter().map(|sound| share(&own, sound)).collect();
        for (k, drum) in own.iter_mut().enumerate() {
            let count: f64 = shares.iter().map(|share| share[k]).sum();
            for i in 0..3 {
                let pull: f64 = sounds.iter().zip(&shares).map(|(sound, share)| share[k] * sound[i]).sum();
                let others = 1.0 / (1.0 - OWN[i]);
                drum.unsure[i] = 1.0 / (others + count / OWN[i]);
                drum.at[i] = drum.unsure[i] * (others * MOST[k][i] + pull / OWN[i]);
            }
        }
    }
    let which = |sound: &Sound| {
        let share = share(&own, sound);
        (0..4).max_by(|a, b| share[*a].total_cmp(&share[*b])).map_or(DRUMS[0], |k| DRUMS[k])
    };
    sounds.iter().map(which).collect()
}

/// How likely this sound is each of the drums.
fn share(own: &[Drum; 4], sound: &Sound) -> [f64; 4] {
    let likely: [f64; 4] = std::array::from_fn(|k| {
        let one = |i: usize| {
            let wide = OWN[i] + own[k].unsure[i];
            -0.5 * ((sound[i] - own[k].at[i]).powi(2) / wide + wide.ln())
        };
        COMMON[k].ln() + (0..3).map(one).sum::<f64>()
    });
    let most = likely.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let chance = likely.map(|l| (l - most).exp());
    let sum: f64 = chance.iter().sum();
    chance.map(|c| c / sum)
}

fn alike(sounds: &[Sound]) -> bool {
    let n = sounds.len().max(1) as f64;
    let middle: Sound = std::array::from_fn(|i| sounds.iter().map(|s| s[i]).sum::<f64>() / n);
    let far = |s: &Sound| (0..3).map(|i| (s[i] - middle[i]).powi(2) / OWN[i]).sum::<f64>();
    (sounds.iter().map(far).sum::<f64>() / (3.0 * n)).sqrt() < ALIKE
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
