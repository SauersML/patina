// src/strings/excite.rs
//
// What sets a violin's string going, and what quiets it:
//   - Pluck: a fingertip that pushes, then lets go
//   - BowContact: rosined hair that sticks and slips (hyperbolic Stribeck friction),
//     as wide as the ribbon is, with the rosin's grain and the string's twist
//   - SpiccatoEnv: a bouncing bow
//   - Damper: a finger lying on the string

use crate::rng::Rng;
use std::f64::consts::PI;

/// How long a touch takes to come or go, s.
pub const RAMP_S: f64 = 0.003;

/// A pluck to come.
#[derive(Clone, Copy, Debug)]
pub struct PluckSpec {
    /// Contact point, m from the bridge.
    pub x: f64,
    /// Peak force at release, N.
    pub force: f64,
    /// Direction of the pull, rad from top plane (+ away from top, 0 = horizontal y).
    pub angle: f64,
    /// Contact width, m (fingertip ~9.5 mm).
    pub width: f64,
    /// Push duration while the string is held and loaded, s.
    pub t_stick: f64,
    /// Release (slip) duration, s.
    pub t_release: f64,
}

impl PluckSpec {
    /// A fingertip at `x`.
    pub fn pizzicato(x: f64, velocity: f64) -> Self {
        PluckSpec {
            x: x.max(0.01),
            force: 2.8 * velocity.clamp(0.05, 1.5),
            angle: 0.25,
            width: 0.0095,
            t_stick: 0.006,
            t_release: 0.0012,
        }
    }
}

/// A pluck under way.
pub struct Pluck {
    pub spec: PluckSpec,
    pub t: f64,
    /// How much of it each mode gets.
    pub shape: Vec<f64>,
}

impl Pluck {
    pub fn new(spec: PluckSpec, kap: &[f64], max_modes: usize) -> Self {
        let mut p = Pluck { spec, t: 0.0, shape: vec![0.0; max_modes] };
        p.update_shape(kap);
        p
    }

    /// Each mode's share, `sin(kappa * x)` times the transform of a unit-area
    /// Gaussian of standard deviation `width / 4`; again after a length change.
    pub fn update_shape(&mut self, kap: &[f64]) {
        let sw = 0.25 * self.spec.width.max(4e-4);
        for (o, &k) in self.shape.iter_mut().zip(kap) {
            *o = (k * self.spec.x).sin() * (-0.5 * k * k * sw * sw).exp();
        }
    }

    /// The finger's force now, N.
    #[inline]
    pub fn force(&self) -> f64 {
        let s = &self.spec;
        if self.t < s.t_stick {
            s.force * 0.5 * (1.0 - (PI * self.t / s.t_stick).cos())
        } else if self.t < s.t_stick + s.t_release {
            s.force * 0.5 * (1.0 + (PI * (self.t - s.t_stick) / s.t_release).cos())
        } else {
            0.0
        }
    }

    #[inline]
    pub fn done(&self) -> bool {
        self.t >= self.spec.t_stick + self.spec.t_release
    }
}

/// Physical parameters of rosined bow hair on a string (Friedlander-Keller /
/// Woodhouse hyperbolic Stribeck friction + ribbon width + torsional compliance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BowParams {
    /// Static rosin friction coefficient (~1.2).
    pub mu_s: f64,
    /// Dynamic (high-slip) rosin friction coefficient (~0.4).
    pub mu_d: f64,
    /// Stribeck corner velocity `v_0`, m/s (~0.05).
    pub v0: f64,
    /// Effective bow hair ribbon width, m (~0.0032..0.004; `sigma = 0.25 * hair_width`).
    pub hair_width: f64,
    /// Deterministic band-limited rosin micro-roughness depth on `mu_d` (~0.02).
    pub rosin_noise: f64,
    /// High-frequency torsional admittance ratio `Y_tor / Y_0` (~0.15, Woodhouse & Loach 1999).
    pub torsional_y: f64,
    /// Torsional compliance time constant `tau_tor`, s (~0.00015).
    pub torsional_tau: f64,
}

impl Default for BowParams {
    fn default() -> Self {
        BowParams {
            mu_s: 1.18,
            mu_d: 0.39,
            v0: 0.052,
            hair_width: 0.0044, // tilted violin bow ribbon (~4.4 mm contact, smooths >6 kHz buzz)
            rosin_noise: 0.04,  // realistic subtle rosined-horsehair grain
            torsional_y: 0.06,  // Woodhouse & Loach (1999) torsional corner rounding
            torsional_tau: 0.00015,
        }
    }
}

