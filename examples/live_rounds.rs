//! Lab only, never merged. The app's own player and engine on one thread, as
//! the audio callback runs them, with keys held so that every voice card
//! sounds. Each round is judged by itself, by the raw time of every block.
//!
//!     live_rounds SONG[@FROM..TO] ROUNDS RATE 10,24,32,48 [osc]
use patina::{audition::Audition, osc, song, voice_manager::VoiceManager};
use std::{hint::black_box, time::Instant};

const BLOCK: usize = 64;
/// 70 % of a block at 48 kHz.
const ROOM_US: f64 = 930.0;

fn sounding(vm: &VoiceManager) -> usize {
    vm.voices.iter().filter(|v| v.is_active()).count()
}

/// Press keys, on the panel's own sound, for every card the song leaves free.
fn fill(vm: &mut VoiceManager, next: &mut u8) {
    for _ in sounding(vm)..vm.voices.len() {
        let key = 30 + *next;
        *next = (*next + 1) % 72;
        vm.note_off(key);
        vm.note_on(key, 0.8);
    }
}

/// How long each block took, and the fewest cards that sounded in one.
fn play(path: &str, cards: usize, rate: f32, with_osc: bool) -> (Vec<f64>, usize) {
    let (file, range) = path.split_once('@').map_or((path, None), |(file, range)| (file, Some(range.to_string())));
    let mut song = song::load_song(file).unwrap_or_else(|e| panic!("{file}: {e}"));
    if range.is_some() {
        let part = Audition { range, ..Audition::default() };
        part.cut(&mut song).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    let last = song.events.last().map_or(0.0, |e| e.time);
    let seconds = 1.2 + last + song.tail_seconds.min(8.0);
    let mut vm = VoiceManager::new(rate, cards);
    let mut player = song::Player::new(&mut vm, song);
    let mut link = with_osc.then(|| osc::link(&mut vm));
    let blocks = (seconds * rate as f64) as usize / BLOCK;
    let mut us = Vec::with_capacity(blocks);
    let (mut least, mut next) = (usize::MAX, 0);
    for _ in 0..blocks {
        fill(&mut vm, &mut next);
        least = least.min(sounding(&vm));
        let start = Instant::now();
        if let Some((osc, _)) = link.as_mut() {
            osc.start_block();
        }
        for _ in 0..BLOCK {
            player.step(&mut vm);
            if let Some((osc, _)) = link.as_mut() {
                osc.step(&mut vm);
            }
            black_box(vm.render_next());
        }
        us.push(start.elapsed().as_nanos() as f64 / 1e3);
    }
    (us, least)
}

fn quantile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(p * (sorted.len() - 1) as f64).round() as usize]
}

#[derive(Default)]
struct Rounds {
    /// Of each round: the 99.9 % block, blocks over `ROOM_US`, blocks late.
    most: Vec<f64>,
    over: Vec<f64>,
    late: Vec<f64>,
    mean: Vec<f64>,
    /// Each block's fastest time over the rounds.
    best: Vec<f64>,
    least: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, rounds, rate) = (args[0].as_str(), args[1].parse::<usize>().unwrap(), args[2].parse::<f32>().unwrap());
    let cards: Vec<usize> = args[3].split(',').map(|n| n.parse().unwrap()).collect();
    let with_osc = args.get(4).is_some_and(|a| a == "osc");
    let budget = BLOCK as f64 / rate as f64 * 1e6;
    let mut all: Vec<Rounds> = cards.iter().map(|_| Rounds::default()).collect();
    println!("{path}, {rate} Hz, every card sounding, OSC {}, a block lasts {budget:.0} us", if with_osc { "open" } else { "off" });
    println!("round | cards | median us | 99.9 % | slowest | over {ROOM_US:.0} us | over {budget:.0} us");
    let mut blocks = 0;
    for round in 0..rounds {
        // (another one goes first each time)
        for k in 0..cards.len() {
            let i = (k + round) % cards.len();
            let (us, least) = play(path, cards[i], rate, with_osc);
            let over = |limit: f64| us.iter().filter(|u| **u > limit).count();
            let most = quantile(&us, 0.999);
            println!(
                "{} | {} | {:.0} | {most:.0} | {:.0} | {} | {}",
                round + 1,
                cards[i],
                quantile(&us, 0.5),
                quantile(&us, 1.0),
                over(ROOM_US),
                over(budget),
            );
            let r = &mut all[i];
            r.most.push(most);
            r.over.push(over(ROOM_US) as f64);
            r.late.push(over(budget) as f64);
            r.mean.push(us.iter().sum::<f64>() / us.len() as f64);
            r.least = least;
            if r.best.is_empty() {
                r.best = us.clone();
            }
            r.best.iter_mut().zip(&us).for_each(|(b, u)| *b = b.min(*u));
            blocks = us.len();
        }
    }
    println!("RESULT {path}, {rate} Hz, OSC {}, {rounds} rounds, {blocks} blocks each", if with_osc { "open" } else { "off" });
    println!("cards | 99.9 %: median of the rounds (least to most) | over {ROOM_US:.0}: median (least to most) | late: median (least to most) | fastest of all rounds: 99.9 %, slowest | fewest sounding");
    let span = |v: &[f64]| format!("{:.0} ({:.0} to {:.0})", quantile(v, 0.5), quantile(v, 0.0), quantile(v, 1.0));
    for (c, r) in cards.iter().zip(&all) {
        println!(
            "{c} | {} | {} | {} | {:.0}, {:.0} | {}",
            span(&r.most),
            span(&r.over),
            span(&r.late),
            quantile(&r.best, 0.999),
            quantile(&r.best, 1.0),
            r.least,
        );
    }
    // (`--watch` starts a second engine three seconds back)
    for (c, r) in cards.iter().zip(&all) {
        let speed = budget / quantile(&r.mean, 0.5);
        println!("SPEED {c} cards: {speed:.2} times faster than time, 3 s are caught up in {:.2} s", 3.0 / (speed - 1.0));
    }
    // The rule, fixed before the run (it is meant for 48 kHz)
    let ten = quantile(&all[0].late, 1.0);
    for (c, r) in cards.iter().zip(&all) {
        let (fits, late) = (quantile(&r.most, 0.5) < ROOM_US, quantile(&r.late, 0.5) <= ten);
        println!("RULE {c} cards: 99.9 % under {ROOM_US:.0} us: {fits}; late no more often than the worst round with {}: {late}", cards[0]);
    }
}
