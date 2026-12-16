//! What sounds when the guitar plays its low D: the loudest peaks under 500 Hz,
//! 0.15 to 0.55 s after the last key. D by itself; after a low G; the low G let
//! go and nothing after it (what rings on by itself); and the test's five keys.
use patina::host_params::{self, Knobs};
use patina::stage::PLUGS;

fn power(x: &[f64], hz: f64) -> f64 {
    let turn = 2.0 * (std::f64::consts::TAU * hz / 48_000.0).cos();
    let (a, b) = x.iter().fold((0.0, 0.0), |(a, b), x| (x + turn * a - b, a));
    a * a + b * b - turn * a * b
}

fn main() {
    let plug = PLUGS[1];
    let defs = plug.param_defs();
    let wet = defs.iter().position(|d| d.id() == "reverb_wet").unwrap();
    println!("D2 has partials at 73.4, 146.8, 220.2, 293.7 Hz; the open G string at 196.0, 392.0");
    for (sound, name) in plug.presets().into_iter().enumerate() {
        // (0: no key)
        for keys in [&[38u8][..], &[43, 38], &[43, 0], &[38, 40, 39, 43, 38]] {
            let mut vm = plug.engine(48_000.0);
            let mut at = plug.preset(&defs, sound).unwrap();
            at[wet] = 0.0;
            Knobs::new(&defs).turn(&defs, &mut vm, 0, |i| at[i]);
            let mut heard = Vec::new();
            for &key in keys {
                if key > 0 {
                    host_params::note_on(&mut vm, 0, key, 0.7);
                }
                let all: Vec<f64> = (0..26_400).map(|_| vm.render_next().0 as f64).collect();
                heard = all[7_200..].to_vec();
                if key > 0 {
                    host_params::note_off(&mut vm, 0, key);
                }
            }
            let n = heard.len() as f64;
            for (i, x) in heard.iter_mut().enumerate() {
                *x *= 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
            }
            // (dB of a sine's peak)
            let levels: Vec<(f64, f64)> = (100..1000)
                .map(|half| half as f64 / 2.0)
                .map(|hz| (hz, 10.0 * (power(&heard, hz) * 16.0 / (n * n)).max(1e-20).log10()))
                .collect();
            let mut peaks: Vec<(f64, f64)> =
                levels.windows(3).filter(|w| w[1].1 > w[0].1 && w[1].1 >= w[2].1).map(|w| w[1]).collect();
            peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
            let shown: Vec<String> = peaks.iter().take(8).map(|(hz, db)| format!("{hz:.1} Hz {db:.1}")).collect();
            println!("{name}, keys {keys:?}: {}", shown.join(" | "));
        }
    }
}
