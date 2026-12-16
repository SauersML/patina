// src/hammer.rs
//
// A blow: a hammer or mallet thrown at something that rings.
//
// The head is a mass on a felt spring F = K (u^p + tau d(u^p)/dt), solved
// against the moving modes of what it strikes at four times the sample rate,
// implicitly: the force and the compression it causes agree at every step.
// Harder blows compress the felt into its stiff range, so contact shortens
// and the spectrum opens by itself. A blow lasts a few milliseconds, and from
// then on the note is nothing but decay.
//
// It is worked out as it sounds, a buffer at a time: solved whole at the
// note's first sample, the blows of one chord took longer than the 64 frames
// they had to be ready in.

use std::f64::consts::PI;

/// The longest a head stays on, s.
pub const BLOW_S: f64 = 0.032;
/// Modes worked abreast, and the most of them.
const Q: usize = 8;
pub const MAX_MODES: usize = 32 * Q;

/// What strikes (SI units).
#[derive(Clone, Copy, Debug)]
pub struct Head {
    pub mass: f64,
    /// stiffness, N/m^p, and its exponent
    pub k: f64,
    pub p: f64,
    /// relaxation time, s: the hysteresis of the loading curve
    pub relax: f64,
}

/// One mode of what is struck, seen from the head.
#[derive(Clone, Copy, Debug)]
pub struct Mode {
    /// rad/s
    pub w: f64,
    /// deflection under the head
    pub shape: f64,
    /// amplitude decay, 1/s
    pub loss: f64,
    /// kg
    pub mass: f64,
}

/// What all the blows of an instrument share.
pub struct Anvil {
    sr: f64,
    /// steps a sample, and the low pass back down from them
    os: usize,
    fir: Vec<f64>,
    /// four modes abreast instead of two (`swing`)
    wide: bool,
    /// where each mode stands when the next head lands: displacement and
    /// minus velocity over w, metres
    pub start: [[f64; MAX_MODES]; 2],
}

impl Anvil {
    pub fn new(sr: f64) -> Self {
        let os = ((192000.0 / sr).round() as usize).clamp(1, 8);
        // a windowed-sinc low pass at 0.45 of the sample rate
        let n = 10 * os + 1;
        let mut fir: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 - (n - 1) as f64 / 2.0;
                let c = 0.90 / os as f64;
                let s = if x == 0.0 { c } else { (PI * c * x).sin() / (PI * x) };
                s * (0.5 - 0.5 * (2.0 * PI * (i as f64 + 0.5) / n as f64).cos())
            })
            .collect();
        let sum: f64 = fir.iter().sum();
        fir.iter_mut().for_each(|v| *v /= sum);
        #[cfg(target_arch = "x86_64")]
        let wide = std::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let wide = false;
        Anvil { sr, os, fir, wide, start: [[0.0; MAX_MODES]; 2] }
    }

    /// The rate a blow is solved at.
    pub fn rate(&self) -> f64 {
        self.sr * self.os as f64
    }
}

