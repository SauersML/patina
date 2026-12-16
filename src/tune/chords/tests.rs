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

/// How much of `gone` is left in `y` where `want` should be: the worst 20 ms
/// between two moments, dB.
fn left(y: &[f32], want: &[f32], gone: &[f32], from: f64, to: f64) -> f64 {
    let power = |v: &[f32]| v.iter().map(|x| (x * x) as f64).sum::<f64>() + 1e-30;
    let rest: Vec<f32> = y.iter().zip(want).map(|(y, w)| y - w).collect();
    let (a, b) = ((from * RATE) as usize, (to * RATE) as usize);
    let worst = (a..=b - 882)
        .step_by(441)
        .map(|t| 10.0 * (power(&rest[t..t + 882]) / power(&gone[t..t + 882])).log10());
    worst.fold(f64::NEG_INFINITY, f64::max)
}

const MUTE: Change = Change {
    cents: 0.0,
    gain: 0.0,
};

/// Mute E3 beside another note, while it rings: what is left of it across a
/// border between pieces, which end where a third note begins, and at the end
/// of a take that stops before the note does.
fn mute_while_it_rings(beside: f64) -> (f64, f64) {
    let len = (3.0 * RATE) as usize;
    let notes = [voice(52.0, 1.9), voice(beside, 1.91), voice(63.0, 2.3)];
    let part = |k: usize| string(&notes[k], 0.1, k as u64 + 1, len);
    let (gone, want) = (part(0), sum(&[part(1), part(2)]));
    let x = sum(&[gone.clone(), want.clone()]);
    let y = change(&[x], RATE, &notes, &[MUTE, Change::NONE, Change::NONE]);
    let border = left(&y[0], &want, &gone, 2.22, 2.3);
    let stop = (2.2 * RATE) as usize;
    let mut short = notes[..2].to_vec();
    short.iter_mut().for_each(|n| n.off = stop);
    let (gone, want) = (gone[..stop].to_vec(), part(1)[..stop].to_vec());
    let x = sum(&[gone.clone(), want.clone()]);
    let y = change(&[x], RATE, &short, &[MUTE, Change::NONE]);
    (border, left(&y[0], &want, &gone, 2.1, 2.2))
}

#[test]
fn a_muted_note_stays_down_while_it_rings() {
    // A#3 shares no partial with E3. B3 shares three, and what is on a shared
    // line can only be split so well.
    for (beside, limit) in [(58.0, -15.0), (59.0, -10.0)] {
        let (border, end) = mute_while_it_rings(beside);
        let said =
            format!("beside {beside}: {border:.1} dB left at the border, {end:.1} dB at the end");
        println!("{said}");
        assert!(border < limit && end < limit, "{said}");
    }
}

#[test]
fn a_string_struck_again_is_a_note_of_its_own() {
    let len = (2.0 * RATE) as usize;
    let mut first = voice(52.0, 0.2);
    first.off = RATE as usize;
    let again = voice(52.0, 1.0);
    let (one, two) = (string(&first, 0.1, 1, len), string(&again, 0.1, 2, len));
    let x = [sum(&[one.clone(), two.clone()])];
    // the ear lets a note end 20 ms after the strum that ends it
    first.off += 882;
    let notes = [first, again];
    let y = change(&x, RATE, &notes, &[MUTE, Change::NONE]);
    let before = left(&y[0], &two, &one, 0.92, 1.0);
    let after = apart(&two[46_000..], &y[0][46_000..]);
    let y = change(&x, RATE, &notes, &[Change::NONE, MUTE]);
    let first = apart(&one[..43_000], &y[0][..43_000]);
    let second = left(&y[0], &one, &two, 1.1, 2.0);
    let said = format!(
        "first muted: {before:.1} dB of it left before the second, which is {after:.1} dB off; \
         second muted: {second:.1} dB of it left, the first is {first:.1} dB off"
    );
    println!("{said}");
    assert!(before < -20.0 && after < -20.0, "{said}");
    assert!(second < -20.0 && first < -20.0, "{said}");
}

