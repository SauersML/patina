//! Lab only: a preset loaded under a held note. How big is the step, against the same note without a load?
//! macro-magpie's half of jump.rs (rack-ranger's, which this is made from by magpie_jump.py): the sound that is loaded has a
//! macro on the knob ("macro"), or the same places without one ("plain"). Then Growler, which has two, from and to every other.
//! One line a case: kind, name, then in dB: the note's peak; the largest step between two samples and the largest
//! sample above 6 kHz, each for the note left alone (the louder of before and after), a hand that takes 0.1 s, and the load.
use patina::host_params::{self, Knobs, ParamDef};
use patina::macros::Wiring;
use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};

const RATE: f32 = 48000.0;
const BLOCK: usize = 512;
/// The load comes with this block for one knob, and with the later one for a patch, whose echo and reverb are full by then
const SOON: usize = 47;
const LATE: usize = 141;
/// Blocks a hand needs, and blocks looked at from the load on
const HAND: usize = 9;
const LOOK: usize = 14;

type Set = &'static [(&'static str, f32)];
const SAW: f32 = 2.0;
const ECHO: Set = &[("echo", 0.6), ("echo_time", 0.1), ("echo_feedback", 0.5)];
const ROOM: Set = &[("reverb_wet", 0.6)];
const COMP: Set = &[("comp_in", 1.0), ("comp_threshold", -30.0), ("comp_makeup", 6.0)];
const TAPE: Set = &[("tape_drive", 0.3)];
const NOISE: Set = &[("osc1_level", 0.0), ("noise_osc", 1.0), ("noise_cutoff", 500.0)];
const SUPER: Set = &[("osc1_level", 0.0), ("supersaw", 1.0)];
const LFO: Set = &[("lfo_pitch", 50.0), ("lfo_rate", 4.0)];

/// What a knob needs around it to be heard at all, and the note it is heard on
fn around(id: &str) -> (Set, u8) {
    match id {
        "resonance" | "vel_filter" => (&[("waveform", SAW), ("cutoff", 800.0)], 57),
        "cutoff" | "hpf" | "osc1_wave" => (&[("waveform", SAW)], 57),
        "pulse_width" => (&[("waveform", 1.0)], 69),
        "lfo_pwm" => (&[("waveform", 1.0), ("lfo_rate", 4.0)], 69),
        "lfo_rate" | "lfo_shape" => (LFO, 69),
        "lfo_pitch" => (&[("lfo_rate", 4.0)], 69),
        "lfo_filter" => (&[("lfo_rate", 4.0), ("cutoff", 800.0)], 69),
        "filter_env" => (&[("cutoff", 1000.0), ("filter_sustain", 1.0)], 69),
        "filter_sustain" | "filter_attack" | "filter_decay" => (&[("cutoff", 500.0), ("filter_env", 3.0), ("filter_sustain", 0.5)], 69),
        "attack" | "decay" => (&[("sustain", 0.5)], 69),
        "detune" | "osc2_pitch" | "osc2_wave" => (&[("osc1_level", 0.0), ("osc2_level", 1.0)], 69),
        "osc3_pitch" | "osc3_wave" => (&[("osc1_level", 0.0), ("osc3_level", 1.0)], 69),
        "osc2_level" | "osc3_level" | "sub" | "supersaw" => (&[("osc1_level", 0.0)], 69),
        "supersaw_detune" | "supersaw_mix" => (SUPER, 69),
        "ring" | "osc_fm" | "sync" => (&[("osc2_level", 0.3), ("osc2_pitch", 7.0)], 69),
        "noise_osc" => (&[("osc1_level", 0.0), ("noise_cutoff", 200.0)], 69),
        "noise_cutoff" | "noise_res" | "noise_mode" => (NOISE, 69),
        "key_track" => (&[("cutoff", 1000.0)], 93),
        "unison" | "spread" | "spread_mode" => (&[("unison", 4.0), ("unison_detune", 10.0)], 69),
        "unison_detune" => (&[("unison", 4.0)], 69),
        "width" => (&[("unison", 4.0), ("spread", 1.0), ("unison_detune", 10.0)], 69),
        "echo_time" | "echo_feedback" | "echo_tone" | "echo_pingpong" => (ECHO, 69),
        "reverb_decay" | "reverb_tone" | "reverb_pre" | "reverb_lowcut" => (ROOM, 69),
        "chorus_rate" | "chorus_depth" | "chorus_hiss" => (&[("chorus_mode", 1.0)], 69),
        "tape_wow" | "tape_flutter" | "tape_age" => (TAPE, 69),
        "tape_drive" => (&[("tape_wow", 0.2)], 69),
        "comp_threshold" | "comp_ratio" | "comp_attack" | "comp_release" | "comp_makeup" | "comp_mix" | "comp_sc_hpf" => (COMP, 69),
        "shaper_mode" => (&[("shaper", 12.0)], 69),
        _ if id.starts_with("bd_") || id.starts_with("dr_") => (&[("bd_decay", 1.0), ("bd_level", 1.0)], 36),
        _ if id.starts_with("sd_") => (&[("sd_decay", 1.0), ("sd_level", 1.0)], 38),
        _ if id.starts_with("rs_") => (&[("rs_level", 1.0)], 37),
        _ if id.starts_with("cp_") => (&[("cp_decay", 1.0), ("cp_level", 1.0)], 39),
        _ if id.starts_with("hh_") || id.starts_with("oh_") || id.starts_with("ch_") => (&[("oh_decay", 1.0), ("hh_level", 1.0)], 46),
        _ => (&[], 69),
    }
}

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

/// Two second-order high-passes at 6 kHz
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

