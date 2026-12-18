// src/recchain.rs
//
// A recording chain: what a particular recording's microphones, placement
// and EQ did to the sound, as a filter on the finished mix. It is NOT part
// of any instrument. The instruments are physical models; this stage is a
// fit to one recording's chain, written in a song file (`recording_chain
// tilt=... corner=...`) only when that song is meant to sound like that
// recording. No instrument or preset ever applies it.
//
// The shape is the fewest parameters the measured difference needs: flat
// below `corner` Hz, then a constant `tilt` dB per octave up to the top of
// the band. A fractional slope has no single rational filter, so it is
// built the usual way: first-order zero/pole pairs every half octave from
// the corner, each pair's pole above its zero by tilt/6.02 of the step
// (each pair adds 6.02 dB/oct between its zero and pole), so the average
// slope is the tilt. The pairs run on past Nyquist (to 4x the sample
// rate) as an analog cascade would, and each becomes a first-order digital
// section with its pole matched (z = exp(-w T)) and its numerator set so
// the section's magnitude equals the analog pair's at DC and at Nyquist
// (a magnitude-matched first-order design; the bilinear transform's
// squeeze near Nyquist would add ~5 dB there, plain matched-z take ~2
// off). The digital tilt then holds within ~1 dB up to 0.45 of the rate.

use std::f64::consts::PI;

/// The stage's two numbers, as the song file gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordingChain {
    /// dB per octave above the corner (+ brighter)
    pub tilt: f64,
    /// Hz where the slope starts
    pub corner: f64,
    /// dB: the recording's own level (its preamp and mastering gain), on
    /// the finished mix after the engine's soft limit, so a song can sit at
    /// the recording's loudness without driving the limit's tanh (which
    /// takes the most off the strongest attacks)
    pub gain: f64,
}

/// Spacing of the zero/pole pairs, octaves.
const STEP_OCT: f64 = 0.5;

impl RecordingChain {
    /// `tilt=+4.6 corner=191` (both required). Tilt within +-12 dB/oct,
    /// corner 20 Hz - 10 kHz.
    pub fn parse(opts: &str) -> Result<RecordingChain, String> {
        let (mut tilt, mut corner, mut gain) = (None, None, 0.0);
        for o in opts.split_whitespace() {
            let (k, v) = o.split_once('=').ok_or_else(|| format!("recording_chain: '{o}' is not key=value"))?;
            let x: f64 = v
                .trim_start_matches('+')
                .parse()
                .ok()
                .filter(|x: &f64| x.is_finite())
                .ok_or_else(|| format!("recording_chain: {k}={v} is not a number"))?;
            match k {
                "tilt" => tilt = Some(x),
                "corner" => corner = Some(x),
                "gain" => gain = x,
                _ => return Err(format!("recording_chain: unknown '{k}' (tilt= dB/octave, corner= Hz, gain= dB)")),
            }
        }
        let (Some(tilt), Some(corner)) = (tilt, corner) else {
            return Err("recording_chain needs tilt= (dB/octave) and corner= (Hz)".into());
        };
        if !(-12.0..=12.0).contains(&tilt) {
            return Err(format!("recording_chain: tilt={tilt} outside +-12 dB/octave"));
        }
        if !(20.0..=10_000.0).contains(&corner) {
            return Err(format!("recording_chain: corner={corner} outside 20-10000 Hz"));
        }
        if !(-24.0..=24.0).contains(&gain) {
            return Err(format!("recording_chain: gain={gain} outside +-24 dB"));
        }
        Ok(RecordingChain { tilt, corner, gain })
    }

    /// The analog zero/pole pairs (Hz) under `top` Hz.
    fn pairs(&self, top: f64) -> Vec<(f64, f64)> {
        let ratio = 2f64.powf(STEP_OCT * self.tilt / (20.0 * 2f64.log10()));
        let mut out = Vec::new();
        let mut k = 0;
        loop {
            let a = self.corner * 2f64.powf(STEP_OCT * k as f64);
            // a cut (tilt < 0) swaps the roles: pole first, then zero
            let (z, p) = (a, a * ratio);
            if z.max(p) > top {
                break;
            }
            out.push((z, p));
            k += 1;
        }
        out
    }
}

/// The stage running on a stereo mix at one sample rate.
pub struct ChainFilter {
    /// per section: b0, b1, a1 (y = b0 x + b1 x1 - a1 y1)
    sec: Vec<(f64, f64, f64)>,
    /// per channel, per section: (x1, y1)
    st: [Vec<(f64, f64)>; 2],
    /// the recording's level, linear
    g: f64,
}

impl ChainFilter {
    pub fn new(c: &RecordingChain, sr: f64) -> ChainFilter {
        let nyq = 0.5 * sr;
        let sec: Vec<(f64, f64, f64)> = c
            .pairs(4.0 * sr)
            .iter()
            .map(|&(z, p)| {
                let a1 = -(-2.0 * PI * p / sr).exp();
                let hn = ((1.0 + (nyq / z).powi(2)) / (1.0 + (nyq / p).powi(2))).sqrt();
                // b0 + b1 = (1 + a1) (unity at DC); b0 - b1 = hn (1 - a1)
                let (sum, diff) = (1.0 + a1, hn * (1.0 - a1));
                (0.5 * (sum + diff), 0.5 * (sum - diff), a1)
            })
            .collect();
        let n = sec.len();
        ChainFilter { sec, st: [vec![(0.0, 0.0); n], vec![(0.0, 0.0); n]], g: 10f64.powf(c.gain / 20.0) }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut out = [l as f64, r as f64];
        for (ch, x) in out.iter_mut().enumerate() {
            for (s, st) in self.sec.iter().zip(self.st[ch].iter_mut()) {
                let y = s.0 * *x + s.1 * st.0 - s.2 * st.1;
                *st = (*x, y);
                *x = y;
            }
        }
        ((out[0] * self.g) as f32, (out[1] * self.g) as f32)
    }

