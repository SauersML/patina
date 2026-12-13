// src/strings/bridge.rs
//
// Mechanical bridge coupling between strings and an AcousticBody<N>:
//   - BridgeCoupling::Direct: direct modal bridge (legacy bit-exact guitar when
//     saddle_height == 0.0, or energetically reciprocal saddle-height rocking torque)
//   - BridgeCoupling::StandingBridge: carved violin/cello bridge (Woodhouse 2005 /
//     Jansson 2004) with ~2.55 kHz bridge-hill in-plane rocking resonance, ~5.8 kHz
//     out-of-plane bounce, soundpost bass/treble foot asymmetry, physical bridge
//     mute mass, and optional tailpiece afterlength absorber.

use super::body::{zoh_coefficients, AcousticBody};
use std::f64::consts::PI;

/// Bridge coupling layer between `N` strings and `AcousticBody<N>`.
pub enum BridgeCoupling<const N: usize> {
    /// Direct modal bridge (guitar, harp, mandolin).
    ///
    /// When `saddle_height == 0.0`, passes forces and bridge motion through with
    /// zero modification (bit-exact legacy guitar compatibility). When `> 0.0`
    /// (e.g. `0.011 m` for a Martin D-28 saddle), horizontal forces exert an
    /// energetically reciprocal rocking torque across the bridge saddles.
    Direct {
        saddle_height: f64,
        saddle_xi: [f64; N],
        bridge_half_width: f64,
    },
    /// Carved standing violin/viola/cello bridge.
    StandingBridge(StandingBridge<N>),
}

impl<const N: usize> BridgeCoupling<N> {
    /// Default direct bridge with zero saddle height (bit-exact legacy pass-through).
    pub fn direct_flat(saddle_xi: [f64; N]) -> Self {
        BridgeCoupling::Direct {
            saddle_height: 0.0,
            saddle_xi,
            bridge_half_width: 0.0274,
        }
    }

    /// Direct bridge with physical saddle-height rocking torque (e.g. `0.011 m` D-28).
    pub fn direct_with_saddle(saddle_height: f64, saddle_xi: [f64; N], bridge_half_width: f64) -> Self {
        BridgeCoupling::Direct {
            saddle_height: saddle_height.max(0.0),
            saddle_xi,
            bridge_half_width: bridge_half_width.max(0.005),
        }
    }

    /// Effective bridge displacement `(wz, wy)` felt by string `s` at the saddle/crown.
    #[inline]
    pub fn string_bridge_disp(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        match self {
            BridgeCoupling::Direct {
                saddle_height,
                saddle_xi,
                bridge_half_width,
            } => {
                let (wz, wy) = body.bridge(s);
                if *saddle_height <= 0.0 {
                    (wz, wy)
                } else {
                    let theta = rocking_angle(saddle_xi, *bridge_half_width, |j| body.bridge(j).0);
                    (wz, wy - *saddle_height * theta)
                }
            }
            BridgeCoupling::StandingBridge(sb) => sb.string_bridge_disp(body, s),
        }
    }

    /// Effective bridge acceleration `(az, ay)` felt by string `s` at the saddle/crown.
    #[inline]
    pub fn string_bridge_accel(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        match self {
            BridgeCoupling::Direct {
                saddle_height,
                saddle_xi,
                bridge_half_width,
            } => {
                let (az, ay) = body.accel(s);
                if *saddle_height <= 0.0 {
                    (az, ay)
                } else {
                    let alpha = rocking_angle(saddle_xi, *bridge_half_width, |j| body.accel(j).0);
                    (az, ay - *saddle_height * alpha)
                }
            }
            BridgeCoupling::StandingBridge(sb) => sb.string_bridge_accel(body, s),
        }
    }

    /// Transform string forces `f_strings` through the bridge and step `body`.
    pub fn step_into_body(&mut self, body: &mut AcousticBody<N>, f_strings: &[(f64, f64); N]) {
        match self {
            BridgeCoupling::Direct {
                saddle_height,
                saddle_xi,
                bridge_half_width,
            } => {
                if *saddle_height <= 0.0 {
                    body.step(f_strings);
                } else {
                    let mut f_body = *f_strings;
                    let sxx: f64 = saddle_xi.iter().map(|&x| x * x).sum();
                    if sxx > 1e-12 {
                        let fy_tot: f64 = f_strings.iter().map(|x| x.1).sum();
                        let scale = -(*saddle_height) * fy_tot / (*bridge_half_width * sxx);
                        for s in 0..N {
                            f_body[s].0 += scale * saddle_xi[s];
                        }
                    }
                    body.step(&f_body);
                }
            }
            BridgeCoupling::StandingBridge(sb) => {
                let f_body = sb.step_forces(f_strings);
                body.step(&f_body);
                sb.update_return(body);
            }
        }
    }
}

