// src/limiter.rs
//
// The master bus's peak control, the last thing before the arrangement
// trim: a soft-knee clipper (`clip`) and a look-ahead brickwall limiter
// (`limit`). Both OUT by default, and out means bit-identical.
//
//   clip    dB of drive into a clipper whose rail is the ceiling. Linear
//           below 70% of the rail, a tanh knee into it above, antialiased
//           by first-order ADAA. It shaves the fastest transients (a
//           kick's first millisecond) that a limiter would otherwise
//           duck the whole mix for.
//   limit   the threshold, dBFS: the mix is raised by -threshold and held
//           under the ceiling (`limit_ceiling`, default -1 dBFS) with
//           1.5 ms of look-ahead, so a peak's gain reduction is already
//           in place when it arrives — no overshoot, no clipped edge —
//           and released over `limit_release` seconds.
//
// The gain computer is the standard min-hold + box-average construction:
// the per-sample gain each input needs to sit under the ceiling is
// min-held over the look-ahead window, release-limited, then averaged over
// the same window. Every gain inside that average is at most the need of
// the sample leaving the delay line, so the output can never pass the
// ceiling, and the average makes the attack a ramp rather than a step.
//
// What a sample needs is read off the waveform, not off the sample: a
// converter draws the curve through the samples, and between two of them it
// can stand higher than both (`PeakReader`). So the limiter's ceiling is the
// bounce's true peak. With only the clipper in, the samples are held and not
// the curve; so they are in a song that asks for it (`hold_samples`).
// Engaged, this stage replaces the engine's tanh soft limit: the DC blocker
// runs before it and only a safety clamp at 0 dBFS after it (voice_manager).

use std::f64::consts::LN_2;

const LOOKAHEAD_S: f32 = 0.0015;
/// Where the clipper's knee starts, as a fraction of its rail.
const KNEE: f64 = 0.7;

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn ln_cosh(x: f64) -> f64 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - LN_2
}

/// The soft-knee clip curve, rail at 1.
fn knee_f(u: f64) -> f64 {
    let a = u.abs();
    if a <= KNEE {
        u
    } else {
        u.signum() * (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh())
    }
}

fn knee_big_f(u: f64) -> f64 {
    let a = u.abs();
    if a <= KNEE {
        0.5 * u * u
    } else {
        let w = 1.0 - KNEE;
        0.5 * KNEE * KNEE + KNEE * (a - KNEE) + w * w * ln_cosh((a - KNEE) / w)
    }
}

/// The smallest of the last `len` values, without going through them all.
///
/// Values come in blocks of `len`. The window is the block being filled and
/// the end of the block before it: for the first a running minimum will do,
/// and for the second a full block is turned, once, into the minimum from
/// each of its places to its end.
struct SlidingMin {
    /// Up to `at` the block being filled, from there on those minima.
    values: Vec<f32>,
    at: usize,
    /// The minimum of the block being filled.
    filled: f32,
}

impl SlidingMin {
    /// A window that has seen nothing but `value`.
    fn new(len: usize, value: f32) -> Self {
        Self { values: vec![value; len], at: 0, filled: value }
    }

    fn push(&mut self, value: f32) -> f32 {
        self.values[self.at] = value;
        self.filled = if self.at == 0 { value } else { self.filled.min(value) };
        self.at += 1;
        if let Some(&before) = self.values.get(self.at) {
            return self.filled.min(before);
        }
        self.at = 0;
        for i in (1..self.values.len()).rev() {
            self.values[i - 1] = self.values[i - 1].min(self.values[i]);
        }
        self.filled
    }
}

/// Samples each point between two samples is worked out from.
const TAPS: usize = 24;
/// How many of them come after that point: the true peak is known this late.
pub(crate) const LATE: usize = TAPS / 2;

