// src/strings/string.rs
//
// One string of the violin as its modes, in both planes, each mode stepped exactly
// for a force held over one sample (`ModalString`):
//   - plucked, or bowed: sticking and slipping solved in closed form from the
//     string's exact velocity at the end of the step
//   - stopped anywhere, sliding, with vibrato, with a soft fingertip's loss
//   - its tension rises as it stretches, and it pulls on the bridge and is moved by it
//   - modes up to 0.375 of the sample rate (36 kHz at most); a bowed string over
//     600 Hz takes two steps a sample

use super::excite::{BowContact, BowParams, Damper, Pluck, PluckSpec, SpiccatoEnv, Touch, RAMP_S};
use super::stop::Fingerboard;
use super::{clamp_sym, dot_diff, midi_to_hz, pairwise, pairwise4, solve_tension, StringPhys, LANES};
use std::f64::consts::PI;

/// Mode count cap.
const MAX_MODES: usize = 256;

/// Block-rate update stride (glissandos, vibrato, damping ramps), samples.
const BLOCK: u32 = 16;

/// Share of Kirchhoff-Carrier tension modulation rocking the bridge vertically.
const ROCK: f64 = 0.05;

/// `N` values, each worked out by itself.
macro_rules! each {
    ($l:ident => $e:expr) => {{
        let mut r = [0.0f64; N];
        for $l in 0..N {
            r[$l] = $e;
        }
        r
    }};
}

/// A string's modes in groups of `N`, as one step reads and writes them.
/// Everything a group needs is read before any of it is written, so whether the
/// arrays overlap doesn't matter and four modes go through the processor at
/// once. Written mode by mode over a dozen arrays, that is left to the
/// compiler to prove.
struct Modes<'a, const N: usize> {
    a1: &'a [[f64; N]],
    a2: &'a [[f64; N]],
    b0: &'a [[f64; N]],
    b1: &'a [[f64; N]],
    da1: &'a [[f64; N]],
    lim: &'a [[f64; N]],
    end: &'a [[f64; N]],
    kap: &'a [[f64; N]],
    kap2: &'a [[f64; N]],
    kap3: &'a [[f64; N]],
    /// The bow's weight on each mode and what makes a velocity of it.
    w: &'a [[f64; N]],
    c1: &'a [[f64; N]],
    c2: &'a [[f64; N]],
    dv: &'a [[f64; N]],
    /// The push on each mode, where it is more than the bridge's.
    uz: &'a [[f64; N]],
    uy: &'a [[f64; N]],
    qz: &'a mut [[f64; N]],
    qz1: &'a mut [[f64; N]],
    uz1: &'a mut [[f64; N]],
    qy: &'a mut [[f64; N]],
    qy1: &'a mut [[f64; N]],
    uy1: &'a mut [[f64; N]],
}

/// The first `k` values in groups of `LANES`, and one by one what is left over.
#[inline(always)]
fn cut(v: &[f64], k: usize) -> (&[[f64; LANES]], &[[f64; 1]]) {
    let (groups, rest) = v[..k].as_chunks();
    (groups, rest.as_chunks().0)
}

#[inline(always)]
fn cut_mut(v: &mut [f64], k: usize) -> (&mut [[f64; LANES]], &mut [[f64; 1]]) {
    let (groups, rest) = v[..k].as_chunks_mut();
    (groups, rest.as_chunks_mut().0)
}

/// Add a group to the state's sums: the stretch, then slope and third
/// derivative at the bridge in both planes.
#[inline(always)]
fn add_state<const N: usize>(sums: &mut [[f64; N]; 5], kap: [&[f64; N]; 3], z: &[f64; N], y: &[f64; N]) {
    let [k1, k2, k3] = kap;
    for l in 0..N {
        sums[0][l] += k2[l] * (z[l] * z[l] + y[l] * y[l]);
        sums[1][l] += k1[l] * z[l];
        sums[2][l] += k3[l] * z[l];
        sums[3][l] += k1[l] * y[l];
        sums[4][l] += k3[l] * y[l];
    }
}

impl<const N: usize> Modes<'_, N> {
    /// Every mode one exact step: `new = a1 q - a2 q1 + b0 u + b1 u1`, with `a1`
    /// moved by the stretch `dtm`. `u` is the bridge's push, or with `PUSHED` what
    /// `uz` and `uy` hold. With `BOW` the string's velocity under a level bow,
    /// before friction, is added to `v`; with `SUMS` the new state to `sums`.
    #[inline(always)]
    fn turn<const PUSHED: bool, const BOW: bool, const SUMS: bool>(
        &mut self,
        dtm: f64,
        (az, ay): (f64, f64),
        v: &mut [f64; N],
        sums: &mut [[f64; N]; 5],
    ) {
        for i in 0..self.qz.len() {
            let (a1, da1, lim, end) = (&self.a1[i], &self.da1[i], &self.lim[i], &self.end[i]);
            let (a2, b0, b1) = (self.a2[i], self.b0[i], self.b1[i]);
            let a1 = each!(l => clamp_sym(a1[l] + dtm * da1[l], lim[l]));
            let (ez, ey) = if PUSHED {
                (self.uz[i], self.uy[i])
            } else {
                (each!(l => -az * end[l]), each!(l => -ay * end[l]))
            };
            let (z, z1, uz1) = (self.qz[i], self.qz1[i], self.uz1[i]);
            let (y, y1, uy1) = (self.qy[i], self.qy1[i], self.uy1[i]);
            let zn = each!(l => a1[l] * z[l] - a2[l] * z1[l] + b0[l] * ez[l] + b1[l] * uz1[l]);
            let yn = each!(l => a1[l] * y[l] - a2[l] * y1[l] + b0[l] * ey[l] + b1[l] * uy1[l]);
            (self.qz1[i], self.qz[i], self.uz1[i]) = (z, zn, ez);
            (self.qy1[i], self.qy[i], self.uy1[i]) = (y, yn, ey);
            if BOW {
                let (w, c1, c2, dv) = (&self.w[i], &self.c1[i], &self.c2[i], &self.dv[i]);
                for l in 0..N {
                    v[l] += w[l] * (c1[l] * yn[l] + c2[l] * y[l] + dv[l] * ey[l]);
                }
            }
            if SUMS {
                add_state(sums, [&self.kap[i], &self.kap2[i], &self.kap3[i]], &zn, &yn);
            }
        }
    }

    /// The level bow's push `u` on every mode, and the new state into `sums`.
    #[inline(always)]
    fn rub(&mut self, u: f64, sums: &mut [[f64; N]; 5]) {
        for i in 0..self.qy.len() {
            let (w, b0, z) = (self.w[i], self.b0[i], self.qz[i]);
            let (y, uy1) = (self.qy[i], self.uy1[i]);
            let y = each!(l => y[l] + b0[l] * w[l] * u);
            self.uy1[i] = each!(l => uy1[l] + w[l] * u);
            self.qy[i] = y;
            add_state(sums, [&self.kap[i], &self.kap2[i], &self.kap3[i]], &z, &y);
        }
    }
}