#[test]
fn a_new_string_leaves_the_one_that_rings_alone() {
    let len = (2.0 * RATE) as usize;
    let notes = [voice(52.0, 0.2), voice(58.0, 1.0)];
    let part = |k: usize| string(&notes[k], 0.1, k as u64 + 1, len);
    let (old, new) = (part(0), part(1));
    let x = [sum(&[old.clone(), new.clone()])];
    let y = change(&x, RATE, &notes, &[MUTE, Change::NONE]);
    let rings = left(&y[0], &new, &old, 0.9, 1.1);
    let y = change(&x, RATE, &notes, &[Change::NONE, MUTE]);
    let begins = left(&y[0], &old, &new, 1.0, 1.1);
    let said = format!(
        "{rings:.1} dB left of the old one while the new one begins, \
         {begins:.1} dB of the new one's first 100 ms"
    );
    println!("{said}");
    assert!(rings < -20.0 && begins < -20.0, "{said}");
}

#[test]
fn a_strum_begins_with_its_first_string() {
    // D3 A3 D4 ring; E3 and B3 are strummed over them, 12 ms apart, half as
    // loud, and D3 and A3 stop
    let len = (2.5 * RATE) as usize;
    let mut notes = [
        (50.0, 0.2),
        (57.0, 0.212),
        (62.0, 0.224),
        (52.0, 1.2),
        (59.0, 1.212),
    ]
    .map(|(key, on)| voice(key, on));
    notes[..2]
        .iter_mut()
        .for_each(|n| n.off = (1.2 * RATE) as usize);
    let part = |(k, n): (usize, &Voice)| string(n, [0.1, 0.05][k / 3], k as u64 + 1, len);
    let x = sum(&notes.iter().enumerate().map(part).collect::<Vec<_>>());
    let chord = |at: f64, keys: &[i32]| hear::Chord {
        at,
        keys: keys.to_vec(),
    };
    let chords = [chord(0.7, &[50, 57, 62]), chord(1.7, &[52, 59, 62])];
    let heard = hear::hear(&x, RATE, &chords).notes;
    let on: Vec<f64> = heard.iter().map(|n| n.on as f64 / RATE).collect();
    println!("heard at {on:.4?} s");
    assert_eq!(on.len(), 5);
    assert!(on[..3].iter().all(|t| (t - 0.2).abs() < 0.003), "{on:.4?}");
    assert!(on[3..].iter().all(|t| (t - 1.2).abs() < 0.003), "{on:.4?}");
}

#[test]
fn where_nothing_is_struck_no_stroke_is_found() {
    let rate = RATE / 4.0;
    let mut hiss = 1u32;
    let x: Vec<f32> = (0..rate as usize)
        .map(|t| {
            hiss = hiss.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let tone = (TAU * 220.0 * t as f64 / rate).sin() * 0.1;
            tone as f32 + (hiss >> 8) as f32 / (1 << 24) as f32 * 2e-3
        })
        .collect();
    for near in [0, 100, 5_000, x.len() - 1, x.len()] {
        assert_eq!(stroke::struck(&x, rate, near), near);
    }
}

#[test]
fn a_note_that_has_ended_takes_nothing() {
    // the third partial of E2 and the second of B2 are one line
    let len = (2.5 * RATE) as usize;
    let mut low = voice(40.0, 0.2);
    low.off = RATE as usize;
    let high = voice(47.0, 0.2);
    let (gone, want) = (string(&low, 0.1, 1, len), string(&high, 0.1, 2, len));
    let x = [sum(&[gone, want.clone()])];
    low.off += 882;
    let y = change(&x, RATE, &[low, high], &[MUTE, Change::NONE]);
    let rest = apart(&want[46_000..], &y[0][46_000..]);
    println!("{rest:.1} dB off");
    assert!(rest < -25.0, "{rest:.1} dB off");
}
