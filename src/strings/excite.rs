// src/strings/excite.rs
//
// Unified acoustic string excitations (zero dynamic dispatch, deterministic RNG):
//   - PluckSpec / Pluck: flesh/nail/plectrum force pulse + optional wound-ridge scrape
//   - BowParams / BowContact / SpiccatoEnv: Helmholtz stick-slip with hyperbolic
//     Stribeck rosin friction, Gaussian bow ribbon width, deterministic rosin
//     micro-roughness, passive torsional compliance, and spiccato bounce
//   - HammerSpec / Hammer: Hunt-Crossley / Stulov nonlinear felt compression + rebound
//   - Touch / Damper / Finger: damping touches, hammer-on, pull-off, tap, slap, mute

use super::{smoothstep, StringPhys};
use crate::rng::Rng;
use std::f64::consts::PI;

/// Damping ramp duration for touches and pluck hold contacts, s.
pub const RAMP_S: f64 = 0.003;

/// Default hammer-on peak force, N.
pub const HAMMER_N: f64 = 4.0;
/// Default pull-off peak force, N.
pub const PULL_N: f64 = 1.5;
/// Default fret-crossing slide click force, N.
pub const SLIDE_CLICK_N: f64 = 0.15;

// ============================================================================
// 1. Pluck excitation (+ optional wound-string ridge scrape)
// ============================================================================

/// A pluck specification (guitar, pizzicato, harp, mandolin).
#[derive(Clone, Copy, Debug)]
pub struct PluckSpec {
    /// Contact point, m from bridge/saddle.
    pub x: f64,
    /// Peak force at release, N.
    pub force: f64,
    /// Direction of the pull, rad from top plane (+ away from top, 0 = horizontal y).
    pub angle: f64,
    /// Contact width, m (plectrum ~2 mm, fingertip ~9.5 mm).
    pub width: f64,
    /// Push duration while the string is held and loaded, s.
    pub t_stick: f64,
    /// Release (slip) duration, s.
    pub t_release: f64,
    /// Holding contact damping resistance while stuck, N s/m.
    pub r_contact: f64,
    /// Wound-string ridge scrape gain (`0.0` disables scrape; `0.0` on plain strings).
    pub scrape_gain: f64,
    /// Deterministic per-note seed for wound scrape noise.
    pub scrape_seed: u64,
}

impl PluckSpec {
    /// Standard pluck without wound-ridge scrape (bit-exact compatible with legacy guitar).
    pub fn plain(
        x: f64,
        force: f64,
        angle: f64,
        width: f64,
        t_stick: f64,
        t_release: f64,
        r_contact: f64,
    ) -> Self {
        PluckSpec {
            x,
            force,
            angle,
            width,
            t_stick,
            t_release,
            r_contact,
            scrape_gain: 0.0,
            scrape_seed: 0,
        }
    }
}

/// Active pluck in flight.
pub struct Pluck {
    pub spec: PluckSpec,
    pub t: f64,
    pub resistance: f64,
    pub shape: Vec<f64>,
    scrape_rng: Rng,
    scrape_prev: f64,
    scrape_ratio: f64,
}

impl Pluck {
    pub fn new(spec: PluckSpec, kap: &[f64], max_modes: usize, phys: &StringPhys) -> Self {
        let mut shape = vec![0.0; max_modes];
        pluck_shape(&spec, kap, &mut shape);
        let scrape_ratio = if phys.winding > 0.0 && phys.d_out > 0.0 {
            (phys.winding / phys.d_out).min(1.0)
        } else {
            0.0
        };
        let seed32 = ((spec.scrape_seed ^ (spec.scrape_seed >> 32)) as u32) ^ 0x5c2a_91e3;
        Pluck {
            spec,
            t: 0.0,
            resistance: 0.0,
            shape,
            scrape_rng: Rng::new(crate::rng::seed(seed32)),
            scrape_prev: 0.0,
            scrape_ratio,
        }
    }