/// Optional spiccato / martelé bounce envelope on bow drop.
/// Emits a short `z`-polarized normal impact (`0.15 * peak_force` over `impact_dur`,
/// default 1.5 ms) coupled with a half-sine bounce envelope on normal force `F_b`.
#[derive(Clone, Copy, Debug)]
pub struct SpiccatoEnv {
    pub t: f64,
    pub duration: f64,
    pub peak_force: f64,
    pub impact_dur: f64,
    pub impact_ratio: f64,
}

impl SpiccatoEnv {
    /// Create a standard spiccato bounce of `duration` seconds and `peak_force` N.
    pub fn new(duration: f64, peak_force: f64) -> Self {
        SpiccatoEnv {
            t: 0.0,
            duration: duration.max(0.005),
            peak_force: peak_force.max(0.0),
            impact_dur: 0.0015,
            impact_ratio: 0.15,
        }
    }

    /// Normal bow force now, N (half-sine bounce envelope).
    #[inline]
    pub fn force(&self) -> f64 {
        if self.t >= self.duration {
            0.0
        } else {
            self.peak_force * (PI * self.t / self.duration).sin().max(0.0)
        }
    }

    /// Short `z`-polarized drop impact force now, N (0 after `impact_dur`).
    #[inline]
    pub fn z_impact(&self) -> f64 {
        if self.t >= self.impact_dur {
            0.0
        } else {
            let u = self.t / self.impact_dur;
            self.impact_ratio * self.peak_force * (PI * u).sin()
        }
    }

    #[inline]
    pub fn done(&self) -> bool {
        self.t >= self.duration
    }
}

/// Active bowed contact state on a `ModalString`.
pub struct BowContact {
    /// Whether the bow solver is engaged.
    pub active: bool,
    /// Relative bow contact position `x_b / L` (0.05 sul ponticello .. 0.22 sul tasto).
    pub beta: f64,
    /// Signed bow velocity `v_b`, m/s (+ down-bow, - up-bow).
    pub vel: f64,
    /// Normal bow force `F_b`, N (0 = lifted off string).
    pub force: f64,
    /// Physical rosin / ribbon / torsional parameters.
    pub params: BowParams,
    /// Optional spiccato bounce envelope overriding `force` while active.
    pub spiccato: Option<SpiccatoEnv>,

    // Precomputed spatial mode weights and scalar solver state
    pub(crate) w: Vec<f64>,
    pub(crate) c_bow: f64,
    pub(crate) f_tor_lp: f64,
    pub(crate) last_stick: bool,
    rng: Rng,
    noise_lp: f64,
    pub(crate) cached_beta: f64,
    pub(crate) cached_len: f64,
    pub(crate) cached_k: usize,
    pub(crate) cached_hair_width: f64,
}

impl BowContact {
    pub fn new(params: BowParams, max_modes: usize, seed: u32) -> Self {
        BowContact {
            active: false,
            beta: 0.11,
            vel: 0.0,
            force: 0.0,
            params,
            spiccato: None,
            w: vec![0.0; max_modes],
            c_bow: 0.0,
            f_tor_lp: 0.0,
            last_stick: false,
            rng: Rng::new(crate::rng::seed(seed ^ 0xB011_C0DE)),
            noise_lp: 0.0,
            cached_beta: -1.0,
            cached_len: -1.0,
            cached_k: 0,
            cached_hair_width: -1.0,
        }
    }

    /// Recompute bow-point spatial weights `w_i = sin(kappa_i * x_b) * exp(-0.5 * kappa_i^2 * sigma_b^2)`
    /// and midpoint compliance `C_bow = 0.5 * g * sum(bv_i * w_i^2)`.
    pub fn recompute_weights(&mut self, kap: &[f64], bv: &[f64], g: f64, len: f64) {
        let k = kap.len();
        let beta = self.beta.clamp(0.02, 0.48);
        let xb = beta * len;
        let sigma_b = 0.25 * self.params.hair_width.max(4e-4);
        let s2 = 0.5 * sigma_b * sigma_b;
        let mut sum = 0.0;
        for i in 0..k {
            let ki = kap[i];
            let wi = (ki * xb).sin() * (-ki * ki * s2).exp();
            self.w[i] = wi;
            sum += bv[i] * wi * wi;
        }
        self.c_bow = g * sum;
        self.cached_beta = self.beta;
        self.cached_len = len;
        self.cached_k = k;
        self.cached_hair_width = self.params.hair_width;
    }

    /// Whether spatial weights must be refreshed before the next sample.
    #[inline]
    pub fn weights_dirty(&self, len: f64, k: usize) -> bool {
        (self.beta - self.cached_beta).abs() > 1e-6
            || (len - self.cached_len).abs() > 1e-7
            || k != self.cached_k
            || (self.params.hair_width - self.cached_hair_width).abs() > 1e-7
    }

