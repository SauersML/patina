//! A throwaway: a whole song on one thread, block by block, each block's
//! fastest time of RUNS.   whole SONG RUNS
use patina::song;
use std::{hint::black_box, time::Instant};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 64;

/// Seconds since the machine started, to find the playing in a profile.
fn uptime() -> String {
    let all = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
    all.split(' ').next().unwrap_or("0").to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let runs: usize = args[2].parse().unwrap();
    let t = Instant::now();
    let song = song::load_song(&args[1]).expect("song");
    println!("load {:.3}", t.elapsed().as_secs_f64());
    let mut best: Vec<f64> = Vec::new();
    let number = |s: &str| s.parse::<f64>().unwrap();
    let span = std::env::var("SPAN").ok().map(|s| s.split_once("..").map(|(a, b)| (number(a), number(b))).unwrap());
    for run in 0..runs {
        let t = Instant::now();
        let mut engine = song::render_offline(&song, RATE as f32);
        println!("ready {:.3}", t.elapsed().as_secs_f64());
        if span.is_none() {
            println!("from {}", uptime());
        }
        let (mut n, mut more) = (0, true);
        while more {
            if let Some((a, b)) = span {
                let at = (n * BLOCK) as f64 / RATE;
                let step = BLOCK as f64 / RATE;
                if at >= a && at < a + step {
                    println!("from {}", uptime());
                }
                if at >= b {
                    break;
                }
            }
            let t = Instant::now();
            for _ in 0..BLOCK {
                match engine.next() {
                    Some(frame) => _ = black_box(frame),
                    None => more = false,
                }
            }
            let us = t.elapsed().as_nanos() as f64 / 1e3;
            if run == 0 {
                best.push(us);
            } else {
                best[n] = best[n].min(us);
            }
            n += 1;
        }
        println!("to {}", uptime());
    }
    let mut order: Vec<usize> = (0..best.len()).collect();
    order.sort_by(|a, b| best[*b].total_cmp(&best[*a]));
    println!("blocks {}", best.len());
    println!("mean {:.2}", best.iter().sum::<f64>() / best.len() as f64);
    for (name, share) in [("half", 0.5), ("p99", 0.01), ("p999", 0.001)] {
        println!("{name} {:.1}", best[order[(order.len() as f64 * share) as usize]]);
    }
    for limit in [1000.0, 1333.0] {
        println!("over{limit} {}", best.iter().filter(|v| **v > limit).count());
    }
    if std::env::var("LATE").is_ok() {
        for (i, us) in best.iter().enumerate().filter(|b| *b.1 > 1333.0) {
            println!("late block {i} sample {} {us:.0}", i * BLOCK);
        }
    }
    if let Ok(w) = std::env::var("WINDOWS") {
        let len = (number(&w) * RATE / BLOCK as f64) as usize;
        for (i, part) in best.chunks(len).enumerate() {
            let late = part.iter().filter(|v| **v > 1333.0).count();
            let most = part.iter().fold(0.0f64, |m, v| m.max(*v));
            println!("window {:.0} s: mean {:.0} late {late} most {most:.0}", i as f64 * number(&w), part.iter().sum::<f64>() / part.len() as f64);
        }
    }
    // the slowest, and the next ones that are elsewhere in the song
    let mut shown: Vec<usize> = Vec::new();
    for &i in &order {
        if shown.iter().all(|j| i.abs_diff(*j) > 750) {
            println!("slow {:.0} {:.3}", best[i], (i * BLOCK) as f64 / RATE);
            shown.push(i);
        }
        if shown.len() == 3 {
            break;
        }
    }
}
