// src/strings/bridge.rs
//
// The carved violin bridge (Woodhouse 2005, Jansson 2004): it rocks in its own
// plane near 2.55 kHz (the bridge hill), bounces near 5.8 kHz, stands on a bass
// bar and a sound post that take its push unequally, and a mute makes it heavier.

use super::body::{zoh_coefficients, AcousticBody};
use super::violin::VIOLIN_STRINGS;
use std::f64::consts::PI;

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

/// The bridge's bounce, stepped exactly for a force held over one sample.
#[derive(Clone, Copy, Debug)]
struct Bounce {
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

impl Bounce {
    fn new(hz: f64, q: f64, mass: f64, dt: f64) -> Self {
        let hz = hz.clamp(50.0, 0.44 * (1.0 / dt));
        let w0 = 2.0 * PI * hz;
        let (a1, a2, b0, b1) = zoh_coefficients(hz, q, dt);
        Bounce { mass, k_spring: mass * w0 * w0, a1, a2, b0, b1, q_now: 0.0, q_prev: 0.0, u_prev: 0.0 }
    }

    /// One sample on under force `f` (N): what its spring passes to the feet, N.
    #[inline]
    fn step(&mut self, f: f64) -> f64 {
        let u = f / self.mass;
        let qn = self.a1 * self.q_now - self.a2 * self.q_prev + self.b0 * u + self.b1 * self.u_prev;
        self.q_prev = self.q_now;
        self.q_now = qn;
        self.u_prev = u;
        self.k_spring * qn
    }
}

/// Carved standing violin bridge with strictly passive two-port
/// mass-spring-damper rocking (bridge-hill formant), out-of-plane bounce,
/// soundpost bass/treble foot asymmetry, and physical bridge mute.
pub struct StandingBridge {
    spec: StandingBridgeSpec,
    size: f64,
    dt: f64,
    mute: f64,
    // Passive in-plane rocking crown oscillator (y_b, v_b, a_b) coupled via
    // waist spring k_bh + waist damper c_waist to corpus feet w_r, plus
    // passive internal crown damping c_int (wood + radiation loading).
    m_bh: f64,
    k_bh: f64,
    c_waist: f64,
    c_int: f64,
    y_b: f64,
    v_b: f64,
    a_b: f64,
    bounce: Bounce,
}

impl StandingBridge {
    pub fn new(spec: StandingBridgeSpec, sr: f64, size: f64) -> Self {
        let dt = 1.0 / sr;
        let mut sb = StandingBridge {
            spec,
            size,
            dt,
            mute: 0.0,
            m_bh: 0.0,
            k_bh: 0.0,
            c_waist: 0.0,
            c_int: 0.0,
            y_b: 0.0,
            v_b: 0.0,
            a_b: 0.0,
            bounce: Bounce::new(spec.f_bv / size, spec.q_bv, spec.m_bv * size.powi(3), dt),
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

    /// How much of the rocking force each foot takes, bass first.
    pub fn feet(&self) -> (f64, f64) {
        (self.spec.bass_foot_gain, self.spec.treble_foot_gain)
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

    /// Bridge and body one sample on under the strings' push `(fz, fy)`, N: the
    /// sound pressure at the microphones, Pa.
    pub fn step(&mut self, body: &mut AcousticBody, fz: f64, fy: f64) -> (f64, f64) {
        let share = self.bounce.step(fz) / VIOLIN_STRINGS as f64;
        body.step(share, |free, before, compliance| self.solve_rocking_step(fy, free, before, compliance))
    }

    /// How far its crown, and every string's end with it, leans now, m.
    #[inline]
    pub fn place(&self) -> f64 {
        self.y_b
    }

    /// The crown's acceleration, m/s^2.
    #[inline]
    pub fn accel(&self) -> f64 {
        self.a_b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::metrics::heterodyne;

    /// The hill's frequency, Hz.
    fn hill_hz(b: &StandingBridge) -> f64 {
        (b.k_bh / b.m_bh).sqrt() / (2.0 * PI)
    }

    /// What comes through at `hz` with the feet held still, dB over a steady push.
    fn hill_db(b: &StandingBridge, hz: f64) -> f64 {
        let w = 2.0 * PI * hz;
        let through = b.k_bh.hypot(w * b.c_waist);
        let whole = (b.k_bh - b.m_bh * w * w).hypot(w * (b.c_waist + b.c_int));
        20.0 * (through / whole).log10()
    }

    #[test]
    fn standing_bridge_hill_formant_asymmetry_and_mute() {
        let sr = 48_000.0;
        let spec = StandingBridgeSpec::violin_strad();
        let mut sb = StandingBridge::new(spec, sr, 1.0);

        // 1. Bridge hill formant peak (+5..+10 dB around 2.55 kHz) and rolloff above 3.5 kHz
        let dc_db = hill_db(&sb, 20.0);
        let peak_db = hill_db(&sb, 2550.0);
        let hi_db = hill_db(&sb, 7000.0);
        eprintln!(
            "StandingBridge unmuted: f_bh={:.1}Hz DC={dc_db:+.2}dB peak={peak_db:+.2}dB 7kHz={hi_db:+.2}dB",
            hill_hz(&sb)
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
            let rock = sb.solve_rocking_step(fy, 0.0, 0.0, 0.0);
            out_treb.push(-sb.feet().1 * rock);
            out_bass.push(sb.feet().0 * rock);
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
        let f_muted = hill_hz(&sb);
        let muted_3k = hill_db(&sb, 3000.0);
        eprintln!(
            "StandingBridge muted: f_bh={f_muted:.1}Hz @1.1kHz={:+.2}dB @3kHz={muted_3k:+.2}dB",
            hill_db(&sb, f_muted)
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