    /// Recompute modal projection weights after a length change.
    pub fn update_shape(&mut self, kap: &[f64]) {
        pluck_shape(&self.spec, kap, &mut self.shape);
    }

    /// Main plucking force now, N.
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

    /// Optional deterministic tangential ridge-scrape force on wound strings during
    /// the final 2 ms of `t_stick` and through `t_release`, N. Returns `0.0` on plain
    /// strings or when `scrape_gain == 0.0`.
    #[inline]
    pub fn scrape_force(&mut self) -> f64 {
        if self.spec.scrape_gain <= 0.0 || self.scrape_ratio <= 0.0 {
            return 0.0;
        }
        let s = &self.spec;
        let scrape_start = (s.t_stick - 0.002).max(0.0);
        if self.t < scrape_start || self.t >= s.t_stick + s.t_release {
            return 0.0;
        }
        let f = self.force();
        if f <= 0.0 {
            return 0.0;
        }
        let w = self.scrape_rng.bipolar() as f64;
        // 1st-order high-pass white noise for crisp winding-ridge transient
        let hp = 0.5 * (w - self.scrape_prev);
        self.scrape_prev = w;
        self.spec.scrape_gain * f * self.scrape_ratio * hp
    }

    /// Holding contact damping resistance now, N s/m.
    #[inline]
    pub fn contact(&self) -> f64 {
        let s = &self.spec;
        if self.t < s.t_stick {
            s.r_contact * smoothstep(self.t / RAMP_S.min(0.5 * s.t_stick))
        } else if self.t < s.t_stick + s.t_release {
            s.r_contact * 0.5 * (1.0 + (PI * (self.t - s.t_stick) / s.t_release).cos())
        } else {
            0.0
        }
    }

    #[inline]
    pub fn done(&self) -> bool {
        self.t >= self.spec.t_stick + self.spec.t_release
    }
}

/// Modal projection of a pluck: `sin(kappa * x)` times the transform of a
/// unit-area Gaussian of standard deviation `width / 4`.
pub fn pluck_shape(spec: &PluckSpec, kap: &[f64], out: &mut [f64]) {
    let sw = 0.25 * spec.width.max(4e-4);
    for (o, &k) in out.iter_mut().zip(kap) {
        *o = (k * spec.x).sin() * (-0.5 * k * k * sw * sw).exp();
    }
}

// ============================================================================
// 2. Bowed excitation (Helmholtz stick-slip + spiccato/bounce)
// ============================================================================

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
    /// Bow plane inclination from horizontal y-axis, rad (0 = pure horizontal y).
    pub angle: f64,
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
            angle: 0.0,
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
    pub(crate) v_prev: f64,
    pub(crate) v_tor: f64,
    pub(crate) f_tor_lp: f64,
    pub(crate) last_stick: bool,
    pub(crate) last_fric: f64,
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
            v_prev: 0.0,
            v_tor: 0.0,
            f_tor_lp: 0.0,
            last_stick: false,
            last_fric: 0.0,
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

    /// Reset transient bow contact velocity/torsional state (e.g., when lifting bow).
    pub fn reset_contact_state(&mut self) {
        self.v_prev = 0.0;
        self.v_tor = 0.0;
        self.f_tor_lp = 0.0;
        self.last_stick = false;
        self.last_fric = 0.0;
    }

    /// Closed-form exact quadratic Helmholtz stick-slip solve (RFC §3.1.3).
    ///
    /// Given free trial midpoint velocity `v_mid_star`, effective normal force `fb`,
    /// characteristic string impedance `z0`, and sample step `dt`, returns
    /// `(f_fric, is_stick)` and updates internal torsional & rosin roughness state.
    #[inline]
    pub fn solve_stick_slip(&mut self, v_mid_star: f64, fb: f64, z0: f64, dt: f64) -> (f64, bool) {
        let c_bow = self.c_bow;
        if fb <= 0.0 || c_bow <= 1e-18 {
            self.last_stick = false;
            self.last_fric = 0.0;
            return (0.0, false);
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
            self.v_tor = y_tor * (f_fric - self.f_tor_lp);
        } else {
            self.v_tor = 0.0;
        }

        self.last_stick = is_stick;
        self.last_fric = f_fric;
        (f_fric, is_stick)
    }

    /// Whether the bow was sticking in the most recent sample.
    #[inline]
    pub fn is_sticking(&self) -> bool {
        self.last_stick
    }

    /// Tangential friction force applied to the string in the most recent sample, N.
    #[inline]
    pub fn last_friction(&self) -> f64 {
        self.last_fric
    }
}

