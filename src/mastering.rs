// `--lufs -14`: bring a finished bounce to a loudness. The mix is turned
// up (or down) into the engine's own look-ahead limiter until it reads the
// loudness asked for, with its true peak at -1 dBTP. -14 is the level Spotify
// plays at.
//
// Loudness is BS.1770's integrated, gated measure (render.rs). The limiter
// holds the true peak by itself (limiter.rs).

use crate::limiter::{MasterPeak, PeakReader, LATE};
use crate::render::Meter;

const RATE: f32 = 48000.0;
/// The true peak a master stays under, dBTP.
const CEILING_DB: f32 = -1.0;
/// Close enough, dB.
const LUFS_ERROR: f32 = 0.05;
/// The most the limiter may take off a peak, dB. A few ticks over tape hiss
/// can be brought to -14 LUFS too, by turning the hiss up 61 dB.
pub(crate) const MOST_LIMITED: f32 = 12.0;
/// Passes over the mix before it settles for the best of them.
const MOST_PASSES: usize = 12;

/// What was done to a mix, in dB.
#[derive(Debug)]
pub(crate) struct Mastered {
    /// How far it was turned up.
    pub gain: f32,
    /// The most the limiter took off a peak.
    pub limited: f32,
    pub lufs: f32,
    pub true_peak: f32,
}

/// Bring `mix` (48 kHz) to `target` LUFS, or as near as MOST_LIMITED lets
/// it, in place.
pub(crate) fn master(mix: &mut [(f32, f32)], target: f32) -> Result<Mastered, String> {
    let mut raw = Meter::default();
    mix.iter().for_each(|&frame| raw.push(frame));
    let loudness = raw.levels(1.0).2;
    if loudness <= -70.0 {
        return Err("the mix is silent, or under half a second long: it has no loudness to set".into());
    }
    let peak = true_peak(mix);
    let most = MOST_LIMITED + CEILING_DB - peak;
    let mut gain = (target - loudness).min(most);
    let mut last: Option<(f32, f32)> = None;
    // (how far off, gain)
    let mut best = (f32::MAX, gain);
    for _ in 0..MOST_PASSES {
        let lufs = limit(mix, gain, false);
        let short = target - lufs;
        if short.abs() < best.0 {
            best = (short.abs(), gain);
        }
        if short.abs() <= LUFS_ERROR || (short > 0.0 && gain >= most) {
            break;
        }
        // A limited mix gains less than it is turned up: by how much, the
        // last two passes tell
        let slope = match last {
            Some((g, l)) if (gain - g).abs() > 1e-3 => ((lufs - l) / (gain - g)).clamp(0.2, 1.0),
            _ => 1.0,
        };
        last = Some((gain, lufs));
        gain = (gain + short / slope).min(most);
    }
    let gain = best.1;
    let lufs = limit(mix, gain, true);
    let limited = (peak + gain - CEILING_DB).max(0.0);
    Ok(Mastered { gain, limited, lufs, true_peak: true_peak(mix) })
}

/// The highest true peak of all that was pushed. Each sample counts once
/// LATE more have come.
pub(crate) struct TruePeak {
    reader: PeakReader,
    pub(crate) peak: f32,
}

impl TruePeak {
    pub(crate) fn new() -> Self {
        Self { reader: PeakReader::new(), peak: 0.0 }
    }

    pub(crate) fn push(&mut self, (l, r): (f32, f32)) {
        self.peak = self.peak.max(self.reader.read(l, r));
    }
}

/// The highest true peak of `mix`, dBTP.
fn true_peak(mix: &[(f32, f32)]) -> f32 {
    let mut all = TruePeak::new();
    mix.iter().chain(&[(0.0, 0.0); LATE]).for_each(|&frame| all.push(frame));
    20.0 * all.peak.max(1e-9).log10()
}

/// Play `mix` through the limiter at `gain` dB, and read the loudness of
/// what comes out, LUFS. `keep` writes it back over the mix.
fn limit(mix: &mut [(f32, f32)], gain: f32, keep: bool) -> f32 {
    let mut limiter = MasterPeak::new(RATE);
    limiter.set_ceiling(CEILING_DB);
    limiter.arm();
    let late = limiter.latency();
    let gain = 10f32.powf(gain / 20.0);
    let mut meter = Meter::default();
    for i in 0..mix.len() + late {
        let (l, r) = mix.get(i).copied().unwrap_or_default();
        let out = limiter.process(l * gain, r * gain);
        if let Some(at) = i.checked_sub(late) {
            meter.push(out);
            if keep {
                mix[at] = out;
            }
        }
    }
    meter.levels(1.0).2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, level: f32, seconds: f32) -> Vec<(f32, f32)> {
        (0..(RATE * seconds) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * level)
            .map(|x| (x, x))
            .collect()
    }

    /// A mix with room to spare is only turned up, each sample in its place.
    #[test]
    fn a_mix_with_headroom_is_only_turned_up() {
        let before = sine(997.0, 0.03, 3.0);
        let mut after = before.clone();
        let done = master(&mut after, -20.0).unwrap();
        assert!((done.lufs + 20.0).abs() < 0.1 && done.limited == 0.0, "{done:?}");
        let gain = 10f32.powf(done.gain / 20.0);
        for (a, b) in after.iter().zip(&before) {
            assert!((a.0 - b.0 * gain).abs() < 1e-5);
        }
    }

    /// Hard, short hits over a quiet tone have to be limited to get loud:
    /// the loudness lands and the true peak holds.
    #[test]
    fn a_peaky_mix_lands_on_its_loudness_under_the_ceiling() {
        let mut mix = sine(220.0, 0.05, 6.0);
        for (i, frame) in mix.iter_mut().enumerate() {
            let t = (i % 24000) as f32;
            let hit = 0.8 * (-t / 400.0).exp() * (t * 0.7).sin();
            *frame = (frame.0 + hit, frame.1 + hit * 0.6);
        }
        for target in [-16.0, -14.0] {
            let mut mix = mix.clone();
            let done = master(&mut mix, target).unwrap();
            assert!((done.lufs - target).abs() < 0.1, "{target}: {done:?}");
            assert!(done.true_peak < CEILING_DB + 0.05 && done.limited > 1.0, "{target}: {done:?}");
        }
    }

    /// Ticks over faint hiss can only get loud by bringing up the hiss: the
    /// limiter's share is capped, and what is written is the best that allows.
    #[test]
    fn a_target_out_of_reach_stops_at_the_cap() {
        let mut rng = crate::rng::Rng::new(1);
        let ticks: Vec<_> = (0..4 * RATE as usize)
            .map(|i| (rng.unipolar() - 0.5) * ((-((i % 12000) as f32) / 120.0).exp() + 2e-4))
            .map(|x| (x, x))
            .collect();
        let mut near = f32::MIN;
        for target in [-14.0, -5.0] {
            let mut mix = ticks.clone();
            let done = master(&mut mix, target).unwrap();
            assert!(done.lufs < target - 1.0 && done.lufs >= near - 0.01, "{target}: {done:?}");
            assert!((done.limited - MOST_LIMITED).abs() < 0.01 && done.gain < 20.0, "{target}: {done:?}");
            assert!(done.true_peak < CEILING_DB + 0.05, "{target}: {done:?}");
            near = done.lufs;
        }
    }

    #[test]
    fn silence_has_no_loudness() {
        assert!(master(&mut vec![(0.0, 0.0); 48000], -14.0).is_err());
    }
}
