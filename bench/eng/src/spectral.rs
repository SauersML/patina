use std::f64::consts::PI;
pub(crate) fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let tw: Vec<(f32, f32)> = (0..n / 2)
        .map(|k| (sign * 2.0 * PI * k as f64 / n as f64).sin_cos())
        .map(|(s, c)| (c as f32, s as f32))
        .collect();
    let mut half = 1;
    while half < n {
        let step = n / (2 * half);
        for s in (0..n).step_by(2 * half) {
            for k in 0..half {
                let (c, d) = tw[k * step];
                let (a, b) = (s + k, s + k + half);
                let (x, y) = (re[b] * c - im[b] * d, re[b] * d + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        half *= 2;
    }
    if inverse {
        let g = 1.0 / n as f32;
        re.iter_mut().chain(im.iter_mut()).for_each(|v| *v *= g);
    }
}
