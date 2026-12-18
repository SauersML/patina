// src/strings/string.rs
//
// Unified dual-polarization exact-ZOH modal string core (`ModalString`).
//
// Supports:
//   - Plucks (flesh/nail/plectrum + optional wound-ridge scrape)
//   - Bowed Helmholtz stick-slip (exact analytical ZOH velocity recovery +
//     closed-form quadratic Stribeck solve, zero Newton iterations, zero
//     overhead when unbowed)
//   - Nonlinear Hunt-Crossley / Stulov hammer strikes with clean rebound
//   - Concrete `StopModel::{Fretted, Fretless, Open}` (discrete frets + buzz,
//     continuous glissando/vibrato + fingertip HF loss, open + felt damper)
//   - Kirchhoff-Carrier tension modulation and dual-polarization bridge coupling
//   - Sample-rate-invariant `f_top_bow = (0.375 * sr).min(36_000.0)` and optional
//     2x local sub-stepping for bowed high positions (`f1 > 1000 Hz`)

use super::excite::{
    BowContact, BowParams, Damper, Finger, Hammer, HammerSpec, Pluck, PluckSpec, SpiccatoEnv,
    Touch, RAMP_S, SLIDE_CLICK_N,
};
use super::stop::{Fingerboard, Fretboard, OpenDamper, StopModel};
use super::{
    clamp_sym, dot2, dot_diff, midi_to_hz, pairwise, pairwise4, solve_tension, FretMove, Neck,
    StringPhys, LANES,
};
use std::f64::consts::PI;

/// Mode count cap.
pub const MAX_MODES: usize = 256;

/// Default upper frequency limit for plucked strings, Hz.
const F_TOP: f64 = 18_000.0;

/// Block-rate update stride (slides, glissandos, vibrato, damping ramps), samples.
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
    /// The bow's weight on each mode and what makes a velocity of it; empty without a bow.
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
        let w: &[f64] = $w;
        let w = cut(w, w.len().min($k));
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

/// Unified dual-polarization exact-ZOH modal string.
pub struct ModalString {
    p: StringPhys,
    stop: StopModel,
    /// Host sample period, s.
    dt: f64,
    /// Internal sub-steps per host sample (`1` normally, `2` when bowed with `f1 > 1000 Hz`).
    sub_steps: usize,
    /// Effective step size `dt / sub_steps`, s.
    step_dt: f64,
    mu: f64,
    ei: f64,
    ea: f64,
    /// Tension at open pitch, N.
    t0: f64,
    /// Current static tension (bends / behind-fret pressure included), N.
    tension: f64,
    /// External bend offset in semitones (guitar-style pitch bend).
    bend_semis: f64,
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

    // Scratch buffers for retune / rebase
    vz: Vec<f64>,
    vy: Vec<f64>,
    lw: Vec<f64>,
    tmp: Vec<f64>,

    // Excitations & damping touches
    touches: [Damper; 4],
    plucks: Vec<Pluck>,
    bow: Option<BowContact>,
    bow_was_engaged: bool,
    hammers: Vec<Hammer>,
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
    prev_wz: f64,
    prev_wy: f64,

    tick: u32,
    dirty_geom: bool,
    dirty_damp: bool,
    len_at_last: f64,

}

impl ModalString {
    /// Construct a `ModalString` with any [`StopModel`].
    pub fn new(p: StringPhys, stop: StopModel, open_midi: f32, sr: f64) -> Self {
        let scale = stop.scale();
        let ei = p.ei();
        let f1 = midi_to_hz(open_midi as f64);
        let t0 = solve_tension(p.mu, ei, scale, f1);
        let dt = 1.0 / sr;
        let z = || vec![0.0; MAX_MODES];
        let end = (0..MAX_MODES).map(|i| 2.0 / ((i + 1) as f64 * PI)).collect();

        let mut s = ModalString {
            p,
            stop,
            dt,
            sub_steps: 1,
            step_dt: dt,
            mu: p.mu,
            ei,
            ea: p.ea(),
            t0,
            tension: t0,
            bend_semis: 0.0,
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
            touches: [Damper::default(); 4],
            plucks: Vec::with_capacity(4),
            bow: None,
            bow_was_engaged: false,
            hammers: Vec::with_capacity(2),
            extra_loss: 0.0,
            tip: vec![0.0; MAX_MODES],
            tip_c: 0.0,
            dtm: 0.0,
            sz1: 0.0,
            sz3: 0.0,
            sy1: 0.0,
            sy3: 0.0,
            prev_wz: 0.0,
            prev_wy: 0.0,
            tick: 0,
            dirty_geom: false,
            dirty_damp: false,
            len_at_last: scale,
        };
        s.recompute();
        s
    }

    /// Construct a fretted string (guitar/mandolin/banjo; bit-exact compatible with `GString`).
    pub fn new_fretted(
        p: StringPhys,
        neck: Neck,
        open_midi: f32,
        sr: f64,
        index: usize,
        num_strings: usize,
    ) -> Self {
        let fb = Fretboard::new(neck, index, num_strings, MAX_MODES);
        Self::new(p, StopModel::Fretted(fb), open_midi, sr)
    }

    /// Construct a fretless string (violin/viola/cello/contrabass).
    pub fn new_fretless(p: StringPhys, scale: f64, open_midi: f32, sr: f64) -> Self {
        Self::new(p, StopModel::Fretless(Fingerboard::new(scale)), open_midi, sr)
    }

    /// Construct an open string with optional felt damper (harp/piano/sympathetic).
    pub fn new_open(p: StringPhys, scale: f64, open_midi: f32, sr: f64) -> Self {
        Self::new(p, StopModel::Open(OpenDamper::new(scale)), open_midi, sr)
    }

    // --- Stop / Fretting / Fretless / Open controls ------------------------

    /// Access the underlying [`StopModel`].
    pub fn stop_model(&self) -> &StopModel {
        &self.stop
    }

    /// Mutably access the underlying [`StopModel`].
    pub fn stop_model_mut(&mut self) -> &mut StopModel {
        &mut self.stop
    }

    /// Fretted string: move the fretting hand to `fret` (0 open, fractional ok, <0 muted).
    pub fn set_fret(&mut self, fret: f32, how: FretMove) {
        let (scale, old_len, new_len, unmute) = match &mut self.stop {
            StopModel::Fretted(fb) => {
                fb.slide = None;
                if fret < 0.0 {
                    fb.fret = fret;
                    fb.muted = true;
                    let x = (fb.neck.scale * 2f64.powf(-3.0 / 12.0)).min(0.9 * self.len);
                    let z = (self.tension * self.mu).sqrt();
                    self.touch(Touch::Mute, x, 0.03, 3.0 * z);
                    return;
                }
                let unmute = fb.muted;
                fb.muted = false;
                fb.fret = fret;
                fb.fret_pos = fret as f64;
                let new_len = fb.neck.scale * 2f64.powf(-fret as f64 / 12.0);
                (fb.neck.scale, self.len, new_len, unmute)
            }
            StopModel::Fretless(_) => {
                self.set_fretless_pos(fret.max(0.0) as f64);
                return;
            }
            StopModel::Open(_) => return,
        };
        let _ = scale;
        if unmute {
            self.untouch(Touch::Mute);
        }
        if (new_len - old_len).abs() < 1e-9 {
            return;
        }
        self.rebase(new_len);
        let force_scale = match how {
            FretMove::HammerForce(x) | FretMove::PullForce(x) => x.clamp(0.0, 2.0) as f64,
            _ => 1.0,
        };
        if force_scale == 0.0 {
            return;
        }
        match how {
            FretMove::Place => {}
            FretMove::Hammer | FretMove::HammerForce(_) => {
                self.pluck(Finger::hammer_on(new_len, force_scale));
            }
            FretMove::Pull | FretMove::PullForce(_) => {
                if new_len > old_len {
                    self.pluck(Finger::pull_off(old_len, force_scale));
                }
            }
        }
    }

