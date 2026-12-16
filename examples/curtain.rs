//! What a plug-in costs its host: the time to open it, its memory, and its
//! slowest 64 frames with the pedal down: ten keys in one sample, ten keys
//! over 10 ms as hands strike them, and one key at a time.
//! curtain N (0 the synth, 1 the guitar, 2 the piano).
use patina::host_params::{self, Knobs};
use patina::stage::PLUGS;
use patina::voice_manager::VoiceManager;
use std::time::Instant;

const CHORD: [u8; 10] = [40, 45, 52, 57, 60, 64, 67, 69, 72, 76];

fn resident_mb() -> f64 {
    let me = std::process::id().to_string();
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &me]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse::<f64>().unwrap() * 1024.0 / 1e6
}

/// Each of `blocks` times 64 frames, in us; key i comes `gap` samples after
/// the one before it.
fn play(vm: &mut VoiceManager, keys: &[u8], gap: usize, blocks: usize) -> Vec<f64> {
    let mut next = 0;
    let times = (0..blocks)
        .map(|block| {
            let start = Instant::now();
            for i in block * 64..block * 64 + 64 {
                while next < keys.len() && next * gap <= i {
                    host_params::note_on(vm, 0, keys[next], 0.8);
                    next += 1;
                }
                std::hint::black_box(vm.render_next());
            }
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    for &key in keys {
        host_params::note_off(vm, 0, key);
    }
    times
}

/// Six keys up and six others down ten frames later, without the pedal: what a
/// hand does between two barre chords.
fn change(vm: &mut VoiceManager, from: &[u8], to: &[u8], blocks: usize) -> Vec<f64> {
    (0..blocks)
        .map(|block| {
            let start = Instant::now();
            for i in 0..64 {
                if block == 0 && i == 0 {
                    from.iter().for_each(|&key| host_params::note_off(vm, 0, key));
                }
                if block == 0 && i == 10 {
                    to.iter().for_each(|&key| host_params::note_on(vm, 0, key, 0.8));
                }
                std::hint::black_box(vm.render_next());
            }
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect()
}

fn slowest(times: &[f64]) -> f64 {
    times.iter().copied().fold(0.0, f64::max)
}

/// Each block's middle time over the rounds. What the plug-in costs comes back
/// at the same block in every round; what the machine does in between doesn't.
fn steady(rounds: &[Vec<f64>]) -> Vec<f64> {
    (0..rounds[0].len())
        .map(|block| {
            let mut times: Vec<f64> = rounds.iter().map(|r| r[block]).collect();
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        })
        .collect()
}

fn main() {
    let plug = PLUGS[std::env::args().nth(1).unwrap().parse::<usize>().unwrap()];
    let before = resident_mb();
    let mut open = Vec::new();
    for n in 1..=4 {
        let start = Instant::now();
        let first = plug.engine(48_000.0);
        let one = start.elapsed().as_secs_f64();
        // (an instance has two engines: one plays, one waits for the next stop)
        open.push([first, plug.engine(48_000.0)]);
        let both = start.elapsed().as_secs_f64();
        println!("{} number {n}: one engine {one:.4} s, both {both:.4} s, {:.0} MB with those before it", plug.name, resident_mb() - before);
    }
    let (pedalled, dry) = open.split_at_mut(2);
    let defs = plug.param_defs();
    for (sound, name) in plug.presets().into_iter().enumerate().take(plug.sounds.len().max(1)) {
        // (each on an instance of its own: with the foot down, the last sound
        // would go on ringing under this one)
        let vm = &mut pedalled[sound][0];
        let at = plug.preset(&defs, sound).unwrap();
        Knobs::new(&defs).turn(&defs, vm, 0, |i| at[i]);
        vm.set_pedal(1.0);
        println!("{name}, us for 64 frames (1333 are there), nine rounds each:");
        for (how, gap) in [("in one sample", 0), ("over 10 ms", 53)] {
            let rounds: Vec<Vec<f64>> = (0..9u8).map(|round| play(vm, &CHORD.map(|key| key + round % 2), gap, 750)).collect();
            let worst: Vec<f64> = rounds.iter().map(|times| slowest(times)).collect();
            // (the first round also has what happens only once)
            let every = steady(&rounds[1..]);
            let at = every.iter().position(|&t| t == slowest(&every)).unwrap();
            let mut middle = every.clone();
            middle.sort_by(f64::total_cmp);
            let mean = every.iter().sum::<f64>() / every.len() as f64;
            println!("  ten keys {how}: SLOWEST IN EVERY ROUND {:.0} (block {at}), median {:.0}, mean {mean:.0}", every[at], middle[375]);
            println!("    first blocks {:.0?}; slowest of each round, interruptions included {worst:.0?}", &every[..10]);
        }
        // the next chord, on an instance of its own without the foot
        {
            let vm = &mut dry[sound][0];
            Knobs::new(&defs).turn(&defs, vm, 0, |i| at[i]);
            let (f, g) = ([41, 48, 53, 57, 60, 65], [43, 50, 55, 59, 62, 67]);
            let rounds: Vec<Vec<f64>> = (0..10).map(|round| if round % 2 == 0 { change(vm, &g, &f, 200) } else { change(vm, &f, &g, 200) }).collect();
            let every = steady(&rounds[1..]);
            let at = every.iter().position(|&t| t == slowest(&every)).unwrap();
            println!("  six keys up, six down ten frames later: SLOWEST IN EVERY ROUND {:.0} (block {at}), first blocks {:.0?}", every[at], &every[..10]);
        }
        // one key: a new pitch on a ringing string (on the guitar a new fret),
        // then the same pitch over and over. The block of the strike, the
        // slowest after it, the middle one.
        let show = |rounds: &[Vec<f64>]| {
            let mut times = steady(rounds);
            let (strike, after) = (times[0], slowest(&times[1..]));
            times.sort_by(f64::total_cmp);
            format!("{strike:.0}/{after:.0}/{:.0}", times[50])
        };
        for (low, high) in [(41, 43), (46, 48), (51, 53), (56, 58), (60, 62), (65, 67)] {
            let new: Vec<Vec<f64>> = [low, high, low, high, low, high, low, high].iter().map(|&key| play(vm, &[key], 0, 100)).collect();
            let again: Vec<Vec<f64>> = (0..7).map(|_| play(vm, &[high], 0, 100)).collect();
            println!("  keys {low} and {high} in turn: {}   {high} again: {}", show(&new[1..]), show(&again));
        }
    }
}
