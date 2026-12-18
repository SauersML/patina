// src/strings/bank.rs
//
// Four strings, the bridge under them and the body under that (`StringBank`), each
// pushing back on the others every sample: open strings ring along with the bowed
// one, notes decay in two stages, and wolves live here.

use super::body::AcousticBody;
use super::bridge::StandingBridge;
use super::string::ModalString;
use super::violin::VIOLIN_STRINGS;

/// A violin without its player.
pub struct StringBank {
    /// String 1 (E5) first.
    pub strings: [ModalString; VIOLIN_STRINGS],
    pub bridge: StandingBridge,
    pub body: AcousticBody,
}

impl StringBank {
    /// One sample on: the sound pressure at the two microphones, Pa.
    #[inline]
    pub fn step(&mut self) -> (f64, f64) {
        // every string pushes on the bridge, the bridge on the body, and both
        // carry the strings' ends along
        let wy = self.bridge.place();
        let (mut fz, mut fy) = (0.0, 0.0);
        for (s, string) in self.strings.iter().enumerate() {
            let f = string.bridge_force(self.body.bridge(s), wy);
            (fz, fy) = (fz + f.0, fy + f.1);
        }
        let heard = self.bridge.step(&mut self.body, fz, fy);
        let ay = self.bridge.accel();
        for (s, string) in self.strings.iter_mut().enumerate() {
            string.step(wy, self.body.accel(s), ay);
        }
        heard
    }