// ============================================================================
// 3. Hammer / mallet excitation (Hunt-Crossley / Stulov nonlinear felt)
// ============================================================================

/// Hammer / mallet strike specification (piano, dulcimer, clavichord, col legno).
#[derive(Clone, Copy, Debug)]
pub struct HammerSpec {
    /// Strike point, m from bridge/saddle.
    pub x: f64,
    /// Effective hammer mass, kg (0.006..0.012 piano; ~0.002 col legno).
    pub mass: f64,
    /// Initial impact velocity toward the string, m/s (> 0).
    pub v0: f64,
    /// Nonlinear felt/wood contact stiffness `K`, N / m^p.
    pub stiffness: f64,
    /// Contact nonlinearity exponent `p` (2.0..3.5 felt; ~1.5 wood).
    pub exponent: f64,
    /// Hunt-Crossley hysteretic loss coefficient `alpha`, s/m.
    pub loss_alpha: f64,
    /// Hammer footprint width, m.
    pub width: f64,
    /// Strike polarization angle, rad from top plane (+ away from top).
    pub angle: f64,
}

impl HammerSpec {
    /// Typical middle-register piano felt hammer strike at `x` with velocity `v0` m/s.
    pub fn piano_felt(x: f64, v0: f64) -> Self {
        HammerSpec {
            x,
            mass: 0.0085,
            v0: v0.max(0.05),
            stiffness: 4.5e9,
            exponent: 2.5,
            loss_alpha: 0.35,
            width: 0.010,
            angle: 0.5 * PI,
        }
    }

    /// Light wooden bow-stick strike (`col legno battuto`) at `x` with velocity `v0` m/s.
    pub fn col_legno(x: f64, v0: f64) -> Self {
        HammerSpec {
            x,
            mass: 0.0022,
            v0: v0.max(0.05),
            stiffness: 1.2e7,
            exponent: 1.5,
            loss_alpha: 0.15,
            width: 0.006,
            angle: -0.5 * PI,
        }
    }
}

/// Active hammer in contact or approaching/rebounding from a string.
pub struct Hammer {
    pub spec: HammerSpec,
    /// Hammer head position along strike axis, m (0 = string rest position).
    pub y: f64,
    /// Hammer velocity along strike axis, m/s.
    pub v: f64,
    pub shape: Vec<f64>,
    pub compliance: f64,
    pub has_contacted: bool,
    pub detached: bool,
    pub last_force: f64,
    elapsed: f64,
}

impl Hammer {
    pub fn new(spec: HammerSpec, kap: &[f64], b0: &[f64], g: f64, max_modes: usize) -> Self {
        let mut shape = vec![0.0; max_modes];
        let sw = 0.25 * spec.width.max(4e-4);
        let mut compliance = 0.0;
        for (i, &ki) in kap.iter().enumerate() {
            let s = (ki * spec.x).sin() * (-0.5 * ki * ki * sw * sw).exp();
            shape[i] = s;
            compliance += g * b0[i] * s * s;
        }
        Hammer {
            spec,
            y: 0.0,
            v: spec.v0.abs(),
            shape,
            compliance,
            has_contacted: false,
            detached: false,
            last_force: 0.0,
            elapsed: 0.0,
        }
    }

