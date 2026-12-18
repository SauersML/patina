// The tape's magnetic layers: Jiles-Atherton hysteresis, Barkhausen noise and
// spacing loss for both channels and every depth at once.
//
// This is the single most expensive loop in the engine (a stiff differential
// equation, solved twice per step, eight steps a sample, for three layers on
// two channels), and its six cells never read one another: they are the lanes
// of one vector. The arithmetic of a lane is `JilesAtherton::step` in tape.rs
// to the bit (`the_lanes_are_the_scalar_oxide`); only the branches have
// become selections, both sides computed and one kept.

use crate::lanes::{self, select};

pub(crate) const LAYERS: usize = 3;
/// Two channels of three layers, padded to a vector's width.
const LANES: usize = 8;
type V = [f32; LANES];

/// The oxide's Jiles-Atherton constants (normalized to saturation): shape,
/// pinning, reversibility, and the coupling of the magnetization to its own
/// field.
pub(crate) const A: f32 = 0.063;
pub(crate) const K: f32 = 0.077;
pub(crate) const C: f32 = 0.17;
pub(crate) const ALPHA: f32 = 1.6e-3;

#[derive(Clone)]
pub(crate) struct Oxide {
    m: V,
    h_prev: V,
    /// How much of the surface field reaches each layer.
    depth: V,
    /// The spacing loss's two poles, and its coefficient per channel, layer.
    lp: [V; 2],
    pub(crate) alpha: [[f32; LAYERS]; 2],
}

/// Lane of (channel, layer).
#[inline(always)]
const fn lane(ch: usize, l: usize) -> usize {
    4 * ch + l
}

/// (a plain loop: `array::from_fn` is not reliably inlined, and an opaque
/// call per lane undoes the point)
#[inline(always)]
fn each(f: impl Fn(usize) -> f32) -> V {
    let mut v = [0.0; LANES];
    for (i, x) in v.iter_mut().enumerate() {
        *x = f(i);
    }
    v
}

/// `langevin_pair` (tape.rs) of every lane.
#[inline(always)]
fn langevin(x: V) -> (V, V) {
    let e = lanes::exp(each(|i| -2.0 * x[i].abs()));
    let near = |x: f32| {
        let x2 = x * x;
        (
            x * (1.0 / 3.0
                + x2 * (-1.0 / 45.0
                    + x2 * (2.0 / 945.0 + x2 * (-1.0 / 4725.0 + x2 * (2.0 / 93555.0))))),
            1.0 / 3.0
                + x2 * (-1.0 / 15.0
                    + x2 * (2.0 / 189.0 + x2 * (-1.0 / 675.0 + x2 * (2.0 / 10395.0)))),
        )
    };
    let far = |x: f32, e: f32| {
        let one_minus = 1.0 - e;
        let coth = (1.0 + e) / one_minus;
        let inv_x = 1.0 / x.abs();
        let lp = inv_x * inv_x - 4.0 * e / (one_minus * one_minus);
        ((coth - inv_x).copysign(x), select(lp > 0.0, lp, 0.0))
    };
    let (mut l, mut lp) = ([0.0; LANES], [0.0; LANES]);
    for i in 0..LANES {
        let (n, f) = (near(x[i]), far(x[i], e[i]));
        let small = x[i].abs() < 0.8;
        l[i] = select(small, n.0, f.0);
        lp[i] = select(small, n.1, f.1);
    }
    (l, lp)
}

/// `JilesAtherton::dm_dh` of every lane.
#[inline(always)]
fn dm_dh(m: V, h: V, delta: V) -> V {
    let (man, slope) = langevin(each(|i| (h[i] + ALPHA * m[i]) / A));
    each(|i| {
        let dm = man[i] - m[i];
        let denom = (1.0 - C) * delta[i] * K - ALPHA * dm;
        let q = (1.0 - C) * dm / denom;
        let on = (dm * delta[i] > 0.0) & !(denom.abs() < 1e-9);
        select(on, q, 0.0) + C * (slope[i] / A)
    })
}

impl Oxide {
    pub(crate) fn new(depth: [f32; LAYERS]) -> Self {
        let mut d = [0.0; LANES];
        for ch in 0..2 {
            for l in 0..LAYERS {
                d[lane(ch, l)] = depth[l];
            }
        }
        Self { m: [0.0; LANES], h_prev: [0.0; LANES], depth: d, lp: [[0.0; LANES]; 2], alpha: [[1.0; LAYERS]; 2] }
    }

    /// A channel demagnetized, its spacing loss empty.
    pub(crate) fn erase(&mut self, ch: usize) {
        for l in 0..LAYERS {
            let i = lane(ch, l);
            self.m[i] = 0.0;
            self.h_prev[i] = 0.0;
            self.lp[0][i] = 0.0;
            self.lp[1][i] = 0.0;
        }
    }

    /// One output sample's worth of record field (surface, at `S` steps) on
    /// each channel: the flux each leaves, layers summed and scaled by
    /// `gain`. `noise` is the avalanches' uniform stream, drawn a channel at
    /// a time as the scalar tape did.
    #[inline]
    pub(crate) fn record<const S: usize>(
        &mut self,
        field: &[[f32; S]; 2],
        barkhausen: f32,
        gain: f32,
        noise: &mut impl FnMut() -> f32,
    ) -> [[f32; S]; 2] {
        let mut hiss = [[0.0f32; LANES]; S];
        for ch in 0..2 {
            for step in &mut hiss {
                for l in 0..LAYERS {
                    step[lane(ch, l)] = noise();
                }
            }
        }
        let mut alpha = [0.0; LANES];
        for ch in 0..2 {
            for l in 0..LAYERS {
                alpha[lane(ch, l)] = self.alpha[ch][l];
            }
        }
        let mut out = [[0.0f32; S]; 2];
        for s in 0..S {
            let h = each(|i| field[i / 4][s] * self.depth[i]);
            let (m0, h0) = (self.m, self.h_prev);
            let dh = each(|i| h[i] - h0[i]);
            let delta = each(|i| 1f32.copysign(dh[i]));
            let k1 = dm_dh(m0, h0, delta);
            let k2 = dm_dh(
                each(|i| m0[i] + 0.5 * dh[i] * k1[i]),
                each(|i| h0[i] + 0.5 * dh[i]),
                delta,
            );
            let m = each(|i| {
                let m = m0[i] + dh[i] * k2[i];
                let m = select(m < -1.2, -1.2, m);
                let m = select(m > 1.2, 1.2, m);
                select(dh[i].abs() < 1e-9, m0[i], m)
            });
            self.m = m;
            self.h_prev = h;
            // Barkhausen: magnetization moves in particle avalanches, so
            // the noise power rides on how much switching just happened
            let noisy = each(|i| m[i] + hiss[s][i] * barkhausen * (m[i] - m0[i]).abs().sqrt());
            // each layer's spacing loss, at the oversampled rate
            let [a, b] = &mut self.lp;
            for i in 0..LANES {
                a[i] += alpha[i] * (noisy[i] - a[i]);
                b[i] += alpha[i] * (a[i] - b[i]);
            }
            for ch in 0..2 {
                let mut acc = 0.0;
                for l in 0..LAYERS {
                    acc += b[lane(ch, l)];
                }
                out[ch][s] = acc * gain;
            }
        }
        out
    }
}
