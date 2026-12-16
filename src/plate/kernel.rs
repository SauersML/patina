// src/plate/kernel.rs
//
//! The one hot loop of a stretching plate: a block of couplings times two
//! vectors, B p and B' q in one pass over B. A hundred thousand coefficients
//! go by every sample, so it is written for the machine: tiles of eight rows
//! by sixteen columns (the sums stay in registers and hide the adder's
//! latency), AVX-512 or AVX2 with fused multiply-add where the processor has
//! them, plain arithmetic where it does not. The paths round differently in
//! the last bit; a plate loud enough to stretch is chaotic, so its treble
//! differs from one kind of processor to another in detail, not in kind.

use super::ritz::{Block, Lane};

/// ya += B xb and yb += B' xa; without `yb`, B is a symmetric block of one
/// class and only ya += B xa is done. The vectors cover B's classes whole.
pub fn couple(b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], yb: Option<&mut [Lane]>) {
    assert!(b.ends.len() == 2 * ya.len() && xa.len() == ya.len() && b.tiles.len() == 8 * b.lanes.len());
    assert!(b.turned.len() == b.tiles.len());
    assert!(yb.as_ref().map_or(true, |y| y.len() == xb.len()));
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx512f") {
            // SAFETY: the feature is there
            return unsafe { avx512(b, xb, xa, ya, yb) };
        }
        if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
            // SAFETY: as above
            return unsafe { avx2(b, xb, xa, ya, yb) };
        }
    }
    plain::<{ cfg!(target_arch = "aarch64") }>(b, xb, xa, ya, yb)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
fn avx512(b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], mut yb: Option<&mut [Lane]>) {
    use std::arch::x86_64::*;
    // SAFETY (each): a Lane is 64 bytes, 64-aligned
    let load = |l: &Lane| unsafe { _mm512_load_ps(l.0.as_ptr()) };
    let mut from = 0;
    for (e, &end) in b.ends.iter().enumerate() {
        let at = 8 * (e % 2);
        let x: [__m512; 8] = std::array::from_fn(|r| _mm512_set1_ps(xa[e / 2].0[at + r]));
        let tiles = b.lanes[from..end].iter().zip(b.tiles[8 * from..8 * end].chunks_exact(8));
        from = end;
        let Some(yb) = &mut yb else {
            // (symmetric: the rows are columns, and nothing needs summing)
            for (&l, tile) in tiles {
                let mut t = load(&ya[l]);
                for r in 0..8 {
                    t = _mm512_fmadd_ps(load(&tile[r]), x[r], t);
                }
                unsafe { _mm512_store_ps(ya[l].0.as_mut_ptr(), t) };
            }
            continue;
        };
        let mut sum = [_mm512_setzero_ps(); 8];
        for (&l, tile) in tiles {
            let p = load(&xb[l]);
            let mut t = load(&yb[l]);
            for r in 0..8 {
                let c = load(&tile[r]);
                sum[r] = _mm512_fmadd_ps(c, p, sum[r]);
                t = _mm512_fmadd_ps(c, x[r], t);
            }
            unsafe { _mm512_store_ps(yb[l].0.as_mut_ptr(), t) };
        }
        // eight sums at once: adding along each vector costs more than all
        // the products did
        let pair = |a, b| _mm512_add_ps(_mm512_unpacklo_ps(a, b), _mm512_unpackhi_ps(a, b));
        let four = |a, b, c, d| {
            let (l, h) = (pair(a, b), pair(c, d));
            _mm512_add_ps(_mm512_shuffle_ps::<0x44>(l, h), _mm512_shuffle_ps::<0xEE>(l, h))
        };
        let (l, h) = (four(sum[0], sum[1], sum[2], sum[3]), four(sum[4], sum[5], sum[6], sum[7]));
        let q = _mm512_add_ps(_mm512_shuffle_f32x4::<0x88>(l, h), _mm512_shuffle_f32x4::<0xDD>(l, h));
        let (lo, hi) = (_mm512_castps512_ps256(q), _mm512_castps512_ps256(_mm512_shuffle_f32x4::<0x4E>(q, q)));
        let s = _mm256_add_ps(_mm256_permute2f128_ps::<0x20>(lo, hi), _mm256_permute2f128_ps::<0x31>(lo, hi));
        let y = &mut ya[e / 2].0[at..at + 8];
        // SAFETY: y is eight floats
        unsafe { _mm256_storeu_ps(y.as_mut_ptr(), _mm256_add_ps(_mm256_loadu_ps(y.as_ptr()), s)) };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn avx2(b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], yb: Option<&mut [Lane]>) {
    plain::<true>(b, xb, xa, ya, yb)
}

/// The same in plain Rust. B' xa runs down a tile's rows and B xb along them,
/// so each takes the tile laid its own way: whole registers at a time, and
/// every sum still adds its terms in the order they stand in.
#[inline(always)]
fn plain<const FUSED: bool>(b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], mut yb: Option<&mut [Lane]>) {
    let add = |a: f32, x: f32, y: f32| if FUSED { x.mul_add(y, a) } else { a + x * y };
    let mut from = 0;
    for (e, &end) in b.ends.iter().enumerate() {
        let at = 8 * (e % 2);
        let x: [f32; 8] = std::array::from_fn(|r| xa[e / 2].0[at + r]);
        let mut along: [f32; 8] = std::array::from_fn(|r| ya[e / 2].0[at + r]);
        let tiles = b.tiles[8 * from..8 * end].chunks_exact(8).zip(b.turned[8 * from..8 * end].chunks_exact(8));
        for (&l, (tile, turned)) in b.lanes[from..end].iter().zip(tiles) {
            let y = match &mut yb {
                Some(yb) => &mut yb[l],
                None => &mut ya[l],
            };
            // (copied out and back: it stays in registers for all eight rows)
            let mut down = *y;
            for (c, &x) in tile.iter().zip(&x) {
                for t in 0..16 {
                    down.0[t] = add(down.0[t], c.0[t], x);
                }
            }
            *y = down;
            if yb.is_some() {
                let mut sum = [-0.0f32; 8];
                for (c, p) in turned.iter().zip(xb[l].0.chunks_exact(2)) {
                    for r in 0..8 {
                        sum[r] += c.0[r] * p[0];
                    }
                    for r in 0..8 {
                        sum[r] += c.0[8 + r] * p[1];
                    }
                }
                for r in 0..8 {
                    along[r] += sum[r];
                }
            }
        }
        if yb.is_some() {
            ya[e / 2].0[at..at + 8].copy_from_slice(&along);
        }
        from = end;
    }
}