/// The groups and the rest of string `$s`'s modes, bow weights `$w`.
macro_rules! modes {
    ($s:ident, $k:ident, $w:expr) => {{
        let [a1, a2, b0, b1, da1, lim, end] =
            [&$s.a1, &$s.a2, &$s.b0, &$s.b1, &$s.da1, &$s.lim, &$s.end].map(|v| cut(v, $k));
        let [kap, kap2, kap3, c1, c2, dv, uz, uy] =
            [&$s.kap, &$s.kap2, &$s.kap3, &$s.c1, &$s.c2, &$s.dv, &$s.uz, &$s.uy].map(|v| cut(v, $k));
        let w = cut($w, $k);
        let [qz, qz1, uz1, qy, qy1, uy1] =
            [&mut $s.qz, &mut $s.qz1, &mut $s.uz1, &mut $s.qy, &mut $s.qy1, &mut $s.uy1].map(|v| cut_mut(v, $k));
        macro_rules! half {
            ($n:tt) => {
                Modes {
                    a1: a1.$n, a2: a2.$n, b0: b0.$n, b1: b1.$n, da1: da1.$n, lim: lim.$n, end: end.$n,
                    kap: kap.$n, kap2: kap2.$n, kap3: kap3.$n,
                    w: w.$n, c1: c1.$n, c2: c2.$n, dv: dv.$n,
                    uz: uz.$n, uy: uy.$n,
                    qz: qz.$n, qz1: qz1.$n, uz1: uz1.$n, qy: qy.$n, qy1: qy1.$n, uy1: uy1.$n,
                }
            };
        }
        (half!(0), half!(1))
    }};
}

/// One string of the violin.
pub struct ModalString {
    p: StringPhys,
    finger: Fingerboard,
    /// Host sample period, s.
    dt: f64,
    /// Steps per sample: 2 when bowed over 600 Hz, else 1.
    sub_steps: usize,
    /// Effective step size `dt / sub_steps`, s.
    step_dt: f64,
    mu: f64,
    ei: f64,
    ea: f64,
    /// Tension at rest, N.
    tension: f64,
    /// Current vibrating length, m.
    len: f64,
    /// Number of active modes `1..=MAX_MODES`.
    k: usize,

    // Per-mode contiguous SoA parameters
    kap: Vec<f64>,
    kap2: Vec<f64>,
    kap3: Vec<f64>,
    end: Vec<f64>,
    w0: Vec<f64>,
    wd: Vec<f64>,
    cs: Vec<f64>,
    sn: Vec<f64>,
    a1: Vec<f64>,
    a2: Vec<f64>,
    lim: Vec<f64>,
    b0: Vec<f64>,
    b1: Vec<f64>,
    da1: Vec<f64>,

    // Exact analytical ZOH end-of-step velocity recovery coefficients:
    //   v_i[n+1] = c1_i * q_i[n+1] + c2_i * q_i[n] + dv_i * u_i[n]
    // with algebraic identity c1_i * b0_i + dv_i == bv_i.
    c1: Vec<f64>,
    c2: Vec<f64>,
    dv: Vec<f64>,
    bv: Vec<f64>,

    // Per-mode state
    qz: Vec<f64>,
    qz1: Vec<f64>,
    qy: Vec<f64>,
    qy1: Vec<f64>,
    uz: Vec<f64>,
    uz1: Vec<f64>,
    uy: Vec<f64>,
    uy1: Vec<f64>,

    // Scratch buffers for retune
    vz: Vec<f64>,
    vy: Vec<f64>,
    lw: Vec<f64>,
    tmp: Vec<f64>,

    // Excitations & damping touches
    touches: [Damper; 2],
    plucks: Vec<Pluck>,
    bow: BowContact,
    bow_was_engaged: bool,
    /// Additional high-frequency internal loss factor (dimensionless).
    extra_loss: f64,

    // Harmonic fingertip rank-1 dashpot projection
    tip: Vec<f64>,
    tip_c: f64,

    // Bridge-end sums and tension modulation
    dtm: f64,
    sz1: f64,
    sz3: f64,
    sy1: f64,
    sy3: f64,
    prev_wy: f64,

    tick: u32,
    dirty_geom: bool,
    dirty_damp: bool,
    len_at_last: f64,
}

impl ModalString {
    /// The open string `p`, `scale` m long and tuned to `open_midi`, a bow over it.
    pub fn new(p: StringPhys, scale: f64, open_midi: f32, sr: f64, bow: BowParams, bow_seed: u32) -> Self {
        let ei = p.ei();
        let tension = solve_tension(p.mu, ei, scale, midi_to_hz(open_midi as f64));
        let dt = 1.0 / sr;
        let z = || vec![0.0; MAX_MODES];
        let end = (0..MAX_MODES).map(|i| 2.0 / ((i + 1) as f64 * PI)).collect();

        let mut s = ModalString {
            p,
            finger: Fingerboard::new(scale),
            dt,
            sub_steps: 1,
            step_dt: dt,
            mu: p.mu,
            ei,
            ea: p.ea(),
            tension,
            len: scale,
            k: 0,
            kap: z(),
            kap2: z(),
            kap3: z(),
            end,
            w0: z(),
            wd: z(),
            cs: z(),
            sn: z(),
            a1: z(),
            a2: z(),
            lim: z(),
            b0: z(),
            b1: z(),
            da1: z(),
            c1: z(),
            c2: z(),
            dv: z(),
            bv: z(),
            qz: z(),
            qz1: z(),
            qy: z(),
            qy1: z(),
            uz: z(),
            uz1: z(),
            uy: z(),
            uy1: z(),
            vz: z(),
            vy: z(),
            lw: z(),
            tmp: z(),
            touches: [Damper::default(); 2],
            plucks: Vec::with_capacity(4),
            bow: BowContact::new(bow, MAX_MODES, bow_seed),
            bow_was_engaged: false,
            extra_loss: 0.0,
            tip: vec![0.0; MAX_MODES],
            tip_c: 0.0,
            dtm: 0.0,
            sz1: 0.0,
            sz3: 0.0,
            sy1: 0.0,
            sy3: 0.0,
            prev_wy: 0.0,
            tick: 0,
            dirty_geom: false,
            dirty_damp: false,
            len_at_last: scale,
        };
        s.recompute();
        s
    }

    // --- The left hand -----------------------------------------------------

    /// Stop the string `semitones` above open (`0.0` = open), at once and without a click.
    pub fn set_fretless_pos(&mut self, semitones: f64) {
        self.len = self.finger.set_pos(semitones);
        self.dirty_geom = true;
        self.retune();
    }

    /// Slide to `semitones` over `secs`.
    pub fn gliss_to(&mut self, semitones: f64, secs: f64) {
        if secs <= BLOCK as f64 * self.dt {
            self.set_fretless_pos(semitones);
        } else {
            self.finger.gliss_to(semitones, secs);
        }
    }

