// src/hammer.rs
//
// A blow: a hammer or mallet thrown at something that rings.
//
// The head is a mass on a felt spring F = K (u^p + tau d(u^p)/dt), solved
// against the moving modes of what it strikes at four times the sample rate,
// implicitly: the force and the compression it causes agree at every step.
// Harder blows compress the felt into its stiff range, so contact shortens
// and the spectrum opens by itself. A blow lasts a few milliseconds; its
// force is kept and played into the modes, and from then on the note is
// nothing but decay.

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

/// What a blow did, for the checks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blow {
    pub peak: f64,
    /// contact time, s
    pub contact: f64,
}

/// The work space of a blow, one for a whole instrument.
pub struct Anvil {
    sr: f64,
    /// where each mode stands when the head lands: displacement and minus
    /// velocity over w, metres
    pub start: [[f64; MAX_MODES]; 2],
    f: Vec<f64>,
    end: usize,
    fir: Vec<f64>,
}

fn oversample(sr: f64) -> usize {
    ((192000.0 / sr).round() as usize).clamp(1, 8)
}

impl Anvil {
    pub fn new(sr: f64) -> Self {
        let os = oversample(sr);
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
        Anvil { sr, start: [[0.0; MAX_MODES]; 2], f: vec![0.0; (BLOW_S * sr) as usize * os + 1], end: 0, fir }
    }

    /// The rate a blow is solved at.
    pub fn rate(sr: f64) -> f64 {
        sr * oversample(sr) as f64
    }

    /// `head` lands on `modes`, standing as `start` says, at `speed` m/s.
    /// `rest`: the give of all the modes left out, m/N.
    pub fn strike(&mut self, modes: &[Mode], rest: f64, head: &Head, speed: f64) -> Blow {
        let dt = 1.0 / Self::rate(self.sr);
        let n = modes.len();
        let m = n.div_ceil(Q);
        let mut step = [[[0.0f64; Q]; 5]; MAX_MODES / Q];
        let mut give = rest;
        for (i, o) in modes.iter().enumerate() {
            let e = (-o.loss * dt).exp();
            let (s, c) = (o.w * dt).sin_cos();
            let k = o.shape / (o.mass * o.w * o.w);
            let (a, q) = (i / Q, i % Q);
            step[a][0][q] = e * c;
            step[a][1][q] = e * s;
            step[a][2][q] = o.shape;
            // a force held through one step
            step[a][3][q] = k * (1.0 - c);
            step[a][4][q] = -k * s;
            give += o.shape * k * (1.0 - c);
        }
        let mut st = [[[0.0f64; Q]; 2]; MAX_MODES / Q];
        let mut y0 = 0.0;
        for i in 0..n {
            st[i / Q][0][i % Q] = self.start[0][i];
            st[i / Q][1][i % Q] = self.start[1][i];
            y0 += self.start[0][i] * modes[i].shape;
        }
        let lag = head.relax / dt;
        let soft = give + 0.5 * dt * dt / head.mass;
        let (mut y, mut v) = (y0, speed);
        let (mut u, mut felt_was) = (0.0f64, 0.0f64);
        let (mut peak, mut first, mut last, mut apart) = (0.0f64, usize::MAX, 0usize, 0usize);
        self.end = self.f.len();
        for t in 0..self.f.len() {
            let mut free = [0.0f64; Q];
            for a in 0..m {
                let [zr, zi] = &mut st[a];
                let [wr, wi, sh, _, _] = &step[a];
                for q in 0..Q {
                    let (r, i) = (zr[q], zi[q]);
                    zr[q] = r * wr[q] - i * wi[q];
                    zi[q] = r * wi[q] + i * wr[q];
                    free[q] += zr[q] * sh[q];
                }
            }
            let ys: f64 = free.iter().sum();
            let u0 = y + v * dt - ys;
            let mut f = 0.0;
            if u0 > 0.0 {
                // u + soft K((1 + lag) u^p - lag was) = u0, by Newton from
                // the last compression
                u = if u > 0.0 { u.min(u0) } else { 0.5 * u0 };
                for _ in 0..12 {
                    let up1 = u.powf(head.p - 1.0);
                    let raw = head.k * ((1.0 + lag) * up1 * u - lag * felt_was);
                    let (fr, df) = if raw > 0.0 { (raw, head.k * (1.0 + lag) * head.p * up1) } else { (0.0, 0.0) };
                    let e = u + soft * fr - u0;
                    let nu = (u - e / (1.0 + soft * df)).clamp(0.05 * u, u0);
                    let done = (nu - u).abs() < 1e-9 * u0 + 1e-14;
                    u = nu;
                    f = fr;
                    if done {
                        break;
                    }
                }
                felt_was = u.powf(head.p);
            } else {
                u = 0.0;
                felt_was = 0.0;
            }
            if f > 0.0 {
                for a in 0..m {
                    let [zr, zi] = &mut st[a];
                    let [_, _, _, gr, gi] = &step[a];
                    for q in 0..Q {
                        zr[q] += f * gr[q];
                        zi[q] += f * gi[q];
                    }
                }
                peak = peak.max(f);
                first = first.min(t);
                last = t;
                apart = 0;
            } else {
                apart += 1;
            }
            y += v * dt - 0.5 * f * dt * dt / head.mass;
            v -= f * dt / head.mass;
            self.f[t] = f;
            // on its way back and clear for a millisecond
            if first != usize::MAX && v < 0.0 && apart as f64 * dt > 1.2e-3 {
                self.end = t + 1;
                break;
            }
        }
        let contact = if first == usize::MAX { 0.0 } else { (last - first + 1) as f64 * dt };
        Blow { peak, contact }
    }

    /// Add the last blow's force, N, to `out` at the sample rate. The number
    /// of samples it takes.
    pub fn force(&self, out: &mut [f32]) -> usize {
        let os = oversample(self.sr);
        let n = ((self.end + self.fir.len()) / os + 1).min(out.len());
        for (i, o) in out[..n].iter_mut().enumerate() {
            let c = i * os;
            let mut s = 0.0;
            for (j, h) in self.fir.iter().enumerate() {
                if c >= j && c - j < self.end {
                    s += h * self.f[c - j];
                }
            }
            *o += s as f32;
        }
        n
    }
}
