// Whether the start of a note is heard among everything else.
//
// The spectra of listen.rs are 85 ms long, too slow for an attack. These are
// 21 ms, one every 5, and only taken around the moments where the song starts
// a note. An attack is what a track's loudness gains there, over what the
// track itself was still sounding; it is lost when the other tracks leave less
// of that gain than HEARD_LEAST, by the same partial loudness that says
// whether a track is hidden. A note that swells in or is slurred gains too
// little at its start to have an attack, and is not counted.

use super::{ear_filter, erb_number, partial_loudness, quiet_db, HEARD_LEAST, LISTENING_DB, RATE};
use std::sync::Arc;

const N: usize = 1024;
const HOP: usize = 256;
/// Bands two ERB wide.
const BANDS: usize = 19;
type Spectrum = [f32; BANDS];

/// Before the note: its window ends 11 ms ahead of it. (A player may be a
/// few milliseconds early.)
const BEFORE: usize = 4;
/// How long the attack is looked for, 64 ms: a strum takes its time.
const AFTER: usize = 12;
/// It has an attack when this share of the track's loudness is new.
const NEW: f32 = 0.3;

/// The spectra worth taking: which of them, and where each one is kept.
pub(super) struct Moments(Vec<Option<u32>>);

impl Moments {
    /// Around these times (seconds), in `samples` samples.
    pub fn new(times: impl Iterator<Item = f64>, samples: usize) -> Arc<Self> {
        let mut wanted = vec![false; samples / HOP + 1];
        for t in times {
            let f = frame(t);
            let end = (f + AFTER + 1).min(wanted.len());
            wanted[f.saturating_sub(BEFORE).min(end)..end].fill(true);
        }
        let mut kept = 0;
        let place = |w: bool| {
            w.then(|| {
                kept += 1;
                kept - 1
            })
        };
        Arc::new(Self(wanted.into_iter().map(place).collect()))
    }
}

fn frame(t: f64) -> usize {
    (t * RATE as f64 / HOP as f64).round().max(0.0) as usize
}

pub(super) struct Bank {
    window: Vec<f32>,
    band: Vec<usize>,
    spread: [[f32; BANDS]; BANDS],
    quiet: Spectrum,
    pub centre: Spectrum,
}

impl Bank {
    pub fn new() -> Self {
        let centre: Spectrum = std::array::from_fn(|b| super::erb_hz(2.0 * b as f32 + 2.0));
        let band = |k: usize| erb_number(k as f32 * RATE / N as f32);
        Self {
            window: super::hann(N),
            // (nothing above the last band: it is out of most ears' reach)
            band: (0..N / 2).map(|k| ((band(k) - 1.0).max(0.0) / 2.0) as usize).collect(),
            spread: ear_filter(&centre),
            quiet: centre.map(quiet_db),
            centre,
        }
    }
}

/// One stereo signal around those moments.
pub(super) struct Near {
    moments: Arc<Moments>,
    left: Vec<f32>,
    right: Vec<f32>,
    at: usize,
    seen: usize,
    pub power: Vec<Spectrum>,
}

impl Near {
    pub fn new(moments: Arc<Moments>) -> Self {
        // (half a window of silence first: spectrum f stands for sample f HOP)
        Self { moments, left: vec![0.0; N], right: vec![0.0; N], at: N / 2, seen: 0, power: Vec::new() }
    }

    #[inline]
    pub fn push(&mut self, (l, r): (f32, f32), bank: &Bank) {
        self.left[self.at] = l;
        self.right[self.at] = r;
        self.at += 1;
        if self.at == N {
            if self.moments.0.get(self.seen).is_some_and(|m| m.is_some()) {
                self.power.push(self.look(bank));
            }
            self.seen += 1;
            self.left.copy_within(HOP.., 0);
            self.right.copy_within(HOP.., 0);
            self.at = N - HOP;
        }
    }

    fn look(&self, bank: &Bank) -> Spectrum {
        let mut power = [0.0; BANDS];
        if self.left.iter().chain(&self.right).all(|x| *x == 0.0) {
            return power;
        }
        let (mut re, mut im) = ([0.0f32; N], [0.0f32; N]);
        for i in 0..N {
            (re[i], im[i]) = (self.left[i] * bank.window[i], self.right[i] * bank.window[i]);
        }
        crate::spectral::fft(&mut re, &mut im, false);
        for k in 1..N / 2 {
            if let Some(p) = power.get_mut(bank.band[k]) {
                let sides = re[k].powi(2) + im[k].powi(2) + re[N - k].powi(2) + im[N - k].powi(2);
                *p += 0.5 * sides;
            }
        }
        // to the mean square (a Hann window's squares average 3/8)
        power.map(|p| p * 2.0 / (N as f32 * N as f32 * 0.375))
    }

    /// The excitation at spectrum `f`, over the threshold of hearing.
    fn excite(&self, f: usize, bank: &Bank, gain: &Spectrum) -> Option<Spectrum> {
        let power = self.power.get((*self.moments.0.get(f)?)? as usize)?;
        Some(std::array::from_fn(|i| {
            gain[i] * bank.spread[i].iter().zip(power).map(|(w, p)| w * p).sum::<f32>()
        }))
    }
}

/// What brings the mix, `level` dB loud, to LISTENING_DB, in every band
/// against the threshold of hearing.
pub(super) fn gain(bank: &Bank, level: f32) -> Spectrum {
    bank.quiet.map(|q| 10f32.powf((LISTENING_DB - level - q) / 10.0))
}

/// No track changed.
pub(super) const NOTHING: (&[usize], &Spectrum) = (&[], &[1.0; BANDS]);

