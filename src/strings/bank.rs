// src/strings/bank.rs
//
// `StringBank<const N: usize>`: wires `N` coupled `ModalString`s, a
// `BridgeCoupling<N>`, an `AcousticBody<N>`, and an optional dedicated
// `SympatheticBank` through the exact 3-step explicit bidirectional coupling
// loop (automatic sympathetic resonance across all strings).

use super::body::AcousticBody;
use super::bridge::BridgeCoupling;
use super::string::ModalString;

/// Dedicated sympathetic understrings (e.g. sitar taraf, hardanger fiddle,
/// piano aliquot strings) coupled to the main bridge saddles. Zero cost when
/// `StringBank::sympathetic` is `None`.
pub struct SympatheticBank {
    pub strings: Vec<ModalString>,
    /// Index into the main bank's `0..N` saddles for each sympathetic string.
    pub saddle_index: Vec<usize>,
}

impl SympatheticBank {
    pub fn new(strings: Vec<ModalString>, saddle_index: Vec<usize>) -> Self {
        assert_eq!(
            strings.len(),
            saddle_index.len(),
            "sympathetic strings and saddle indices must have equal length"
        );
        SympatheticBank {
            strings,
            saddle_index,
        }
    }

    pub fn energy(&self) -> f64 {
        self.strings.iter().map(|s| s.energy()).sum()
    }
}

/// Complete coupled multi-string acoustic instrument core.
pub struct StringBank<const N: usize> {
    pub strings: [ModalString; N],
    pub bridge: BridgeCoupling<N>,
    pub body: AcousticBody<N>,
    pub sympathetic: Option<SympatheticBank>,
    /// Total vertical bridge force from the most recent sample, N.
    pub bridge_fz: f64,
    /// Total horizontal bridge force from the most recent sample, N.
    pub bridge_fy: f64,
}

impl<const N: usize> StringBank<N> {
    pub fn new(
        strings: [ModalString; N],
        bridge: BridgeCoupling<N>,
        mut body: AcousticBody<N>,
    ) -> Self {
        bridge.fit(&mut body);
        StringBank {
            strings,
            bridge,
            body,
            sympathetic: None,
            bridge_fz: 0.0,
            bridge_fy: 0.0,
        }
    }

    /// Attach a dedicated bank of sympathetic understrings.
    pub fn with_sympathetic(mut self, symp: SympatheticBank) -> Self {
        for &idx in &symp.saddle_index {
            assert!(idx < N, "sympathetic saddle index {idx} out of range 0..{N}");
        }
        self.sympathetic = Some(symp);
        self
    }

    /// Advance the entire coupled string-bridge-body system by one sample,
    /// returning stereo microphone pressure `(L, R)` in Pa.
    ///
    /// Exact 3-step explicit bidirectional coupling loop:
    ///   1. Evaluate every string's bridge force `(Fz, Fy)` at sample `n`
    ///   2. Filter through `BridgeCoupling<N>` and step `AcousticBody<N>`
    ///   3. Feed the resulting bridge accelerations `(az, ay)` back into every
    ///      string (producing two-stage decay, wolf notes, and sympathetic ring)
    #[inline]
    pub fn step(&mut self) -> (f64, f64) {
        // 1. Every string pushes on the bridge at sample n
        let mut f = [(0.0, 0.0); N];
        let mut w = [(0.0, 0.0); N];
        for s in 0..N {
            w[s] = self.bridge.string_bridge_disp(&self.body, s);
            f[s] = self.strings[s].bridge_force(w[s].0, w[s].1);
        }
        if let Some(symp) = &self.sympathetic {
            for (st, &idx) in symp.strings.iter().zip(&symp.saddle_index) {
                let sf = st.bridge_force(w[idx].0, w[idx].1);
                f[idx].0 += sf.0;
                f[idx].1 += sf.1;
            }
        }
        self.bridge_fz = f.iter().map(|x| x.0).sum();
        self.bridge_fy = f.iter().map(|x| x.1).sum();

        // 2. Bridge + body step under those forces
        self.bridge.step_into_body(&mut self.body, &f);

        // 3. Every string feels the resulting bridge acceleration
        for s in 0..N {
            let (az, ay) = self.bridge.string_bridge_accel(&self.body, s);
            self.strings[s].step(w[s].0, w[s].1, az, ay);
        }
        if let Some(symp) = &mut self.sympathetic {
            for (st, &idx) in symp.strings.iter_mut().zip(&symp.saddle_index) {
                let (az, ay) = self.bridge.string_bridge_accel(&self.body, idx);
                st.step(w[idx].0, w[idx].1, az, ay);
            }
        }

        self.body.out()
    }