    /// Vibrato, `depth` semitones either way at `rate` Hz.
    pub fn set_vibrato(&mut self, depth: f64, rate: f64) {
        self.finger.set_vibrato(depth, rate);
    }

    /// Set a natural or artificial flageolet harmonic node at the `n`-th harmonic
    /// (`n >= 2`, e.g. `2` for octave, `3` for 12th, `4` for double octave).
    pub fn set_harmonic(&mut self, harmonic: usize) {
        let n = harmonic.max(2) as f64;
        let x = self.len * (1.0 - 1.0 / n);
        let z0 = self.impedance();
        self.touch(Touch::Harmonic, x, 0.012, 2.0 * z0);
    }

    /// Release the harmonic fingertip touch.
    pub fn clear_harmonic(&mut self) {
        self.untouch(Touch::Harmonic);
    }

    // --- Bow, plucks and touches -------------------------------------------

    /// Extra internal dissipation, independent of any touch.
    /// The loss factor rolls into its plateau over the upper partials (600 Hz shelf).
    pub fn set_loss(&mut self, amount: f64) {
        let loss = 0.004 * amount.clamp(0.0, 1.0);
        if loss != self.extra_loss {
            self.extra_loss = loss;
            self.dirty_damp = true;
        }
    }

    /// Start a pluck.
    pub fn pluck(&mut self, mut spec: PluckSpec) {
        assert!(
            spec.x > 0.0 && spec.x < self.len,
            "pluck at {} m on a {} m string",
            spec.x,
            self.len
        );
        spec.t_stick = spec.t_stick.max(2.0 * self.dt);
        spec.t_release = spec.t_release.max(self.dt);
        self.plucks.push(Pluck::new(spec, &self.kap[..self.k], MAX_MODES));
    }

    /// Bow at `vel` (m/s, up-bow negative) with `force` (N), `beta` of the string's
    /// length from the bridge.
    pub fn bow_control(&mut self, vel: f64, force: f64, beta: f64) {
        let b = &mut self.bow;
        let new_active = force > 0.0;
        let active_changed = new_active != b.active;
        b.active = new_active;
        b.vel = vel;
        b.force = force.max(0.0);
        b.beta = beta.clamp(0.02, 0.48);
        b.spiccato = None;
        if active_changed {
            self.bow_came_or_went();
        }
    }

    /// A bow on the string rounds its corner and may double the steps.
    fn bow_came_or_went(&mut self) {
        self.dirty_damp = true;
        if self.desired_sub_steps() != self.sub_steps {
            self.dirty_geom = true;
            self.retune();
        } else {
            self.recompute();
        }
    }

    /// Update effective bow-hair ribbon width in meters (flat wide hair sul tasto,
    /// tilted narrow edge sul ponticello); refreshes corner-rounding damping when changed.
    pub fn set_bow_hair_width(&mut self, width: f64) {
        let w = width.clamp(0.0018, 0.012);
        if (self.bow.params.hair_width - w).abs() > 2e-4 {
            self.bow.params.hair_width = w;
            self.dirty_damp = true;
        }
    }

    /// Lift the bow off the string cleanly (allows seamless `arco -> pizz`).
    pub fn lift_bow(&mut self) {
        let b = &mut self.bow;
        let was_active = b.active;
        b.active = false;
        b.force = 0.0;
        b.spiccato = None;
        b.f_tor_lp = 0.0;
        b.last_stick = false;
        self.bow_was_engaged = false;
        if was_active {
            self.bow_came_or_went();
        }
    }

    /// Trigger a bouncing spiccato / martelé bow stroke.
    pub fn trigger_spiccato(&mut self, vel: f64, peak_force: f64, beta: f64, duration: f64) {
        let b = &mut self.bow;
        b.active = true;
        b.vel = vel;
        b.force = peak_force.max(0.0);
        b.beta = beta.clamp(0.02, 0.48);
        b.spiccato = Some(SpiccatoEnv::new(duration, peak_force));
    }

    /// Whether the hair held the string in the last step.
    #[inline]
    pub fn is_bow_sticking(&self) -> bool {
        self.bow.last_stick
    }

    /// Place (or move) a damping touch: center `x` (m from bridge), `width` (m),
    /// resistance `r` (N s/m).
    pub fn touch(&mut self, who: Touch, x: f64, width: f64, r: f64) {
        let d = &mut self.touches[who as usize];
        d.x = x;
        assert!(width > 0.0 && r >= 0.0, "touch width {width} m, resistance {r} N s/m");
        d.sw = 0.25 * width;
        d.target = r;
        d.rate = (d.target - d.r).abs() / RAMP_S;
        self.dirty_damp = true;
    }

    /// Smoothly ramp a touch down to zero over `RAMP_S`.
    pub fn untouch(&mut self, who: Touch) {
        let d = &mut self.touches[who as usize];
        if d.target != 0.0 || d.r != 0.0 {
            d.target = 0.0;
            d.rate = d.r / RAMP_S;
            self.dirty_damp = true;
        }
    }

    // --- Core per-sample bridge force & time stepping ----------------------

    /// Force on the bridge `(Fz, Fy)` in N, given bridge displacement `(wz, wy)` at this string.
    #[inline]
    pub fn bridge_force(&self, wz: f64, wy: f64) -> (f64, f64) {
        let t = self.tension + self.dtm;
        let fz = t * (self.sz1 - wz / self.len) + self.ei * self.sz3 + ROCK * self.dtm;
        let fy = t * (self.sy1 - wy / self.len) + self.ei * self.sy3;
        (fz, fy)
    }

    /// One sample on, the bridge at `wy` in the string's plane and under the
    /// acceleration `(az, ay)`.
    pub fn step(&mut self, wy: f64, az: f64, ay: f64) {
        if self.tick % BLOCK == 0 {
            self.block();
        }
        self.tick = self.tick.wrapping_add(1);

        let v_bridge = (wy - self.prev_wy) / self.dt;
        self.prev_wy = wy;
        for _ in 0..self.sub_steps {
            self.step_sub(az, ay, v_bridge);
        }
    }