/// How one attack fares.
#[derive(Clone, Copy, Debug)]
pub(super) struct Attack {
    pub heard: bool,
    /// Who covers it most, and in which band.
    pub by: usize,
    pub band: usize,
}

/// The attack of track `t` at `time`, if the tracks `who` had `by` times their
/// power in each band; None when nothing starts there.
pub(super) fn judge(
    tracks: &[&Near],
    t: usize,
    time: f64,
    (who, by): (&[usize], &Spectrum),
    bank: &Bank,
    gain: &Spectrum,
) -> Option<Attack> {
    let at = frame(time);
    let excite = |j: usize, f: usize| {
        let mut e = tracks[j].excite(f, bank, gain)?;
        if who.contains(&j) {
            e.iter_mut().zip(by).for_each(|(e, by)| *e *= by);
        }
        Some(e)
    };
    // (on the first sample nothing came before, and spectrum 0 is the note's own)
    let before = if at < 2 { [0.0; BANDS] } else { excite(t, at.saturating_sub(BEFORE))? };
    let (mut alone, mut left, mut new) = (0.0f32, 0.0f32, false);
    let mut lost = vec![[0.0f32; BANDS]; tracks.len()];
    for f in at.saturating_sub(1)..=at + AFTER {
        let Some(now) = excite(t, f) else { break };
        let other = |j: usize| if j == t { None } else { excite(j, f) };
        let others: Vec<Spectrum> = (0..tracks.len()).map(|j| other(j).unwrap_or([0.0; BANDS])).collect();
        let (mut whole, mut a, mut l) = (0.0, 0.0, 0.0);
        for b in 0..BANDS {
            let rise = (now[b] - before[b]).max(0.0);
            let own = now[b].min(before[b]);
            let rest: f32 = others.iter().map(|o| o[b]).sum();
            let (free, kept) = (partial_loudness(rise, own), partial_loudness(rise, own + rest));
            whole += partial_loudness(now[b], 0.0);
            a += free;
            l += kept;
            for (o, lost) in others.iter().zip(&mut lost) {
                lost[b] += (free - kept) * o[b] / rest.max(1e-20);
            }
        }
        new |= a > NEW * whole && a > 0.0;
        (alone, left) = (alone.max(a), left.max(l));
    }
    if !new {
        return None;
    }
    let sum = |j: usize| lost[j].iter().sum::<f32>();
    let by = (0..tracks.len()).max_by(|&a, &b| sum(a).total_cmp(&sum(b))).unwrap_or(t);
    let band = (0..BANDS).max_by(|&a, &b| lost[by][a].total_cmp(&lost[by][b])).unwrap_or(0);
    Some(Attack { heard: left >= HEARD_LEAST * alone, by, band })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Sound<'a> = &'a dyn Fn(f32) -> f32;

    fn near(sounds: &[Sound], times: &[f64]) -> Vec<Near> {
        let bank = Bank::new();
        let samples = RATE as usize * 2;
        let moments = Moments::new(times.iter().copied(), samples);
        sounds
            .iter()
            .map(|s| {
                let mut near = Near::new(moments.clone());
                (0..samples).for_each(|i| near.push([s(i as f32 / RATE); 2].into(), &bank));
                near
            })
            .collect()
    }

    /// (it opens over 8 ms: a sudden start is a click, heard over any organ)
    fn pluck(hz: f32, at: f32, t: f32) -> f32 {
        let t = t - at;
        let open = 0.5 - 0.5 * (std::f32::consts::PI * (t / 0.008).clamp(0.0, 1.0)).cos();
        0.1 * open * (std::f32::consts::TAU * hz * t).sin() * (-t * 8.0).exp()
    }

    fn hears(sounds: &[Sound], time: f64) -> Option<Attack> {
        let tracks = near(sounds, &[time]);
        let bank = Bank::new();
        judge(&tracks.iter().collect::<Vec<_>>(), 0, time, NOTHING, &bank, &gain(&bank, -20.0))
    }

    #[test]
    fn a_pluck_drowns_in_an_organ_on_its_pitch_only() {
        let note = |t: f32| pluck(660.0, 1.0, t);
        let organ = |hz: f32, level: f32| move |t: f32| level * (std::f32::consts::TAU * hz * t).sin();
        assert!(hears(&[&note], 1.0).unwrap().heard);
        let covered = hears(&[&note, &organ(3000.0, 0.02), &organ(640.0, 0.4)], 1.0).unwrap();
        assert!(!covered.heard && covered.by == 2, "{covered:?}");
        assert!((400.0..900.0).contains(&Bank::new().centre[covered.band]), "{covered:?}");
        assert!(hears(&[&note, &organ(3000.0, 0.4)], 1.0).unwrap().heard);
        assert!(hears(&[&note, &organ(640.0, 0.02)], 1.0).unwrap().heard);
    }

    /// Nothing starts in the middle of a held tone, nor in a slow swell.
    #[test]
    fn a_swell_is_no_attack() {
        let tone = |t: f32| 0.1 * (std::f32::consts::TAU * 440.0 * t).sin();
        assert!(hears(&[&tone], 1.0).is_none());
        assert!(hears(&[&|t: f32| tone(t) * t * t], 1.0).is_none());
        // struck again while it still rings
        assert!(hears(&[&|t: f32| pluck(440.0, 0.5, t) + pluck(440.0, 1.0, t)], 1.0).is_some());
        assert!(hears(&[&|_| 0.0], 1.0).is_none());
        // on the very first sample, at once
        assert!(hears(&[&|t: f32| tone(t + 0.0005) * (-t * 8.0).exp()], 0.0).is_some());
    }
}
