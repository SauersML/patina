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
    // Bit-reversal permutation
    for i in 1..n {
        let j = i.reverse_bits() >> (usize::BITS - n.ilog2());
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        match half {
            // (by name, so that these two are compiled for their length)
            1 => stage(re, im, 1, inverse),
            2 => stage(re, im, 2, inverse),
            _ => stage(re, im, half, inverse),
        }
        half *= 2;
    }
    if inverse {
        let s = 1.0 / n as f32;
        for part in [re, im] {
            part.iter_mut().for_each(|v| *v *= s);
        }
    }
}

/// Join every two neighbouring transforms of length `half` into one.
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