    /// One inner ZOH step of duration `self.step_dt`.
    #[inline(always)]
    fn step_sub(&mut self, az: f64, ay: f64, v_bridge: f64) {
        let k = self.k;
        let g = 2.0 / (self.mu * self.len);
        let dt = self.step_dt;

        // 1. What pushes beside the bridge: a pluck, and a bouncing bow as it lands
        let spiccato_z = self.bow.spiccato.map_or(0.0, |sp| sp.z_impact());
        let forced = spiccato_z != 0.0 || self.plucks.iter().any(|p| p.force() != 0.0);
        if forced {
            let (uz, uy, end) = (&mut self.uz[..k], &mut self.uy[..k], &self.end[..k]);
            for i in 0..k {
                uz[i] = -az * end[i];
                uy[i] = -ay * end[i];
            }
            for p in &self.plucks {
                let f = p.force();
                if f != 0.0 {
                    let (s, c) = p.spec.angle.sin_cos();
                    let (fz, fy) = (g * f * s, g * (f * c));
                    let sh = &p.shape[..k];
                    for i in 0..k {
                        uz[i] += fz * sh[i];
                        uy[i] += fy * sh[i];
                    }
                }
            }
            if spiccato_z != 0.0 {
                // Normal bow drop pushes string toward body (-z)
                let fz = -g * spiccato_z;
                let w = &self.bow.w[..k];
                for i in 0..k {
                    uz[i] += fz * w[i];
                }
            }
        }
        for p in self.plucks.iter_mut() {
            p.t += dt;
        }

        // How hard the bow presses in this step, and its weights if it moved
        let bow = &mut self.bow;
        let mut press = 0.0;
        if let Some(sp) = &mut bow.spiccato {
            press = sp.force();
            sp.t += dt;
            if sp.done() {
                bow.spiccato = None;
                bow.active = false;
                bow.force = 0.0;
            }
        } else if bow.active {
            press = bow.force;
        }
        let bowed = press > 0.0;
        if bowed && bow.weights_dirty(self.len, k) {
            bow.recompute_weights(&self.kap[..k], &self.bv[..k], g, self.len);
        }

        // 2. Exact 2-step ZOH modal update. What a later pass over the modes would
        //    read again rides along: the velocity under the bow, or, where nothing
        //    else pushes the string any more, the new state's sums.
        let mut v_bow = 0.0;
        let mut sums = None;
        {
            let (mut groups, mut rest) = modes!(self, k, &self.bow.w);
            let (mut v, mut acc) = ([0.0; LANES], [[0.0; LANES]; 5]);
            let (dtm, a) = (self.dtm, (az, ay));
            if forced {
                groups.turn::<true, false, false>(dtm, a, &mut v, &mut acc);
                rest.turn::<true, false, false>(dtm, a, &mut [0.0], &mut [[0.0]; 5]);
            } else if bowed {
                groups.turn::<false, true, false>(dtm, a, &mut v, &mut acc);
                // (the rest goes on from the groups' sum: the order decides the last bit)
                let mut v = [pairwise4(&v)];
                rest.turn::<false, true, false>(dtm, a, &mut v, &mut [[0.0]; 5]);
                v_bow = v[0];
            } else {
                groups.turn::<false, false, true>(dtm, a, &mut v, &mut acc);
                let mut r = pairwise(&acc).map(|x| [x]);
                rest.turn::<false, false, true>(dtm, a, &mut [0.0], &mut r);
                sums = Some(r.map(|x| x[0]));
            }
        }

        // 3. The bow sticks or slips
        if bowed {
            let bow = &mut self.bow;
            // the string's velocity under the hair at the end of this step, without it
            let mut v = if forced {
                let (w, c1, c2, dv) = (&bow.w[..k], &self.c1[..k], &self.c2[..k], &self.dv[..k]);
                let (qy, qy1, uy1) = (&self.qy[..k], &self.qy1[..k], &self.uy1[..k]);
                let at = |i: usize| w[i] * (c1[i] * qy[i] + c2[i] * qy1[i] + dv[i] * uy1[i]);
                let whole = k - k % LANES;
                let mut acc = [0.0f64; LANES];
                for c in (0..whole).step_by(LANES) {
                    for l in 0..LANES {
                        acc[l] += at(c + l);
                    }
                }
                (whole..k).fold(pairwise4(&acc), |v, i| v + at(i))
            } else {
                v_bow
            };
            v += v_bridge * (1.0 - bow.beta);

            // (a bow that has just come, as after a pizzicato, has no twist yet)
            if !self.bow_was_engaged {
                bow.f_tor_lp = 0.0;
                self.bow_was_engaged = true;
            }
            let u = g * bow.solve_stick_slip(v, press, (self.tension * self.mu).sqrt(), dt);

            let (mut groups, mut rest) = modes!(self, k, &bow.w);
            let mut acc = [[0.0; LANES]; 5];
            groups.rub(u, &mut acc);
            let mut r = pairwise(&acc).map(|x| [x]);
            rest.rub(u, &mut r);
            sums = Some(r.map(|x| x[0]));
        } else {
            self.bow_was_engaged = false;
            self.bow.last_stick = false;
        }

        let sums = sums.unwrap_or_else(|| self.state_sums());
        self.take(sums);

        // 4. Harmonic fingertip rank-1 implicit dashpot (works under pluck & bow alike)
        let r_tip = self.touches[Touch::Harmonic as usize].r;
        if r_tip > 0.0 {
            let tip = &self.tip[..k];
            let gain = r_tip / dt / (1.0 + r_tip * self.tip_c / dt);
            let dz = dot_diff(tip, &self.qz[..k], &self.qz1[..k]);
            let dy = dot_diff(tip, &self.qy[..k], &self.qy1[..k]);
            let (gz, gy) = (-g * gain * dz, -g * gain * dy);
            for i in 0..k {
                self.qz[i] += self.b0[i] * gz * tip[i];
                self.uz1[i] += gz * tip[i];
                self.qy[i] += self.b0[i] * gy * tip[i];
                self.uy1[i] += gy * tip[i];
            }
            self.sums();
        }
    }

    /// Vibrating length now, m.
    #[inline]
    pub fn length(&self) -> f64 {
        self.len
    }

    /// Total modal mechanical energy, J (for sleep detection).
    pub fn energy(&self) -> f64 {
        let mut e = 0.0;
        for i in 0..self.k {
            let w2 = self.w0[i] * self.w0[i];
            let vz = self.velocity(i, self.qz[i], self.qz1[i]);
            let vy = self.velocity(i, self.qy[i], self.qy1[i]);
            e += vz * vz + vy * vy + w2 * (self.qz[i] * self.qz[i] + self.qy[i] * self.qy[i]);
        }
        0.25 * self.mu * self.len * e
    }

    /// Characteristic wave impedance `sqrt(T * mu)`, N s/m.
    #[inline]
    fn impedance(&self) -> f64 {
        (self.tension * self.mu).sqrt()
    }

    // --- Internals ---------------------------------------------------------

    #[inline]
    fn velocity(&self, i: usize, q: f64, q1: f64) -> f64 {
        if self.sn[i] > 1e-6 {
            -self.wd[i] * (q * self.cs[i] - q1) / self.sn[i]
        } else {
            (q - q1) / self.step_dt
        }
    }

    #[inline]
    fn previous(&self, i: usize, q: f64, v: f64) -> f64 {
        if self.sn[i] > 1e-6 {
            q * self.cs[i] + v * self.sn[i] / self.wd[i]
        } else {
            q - v * self.step_dt
        }
    }