/// The highest point of the waveform the samples stand for, read at four
/// times their rate, as BS.1770 Annex 2 asks: a windowed sinc (Kaiser, beta
/// 6) a quarter, a half and three quarters of the way from each sample to
/// the next. A steady tone can still top out between those points, 0.11 dB
/// higher at 10 kHz and 0.25 dB at 15 kHz.
pub(crate) struct PeakReader {
    between: [[f32; TAPS]; 3],
    /// The last TAPS samples of each side, twice over, so that they can
    /// always be read in one piece.
    past: [[f32; 2 * TAPS]; 2],
    at: usize,
}

impl PeakReader {
    pub(crate) fn new() -> Self {
        let mut between = [[0.0; TAPS]; 3];
        for (q, taps) in between.iter_mut().enumerate() {
            let centre = (LATE - 1) as f32 + (q + 1) as f32 / 4.0;
            for (k, tap) in taps.iter_mut().enumerate() {
                let x = k as f32 - centre;
                let u = x / LATE as f32;
                let window = crate::sampler::bessel_i0(6.0 * (1.0 - u * u).max(0.0).sqrt());
                *tap = (std::f32::consts::PI * x).sin() / x * window;
            }
            let sum: f32 = taps.iter().sum();
            taps.iter_mut().for_each(|t| *t /= sum);
        }
        PeakReader { between, past: [[0.0; 2 * TAPS]; 2], at: 0 }
    }

    /// Take in a sample. Returns the peak LATE samples ago: the higher
    /// side's, from that sample up to the one after it.
    #[inline]
    pub(crate) fn read(&mut self, l: f32, r: f32) -> f32 {
        let mut peak = 0.0f32;
        for (past, x) in self.past.iter_mut().zip([l, r]) {
            past[self.at] = x;
            past[self.at + TAPS] = x;
            let recent = &past[self.at + 1..=self.at + TAPS];
            peak = peak.max(recent[LATE - 1].abs());
            for taps in &self.between {
                // (four sums side by side, which the compiler can keep in
                // one register)
                let mut y = [0.0f32; 4];
                for (x, t) in recent.chunks_exact(4).zip(taps.chunks_exact(4)) {
                    for i in 0..4 {
                        y[i] += x[i] * t[i];
                    }
                }
                peak = peak.max((y[0] + y[1] + y[2] + y[3]).abs());
            }
        }
        self.at = (self.at + 1) % TAPS;
        peak
    }
}

pub struct MasterPeak {
    sample_rate: f32,
    smooth_k: f32,
    /// Ceiling, dBFS, and its smoothed linear value.
    ceiling_db: f32,
    ceiling: f32,
    // --- clipper -------------------------------------------------------
    clip_db: f32,
    clip_gain: f32,
    clip_on: bool,
    clip_x1: [f64; 2],
    clip_f1: [f64; 2],
    // --- limiter -------------------------------------------------------
    threshold_db: f32,
    in_gain: f32,
    /// Once in, the limiter stays in the path (at threshold 0 it only
    /// catches overs): pulling it out would drop its look-ahead delay and
    /// jump the whole mix by 1.5 ms.
    limit_on: bool,
    release_k: f32,
    /// None: what a sample needs is read off the sample alone.
    true_peak: Option<PeakReader>,
    /// The look-ahead line: the window's D samples, and the LATE more it
    /// takes to know what a sample needs.
    delay: Vec<(f32, f32)>,
    dpos: usize,
    /// The gain each input needs, and the release-limited gains, over the
    /// last D + 1 samples: the window must reach back to the need of the
    /// sample leaving the line, D samples old.
    need: SlidingMin,
    held: Vec<f32>,
    held_sum: f64,
    wpos: usize,
    gain: f32,
    /// Has processed a sample. Settings made before that (a song's
    /// downbeat) land where they are set instead of gliding there from
    /// the defaults: a -2 dBFS ceiling gliding down from -1 let the first
    /// kick through 0.5 dB over it.
    started: bool,
}