#[inline]
fn rocking_angle<const N: usize, F: Fn(usize) -> f64>(
    xi: &[f64; N],
    half_w: f64,
    z_at: F,
) -> f64 {
    let mut num = 0.0;
    let mut den = 0.0;
    for s in 0..N {
        num += xi[s] * z_at(s);
        den += xi[s] * xi[s];
    }
    if den > 1e-12 {
        num / (half_w * den)
    } else {
        0.0
    }
}

// ============================================================================
// StandingBridge (violin / viola / cello carved bridge)
// ============================================================================

/// Physical specification for a carved standing violin/cello bridge.
#[derive(Clone, Copy, Debug)]
pub struct StandingBridgeSpec {
    /// In-plane rocking ("bridge hill") frequency at `body_size = 1.0`, Hz (~2550 Strad).
    pub f_bh: f64,
    /// Unloaded in-plane bridge waist Q (~5.5).
    pub q_bh: f64,
    /// Effective modal mass of bridge-hill rocking mode, kg (~1.1e-3).
    pub m_bh: f64,
    /// Reference top-plate loading impedance at bridge hill, N s/m (~42.0), setting
    /// the loaded bridge-hill peak gain (~+7..+9 dB).
    pub z_plate_load: f64,
    /// Maximum added mute mass at `mute = 1.0`, kg (~4.8e-3 lowers 2.55 kHz -> ~1.1 kHz).
    pub m_mute_max: f64,
    /// Out-of-plane vertical bounce frequency at `body_size = 1.0`, Hz (~5800).
    pub f_bv: f64,
    /// Out-of-plane bounce Q (~8.0).
    pub q_bv: f64,
    /// Effective modal mass of bounce mode, kg (~2.0e-3).
    pub m_bv: f64,
    /// Bass-foot (bass-bar side) vertical force transfer gain (~1.0).
    pub bass_foot_gain: f64,
    /// Treble-foot (soundpost side) vertical force transfer gain (~0.48).
    pub treble_foot_gain: f64,
    /// Optional tailpiece afterlength absorber frequency, Hz (e.g. `Some(2600.0)`).
    pub tailpiece_hz: Option<f64>,
    /// Tailpiece absorber Q (~40.0).
    pub tailpiece_q: f64,
    /// Tailpiece coupling fraction (`0.0..0.3`, e.g. `0.10`).
    pub tailpiece_coupling: f64,
}

impl StandingBridgeSpec {
    /// Published Stradivarius violin bridge parameters (RFC §3.4 & §4.1; Woodhouse 2005 / Jansson 2004).
    pub fn violin_strad() -> Self {
        StandingBridgeSpec {
            f_bh: 2550.0,
            q_bh: 5.5,
            m_bh: 1.1e-3,
            z_plate_load: 42.0,
            m_mute_max: 4.8e-3,
            f_bv: 5800.0,
            q_bv: 8.0,
            m_bv: 2.0e-3,
            bass_foot_gain: 1.0,
            treble_foot_gain: 0.48,
            tailpiece_hz: Some(2600.0),
            tailpiece_q: 40.0,
            tailpiece_coupling: 0.08,
        }
    }

    /// Guarneri del Gesu violin bridge preset (`f_bh = 2350 Hz`).
    pub fn violin_guarneri() -> Self {
        let mut s = Self::violin_strad();
        s.f_bh = 2350.0;
        s
    }

    /// Chamber violin bridge preset (`f_bh = 2700 Hz`, `Q = 4.5`).
    pub fn violin_chamber() -> Self {
        let mut s = Self::violin_strad();
        s.f_bh = 2700.0;
        s.q_bh = 4.5;
        s
    }
}

/// Exact ZOH 2-pole resonator helper for bridge modes.
#[derive(Clone, Copy, Debug)]
struct BridgeResonator {
    hz: f64,
    q: f64,
    mass: f64,
    k_spring: f64,
    a1: f64,
    a2: f64,
    b0: f64,
    b1: f64,
    q_now: f64,
    q_prev: f64,
    u_prev: f64,
}