    fn block(&mut self) {
        let bt = BLOCK as f64 * self.dt;
        if let Some(new_len) = self.finger.step_block(bt) {
            self.len = new_len;
            self.dirty_geom = true;
        }

        for d in self.touches.iter_mut() {
            if d.r != d.target {
                let step = d.rate * bt;
                d.r = if d.r < d.target {
                    (d.r + step).min(d.target)
                } else {
                    (d.r - step).max(d.target)
                };
                self.dirty_damp = true;
            }
        }
        self.plucks.retain(|p| !p.done());

        if self.desired_sub_steps() != self.sub_steps {
            self.dirty_geom = true;
        }

        if self.dirty_geom {
            self.retune();
        } else if self.dirty_damp {
            self.recompute();
        }
    }

    #[inline]
    fn desired_sub_steps(&self) -> usize {
        let f1 = (self.tension / self.mu).sqrt() / (2.0 * self.len);
        if self.bow.active && f1 > 600.0 {
            2
        } else {
            1
        }
    }

    /// Smooth length/sub-step change preserving modal phase & adiabatic invariant `E / omega`.
    fn retune(&mut self) {
        let k_old = self.k;
        for i in 0..k_old {
            self.vz[i] = self.velocity(i, self.qz[i], self.qz1[i]);
            self.vy[i] = self.velocity(i, self.qy[i], self.qy1[i]);
            self.lw[i] = self.len_at_last * self.w0[i];
        }
        self.tmp[..k_old].copy_from_slice(&self.wd[..k_old]);
        self.recompute_geom(true);
        let k = self.k;
        for i in 0..k.min(k_old) {
            let g = (self.lw[i] / (self.len * self.w0[i])).sqrt();
            let r = if self.tmp[i] > 0.0 && self.wd[i] > 0.0 {
                self.wd[i] / self.tmp[i]
            } else {
                1.0
            };
            let (qz, qy) = (g * self.qz[i], g * self.qy[i]);
            let (vz, vy) = (g * r * self.vz[i], g * r * self.vy[i]);
            self.qz[i] = qz;
            self.qy[i] = qy;
            self.qz1[i] = self.previous(i, qz, vz);
            self.qy1[i] = self.previous(i, qy, vy);
        }
        for i in k_old..k {
            self.clear_mode(i);
        }
        self.sums();
    }

    fn clear_mode(&mut self, i: usize) {
        self.qz[i] = 0.0;
        self.qz1[i] = 0.0;
        self.qy[i] = 0.0;
        self.qy1[i] = 0.0;
        self.uz1[i] = 0.0;
        self.uy1[i] = 0.0;
    }

    fn recompute(&mut self) {
        let geom = std::mem::take(&mut self.dirty_geom);
        self.recompute_geom(geom);
    }

    fn recompute_geom(&mut self, geom: bool) {
        self.dirty_geom = false;
        self.dirty_damp = false;
        self.len_at_last = self.len;
        self.sub_steps = self.desired_sub_steps();
        self.step_dt = self.dt / self.sub_steps as f64;

        let (l, t, mu, ei, dt) = (self.len, self.tension, self.mu, self.ei, self.step_dt);
        let sr_eff = 1.0 / dt;
        let f_max = (0.375 * sr_eff).min(36_000.0);

        let b = PI * PI * ei / (t * l * l);
        let wave_speed = (t / mu).sqrt();
        let f0 = wave_speed / (2.0 * l);
        let mut k = 0;
        while k < MAX_MODES {
            let n = (k + 1) as f64;
            if n * f0 * (1.0 + b * n * n).sqrt() > f_max {
                break;
            }
            k += 1;
        }
        self.k = k.max(1);
        let k = self.k;

        let mute = self.touches[Touch::Mute as usize];
        let bow = &self.bow;
        let hair = if bow.active && (bow.force > 0.0 || bow.spiccato.is_some()) {
            Some(0.25 * bow.params.hair_width.max(4e-4))
        } else {
            None
        };
        let p = self.p;
        for i in 0..k {
            let kap = (i + 1) as f64 * PI / l;
            let k2 = kap * kap;
            let w0 = ((t * k2 + ei * k2 * k2) / mu).sqrt();
            // Woodhouse 2012 eq. 4, the fingertip's loss, and the corner that hair on the string rounds
            let eta_base = (t * (p.eta_f + p.eta_a / w0) + ei * p.eta_b * k2) / (t + ei * k2);
            let eta_tip = self.finger.tip_loss_factor(w0, kap, l, wave_speed);
            let eta_bow = hair.map_or(0.0, |sb| {
                let ks = kap * sb;
                (0.004 + 0.9 * ks * ks).min(0.45)
            });
            let mut sigma = 0.5 * w0 * (eta_base + eta_tip + eta_bow);
            if self.extra_loss > 0.0 {
                const WC: f64 = 2.0 * PI * 600.0;
                let w2_s = w0 * w0;
                sigma += 0.5 * w0 * self.extra_loss * w2_s / (w2_s + WC * WC);
            }
            if mute.r > 0.0 {
                let avg = 0.5 * (1.0 - (2.0 * kap * mute.x).cos() * (-2.0 * k2 * mute.sw * mute.sw).exp());
                sigma += mute.r * avg / (mu * l);
            }
            self.kap[i] = kap;
            self.kap2[i] = k2;
            self.kap3[i] = kap * k2;
            self.w0[i] = w0;
            let w2 = w0 * w0;

            if sigma < w0 * (1.0 - 1e-9) {
                let wd = (w2 - sigma * sigma).sqrt();
                // High-precision unit step response using 2 transcendentals
                // (exp_m1 + sin_cos(0.5*wd*dt)) and exact double-angle identities.
                let one_minus_e1 = -(-sigma * dt).exp_m1();
                let r = 1.0 - one_minus_e1;
                let r2 = r * r;
                let one_minus_e2 = one_minus_e1 * (2.0 - one_minus_e1);
                let (sh, ch) = (0.5 * wd * dt).sin_cos();
                let s1 = 2.0 * sh * ch;
                let one_minus_c1 = 2.0 * sh * sh;
                let c1_cos = 1.0 - one_minus_c1;
                let s2 = 2.0 * s1 * c1_cos;
                let one_minus_c2 = 2.0 * s1 * s1;
                let step1 = (one_minus_e1 + r * one_minus_c1 - r * (sigma / wd) * s1) / w2;
                let step2 = (one_minus_e2 + r2 * one_minus_c2 - r2 * (sigma / wd) * s2) / w2;
                let a1 = 2.0 * r * c1_cos;
                self.wd[i] = wd;
                self.cs[i] = c1_cos;
                self.sn[i] = s1;
                self.a1[i] = a1;
                self.a2[i] = r2;
                self.lim[i] = 2.0 * r;
                self.b0[i] = step1;
                self.b1[i] = step2 - (1.0 + a1) * step1;
                self.da1[i] = -r * dt * s1 / wd * k2 / mu;

                if s1 > 1e-6 {
                    let c1_v = wd * (c1_cos / s1) - sigma;
                    let c2_v = -wd * r / s1;
                    // c1_v + c2_v = wd * (c1_cos - r) / s1 - sigma = wd * (one_minus_e1 - one_minus_c1) / s1 - sigma
                    let c1_plus_c2 = wd * (one_minus_e1 - one_minus_c1) / s1 - sigma;
                    self.c1[i] = c1_v;
                    self.c2[i] = c2_v;
                    self.dv[i] = -c1_plus_c2 / w2;
                    self.bv[i] = r * s1 / wd;
                } else {
                    self.c1[i] = 1.0 / dt;
                    self.c2[i] = -1.0 / dt;
                    self.dv[i] = 0.0;
                    self.bv[i] = step1 / dt;
                }
            } else {
                let root = (sigma * sigma - w2).max(1e-12 * w2).sqrt();
                let l2 = -sigma - root;
                let l1 = -w2 / (sigma + root);
                let (e1, e2) = ((l1 * dt).exp(), (l2 * dt).exp());
                let step = |tt: f64| {
                    (1.0 + (l2 * (l1 * tt).exp() - l1 * (l2 * tt).exp()) / (l1 - l2)) / w2
                };
                let a1 = e1 + e2;
                let b0 = step(dt);
                self.wd[i] = 0.0;
                self.cs[i] = 1.0;
                self.sn[i] = 0.0;
                self.a1[i] = a1;
                self.a2[i] = e1 * e2;
                self.lim[i] = a1.abs();
                self.b0[i] = b0;
                self.b1[i] = step(2.0 * dt) - (1.0 + a1) * b0;
                self.da1[i] = 0.0;
                self.c1[i] = 1.0 / dt;
                self.c2[i] = -1.0 / dt;
                self.dv[i] = 0.0;
                self.bv[i] = b0 / dt;
            }
        }

        // Harmonic finger projection & compliance (skip trig when harmonic touch is inactive)
        let h = self.touches[Touch::Harmonic as usize];
        let g = 2.0 / (mu * l);
        self.tip_c = 0.0;
        if h.r > 0.0 || h.target > 0.0 {
            for i in 0..k {
                let kap = self.kap[i];
                let p_i = (kap * h.x).sin() * (-0.5 * kap * kap * h.sw * h.sw).exp();
                self.tip[i] = p_i;
                self.tip_c += g * self.b0[i] * p_i * p_i;
            }
        }

        if geom {
            for pl in self.plucks.iter_mut() {
                pl.spec.x = pl.spec.x.min(l - 0.0005);
                pl.update_shape(&self.kap[..k]);
            }
        }

        self.bow.recompute_weights(&self.kap[..k], &self.bv[..k], g, l);
    }

