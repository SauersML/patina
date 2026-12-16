//! Lab only, never merged. The app's own player and engine on one thread, as
//! the audio callback runs them, every 64-frame buffer timed (it lasts 1333 us
//! at 48 kHz).
//!
//!     live_cards survey SONG                       one pass with 64 cards
//!     live_cards turns SONG ROUNDS RATE 10,32 [LIMIT_US FALLBACK]
//!     live_cards full SONG ROUNDS RATE 10,32       the same, with keys held so that every card sounds
//!     live_cards rest ROUNDS 10,32                 nothing playing; and with OSC open
use patina::{osc, song, voice_manager::VoiceManager};
use std::{hint::black_box, time::Instant};

const BLOCK: usize = 64;

struct Pass {
    us: Vec<f64>,
    peak: usize,
    /// The fewest cards that sounded in any buffer.
    least: usize,
    held: u32,
    tails: u32,
}

fn load(path: &str) -> song::Song {
    match song::load_song(path) {
        Ok(song) => song,
        Err(e) => {
            println!("SKIP {path}: {e}");
            std::process::exit(0);
        }
    }
}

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

fn play(path: &str, cards: usize, rate: f32, full: bool) -> Pass {
    let song = load(path);
    let last = song.events.last().map_or(0.0, |e| e.time);
    let seconds = 1.2 + last + song.tail_seconds.min(8.0);
    let mut vm = VoiceManager::new(rate, cards);
    let mut player = song::Player::new(&mut vm, song);
    let blocks = (seconds * rate as f64) as usize / BLOCK;
    let mut us = Vec::with_capacity(blocks);
    let (mut peak, mut least, mut next) = (0, usize::MAX, 0);
    for _ in 0..blocks {
        if full {
            fill(&mut vm, &mut next);
        }
        least = least.min(sounding(&vm));
        let start = Instant::now();
        for _ in 0..BLOCK {
            player.step(&mut vm);
            black_box(vm.render_next());
        }
        us.push(start.elapsed().as_nanos() as f64 / 1e3);
        peak = peak.max(sounding(&vm));
    }
    let steals = vm.voice_steals();
    Pass {
        us,
        peak,
        least,
        held: steals.iter().filter(|s| !s.head).map(|s| s.held).sum(),
        tails: steals.iter().filter(|s| !s.head).map(|s| s.tails).sum(),
    }
}

fn rest(cards: usize, with_osc: bool) -> Vec<f64> {
    let mut vm = VoiceManager::new(48_000.0, cards);
    let mut link = with_osc.then(|| osc::link(&mut vm));
    (0..15 * 750)
        .map(|_| {
            let start = Instant::now();
            if let Some((player, _)) = link.as_mut() {
                player.start_block();
            }
            for _ in 0..BLOCK {
                if let Some((player, _)) = link.as_mut() {
                    player.step(&mut vm);
                }
                black_box(vm.render_next());
            }
            start.elapsed().as_nanos() as f64 / 1e3
        })
        .collect()
}

/// Each buffer's fastest time so far: the engine's own cost, without the machine's.
fn keep(best: &mut Vec<f64>, us: &[f64]) {
    if best.is_empty() {
        best.extend_from_slice(us);
    }
    best.iter_mut().zip(us).for_each(|(b, u)| *b = b.min(*u));
}

fn worst(us: &[f64]) -> (usize, f64) {
    us.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default()
}

fn quantile(us: &[f64], p: f64) -> f64 {
    let mut sorted = us.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(p * (sorted.len() - 1) as f64) as usize]
}

fn mean(us: &[f64]) -> f64 {
    us.iter().sum::<f64>() / us.len() as f64
}