/// t = y . p, then grad += c t y: t is returned.
pub fn weigh(y: &[Lane], p: &[Lane], c: f32, grad: &mut [Lane]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx512f") {
        // SAFETY: the feature is there
        return unsafe { weigh_avx512(y, p, c, grad) };
    }
    let mut s = [0.0f32; 16];
    for (y, p) in y.iter().zip(p) {
        for j in 0..16 {
            s[j] += y.0[j] * p.0[j];
        }
    }
    let t = s.iter().sum::<f32>();
    for (g, y) in grad.iter_mut().zip(y) {
        for j in 0..16 {
            g.0[j] += c * t * y.0[j];
        }
    }
    t
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
fn weigh_avx512(y: &[Lane], p: &[Lane], c: f32, grad: &mut [Lane]) -> f32 {
    use std::arch::x86_64::*;
    // SAFETY (each): a Lane is 64 bytes, 64-aligned
    let load = |l: &Lane| unsafe { _mm512_load_ps(l.0.as_ptr()) };
    let mut s = _mm512_setzero_ps();
    for (y, p) in y.iter().zip(p) {
        s = _mm512_fmadd_ps(load(y), load(p), s);
    }
    let t = _mm512_reduce_add_ps(s);
    let e = _mm512_set1_ps(c * t);
    for (g, y) in grad.iter_mut().zip(y) {
        let sum = _mm512_fmadd_ps(e, load(y), load(g));
        unsafe { _mm512_store_ps(g.0.as_mut_ptr(), sum) };
    }
    t
}

// The linear bank's loops, over slices of one length so that they vectorise

/// next = b q - a q1
pub fn swing(next: &mut [f64], b: &[f64], q: &[f64], a: &[f64], q1: &[f64]) {
    for ((((n, b), q), a), q1) in next.iter_mut().zip(b).zip(q).zip(a).zip(q1) {
        *n = b * q - a * q1;
    }
}

/// x += f d s
pub fn push(x: &mut [f64], f: f64, d: &[f64], s: &[f64]) {
    for ((x, d), s) in x.iter_mut().zip(d).zip(s) {
        *x += f * d * s;
    }
}

/// sum of a b, eight abreast
pub fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.0f64; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f64 = ca.remainder().iter().zip(cb.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in ca.zip(cb) {
        for j in 0..8 {
            s[j] += x[j] * y[j];
        }
    }
    s.iter().sum::<f64>() + rest
}

