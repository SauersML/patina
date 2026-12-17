//! Lab only, never merged. A whole song and ten keys held by hand, on one thread as the audio callback runs them,
//! 64 frames at a time at 48 kHz: how many blocks take longer than they last, with 10 voice cards (twice, that's the
//! noise of the machine), with 32 of which 12 are for held notes only, with 20, and with 32.
//!
//!     live_late2 ROUNDS SONG...
use patina::{song, voice_manager::VoiceManager};
use std::{hint::black_box, time::Instant};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 64;
/// How long a block lasts, in microseconds.
const LASTS: f64 = BLOCK as f64 / RATE as f64 * 1e6;
/// Two runs with 10 come first: today's, and today's again.
/// (all, and how many of them for held notes only)
const CARDS: [(usize, usize); 5] = [(10, 0), (10, 0), (32, 12), (20, 0), (32, 0)];
const KEYS: [u8; 10] = [40, 47, 52, 55, 59, 64, 67, 71, 74, 79];

/// How long each block took, and the most cards that sounded in one.
fn play(path: &str, (cards, for_held): (usize, usize)) -> (Vec<f64>, usize) {
    let mut read = song::load_song_with_patch(path, None).unwrap_or_else(|e| panic!("{path}: {e}"));
    let last = read.events.last().map_or(0.0, |e| e.time);
    let mut vm = VoiceManager::new(RATE, cards);
    vm.keep_for_held(for_held);
    vm.nobody_listens = true;
    let mut player = song::Player::new(&mut vm, read.copy_to_play());
    let blocks = ((last - player.place()) * RATE as f64) as usize / BLOCK;
    let (mut us, mut most) = (Vec::with_capacity(blocks), 0);
    // (the hands take the chord again every two seconds, or a busy song would soon have all of it with ten cards)
    let again = 2 * RATE as usize / BLOCK;
    for block in 0..blocks {
        if block % again == 0 {
            KEYS.iter().for_each(|&key| vm.note_off(key));
            KEYS.iter().for_each(|&key| vm.note_on(key, 0.8));
        }
        let start = Instant::now();
        vm.nobody_listens = false;
        for _ in 0..BLOCK {
            player.step(&mut vm);
            black_box(vm.render_next());
        }
        us.push(start.elapsed().as_nanos() as f64 / 1e3);
        most = most.max(vm.voices.iter().filter(|v| v.is_active()).count());
    }
    (us, most)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let rounds: usize = args.next().unwrap().parse().unwrap();
    let songs: Vec<String> = args.collect();
    println!("a block lasts {LASTS:.0} us");
    println!("song | round | cards | most sounding | median us | 99.9 % | slowest | late | of");
    let mut fits = [true; CARDS.len()];
    for path in &songs {
        let mut late = [0usize; CARDS.len()];
        let mut best: [Vec<f64>; CARDS.len()] = Default::default();
        for round in 0..rounds {
            // (another one goes first each time)
            for k in 0..CARDS.len() {
                let i = (k + round) % CARDS.len();
                let (us, most) = play(path, CARDS[i]);
                let over = us.iter().filter(|u| **u > LASTS).count();
                late[i] += over;
                if best[i].is_empty() {
                    best[i] = us.clone();
                }
                best[i].iter_mut().zip(&us).for_each(|(b, u)| *b = b.min(*u));
                let mut sorted = us;
                sorted.sort_by(f64::total_cmp);
                let at = |p: f64| sorted[(p * (sorted.len() - 1) as f64).round() as usize];
                println!(
                    "{path} | {} | {:?} | {most} | {:.0} | {:.0} | {:.0} | {over} | {}",
                    round + 1,
                    CARDS[i],
                    at(0.5),
                    at(0.999),
                    at(1.0),
                    sorted.len()
                );
            }
        }
        // The rule, fixed before the run: no more late blocks in all rounds together than ten cards have on average,
        // plus what the two runs with ten differ by.
        let noise = late[0].abs_diff(late[1]) as f64;
        let limit = (late[0] + late[1]) as f64 / 2.0 + noise;
        for i in 0..CARDS.len() {
            let ok = late[i] as f64 <= limit;
            fits[i] &= ok || i < 2;
            // (each block's fastest of all rounds: what the engine needs, without the machine's hiccups)
            best[i].sort_by(f64::total_cmp);
            let at = |p: f64| best[i][(p * (best[i].len() - 1) as f64).round() as usize];
            println!(
                "SONG {path} | {:?} cards | late {} (limit {limit:.1}) | {} | fastest of the rounds: 99.9 % {:.0} us, slowest {:.0} us",
                CARDS[i],
                late[i],
                if i < 2 { "today" } else if ok { "fits" } else { "too many" },
                at(0.999),
                at(1.0)
            );
        }
    }
    for i in 2..CARDS.len() {
        println!("RULE {:?} cards: {}", CARDS[i], if fits[i] { "no more late blocks than ten, in every song" } else { "more late blocks than ten" });
    }
}