    /// Closed-form exact quadratic Helmholtz stick-slip solve (RFC §3.1.3).
    ///
    /// Given free trial midpoint velocity `v_mid_star`, effective normal force `fb`,
    /// characteristic string impedance `z0`, and sample step `dt`, returns the
    /// friction on the string, N, and updates the twist and the rosin's grain.
    #[inline]
    pub fn solve_stick_slip(&mut self, v_mid_star: f64, fb: f64, z0: f64, dt: f64) -> f64 {
        let c_bow = self.c_bow;
        if fb <= 0.0 || c_bow <= 1e-18 {
            self.last_stick = false;
            return 0.0;
        }

        // Band-limited deterministic rosin micro-roughness (~3 kHz 1-pole LP)
        let mu_s = self.params.mu_s;
        let mu_d = if self.params.rosin_noise > 0.0 {
            let alpha_n = (-2.0 * PI * 3000.0 * dt).exp();
            self.noise_lp = alpha_n * self.noise_lp + (1.0 - alpha_n) * (self.rng.bipolar() as f64);
            (self.params.mu_d * (1.0 + self.params.rosin_noise * self.noise_lp))
                .clamp(0.05, mu_s * 0.95)
        } else {
            self.params.mu_d.min(mu_s * 0.99)
        };
        let v0 = self.params.v0.max(1e-5);

        // Passive high-pass torsional compliance solved IMPLICITLY (Woodhouse & Loach 1999):
        //   f_lp[n+1] = alpha * f_lp[n] + (1 - alpha) * F_fric
        //   v_tor[n+1] = Y_tor * (F_fric - f_lp[n+1]) = (-alpha * Y_tor * f_lp[n]) + (alpha * Y_tor) * F_fric
        // Including c_tor = alpha * Y_tor in c_eff guarantees strict passivity with zero
        // 1-sample delay chatter and zero DC spin.
        let (alpha_tor, y_tor, c_tor, v_tor_free) = if self.params.torsional_y > 0.0 && z0 > 0.0 {
            let tau = self.params.torsional_tau.max(dt);
            let a_t = (-dt / tau).exp();
            let yt = self.params.torsional_y / z0;
            (a_t, yt, a_t * yt, -a_t * yt * self.f_tor_lp)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let c_eff = c_bow + c_tor;
        let dv_star = (v_mid_star + v_tor_free) - self.vel;
        let f_stick = -dv_star / c_eff;
        let f_max_stick = mu_s * fb;

        let (f_fric, is_stick) = if f_stick.abs() <= f_max_stick {
            (f_stick, true)
        } else {
            let s = dv_star.signum();
            let d = dv_star.abs();
            let a = d - c_eff * fb * mu_d;
            let b = c_eff * fb * (mu_s - mu_d);
            // Exact quadratic: v0 * x^2 + (v0 - a) * x + (b - a) = 0
            // Guaranteed positive discriminant since d > c_eff * mu_s * fb => a - b > 0.
            let disc = ((v0 - a) * (v0 - a) + 4.0 * v0 * (a - b)).max(0.0);
            let x = ((a - v0) + disc.sqrt()) / (2.0 * v0);
            let x = x.max(0.0);
            let mu_eff = mu_d + (mu_s - mu_d) / (1.0 + x);
            (-s * fb * mu_eff, false)
        };

        if y_tor > 0.0 {
            self.f_tor_lp = alpha_tor * self.f_tor_lp + (1.0 - alpha_tor) * f_fric;
        }

        self.last_stick = is_stick;
        f_fric
    }
}

/// What lies on the string (each in one place; set again to move it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    /// A fingertip that leaves a harmonic standing.
    Harmonic = 0,
    /// A hand that quiets it.
    Mute = 1,
}

/// A local dashpot on the string: Gaussian of standard deviation `sw` at `x`,
/// resistance `r` N s/m gliding smoothly toward `target`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Damper {
    pub x: f64,
    pub sw: f64,
    pub r: f64,
    pub target: f64,
    pub rate: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spiccato_envelope_emits_drop_impact_and_bounces_cleanly() {
        let mut sp = SpiccatoEnv::new(0.040, 0.70);
        let dt = 1.0 / 48_000.0;
        let mut max_f = 0.0f64;
        let mut max_z = 0.0f64;
        while !sp.done() {
            max_f = max_f.max(sp.force());
            max_z = max_z.max(sp.z_impact());
            sp.t += dt;
        }
        assert!((max_f - 0.70).abs() < 0.01);
        assert!((max_z - 0.15 * 0.70).abs() < 0.01);
        assert_eq!(sp.force(), 0.0);
        assert_eq!(sp.z_impact(), 0.0);
    }
}