/// (sum of l (x - y), sum of r (x - y))
pub fn listen(x: &[f64], y: &[f64], l: &[f64], r: &[f64]) -> (f64, f64) {
    let (mut sl, mut sr) = ([0.0f64; 8], [0.0f64; 8]);
    let mut n = 0;
    for (((x, y), l), r) in x.chunks_exact(8).zip(y.chunks_exact(8)).zip(l.chunks_exact(8)).zip(r.chunks_exact(8)) {
        for j in 0..8 {
            let v = x[j] - y[j];
            sl[j] += l[j] * v;
            sr[j] += r[j] * v;
        }
        n += 8;
    }
    for j in n..x.len() {
        sl[0] += l[j] * (x[j] - y[j]);
        sr[0] += r[j] * (x[j] - y[j]);
    }
    (sl.iter().sum(), sr.iter().sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plate::ritz::turned;

    /// The two products as they are written down, a coefficient at a time.
    fn spelled_out<const FUSED: bool>(b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], mut yb: Option<&mut [Lane]>) {
        let add = |a: f32, x: f32, y: f32| if FUSED { x.mul_add(y, a) } else { a + x * y };
        let mut from = 0;
        for (e, &end) in b.ends.iter().enumerate() {
            let at = 8 * (e % 2);
            for (&l, tile) in b.lanes[from..end].iter().zip(b.tiles[8 * from..8 * end].chunks_exact(8)) {
                for (r, c) in tile.iter().enumerate() {
                    let x = xa[e / 2].0[at + r];
                    let y = match &mut yb {
                        Some(yb) => {
                            let mut sum = [0.0f32; 16];
                            for t in 0..16 {
                                sum[t] = c.0[t] * xb[l].0[t];
                            }
                            ya[e / 2].0[at + r] += sum.iter().sum::<f32>();
                            &mut yb[l]
                        }
                        None => &mut ya[l],
                    };
                    for t in 0..16 {
                        y.0[t] = add(y.0[t], c.0[t], x);
                    }
                }
            }
            from = end;
        }
    }

    /// Laid both ways, a tile gives what it gives a coefficient at a time, to
    /// the last bit, with a second vector and for a symmetric block.
    #[test]
    fn a_turned_tile_adds_in_the_same_order() {
        fn bits(way: impl Fn(&Block, &[Lane], &[Lane], &mut [Lane], Option<&mut [Lane]>), both: bool) -> Vec<u32> {
            let (b, xb, xa, start) = example();
            let (mut ya, mut yb) = (start.clone(), [start.clone(), start].concat()[..3].to_vec());
            way(&b, &xb, &xa, &mut ya, if both { Some(&mut yb) } else { None });
            ya.iter().chain(&yb).flat_map(|l| l.0.map(f32::to_bits)).collect()
        }
        for both in [true, false] {
            assert!(bits(plain::<true>, both) == bits(spelled_out::<true>, both), "fused, both: {both}");
            assert!(bits(plain::<false>, both) == bits(spelled_out::<false>, both), "not fused, both: {both}");
            #[cfg(target_arch = "x86_64")]
            if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
                // SAFETY: the features are there
                let wide = |b: &Block, xb: &[Lane], xa: &[Lane], ya: &mut [Lane], yb: Option<&mut [Lane]>| unsafe { avx2(b, xb, xa, ya, yb) };
                assert!(bits(wide, both) == bits(spelled_out::<true>, both), "AVX2, both: {both}");
            }
        }
    }

    /// A block of two lanes by three, its two vectors, and something of two
    /// lanes to add onto.
    fn example() -> (Block, Vec<Lane>, Vec<Lane>, Vec<Lane>) {
        let mut rng = crate::rng::Rng::new(7);
        let mut lanes = |n: usize| -> Vec<Lane> { (0..n).map(|_| Lane(std::array::from_fn(|_| rng.bipolar()))).collect() };
        let tiles = lanes(48);
        let b = Block { row: 0, col: 1, ends: vec![2, 2, 5, 6], lanes: vec![0, 1, 0, 1, 0, 1], turned: turned(&tiles), tiles };
        (b, lanes(3), lanes(2), lanes(2))
    }

    /// Whatever path the processor takes gives the plain product.
    #[test]
    fn paths_agree() {
        let mut rng = crate::rng::Rng::new(7);
        let mut lanes = |n: usize| -> Vec<Lane> { (0..n).map(|_| Lane(std::array::from_fn(|_| rng.bipolar()))).collect() };
        let tiles = lanes(48);
        let b = Block {
            row: 0,
            col: 1,
            ends: vec![2, 2, 5, 6],
            lanes: vec![0, 2, 0, 1, 2, 1],
            turned: turned(&tiles),
            tiles,
        };
        let (xb, xa) = (lanes(3), lanes(2));
        let zero = |n| vec![Lane([0.0; 16]); n];
        let (mut a1, mut b1, mut a2, mut b2) = (zero(2), zero(3), zero(2), zero(3));
        couple(&b, &xb, &xa, &mut a1, Some(&mut b1));
        spelled_out::<false>(&b, &xb, &xa, &mut a2, Some(&mut b2));
        for (x, y) in a1.iter().chain(&b1).zip(a2.iter().chain(&b2)) {
            for t in 0..16 {
                assert!((x.0[t] - y.0[t]).abs() < 1e-5);
            }
        }
    }
}