impl BridgeResonator {
    fn new(hz: f64, q: f64, mass: f64, dt: f64) -> Self {
        let mut r = BridgeResonator {
            hz,
            q,
            mass,
            k_spring: 0.0,
            a1: 0.0,
            a2: 0.0,
            b0: 0.0,
            b1: 0.0,
            q_now: 0.0,
            q_prev: 0.0,
            u_prev: 0.0,
        };
        r.recompute(hz, q, mass, dt);
        r
    }

    fn recompute(&mut self, hz: f64, q: f64, mass: f64, dt: f64) {
        let sr = 1.0 / dt;
        let hz = hz.clamp(50.0, 0.44 * sr);
        let q = q.max(0.55);
        self.hz = hz;
        self.q = q;
        self.mass = mass.max(1e-6);
        let w0 = 2.0 * PI * hz;
        self.k_spring = self.mass * w0 * w0;
        let (a1, a2, b0, b1) = zoh_coefficients(hz, q, dt);
        self.a1 = a1;
        self.a2 = a2;
        self.b0 = b0;
        self.b1 = b1;
    }

    /// Step resonator under force `f` (N), returning transmitted spring force `k * q_now` (N).
    #[inline]
    fn step_force(&mut self, f: f64) -> f64 {
        let u = f / self.mass;
        let qn = self.a1 * self.q_now - self.a2 * self.q_prev + self.b0 * u + self.b1 * self.u_prev;
        self.q_prev = self.q_now;
        self.q_now = qn;
        self.u_prev = u;
        self.k_spring * qn
    }

    /// Continuous-time complex force transfer `H(jw) = w0^2 / (w0^2 - w^2 + j w w0 / Q)`.
    fn transfer(&self, hz: f64) -> (f64, f64) {
        let w = 2.0 * PI * hz;
        let w0 = 2.0 * PI * self.hz;
        let w02 = w0 * w0;
        let dr = w02 - w * w;
        let di = w * w0 / self.q;
        let d = dr * dr + di * di;
        (w02 * dr / d, -w02 * di / d)
    }
}

/// Carved standing violin/cello bridge with bridge-hill formant, out-of-plane bounce,
/// soundpost bass/treble foot asymmetry, physical bridge mute, and optional tailpiece
/// afterlength absorber.
pub struct StandingBridge<const N: usize> {
    spec: StandingBridgeSpec,
    size: f64,
    dt: f64,
    mute: f64,
    bh: BridgeResonator,
    bv: BridgeResonator,
    tailpiece: Option<BridgeResonator>,
    // Passive low-passed rocking return state (keeps loop phase strictly in-phase
    // across A0/CBR/B1-/B1+ while preventing >180 deg phase reversal above bridge hill).
    ret_lp_a: f64,
    ret_w_rock: f64,
    ret_a_rock: f64,
}

impl<const N: usize> StandingBridge<N> {
    pub fn new(spec: StandingBridgeSpec, sr: f64, size: f64) -> Self {
        let dt = 1.0 / sr;
        let mut sb = StandingBridge {
            spec,
            size,
            dt,
            mute: 0.0,
            bh: BridgeResonator::new(spec.f_bh / size, 2.5, spec.m_bh * size.powi(3), dt),
            bv: BridgeResonator::new(spec.f_bv / size, spec.q_bv, spec.m_bv * size.powi(3), dt),
            tailpiece: spec.tailpiece_hz.map(|f| {
                BridgeResonator::new(f / size, spec.tailpiece_q, 0.004 * size.powi(3), dt)
            }),
            ret_lp_a: (-2.0 * PI * (0.35 * spec.f_bh / size) * dt).exp(),
            ret_w_rock: 0.0,
            ret_a_rock: 0.0,
        };
        sb.update_bh_for_mute();
        sb
    }

    /// Set physical bridge mute amount in `0.0..=1.0`.
    /// Adds mass `mute * m_mute_max` to the bridge-hill mode, shifting `f_bh`
    /// smoothly down from ~2.55 kHz toward ~1.1 kHz and damping HF brilliance.
    pub fn set_mute(&mut self, mute: f64) {
        let m = mute.clamp(0.0, 1.0);
        if (m - self.mute).abs() > 1e-6 {
            self.mute = m;
            self.update_bh_for_mute();
        }
    }

    /// Current mute amount (`0.0..=1.0`).
    pub fn mute(&self) -> f64 {
        self.mute
    }

    /// Current effective bridge-hill resonant frequency, Hz (drops to ~1.1 kHz at mute=1).
    pub fn bridge_hill_hz(&self) -> f64 {
        self.bh.hz
    }