    /// Fretted string: slide to `fret` over `secs` seconds.
    pub fn slide_to(&mut self, fret: f32, secs: f64) {
        let mut unmute = false;
        let mut immediate_len = None;
        match &mut self.stop {
            StopModel::Fretted(fb) => {
                if fb.muted {
                    fb.muted = false;
                    unmute = true;
                }
                if secs <= BLOCK as f64 * self.dt {
                    fb.fret = fret;
                    fb.fret_pos = fret.max(0.0) as f64;
                    immediate_len = Some(fb.neck.scale * 2f64.powf(-fb.fret_pos / 12.0));
                } else {
                    fb.fret = fret;
                    fb.slide = Some(super::stop::Slide {
                        from: fb.fret_pos,
                        to: fret.max(0.0) as f64,
                        t: 0.0,
                        secs,
                    });
                }
            }
            StopModel::Fretless(_) => {
                self.gliss_to(fret.max(0.0) as f64, secs);
                return;
            }
            StopModel::Open(_) => return,
        }
        if unmute {
            self.untouch(Touch::Mute);
        }
        if let Some(new_len) = immediate_len {
            self.len = new_len;
            self.dirty_geom = true;
            self.retune();
        }
    }

    /// Fretless string: set continuous stopping position in semitones above open
    /// (`0.0` = open string). Uses smooth adiabatic `retune()` (zero clicks).
    pub fn set_fretless_pos(&mut self, semitones: f64) {
        let new_len = match &mut self.stop {
            StopModel::Fretless(fb) => fb.set_pos(semitones),
            _ => return,
        };
        if (new_len - self.len).abs() > 1e-9 || true {
            self.len = new_len;
            self.dirty_geom = true;
            self.dirty_damp = true;
            self.retune();
        }
    }

    /// Fretless string: smooth click-free glissando to `semitones` over `secs`.
    pub fn gliss_to(&mut self, semitones: f64, secs: f64) {
        let immediate = match &mut self.stop {
            StopModel::Fretless(fb) => {
                if secs <= BLOCK as f64 * self.dt {
                    Some(fb.set_pos(semitones))
                } else {
                    fb.gliss_to(semitones, secs);
                    None
                }
            }
            _ => None,
        };
        if let Some(new_len) = immediate {
            self.len = new_len;
            self.dirty_geom = true;
            self.retune();
        }
    }