    /// Total mechanical energy across all strings (and sympathetic bank if present), J.
    pub fn total_energy(&self) -> f64 {
        let main_e: f64 = self.strings.iter().map(|s| s.energy()).sum();
        let symp_e = self.sympathetic.as_ref().map_or(0.0, |sb| sb.energy());
        main_e + symp_e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::body::{AcousticBody, BodySpec};
    use crate::strings::bridge::{BridgeCoupling, StandingBridge, StandingBridgeSpec};
    use crate::strings::excite::{BowParams, PluckSpec};
    use crate::strings::string::ModalString;
    use crate::strings::{violin_dominant_strings, MicPattern};
    use std::time::Instant;

    const VIOLIN_SCALE: f64 = 0.328;

    fn make_violin_bank(sr: f64) -> StringBank<4> {
        let phys = violin_dominant_strings();
        let strings = [
            ModalString::new_fretless(phys[0], VIOLIN_SCALE, phys[0].note, sr), // 0: E5
            ModalString::new_fretless(phys[1], VIOLIN_SCALE, phys[1].note, sr), // 1: A4
            ModalString::new_fretless(phys[2], VIOLIN_SCALE, phys[2].note, sr), // 2: D4
            ModalString::new_fretless(phys[3], VIOLIN_SCALE, phys[3].note, sr), // 3: G3
        ];
        let bridge = BridgeCoupling::StandingBridge(StandingBridge::new(
            StandingBridgeSpec::violin_strad(),
            sr,
            1.0,
        ));
        let body = AcousticBody::new(
            &BodySpec::<4>::violin_strad(),
            sr,
            1.0,
            None,
            [MicPattern::Omni; 2],
        );
        StringBank::new(strings, bridge, body)
    }

    #[test]
    fn sympathetic_resonance_across_coupled_strings_and_sympathetic_bank() {
        let sr = 48_000.0;
        let mut bank = make_violin_bank(sr);
        // Add a dedicated sympathetic A4 understring coupled to saddle 1
        let a4_phys = violin_dominant_strings()[1];
        let symp = SympatheticBank::new(
            vec![ModalString::new_open(a4_phys, VIOLIN_SCALE, 69.0, sr)],
            vec![1],
        );
        bank = bank.with_sympathetic(symp);

        // Stop D4 (index 2) at +7 semitones (= A4 = 440 Hz) and bow it!
        // Open A4 (index 1) and the dedicated sympathetic A4 string are UNEXCITED.
        bank.strings[2].set_fretless_pos(7.0);
        bank.strings[2].attach_bow(BowParams::default(), 0x8080);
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
        let e_symp_a4 = bank.sympathetic.as_ref().unwrap().energy();
        eprintln!(
            "Sympathetic (bowed D4+7 -> open A4): E_driven={e_driven:.4e}J, E_openA4={e_open_a4:.4e}J, E_sympA4={e_symp_a4:.4e}J, peak_Pa={peak_l:.4}"
        );
        assert!(e_driven > 1e-4, "driven string should have strong energy");
        assert!(e_open_a4 > 1e-8, "unexcited open A4 should resonate sympathetically through bridge/body");
        assert!(e_symp_a4 > 1e-8, "dedicated SympatheticBank A4 should resonate sympathetically");
        assert!(peak_l > 1e-3, "body should radiate audible pressure");

        // Also test pluck-driven sympathetic resonance (plucking D4 excites G3 & A4)
        let mut bank2 = make_violin_bank(sr);
        bank2.strings[2].set_fretless_pos(7.0);
        bank2.strings[2].pluck(PluckSpec::plain(0.08, 3.0, 0.3, 0.008, 0.004, 0.001, 0.0));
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
        bank.strings[1].attach_bow(BowParams::default(), 0x111);
        bank.strings[1].bow_control(0.25, 0.60, 0.11);

        bank.strings[2].set_fretless_pos(4.0); // F#4
        bank.strings[2].set_vibrato(0.30, 5.8);
        bank.strings[2].attach_bow(BowParams::default(), 0x222);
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
            bank.strings[2].pluck(PluckSpec::plain(0.08, 0.8, 0.3, 0.004, 0.002, 0.0002, 0.5));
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
            bank.strings[2].attach_bow(BowParams::default(), 0x5808);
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
