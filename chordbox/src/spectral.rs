pub(crate) const FFT_MAX: usize = 32768;
/// Twiddle factors for every radix-2 stage, computed once: their cosines and
/// their sines.
///
/// A stage's factors depend only on its length, not on the transform's,
/// so one flat table serves every power-of-two size up to FFT_MAX: the stage
/// that joins halves of `half` has `half` entries starting at `half - 1`.
fn twiddles() -> &'static (Vec<f32>, Vec<f32>) {
    use std::sync::OnceLock;
    static TABLE: OnceLock<(Vec<f32>, Vec<f32>)> = OnceLock::new();
    TABLE.get_or_init(|| {
        let lengths = (1..=FFT_MAX.ilog2()).map(|bits| 1usize << bits);
        let angles = lengths.flat_map(|len| (0..len / 2).map(move |k| -std::f32::consts::TAU * k as f32 / len as f32));
        angles.map(|a| (a.cos(), a.sin())).unzip()
    })
}

/// Radix-2 iterative FFT, in place. `inverse` includes the 1/N scale.
/// `n` must be a power of two no larger than FFT_MAX (the twiddle table's
/// size).
pub(crate) fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && n <= FFT_MAX, "fft size {n}");
    let im = &mut im[..n];
    reverse(re, im, 1..n);
    let mut half = 1;
    while half < n {
        join(re, im, half, inverse);
        half *= 2;
    }
    if inverse {
        let s = 1.0 / n as f32;
        for part in [re, im] {
            part.iter_mut().for_each(|v| *v *= s);
        }
    }
}

/// The numbers a piece of a long transform goes through: half as many
/// butterflies.
pub(crate) const CHUNK: usize = 8192;

/// How many pieces a transform of `n` (CHUNK or more) comes in.
pub(crate) fn fft_pieces(n: usize) -> usize {
    n / CHUNK * (1 + n.ilog2() as usize)
}

/// Piece `i` of `fft(re, im, inverse)`, for a caller that spreads a long
/// transform over many blocks. All of them in order are the same butterflies
/// on the same numbers, so the same bits; only the inverse's 1/N is left to
/// the caller.
pub(crate) fn fft_piece(re: &mut [f32], im: &mut [f32], inverse: bool, i: usize) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && (CHUNK..=FFT_MAX).contains(&n), "fft size {n}");
    let im = &mut im[..n];
    let (chunks, within) = (n / CHUNK, CHUNK.ilog2() as usize);
    if i < chunks {
        reverse(re, im, i * CHUNK..(i + 1) * CHUNK);
    } else if i < chunks * (1 + within) {
        // The stages that stay within a chunk, one chunk after another
        let (chunk, bits) = ((i - chunks) / within, (i - chunks) % within);
        let part = chunk * CHUNK..(chunk + 1) * CHUNK;
        join(&mut re[part.clone()], &mut im[part], 1 << bits, inverse);
    } else {
        // The wider ones, a stretch of a row at a time
        const ROW: usize = CHUNK / 2;
        let i = i - chunks * (1 + within);
        let (half, at) = (CHUNK << (i / chunks), i % chunks * ROW);
        let (group, k) = (at / half * 2 * half, at % half);
        let (cos, sin) = twiddles();
        let (wr, wi) = (&cos[half - 1 + k..][..ROW], &sin[half - 1 + k..][..ROW]);
        let (ar, br) = re[group..][..2 * half].split_at_mut(half);
        let (ai, bi) = im[group..][..2 * half].split_at_mut(half);
        let conj = if inverse { -1.0f32 } else { 1.0 };
        butterflies(&mut ar[k..][..ROW], &mut ai[k..][..ROW], &mut br[k..][..ROW], &mut bi[k..][..ROW], wr, wi, conj);
        work::add(ROW);
    }
}

/// Swap each number of `range` with the one at its place read backwards in
/// binary, where that lies further on.
#[inline(always)]
fn reverse(re: &mut [f32], im: &mut [f32], range: std::ops::Range<usize>) {
    let n = re.len();
    work::add(range.len());
    for i in range {
        let j = i.reverse_bits() >> (usize::BITS - n.ilog2());
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
}

/// Join every two neighbouring transforms of length `half` into one.
#[inline(always)]
fn join(re: &mut [f32], im: &mut [f32], half: usize, inverse: bool) {
    work::add(re.len() / 2);
    match half {
        // (by name, so that these two are compiled for their length)
        1 => stage(re, im, 1, inverse),
        2 => stage(re, im, 2, inverse),
        _ => stage(re, im, half, inverse),
    }
}

/// How much the transforms and the bodies' products have done on this
/// thread, for the tests that hold a block to its share: a butterfly, a
/// product or a number moved counts one. Nothing outside the tests.
pub(crate) mod work {
    #[cfg(test)]
    thread_local! {
        static DONE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[inline(always)]
    pub(crate) fn add(_n: usize) {
        #[cfg(test)]
        DONE.set(DONE.get() + _n);
    }

    #[cfg(test)]
    pub(crate) fn done() -> usize {
        DONE.get()
    }
}

/// `join`, compiled for a length of its own where that is a constant.
#[inline(always)]
fn stage(re: &mut [f32], im: &mut [f32], half: usize, inverse: bool) {
    let (cos, sin) = twiddles();
    let (wr, wi) = (&cos[half - 1..][..half], &sin[half - 1..][..half]);
    // The inverse transform is the forward one with conjugated twiddles
    let conj = if inverse { -1.0f32 } else { 1.0 };
    for (re, im) in re.chunks_exact_mut(2 * half).zip(im.chunks_exact_mut(2 * half)) {
        let ((ar, br), (ai, bi)) = (re.split_at_mut(half), im.split_at_mut(half));
        if half < 4 {
            for k in 0..half {
                butterfly(&mut ar[k], &mut ai[k], &mut br[k], &mut bi[k], wr[k], conj * wi[k]);
            }
        } else {
            butterflies(ar, ai, br, bi, wr, wi, conj);
        }
    }
}

/// A row of them, several at once. Never inlined: the compiler knows that
/// slices do not overlap only where they are a function's arguments, and one
/// length for all spares it the bounds checks.
#[inline(never)]
fn butterflies(ar: &mut [f32], ai: &mut [f32], br: &mut [f32], bi: &mut [f32], wr: &[f32], wi: &[f32], conj: f32) {
    let n = ar.len();
    let (ai, br, bi, wr, wi) = (&mut ai[..n], &mut br[..n], &mut bi[..n], &wr[..n], &wi[..n]);
    for k in 0..n {
        butterfly(&mut ar[k], &mut ai[k], &mut br[k], &mut bi[k], wr[k], conj * wi[k]);
    }
}

/// a, b = a + w b, a - w b
#[inline(always)]
fn butterfly(ar: &mut f32, ai: &mut f32, br: &mut f32, bi: &mut f32, wr: f32, wi: f32) {
    let (tr, ti) = (*br * wr - *bi * wi, *br * wi + *bi * wr);
    (*ar, *br) = (*ar + tr, *ar - tr);
    (*ai, *bi) = (*ai + ti, *ai - ti);
}