/// Play `cards` in turns, `rounds` times over; the slowest buffer of the last.
/// After twelve minutes no new round begins.
fn turns(path: &str, rounds: usize, rate: f32, cards: &[usize], full: bool) -> f64 {
    let (from, mut done) = (Instant::now(), 0);
    let budget = BLOCK as f64 / rate as f64 * 1e6;
    let mut best = vec![Vec::new(); cards.len()];
    let mut raw = vec![Vec::new(); cards.len()];
    let mut late = vec![Vec::new(); cards.len()];
    let mut cut = vec![(0, 0, 0, 0); cards.len()];
    for _ in 0..rounds {
        if done > 0 && from.elapsed().as_secs() > 720 {
            break;
        }
        done += 1;
        for (i, &c) in cards.iter().enumerate() {
            let p = play(path, c, rate, full);
            keep(&mut best[i], &p.us);
            raw[i].push(worst(&p.us).1.round());
            late[i].push(p.us.iter().filter(|u| **u > budget).count());
            cut[i] = (p.peak, p.held, p.tails, p.least);
        }
    }
    let what = if full { ", keys held so that every card sounds" } else { "" };
    println!("{path}{what}, {rate} Hz, {done} rounds in turns, a buffer lasts {budget:.0} us");
    println!("cards | mean us | median | 99.9 % | slowest | at s | share | most at once | held cut | tails cut");
    for (i, c) in cards.iter().enumerate() {
        let (at, slowest) = worst(&best[i]);
        println!(
            "{c} | {:.0} | {:.0} | {:.0} | {slowest:.0} | {:.1} | {:.0} % | {} | {} | {}",
            mean(&best[i]),
            quantile(&best[i], 0.5),
            quantile(&best[i], 0.999),
            (at * BLOCK) as f64 / rate as f64 - 1.2,
            100.0 * slowest / budget,
            cut[i].0,
            cut[i].1,
            cut[i].2,
        );
        println!("   each round alone: slowest {:?} us, buffers late {:?}", raw[i], late[i]);
        println!("   fewest cards sounding in a buffer: {}", cut[i].3);
    }
    best.last().map_or(0.0, |b| worst(b).1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let list = |s: &str| s.split(',').map(|n| n.parse().expect("cards")).collect::<Vec<usize>>();
    match args[..] {
        ["survey", path] => {
            let p = play(path, 64, 48_000.0, false);
            let (at, slowest) = worst(&p.us);
            println!(
                "SONG {path} | most at once {} | slowest {slowest:.0} us at {:.1} s | 99.9 % {:.0} | median {:.0} | cut with 64: {} held, {} tails",
                p.peak,
                (at * BLOCK) as f64 / 48_000.0 - 1.2,
                quantile(&p.us, 0.999),
                quantile(&p.us, 0.5),
                p.held,
                p.tails,
            );
        }
        ["turns", path, rounds, rate, cards] => {
            turns(path, rounds.parse().unwrap(), rate.parse().unwrap(), &list(cards), false);
        }
        ["full", path, rounds, rate, cards] => {
            turns(path, rounds.parse().unwrap(), rate.parse().unwrap(), &list(cards), true);
        }
        ["turns", path, rounds, rate, cards, limit, fallback] => {
            let (rounds, rate) = (rounds.parse().unwrap(), rate.parse().unwrap());
            let slowest = turns(path, rounds, rate, &list(cards), false);
            if slowest > limit.parse::<f64>().unwrap() {
                println!("{slowest:.0} us is over {limit}: the fallback");
                turns(path, rounds, rate, &list(fallback), false);
            } else {
                println!("{slowest:.0} us is within {limit}");
            }
        }
        ["rest", rounds, cards] => {
            let cards = list(cards);
            println!("at rest: cards | OSC | mean us | median | slowest (of 64 frames)");
            for with_osc in [false, true] {
                let mut best = vec![Vec::new(); cards.len()];
                for _ in 0..rounds.parse::<usize>().unwrap() {
                    for (i, &c) in cards.iter().enumerate() {
                        keep(&mut best[i], &rest(c, with_osc));
                    }
                }
                for (c, b) in cards.iter().zip(&best) {
                    let osc = if with_osc { "open" } else { "off" };
                    println!("{c} | {osc} | {:.2} | {:.2} | {:.1}", mean(b), quantile(b, 0.5), worst(b).1);
                }
            }
        }
        _ => panic!("survey SONG | turns SONG ROUNDS RATE CARDS [LIMIT FALLBACK] | rest ROUNDS CARDS"),
    }
}
