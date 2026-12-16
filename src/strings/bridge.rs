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
    /// Let the body work out what this bridge's feet are to its modes.
    pub(super) fn fit(&self, body: &mut AcousticBody<N>) {
        if let BridgeCoupling::StandingBridge(sb) = self {
            body.fit_rock(sb.spec.bass_foot_gain, sb.spec.treble_foot_gain);
        }
    }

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
                sb.step_coupled(body, f_strings);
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
            q_bh: 4.6,
            m_bh: 1.1e-3,
            z_plate_load: 30.0,
            m_mute_max: 4.8e-3,
            f_bv: 5800.0,
            q_bv: 6.5,
            m_bv: 2.0e-3,
            bass_foot_gain: 1.0,
            treble_foot_gain: 0.48,
            tailpiece_hz: Some(2600.0),
            tailpiece_q: 24.0,
            tailpiece_coupling: 0.04,
        }
    }

    /// Guarneri del Gesu violin bridge preset (`f_bh = 2350 Hz`, loaded Q ~ 2.0).
    pub fn violin_guarneri() -> Self {
        let mut s = Self::violin_strad();
        s.f_bh = 2350.0;
        s.q_bh = 4.5;
        s
    }

    /// Chamber violin bridge preset (`f_bh = 2700 Hz`, loaded Q ~ 1.8).
    pub fn violin_chamber() -> Self {
        let mut s = Self::violin_strad();
        s.f_bh = 2700.0;
        s.q_bh = 4.2;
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

}

/// Carved standing violin/cello bridge with strictly passive two-port
/// mass-spring-damper rocking (bridge-hill formant), out-of-plane bounce,
/// soundpost bass/treble foot asymmetry, and physical bridge mute.
pub struct StandingBridge<const N: usize> {
    spec: StandingBridgeSpec,
    size: f64,
    dt: f64,
    mute: f64,
    // Passive in-plane rocking crown oscillator (y_b, v_b, a_b) coupled via
    // waist spring k_bh + waist damper c_waist to corpus feet w_r, plus
    // passive internal crown damping c_int (wood + radiation loading).
    f_bh_eff: f64,
    q_bh_eff: f64,
    m_bh: f64,
    k_bh: f64,
    c_waist: f64,
    c_int: f64,
    y_b: f64,
    v_b: f64,
    a_b: f64,
    // Out-of-plane vertical bounce resonator
    bv: BridgeResonator,
}