/// Peak, largest step, largest sample above 6 kHz
type Heard = [f32; 3];
fn louder(a: Heard, b: Heard) -> Heard {
    std::array::from_fn(|i| a[i].max(b[i]))
}

struct Case {
    kind: &'static str,
    name: String,
    a: Vec<f32>,
    b: Vec<f32>,
    note: u8,
    load: usize,
    /// The macros before and after the load
    wires: [Wiring; 2],
}

/// The note under `a`, then under `b` once `moved` says so (0..1 of the way, by blocks since the load)
fn play(defs: &[ParamDef], c: &Case, phase: usize, moved: impl Fn(usize) -> f32) -> Heard {
    let (mut vm, mut knobs) = (host_params::engine(RATE), Knobs::new(defs));
    let mut values = c.a.clone();
    let drum = c.note < 57 && c.kind != "patch";
    let on = if drum { c.load * BLOCK - 4800 } else { 100 } + phase * 23;
    let (mut heard, mut last, mut high) = ([0.0f32; 3], [0.0f32; 2], [High::default(), High::default()]);
    for i in 0..(c.load + LOOK) * BLOCK {
        if i % BLOCK == 0 {
            let way = moved((i / BLOCK + 1).saturating_sub(c.load));
            knobs.wire(defs, &mut vm, &c.wires[(way > 0.0) as usize]);
            for (k, v) in values.iter_mut().enumerate() {
                *v = match &defs[k] {
                    _ if way == 0.0 => c.a[k],
                    _ if way == 1.0 => c.b[k],
                    ParamDef::Float(_) => c.a[k] + (c.b[k] - c.a[k]) * way,
                    ParamDef::Choice(_) => if way < 0.5 { c.a[k] } else { c.b[k] },
                };
            }
            knobs.turn(defs, &mut vm, BLOCK, |k| values[k]);
        }
        if i == on {
            host_params::note_on(&mut vm, if drum { 9 } else { 0 }, c.note, 0.8);
        }
        knobs.glide(defs, &mut vm);
        let (l, r) = vm.render_next();
        for (side, x) in [l, r].into_iter().enumerate() {
            let h = high[side].next(x);
            if i >= c.load * BLOCK {
                heard = louder(heard, [x.abs(), (x - last[side]).abs(), h.abs()]);
            }
            last[side] = x;
        }
    }
    heard
}

fn main() {
    let defs = host_params::param_defs();
    let mut cases = Vec::new();
    let none = Wiring::default();
    let wired = |line: &str| Wiring::of_patch(line).unwrap();
    // (knobs that glide in a plain load, some the engine smooths itself, and two of the desk)
    for (id, lo, hi) in [
        ("cutoff", 300.0, 9000.0), ("resonance", 0.0, 3.5), ("shaper", 0.0, 24.0), ("osc1_level", 0.2, 1.0), ("osc2_level", 0.0, 1.0),
        ("osc2_pitch", 0.0, 19.0), ("osc_fm", 0.0, 0.5), ("ring", 0.0, 1.0), ("pulse_width", 0.1, 0.5), ("noise_osc", 0.0, 1.0),
        ("drive", 1.0, 3.0), ("sustain", 0.2, 1.0), ("echo", 0.0, 0.8), ("reverb_wet", 0.0, 0.8),
    ] {
        let (also, note) = around(id);
        for (from, to) in [(lo, hi), (hi, lo)] {
            let (mut a, mut b) = (stage(&defs, also), stage(&defs, also));
            (a[at(&defs, id)], b[at(&defs, id)]) = (from, to);
            for v in [&mut a, &mut b] {
                v[at(&defs, "macro1")] = 1.0;
            }
            let line = format!("macro m=1 {id}={from}..{to}");
            for (kind, after) in [("plain", none), ("macro", wired(&line))] {
                let (a, b) = (a.clone(), b.clone());
                cases.push(Case { kind, name: format!("{id} {from}->{to}"), a, b, note, load: SOON, wires: [none, after] });
            }
        }
    }
    let bank: Vec<_> = patina::patch::FACTORY.iter().map(|(n, p)| (*n, host_params::patch_values(&defs, p).unwrap(), wired(p))).collect();
    let growler = bank.iter().find(|p| p.0 == "Growler").unwrap();
    for other in bank.iter().filter(|p| p.0 != "Growler") {
        for (from, to) in [(growler, other), (other, growler)] {
            let (a, b, wires) = (from.1.clone(), to.1.clone(), [from.2, to.2]);
            cases.push(Case { kind: "patch", name: format!("{}->{}", from.0, to.0), a, b, note: 57, load: LATE, wires });
        }
    }

    let (next, lines) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let threads = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(4);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(c) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (mut still, mut hand, mut load) = ([0.0; 3], [0.0; 3], [0.0; 3]);
                    // (the load meets the wave in five places)
                    for phase in 0..5 {
                        still = louder(still, play(&defs, c, phase, |_| 0.0));
                        still = louder(still, play(&defs, &Case { a: c.b.clone(), b: c.b.clone(), name: String::new(), wires: [c.wires[1]; 2], ..*c }, phase, |_| 0.0));
                        hand = louder(hand, play(&defs, c, phase, |n| (n as f32 / HAND as f32).min(1.0)));
                        load = louder(load, play(&defs, c, phase, |n| if n > 0 { 1.0 } else { 0.0 }));
                    }
                    let db = |x: f32| 20.0 * x.max(1e-6).log10();
                    let row = [still[0], still[1], hand[1], load[1], still[2], hand[2], load[2]].map(|x| format!("{:.1}", db(x)));
                    lines.lock().unwrap().push(format!("{}\t{}\t{}", c.kind, c.name, row.join("\t")));
                }
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    println!("{}", lines.join("\n"));
}
