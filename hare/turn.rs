//! Lab only: the piano's string loop (src/piano/string.rs, `turn`) by itself,
//! in every shape that gives the same bits. Which is fastest, and where?
//! rustc -O --edition 2021 turn.rs && ./turn
use std::hint::black_box;
use std::time::Instant;

const G: usize = 32;
const L: usize = 16;
const BLOCK: usize = 64;
const GROUPS: usize = 100;

type Pair = ([f32; G], [f32; G]);
type Turner<'a> = (&'a [f32; G], &'a [f32; G]);
type Drive<'a> = Option<(&'a [f32; BLOCK], &'a Pair)>;
type Sums = [[f32; L]; BLOCK];

#[inline(always)]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(target_feature = "fma") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

#[derive(Clone, Copy)]
#[repr(align(32))]
struct V<const N: usize>([f32; N]);
impl<const N: usize> V<N> {
    #[inline(always)]
    fn of(f: impl Fn(usize) -> f32) -> Self {
        let mut v = [0.0; N];
        for (q, v) in v.iter_mut().enumerate() {
            *v = f(q);
        }
        V(v)
    }
    #[inline(always)]
    fn load(a: &[f32]) -> Self {
        V(a.try_into().unwrap())
    }
    #[inline(always)]
    fn store(self, a: &mut [f32]) {
        a.copy_from_slice(&self.0);
    }
    #[inline(always)]
    fn all(x: f32) -> Self {
        V([x; N])
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        V::of(|q| self.0[q] + o.0[q])
    }
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        V::of(|q| self.0[q] * o.0[q])
    }
    #[inline(always)]
    fn mul_add(self, b: Self, c: Self) -> Self {
        V::of(|q| fma(self.0[q], b.0[q], c.0[q]))
    }
    #[inline(always)]
    fn mul_sub(self, b: Self, c: Self) -> Self {
        V::of(|q| fma(self.0[q], b.0[q], -c.0[q]))
    }
}

/// As it is on main (5169b14b).
#[inline(always)]
fn as_it_was(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
    let two = |a: &[f32; G]| [V::<L>::load(&a[..L]), V::<L>::load(&a[L..])];
    let (mut zr, mut zi, wr, wi) = (two(&z.0), two(&z.1), two(w.0), two(w.1));
    match x {
        None => {
            for a in acc.iter_mut() {
                V::load(a).add(zr[0]).add(zr[1]).store(a);
                for q in 0..2 {
                    let (r, i) = (zr[q], zi[q]);
                    zr[q] = r.mul_sub(wr[q], i.mul(wi[q]));
                    zi[q] = r.mul_add(wi[q], i.mul(wr[q]));
                }
            }
        }
        Some((x, g)) => {
            let (gr, gi) = (two(&g.0), two(&g.1));
            for (a, &x) in acc.iter_mut().zip(x) {
                V::load(a).add(zr[0]).add(zr[1]).store(a);
                let x = V::all(x);
                for q in 0..2 {
                    let (r, i) = (zr[q], zi[q]);
                    zr[q] = x.mul_add(gr[q], r.mul_sub(wr[q], i.mul(wi[q])));
                    zi[q] = x.mul_add(gi[q], r.mul_add(wi[q], i.mul(wr[q])));
                }
            }
        }
    }
    for q in 0..2 {
        zr[q].store(&mut z.0[q * L..(q + 1) * L]);
        zi[q].store(&mut z.1[q * L..(q + 1) * L]);
    }
}

struct Row<const N: usize> {
    at: usize,
    r: V<N>,
    i: V<N>,
    wr: V<N>,
    wi: V<N>,
    back: V<N>,
    gr: V<N>,
    gi: V<N>,
}