/// One step of what is struck: the last step's force `f` goes in, every mode
/// turns. Returns where that leaves the point under the head.
///
/// `wide`: the processor has AVX2, so four modes go abreast and not two. No
/// fused multiply-add, so the width changes no bit.
fn swing(state: &mut [[[f64; Q]; 2]], step: &[[[f64; Q]; 5]], f: f64, wide: bool) -> f64 {
    #[cfg(target_arch = "x86_64")]
    if wide {
        // SAFETY: `Anvil::new` found the feature
        return unsafe { swing_avx2(state, step, f) };
    }
    let _ = wide;
    swing_plain(state, step, f)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn swing_avx2(state: &mut [[[f64; Q]; 2]], step: &[[[f64; Q]; 5]], f: f64) -> f64 {
    swing_plain(state, step, f)
}

#[inline(always)]
fn swing_plain(state: &mut [[[f64; Q]; 2]], step: &[[[f64; Q]; 5]], f: f64) -> f64 {
    let mut free = [0.0f64; Q];
    for (z, s) in state.iter_mut().zip(step) {
        // (copied out: eight lanes for the compiler, not seven pointers that
        // might meet)
        let ([r, i], [wr, wi, sh, gr, gi]) = (*z, *s);
        for q in 0..Q {
            let (r, i) = (r[q] + f * gr[q], i[q] + f * gi[q]);
            z[0][q] = r * wr[q] - i * wi[q];
            z[1][q] = r * wi[q] + i * wr[q];
            free[q] += (r * wr[q] - i * wi[q]) * sh[q];
        }
    }
    free.iter().sum()
}

/// Forces a blow remembers for the low pass (81 at most), a power of two.
const RECENT: usize = 128;

/// One hammer over its strings: `aim` it once, `land` it for every note, and
/// `push` gives the force while it sounds.
pub struct Blow {
    /// what it meets, per mode: the turn of one step (re, im), the shape, and
    /// what a newton held for the step adds (re, im)
    step: Vec<[[f64; Q]; 5]>,
    pub modes: usize,
    /// how far all of it gives in one step, m/N
    give: f64,
    /// where each mode is now
    state: Vec<[[f64; Q]; 2]>,
    head: Head,
    /// the head's place and speed, the felt's compression, that of the step
    /// before, and its last power
    y: f64,
    v: f64,
    u: f64,
    u_was: f64,
    felt_was: f64,
    /// force of the last step, not yet in `state`
    owed: f64,
    recent: [f64; RECENT],
    /// steps solved, the first of them that touched, and how many since one did
    t: usize,
    first: Option<usize>,
    apart: usize,
    /// the last step is solved
    over: bool,
    /// samples until it lands, and samples of force given since
    wait: usize,
    given: usize,
    on: bool,
    /// N, and the contact time, s: for the checks
    pub peak: f64,
    pub contact: f64,
}

impl Default for Blow {
    fn default() -> Self {
        Blow {
            step: Vec::new(),
            modes: 0,
            give: 0.0,
            state: Vec::new(),
            head: Head { mass: 1.0, k: 0.0, p: 1.0, relax: 0.0 },
            y: 0.0,
            v: 0.0,
            u: 0.0,
            u_was: 0.0,
            felt_was: 0.0,
            owed: 0.0,
            recent: [0.0; RECENT],
            t: 0,
            first: None,
            apart: 0,
            over: true,
            wait: 0,
            given: 0,
            on: false,
            peak: 0.0,
            contact: 0.0,
        }
    }
}

impl Blow {
    /// One that can be aimed over up to `modes` modes without asking for
    /// memory.
    pub fn with_room(modes: usize) -> Self {
        let n = modes.div_ceil(Q);
        Blow { step: Vec::with_capacity(n), state: Vec::with_capacity(n), ..Default::default() }
    }

    /// Set it over `modes`; `rest`: the give of all those left out, m/N.
    pub fn aim(&mut self, anvil: &Anvil, modes: &[Mode], rest: f64) {
        let dt = 1.0 / anvil.rate();
        let n = modes.len().div_ceil(Q);
        // (with one to spare: a lower tuning may bring a mode more, and
        // the audio thread may be the one to ask)
        if self.step.capacity() < n {
            self.step.reserve_exact(n + 1);
            self.state.reserve_exact(n + 1);
        }
        self.step.clear();
        self.step.resize(n, [[0.0; Q]; 5]);
        self.modes = modes.len();
        self.give = rest;
        for (i, o) in modes.iter().enumerate() {
            let e = (-o.loss * dt).exp();
            let (s, c) = (o.w * dt).sin_cos();
            let k = o.shape / (o.mass * o.w * o.w);
            let (a, q) = (i / Q, i % Q);
            self.step[a][0][q] = e * c;
            self.step[a][1][q] = e * s;
            self.step[a][2][q] = o.shape;
            // a force held through one step
            self.step[a][3][q] = k * (1.0 - c);
            self.step[a][4][q] = -k * s;
            self.give += o.shape * k * (1.0 - c);
        }
    }

    /// `head` lands `wait` samples from now at `speed` m/s, on modes standing
    /// as `anvil.start` says.
    pub fn land(&mut self, anvil: &Anvil, head: Head, speed: f64, wait: usize) {
        self.state.clear();
        self.state.resize(self.step.len(), [[0.0; Q]; 2]);
        self.y = 0.0;
        for i in 0..self.modes {
            let (a, q) = (i / Q, i % Q);
            self.state[a][0][q] = anvil.start[0][i];
            self.state[a][1][q] = anvil.start[1][i];
            self.y += anvil.start[0][i] * self.step[a][2][q];
        }
        self.head = head;
        self.v = speed;
        (self.u, self.u_was, self.felt_was, self.owed) = (0.0, 0.0, 0.0, 0.0);
        (self.peak, self.contact) = (0.0, 0.0);
        (self.t, self.first, self.apart, self.given) = (0, None, 0, 0);
        self.wait = wait;
        (self.over, self.on) = (false, true);
    }

    /// Every number `aim` leaves behind, as bits.
    #[cfg(test)]
    pub fn aimed(&self) -> Vec<u64> {
        let all = self.step.iter().flatten().flatten().chain([&self.give]);
        all.map(|x| x.to_bits()).chain([self.modes as u64]).collect()
    }

    /// Whether there is force still to come.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Add the force of the next `out.len()` samples, N. How many of them it
    /// needed: all, unless it came to its end.
    pub fn push(&mut self, anvil: &Anvil, out: &mut [f32]) -> usize {
        let mut i = self.wait.min(out.len());
        self.wait -= i;
        while self.on && i < out.len() {
            let c = self.given * anvil.os;
            while !self.over && self.t <= c {
                self.solve(anvil);
            }
            let mut s = 0.0;
            for (j, h) in anvil.fir.iter().enumerate() {
                if c >= j && c - j < self.t {
                    s += h * self.recent[(c - j) % RECENT];
                }
            }
            out[i] += s as f32;
            i += 1;
            self.given += 1;
            self.on = !self.over || self.given <= (self.t + anvil.fir.len()) / anvil.os;
        }
        i
    }

    /// One step.
    fn solve(&mut self, anvil: &Anvil) {
        let dt = 1.0 / anvil.rate();
        let head = self.head;
        let lag = head.relax / dt;
        let soft = self.give + 0.5 * dt * dt / head.mass;
        let ys = swing(&mut self.state, &self.step, self.owed, anvil.wide);
        let u0 = self.y + self.v * dt - ys;
        let mut f = 0.0;
        crate::piano::laps::add(7, 1);
        let mut powers = 0;
        if u0 > 0.0 {
            // u + soft K((1 + lag) u^p - lag was) = u0, by Newton from where
            // the last two compressions point. A power is most of the work:
            // once a step is short, force and power go the rest of the way
            // along their slopes
            let ahead = if self.u_was > 0.0 { 2.0 * self.u - self.u_was } else { self.u };
            let mut u = if self.u > 0.0 { ahead.max(0.05 * self.u).min(u0) } else { 0.5 * u0 };
            let mut felt = 0.0;
            for _ in 0..12 {
                let up1 = u.powf(head.p - 1.0);
                powers += 1;
                let raw = head.k * ((1.0 + lag) * up1 * u - lag * self.felt_was);
                let (fr, df) = if raw > 0.0 { (raw, head.k * (1.0 + lag) * head.p * up1) } else { (0.0, 0.0) };
                let e = u + soft * fr - u0;
                let nu = (u - e / (1.0 + soft * df)).clamp(0.05 * u, u0);
                let (go, r) = (nu - u, (nu - u) / u);
                f = (fr + df * go).max(0.0);
                felt = up1 * u * (1.0 + head.p * r * (1.0 + 0.5 * (head.p - 1.0) * r));
                u = nu;
                if go.abs() < 1e-5 * u0 + 1e-14 {
                    break;
                }
            }
            (self.u_was, self.u, self.felt_was) = (self.u, u, felt);
        } else {
            (self.u_was, self.u, self.felt_was) = (0.0, 0.0, 0.0);
        }
        crate::piano::laps::add(8, powers);
        self.owed = f;
        if f > 0.0 {
            self.peak = self.peak.max(f);
            let first = *self.first.get_or_insert(self.t);
            self.contact = (self.t - first + 1) as f64 * dt;
            self.apart = 0;
        } else {
            self.apart += 1;
        }
        self.y += self.v * dt - 0.5 * f * dt * dt / head.mass;
        self.v -= f * dt / head.mass;
        self.recent[self.t % RECENT] = f;
        self.t += 1;
        // on its way back and clear for a millisecond, or stuck
        self.over = self.first.is_some() && self.v < 0.0 && self.apart as f64 * dt > 1.2e-3
            || self.t > (BLOW_S * anvil.sr) as usize * anvil.os;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At every step force and compression agree with the felt's law, though
    /// the last bit of the way to them is a straight line.
    #[test]
    fn the_felt_keeps_its_law() {
        let anvil = Anvil::new(48000.0);
        let modes: Vec<Mode> = (1..=60)
            .map(|n| Mode { w: 2.0 * PI * 200.0 * n as f64, shape: (0.4 * n as f64).sin(), loss: 1.0 + 0.2 * n as f64, mass: 0.004 })
            .collect();
        for (k, p, speed) in [(4e9, 2.4, 0.3), (4e9, 2.4, 5.0), (1e8, 1.7, 2.0), (8e7, 2.05, 4.0)] {
            let head = Head { mass: 0.009, k, p, relax: 1.5e-4 };
            let mut b = Blow::with_room(modes.len());
            b.aim(&anvil, &modes, 1e-9);
            b.land(&anvil, head, speed, 0);
            let lag = head.relax * anvil.rate();
            let (mut touched, mut off, mut most) = (0, 0.0f64, 0.0f64);
            while !b.over {
                let was = b.felt_was;
                b.solve(&anvil);
                if b.u > 0.0 {
                    let up = b.u.powf(p);
                    let law = (k * ((1.0 + lag) * up - lag * was)).max(0.0);
                    off = off.max((b.owed - law).abs());
                    most = most.max(law);
                    touched += 1;
                    assert!((b.felt_was - up).abs() <= 1e-6 * up, "{:e} for {up:e}", b.felt_was);
                }
            }
            assert!(touched > 50, "only {touched} steps in touch");
            assert!(off < 1e-6 * most, "k {k:e} at {speed} m/s: {off:e} N off, of {most:e}");
        }
    }

    /// Wide or narrow, the same bits.
    #[test]
    fn a_blow_does_not_depend_on_the_width() {
        let mut r = crate::rng::Rng::new(crate::rng::seed(5));
        let mut any = || r.bipolar() as f64;
        let mut one: Vec<[[f64; Q]; 2]> = (0..28).map(|_| [[0.0; Q]; 2].map(|v| v.map(|_| any()))).collect();
        let step: Vec<[[f64; Q]; 5]> = (0..28).map(|_| [[0.0; Q]; 5].map(|v| v.map(|_| 0.7 * any()))).collect();
        let (mut two, wide) = (one.clone(), Anvil::new(48000.0).wide);
        for n in 0..200 {
            let f = any();
            let (a, b) = (swing(&mut one, &step, f, wide), swing_plain(&mut two, &step, f));
            assert_eq!(a.to_bits(), b.to_bits(), "step {n}, wide: {wide}");
        }
        assert!(one == two);
    }

    /// A blow is the same blow in any helpings, and it ends.
    #[test]
    fn a_blow_comes_out_the_same_in_any_helpings() {
        let anvil = Anvil::new(48000.0);
        let modes: Vec<Mode> = (1..=60)
            .map(|n| Mode { w: 2.0 * PI * 262.0 * n as f64, shape: (0.38 * n as f64).sin(), loss: 2.0, mass: 0.006 })
            .collect();
        let head = Head { mass: 0.0085, k: 4e9, p: 2.5, relax: 1e-5 };
        let mut blow = Blow::default();
        blow.aim(&anvil, &modes, 1e-7);
        let mut play = |helping: usize| {
            blow.land(&anvil, head, 2.0, 37);
            let mut out = vec![0.0f32; 1700];
            let mut used = 0;
            for part in out.chunks_mut(helping) {
                used += blow.push(&anvil, part);
            }
            assert!(!blow.on() && blow.contact > 5e-4 && blow.contact < 6e-3, "{} s", blow.contact);
            (out, used)
        };
        let (whole, used) = play(1700);
        assert!(whole[..37].iter().all(|v| *v == 0.0) && whole[used..].iter().all(|v| *v == 0.0));
        assert!(whole.iter().any(|v| *v > 1.0));
        for helping in [1, 7, 64] {
            assert_eq!(play(helping), (whole.clone(), used), "helpings of {helping}");
        }
    }
}