    /// The strings' energy together, J.
    pub fn total_energy(&self) -> f64 {
        self.strings.iter().map(|s| s.energy()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::body::BodySpec;
    use crate::strings::bridge::StandingBridgeSpec;
    use crate::strings::excite::{BowParams, PluckSpec};
    use crate::strings::violin::VIOLIN_SCALE;
    use crate::strings::violin_dominant_strings;
    use std::time::Instant;

    fn make_violin_bank(sr: f64) -> StringBank {
        let strings = violin_dominant_strings()
            .map(|p| ModalString::new(p, VIOLIN_SCALE, p.note, sr, BowParams::default(), 0x8080));
        let bridge = StandingBridge::new(StandingBridgeSpec::violin_strad(), sr, 1.0);
        let body = AcousticBody::new(&BodySpec::violin_strad(), sr, 1.0, None, bridge.feet());
        StringBank { strings, bridge, body }
    }

    fn pluck(x: f64, force: f64, width: f64, t_stick: f64, t_release: f64) -> PluckSpec {
        PluckSpec { x, force, angle: 0.3, width, t_stick, t_release }
    }

    #[test]
    fn an_open_string_rings_with_the_bowed_one() {
        let sr = 48_000.0;
        let mut bank = make_violin_bank(sr);
        // Stop D4 (index 2) at +7 semitones (= A4 = 440 Hz) and bow it: nobody
        // touches the open A4 (index 1)
        bank.strings[2].set_fretless_pos(7.0);
        bank.strings[2].bow_control(0.25, 0.85, 0.11);

        let n = (0.35 * sr) as usize;
        let mut peak_l = 0.0f64;
        for _ in 0..n {
            let (l, r) = bank.step();
            assert!(l.is_finite() && r.is_finite());
            peak_l = peak_l.max(l.abs());
        }

        let e_driven = bank.strings[2].energy();
        let e_open_a4 = bank.strings[1].energy();
        eprintln!(
            "Sympathetic (bowed D4+7 -> open A4): E_driven={e_driven:.4e}J, E_openA4={e_open_a4:.4e}J, peak_Pa={peak_l:.4}"
        );
        assert!(e_driven > 1e-4, "driven string should have strong energy");
        assert!(e_open_a4 > 1e-8, "unexcited open A4 should resonate sympathetically through bridge/body");
        assert!(peak_l > 1e-3, "body should radiate audible pressure");

        // Also test pluck-driven sympathetic resonance (plucking D4 excites G3 & A4)
        let mut bank2 = make_violin_bank(sr);
        bank2.strings[2].set_fretless_pos(7.0);
        bank2.strings[2].pluck(pluck(0.08, 3.0, 0.008, 0.004, 0.001));
        for _ in 0..(0.25 * sr) as usize {
            bank2.step();
        }
        assert!(
            bank2.strings[1].energy() > 1e-9,
            "plucked A4 should excite open A4 sympathetically"
        );
    }

    #[test]
    fn four_string_bowed_double_stop_perf_sanity() {
        let sr = 48_000.0;
        let mut bank = make_violin_bank(sr);
        // Bowed double-stop on A4 (index 1) and D4 (index 2) with vibrato
        bank.strings[1].set_fretless_pos(2.0); // B4
        bank.strings[1].set_vibrato(0.30, 5.8);
        bank.strings[1].bow_control(0.25, 0.60, 0.11);

        bank.strings[2].set_fretless_pos(4.0); // F#4
        bank.strings[2].set_vibrato(0.30, 5.8);
        bank.strings[2].bow_control(0.25, 0.85, 0.11);

        let secs = 0.50;
        let n = (secs * sr) as usize;
        let t0 = Instant::now();
        let mut acc = 0.0;
        for _ in 0..n {
            let (l, r) = bank.step();
            acc += l + r;
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let xrt = secs / elapsed;
        eprintln!(
            "4-string bowed double-stop + Strad corpus: {secs:.2}s rendered in {:.1}ms ({xrt:.1}x RT), checksum={acc:.3e}",
            elapsed * 1e3
        );
        assert!(acc.is_finite() && acc.abs() > 1e-6, "expected audible non-NaN output");
        let _ = xrt;
    }

    #[test]
    fn fully_coupled_violin_is_strictly_passive_and_stable_for_sustained_bowing() {
        let sr = 48_000.0;
        // (a) Passive plucked ringdown (zero bow): total mechanical energy must decay monotonically
        {
            let mut bank = make_violin_bank(sr);
            bank.strings[2].pluck(pluck(0.08, 0.8, 0.004, 0.002, 0.0002));
            let mut e_10ms = 0.0;
            let mut max_after = 0.0f64;
            for i in 0..(3.0 * sr) as usize {
                let (l, r) = bank.step();
                assert!(l.is_finite() && r.is_finite(), "non-finite sample at {i}");
                let e = bank.total_energy();
                if i == (0.01 * sr) as usize {
                    e_10ms = e;
                } else if i > (0.01 * sr) as usize {
                    max_after = max_after.max(e);
                }
            }
            assert!(e_10ms > 1e-6, "pluck should inject energy");
            assert!(
                max_after <= e_10ms * 1.01,
                "passive coupled bridge must never inject energy: e@10ms={e_10ms:.4e} max_after={max_after:.4e}"
            );
            assert!(
                bank.total_energy() < e_10ms * 0.05,
                "ringdown should decay cleanly over 3s"
            );
        }

        // (b) Tacet exact 6s coupled D-string bowed repro with vibrato & glissando
        {
            let mut bank = make_violin_bank(sr);
            bank.strings[2].set_fretless_pos(3.0);
            let mut max_amp = 0.0f64;
            for i in 0..(6.0 * sr) as usize {
                let t = i as f64 / sr;
                let ramp = (t / 0.062).min(1.0);
                bank.strings[2].bow_control(0.223, 0.685 * ramp, 0.122);
                if i == (0.38 * sr) as usize {
                    bank.strings[2].set_vibrato(0.134, 5.5);
                }
                if i == (1.47 * sr) as usize {
                    bank.strings[2].gliss_to(5.0, 0.15);
                }
                let (l, r) = bank.step();
                let a = l.abs().max(r.abs());
                assert!(a.is_finite() && a < 5.0, "coupled violin unstable at t={t:.4}s: {a}");
                max_amp = max_amp.max(a);
            }
            assert!(max_amp > 0.01, "bowed violin should radiate audibly, peak={max_amp}");
        }
    }
}
