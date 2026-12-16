// src/tune/chords/stroke.rs
//
// When a strum was struck.
//
// What rings is a sum of slowly fading tones, and in such a sound every sample
// is a fixed sum of the last few. A stroke breaks that, even where it makes
// nothing louder. So the sum is learned in the moment before a strum, and the
// strum begins where the sum begins to fail.

/// The samples it takes, at about 11 kHz.
const ORDER: usize = 64;
/// How long it is learned, seconds.
const LEARN: f64 = 0.06;
/// The stroke is looked for from this long before a rough moment to this long
/// after it, seconds.
const AROUND: (f64, f64) = (0.06, 0.09);
/// The failure is averaged over this long, looking back, seconds.
const MEAN: f64 = 0.002;
/// What lies this far under the strongest failure is silence, dB: a filter
/// rings a little before a stroke too.
const SILENCE: f64 = -60.0;
/// A rise by less than this is no stroke, dB.
const CLEAR: f64 = 6.0;
/// The stroke begins at this share of the rise in dB.
const BEGIN: f64 = 0.3;

/// The moment the first string of a strum was struck, somewhere around `near`.
/// Where nothing sticks out it is `near`.
pub fn struck(x: &[f32], rate: f64, near: usize) -> usize {
    let s = |t: f64| (t * rate) as usize;
    let from = near.saturating_sub(s(AROUND.0));
    let to = (near + s(AROUND.1)).min(x.len());
    let learn = s(LEARN);
    // before the take there is silence
    let missing = (learn + ORDER).saturating_sub(from);
    let mut y = vec![0.0; missing];
    y.extend(
        x[from + missing - learn - ORDER..to]
            .iter()
            .map(|x| *x as f64),
    );
    let sum = learned(&y[..learn + ORDER]);
    let wrong: Vec<f64> = y[learn..]
        .windows(ORDER + 1)
        .map(|w| (w[ORDER] - dot(&w[..ORDER], &sum)).powi(2))
        .collect();
    let mean = s(MEAN).max(1);
    let power: Vec<f64> = (1..=wrong.len())
        .map(|k| wrong[k.saturating_sub(mean)..k].iter().sum())
        .collect();
    let most = power.iter().copied().fold(0.0, f64::max);
    let level: Vec<f64> = power
        .iter()
        .map(|p| (10.0 * (p / most).log10()).max(SILENCE))
        .collect();
    let mut before = level[..s(0.02).min(level.len())].to_vec();
    before.sort_by(f64::total_cmp);
    let top = level.iter().position(|l| *l > -6.0);
    let (Some(&quiet), Some(top)) = (before.get(before.len() / 2), top) else {
        return near;
    };
    if level[top] - quiet < CLEAR {
        return near;
    }
    let begin = quiet + BEGIN * (level[top] - quiet);
    from + level[..top].iter().rposition(|l| *l <= begin).unwrap_or(0)
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The weights with which the last `ORDER` samples of `y` best make the next.
fn learned(y: &[f64]) -> Vec<f64> {
    let mut a = vec![[0.0; ORDER]; ORDER];
    let mut b = vec![0.0; ORDER];
    for w in y.windows(ORDER + 1) {
        for i in 0..ORDER {
            b[i] += w[i] * w[ORDER];
            (0..=i).for_each(|j| a[i][j] += w[i] * w[j]);
        }
    }
    let ridge = 1e-7 * (0..ORDER).map(|i| a[i][i]).sum::<f64>() / ORDER as f64 + 1e-12;
    // Cholesky: a = l l', then l z = b and l' w = z
    for i in 0..ORDER {
        a[i][i] += ridge;
        for j in 0..=i {
            let rest = a[i][j] - dot(&a[i][..j], &a[j][..j]);
            a[i][j] = if i == j { rest.sqrt() } else { rest / a[j][j] };
        }
        b[i] = (b[i] - dot(&a[i][..i], &b[..i])) / a[i][i];
    }
    for i in (0..ORDER).rev() {
        b[i] /= a[i][i];
        (0..i).for_each(|j| b[j] -= a[i][j] * b[i]);
    }
    b
}