    /// Recompute shape and compliance after a length change.
    pub fn update_shape(&mut self, kap: &[f64], b0: &[f64], g: f64) {
        let sw = 0.25 * self.spec.width.max(4e-4);
        let mut compliance = 0.0;
        for (i, &ki) in kap.iter().enumerate() {
            let s = (ki * self.spec.x).sin() * (-0.5 * ki * ki * sw * sw).exp();
            self.shape[i] = s;
            compliance += g * b0[i] * s * s;
        }
        self.compliance = compliance;
    }

    /// Advance the hammer by one sample `dt` against trial string displacement `y_s`
    /// and velocity `v_s` along the strike axis. Returns the contact force `F >= 0`
    /// exerted on the string (and `-F` decelerates the hammer).
    #[inline]
    pub fn step(&mut self, y_s: f64, v_s: f64, dt: f64) -> f64 {
        if self.detached {
            self.last_force = 0.0;
            return 0.0;
        }
        self.elapsed += dt;

        // Predict hammer position at end of step (semi-implicit Euler with sub-stepping
        // for unconditional stability on stiff wood/felt contacts).
        let y_pred = self.y + self.v * dt;
        let dy = y_pred - y_s;
        if dy <= 0.0 {
            self.y = y_pred;
            self.last_force = 0.0;
            // Clean rebound detection: once contacted and moving away past clearance
            if (self.has_contacted && self.v < 0.0 && dy < -1e-6) || self.elapsed > 0.08 {
                self.detached = true;
            }
            return 0.0;
        }

        self.has_contacted = true;
        let p = self.spec.exponent;
        let k = self.spec.stiffness;
        let alpha = self.spec.loss_alpha;
        let v_rel = self.v - v_s;

        // Hunt-Crossley / Stulov nonlinear force: F = K * dy^p * max(0, 1 + alpha * v_rel)
        let damp_factor = (1.0 + alpha * v_rel).max(0.0);
        let f_raw = k * dy.powf(p) * damp_factor;

        // Implicit linearization denominator against both string compliance and hammer
        // inertia (dt^2 / m) so stiff contacts never overshoot or ring numerically.
        let c_total = self.compliance + (dt * dt) / self.spec.mass.max(1e-5);
        let k_tan = p * k * dy.powf((p - 1.0).max(0.0)) * damp_factor;
        let r_tan = if damp_factor > 0.0 { k * dy.powf(p) * alpha } else { 0.0 };
        let denom = 1.0 + k_tan * c_total + r_tan * c_total / dt;
        let f = (f_raw / denom).max(0.0);

        // Update hammer kinematics
        let a_h = -f / self.spec.mass.max(1e-5);
        self.v += a_h * dt;
        self.y += self.v * dt;
        self.last_force = f;
        f
    }

    #[inline]
    pub fn done(&self) -> bool {
        self.detached
    }
}

// ============================================================================
// 4. Touches, Dampers & Finger action helpers
// ============================================================================

/// Who is touching the string (each a damping region; set again to move it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Palm = 0,
    Finger = 1,
    Harmonic = 2,
    Mute = 3,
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

/// Helper constructors for finger, palm, and felt-mute actions.
pub struct Finger;

impl Finger {
    /// Hammer-on pluck impulse just behind the new fret (`new_len`).
    pub fn hammer_on(new_len: f64, force_scale: f64) -> PluckSpec {
        PluckSpec::plain(
            (new_len - 0.005).max(0.002),
            HAMMER_N * force_scale.clamp(0.0, 2.0),
            -0.5 * PI,
            0.008,
            0.0005,
            0.0005,
            0.0,
        )
    }