impl<const N: usize> Row<N> {
    #[inline(always)]
    fn of(z: &Pair, w: Turner, g: Option<&Pair>, at: usize) -> Self {
        let part = at..at + N;
        let wi = V::load(&w.1[part.clone()]);
        let (gr, gi) = match g {
            Some(g) => (V::load(&g.0[part.clone()]), V::load(&g.1[part.clone()])),
            None => (V::all(0.0), V::all(0.0)),
        };
        Row {
            at,
            r: V::load(&z.0[part.clone()]),
            i: V::load(&z.1[part.clone()]),
            wr: V::load(&w.0[part]),
            wi,
            back: wi.mul(V::all(-1.0)),
            gr,
            gi,
        }
    }
    #[inline(always)]
    fn step<const BACK: bool, const FUSE: bool>(&mut self, sums: &mut [f32; L], x: Option<V<N>>) {
        let sums = &mut sums[self.at % L..self.at % L + N];
        V::load(sums).add(self.r).store(sums);
        if FUSE {
            let to = |a: V<N>, b: V<N>, c: V<N>| V::<N>::of(|q| a.0[q].mul_add(b.0[q], c.0[q]));
            let mut r = to(self.r, self.wr, self.i.mul(self.back));
            let mut i = to(self.r, self.wi, self.i.mul(self.wr));
            if let Some(x) = x {
                (r, i) = (to(x, self.gr, r), to(x, self.gi, i));
            }
            (self.r, self.i) = (r, i);
            return;
        }
        let r = if BACK {
            self.r.mul_add(self.wr, self.i.mul(self.back))
        } else {
            self.r.mul_sub(self.wr, self.i.mul(self.wi))
        };
        let i = self.r.mul_add(self.wi, self.i.mul(self.wr));
        (self.r, self.i) = match x {
            Some(x) => (x.mul_add(self.gr, r), x.mul_add(self.gi, i)),
            None => (r, i),
        };
    }
    #[inline(always)]
    fn put_back(self, z: &mut Pair) {
        self.r.store(&mut z.0[self.at..self.at + N]);
        self.i.store(&mut z.1[self.at..self.at + N]);
    }
}

#[inline(always)]
fn rows<const N: usize, const TWO: bool, const BACK: bool, const FUSE: bool>(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
    let g = x.map(|(_, g)| g);
    for at in (0..G).step_by(if TWO { 2 * N } else { N }) {
        let mut one = Row::<N>::of(z, w, g, at);
        let mut two = if TWO { Some(Row::<N>::of(z, w, g, at + N)) } else { None };
        match x {
            None => {
                for a in acc.iter_mut() {
                    one.step::<BACK, FUSE>(a, None);
                    if let Some(two) = &mut two {
                        two.step::<BACK, FUSE>(a, None);
                    }
                }
            }
            Some((x, _)) => {
                for (a, &x) in acc.iter_mut().zip(x) {
                    let x = Some(V::all(x));
                    one.step::<BACK, FUSE>(a, x);
                    if let Some(two) = &mut two {
                        two.step::<BACK, FUSE>(a, x);
                    }
                }
            }
        }
        one.put_back(z);
        if let Some(two) = two {
            two.put_back(z);
        }
    }
}

type Way = fn(&mut Pair, Turner, Drive, &mut Sums);

macro_rules! ways {
    ($($name:ident $wide:ident $text:literal $body:expr;)*) => {
        $(
            #[no_mangle]
            #[inline(never)]
            pub fn $name(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
                $body(z, w, x, acc)
            }
            #[cfg(target_arch = "x86_64")]
            #[no_mangle]
            #[inline(never)]
            #[target_feature(enable = "avx2")]
            pub fn $wide(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
                $body(z, w, x, acc)
            }
        )*
        fn all() -> Vec<(String, Way)> {
            let mut all: Vec<(String, Way)> = vec![$(($text.to_string(), $name as Way)),*];
            #[cfg(target_arch = "x86_64")]
            if std::is_x86_feature_detected!("avx2") {
                // SAFETY: the feature is there
                $(all.push((format!("{} AVX2", $text), |z, w, x, acc| unsafe { $wide(z, w, x, acc) }));)*
            }
            all
        }
    };
}

