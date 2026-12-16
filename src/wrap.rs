// Going round: a delay line's index and an oscillator's phase, back to the
// start when they pass the end. `%` says it too, but costs an integer
// division (or a call to `fmod`) each time, and the effects go round some
// sixty times a sample. Both functions give exactly what `%` gives for a
// value less than one lap past the end, which is as far as a step can go.

/// `i % len`, for `i < 2 * len`.
#[inline(always)]
pub(crate) fn index(i: usize, len: usize) -> usize {
    debug_assert!(i < 2 * len);
    if i >= len {
        i - len
    } else {
        i
    }
}

/// `x % 1.0`, for `0 <= x < 2` (and NaN).
#[inline(always)]
pub(crate) fn phase(x: f32) -> f32 {
    debug_assert!(!(x < 0.0 || x >= 2.0));
    if x >= 1.0 {
        x - 1.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn going_round_is_the_remainder() {
        for len in [1usize, 2, 7, 1920] {
            for i in 0..2 * len {
                assert_eq!(super::index(i, len), i % len);
            }
        }
        for bits in (0..2f32.to_bits()).step_by(9973) {
            let x = f32::from_bits(bits);
            assert_eq!(super::phase(x).to_bits(), (x % 1.0).to_bits(), "{x:e}");
        }
    }
}