    /// Fretless string: configure symmetric finger-roll vibrato (`depth` semitones, `rate` Hz).
    pub fn set_vibrato(&mut self, depth: f64, rate: f64) {
        if let StopModel::Fretless(fb) = &mut self.stop {
            fb.set_vibrato(depth, rate);
        }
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

    /// Open string: engage or release the harp/piano felt damper.
    pub fn set_open_damper(&mut self, engaged: bool) {
        let z0 = self.impedance();
        let params = match &mut self.stop {
            StopModel::Open(od) => {
                od.damper_engaged = engaged;
                Some(od.damper_touch(z0))
            }
            _ => None,
        };
        if let Some((x, width, r)) = params {
            if r > 0.0 {
                self.touch(Touch::Mute, x, width, r);
            } else {
                self.untouch(Touch::Mute);
            }
        }
    }

    /// Raise tension so pitch is `semis` sharp (guitar bends/vibrato).
    pub fn set_bend(&mut self, semis: f64) {
        self.bend_semis = semis;
        let total = semis + self.stop.behind_fret_semis();
        let t = self.t0 * 2f64.powf(total / 6.0);
        if (t - self.tension).abs() > 1e-12 * self.t0 {
            self.tension = t;
            self.dirty_geom = true;
        }
    }

    /// Set behind-fret pressure pitch rise (semitones) on a fretted string.
    pub fn set_behind_fret_semis(&mut self, semis: f64) {
        if let StopModel::Fretted(fb) = &mut self.stop {
            fb.behind_fret_semis = semis.clamp(0.0, 1.0);
        }
        self.set_bend(self.bend_semis);
    }

    /// Setup action scale on a fretted string (`gtr_action`).
    pub fn set_action(&mut self, scale: f64) {
        if let StopModel::Fretted(fb) = &mut self.stop {
            fb.action = scale.max(0.0);
            self.dirty_damp = true;
        }
    }

    // --- Excitation controls (Pluck, Bow, Hammer, Touch) -------------------

    /// Start a pluck on the string.
    /// Extra internal dissipation, independent of palm or finger contact.
    /// The loss factor rolls into its plateau over the upper partials (600 Hz shelf).
    pub fn set_loss(&mut self, amount: f64) {
        let loss = 0.004 * amount.clamp(0.0, 1.0);
        if loss != self.extra_loss {
            self.extra_loss = loss;
            self.dirty_damp = true;
        }
    }

    pub fn pluck(&mut self, mut spec: PluckSpec) {
        assert!(
            spec.x > 0.0 && spec.x < self.len,
            "pluck at {} m on a {} m string",
            spec.x,
            self.len
        );
        spec.t_stick = spec.t_stick.max(2.0 * self.dt);
        spec.t_release = spec.t_release.max(self.dt);
        let pl = Pluck::new(spec, &self.kap[..self.k], MAX_MODES, &self.p);
        let mut update_frets = false;
        if let StopModel::Fretted(fb) = &mut self.stop {
            if (spec.x - fb.pluck_x).abs() > 0.005 {
                fb.pluck_x = spec.x;
                update_frets = true;
            }
        }
        self.plucks.push(pl);
        if update_frets {
            self.update_frets_under();
        }
    }

    /// Attach or reconfigure a [`BowContact`] on this string.
    pub fn attach_bow(&mut self, params: BowParams, seed: u32) {
        let was_none = self.bow.is_none();
        let mut bc = BowContact::new(params, MAX_MODES, seed);
        let g = 2.0 / (self.mu * self.len);
        bc.recompute_weights(&self.kap[..self.k], &self.bv[..self.k], g, self.len);
        self.bow = Some(bc);
        if was_none {
            // Recompute mode set under sample-rate-invariant f_top_bow
            self.dirty_geom = true;
            self.retune();
        }
    }

    /// Remove the bow completely (restoring zero-overhead unbowed fast path).
    pub fn detach_bow(&mut self) {
        if self.bow.is_some() {
            self.bow = None;
            self.bow_was_engaged = false;
            if self.sub_steps != 1 {
                self.dirty_geom = true;
                self.retune();
            }
        }
    }

    /// Set bow velocity `vel` (m/s), normal force `force` (N), and relative contact
    /// point `beta = x_b / L`. Attaches a default [`BowContact`] if none exists.
    pub fn bow_control(&mut self, vel: f64, force: f64, beta: f64) {
        if self.bow.is_none() {
            self.attach_bow(BowParams::default(), 0x1234_5678);
        }
        let mut active_changed = false;
        if let Some(b) = &mut self.bow {
            let new_active = force > 0.0;
            active_changed = new_active != b.active;
            b.active = new_active;
            b.vel = vel;
            b.force = force.max(0.0);
            b.beta = beta.clamp(0.02, 0.48);
            b.spiccato = None;
        }
        if active_changed {
            self.dirty_damp = true;
            if self.desired_sub_steps() != self.sub_steps {
                self.dirty_geom = true;
                self.retune();
            } else {
                self.recompute();
            }
        }
    }

    /// Independently update signed bow velocity `vel` (m/s; may cross 0 under load).
    pub fn set_bow_vel(&mut self, vel: f64) {
        if let Some(b) = &mut self.bow {
            b.vel = vel;
        }
    }

    /// Independently update bow normal force `force` (N; `0.0` = lifted).
    pub fn set_bow_force(&mut self, force: f64) {
        let mut active_changed = false;
        if let Some(b) = &mut self.bow {
            b.force = force.max(0.0);
            let new_active = b.force > 0.0;
            active_changed = new_active != b.active;
            b.active = new_active;
            b.spiccato = None;
        }
        if active_changed {
            self.dirty_damp = true;
        }
    }

    /// Independently update bow contact point `beta = x_b / L_curr` (fraction of current speaking length).
    pub fn set_bow_beta(&mut self, beta: f64) {
        if let Some(b) = &mut self.bow {
            b.beta = beta.clamp(0.02, 0.48);
        }
    }

    /// Update effective bow-hair ribbon width in meters (flat wide hair sul tasto,
    /// tilted narrow edge sul ponticello); refreshes corner-rounding damping when changed.
    pub fn set_bow_hair_width(&mut self, width: f64) {
        let w = width.clamp(0.0018, 0.012);
        if let Some(b) = &mut self.bow {
            if (b.params.hair_width - w).abs() > 2e-4 {
                b.params.hair_width = w;
                self.dirty_damp = true;
            }
        }
    }

    /// Smoothly retune the open-string reference pitch in place (preserving string ID and state).
    pub fn retune_open(&mut self, open_midi: f32) {
        let f1 = midi_to_hz(open_midi as f64);
        let new_t0 = solve_tension(self.mu, self.ei, self.stop.scale(), f1);
        if new_t0 > 0.0 {
            self.t0 = new_t0;
            let total = self.bend_semis + self.stop.behind_fret_semis();
            self.tension = self.t0 * 2f64.powf(total / 6.0);
            self.dirty_geom = true;
            self.retune();
        }
    }

    /// Fretless glissando with explicit arrival time `arrive_s` given current time `now_s`.
    pub fn gliss_to_at(&mut self, semitones: f64, now_s: f64, arrive_s: f64) {
        self.gliss_to(semitones, (arrive_s - now_s).max(0.0));
    }

    /// Lift the bow off the string cleanly (allows seamless `arco -> pizz`).
    pub fn lift_bow(&mut self) {
        let mut was_active = false;
        if let Some(b) = &mut self.bow {
            was_active = b.active;
            b.active = false;
            b.force = 0.0;
            b.spiccato = None;
            b.reset_contact_state();
        }
        self.bow_was_engaged = false;
        if was_active {
            self.dirty_damp = true;
            if self.desired_sub_steps() != self.sub_steps {
                self.dirty_geom = true;
                self.retune();
            } else {
                self.recompute();
            }
        }
    }

    /// Trigger a bouncing spiccato / martelé bow stroke.
    pub fn trigger_spiccato(&mut self, vel: f64, peak_force: f64, beta: f64, duration: f64) {
        if self.bow.is_none() {
            self.attach_bow(BowParams::default(), 0x591c_ca70);
        }
        if let Some(b) = &mut self.bow {
            b.active = true;
            b.vel = vel;
            b.force = peak_force.max(0.0);
            b.beta = beta.clamp(0.02, 0.48);
            b.spiccato = Some(SpiccatoEnv::new(duration, peak_force));
        }
    }

    /// Access the bow contact state, if attached.
    pub fn bow(&self) -> Option<&BowContact> {
        self.bow.as_ref()
    }

    /// Mutably access the bow contact state, if attached.
    pub fn bow_mut(&mut self) -> Option<&mut BowContact> {
        self.bow.as_mut()
    }

    /// Whether the bow was sticking in the most recent sample (`false` if unbowed).
    #[inline]
    pub fn is_bow_sticking(&self) -> bool {
        self.bow.as_ref().is_some_and(|b| b.is_sticking())
    }

    /// Strike the string with a nonlinear Hunt-Crossley / Stulov hammer or mallet.
    pub fn strike_hammer(&mut self, spec: HammerSpec) {
        assert!(
            spec.x > 0.0 && spec.x < self.len,
            "hammer strike at {} m on a {} m string",
            spec.x,
            self.len
        );
        let g = 2.0 / (self.mu * self.len);
        let h = Hammer::new(spec, &self.kap[..self.k], &self.b0[..self.k], g, MAX_MODES);
        self.hammers.push(h);
    }

    /// Number of active hammers currently in flight/contact.
    pub fn active_hammers(&self) -> usize {
        self.hammers.len()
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

    /// Remove a touch immediately (no ramp).
    pub fn lift_now(&mut self, who: Touch) {
        let d = &mut self.touches[who as usize];
        if d.target != 0.0 || d.r != 0.0 {
            d.target = 0.0;
            d.r = 0.0;
            d.rate = 0.0;
            self.dirty_damp = true;
        }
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

    /// Advance the string by one host sample under bridge displacement `(wz, wy)`
    /// and bridge acceleration `(az, ay)`.
    pub fn step(&mut self, wz: f64, wy: f64, az: f64, ay: f64) {
        // Contact follows the pluck, not the phase of the control block.
        // A pick/nail force can let go in ~4 samples; keep its damper in
        // sync, including the first zero after release, with no recompute
        // during the constant hold plateau.
        let mut changed = false;
        for p in &mut self.plucks {
            if p.spec.r_contact > 0.0 {
                let r = p.contact();
                if r != p.resistance {
                    p.resistance = r;
                    changed = true;
                }
            }
        }
        if self.tick % BLOCK == 0 {
            self.dirty_damp |= changed;
            self.block();
        } else if changed && !self.dirty_geom {
            self.recompute();
        }
        self.tick = self.tick.wrapping_add(1);

        let v_bridge_z = (wz - self.prev_wz) / self.dt;
        let v_bridge_y = (wy - self.prev_wy) / self.dt;
        self.prev_wz = wz;
        self.prev_wy = wy;

        if self.sub_steps == 1 {
            self.step_sub(wz, wy, az, ay, v_bridge_z, v_bridge_y);
        } else {
            for _ in 0..self.sub_steps {
                self.step_sub(wz, wy, az, ay, v_bridge_z, v_bridge_y);
            }
        }
    }

    /// One inner ZOH step of duration `self.step_dt`.
    #[inline(always)]
    fn step_sub(&mut self, wz: f64, wy: f64, az: f64, ay: f64, v_bridge_z: f64, v_bridge_y: f64) {
        let k = self.k;
        let g = 2.0 / (self.mu * self.len);
        let dt = self.step_dt;
        let _ = wy;

        // Check spiccato normal drop impact (if active)
        let spiccato_z = if let Some(b) = &self.bow {
            b.spiccato.map_or(0.0, |sp| sp.z_impact())
        } else {
            0.0
        };

        // 1. Explicit external forcing: bridge acceleration + plucks (+ optional scrape & spiccato z impact)
        let has_pluck_force = self.plucks.iter().any(|p| p.force() != 0.0);
        let forced = has_pluck_force || spiccato_z != 0.0;
        if forced {
            let (uz, uy, end) = (&mut self.uz[..k], &mut self.uy[..k], &self.end[..k]);
            for i in 0..k {
                uz[i] = -az * end[i];
                uy[i] = -ay * end[i];
            }
            for p in self.plucks.iter_mut() {
                let f = p.force();
                if f != 0.0 {
                    let scrape = p.scrape_force();
                    let (s, c) = p.spec.angle.sin_cos();
                    let (fz, fy) = (g * f * s, g * (f * c + scrape));
                    let sh = &p.shape[..k];
                    for i in 0..k {
                        uz[i] += fz * sh[i];
                        uy[i] += fy * sh[i];
                    }
                }
            }
            if spiccato_z != 0.0 {
                if let Some(b) = &self.bow {
                    // Normal bow drop pushes string toward body (-z)
                    let fz = -g * spiccato_z;
                    let w = &b.w[..k];
                    for i in 0..k {
                        uz[i] += fz * w[i];
                    }
                }
            }
        }
        for p in self.plucks.iter_mut() {
            p.t += dt;
        }

        // How hard the bow presses in this step, and its weights if it moved
        let mut fb_eff = 0.0;
        let (mut sin_a, mut cos_a) = (0.0f64, 1.0f64);
        if let Some(bow) = &mut self.bow {
            if let Some(sp) = &mut bow.spiccato {
                fb_eff = sp.force();
                sp.t += dt;
                if sp.done() {
                    bow.spiccato = None;
                    bow.active = false;
                    bow.force = 0.0;
                }
            } else if bow.active {
                fb_eff = bow.force;
            }
            if fb_eff > 0.0 {
                if bow.weights_dirty(self.len, k) {
                    bow.recompute_weights(&self.kap[..k], &self.bv[..k], g, self.len);
                }
                (sin_a, cos_a) = bow.params.angle.sin_cos();
            }
        }
        let level = fb_eff > 0.0 && sin_a.abs() < 1e-12;

        // 2. Exact 2-step ZOH modal update. What a later pass over the modes would
        //    read again rides along: the velocity under the bow, or, where nothing
        //    else pushes the string any more, the new state's sums.
        let free = fb_eff <= 0.0 && self.hammers.is_empty();
        let mut v_bow = 0.0;
        let mut sums = None;
        {
            let (mut groups, mut rest) = modes!(self, k, self.bow.as_ref().map_or(&[], |b| b.w.as_slice()));
            let (mut v, mut acc) = ([0.0; LANES], [[0.0; LANES]; 5]);
            let (dtm, a) = (self.dtm, (az, ay));
            if forced {
                groups.turn::<true, false, false>(dtm, a, &mut v, &mut acc);
                rest.turn::<true, false, false>(dtm, a, &mut [0.0], &mut [[0.0]; 5]);
            } else if level {
                groups.turn::<false, true, false>(dtm, a, &mut v, &mut acc);
                // (the rest goes on from the groups' sum: the order decides the last bit)
                let mut v = [pairwise4(&v)];
                rest.turn::<false, true, false>(dtm, a, &mut v, &mut [[0.0]; 5]);
                v_bow = v[0];
            } else if free {
                groups.turn::<false, false, true>(dtm, a, &mut v, &mut acc);
                let mut r = pairwise(&acc).map(|x| [x]);
                rest.turn::<false, false, true>(dtm, a, &mut [0.0], &mut r);
                sums = Some(r.map(|x| x[0]));
            } else {
                groups.turn::<false, false, false>(dtm, a, &mut v, &mut acc);
                rest.turn::<false, false, false>(dtm, a, &mut [0.0], &mut [[0.0]; 5]);
            }
        }

        // 3. Optional implicit bowed Helmholtz stick-slip (single predicted branch:
        //    zero overhead when unbowed)
        if let Some(bow) = &mut self.bow {
            if fb_eff > 0.0 {
                let (c1, c2, dv) = (&self.c1[..k], &self.c2[..k], &self.dv[..k]);
                let (qy, qy1, uy1) = (&mut self.qy[..k], &self.qy1[..k], &mut self.uy1[..k]);

                // Exact analytical ZOH trial end-of-step velocity at bow contact (4-lane SIMD)
                let whole = k - k % LANES;
                let mut acc = [0.0f64; LANES];
                if level {
                    let mut vs = if forced {
                        let w = &bow.w[..k];
                        for c in (0..whole).step_by(LANES) {
                            for l in 0..LANES {
                                let i = c + l;
                                acc[l] += w[i] * (c1[i] * qy[i] + c2[i] * qy1[i] + dv[i] * uy1[i]);
                            }
                        }
                        let mut v = pairwise4(&acc);
                        for i in whole..k {
                            v += w[i] * (c1[i] * qy[i] + c2[i] * qy1[i] + dv[i] * uy1[i]);
                        }
                        v
                    } else {
                        v_bow
                    };
                    vs = cos_a * (vs + v_bridge_y * (1.0 - bow.beta));

                    // Seamless engagement (e.g. pizz -> arco): seed v_prev from actual string velocity
                    if !self.bow_was_engaged {
                        bow.v_prev = vs;
                        bow.v_tor = 0.0;
                        bow.f_tor_lp = 0.0;
                        self.bow_was_engaged = true;
                    }

                    let v_mid_star = vs;
                    let z0 = (self.tension * self.mu).sqrt();
                    let (f_fric, _) = bow.solve_stick_slip(v_mid_star, fb_eff, z0, dt);

                    // (a hammer moves the string once more: its sums come after)
                    let (mut groups, mut rest) = modes!(self, k, &bow.w);
                    let (u, mut acc) = (g * f_fric * cos_a, [[0.0; LANES]; 5]);
                    groups.rub(u, &mut acc);
                    let mut r = pairwise(&acc).map(|x| [x]);
                    rest.rub(u, &mut r);
                    sums = Some(r.map(|x| x[0]));
                    bow.v_prev = vs + bow.c_bow * f_fric;
                } else {
                    let (qz, qz1, uz1) = (&mut self.qz[..k], &self.qz1[..k], &mut self.uz1[..k]);
                    let mut vs = {
                        let w = &bow.w[..k];
                        for c in (0..whole).step_by(LANES) {
                            for l in 0..LANES {
                                let i = c + l;
                                let vy_i = c1[i] * qy[i] + c2[i] * qy1[i] + dv[i] * uy1[i];
                                let vz_i = c1[i] * qz[i] + c2[i] * qz1[i] + dv[i] * uz1[i];
                                acc[l] += w[i] * (cos_a * vy_i + sin_a * vz_i);
                            }
                        }
                        let mut v = pairwise4(&acc);
                        for i in whole..k {
                            let vy_i = c1[i] * qy[i] + c2[i] * qy1[i] + dv[i] * uy1[i];
                            let vz_i = c1[i] * qz[i] + c2[i] * qz1[i] + dv[i] * uz1[i];
                            v += w[i] * (cos_a * vy_i + sin_a * vz_i);
                        }
                        v
                    };
                    vs += (cos_a * v_bridge_y + sin_a * v_bridge_z) * (1.0 - bow.beta);

                    if !self.bow_was_engaged {
                        bow.v_prev = vs;
                        bow.v_tor = 0.0;
                        bow.f_tor_lp = 0.0;
                        self.bow_was_engaged = true;
                    }

                    let v_mid_star = vs;
                    let z0 = (self.tension * self.mu).sqrt();
                    let (f_fric, _) = bow.solve_stick_slip(v_mid_star, fb_eff, z0, dt);

                    let uy_bow = g * f_fric * cos_a;
                    let uz_bow = g * f_fric * sin_a;
                    let b0 = &self.b0[..k];
                    let w = &bow.w[..k];
                    for i in 0..k {
                        let wi = w[i];
                        qy[i] += b0[i] * wi * uy_bow;
                        uy1[i] += wi * uy_bow;
                        qz[i] += b0[i] * wi * uz_bow;
                        uz1[i] += wi * uz_bow;
                    }
                    bow.v_prev = vs + bow.c_bow * f_fric;
                }
            } else {
                self.bow_was_engaged = false;
                bow.last_stick = false;
                bow.last_fric = 0.0;
            }
        }

        // 4. Optional nonlinear Hunt-Crossley / Stulov hammer strikes
        if !self.hammers.is_empty() {
            for h in self.hammers.iter_mut() {
                let (sin_a, cos_a) = h.spec.angle.sin_cos();
                let (zn, zo, yn, yo) = {
                    let sh = &h.shape[..k];
                    let (zn, zo) = dot2(sh, &self.qz[..k], &self.qz1[..k]);
                    let (yn, yo) = dot2(sh, &self.qy[..k], &self.qy1[..k]);
                    (zn, zo, yn, yo)
                };
                let ys = sin_a * zn + cos_a * yn;
                let ys_old = sin_a * zo + cos_a * yo;
                let vs = (ys - ys_old) / dt;
                let f = h.step(ys, vs, dt);
                if f > 0.0 {
                    let fz = g * f * sin_a;
                    let fy = g * f * cos_a;
                    let sh = &h.shape[..k];
                    for i in 0..k {
                        let wi = sh[i];
                        self.qz[i] += self.b0[i] * fz * wi;
                        self.uz1[i] += fz * wi;
                        self.qy[i] += self.b0[i] * fy * wi;
                        self.uy1[i] += fy * wi;
                    }
                }
            }
            sums = None;
            self.hammers.retain(|h| !h.done());
        }

        let sums = sums.unwrap_or_else(|| self.state_sums());
        self.take(sums);
        // (how far the string reaches at most: only frets ask)
        let l1 = if let StopModel::Fretted(_) = &self.stop { abs_sum(&self.qz[..k]) } else { 0.0 };

        // 5. Harmonic fingertip rank-1 implicit dashpot (works under pluck & bow alike)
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

        // 6. Stop-model per-sample contact (only Fretted checks fret buzz; zero cost on Fretless/Open)
        if let StopModel::Fretted(fb) = &mut self.stop {
            if fb.apply_buzz(
                l1,
                wz,
                self.len,
                k,
                g,
                dt,
                MAX_MODES,
                &self.b0[..k],
                &mut self.qz[..k],
                &self.qz1[..k],
                &mut self.uz1[..k],
            ) {
                self.sums();
            }
        }
    }

    // --- Accessors & diagnostics -------------------------------------------

    /// Current stopping position in semitones / fret units (0 = open).
    pub fn fret(&self) -> f32 {
        match &self.stop {
            StopModel::Fretted(fb) => {
                if fb.muted || fb.slide.is_none() {
                    fb.fret
                } else {
                    fb.fret_pos as f32
                }
            }
            StopModel::Fretless(fb) => fb.effective_pos as f32,
            StopModel::Open(_) => 0.0,
        }
    }

    /// Vibrating length now, m.
    #[inline]
    pub fn length(&self) -> f64 {
        self.len
    }

    /// Open scale length, m.
    #[inline]
    pub fn scale(&self) -> f64 {
        self.stop.scale()
    }

    /// Number of active modes `K`.
    #[inline]
    pub fn mode_count(&self) -> usize {
        self.k
    }

    /// Active internal sub-steps per host sample (`1` or `2`).
    #[inline]
    pub fn sub_steps(&self) -> usize {
        self.sub_steps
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

    /// Total fret contact force in the last sample, N (`0.0` on fretless/open or no buzz).
    #[inline]
    pub fn contact_force(&self) -> f64 {
        match &self.stop {
            StopModel::Fretted(fb) => fb.contact,
            _ => 0.0,
        }
    }

    /// Current static tension (bend included, stretch excluded), N.
    #[inline]
    pub fn tension(&self) -> f64 {
        self.tension
    }

    /// Characteristic wave impedance `sqrt(T * mu)`, N s/m.
    #[inline]
    pub fn impedance(&self) -> f64 {
        (self.tension * self.mu).sqrt()
    }

    /// Decay rate `sigma_k` of 1-based partial `k`, 1/s.
    pub fn decay_rate(&self, k: usize) -> f64 {
        let i = k - 1;
        -0.5 * self.a2[i].ln() / self.step_dt
    }

    /// Frequency of 1-based partial `k`, Hz.
    pub fn partial_hz(&self, k: usize) -> f64 {
        self.wd[k - 1] / (2.0 * PI)
    }

    /// ZOH velocity-recovery coefficients `(c1, c2, dv, bv, b0)` for 0-based mode `i`
    /// (for analytical verification tests).
    pub fn zoh_velocity_coeffs(&self, i: usize) -> (f64, f64, f64, f64, f64) {
        (self.c1[i], self.c2[i], self.dv[i], self.bv[i], self.b0[i])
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
        let mut slide_click = false;

        match &mut self.stop {
            StopModel::Fretted(fb) => {
                if let Some(new_len) = fb.step_slide(bt) {
                    self.len = new_len;
                    self.dirty_geom = true;
                }
                slide_click = std::mem::take(&mut fb.click);
            }
            StopModel::Fretless(fb) => {
                if let Some(new_len) = fb.step_block(bt) {
                    self.len = new_len;
                    self.dirty_geom = true;
                }
            }
            StopModel::Open(_) => {}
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

        // Check whether high-pitch bowed sub-stepping (2x when f1 > 1000 Hz) should toggle
        let want_sub = self.desired_sub_steps();
        if want_sub != self.sub_steps {
            self.dirty_geom = true;
        }

        if self.dirty_geom {
            self.retune();
        } else if self.dirty_damp {
            self.recompute();
        }

        if slide_click {
            let x = (self.len - 0.003).max(0.002);
            self.pluck(PluckSpec::plain(
                x,
                SLIDE_CLICK_N,
                -0.5 * PI,
                0.004,
                0.0002,
                0.0001,
                0.0,
            ));
        }
    }

    #[inline]
    fn desired_sub_steps(&self) -> usize {
        if self.bow.as_ref().is_some_and(|b| b.active) {
            let f1 = (self.tension / self.mu).sqrt() / (2.0 * self.len);
            if f1 > 600.0 {
                2
            } else {
                1
            }
        } else {
            1
        }
    }

    /// Smooth length/tension/sub-step change preserving modal phase & adiabatic invariant `E / omega`.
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

    /// Instantaneous re-termination (fret placed/lifted): projects `(q, v)` onto the new basis.
    fn rebase(&mut self, new_len: f64) {
        let k_old = self.k;
        let l_old = self.len;
        for i in 0..k_old {
            self.vz[i] = self.velocity(i, self.qz[i], self.qz1[i]);
            self.vy[i] = self.velocity(i, self.qy[i], self.qy1[i]);
        }
        self.len = new_len;
        self.recompute_geom(true);
        let k = self.k;
        let mut out = std::mem::take(&mut self.tmp);
        for (src_is_v, pol) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
            let src: &[f64] = match (src_is_v, pol) {
                (false, 0) => &self.qz,
                (true, 0) => &self.vz,
                (false, _) => &self.qy,
                (true, _) => &self.vy,
            };
            project(&src[..k_old], l_old, &mut out[..k], new_len);
            let dst = match (src_is_v, pol) {
                (false, 0) => &mut self.qz,
                (true, 0) => &mut self.vz,
                (false, _) => &mut self.qy,
                (true, _) => &mut self.vy,
            };
            dst[..k].copy_from_slice(&out[..k]);
        }
        self.tmp = out;
        for i in 0..k {
            self.qz1[i] = self.previous(i, self.qz[i], self.vz[i]);
            self.qy1[i] = self.previous(i, self.qy[i], self.vy[i]);
            self.uz1[i] = 0.0;
            self.uy1[i] = 0.0;
        }
        for i in k..k_old.max(k) {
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
        let f_max = if self.bow.is_some() {
            (0.375 * sr_eff).min(36_000.0)
        } else {
            F_TOP.min(0.45 * sr_eff)
        };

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

        let mut damp = [(0.0f64, 0.0f64, 0.0f64); 8];
        let mut nd = 0;
        for (who, d) in self.touches.iter().enumerate() {
            if d.r > 0.0 && who != Touch::Harmonic as usize {
                damp[nd] = (d.x, d.sw, d.r);
                nd += 1;
            }
        }
        for p in &self.plucks {
            let r = p.resistance;
            if r > 0.0 && nd < damp.len() {
                damp[nd] = (p.spec.x, 0.25 * p.spec.width.max(4e-4), r);
                nd += 1;
            }
        }

        let p = self.p;
        for i in 0..k {
            let kap = (i + 1) as f64 * PI / l;
            let k2 = kap * kap;
            let w0 = ((t * k2 + ei * k2 * k2) / mu).sqrt();
            // Woodhouse 2012 eq. 4 + optional fretless fingertip loss + active bow-hair corner rounding
            let eta_base = (t * (p.eta_f + p.eta_a / w0) + ei * p.eta_b * k2) / (t + ei * k2);
            let eta_tip = self.stop.tip_loss_factor(w0, kap, l, wave_speed);
            let eta_bow = if let Some(bow) = &self.bow {
                if bow.active && (bow.force > 0.0 || bow.spiccato.is_some()) {
                    let sb = 0.25 * bow.params.hair_width.max(4e-4);
                    let ks = kap * sb;
                    (0.004 + 0.9 * ks * ks).min(0.45)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let mut sigma = 0.5 * w0 * (eta_base + eta_tip + eta_bow);
            if self.extra_loss > 0.0 {
                const WC: f64 = 2.0 * PI * 600.0;
                let w2_s = w0 * w0;
                sigma += 0.5 * w0 * self.extra_loss * w2_s / (w2_s + WC * WC);
            }
            for &(x, sw, r) in &damp[..nd] {
                let avg = 0.5 * (1.0 - (2.0 * kap * x).cos() * (-2.0 * k2 * sw * sw).exp());
                sigma += r * avg / (mu * l);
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
            for hm in self.hammers.iter_mut() {
                hm.spec.x = hm.spec.x.min(l - 0.0005);
                hm.update_shape(&self.kap[..k], &self.b0[..k], g);
            }
        }

        if let Some(bow) = &mut self.bow {
            bow.recompute_weights(&self.kap[..k], &self.bv[..k], g, l);
        }

        self.update_frets_under();
    }

    fn update_frets_under(&mut self) {
        if let StopModel::Fretted(fb) = &mut self.stop {
            fb.update_frets_under(
                self.len,
                self.k,
                self.mu,
                self.step_dt,
                &self.kap[..self.k],
                &self.b0[..self.k],
                MAX_MODES,
            );
        }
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

/// `sum |a|`, in the order of `state_sums`.
fn abs_sum(a: &[f64]) -> f64 {
    let (groups, rest) = cut(a, a.len());
    let mut acc = [0.0; LANES];
    for g in groups {
        for l in 0..LANES {
            acc[l] += g[l].abs();
        }
    }
    rest.iter().fold(pairwise4(&acc), |r, x| r + x[0].abs())
}

/// Project `sum_i a[i] sin((i+1) pi x / l_old)` onto the sine modes of `l_new`.
fn project(a: &[f64], l_old: f64, out: &mut [f64], l_new: f64) {
    let (ko, kn) = (a.len(), out.len());
    let n = 2 * ko.max(kn) + 32;
    let dx = l_new / n as f64;
    out.fill(0.0);
    let (ds_o, dc_o) = (PI * dx / l_old).sin_cos();
    let (ds_n, dc_n) = (PI * dx / l_new).sin_cos();
    let (mut so, mut co) = (0.5 * PI * dx / l_old).sin_cos();
    let (mut s_n, mut c_n) = (0.5 * PI * dx / l_new).sin_cos();
    let mut u_end = 0.0;
    if l_new < l_old {
        let (s1, c1) = (PI * l_new / l_old).sin_cos();
        let (mut sp, mut s) = (0.0, s1);
        for &ai in a {
            u_end += ai * s;
            let nx = 2.0 * c1 * s - sp;
            sp = s;
            s = nx;
        }
    }
    let w = 2.0 / n as f64;
    for i in 0..n {
        let x = (i as f64 + 0.5) * dx;
        if x >= l_old {
            break;
        }
        let mut u = 0.0;
        let (mut sp, mut s, two_c) = (0.0, so, 2.0 * co);
        for &ai in a {
            u += ai * s;
            let nx = two_c * s - sp;
            sp = s;
            s = nx;
        }
        u -= u_end * x / l_new;
        let wu = w * u;
        let (mut sp, mut s, two_c) = (0.0, s_n, 2.0 * c_n);
        for o in out.iter_mut() {
            *o += wu * s;
            let nx = two_c * s - sp;
            sp = s;
            s = nx;
        }
        let (a_s, a_c) = (so * dc_o + co * ds_o, co * dc_o - so * ds_o);
        so = a_s;
        co = a_c;
        let (b_s, b_c) = (s_n * dc_n + c_n * ds_n, c_n * dc_n - s_n * ds_n);
        s_n = b_s;
        c_n = b_c;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::excite::{BowParams, HammerSpec, PluckSpec};
    use crate::strings::metrics::{cents, helmholtz_metrics, heterodyne, partial_track, t60};
    use crate::strings::violin_dominant_strings;

    const VIOLIN_SCALE: f64 = 0.328;

    #[test]
    fn zoh_velocity_identity_holds_to_1e_12() {
        let strings = violin_dominant_strings();
        for &sr in &[44_100.0, 48_000.0, 96_000.0] {
            for phys in &strings {
                let mut s = ModalString::new_fretless(*phys, VIOLIN_SCALE, phys.note, sr);
                s.attach_bow(BowParams::default(), 0x101);
                for i in 0..s.mode_count() {
                    let (c1, _c2, dv, bv, b0) = s.zoh_velocity_coeffs(i);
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
        let strings = violin_dominant_strings();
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
            let mut s = ModalString::new_fretless(strings[idx], VIOLIN_SCALE, strings[idx].note, sr);
            let mut bp = BowParams::default();
            bp.rosin_noise = 0.0;
            bp.torsional_y = 0.0; // clean deterministic measurement
            s.attach_bow(bp, 0x42 + idx as u32);
            s.bow_control(vb, fb, beta);

            let mut fy = Vec::with_capacity(n_samp);
            let mut stick = Vec::with_capacity(n_samp);
            for _ in 0..n_samp {
                let (_, f_y) = s.bridge_force(0.0, 0.0);
                fy.push(f_y);
                s.step(0.0, 0.0, 0.0, 0.0);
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
            let c_ratio = s.bow().unwrap().c_bow / (0.5 / s.impedance());
            eprintln!("  -> {name}: K={} c_bow/(0.5*Y0)={c_ratio:.3}", s.mode_count());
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
        let a4 = violin_dominant_strings()[1];
        let beta = 0.11;
        let vb = 0.25;
        let n_samp = (0.65 * sr) as usize;

        let run = |fb: f64| {
            let mut s = ModalString::new_fretless(a4, VIOLIN_SCALE, a4.note, sr);
            let mut bp = BowParams::default();
            bp.rosin_noise = 0.0;
            bp.torsional_y = 0.0;
            s.attach_bow(bp, 0x99);
            s.bow_control(vb, fb, beta);
            let mut fy = Vec::with_capacity(n_samp);
            let mut stick = Vec::with_capacity(n_samp);
            for _ in 0..n_samp {
                fy.push(s.bridge_force(0.0, 0.0).1);
                s.step(0.0, 0.0, 0.0, 0.0);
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
        let a4 = violin_dominant_strings()[1];
        let mut s = ModalString::new_fretless(a4, VIOLIN_SCALE, a4.note, sr);
        s.attach_bow(BowParams::default(), 0x333);

        // Phase 1: arco (0.0 .. 0.35 s)
        s.bow_control(0.25, 0.55, 0.11);
        let n1 = (0.35 * sr) as usize;
        let n2 = (0.25 * sr) as usize; // pizz (0.35 .. 0.60 s)
        let n3 = (0.35 * sr) as usize; // arco again (0.60 .. 0.95 s)
        let mut fy = Vec::with_capacity(n1 + n2 + n3);
        let mut stick = Vec::with_capacity(n1 + n2 + n3);

        for _ in 0..n1 {
            fy.push(s.bridge_force(0.0, 0.0).1);
            s.step(0.0, 0.0, 0.0, 0.0);
            stick.push(s.is_bow_sticking());
        }

        // Phase 2: lift bow + pluck pizzicato on the SAME string
        s.lift_bow();
        s.pluck(Finger::pizzicato(0.09, 0.8, false));
        let e_pizz_start = s.energy();
        let mut e_pizz_peak = e_pizz_start;
        for _ in 0..n2 {
            let (_, f) = s.bridge_force(0.0, 0.0);
            fy.push(f);
            s.step(0.0, 0.0, 0.0, 0.0);
            stick.push(s.is_bow_sticking());
            e_pizz_peak = e_pizz_peak.max(s.energy());
        }
        let e_pizz_end = s.energy();

        // Phase 3: re-engage bow
        s.bow_control(-0.25, 0.55, 0.11);
        for _ in 0..n3 {
            fy.push(s.bridge_force(0.0, 0.0).1);
            s.step(0.0, 0.0, 0.0, 0.0);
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
        let d4 = violin_dominant_strings()[2];
        let a4 = violin_dominant_strings()[1];

        // 1. Click-free glissando D4 (0 st) -> A4 (+7 st) over 0.20 s
        let mut sg = ModalString::new_fretless(d4, VIOLIN_SCALE, d4.note, sr);
        sg.attach_bow(BowParams::default(), 0x77);
        sg.bow_control(0.25, 0.80, 0.11);
        let mut gliss_fy = Vec::new();
        for i in 0..(0.60 * sr) as usize {
            if i == (0.20 * sr) as usize {
                sg.gliss_to(7.0, 0.20);
            }
            gliss_fy.push(sg.bridge_force(0.0, 0.0).1);
            sg.step(0.0, 0.0, 0.0, 0.0);
        }
        assert!(gliss_fy.iter().all(|v| v.is_finite() && v.abs() < 50.0));
        let (f_end, _) = partial_track(&gliss_fy, sr, 440.0, 0.06, 0.45, 0.58).expect("gliss end pitch");
        assert!(cents(f_end, 440.0).abs() < 15.0, "gliss landed at {f_end:.2} Hz instead of ~440 Hz");

        // 2. Symmetric vibrato on stopped D4+7 (= A4) vs zero vibrato on open A4
        let mut sv = ModalString::new_fretless(d4, VIOLIN_SCALE, d4.note, sr);
        sv.set_fretless_pos(7.0);
        sv.set_vibrato(0.35, 5.8);
        let mut f_min = f64::INFINITY;
        let mut f_max = f64::NEG_INFINITY;
        for _ in 0..(0.30 * sr) as usize {
            sv.step(0.0, 0.0, 0.0, 0.0);
            let f1 = sv.partial_hz(1);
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
        let mut s_open = ModalString::new_fretless(a4, VIOLIN_SCALE, a4.note, sr);
        s_open.set_vibrato(0.35, 5.8);
        let f_open_0 = s_open.partial_hz(1);
        for _ in 0..(0.25 * sr) as usize {
            s_open.step(0.0, 0.0, 0.0, 0.0);
            assert!((s_open.partial_hz(1) - f_open_0).abs() < 1e-6);
        }

        // 3. Fingertip HF damping: stopped D4+7 (440 Hz) has shorter 4 kHz T60 than open A4 (440 Hz)
        let measure_4k_t60 = |mut st: ModalString| {
            st.pluck(PluckSpec::plain(0.04, 2.0, 0.2, 0.002, 0.0005, 0.0004, 0.0));
            let n = (0.70 * sr) as usize;
            let mut sig = Vec::with_capacity(n);
            for _ in 0..n {
                sig.push(st.bridge_force(0.0, 0.0).1);
                st.step(0.0, 0.0, 0.0, 0.0);
            }
            let f9 = st.partial_hz(9); // ~3960 Hz
            t60(&sig, sr, f9, 0.02, 0.65).unwrap_or_else(|| 6.907755 / st.decay_rate(9))
        };
        let open_a4 = ModalString::new_fretless(a4, VIOLIN_SCALE, a4.note, sr);
        let mut stopped_a4 = ModalString::new_fretless(d4, VIOLIN_SCALE, d4.note, sr);
        stopped_a4.set_fretless_pos(7.0);
        let t60_open = measure_4k_t60(open_a4);
        let t60_stop = measure_4k_t60(stopped_a4);
        eprintln!("4 kHz T60: open A4={t60_open:.3}s, stopped D4+7={t60_stop:.3}s");
        assert!(
            t60_stop < 0.85 * t60_open,
            "stopped fingertip 4kHz T60 ({t60_stop:.3}s) should be >=15% shorter than open ({t60_open:.3}s)"
        );

        // 4. Natural 2nd harmonic (flageolet) on A4 -> sounds at 880 Hz (octave), fundamental suppressed
        let mut sh = ModalString::new_fretless(a4, VIOLIN_SCALE, a4.note, sr);
        sh.set_harmonic(2);
        sh.pluck(PluckSpec::plain(0.06, 2.5, 0.2, 0.004, 0.001, 0.0006, 0.0));
        let n = (0.40 * sr) as usize;
        let mut sig = Vec::with_capacity(n);
        for _ in 0..n {
            sig.push(sh.bridge_force(0.0, 0.0).1);
            sh.step(0.0, 0.0, 0.0, 0.0);
        }
        let a1 = heterodyne(&sig, sr, 440.0, (0.15 * sr) as usize, (0.15 * sr) as usize).1;
        let a2 = heterodyne(&sig, sr, 880.0, (0.15 * sr) as usize, (0.15 * sr) as usize).1;
        assert!(a2 > 10.0 * a1, "2nd harmonic should dominate fundamental: a2={a2:.4}, a1={a1:.4}");
    }

    #[test]
    fn hammer_hunt_crossley_strike_and_clean_rebound() {
        let sr = 48_000.0;
        let a4 = violin_dominant_strings()[1];
        for (name, spec) in [
            ("piano_felt", HammerSpec::piano_felt(0.045, 2.5)),
            ("col_legno", HammerSpec::col_legno(0.045, 1.8)),
        ] {
            let mut s = ModalString::new_open(a4, VIOLIN_SCALE, a4.note, sr);
            s.strike_hammer(spec);
            assert_eq!(s.active_hammers(), 1);
            let mut max_fz = 0.0f64;
            let mut detached_at = None;
            for i in 0..(0.10 * sr) as usize {
                let (fz, fy) = s.bridge_force(0.0, 0.0);
                assert!(fz.is_finite() && fy.is_finite(), "{name}: non-finite bridge force");
                max_fz = max_fz.max(fz.abs());
                s.step(0.0, 0.0, 0.0, 0.0);
                if detached_at.is_none() && s.active_hammers() == 0 {
                    detached_at = Some(i as f64 / sr);
                }
            }
            let det = detached_at.unwrap_or_else(|| panic!("{name}: hammer stuck in contact"));
            eprintln!("Hammer {name}: peak |Fz|={max_fz:.2}N, detached at {:.2}ms, E={:.4}J", det * 1e3, s.energy());
            assert!(det > 0.0002 && det < 0.050, "{name}: unexpected detach time {det:.4}s");
            assert!(s.energy() > 5e-5, "{name}: failed to transfer energy to string");
        }
    }

    #[test]
    fn bowed_high_position_enables_2x_substep_and_stays_accurate() {
        let sr = 48_000.0;
        let e5 = violin_dominant_strings()[0];
        let mut s = ModalString::new_fretless(e5, VIOLIN_SCALE, e5.note, sr);
        s.attach_bow(BowParams::default(), 0x55);
        s.set_fretless_pos(9.0); // C#6 (~1108.7 Hz > 1000 Hz)
        s.bow_control(0.25, 0.65, 0.11);
        for _ in 0..64 {
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        assert_eq!(s.sub_steps(), 2, "bowed string above 1000 Hz should engage 2x local sub-stepping");
    }

    #[test]
    fn tacet_violin_invariants_bow_reversal_continuous_vib_retune_and_beta() {
        let sr = 48_000.0;
        let d4 = violin_dominant_strings()[2];
        let mut s = ModalString::new_fretless(d4, VIOLIN_SCALE, d4.note, sr);
        s.attach_bow(BowParams::default(), 0x7ace7);

        // 1. Continuous vibrato phase across slurred pitch changes (no phase reset!)
        s.set_fretless_pos(2.0); // E4
        s.set_vibrato(0.30, 5.8);
        for _ in 0..(0.12 * sr) as usize {
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        let ph_before = match s.stop_model() {
            StopModel::Fretless(fb) => fb.vib_phase,
            _ => unreachable!(),
        };
        assert!(ph_before > 0.05, "vibrato phase should have advanced");
        s.set_fretless_pos(7.0); // slurred jump to A4
        let ph_after = match s.stop_model() {
            StopModel::Fretless(fb) => fb.vib_phase,
            _ => unreachable!(),
        };
        assert!((ph_after - ph_before).abs() < 1e-12, "vibrato phase reset on slur!");

        // 2. Contact point beta stays relative to current speaking length L_curr
        s.bow_control(0.25, 0.75, 0.11);
        s.step(0.0, 0.0, 0.0, 0.0);
        let l_curr = s.length();
        assert!((s.bow().unwrap().cached_len - l_curr).abs() < 1e-9);

        // 3. Signed bow velocity crossing zero with constant independent pressure
        let n_rev = (0.30 * sr) as usize;
        let mut fy = Vec::with_capacity(n_rev);
        for i in 0..n_rev {
            let u = i as f64 / n_rev as f64;
            let vel = 0.25 * (1.0 - 2.0 * u); // smoothly crosses 0.0 -> -0.25
            s.set_bow_vel(vel);
            fy.push(s.bridge_force(0.0, 0.0).1);
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        assert!(fy.iter().all(|v| v.is_finite() && v.abs() < 40.0), "bow reversal spiked");

        // 4. Explicit glissando arrival time + in-place retune_open keeping same string state
        s.gliss_to_at(9.0, 1.0, 1.15);
        for _ in 0..(0.20 * sr) as usize {
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        assert!((s.fret() as f64 - 9.0).abs() < 0.35);
        s.set_vibrato(0.0, 5.8);
        s.set_fretless_pos(0.0);
        s.retune_open(64.0); // scordatura D4 -> E4 in place
        let f_new = s.partial_hz(1);
        assert!(cents(f_new, 329.6276).abs() < 2.0, "retune_open failed: got {f_new:.2} Hz");
    }

    #[test]
    fn extra_loss_shortens_upper_partials_without_retuning() {
        let phys = violin_dominant_strings()[3]; // G3 wound
        let mut s = ModalString::new_open(phys, 0.648, 40.0, 48_000.0);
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

    #[test]
    fn nail_release_does_not_depend_on_block_phase() {
        let sr = 48_000.0;
        let phys = violin_dominant_strings()[0]; // E5 plain steel
        let mut levels = Vec::new();
        for phase in 0..BLOCK {
            let mut s = ModalString::new_open(phys, 0.648, 64.0, sr);
            for _ in 0..phase { s.step(0.0, 0.0, 0.0, 0.0); }
            s.pluck(PluckSpec::plain(0.105, 0.35, 0.5 * PI, 0.0025, 0.014, 0.00008, 1.7));
            let n = (0.036 * sr) as usize;
            let start = (0.015 * sr) as usize;
            let mut e: f64 = 0.0;
            for i in 0..n {
                s.step(0.0, 0.0, 0.0, 0.0);
                if i >= start {
                    let (fz, _) = s.bridge_force(0.0, 0.0);
                    e += fz * fz;
                }
            }
            levels.push(10.0 * e.log10());
        }
        let spread = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - levels.iter().copied().fold(f64::INFINITY, f64::min);
        eprintln!("ModalString nail release block-phase spread: {spread:.4} dB");
        assert!(spread < 0.05, "spread {spread:.4} dB >= 0.05 dB");
    }
}