    /// Current effective loaded bridge-hill Q.
    pub fn bridge_hill_q(&self) -> f64 {
        self.bh.q
    }

    /// Bass-to-treble foot gain asymmetry in dB (`20 log10(bass / treble)`).
    pub fn foot_asymmetry_db(&self) -> f64 {
        20.0 * (self.spec.bass_foot_gain / self.spec.treble_foot_gain.max(1e-6)).log10()
    }

    /// Continuous-time bridge-hill force transfer `|H_bh(f)|` in dB (re DC = 0 dB).
    pub fn bridge_hill_db(&self, hz: f64) -> f64 {
        let (re, im) = self.bh.transfer(hz);
        20.0 * re.hypot(im).max(1e-12).log10()
    }

    fn update_bh_for_mute(&mut self) {
        let s = self.size;
        let s3 = s * s * s;
        let m0 = self.spec.m_bh * s3;
        let dm = self.mute * self.spec.m_mute_max * s3;
        let m_eff = m0 + dm;
        // Same waist stiffness k_bh, heavier crown mass => f_bh scales as sqrt(m0 / m_eff)
        let f_eff = (self.spec.f_bh / s) * (m0 / m_eff).sqrt();
        // Loaded Q combines unloaded bridge waist Q, top-plate radiation loading, and rubber mute loss
        let eta_int = 1.0 / self.spec.q_bh.max(0.6);
        let w_eff = 2.0 * PI * f_eff;
        let z_plate = self.spec.z_plate_load * s * s;
        let eta_load = (w_eff * m0) / (2.0 * z_plate.max(1.0));
        let eta_mute = 0.14 * self.mute;
        let q_eff = (1.0 / (eta_int + eta_load + eta_mute)).max(0.75);
        self.bh.recompute(f_eff, q_eff, m_eff, self.dt);
    }

    /// Filter string forces `(Fz, Fy)` through the bridge hill, bounce mode, optional
    /// tailpiece absorber, and asymmetric bass/treble foot distribution.
    pub fn step_forces(&mut self, f_strings: &[(f64, f64); N]) -> [(f64, f64); N] {
        let mut fz_tot = 0.0;
        let mut fy_tot = 0.0;
        for s in 0..N {
            fz_tot += f_strings[s].0;
            fy_tot += f_strings[s].1;
        }

        // Optional lightweight tailpiece afterlength absorber on horizontal force
        let fy_net = if let Some(tp) = &mut self.tailpiece {
            let f_abs = tp.step_force(fy_tot);
            // Narrow absorption notch around tailpiece resonance
            fy_tot - self.spec.tailpiece_coupling * (f_abs - fy_tot).clamp(-0.5 * fy_tot.abs() - 1.0, 0.5 * fy_tot.abs() + 1.0) * 0.05
        } else {
            fy_tot
        };

        let f_rock = self.bh.step_force(fy_net);
        let f_bounce = self.bv.step_force(fz_tot);

        // Map filtered rocking & bounce forces onto body saddles:
        // Index 0 = treble side (E5, soundpost foot), Index N-1 = bass side (G3, bass-bar foot).
        let mut f_body = [(0.0, 0.0); N];
        if N == 1 {
            f_body[0] = (
                f_bounce + (self.spec.bass_foot_gain - self.spec.treble_foot_gain) * f_rock,
                f_rock,
            );
            return f_body;
        }

        let inv_n = 1.0 / N as f64;
        // Share bounce vertically and residual in-plane shear across saddles without
        // dividing by total force (which cancels when strings move out of phase).
        let share_z = f_bounce * inv_n;
        let share_y = 0.25 * f_rock * inv_n;
        for s in 0..N {
            f_body[s] = (share_z, share_y);
        }
        // Asymmetric foot rocking couple: converts horizontal bowing into breathing + odd plate motion
        f_body[N - 1].0 += self.spec.bass_foot_gain * f_rock;
        f_body[0].0 -= self.spec.treble_foot_gain * f_rock;
        f_body
    }

    /// Update passive low-passed rocking return from corpus feet after `body.step()`.
    #[inline]
    pub fn update_return(&mut self, body: &AcousticBody<N>) {
        let w_rock_raw = self.spec.bass_foot_gain * body.bridge(N - 1).0
            - self.spec.treble_foot_gain * body.bridge(0).0;
        let a_rock_raw = self.spec.bass_foot_gain * body.accel(N - 1).0
            - self.spec.treble_foot_gain * body.accel(0).0;
        let a = self.ret_lp_a;
        self.ret_w_rock = a * self.ret_w_rock + (1.0 - a) * w_rock_raw;
        self.ret_a_rock = a * self.ret_a_rock + (1.0 - a) * a_rock_raw;
    }