impl MasterPeak {
    pub fn new(sample_rate: f32) -> Self {
        let d = ((LOOKAHEAD_S * sample_rate).round() as usize).max(1);
        MasterPeak {
            sample_rate,
            smooth_k: crate::smoothing::approach(crate::smoothing::KNOB_SMOOTH_S, sample_rate),
            ceiling_db: -1.0,
            ceiling: db_to_gain(-1.0),
            clip_db: 0.0,
            clip_gain: 1.0,
            clip_on: false,
            clip_x1: [0.0; 2],
            clip_f1: [0.0; 2],
            threshold_db: 0.0,
            in_gain: 1.0,
            limit_on: false,
            release_k: crate::smoothing::approach(0.08, sample_rate),
            true_peak: Some(PeakReader::new()),
            delay: vec![(0.0, 0.0); d + LATE],
            dpos: 0,
            need: SlidingMin::new(d + 1, 1.0),
            held: vec![1.0; d + 1],
            held_sum: (d + 1) as f64,
            wpos: 0,
            gain: 1.0,
            started: false,
        }
    }

    /// Clipper drive, dB (0 = out).
    pub fn set_clip(&mut self, db: f32) {
        if !db.is_finite() {
            return;
        }
        self.clip_db = db.max(0.0);
        if self.clip_db > 0.0 && !self.clip_on {
            self.clip_on = true;
            // the first quotient must span one real step
            self.clip_x1 = [0.0; 2];
            self.clip_f1 = [0.0; 2];
        }
    }

    /// Put the limiter in the path at its current threshold (0: it only
    /// catches overs), so a threshold set later lands without dropping
    /// the look-ahead line's 1.5 ms of silence into the mix.
    pub fn arm(&mut self) {
        self.limit_on = true;
    }

    /// Hold the samples and not the curve between them, and hand the mix on
    /// LATE samples sooner: this limiter before it read the curve, for songs
    /// finished with it. Ask before the first sample.
    pub fn hold_samples(&mut self) {
        self.true_peak = None;
        self.delay.truncate(self.held.len() - 1);
    }

    /// Limiter threshold, dBFS (0 = out until first set below 0).
    pub fn set_threshold(&mut self, db: f32) {
        if !db.is_finite() {
            return;
        }
        self.threshold_db = db.min(0.0);
        if self.threshold_db < 0.0 {
            self.limit_on = true;
        }
    }

    pub fn set_ceiling(&mut self, db: f32) {
        if db.is_finite() {
            self.ceiling_db = db.min(0.0);
        }
    }

    pub fn set_release(&mut self, seconds: f32) {
        if seconds.is_finite() {
            self.release_k = crate::smoothing::approach(seconds.max(1e-4), self.sample_rate);
        }
    }

    /// How many samples late the limiter hands the mix on.
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    /// The gain the limiter holds the sample it last handed on at (1: it
    /// takes nothing off).
    pub fn holding(&self) -> f32 {
        (self.held_sum / self.held.len() as f64) as f32
    }