ways! {
    lab_was lab_was_avx2 "as it was, 2 x 16" as_it_was;
    lab_one lab_one_avx2 "1 x 16 (6e43402)" rows::<16, false, false, false>;
    lab_one_back lab_one_back_avx2 "1 x 16, negated once" rows::<16, false, true, false>;
    lab_two lab_two_avx2 "2 x 16" rows::<16, true, false, false>;
    lab_two_back lab_two_back_avx2 "2 x 16, negated once (7a1939b)" rows::<16, true, true, false>;
    lab_eight lab_eight_avx2 "1 x 8" rows::<8, false, false, false>;
    lab_eight_back lab_eight_back_avx2 "1 x 8, negated once" rows::<8, false, true, false>;
    lab_eights_back lab_eights_back_avx2 "2 x 8, negated once" rows::<8, true, true, false>;
}

#[cfg(target_arch = "aarch64")]
#[inline(never)]
fn fused_one(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
    rows::<16, false, true, true>(z, w, x, acc)
}
#[cfg(target_arch = "aarch64")]
#[inline(never)]
fn fused_two(z: &mut Pair, w: Turner, x: Drive, acc: &mut Sums) {
    rows::<16, true, true, true>(z, w, x, acc)
}

fn main() {
    let mut seed = 7u32;
    let mut some = |size: f32| -> f32 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        size * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0)
    };
    let mut pair = |size: f32| -> Pair { (std::array::from_fn(|_| some(size)), std::array::from_fn(|_| some(size))) };
    let start: Vec<Pair> = (0..GROUPS).map(|_| pair(1.0)).collect();
    let gains: Vec<Pair> = (0..GROUPS).map(|_| pair(1e-3)).collect();
    // turning factors just inside the unit circle
    let turns: Vec<Pair> = (0..GROUPS)
        .map(|_| {
            let (a, _) = pair(3.0);
            (a.map(|a| 0.9999 * a.cos()), a.map(|a| 0.9999 * a.sin()))
        })
        .collect();
    let force: [f32; BLOCK] = std::array::from_fn(|t| (t as f32 * 0.3).sin());
    #[allow(unused_mut)]
    let mut ways = all();
    #[cfg(target_arch = "aarch64")]
    ways.extend([("1 x 16, fused (other bits)".to_string(), fused_one as Way), ("2 x 16, fused (other bits)".to_string(), fused_two as Way)]);
    let mut best = vec![[f64::MAX; 2]; ways.len()];
    let mut bits = vec![[0u64; 2]; ways.len()];
    for _ in 0..400 {
        for (n, (_, way)) in ways.iter().enumerate() {
            for driven in [0, 1] {
                let mut z = start.clone();
                let mut acc = [[0.0f32; L]; BLOCK];
                let way = black_box(*way);
                let t = Instant::now();
                for ((z, w), g) in z.iter_mut().zip(&turns).zip(&gains) {
                    let x = if driven == 1 { Some((&force, g)) } else { None };
                    way(z, (&w.0, &w.1), x, &mut acc);
                }
                let ns = t.elapsed().as_nanos() as f64 / GROUPS as f64;
                best[n][driven] = best[n][driven].min(ns);
                let all = z.iter().flat_map(|z| z.0.iter().chain(&z.1)).chain(acc.iter().flatten());
                bits[n][driven] = all.fold(0xcbf2_9ce4_8422_2325, |h, v| (h ^ v.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3));
            }
        }
    }
    println!("ns for 32 modes through 64 samples, the best of 400 | driven | ringing on | same bits");
    for (n, (name, _)) in ways.iter().enumerate() {
        println!("{name:<38} {:>8.1} {:>8.1}   {}", best[n][1], best[n][0], bits[n] == bits[0]);
    }
}