    /// Bridge displacement `(wz, wy)` at string `s` (coupling corpus breathing & rocking
    /// back into horizontal string motion so wolf notes & sympathetic resonance work).
    #[inline]
    pub fn string_bridge_disp(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        let (wz, wy) = body.bridge(s);
        (wz, wy + 0.15 * self.ret_w_rock)
    }

    /// Bridge acceleration `(az, ay)` at string `s`.
    #[inline]
    pub fn string_bridge_accel(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        let (az, ay) = body.accel(s);
        (az, ay + 0.15 * self.ret_a_rock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::metrics::heterodyne;

    #[test]
    fn standing_bridge_hill_formant_asymmetry_and_mute() {
        let sr = 48_000.0;
        let spec = StandingBridgeSpec::violin_strad();
        let mut sb = StandingBridge::<4>::new(spec, sr, 1.0);

        // 1. Bridge hill formant peak (+5..+10 dB around 2.55 kHz) and rolloff above 3.5 kHz
        let dc_db = sb.bridge_hill_db(20.0);
        let peak_db = sb.bridge_hill_db(2550.0);
        let hi_db = sb.bridge_hill_db(7000.0);
        eprintln!(
            "StandingBridge unmuted: f_bh={:.1}Hz Q={:.2} DC={dc_db:+.2}dB peak={peak_db:+.2}dB 7kHz={hi_db:+.2}dB asym={:.2}dB",
            sb.bridge_hill_hz(),
            sb.bridge_hill_q(),
            sb.foot_asymmetry_db()
        );
        assert!(dc_db.abs() < 0.2, "DC transfer should be ~0 dB, got {dc_db}");
        assert!(
            (5.0..=10.0).contains(&peak_db),
            "bridge hill peak {peak_db:.2} dB outside +5..+10 dB"
        );
        assert!(hi_db < -10.0, "above bridge hill should roll off sharply, got {hi_db:.2} dB");

        // Verify time-domain ZOH response matches continuous-time transfer at 2.55 kHz
        let n_samp = (0.12 * sr) as usize;
        let mut out_bass = Vec::with_capacity(n_samp);
        let mut out_treb = Vec::with_capacity(n_samp);
        let w = 2.0 * PI * 2550.0 / sr;
        for i in 0..n_samp {
            let fy = (w * i as f64).sin();
            let f_in = [(0.0, 0.0), (0.0, fy), (0.0, 0.0), (0.0, 0.0)];
            let f_out = sb.step_forces(&f_in);
            out_treb.push(f_out[0].0);
            out_bass.push(f_out[3].0);
        }
        let a_bass = heterodyne(&out_bass, sr, 2550.0, n_samp / 2, n_samp / 2).1;
        let a_treb = heterodyne(&out_treb, sr, 2550.0, n_samp / 2, n_samp / 2).1;
        let td_peak_db = 20.0 * a_bass.log10();
        let td_asym_db = 20.0 * (a_bass / a_treb.max(1e-12)).log10();
        eprintln!("StandingBridge TD @ 2.55 kHz: bass={td_peak_db:+.2}dB asym={td_asym_db:.2}dB");
        assert!(
            (5.0..=10.0).contains(&td_peak_db),
            "TD bridge hill peak {td_peak_db:.2} dB outside +5..+10 dB"
        );
        assert!(
            (4.0..=8.0).contains(&td_asym_db),
            "soundpost bass/treble asymmetry {td_asym_db:.2} dB outside 4..8 dB"
        );

        // 2. Physical bridge mute lowers bridge-hill formant from ~2.55 kHz down to ~1.1 kHz
        sb.set_mute(1.0);
        let f_muted = sb.bridge_hill_hz();
        let muted_3k = sb.bridge_hill_db(3000.0);
        eprintln!(
            "StandingBridge muted: f_bh={f_muted:.1}Hz Q={:.2} @1.1kHz={:+.2}dB @3kHz={muted_3k:+.2}dB",
            sb.bridge_hill_q(),
            sb.bridge_hill_db(f_muted)
        );
        assert!(
            (950.0..=1250.0).contains(&f_muted),
            "muted bridge hill {f_muted:.1} Hz should land near ~1.1 kHz"
        );
        assert!(
            muted_3k < -8.0,
            "muted bridge should strongly damp 3 kHz brilliance (got {muted_3k:+.2} dB)"
        );
    }
}