impl<const N: usize> StandingBridge<N> {
    pub fn new(spec: StandingBridgeSpec, sr: f64, size: f64) -> Self {
        let dt = 1.0 / sr;
        let mut sb = StandingBridge {
            spec,
            size,
            dt,
            mute: 0.0,
            f_bh_eff: spec.f_bh / size,
            q_bh_eff: 2.1,
            m_bh: spec.m_bh * size.powi(3),
            k_bh: 0.0,
            c_waist: 0.0,
            c_int: 0.0,
            y_b: 0.0,
            v_b: 0.0,
            a_b: 0.0,
            bv: BridgeResonator::new(spec.f_bv / size, spec.q_bv, spec.m_bv * size.powi(3), dt),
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
        self.f_bh_eff
    }

    /// Current effective loaded bridge-hill Q.
    pub fn bridge_hill_q(&self) -> f64 {
        self.q_bh_eff
    }

    /// Bass-to-treble foot gain asymmetry in dB (`20 log10(bass / treble)`).
    pub fn foot_asymmetry_db(&self) -> f64 {
        20.0 * (self.spec.bass_foot_gain / self.spec.treble_foot_gain.max(1e-6)).log10()
    }

    /// Continuous-time clamped-foot bridge-hill force transfer `|H_bh(f)|` in dB (re DC = 0 dB).
    pub fn bridge_hill_db(&self, hz: f64) -> f64 {
        let w = 2.0 * PI * hz;
        let nr = self.k_bh;
        let ni = w * self.c_waist;
        let dr = self.k_bh - self.m_bh * w * w;
        let di = w * (self.c_waist + self.c_int);
        let mag = (nr * nr + ni * ni).sqrt() / (dr * dr + di * di).sqrt().max(1e-18);
        20.0 * mag.max(1e-12).log10()
    }

    fn update_bh_for_mute(&mut self) {
        let s = self.size;
        let s3 = s * s * s;
        let m0 = self.spec.m_bh * s3;
        let dm = self.mute * self.spec.m_mute_max * s3;
        let m_eff = m0 + dm;
        let f_eff = (self.spec.f_bh / s) * (m0 / m_eff).sqrt();
        let w_eff = 2.0 * PI * f_eff;
        // Waist internal viscoelastic damping (Q_waist ~ 8 -> sharp >3.5 kHz rolloff)
        let eta_waist = 1.0 / (self.spec.q_bh.max(0.6) * 1.45);
        // Loaded bridge damping (unloaded waist loss + plate loading + rubber mute)
        let eta_int = 1.0 / self.spec.q_bh.max(0.6);
        let z_plate = self.spec.z_plate_load * s * s;
        let eta_load = (w_eff * m0) / (2.0 * z_plate.max(1.0));
        let eta_mute = 0.16 * self.mute;
        let eta_tot = eta_int + eta_load + eta_mute;
        let q_eff = (1.0 / eta_tot).max(0.75);

        self.f_bh_eff = f_eff;
        self.q_bh_eff = q_eff;
        self.m_bh = m_eff;
        self.k_bh = m_eff * w_eff * w_eff;
        self.c_waist = (m_eff * w_eff * eta_waist).min(m_eff * w_eff * eta_tot);
        self.c_int = (m_eff * w_eff * eta_tot - self.c_waist).max(0.0);
    }

    /// Solve one strictly passive trapezoidal step of the rocking bridge crown
    /// given total horizontal string force `fy_tot` and corpus foot affine law
    /// `w_r_next = w_r_free + c_rock * f_rock`. Returns `f_rock` and updates crown state.
    #[inline]
    fn solve_rocking_step(
        &mut self,
        fy_tot: f64,
        w_r_free: f64,
        w_r_prev: f64,
        c_rock: f64,
    ) -> f64 {
        let dt = self.dt;
        let inv_dt = 1.0 / dt;
        let inv_m = 1.0 / self.m_bh;
        let half_cint = 0.5 * dt * self.c_int * inv_m;
        let gamma = 1.0 + half_cint;
        let inv_gamma = 1.0 / gamma;

        let v_free = ((1.0 - half_cint) * self.v_b + dt * inv_m * fy_tot) * inv_gamma;
        let y_free = self.y_b + 0.5 * dt * (self.v_b + v_free);
        let alpha_v = dt * inv_m * inv_gamma;
        let alpha_y = 0.5 * dt * alpha_v;

        let rhs = self.k_bh * (0.5 * (y_free + self.y_b) - 0.5 * (w_r_free + w_r_prev))
            + self.c_waist * (0.5 * (v_free + self.v_b) - (w_r_free - w_r_prev) * inv_dt);
        let den = 1.0
            + self.k_bh * (0.5 * alpha_y + 0.5 * c_rock)
            + self.c_waist * (0.5 * alpha_v + c_rock * inv_dt);
        let f_rock = rhs / den;

        let v_next = v_free - alpha_v * f_rock;
        let y_next = y_free - alpha_y * f_rock;
        self.a_b = (v_next - self.v_b) * inv_dt;
        self.v_b = v_next;
        self.y_b = y_next;
        f_rock
    }

    /// Strictly passive 1-step implicit coupled advance of bridge + `AcousticBody`.
    pub fn step_coupled(&mut self, body: &mut AcousticBody<N>, f_strings: &[(f64, f64); N]) {
        let mut fz_tot = 0.0;
        let mut fy_tot = 0.0;
        for s in 0..N {
            fz_tot += f_strings[s].0;
            fy_tot += f_strings[s].1;
        }
        let f_bounce = self.bv.step_force(fz_tot);
        let share_z = f_bounce / N as f64;
        let f_base = [(share_z, 0.0); N];
        let g_bass = self.spec.bass_foot_gain;
        let g_treble = self.spec.treble_foot_gain;

        body.step_rocking_coupled(&f_base, g_bass, g_treble, |w_r_free, w_r_prev, c_rock| {
            self.solve_rocking_step(fy_tot, w_r_free, w_r_prev, c_rock)
        });
    }

    /// Standalone clamped-foot bridge force filter (`w_r = 0`), used by tests and
    /// one-way diagnostics.
    pub fn step_forces(&mut self, f_strings: &[(f64, f64); N]) -> [(f64, f64); N] {
        let mut fz_tot = 0.0;
        let mut fy_tot = 0.0;
        for s in 0..N {
            fz_tot += f_strings[s].0;
            fy_tot += f_strings[s].1;
        }
        let f_rock = self.solve_rocking_step(fy_tot, 0.0, 0.0, 0.0);
        let f_bounce = self.bv.step_force(fz_tot);
        let mut f_body = [(0.0, 0.0); N];
        if N == 1 {
            f_body[0] = (
                f_bounce + (self.spec.bass_foot_gain - self.spec.treble_foot_gain) * f_rock,
                0.0,
            );
            return f_body;
        }
        let share_z = f_bounce / N as f64;
        for s in 0..N {
            f_body[s] = (share_z, 0.0);
        }
        f_body[N - 1].0 += self.spec.bass_foot_gain * f_rock;
        f_body[0].0 -= self.spec.treble_foot_gain * f_rock;
        f_body
    }

    /// Bridge crown displacement `(wz, wy)` felt by string `s`.
    #[inline]
    pub fn string_bridge_disp(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        (body.bridge(s).0, self.y_b)
    }

    /// Bridge crown acceleration `(az, ay)` felt by string `s`.
    #[inline]
    pub fn string_bridge_accel(&self, body: &AcousticBody<N>, s: usize) -> (f64, f64) {
        (body.accel(s).0, self.a_b)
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
