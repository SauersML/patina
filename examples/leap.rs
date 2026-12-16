//! Which knobs of the guitar and the piano click when a host moves them under
//! a ringing chord? Each goes all the way in one step, as an automation curve
//! drawn as a step does, and is compared with the chord left alone (the louder
//! of the two ends) and with a hand that takes 0.1 s. In dB: the largest sample
//! above 6 kHz, and the largest step between two samples. (After
//! board/lab/jump.rs, which does it for the synth.)
//! leap N (1 the guitar, 2 the piano)
use patina::host_params::{self, Knobs, ParamDef, Wheels};
use patina::stage::PLUGS;
use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 512;
/// The block the knob moves with, and how many are listened to from there.
const MOVE: usize = 47;
const LOOK: usize = 14;
const HAND: usize = 9;

/// Two second-order high-passes at 6 kHz.
#[derive(Default)]
struct High([[f64; 4]; 2]);
impl High {
    fn next(&mut self, x: f32) -> f32 {
        let w = std::f64::consts::TAU * 6000.0 / RATE as f64;
        let mut x = x as f64;
        for (z, q) in self.0.iter_mut().zip([0.5412, 1.3066]) {
            let (a, c) = (w.sin() / (2.0 * q), w.cos());
            let y = ((1.0 + c) / 2.0 * (x - 2.0 * z[0] + z[1]) + 2.0 * c * z[2] - (1.0 - a) * z[3]) / (1.0 + a);
            *z = [x, z[0], y, z[2]];
            x = y;
        }
        x as f32
    }
}

fn louder(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0].max(b[0]), a[1].max(b[1])]
}

fn main() {
    let plug = PLUGS[std::env::args().nth(1).unwrap().parse::<usize>().unwrap()];
    let defs = plug.param_defs();
    let play = |sound: usize, knob: usize, from: f32, to: f32, phase: usize, way: &dyn Fn(usize) -> f32| -> [f32; 2] {
        let mut values = plug.preset(&defs, sound).unwrap();
        for (id, v) in [("reverb_wet", 0.0), ("volume", 0.5)] {
            values[defs.iter().position(|d| d.id() == id).unwrap()] = v;
        }
        // (what an effect's knob needs around it to be heard)
        let id = defs[knob].id();
        for (group, on, v) in [("echo_", "echo", 0.6), ("reverb_", "reverb_wet", 0.6), ("tape_", "tape_drive", 0.3)] {
            if id.starts_with(group) && id != on {
                values[defs.iter().position(|d| d.id() == on).unwrap()] = v;
            }
        }
        let (mut vm, mut knobs, mut wheels) = (plug.engine(RATE), Knobs::new(&defs), Wheels::default());
        if id == "gtr_vib_rate" {
            wheels.control(&mut vm, 1, 1.0);
        }
        let (mut heard, mut last, mut high) = ([0.0f32; 2], [0.0f32; 2], [High::default(), High::default()]);
        for i in 0..(MOVE + LOOK) * BLOCK {
            if i % BLOCK == 0 {
                values[knob] = from + (to - from) * way((i / BLOCK + 1).saturating_sub(MOVE));
                knobs.turn(&defs, &mut vm, BLOCK, |k| values[k]);
            }
            if i == 100 + 97 * phase {
                for key in [45, 52, 57, 61] {
                    host_params::note_on(&mut vm, 0, key, 0.7);
                }
            }
            knobs.glide(&defs, &mut vm);
            let (l, r) = vm.render_next();
            for (side, x) in [l, r].into_iter().enumerate() {
                let h = high[side].next(x);
                if i >= MOVE * BLOCK {
                    heard = louder(heard, [h.abs(), (x - last[side]).abs()]);
                }
                last[side] = x;
            }
        }
        heard
    };
    let mut cases = Vec::new();
    for sound in 0..plug.sounds.len() {
        for (k, def) in defs.iter().enumerate() {
            if let ParamDef::Float(f) = def {
                let lo = if f.id == "volume" { 0.1 } else { f.min };
                cases.extend([(sound, k, lo, f.max), (sound, k, f.max, lo)]);
            }
        }
    }
    let (next, lines) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(&(sound, k, from, to)) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (mut still, mut hand, mut leap) = ([0.0; 2], [0.0; 2], [0.0; 2]);
                    for phase in 0..3 {
                        still = louder(still, play(sound, k, from, from, phase, &|_| 0.0));
                        still = louder(still, play(sound, k, to, to, phase, &|_| 0.0));
                        hand = louder(hand, play(sound, k, from, to, phase, &|n| (n as f32 / HAND as f32).min(1.0)));
                        leap = louder(leap, play(sound, k, from, to, phase, &|n| (n > 0) as u8 as f32));
                    }
                    let db = |x: f32| 20.0 * x.max(1e-6).log10();
                    // a click: above 6 kHz 6 dB over both, and not far below what a chord has anyway
                    let click = db(leap[0]) > db(still[0]).max(db(hand[0])) + 6.0 && db(leap[0]) > -80.0;
                    lines.lock().unwrap().push(format!(
                        "{:20} {:14} {from:>7} -> {to:<7} over 6 kHz: still {:6.1} hand {:6.1} step {:6.1}   sample to sample: {:6.1} {:6.1} {:6.1}{}",
                        plug.presets()[sound], defs[k].id(), db(still[0]), db(hand[0]), db(leap[0]),
                        db(still[1]), db(hand[1]), db(leap[1]), if click { "   CLICK" } else { "" }
                    ));
                }
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    println!("{}", lines.join("\n"));
}
