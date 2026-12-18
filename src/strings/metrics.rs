// src/strings/metrics.rs
//
// What the strings' tests measure with: a partial's phase and size, its pitch and
// how it fades, and how cleanly a bowed string sticks and slips.

use std::f64::consts::PI;

/// Pitch interval in cents between `actual` and `target` Hz.
#[inline]
pub fn cents(actual: f64, target: f64) -> f64 {
    1200.0 * (actual / target).log2()
}

/// `(phase, magnitude)` of the sinusoidal component at `hz` in a Hann window
/// of `win` samples starting at `start` (f64 signal).
pub fn heterodyne(x: &[f64], sr: f64, hz: f64, start: usize, win: usize) -> (f64, f64) {
    if win == 0 || start >= x.len() {
        return (0.0, 0.0);
    }
    let (mut re, mut im) = (0.0, 0.0);
    let w0 = 2.0 * PI * hz / sr;
    let inv_win = 1.0 / win as f64;
    let end = (start + win).min(x.len());
    for (i, &xn) in x[start..end].iter().enumerate() {
        let n = start + i;
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 * inv_win).cos();
        let (sn, cs) = (-w0 * n as f64).sin_cos();
        re += xn * w * cs;
        im += xn * w * sn;
    }
    (im.atan2(re), (re * re + im * im).sqrt() * 2.0 / (0.5 * win as f64))
}

/// Track a partial near `guess` (within fractional tolerance `tol`) over
/// `[t0, t1]` seconds: returns `Some((frequency_hz, amplitude_at_t0))`.
pub fn partial_track(x: &[f64], sr: f64, guess: f64, tol: f64, t0: f64, t1: f64) -> Option<(f64, f64)> {
    let span = (10.0 / guess).max(0.08);
    let win = (sr * span) as usize;
    let s0 = (t0 * sr) as usize;
    if s0 + win >= x.len() {
        return None;
    }
    let mut best = (guess, 0.0);
    let steps = 160;
    for k in 0..=steps {
        let hz = guess * (1.0 - tol + 2.0 * tol * k as f64 / steps as f64);
        let m = heterodyne(x, sr, hz, s0, win).1;
        if m > best.1 {
            best = (hz, m);
        }
    }
    if best.1 <= 0.0 {
        return None;
    }
    let refine = |hz: f64, ta: f64, tb: f64| -> f64 {
        let a = heterodyne(x, sr, hz, (ta * sr) as usize, win).0;
        let b = heterodyne(x, sr, hz, (tb * sr) as usize, win).0;
        let mut d = b - a;
        d -= (d / (2.0 * PI)).round() * 2.0 * PI;
        hz + d / (2.0 * PI * (tb - ta))
    };
    let t1 = t1.min((x.len() - win) as f64 / sr);
    if t1 <= t0 + 1.0 / sr {
        return Some(best);
    }
    let mut h = (span * 0.5).min(t1 - t0);
    let mut f = refine(best.0, t0, t0 + h);
    while t0 + h < t1 {
        h = (2.0 * h).min(t1 - t0);
        f = refine(f, t0, t0 + h);
    }
    Some((f, best.1))
}

/// T60 (seconds) of the component at `hz` over `[t0, t1]` via linear regression
/// on dB amplitude in 50 ms steps while remaining within 45 dB of `t0`.
pub fn t60(x: &[f64], sr: f64, hz: f64, t0: f64, t1: f64) -> Option<f64> {
    let win = ((sr * (6.0 / hz).max(0.05)) as usize).max(256);
    let s0 = (t0 * sr) as usize;
    if s0 + win >= x.len() {
        return None;
    }
    let first = heterodyne(x, sr, hz, s0, win).1;
    if first <= 0.0 {
        return None;
    }
    let mut pts = Vec::new();
    let mut t = t0;
    while t < t1 && ((t * sr) as usize + win) < x.len() {
        let m = heterodyne(x, sr, hz, (t * sr) as usize, win).1;
        let db = 20.0 * (m / first).max(1e-12).log10();
        if db < -45.0 {
            break;
        }
        pts.push((t, db));
        t += 0.05;
    }
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for p in &pts {
        sxy += (p.0 - mx) * (p.1 - my);
        sxx += (p.0 - mx) * (p.0 - mx);
    }
    if sxx <= 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    (slope < 0.0).then(|| -60.0 / slope)
}

/// Summary metrics of a steady-state bowed Helmholtz regime.
#[derive(Clone, Copy, Debug)]
pub struct HelmholtzMetrics {
    /// Fraction of samples in sticking contact (`0.0..=1.0`, ideal `1 - beta`).
    pub stick_fraction: f64,
    /// Measured fundamental frequency, Hz.
    pub f1_hz: f64,
    /// Pitch error relative to nominal `f1`, cents.
    pub pitch_cents: f64,
    /// Harmonics H1..H6 in dB relative to H1 (ideal sawtooth: `-20 log10(k)`).
    pub harmonics_db: [f64; 6],
    /// Maximum absolute deviation of `H1..H6` from `-20 log10(k)`, dB.
    pub max_err_db: f64,
}

/// Measure Helmholtz stick fraction, pitch accuracy, and `H1..H6` harmonic
/// slope on a steady-state window `[t0, t1]` of bridge force `bridge_f`.
pub fn helmholtz_metrics(
    bridge_f: &[f64],
    stick_flags: &[bool],
    sr: f64,
    nominal_f1: f64,
    t0: f64,
    t1: f64,
) -> Option<HelmholtzMetrics> {
    let i0 = ((t0 * sr) as usize).min(bridge_f.len());
    let i1 = ((t1 * sr) as usize).min(bridge_f.len()).min(stick_flags.len());
    if i1 <= i0 + 256 {
        return None;
    }
    let stick_count = stick_flags[i0..i1].iter().filter(|&&s| s).count();
    let stick_fraction = stick_count as f64 / (i1 - i0) as f64;

    let (f1_hz, _) = partial_track(bridge_f, sr, nominal_f1, 0.08, t0, t1)?;
    let pitch_cents = cents(f1_hz, nominal_f1);

    let win = i1 - i0;
    let mut amps = [0.0; 6];
    for k in 0..6 {
        let fk = (k + 1) as f64 * f1_hz;
        amps[k] = heterodyne(bridge_f, sr, fk, i0, win).1;
    }
    if amps[0] <= 1e-12 {
        return None;
    }
    let mut harmonics_db = [0.0; 6];
    let mut max_err_db = 0.0f64;
    for k in 0..6 {
        let db = 20.0 * (amps[k] / amps[0]).max(1e-12).log10();
        harmonics_db[k] = db;
        let ideal = -20.0 * ((k + 1) as f64).log10();
        max_err_db = max_err_db.max((db - ideal).abs());
    }
    Some(HelmholtzMetrics {
        stick_fraction,
        f1_hz,
        pitch_cents,
        harmonics_db,
        max_err_db,
    })
}
