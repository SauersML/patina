//! Lab only: a host's automation through the plugin's knobs.
//!     stairs OUTDIR     every knob swept, as raw f32 stereo
//!     stairs pair OUTDIR   something to listen to, with blocks of 1024
//!     stairs time       what a frame costs with all of them moving
//!     stairs hiss       how quiet it gets after a note, with a worn tape (for #70)
//! (lines marked @base or @head are for that side alone; the workflow drops the others)
use patina::host_params::{self, Knobs, ParamDef};
use std::io::Write;

const RATE: f32 = 48000.0;
const BLOCK: usize = 512;

/// Knob, from, to, log sweep, note, and what else is turned
type Sweep = (&'static str, f32, f32, bool, u8, &'static [(&'static str, f32)]);
const ONLY2: &[(&str, f32)] = &[("osc1_level", 0.0), ("osc2_level", 1.0)];
const ONLY3: &[(&str, f32)] = &[("osc1_level", 0.0), ("osc3_level", 1.0)];
const SAW: f32 = 2.0;
const SWEEPS: &[Sweep] = &[
    // Smoothed by the engine: not in the change, here to show it
    ("cutoff", 200.0, 8000.0, true, 57, &[("waveform", SAW)]),
    ("volume", 0.1, 1.0, false, 69, &[]),
    ("resonance", 0.0, 3.5, false, 57, &[("waveform", SAW), ("cutoff", 800.0)]),
    ("drive", 0.1, 5.0, false, 69, &[]),
    // The 35
    ("osc1_level", 0.0, 1.0, false, 69, &[]),
    ("osc2_level", 0.0, 1.0, false, 69, &[("osc1_level", 0.0)]),
    ("osc3_level", 0.0, 1.0, false, 69, &[("osc1_level", 0.0)]),
    ("sub", 0.0, 1.0, false, 69, &[("osc1_level", 0.0)]),
    ("mix_saw", 0.1, 1.0, false, 69, &[]),
    ("mix_pulse", 0.1, 1.0, false, 69, &[]),
    ("mix_tri", 0.1, 1.0, false, 69, &[]),
    ("mix_sine", 0.1, 1.0, false, 69, &[]),
    ("pulse_width", 0.1, 0.9, false, 69, &[("waveform", 1.0)]),
    ("ring", 0.0, 1.0, false, 69, &[("osc2_level", 0.3), ("osc2_pitch", 7.0)]),
    ("osc_fm", 0.0, 1.0, false, 69, &[("osc2_level", 0.3), ("osc2_pitch", 7.0)]),
    ("detune", 0.0, 30.0, false, 69, ONLY2),
    ("osc2_pitch", -12.0, 12.0, false, 69, ONLY2),
    ("osc3_pitch", -12.0, 12.0, false, 69, ONLY3),
    ("supersaw", 0.0, 1.0, false, 69, &[("osc1_level", 0.0)]),
    ("supersaw_detune", 0.0, 1.0, false, 69, &[("osc1_level", 0.0), ("supersaw", 1.0)]),
    ("supersaw_mix", 0.0, 1.0, false, 69, &[("osc1_level", 0.0), ("supersaw", 1.0)]),
    ("noise_osc", 0.0, 1.0, false, 69, &[("osc1_level", 0.0), ("noise_cutoff", 200.0)]),
    ("noise_cutoff", 100.0, 4000.0, true, 69, &[("osc1_level", 0.0), ("noise_osc", 1.0)]),
    ("noise_res", 0.0, 1.0, false, 69, &[("osc1_level", 0.0), ("noise_osc", 1.0), ("noise_cutoff", 500.0)]),
    ("key_track", 0.0, 1.0, false, 93, &[("cutoff", 1000.0), ("filter_env", 0.0)]),
    ("filter_env", -3.0, 3.0, false, 69, &[("cutoff", 1000.0), ("filter_sustain", 1.0)]),
    ("vel_amp", 0.0, 1.0, false, 69, &[]),
    ("lfo_pitch", 0.0, 200.0, false, 69, &[("lfo_rate", 0.4)]),
    ("lfo_filter", 0.0, 4.0, false, 69, &[("lfo_rate", 0.4), ("cutoff", 800.0)]),
    ("lfo_pwm", 0.0, 0.45, false, 69, &[("lfo_rate", 0.4), ("waveform", 1.0)]),
    ("echo", 0.0, 1.0, false, 69, &[]),
    ("echo_feedback", 0.0, 0.9, false, 69, &[("echo", 0.6), ("echo_time", 0.1)]),
    ("echo_pingpong", 0.0, 1.0, false, 69, &[("echo", 0.6), ("echo_time", 0.1)]),
    ("reverb_wet", 0.0, 1.0, false, 69, &[]),
    ("bd_level", 0.0, 1.0, false, 36, &[("bd_decay", 1.0)]),
    ("sd_level", 0.0, 1.0, false, 38, &[("sd_decay", 1.0)]),
    ("rs_level", 0.0, 1.0, false, 37, &[]),
    ("cp_level", 0.0, 1.0, false, 39, &[("cp_decay", 1.0)]),
    ("hh_level", 0.0, 1.0, false, 46, &[("oh_decay", 1.0)]),
];
const SMOOTHED: usize = 4;

fn at(defs: &[ParamDef], id: &str) -> usize {
    defs.iter().position(|d| d.id() == id).unwrap_or_else(|| panic!("no knob `{id}`"))
}

/// A quiet stage: a sine through an open filter, no effects, a flat envelope
fn stage(defs: &[ParamDef], also: &[(&str, f32)]) -> Vec<f32> {
    let mut v: Vec<f32> = defs.iter().map(|d| d.default_value()).collect();
    let plain = [
        ("waveform", 0.0), ("cutoff", 12000.0), ("resonance", 0.0), ("filter_env", 0.0), ("attack", 0.005),
        ("sustain", 1.0), ("volume", 0.5), ("noise", 0.0), ("echo", 0.0), ("reverb_wet", 0.0), ("spring", 0.0),
        ("chorus_mode", 0.0), ("fuzz", 0.0), ("lfo_pitch", 0.0), ("lfo_filter", 0.0), ("lfo_pwm", 0.0),
        ("osc2_level", 0.0), ("osc3_level", 0.0), ("sub", 0.0),
    ];
    for &(id, x) in plain.iter().chain(also) {
        v[at(defs, id)] = x;
    }
    v
}

/// Up and down again, twice a second
fn curve(t: f32, from: f32, to: f32, log: bool) -> f32 {
    let x = 1.0 - (2.0 * (t * 2.0).fract() - 1.0).abs();
    if log { from * (to / from).powf(x) } else { from + (to - from) * x }
}

fn save(path: String, x: &[f32]) {
    let bytes: Vec<u8> = x.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::File::create(path).unwrap().write_all(&bytes).unwrap();
}

/// `every`: samples between two values from the host; 0 leaves the knob in the middle
fn sweep(defs: &[ParamDef], s: &Sweep, every: usize) -> Vec<f32> {
    let &(id, from, to, log, note, also) = s;
    let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
    let (mut values, knob) = (stage(defs, also), at(defs, id));
    let drum = note < 57;
    let step = if every == 0 { BLOCK } else { every };
    let mut out = Vec::new();
    for i in 0..(3.0 * RATE) as usize {
        if i % step == 0 {
            values[knob] = curve(if every == 0 { 0.125 } else { i as f32 / RATE }, from, to, log);
            knobs.turn(defs, &mut vm, |k| values[k]); //@base
            knobs.turn(defs, &mut vm, step, |k| values[k]); //@head
        }
        if (drum && i % 24000 == 100) || i == 100 {
            // (velocity 0.3, so that `vel_amp` has something to do)
            host_params::note_on(&mut vm, if drum { 9 } else { 0 }, note, if drum { 1.0 } else { 0.3 });
        }
        knobs.glide(defs, &mut vm); //@head
        let (l, r) = vm.render_next();
        out.extend([l, r]);
    }
    out
}

/// The host's block in the pair for listening
const PAIR: usize = 1024;
/// A held chord, still for a second, then a curve up and down twice a second for four, then still again.
/// Knob, at rest, at the other end, what else is turned
const CHORDS: &[(&str, f32, f32, &[(&str, f32)])] = &[
    ("osc1_level", 1.0, 0.1, &[("waveform", 3.0)]),
    ("detune", 0.0, 30.0, &[("waveform", SAW), ("osc2_wave", SAW), ("osc2_level", 0.8)]),
    ("pulse_width", 0.5, 0.9, &[("waveform", 1.0)]),
];

fn chord(defs: &[ParamDef], id: &str, rest: f32, far: f32, also: &[(&str, f32)]) -> Vec<f32> {
    let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
    let (mut values, knob) = (stage(defs, also), at(defs, id));
    values[at(defs, "cutoff")] = 3000.0;
    values[at(defs, "volume")] = 0.4;
    let mut out = Vec::new();
    for i in 0..(6.0 * RATE) as usize {
        if i % PAIR == 0 {
            let t = i as f32 / RATE;
            values[knob] = if (1.0..5.0).contains(&t) { curve(t - 1.0, rest, far, false) } else { rest };
            knobs.turn(defs, &mut vm, |k| values[k]); //@base
            knobs.turn(defs, &mut vm, PAIR, |k| values[k]); //@head
        }
        if i == 100 {
            for n in [45, 57, 61, 64] {
                host_params::note_on(&mut vm, 0, n, 0.8);
            }
        }
        knobs.glide(defs, &mut vm); //@head
        let (l, r) = vm.render_next();
        out.extend([l, r]);
    }
    out
}

/// Four bars of an electric piano at 120, its echo opening from nothing to 0.7, and three seconds to ring out
fn opening_echo(defs: &[ParamDef]) -> Vec<f32> {
    const HALF_BEAT: usize = 12000;
    const BARS: [[u8; 3]; 4] = [[57, 60, 64], [53, 57, 60], [55, 60, 64], [55, 59, 62]];
    let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
    let mut values = host_params::patch_values(defs, include_str!("../patches/feltkeys.patch")).unwrap();
    values[at(defs, "echo_time")] = 0.375;
    values[at(defs, "echo_feedback")] = 0.45;
    let echo = at(defs, "echo");
    // (the chord that starts or ends this many samples in: on 1, on the and of 2, on 4)
    let hit = |i: usize| {
        let half = i / HALF_BEAT;
        let on = i % HALF_BEAT == 0 && half < 32 && [0, 3, 6].contains(&(half % 8));
        on.then(|| BARS[half / 8])
    };
    let mut out = Vec::new();
    for i in 0..(11.0 * RATE) as usize {
        if i % PAIR == 0 {
            values[echo] = 0.7 * (i as f32 / RATE / 8.0).min(1.0);
            knobs.turn(defs, &mut vm, |k| values[k]); //@base
            knobs.turn(defs, &mut vm, PAIR, |k| values[k]); //@head
        }
        for n in i.checked_sub(100).and_then(hit).into_iter().flatten() {
            host_params::note_on(&mut vm, 0, n, 0.8);
        }
        for n in i.checked_sub(9700).and_then(hit).into_iter().flatten() {
            host_params::note_off(&mut vm, 0, n);
        }
        knobs.glide(defs, &mut vm); //@head
        let (l, r) = vm.render_next();
        out.extend([l, r]);
    }
    out
}

/// Nanoseconds a frame with eight notes held, the knobs still or all on the move
fn cost(defs: &[ParamDef], block: usize, moving: bool) -> f64 {
    let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
    let mut values: Vec<f32> = defs.iter().map(|d| d.default_value()).collect();
    let knob: Vec<usize> = SWEEPS[SMOOTHED..].iter().map(|s| at(defs, s.0)).collect();
    // (the same middle for both, so that the same layers are on)
    for (s, &k) in SWEEPS[SMOOTHED..].iter().zip(&knob) {
        values[k] = curve(0.125, s.1, s.2, s.3);
    }
    let mut sum = 0.0;
    let mut frames = |n: usize, vm: &mut patina::voice_manager::VoiceManager, knobs: &mut Knobs| {
        for i in 0..n {
            if i % block == 0 {
                if moving {
                    for (s, &k) in SWEEPS[SMOOTHED..].iter().zip(&knob) {
                        let mid = 0.125 + 0.02 * (i as f32 / RATE * 40.0).sin();
                        values[k] = curve(mid, s.1, s.2, s.3);
                    }
                }
                knobs.turn(defs, vm, |k| values[k]); //@base
                knobs.turn(defs, vm, block, |k| values[k]); //@head
            }
            knobs.glide(defs, vm); //@head
            sum += vm.render_next().0;
        }
    };
    frames(block, &mut vm, &mut knobs);
    for n in [40, 45, 52, 57, 60, 64, 67, 71] {
        host_params::note_on(&mut vm, 0, n, 0.8);
    }
    frames(24000, &mut vm, &mut knobs);
    let start = std::time::Instant::now();
    frames(96000, &mut vm, &mut knobs);
    let ns = start.elapsed().as_nanos() as f64 / 96000.0;
    assert!(std::hint::black_box(sum).is_finite());
    ns
}

/// One short note, 20 s of waiting, then 20 s of listening: the loudest sample, and the longest stretch under -60 dB
fn hiss(defs: &[ParamDef]) {
    let mut cases = vec![vec![], vec![("tape_wow", 0.2)], vec![("chorus_mode", 2.0)], vec![("chorus_mode", 2.0), ("chorus_hiss", 2.0)]];
    cases.extend([0.3, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0].map(|age| vec![("tape_age", age)]));
    cases.extend([0.3, 1.0].map(|drive| vec![("tape_age", 1.0), ("tape_drive", drive)]));
    for case in cases {
        let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
        let mut values: Vec<f32> = defs.iter().map(|d| d.default_value()).collect();
        for &(id, x) in &case {
            values[at(defs, id)] = x;
        }
        knobs.turn(defs, &mut vm, |k| values[k]); //@base
        knobs.turn(defs, &mut vm, BLOCK, |k| values[k]); //@head
        host_params::note_on(&mut vm, 0, 60, 0.8);
        let (mut loudest, mut rest, mut longest) = (0.0f32, 0usize, 0usize);
        for i in 0..(40.0 * RATE) as usize {
            if i == 24000 {
                host_params::note_off(&mut vm, 0, 60);
            }
            let (l, r) = vm.render_next();
            if i >= (20.0 * RATE) as usize {
                let peak = l.abs().max(r.abs());
                loudest = loudest.max(peak);
                rest = if peak > 1e-3 { 0 } else { rest + 1 };
                longest = longest.max(rest);
            }
        }
        println!("{case:?}: peak {:.1} dB, longest rest {:.2} s of 20", 20.0 * loudest.max(1e-9).log10(), longest as f32 / RATE);
    }
}

fn main() {
    let defs = host_params::param_defs();
    let to = std::env::args().nth(1).expect("OUTDIR or `time`");
    if to == "time" {
        for block in [64, 512] {
            for moving in [false, true] {
                println!("{block} {} {:.0}", if moving { "moving" } else { "still" }, cost(&defs, block, moving));
            }
        }
        return;
    }
    if to == "hiss" {
        return hiss(&defs);
    }
    if to == "pair" {
        let to = std::env::args().nth(2).expect("pair OUTDIR");
        std::fs::create_dir_all(&to).unwrap();
        for &(id, rest, far, also) in CHORDS {
            save(format!("{to}/chord-{id}.f32"), &chord(&defs, id, rest, far, also));
        }
        save(format!("{to}/echo-opens.f32"), &opening_echo(&defs));
        return;
    }
    std::fs::create_dir_all(&to).unwrap();
    for s in SWEEPS {
        for (name, every) in [("stairs", BLOCK), ("smooth", 1), ("still", 0)] {
            save(format!("{to}/{}.{name}.f32", s.0), &sweep(&defs, s, every));
        }
    }
}