    pub fn is_active(&self) -> bool {
        self.clip_on || self.limit_on
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        if !self.is_active() {
            return (l, r);
        }
        if !self.started {
            self.started = true;
            self.ceiling = db_to_gain(self.ceiling_db);
            self.clip_gain = db_to_gain(self.clip_db);
            self.in_gain = db_to_gain(-self.threshold_db);
        }
        let k = self.smooth_k;
        self.ceiling += (db_to_gain(self.ceiling_db) - self.ceiling) * k;
        let c = self.ceiling;
        let (mut l, mut r) = (l, r);

        if self.clip_on {
            self.clip_gain += (db_to_gain(self.clip_db) - self.clip_gain) * k;
            let g = (self.clip_gain / c) as f64;
            let mut out = [0.0f32; 2];
            for (ch, x) in [l, r].into_iter().enumerate() {
                let u = x as f64 * g;
                let f0 = knee_big_f(u);
                let dx = u - self.clip_x1[ch];
                let y = if dx.abs() < 1e-6 {
                    knee_f(0.5 * (u + self.clip_x1[ch]))
                } else {
                    (f0 - self.clip_f1[ch]) / dx
                };
                self.clip_x1[ch] = u;
                self.clip_f1[ch] = f0;
                out[ch] = (y * c as f64) as f32;
            }
            (l, r) = (out[0], out[1]);
        }

        if self.limit_on {
            self.in_gain += (db_to_gain(-self.threshold_db) - self.in_gain) * k;
            let (xl, xr) = (l * self.in_gain, r * self.in_gain);
            let w = self.held.len();
            let peak = match &mut self.true_peak {
                Some(reader) => reader.read(xl, xr),
                None => xl.abs().max(xr.abs()),
            };
            let need = if peak > c { c / peak } else { 1.0 };
            let min_need = self.need.push(need);
            // release: recover toward unity, never above what is needed
            self.gain = min_need.min(self.gain + (1.0 - self.gain) * self.release_k);
            self.held_sum += self.gain as f64 - self.held[self.wpos] as f64;
            self.held[self.wpos] = self.gain;
            let smooth = (self.held_sum / w as f64) as f32;
            self.wpos = (self.wpos + 1) % w;
            if self.wpos == 0 {
                // re-sum once per window so the running sum cannot drift
                self.held_sum = self.held.iter().map(|&v| v as f64).sum();
            }
            // the need of the sample leaving the look-ahead line is D samples old
            let (dl, dr) = std::mem::replace(&mut self.delay[self.dpos], (xl, xr));
            self.dpos = (self.dpos + 1) % self.delay.len();
            // the construction guarantees the ceiling; the clamp only
            // catches the last bit of float rounding
            l = (dl * smooth).clamp(-c, c);
            r = (dr * smooth).clamp(-c, c);
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    #[test]
    fn knee_antiderivative_matches() {
        for i in -400..400 {
            let x = i as f64 * 0.01 + 0.0037;
            let h = 1e-5;
            let d = (knee_big_f(x + h) - knee_big_f(x - h)) / (2.0 * h);
            assert!((d - knee_f(x)).abs() < 1e-4, "at {x}");
        }
    }

    /// Against a search through the whole window: values all over the place,
    /// then a row of ones with a rare dip, as the limiter sees them.
    #[test]
    fn the_sliding_minimum_is_the_minimum() {
        for len in [1, 2, 7, 73, 145] {
            let mut window = SlidingMin::new(len, 1.0);
            let mut last = vec![1.0f32; len];
            let mut rng = crate::rng::Rng::new(5);
            for i in 0..4_000 {
                let dip = i < 2_000 || rng.unipolar() < 0.02;
                let value = if dip { rng.unipolar() } else { 1.0 };
                last[i % len] = value;
                let least = last.iter().fold(1.0f32, |m, &v| m.min(v));
                assert_eq!(window.push(value), least, "window of {len}, value {i}");
            }
        }
    }

    #[test]
    fn out_is_bit_identical() {
        let mut m = MasterPeak::new(SR);
        m.set_ceiling(-3.0);
        m.set_release(0.2);
        for i in 0..1000 {
            let x = (i as f32 * 0.37).sin() * 2.0;
            assert_eq!(m.process(x, -x), (x, -x));
        }
    }

    /// A program with spiky peaks over a dense floor: the limiter holds
    /// every sample under the ceiling and lowers the crest factor.
    #[test]
    fn the_limiter_holds_the_ceiling_and_tames_the_crest() {
        let mut m = MasterPeak::new(SR);
        m.set_threshold(-12.0);
        let ceiling = db_to_gain(-1.0);
        let mut state = 1u32;
        let mut peak = 0f32;
        let (mut e_in, mut e_out, mut p_in) = (0f64, 0f64, 0f32);
        for i in 0..(SR as usize * 2) {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
            let hit = if i % 12000 < 200 { 6.0 * (-((i % 12000) as f32) / 40.0).exp() } else { 0.0 };
            let x = 0.1 * noise + hit * 0.2;
            let (y, _) = m.process(x, x);
            if i > 4800 {
                peak = peak.max(y.abs());
                p_in = p_in.max(x.abs());
                e_in += (x * x) as f64;
                e_out += (y * y) as f64;
            }
        }
        assert!(peak <= ceiling + 1e-6, "peak {peak} over the ceiling {ceiling}");
        let n = (SR as usize * 2 - 4801) as f64;
        let crest_in = 20.0 * (p_in as f64 / (e_in / n).sqrt()).log10();
        let crest_out = 20.0 * (peak as f64 / (e_out / n).sqrt()).log10();
        assert!(crest_out < crest_in - 6.0, "crest {crest_in:.1} -> {crest_out:.1}");
    }

    /// A sine at a quarter of the rate, sampled 45 degrees off its tops:
    /// every sample is 3 dB under the waveform's peak. The reader finds
    /// the peak, and the limiter holds it.
    #[test]
    fn the_peak_between_the_samples_is_held_too() {
        let ceiling = db_to_gain(-1.0);
        let mut m = MasterPeak::new(SR);
        m.arm();
        let (mut before, mut after) = (PeakReader::new(), PeakReader::new());
        let (mut was, mut is) = (0.0f32, 0.0f32);
        for i in 0..9600 {
            // (a fade in, since a sine that starts at once does overshoot)
            let x = (std::f32::consts::FRAC_PI_2 * (i as f32 + 0.5)).sin() * (i as f32 / 4800.0).min(1.0);
            assert!(x.abs() < ceiling, "no sample is over the ceiling");
            was = was.max(before.read(0.0, x));
            let (l, r) = m.process(0.0, x);
            is = is.max(after.read(l, r));
        }
        assert!((20.0 * was.log10()).abs() < 0.05, "{was}");
        assert!((20.0 * (is / ceiling).log10()).abs() < 0.05, "{is} for {ceiling}");
    }

    /// Holding the samples only, it stays the limiter it was, worked out here
    /// from its definition: finished songs keep their sound by it.
    #[test]
    fn holding_the_samples_is_the_limiter_as_it_was() {
        let mut m = MasterPeak::new(SR);
        m.set_threshold(-9.0);
        m.hold_samples();
        let (up, ceiling, late) = (db_to_gain(9.0), db_to_gain(-1.0), 72);
        // (worked out a second time, it can be one step of rounding away)
        let release = m.release_k;
        assert_eq!(m.latency(), late);
        let mut rng = crate::rng::Rng::new(3);
        let mix: Vec<f32> =
            (0..4000).map(|i| (2.0 * rng.unipolar() - 1.0) * if i / 500 % 2 == 0 { 1.0 } else { 0.1 }).collect();
        let (mut gain, mut held) = (1.0f32, vec![1.0f32; late]);
        for i in 0..mix.len() {
            let ahead = &mix[i.saturating_sub(late)..=i];
            let need = ahead.iter().fold(1.0f32, |g, x| g.min(ceiling / (x * up).abs()));
            gain = need.min(gain + (1.0 - gain) * release);
            held.push(gain);
            let mean = held[i..].iter().map(|&g| g as f64).sum::<f64>() / (late + 1) as f64;
            let was = if i < late { 0.0 } else { mix[i - late] * up * mean as f32 };
            let is = m.process(mix[i], 0.5 * mix[i]).0;
            assert!((is - was).abs() < 1e-6, "sample {i}: {is}, was {was}");
        }
    }

    #[test]
    fn the_clipper_never_passes_its_rail() {
        let mut m = MasterPeak::new(SR);
        m.set_clip(18.0);
        let rail = db_to_gain(-1.0);
        for i in 0..48000 {
            let x = (i as f32 * 0.05).sin() * 0.9;
            let (y, _) = m.process(x, x);
            assert!(y.abs() <= rail + 1e-5, "{y}");
        }
    }
}
