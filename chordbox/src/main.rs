//! The chord tuner by itself, for the bench: raw f32 in, raw f32 out.
//!   chordbox hear IN RATE [SECONDS:KEY,KEY,...]...
//!   chordbox ten [STRUMS]   how long a take of so many strums, two seconds each, takes: one note of each moved
//!   chordbox change IN RATE OUT "on off f0 b cents gain"...
#[path = "../../src/tune/chords/mod.rs"]
mod chords;
mod spectral;
use chords::{hear::*, *};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "ten" {
        return ten(a.get(1).map_or(5, |n| n.parse().unwrap()));
    }
    let raw = std::fs::read(&a[1]).unwrap();
    let x: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let rate: f64 = a[2].parse().unwrap();
    let t = std::time::Instant::now();
    if a[0] == "hear" {
        let said: Vec<Chord> = a[3..]
            .iter()
            .map(|s| {
                let (at, keys) = s.split_once(':').unwrap();
                Chord { at: at.parse().unwrap(), keys: keys.split(',').map(|k| k.parse().unwrap()).collect() }
            })
            .collect();
        for v in hear(&x, rate, &said).notes {
            println!("{} {} {} {}", v.on, v.off, v.f0, v.b);
        }
    } else {
        let (mut notes, mut changes) = (Vec::new(), Vec::new());
        for s in &a[4..] {
            let v: Vec<f64> = s.split_whitespace().map(|v| v.parse().unwrap()).collect();
            notes.push(Voice { on: v[0] as usize, off: v[1] as usize, f0: v[2], b: v[3], level_db: 0.0 });
            changes.push(Change { cents: v[4], gain: v[5] });
        }
        let y = change(&[x], rate, &notes, &changes);
        let raw: Vec<u8> = y[0].iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&a[3], raw).unwrap();
    }
    eprintln!("{:.3} s", t.elapsed().as_secs_f64());
}

fn ten(strums: usize) {
    const RATE: f64 = 44_100.0;
    let keys = [40, 47, 52, 56];
    let len = strums * 88_200;
    let mut x = vec![0.0f32; len];
    for strum in 0..strums {
        for (k, key) in keys.iter().enumerate() {
            let f0 = 440.0 * ((*key as f64 - 69.0) / 12.0).exp2();
            let on = ((0.1 + 2.0 * strum as f64 + 0.012 * k as f64) * RATE) as usize;
            let end = ((0.1 + 2.0 * (strum + 1) as f64) * RATE) as usize;
            for h in 1..60 {
                let h = h as f64;
                let f = h * f0 * (1.0 + 6e-5 * h * h).sqrt();
                if f < 9000.0 {
                    for (t, x) in x[on..end.min(len)].iter_mut().enumerate() {
                        let t = t as f64 / RATE;
                        *x += (0.05 / h * (-t * (1.0 + 0.1 * h)).exp() * (std::f64::consts::TAU * f * t + h * h).cos()) as f32;
                    }
                }
            }
        }
    }
    let said: Vec<Chord> = (0..strums).map(|s| Chord { at: 1.0 + 2.0 * s as f64, keys: keys.to_vec() }).collect();
    let t = std::time::Instant::now();
    let heard = hear(&x, RATE, &said);
    let hearing = t.elapsed().as_secs_f64();
    let g3 = 440.0 * ((56.0 - 69.0) / 12.0f64).exp2();
    let changes = |cents: f64| -> Vec<Change> {
        let of = |v: &Voice| if (v.f0 / g3).log2().abs() < 0.02 { Change { cents, gain: 1.0 } } else { Change::NONE };
        heard.notes.iter().map(of).collect()
    };
    let stereo = [x.clone(), x];
    let t = std::time::Instant::now();
    let y = change(&stereo, RATE, &heard.notes, &changes(-100.0));
    println!("{} s: {} notes heard in {hearing:.2} s, one of each strum moved in {:.2} s, stereo, {} threads", 2 * strums, heard.notes.len(), t.elapsed().as_secs_f64(), std::thread::available_parallelism().unwrap());
    println!("untouched chords identical: {}", change(&stereo, RATE, &heard.notes, &changes(0.0)) == stereo);
    assert!(y[0] != stereo[0]);
}