    fn sums(&mut self) {
        self.take(self.state_sums());
    }

    /// Stretch and bridge-end slopes from the state's sums.
    #[inline(always)]
    fn take(&mut self, [s2, z1, z3, y1, y3]: [f64; 5]) {
        self.dtm = 0.25 * self.ea * s2;
        (self.sz1, self.sz3, self.sy1, self.sy3) = (z1, z3, y1, y3);
    }

    /// The state's sums in `LANES` interleaved parts, added pairwise, then the
    /// rest: the same bits as those that ride along in `Modes`.
    #[inline(always)]
    fn state_sums(&self) -> [f64; 5] {
        let k = self.k;
        let [kap, kap2, kap3, qz, qy] = [&self.kap, &self.kap2, &self.kap3, &self.qz, &self.qy].map(|v| cut(v, k));
        let mut acc = [[0.0; LANES]; 5];
        for i in 0..qz.0.len() {
            add_state(&mut acc, [&kap.0[i], &kap2.0[i], &kap3.0[i]], &qz.0[i], &qy.0[i]);
        }
        let mut r = pairwise(&acc).map(|x| [x]);
        for i in 0..qz.1.len() {
            add_state(&mut r, [&kap.1[i], &kap2.1[i], &kap3.1[i]], &qz.1[i], &qy.1[i]);
        }
        r.map(|x| x[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::metrics::{cents, helmholtz_metrics, heterodyne, partial_track, t60};
    use crate::strings::violin::VIOLIN_SCALE;
    use crate::strings::violin_dominant_strings;

    /// String `i` of the violin (0 = E5), a bow over it.
    fn string(i: usize, bow: BowParams, sr: f64) -> ModalString {
        let p = violin_dominant_strings()[i];
        ModalString::new(p, VIOLIN_SCALE, p.note, sr, bow, 0x42 + i as u32)
    }

    /// Hair without grain on a string that doesn't twist: the same every time.
    fn plain_bow() -> BowParams {
        BowParams { rosin_noise: 0.0, torsional_y: 0.0, ..BowParams::default() }
    }

    /// Partial `n`'s frequency, Hz.
    fn partial_hz(s: &ModalString, n: usize) -> f64 {
        s.wd[n - 1] / (2.0 * PI)
    }

    /// One sample on, the bridge held still: the string's sideways pull on it before.
    fn one(s: &mut ModalString) -> f64 {
        let f = s.bridge_force(0.0, 0.0).1;
        s.step(0.0, 0.0, 0.0);
        f
    }

    #[test]
    fn zoh_velocity_identity_holds_to_1e_12() {
        let strings = violin_dominant_strings();
        for &sr in &[44_100.0, 48_000.0, 96_000.0] {
            for phys in &strings {
                let s = ModalString::new(*phys, VIOLIN_SCALE, phys.note, sr, BowParams::default(), 0x101);
                for i in 0..s.k {
                    let (c1, dv, bv, b0) = (s.c1[i], s.dv[i], s.bv[i], s.b0[i]);
                    let err = (c1 * b0 + dv - bv).abs();
                    let rel = err / bv.abs().max(1e-18);
                    assert!(
                        rel < 1e-12 && err < 1e-12,
                        "sr={sr} note={} mode {i}: c1*b0+dv={:.15e}, bv={:.15e}, err={:.3e}, rel={:.3e}",
                        phys.note,
                        c1 * b0 + dv,
                        bv,
                        err,
                        rel
                    );
                }
            }
        }
    }

    #[test]
    fn helmholtz_steady_state_all_four_violin_strings() {
        let sr = 48_000.0;
        // (index, name, nominal_hz, F_b N) from RFC §3.1.4
        let cases = [
            (3usize, "G3", 196.00, 1.30),
            (2usize, "D4", 293.66, 0.90),
            (1usize, "A4", 440.00, 0.60),
            (0usize, "E5", 659.25, 0.65),
        ];
        let beta = 0.11;
        let vb = 0.25;
        let secs = 0.70;
        let n_samp = (secs * sr) as usize;

        for (idx, name, nom_hz, fb) in cases {
            let mut s = string(idx, plain_bow(), sr);
            s.bow_control(vb, fb, beta);

            let mut fy = Vec::with_capacity(n_samp);
            let mut stick = Vec::with_capacity(n_samp);
            for _ in 0..n_samp {
                fy.push(one(&mut s));
                stick.push(s.is_bow_sticking());
            }

            let m = helmholtz_metrics(&fy, &stick, sr, nom_hz, 0.35, 0.68)
                .unwrap_or_else(|| panic!("{name}: helmholtz_metrics returned None"));
            eprintln!(
                "Helmholtz {name}: stick={:.1}% f1={:.2}Hz ({:+.2}c) H1..H6={:.1?} max_err={:.2}dB",
                100.0 * m.stick_fraction,
                m.f1_hz,
                m.pitch_cents,
                m.harmonics_db,
                m.max_err_db
            );
            let c_ratio = s.bow.c_bow / (0.5 / s.impedance());
            eprintln!("  -> {name}: K={} c_bow/(0.5*Y0)={c_ratio:.3}", s.k);
            assert!(
                (0.84..=0.92).contains(&m.stick_fraction),
                "{name}: stick fraction {:.3} outside 0.84..=0.92",
                m.stick_fraction
            );
            assert!(
                m.pitch_cents.abs() <= 10.0,
                "{name}: pitch error {:+.2} c exceeds +-10 c",
                m.pitch_cents
            );
            assert!(
                m.max_err_db <= 1.5,
                "{name}: H1..H6 max error {:.2} dB exceeds 1.5 dB ({:.1?})",
                m.max_err_db,
                m.harmonics_db
            );
        }
    }

    #[test]
    fn schelleng_fmin_sweet_spot_fmax_on_a4() {
        let sr = 48_000.0;
        let beta = 0.11;
        let vb = 0.25;
        let n_samp = (0.65 * sr) as usize;

        let run = |fb: f64| {
            let mut s = string(1, plain_bow(), sr);
            s.bow_control(vb, fb, beta);
            let mut fy = Vec::with_capacity(n_samp);
            let mut stick = Vec::with_capacity(n_samp);
            for _ in 0..n_samp {
                fy.push(one(&mut s));
                stick.push(s.is_bow_sticking());
            }
            (fy, stick)
        };

        // 1. Below F_min: surface-sound / multiple-slip
        let (fy_lo, st_lo) = run(0.08);
        let stick_lo = st_lo[n_samp / 2..].iter().filter(|&&x| x).count() as f64 / (n_samp / 2) as f64;
        // 2. Sweet spot: clean Helmholtz
        let (fy_mid, st_mid) = run(0.55);
        let m_mid = helmholtz_metrics(&fy_mid, &st_mid, sr, 440.0, 0.32, 0.62).unwrap();
        // 3. Above F_max: raucous crunch / flattened pitch or harmonic collapse
        let (fy_hi, st_hi) = run(1.40);
        let m_hi = helmholtz_metrics(&fy_hi, &st_hi, sr, 440.0, 0.32, 0.62);

        eprintln!(
            "Schelleng A4: F_lo stick={:.1}% | F_mid stick={:.1}% err={:.2}dB pitch={:+.1}c | F_hi={:?}",
            100.0 * stick_lo,
            100.0 * m_mid.stick_fraction,
            m_mid.max_err_db,
            m_mid.pitch_cents,
            m_hi.map(|x| (x.stick_fraction, x.pitch_cents, x.max_err_db))
        );
        let _ = fy_lo;
        assert!(stick_lo < 0.78, "below F_min should multiple-slip (got stick={stick_lo:.3})");
        assert!(
            (0.84..=0.92).contains(&m_mid.stick_fraction) && m_mid.max_err_db <= 1.5 && m_mid.pitch_cents.abs() <= 10.0,
            "sweet spot failed Helmholtz gate: {m_mid:?}"
        );
        let raucous = match m_hi {
            None => true,
            Some(h) => h.max_err_db > 3.0 || h.pitch_cents < -12.0 || h.stick_fraction > 0.93 || h.stick_fraction < 0.75,
        };
        assert!(raucous, "above F_max should enter raucous/crunch regime: {m_hi:?}");
    }

    #[test]
    fn arco_pizz_arco_seamless_transition() {
        let sr = 48_000.0;
        let mut s = string(1, BowParams::default(), sr);

        // Phase 1: arco (0.0 .. 0.35 s)
        s.bow_control(0.25, 0.55, 0.11);
        let n1 = (0.35 * sr) as usize;
        let n2 = (0.25 * sr) as usize; // pizz (0.35 .. 0.60 s)
        let n3 = (0.35 * sr) as usize; // arco again (0.60 .. 0.95 s)
        let mut fy = Vec::with_capacity(n1 + n2 + n3);
        let mut stick = Vec::with_capacity(n1 + n2 + n3);

        for _ in 0..n1 {
            fy.push(one(&mut s));
            stick.push(s.is_bow_sticking());
        }

        // Phase 2: lift bow + pluck pizzicato on the SAME string
        s.lift_bow();
        s.pluck(PluckSpec::pizzicato(0.09, 0.8));
        let e_pizz_start = s.energy();
        let mut e_pizz_peak = e_pizz_start;
        for _ in 0..n2 {
            fy.push(one(&mut s));
            stick.push(s.is_bow_sticking());
            e_pizz_peak = e_pizz_peak.max(s.energy());
        }
        let e_pizz_end = s.energy();

        // Phase 3: re-engage bow
        s.bow_control(-0.25, 0.55, 0.11);
        for _ in 0..n3 {
            fy.push(one(&mut s));
            stick.push(s.is_bow_sticking());
        }

        assert!(fy.iter().all(|v| v.is_finite() && v.abs() < 50.0), "state diverged or spiked");
        assert!(e_pizz_peak > 1e-4 && e_pizz_end < e_pizz_peak, "pizzicato should excite and freely decay");
        // Verify arco re-locks cleanly in phase 3
        let m3 = helmholtz_metrics(&fy, &stick, sr, 440.0, 0.72, 0.94).expect("phase 3 re-lock failed");
        eprintln!(
            "arco->pizz->arco phase3: stick={:.1}% pitch={:+.2}c err={:.2}dB",
            100.0 * m3.stick_fraction,
            m3.pitch_cents,
            m3.max_err_db
        );
        assert!((0.83..=0.93).contains(&m3.stick_fraction));
        assert!(m3.pitch_cents.abs() <= 10.0);
        assert!(m3.max_err_db <= 2.0);
    }

    #[test]
    fn fretless_glissando_vibrato_tip_damping_and_harmonic() {
        let sr = 48_000.0;
        // 1. Click-free glissando D4 (0 st) -> A4 (+7 st) over 0.20 s
        let mut sg = string(2, BowParams::default(), sr);
        sg.bow_control(0.25, 0.80, 0.11);
        let mut gliss_fy = Vec::new();
        for i in 0..(0.60 * sr) as usize {
            if i == (0.20 * sr) as usize {
                sg.gliss_to(7.0, 0.20);
            }
            gliss_fy.push(one(&mut sg));
        }
        assert!(gliss_fy.iter().all(|v| v.is_finite() && v.abs() < 50.0));
        let (f_end, _) = partial_track(&gliss_fy, sr, 440.0, 0.06, 0.45, 0.58).expect("gliss end pitch");
        assert!(cents(f_end, 440.0).abs() < 15.0, "gliss landed at {f_end:.2} Hz instead of ~440 Hz");

        // 2. Symmetric vibrato on stopped D4+7 (= A4) vs zero vibrato on open A4
        let mut sv = string(2, BowParams::default(), sr);
        sv.set_fretless_pos(7.0);
        sv.set_vibrato(0.35, 5.8);
        let mut f_min = f64::INFINITY;
        let mut f_max = f64::NEG_INFINITY;
        for _ in 0..(0.30 * sr) as usize {
            one(&mut sv);
            let f1 = partial_hz(&sv, 1);
            f_min = f_min.min(f1);
            f_max = f_max.max(f1);
        }
        let down_c = cents(f_min, 440.0);
        let up_c = cents(f_max, 440.0);
        assert!(
            (-42.0..-28.0).contains(&down_c) && (28.0..42.0).contains(&up_c),
            "expected symmetric +-35 c vibrato, got ({down_c:+.1}, {up_c:+.1}) c"
        );
        // Open string must NOT vibrate
        let mut s_open = string(1, BowParams::default(), sr);
        s_open.set_vibrato(0.35, 5.8);
        let f_open_0 = partial_hz(&s_open, 1);
        for _ in 0..(0.25 * sr) as usize {
            one(&mut s_open);
            assert!((partial_hz(&s_open, 1) - f_open_0).abs() < 1e-6);
        }

        // 3. Fingertip HF damping: stopped D4+7 (440 Hz) has shorter 4 kHz T60 than open A4 (440 Hz)
        let measure_4k_t60 = |mut st: ModalString| {
            st.pluck(PluckSpec { x: 0.04, force: 2.0, angle: 0.2, width: 0.002, t_stick: 0.0005, t_release: 0.0004 });
            let n = (0.70 * sr) as usize;
            let mut sig = Vec::with_capacity(n);
            for _ in 0..n {
                sig.push(one(&mut st));
            }
            let f9 = partial_hz(&st, 9); // ~3960 Hz
            t60(&sig, sr, f9, 0.02, 0.65).expect("the 9th partial's fade")
        };
        let open_a4 = string(1, BowParams::default(), sr);
        let mut stopped_a4 = string(2, BowParams::default(), sr);
        stopped_a4.set_fretless_pos(7.0);
        let t60_open = measure_4k_t60(open_a4);
        let t60_stop = measure_4k_t60(stopped_a4);
        eprintln!("4 kHz T60: open A4={t60_open:.3}s, stopped D4+7={t60_stop:.3}s");
        assert!(
            t60_stop < 0.85 * t60_open,
            "stopped fingertip 4kHz T60 ({t60_stop:.3}s) should be >=15% shorter than open ({t60_open:.3}s)"
        );

        // 4. Natural 2nd harmonic (flageolet) on A4 -> sounds at 880 Hz (octave), fundamental suppressed
        let mut sh = string(1, BowParams::default(), sr);
        sh.set_harmonic(2);
        sh.pluck(PluckSpec { x: 0.06, force: 2.5, angle: 0.2, width: 0.004, t_stick: 0.001, t_release: 0.0006 });
        let n = (0.40 * sr) as usize;
        let mut sig = Vec::with_capacity(n);
        for _ in 0..n {
            sig.push(one(&mut sh));
        }
        let a1 = heterodyne(&sig, sr, 440.0, (0.15 * sr) as usize, (0.15 * sr) as usize).1;
        let a2 = heterodyne(&sig, sr, 880.0, (0.15 * sr) as usize, (0.15 * sr) as usize).1;
        assert!(a2 > 10.0 * a1, "2nd harmonic should dominate fundamental: a2={a2:.4}, a1={a1:.4}");
    }

    #[test]
    fn bowed_high_position_enables_2x_substep_and_stays_accurate() {
        let sr = 48_000.0;
        let mut s = string(0, BowParams::default(), sr);
        s.set_fretless_pos(9.0); // C#6 (~1108.7 Hz)
        s.bow_control(0.25, 0.65, 0.11);
        for _ in 0..64 {
            one(&mut s);
        }
        assert_eq!(s.sub_steps, 2, "a bowed string this high takes two steps a sample");
    }

    #[test]
    fn tacet_violin_invariants_bow_reversal_continuous_vib_and_beta() {
        let sr = 48_000.0;
        let mut s = string(2, BowParams::default(), sr);

        // 1. Continuous vibrato phase across slurred pitch changes (no phase reset!)
        s.set_fretless_pos(2.0); // E4
        s.set_vibrato(0.30, 5.8);
        for _ in 0..(0.12 * sr) as usize {
            one(&mut s);
        }
        let ph_before = s.finger.vib_phase;
        assert!(ph_before > 0.05, "vibrato phase should have advanced");
        s.set_fretless_pos(7.0); // slurred jump to A4
        let ph_after = s.finger.vib_phase;
        assert!((ph_after - ph_before).abs() < 1e-12, "vibrato phase reset on slur!");

        // 2. Contact point beta stays relative to current speaking length L_curr
        s.bow_control(0.25, 0.75, 0.11);
        one(&mut s);
        assert!((s.bow.cached_len - s.length()).abs() < 1e-9);

        // 3. Signed bow velocity crossing zero with constant independent pressure
        let n_rev = (0.30 * sr) as usize;
        let mut fy = Vec::with_capacity(n_rev);
        for i in 0..n_rev {
            let u = i as f64 / n_rev as f64;
            let vel = 0.25 * (1.0 - 2.0 * u); // smoothly crosses 0.0 -> -0.25
            s.bow_control(vel, 0.75, 0.11);
            fy.push(one(&mut s));
        }
        assert!(fy.iter().all(|v| v.is_finite() && v.abs() < 40.0), "bow reversal spiked");

        // 4. A slide arrives when it should
        s.gliss_to(9.0, 0.15);
        for _ in 0..(0.20 * sr) as usize {
            one(&mut s);
        }
        assert!((s.finger.effective_pos - 9.0).abs() < 0.35);
    }

    #[test]
    fn extra_loss_shortens_upper_partials_without_retuning() {
        let phys = violin_dominant_strings()[3]; // G3 wound
        let mut s = ModalString::new(phys, 0.648, 40.0, 48_000.0, BowParams::default(), 1);
        let before = s.a2.clone();
        let frequencies = s.w0.clone();
        s.set_loss(1.0);
        s.recompute();
        let extra = |i: usize| (before[i] / s.a2[i]).ln() / (2.0 * s.dt);
        assert!(extra(0) > 0.0 && extra(0) < 0.05);
        assert!(extra(11) > 8.0);
        assert_eq!(s.w0, frequencies);
        s.set_loss(0.0);
        s.recompute();
        assert_eq!(s.a2, before);
    }
}
