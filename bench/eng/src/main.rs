// eng TAKE.f32 F0.f32 CENTS.f32 HOP PREFIX : one take through every engine.
// F0 (Hz, 0 unvoiced) and CENTS are read every HOP samples; 44.1 kHz.
#![allow(dead_code)]
mod spectral;
include!("engines.rs");

fn load(p: &str) -> Vec<f32> {
    let b = std::fs::read(p).unwrap();
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (x, f0, cents) = (load(&a[1]), load(&a[2]), load(&a[3]));
    let hop: f64 = a[4].parse().unwrap();
    let frame = |p: f64| ((p / hop).round().max(0.0) as usize).min(f0.len() - 1);
    let f0_at = |p: f64| f0[frame(p)] as f64;
    let ratio = |p: f64| {
        let u = (p / hop).clamp(0.0, cents.len() as f64 - 1.001);
        let (i, d) = (u as usize, u.fract());
        2f64.powf((cents[i] as f64 * (1.0 - d) + cents[i + 1] as f64 * d) / 1200.0)
    };
    let mut runs: Vec<(f64, f64)> = Vec::new();
    let mut from = None;
    for i in 0..=f0.len() {
        let on = i < f0.len() && f0[i] > 0.0;
        match (from, on) {
            (None, true) => from = Some(i),
            (Some(s), false) => {
                if i - s >= 6 {
                    runs.push((s as f64 * hop, (i as f64 - 0.5) * hop));
                }
                from = None;
            }
            _ => {}
        }
    }
    let one = |_: f64| 1.0;
    let save = |name: &str, y: Vec<f32>| {
        let b: Vec<u8> = y.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(format!("{}.{}.f32", a[5], name), b).unwrap();
    };
    each!(x, f0_at, runs, ratio, one, save);
}