    /// The exact magnitude response at `hz`, dB (sample rate `sr`).
    pub fn response_db(&self, hz: f64, sr: f64) -> f64 {
        let w = 2.0 * PI * hz / sr;
        let (c, s) = (w.cos(), -w.sin());
        let mut db = 20.0 * self.g.log10();
        for &(b0, b1, a1) in &self.sec {
            let num = ((b0 + b1 * c).powi(2) + (b1 * s).powi(2)).sqrt();
            let den = ((1.0 + a1 * c).powi(2) + (a1 * s).powi(2)).sqrt();
            db += 20.0 * (num / den).log10();
        }
        db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flat below the corner, the tilt per octave above it (within 1.3 dB
    /// from two octaves over the corner to 0.45 of the sample rate), for
    /// boosts and cuts.
    #[test]
    fn the_stage_is_a_tilt_above_its_corner() {
        let sr = 48_000.0;
        for (tilt, corner) in [(4.6, 191.0), (3.4, 191.0), (-3.0, 500.0), (6.0, 1000.0), (-6.0, 300.0)] {
            let f = ChainFilter::new(&RecordingChain { tilt, corner, gain: 0.0 }, sr);
            for hz in [20.0, 0.25 * corner] {
                let g = f.response_db(hz, sr);
                assert!(g.abs() < 0.6, "tilt {tilt} corner {corner}: {g:+.2} dB at {hz} Hz, want 0");
            }
            let mut hz = 4.0 * corner;
            while hz < 0.45 * sr {
                let g = f.response_db(hz, sr);
                let want = tilt * (hz / corner).log2();
                // the half-octave sections leave the corner ~1 octave soft
                let off = g - want;
                assert!(
                    (off - (f.response_db(4.0 * corner, sr) - 2.0 * tilt)).abs() < 1.3,
                    "tilt {tilt} corner {corner}: {g:+.2} dB at {hz:.0} Hz, want slope {tilt} dB/oct"
                );
                hz *= 2f64.powf(0.25);
            }
        }
    }

    /// The running filter does what its response says (a sine at 4 kHz).
    #[test]
    fn the_running_filter_matches_its_response() {
        let sr = 48_000.0;
        let c = RecordingChain { tilt: 4.6, corner: 191.0, gain: 0.0 };
        let mut f = ChainFilter::new(&c, sr);
        let n = 48_000;
        let mut e = (0.0, 0.0);
        for i in 0..n {
            let x = (2.0 * PI * 4000.0 * i as f64 / sr).sin() as f32;
            let (y, _) = f.process(x, x);
            if i > n / 2 {
                e.0 += (x as f64).powi(2);
                e.1 += (y as f64).powi(2);
            }
        }
        let got = 10.0 * (e.1 / e.0).log10();
        let want = f.response_db(4000.0, sr);
        assert!((got - want).abs() < 0.05, "4 kHz: {got:+.2} dB, response {want:+.2}");
    }

    /// In a song the stage is the last thing on the mix and nothing else:
    /// the song with `recording_chain` renders exactly as the song without
    /// it run through the filter. The instrument is untouched.
    #[test]
    fn a_song_applies_it_after_the_mix_only() {
        let body = "bpm 60\ntrack g guitar=steel gtr_human=0\n1/0:1 6/0:1\n";
        let plain = crate::song::parse_song_text(body).unwrap();
        assert!(plain.recording_chain.is_none());
        let with = crate::song::parse_song_text(&format!(
            "# a fit to one recording's chain, not the instrument\nrecording_chain tilt=+4.6 corner=191\n{body}"
        ))
        .unwrap();
        let c = with.recording_chain.unwrap();
        assert_eq!(c, RecordingChain { tilt: 4.6, corner: 191.0, gain: 0.0 });
        let mut f = ChainFilter::new(&c, 48_000.0);
        let a: Vec<(f32, f32)> = crate::song::render_offline(&plain, 48_000.0).map(|(l, r)| f.process(l, r)).collect();
        let b: Vec<(f32, f32)> = crate::song::render_offline(&with, 48_000.0).collect();
        assert_eq!(a.len(), b.len());
        assert!(a == b, "the chain stage is not just a filter on the mix");
        assert!(crate::song::parse_song_text(&format!("recording_chain tilt=4\n{body}")).is_err());
    }

    #[test]
    fn parse_needs_both_numbers() {
        assert_eq!(RecordingChain::parse("tilt=+4.6 corner=191").unwrap(), RecordingChain { tilt: 4.6, corner: 191.0, gain: 0.0 });
        for bad in ["tilt=4.6", "corner=191", "tilt=40 corner=191", "tilt=4 corner=5", "tilt=4 corner=191 q=1"] {
            assert!(RecordingChain::parse(bad).is_err(), "{bad}");
        }
    }
}