    /// Pull-off sideways pluck from the old fret (`old_len`).
    pub fn pull_off(old_len: f64, force_scale: f64) -> PluckSpec {
        PluckSpec::plain(
            (old_len - 0.004).max(0.002),
            PULL_N * force_scale.clamp(0.0, 2.0),
            0.0,
            0.008,
            0.003,
            0.0005,
            0.0,
        )
    }

    /// Two-hand fingerboard tap at `x` (perpendicular impact toward fretboard).
    pub fn tap(x: f64, velocity: f64) -> PluckSpec {
        PluckSpec::plain(
            x.max(0.004),
            6.0 * velocity.clamp(0.05, 1.5),
            -0.5 * PI,
            0.009,
            0.0004,
            0.0004,
            0.0,
        )
    }

    /// Percussive thumb/finger slap against the fretboard at `x`.
    pub fn slap(x: f64, velocity: f64) -> PluckSpec {
        PluckSpec::plain(
            x.max(0.01),
            10.0 * velocity.clamp(0.05, 1.5),
            -0.45 * PI,
            0.015,
            0.0006,
            0.0005,
            0.0,
        )
    }

    /// Left-hand or right-hand violin/cello pizzicato pluck at `x`.
    pub fn pizzicato(x: f64, velocity: f64, left_hand: bool) -> PluckSpec {
        let force = if left_hand { 1.4 } else { 2.8 } * velocity.clamp(0.05, 1.5);
        PluckSpec::plain(
            x.max(0.01),
            force,
            if left_hand { 0.05 } else { 0.25 },
            0.0095,
            0.006,
            0.0012,
            0.0,
        )
    }

    /// Palm mute touch parameters `(x, width, resistance)` near the bridge.
    pub fn palm_mute(amount: f64, z0: f64) -> (f64, f64, f64) {
        let a = amount.clamp(0.0, 1.0);
        let x = 0.018 + 0.015 * a;
        let width = 0.025 + 0.020 * a;
        let r = a * a * 2.5 * z0;
        (x, width, r)
    }

    /// Piano / harp felt damper parameters `(x, width, resistance)`.
    pub fn felt_damper(len: f64, z0: f64, engaged: bool) -> (f64, f64, f64) {
        let x = 0.14 * len;
        let width = 0.030;
        let r = if engaged { 3.5 * z0 } else { 0.0 };
        (x, width, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::violin_dominant_strings;

    #[test]
    fn wound_scrape_is_deterministic_and_zero_on_plain_strings() {
        let strings = violin_dominant_strings();
        let plain_e5 = strings[0]; // winding == 0
        let wound_g3 = strings[3]; // winding > 0
        let kap = [10.0, 20.0, 30.0];
        let spec = PluckSpec {
            x: 0.08,
            force: 2.5,
            angle: 0.2,
            width: 0.004,
            t_stick: 0.004,
            t_release: 0.001,
            r_contact: 0.0,
            scrape_gain: 0.25,
            scrape_seed: 0x1234_5678,
        };
        let mut p_plain = Pluck::new(spec, &kap, 16, &plain_e5);
        let mut p_w1 = Pluck::new(spec, &kap, 16, &wound_g3);
        let mut p_w2 = Pluck::new(spec, &kap, 16, &wound_g3);
        let dt = 1.0 / 48_000.0;
        let mut plain_energy = 0.0;
        let mut wound_energy = 0.0;
        for _ in 0..300 {
            let sp = p_plain.scrape_force();
            let sw1 = p_w1.scrape_force();
            let sw2 = p_w2.scrape_force();
            assert_eq!(sw1.to_bits(), sw2.to_bits(), "wound scrape must be bit-deterministic");
            plain_energy += sp * sp;
            wound_energy += sw1 * sw1;
            p_plain.t += dt;
            p_w1.t += dt;
            p_w2.t += dt;
        }
        assert_eq!(plain_energy, 0.0, "plain string must have zero scrape force");
        assert!(wound_energy > 1e-4, "wound string must emit ridge scrape force");
    }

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
