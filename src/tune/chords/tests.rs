use super::*;

pub(super) const RATE: f64 = 44_100.0;

/// A plucked string: partials with their own phases, levels and decays.
pub(super) fn string(v: &Voice, level: f64, seed: u64, len: usize) -> Vec<f32> {
    let mut out = vec![0.0f64; len];
    for h in 1..40 {
        let f = v.partial(h);
        if f > 8000.0 {
            break;
        }
        // a scatter of its own for every partial, 0..1
        let mut r = (seed * 1000 + h as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = || {
            r = (r ^ (r >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            (r >> 11) as f64 / (1u64 << 53) as f64
        };
        let size = level / h as f64 * (0.3 + 0.7 * dice());
        let (phase, t60) = (TAU * dice(), (3.0 + 2.0 * dice()) / (1.0 + 0.1 * h as f64));
        for (t, o) in out[v.on..v.off.min(len)].iter_mut().enumerate() {
            let t = t as f64 / RATE;
            *o += size * (-6.9 * t / t60).exp() * (TAU * f * t + phase).cos();
        }
    }
    out.iter().map(|x| *x as f32).collect()
}

pub(super) fn voice(key: f64, on: f64) -> Voice {
    Voice {
        on: (on * RATE) as usize,
        off: (3.0 * RATE) as usize,
        f0: 440.0 * ((key - 69.0) / 12.0).exp2(),
        b: 6e-5,
        level_db: 0.0,
    }
}

pub(super) fn sum(parts: &[Vec<f32>]) -> Vec<f32> {
    (0..parts[0].len())
        .map(|t| parts.iter().map(|p| p[t]).sum())
        .collect()
}

/// dB of the difference between two signals, under the first.
pub(super) fn apart(a: &[f32], b: &[f32]) -> f64 {
    let p = |v: &mut dyn Iterator<Item = f32>| v.map(|x| (x * x) as f64).sum::<f64>() + 1e-30;
    10.0 * (p(&mut a.iter().zip(b).map(|(a, b)| a - b)) / p(&mut a.iter().copied())).log10()
}

/// Change note `k` of a strummed chord: how far the result is from the chord
/// played that way, and how far the unchanged chord was.
fn operate(keys: &[f64], k: usize, change: Change) -> (f64, f64) {
    let len = (3.0 * RATE) as usize;
    let notes: Vec<Voice> = keys
        .iter()
        .enumerate()
        .map(|(i, &key)| voice(key, 0.1 + 0.012 * i as f64))
        .collect();
    let mut parts: Vec<Vec<f32>> = notes
        .iter()
        .enumerate()
        .map(|(i, v)| string(v, 0.1, i as u64 + 1, len))
        .collect();
    let x = sum(&parts);
    let mut moved = notes[k].clone();
    moved.f0 *= (change.cents / 1200.0).exp2();
    parts[k] = string(&moved, 0.1 * change.gain, k as u64 + 1, len);
    let mut changes = vec![Change::NONE; keys.len()];
    changes[k] = change;
    let y = super::change(&[x.clone()], RATE, &notes, &changes);
    let want = sum(&parts);
    (apart(&want, &y[0]), apart(&want, &x))
}

#[test]
fn a_major_chord_turns_minor() {
    let down = Change {
        cents: -100.0,
        gain: 1.0,
    };
    let (after, before) = operate(&[52.0, 56.0, 59.0], 1, down);
    assert!(
        after < -14.0 && before > -3.0,
        "{after:.1} dB, was {before:.1}"
    );
}

#[test]
fn a_note_leaves_the_chord() {
    let mute = Change {
        cents: 0.0,
        gain: 0.0,
    };
    let (after, before) = operate(&[50.0, 57.0, 62.0, 66.0], 3, mute);
    assert!(
        after < -14.0 && before > -6.0,
        "{after:.1} dB, was {before:.1}"
    );
}

#[test]
fn what_no_changed_note_touches_stays_bit_for_bit() {
    let len = (4.0 * RATE) as usize;
    let mut first = voice(52.0, 0.2);
    first.off = (1.5 * RATE) as usize;
    let mut later = voice(56.0, 2.4);
    later.off = (3.8 * RATE) as usize;
    let x = sum(&[string(&first, 0.1, 1, len), string(&later, 0.1, 2, len)]);
    let notes = [first, later];
    let same = change(&[x.clone()], RATE, &notes, &[Change::NONE; 2]);
    assert_eq!(same[0], x);
    let up = Change {
        cents: 50.0,
        gain: 1.0,
    };
    let y = change(&[x.clone()], RATE, &notes, &[Change::NONE, up]);
    let still = (2.3 * RATE) as usize;
    assert_eq!(y[0][..still], x[..still]);
    assert!(
        apart(&x[still..], &y[0][still..]) > -10.0,
        "the later note did not move"
    );
}
