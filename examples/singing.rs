//! How well does a song understand what is hummed into it?
//!
//!   cargo run --release --no-default-features --example singing
//!       made-up people who sing known lines over known songs: exactly, so-so and badly.
//!       First only their notes (thousands of lines), then with a voice.
//!   ... --example singing -- AVP_Dataset
//!       real people doing drums with their mouths (Delgado et al., CC BY 4.0,
//!       https://zenodo.org/records/5036529): the hits found, and which drum they were
//!
//! The rival is what most programs do: the nearest semitone and the nearest sixteenth.
use patina::hand::Hand;
use patina::sing::sung::{self, Clock, Sung};
use patina::rng::Rng;
use patina::sing::{self, echo, hits, Take};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

const RATE: u32 = 44100;
/// How late people are, seconds.
const LATE: f64 = 0.05;

struct Singer {
    name: &'static str,
    /// How exactly: semitones, seconds.
    pitch: f64,
    time: f64,
}

const SINGERS: [Singer; 4] = [
    Singer { name: "exact", pitch: 0.10, time: 0.012 },
    Singer { name: "good", pitch: 0.18, time: 0.022 },
    Singer { name: "so-so", pitch: 0.28, time: 0.034 },
    Singer { name: "rough", pitch: 0.40, time: 0.050 },
];

fn normal(rng: &mut Rng) -> f64 {
    let (a, b) = (rng.unipolar().max(1e-9) as f64, rng.unipolar() as f64);
    (-2.0 * a.ln()).sqrt() * (TAU * b).cos()
}

fn below(rng: &mut Rng, n: usize) -> usize {
    ((rng.unipolar() * n as f32) as usize).min(n - 1)
}

/// A song of four chords, and a line over them.
struct Piece {
    bpm: f64,
    chords: [[i32; 3]; 4],
    /// Twelfths of a beat from the start, length, key; and whether it is outside the scale.
    line: Vec<(i64, i64, i32, bool)>,
}

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

fn piece(rng: &mut Rng, outside: f64) -> Piece {
    let root = below(rng, 12) as i32;
    let step = |n: i32| 12 * n.div_euclid(7) + MAJOR[n.rem_euclid(7) as usize];
    let plans = [[0, 4, 5, 3], [5, 3, 0, 4], [0, 5, 3, 4], [1, 4, 0, 5], [0, 3, 4, 0]];
    let chords = plans[below(rng, plans.len())].map(|n| [n, n + 2, n + 4].map(|n| 48 + root + step(n)));
    let rhythms: [&[i64]; 7] = [&[12, 12], &[12, 6, 6], &[6, 6, 12], &[18, 6], &[6, 6, 6, 6], &[6, 12, 6], &[3, 3, 6, 12]];
    let (mut line, mut at, mut n) = (Vec::new(), 0, below(rng, 7) as i32);
    while at < 16 * 12 {
        // (now and then a beat of triplets, or a rest)
        let kind = rng.unipolar();
        let rhythm: &[i64] = if kind < 0.1 { &[4, 4, 4, 12] } else { rhythms[below(rng, rhythms.len())] };
        for &length in rhythm {
            n = (n + [-2, -1, -1, 0, 1, 1, 2, 4, -3][below(rng, 9)]).clamp(-3, 11);
            // (from F2 to F#5: that is where people hum)
            let mut key = 48 + root + step(n);
            let is_out = (rng.unipolar() as f64) < outside && !MAJOR.contains(&(key + 1 - root).rem_euclid(12));
            key += is_out as i32;
            if rng.unipolar() > 0.08 {
                line.push((at, length, key, is_out));
            }
            at += length;
        }
    }
    Piece { bpm: 70.0 + 80.0 * rng.unipolar() as f64, chords, line }
}

struct Steady(f64);

impl Clock for Steady {
    fn secs(&self, beat: f64) -> f64 {
        beat * 60.0 / self.0
    }
    fn beat(&self, secs: f64) -> f64 {
        secs * self.0 / 60.0
    }
}

/// The line as this singer sings it from beat 16 on.
fn sing(piece: &Piece, singer: &Singer, rng: &mut Rng) -> Vec<Sung> {
    let clock = Steady(piece.bpm);
    let (off, late) = (0.12 * normal(rng), LATE + 0.025 * normal(rng));
    let mut last = 0.0f64;
    let note = |&(at, length, key, _): &(i64, i64, i32, bool)| {
        let start = clock.secs(16.0 + at as f64 / 12.0) + late + singer.time * normal(rng);
        let end = clock.secs(16.0 + (at + length) as f64 / 12.0) + late - 0.04 + 0.03 * normal(rng);
        let start = start.max(last + 0.02);
        last = end.max(start + 0.06);
        Sung { start, end: last, pitch: key as f64 + off + singer.pitch * normal(rng), level: -20.0 + 2.0 * normal(rng) }
    };
    piece.line.iter().map(note).collect()
}

fn share(a: usize, b: usize) -> f64 {
    100.0 * a as f64 / b.max(1) as f64
}

/// Only the notes: what is the key, and what is the beat?
fn meant() {
    println!("What was meant, in percent of all notes (rival: nearest semitone, nearest sixteenth, and it");
    println!("knows that people are {:.0} ms late)", 1e3 * LATE);
    println!("{:<8} {:>7} {:>7}   {:>7} {:>7}   {:>9} {:>7}", "singer", "key", "rival", "beat", "rival", "outsiders", "rival");
    for singer in &SINGERS {
        let mut rng = Rng::new(1);
        let (mut notes, mut keys, mut near, mut beats, mut near_beat) = (0, 0, 0, 0, 0);
        let (mut out, mut out_kept, mut out_near) = (0, 0, 0);
        for _ in 0..1500 {
            let piece = piece(&mut rng, 0.08);
            let sung = sing(&piece, singer, &mut rng);
            let mut classes = [0.0; 12];
            piece.chords.iter().flatten().for_each(|key| classes[key.rem_euclid(12) as usize] += 2.0);
            let chord = |at: i64| piece.chords[(at / 48).rem_euclid(4) as usize].to_vec();
            let sounding: Vec<Vec<i32>> = piece.line.iter().map(|n| chord(n.0)).collect();
            let meant = sung::keys(&sung, &classes, &sounding).keys;
            let clock = Steady(piece.bpm);
            let places = sung::beats(&sung, &clock, 0.5, 0.0).places;
            for (k, &(at, _, key, is_out)) in piece.line.iter().enumerate() {
                let nearest = sung[k].pitch.round() as i32;
                notes += 1;
                keys += (meant[k] == key) as usize;
                near += (nearest == key) as usize;
                beats += (places[k] == Some(16 * 12 + at)) as usize;
                near_beat += ((clock.beat(sung[k].start - LATE) * 4.0).round() as i64 * 3 == 16 * 12 + at) as usize;
                if is_out {
                    out += 1;
                    out_kept += (meant[k] == key) as usize;
                    out_near += (nearest == key) as usize;
                }
            }
        }
        println!(
            "{:<8} {:>7.1} {:>7.1}   {:>7.1} {:>7.1}   {:>9.1} {:>7.1}",
            singer.name, share(keys, notes), share(near, notes), share(beats, notes), share(near_beat, notes), share(out_kept, out), share(out_near, out)
        );
    }
}

/// A voice: scoops up to its notes, wavers, takes a breath, and begins some with a
/// consonant.
fn voice(sung: &[Sung], from: f64, rng: &mut Rng) -> Vec<f32> {
    let secs = sung.last().map_or(0.0, |s| s.end) - from + 0.4;
    let begins: Vec<f64> = sung.iter().map(|_| if rng.unipolar() < 0.5 { 0.05 } else { 0.0 }).collect();
    let (mut phase, mut k, mut hiss) = (0.0f64, 0, 0.0f64);
    let sample = |i: usize| {
        let t = from + i as f64 / RATE as f64;
        while k + 1 < sung.len() && t >= sung[k + 1].start - begins[k + 1] {
            k += 1;
        }
        let s = &sung[k];
        let noise = rng.bipolar() as f64;
        hiss = noise - 0.5 * hiss;
        if t < s.start {
            let consonant = t >= s.start - begins[k] && t < s.start - 0.01;
            return if consonant { 0.03 * hiss as f32 } else { 0.0005 * noise as f32 };
        }
        let (into, left) = (t - s.start, s.end - t);
        let glide = match k.checked_sub(1).map(|k| &sung[k]) {
            Some(last) if s.start - last.end < 0.05 && begins[k] == 0.0 => (last.pitch - s.pitch) * (-into / 0.025).exp(),
            _ => -1.2 * (-into / 0.03).exp(),
        };
        let waver = if s.end - s.start > 0.4 { 0.35 * ((into - 0.2) / 0.2).clamp(0.0, 1.0) } else { 0.0 };
        let pitch = s.pitch + glide + waver * (TAU * 5.4 * into).sin() + 0.06 * (TAU * 0.7 * t).sin();
        let hz = 440.0 * 2f64.powf((pitch - 69.0) / 12.0);
        phase = (phase + hz / RATE as f64).fract();
        let tone: f64 = (1..=14)
            .map(|h| {
                let f = h as f64 * hz;
                let formant = |at: f64, width: f64| 1.0 / (1.0 + ((f - at) / width).powi(2));
                (TAU * h as f64 * phase).sin() * (0.08 + formant(500.0, 180.0) + 0.5 * formant(1500.0, 250.0)) / (h as f64).sqrt()
            })
            .sum();
        let ease = (into / 0.015).min(left / 0.03).clamp(0.0, 1.0);
        (10f64.powf((s.level + 6.0) / 20.0) * ease * (tone + 0.02 * noise)) as f32 + 0.0005 * noise as f32
    };
    (0..(secs * RATE as f64) as usize).map(sample).collect()
}

fn power(x: &[f32]) -> f64 {
    x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>()
}

/// What a microphone gets of the song from two loudspeakers in a room, `loud` dB over the
/// voice; `late` seconds after it was played.
fn room(played: &[Vec<f32>; 2], voice: &[f32], loud: f64, late: f64, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0f32; voice.len()];
    for side in played {
        // (the first sound, a few walls, and what is left of it after that)
        for k in 0..160 {
            let t = if k == 0 { 0.0 } else { 0.12 * rng.unipolar() as f64 };
            let level = if k == 0 { 1.0 } else { 0.25 * rng.bipolar() * (-t / 0.03).exp() as f32 };
            let at = ((late + t + 0.0004) * RATE as f64) as usize;
            out[at..].iter_mut().zip(side).for_each(|(out, x)| *out += level * x);
        }
    }
    let level = (power(voice) / power(&out).max(1e-12) * 10f64.powf(loud / 10.0)).sqrt() as f32;
    out.iter_mut().for_each(|x| *x *= level);
    out
}

const LINES: usize = 40;
const FEW: usize = 8;

/// How the song is heard while somebody sings.
#[derive(Clone, Copy, PartialEq)]
enum Song {
    Headphones,
    /// So many dB over the voice; and whether it is taken out again.
    Loudspeakers(f64, bool),
}

/// With a voice, from the sound to the line in the text.
fn heard(how: Song) {
    match how {
        Song::Headphones => println!("\nWith a voice, from the sound to the text ({LINES} lines each)"),
        Song::Loudspeakers(loud, out) => {
            println!("\nThe same, and the song from loudspeakers, {loud} dB over the voice{}", if out { ", taken out" } else { "" })
        }
    }
    println!("{:<8} {:>6} {:>6} {:>8} {:>8} {:>8} {:>9}", "singer", "notes", "right", "key off", "beat off", "missing", "invented");
    let (mut sung_for, mut took) = (0.0, 0.0);
    // What is left of the song, dB over the voice, line by line
    let mut rests: Vec<f64> = Vec::new();
    // How late a start is heard, ms; and of the short and the long notes, how many are heard
    // more than half a semitone off
    let (mut starts, mut pitches): (Vec<f64>, [(usize, usize); 2]) = (Vec::new(), [(0, 0); 2]);
    for singer in &SINGERS {
        let mut rng = Rng::new(5);
        let (mut notes, mut right, mut key_off, mut beat_off, mut missing, mut invented) = (0, 0, 0, 0, 0, 0);
        // Of the wrong keys: an octave off, and in notes shorter than a fifth of a second
        let (mut octaves, mut short, mut all_short) = (0, 0, 0);
        for _ in 0..if how == Song::Headphones { LINES } else { FEW } {
            let piece = piece(&mut rng, 0.04);
            let sung = sing(&piece, singer, &mut rng);
            let from = Steady(piece.bpm).secs(15.0);
            let x = voice(&sung, from, &mut rng);
            let chord = |c: &[i32; 3]| format!("[{} {} {}]:4", c[0], c[1], c[2]);
            let chords: Vec<String> = piece.chords.iter().map(chord).collect();
            let text = format!("bpm {}\ntrack chords\n({})x4\ntrack lead\n", piece.bpm, chords.join(" "));
            let hand = Hand::read(&text, None).unwrap_or_else(|e| panic!("{e}\n{text}"));
            let voice = x.clone();
            let mut x = x;
            let mut played = None;
            if let Song::Loudspeakers(loud, out) = how {
                let song = patina::song::parse_song_text(&text).unwrap();
                let from = (from * RATE as f64) as usize;
                let (left, right): (Vec<f32>, Vec<f32>) =
                    patina::song::render_offline(&song, RATE as f32).skip(from).take(x.len()).unzip();
                let sides = [left, right];
                let echo = room(&sides, &x, loud, 0.031, &mut rng);
                x.iter_mut().zip(echo).for_each(|(x, echo)| *x += echo);
                if out {
                    let rest = echo::without(&x, [&sides[0], &sides[1]], RATE);
                    let rest: Vec<f32> = rest.iter().zip(&voice).map(|(x, voice)| x - voice).collect();
                    rests.push(10.0 * (power(&rest) / power(&voice)).log10());
                    played = Some(sides);
                }
            }
            let played = played.as_ref().map(|sides| [sides[0].as_slice(), sides[1].as_slice()]);
            sung_for += x.len() as f64 / RATE as f64;
            if how == Song::Headphones {
                // What was heard before anybody asks what was meant
                let heard = Sung::all(&patina::tune::analyze(&x, RATE), from);
                for note in &sung {
                    let far = |h: &Sung| (h.start - note.start).abs();
                    let Some(h) = heard.iter().min_by(|a, b| far(a).total_cmp(&far(b))).filter(|h| far(h) < 0.08) else { continue };
                    starts.push(1e3 * (h.start - note.start));
                    let kind = &mut pitches[(note.end - note.start >= 0.2) as usize];
                    kind.0 += 1;
                    kind.1 += ((h.pitch - note.pitch).abs() > 0.5) as usize;
                }
            }
            let clock = std::time::Instant::now();
            let heard = sing::hear(&hand, &Take { x: &x, rate: RATE, played, from, late: 0.0 }, "lead", None);
            took += clock.elapsed().as_secs_f64();
            let tones = match heard {
                Ok(heard) => heard.tones,
                Err(why) => {
                    println!("  {why}");
                    Vec::new()
                }
            };
            let mut free = vec![true; tones.len()];
            let mut take = |fits: &dyn Fn(f64, i32) -> bool| {
                let found = (0..tones.len()).find(|&k| free[k] && fits(tones[k].beat, tones[k].key));
                found.map(|k| free[k] = false).is_some()
            };
            let truth: Vec<(f64, i32)> = piece.line.iter().map(|n| (16.0 + n.0 as f64 / 12.0, n.2)).collect();
            let left: Vec<_> = truth.iter().filter(|(at, key)| !take(&|b, k| (b - at).abs() < 0.01 && k == *key)).collect();
            right += truth.len() - left.len();
            for (at, key) in &left {
                let there: Vec<i32> = tones.iter().filter(|t| (t.beat - at).abs() < 0.01).map(|t| t.key).collect();
                let k = truth.iter().position(|n| n == &(*at, *key)).unwrap_or(0);
                octaves += there.iter().any(|k| k != key && (k - key) % 12 == 0) as usize;
                short += (!there.is_empty() && sung[k].end - sung[k].start < 0.2) as usize;
            }
            all_short += sung.iter().filter(|s| s.end - s.start < 0.2).count();
            let left: Vec<_> = left.into_iter().filter(|(at, _)| !take(&|b, _| (b - at).abs() < 0.01)).collect();
            let before = left.len();
            let left: Vec<_> = left.into_iter().filter(|(at, key)| !take(&|b, k| (b - at).abs() < 0.51 && k == *key)).collect();
            beat_off += before - left.len();
            missing += left.len();
            notes += truth.len();
            invented += free.iter().filter(|free| **free).count();
        }
        key_off += notes - right - beat_off - missing;
        println!("{:<8} {:>6} {:>6} {:>8} {:>8} {:>8} {:>9}", singer.name, notes, right, key_off, beat_off, missing, invented);
        println!("         wrong keys: {octaves} an octave off, {short} in short notes (of {all_short} short ones)");
    }
    if !starts.is_empty() {
        starts.sort_by(f64::total_cmp);
        let part = |q: f64| starts[(q * (starts.len() - 1) as f64) as usize];
        println!("a note's start is heard {:.0} ms late ({:.0} to {:.0} for 8 of 10)", part(0.5), part(0.1), part(0.9));
        for ((all, off), kind) in pitches.iter().zip(["shorter than 0.2 s", "longer"]) {
            println!("  {kind}: {off} of {all} heard more than half a semitone off");
        }
    }
    if !rests.is_empty() {
        rests.sort_by(f64::total_cmp);
        let rests: Vec<String> = rests.iter().map(|db| format!("{db:.0}")).collect();
        println!("what is left of the song, dB against the voice, line by line: {}", rests.join(" "));
    }
    println!("(ten seconds of singing are worked out in {:.2} s)", 10.0 * took / sung_for);
}

// ---- real mouths

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "wav") {
            out.push(path);
        }
    }
}

/// (seconds, which of the four drums)
fn marked(path: &Path) -> Vec<(f64, usize)> {
    let text = std::fs::read_to_string(path.with_extension("csv")).unwrap_or_default();
    let row = |line: &str| {
        let mut cells = line.split(',').map(str::trim);
        let at = cells.next()?.parse::<f64>().ok()?;
        let label = cells.next()?.to_lowercase();
        Some((at, ["kd", "sd", "hhc", "hho"].iter().position(|name| label.starts_with(name))?))
    };
    text.lines().filter_map(row).collect()
}

/// Which person made a file: the number in `P12_...`.
fn person(path: &Path) -> usize {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let digits: String = name.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

#[derive(Default)]
struct Mouths {
    marked: usize,
    heard: usize,
    found: usize,
    late: Vec<f64>,
    /// marked as, heard as
    table: [[usize; 4]; 4],
}

fn mouths(folder: &Path) {
    let mut paths = Vec::new();
    files(folder, &mut paths);
    paths.sort();
    println!("{} files, the first: {:?}", paths.len(), paths.first());
    // (the drums were fitted on these people: how well it does with others, fit_drums.py says)
    let (mut mixed, mut single) = (Mouths::default(), Mouths::default());
    for path in &paths {
        let truth = marked(path);
        if truth.is_empty() {
            continue;
        }
        let take = patina::sampler::load_wav_stereo(&path.to_string_lossy()).unwrap();
        let heard = hits::hits(&patina::tune::mono_of(&take.left, &take.right), take.rate);
        let drums = hits::drums(&heard, None);
        let several = truth.iter().any(|t| t.1 != truth[0].1);
        let score = if several { &mut mixed } else { &mut single };
        score.marked += truth.len();
        score.heard += heard.len();
        let mut free = vec![true; heard.len()];
        for &(at, drum) in &truth {
            let near = (0..heard.len()).filter(|&k| free[k] && (heard[k].at - at).abs() <= 0.05);
            let Some(k) = near.min_by(|a, b| (heard[*a].at - at).abs().total_cmp(&(heard[*b].at - at).abs())) else { continue };
            free[k] = false;
            score.found += 1;
            score.late.push(heard[k].at - at);
            score.table[drum][hits::DRUMS.iter().position(|d| *d == drums[k]).unwrap_or(0)] += 1;
        }
    }
    print_mouths("several drums in a take", &mut mixed);
    print_mouths("one drum in a take", &mut single);
}

fn print_mouths(kind: &str, score: &mut Mouths) {
    score.late.sort_by(f64::total_cmp);
    let late = |q: f64| 1e3 * score.late.get((q * score.late.len() as f64) as usize).copied().unwrap_or(f64::NAN);
    let right: usize = (0..4).map(|k| score.table[k][k]).sum();
    println!("\n{kind}: {} hits marked, {} heard, {} found", score.marked, score.heard, score.found);
    println!("  F1 of the hits {:.1}", 200.0 * score.found as f64 / (score.marked + score.heard).max(1) as f64);
    println!("  late by {:.0} ms ({:.0} to {:.0} for 8 of 10)", late(0.5), late(0.1), late(0.9));
    println!("  the right drum {:.1} %", share(right, score.found));
    for (k, drum) in ["kick", "snare", "closed", "open"].iter().enumerate() {
        println!("  {drum:<7} heard as {:?}", score.table[k]);
    }
}

/// Every marked hit and what it sounds like, for the fit.
fn sounds(folder: &Path) {
    let mut paths = Vec::new();
    files(folder, &mut paths);
    paths.sort();
    for (nth, path) in paths.iter().enumerate() {
        let truth = marked(path);
        if truth.is_empty() {
            continue;
        }
        let take = patina::sampler::load_wav_stereo(&path.to_string_lossy()).unwrap();
        let heard = hits::hits(&patina::tune::mono_of(&take.left, &take.right), take.rate);
        let several = truth.iter().any(|t| t.1 != truth[0].1);
        let fixed = path.to_string_lossy().contains("Fixed");
        for hit in &heard {
            let near = truth.iter().filter(|t| (t.0 - hit.at).abs() <= 0.05);
            let drum = near.min_by(|a, b| (a.0 - hit.at).abs().total_cmp(&(b.0 - hit.at).abs())).map_or(-1, |t| t.1 as i32);
            let all: Vec<String> = hit.picture.iter().map(|x| format!("{x:.3}")).collect();
            println!("{},{nth},{},{},{drum},{:.3},{:.2},{}", person(path), several as u8, fixed as u8, hit.at, hit.level, all.join(","));
        }
    }
}

fn main() {
    if let Some(folder) = std::env::args().nth(2) {
        return sounds(Path::new(&folder));
    }
    match std::env::args().nth(1) {
        Some(folder) => mouths(Path::new(&folder)),
        None => {
            meant();
            heard(Song::Headphones);
            for loud in [-6.0, 0.0, 6.0] {
                if loud != 0.0 {
                    heard(Song::Loudspeakers(loud, false));
                }
                heard(Song::Loudspeakers(loud, true));
            }
        }
    }
}

#[cfg(test)]
mod nobody {
    use super::*;
    use patina::sing::echo::WAY;
    use std::sync::atomic::Ordering;

    const SECS: usize = 12;
    /// (the other half of the songs, and other seeds, stay unseen for the last check)
    const SONGS: [&str; 8] = ["hush", "sunmemory", "wireloop", "strings", "polaris", "refrain", "anneal", "chop-hook"];

    fn db(own: f64, song: f64) -> f64 {
        10.0 * ((own + 1e-12) / (song + 1e-12)).log10()
    }

    fn sources() -> Vec<(String, [Vec<f32>; 2])> {
        let mut all = Vec::new();
        let mut rng = Rng::new(123);
        for k in 0..4 {
            let piece = piece(&mut rng, 0.04);
            let chord = |c: &[i32; 3]| format!("[{} {} {}]:4", c[0], c[1], c[2]);
            let chords: Vec<String> = piece.chords.iter().map(chord).collect();
            let text = format!("bpm {}\ntrack chords\n({})x8\n", piece.bpm, chords.join(" "));
            let song = patina::song::parse_song_text(&text).unwrap();
            let (l, r) = patina::song::render_offline(&song, RATE as f32).skip(8 * RATE as usize).take(SECS * RATE as usize).unzip();
            all.push((format!("chords-{k}"), [l, r]));
        }
        for name in SONGS {
            match patina::song::load_song(&format!("songs/{name}.song")) {
                Err(why) => println!("no {name}: {why}"),
                Ok(song) => {
                    let (l, r): (Vec<f32>, Vec<f32>) =
                        patina::song::render_offline(&song, RATE as f32).skip(20 * RATE as usize).take(SECS * RATE as usize).unzip();
                    if l.len() < SECS * RATE as usize || power(&l) + power(&r) < 1.0 {
                        println!("no {name}: too short or silent there");
                    } else {
                        all.push((name.to_string(), [l, r]));
                    }
                }
            }
        }
        all
    }

    #[test]
    fn nobody_sings() {
        let hand = Hand::read("bpm 100\ntrack chords\n([C3 E3 G3]:4)x16\ntrack lead\n", None).unwrap();
        println!("kind,ways,song,loud,singer,at,secs,pitch,level,under_loudest,over,over_up,over_down,all_db,take_db,class");
        for (name, sides) in &sources() {
            let played = [sides[0].as_slice(), sides[1].as_slice()];
            for loud in [-60.0, -6.0, 0.0, 6.0] {
                // (with headphones: does the voice stay as it is?)
                for who in if loud < -50.0 { 1..3usize } else { 0..3 } {
                    let mut rng = Rng::new(1900 + who as u32);
                    let piece = piece(&mut rng, 0.04);
                    let sung = sing(&piece, &SINGERS[1 + who / 2 * 2], &mut rng);
                    let start = sung[0].start - 0.5;
                    let mut x = voice(&sung, start, &mut rng);
                    x.resize(SECS * RATE as usize, 0.0);
                    let echo = room(sides, &x, loud, 0.031, &mut rng);
                    if who == 0 {
                        x.iter_mut().for_each(|x| *x = 0.0005 * rng.bipolar());
                    }
                    let voice = x.clone();
                    x.iter_mut().zip(&echo).for_each(|(x, echo)| *x += echo);
                    for (way, ways) in [(1, "main"), (2, "full"), (0, "fast")] {
                    WAY.store(way, Ordering::Relaxed);
                    let clock = std::time::Instant::now();
                    let v = echo::without(&x, played, RATE);
                    println!("time,{ways},{:.3}", clock.elapsed().as_secs_f64());
                    let take = Take { x: &x, rate: RATE, played: Some(played), from: start, late: 0.0 };
                    let gone: Vec<f32> = x.iter().zip(&v).map(|(x, v)| x - v).collect();
                    let whole = db(power(&v), power(&gone));
                    let off: Vec<f32> = v.iter().zip(&voice).map(|(v, voice)| v - voice).collect();
                    println!("deep,{ways},{name},{loud},{who},{:.1},{:.1}", db(power(&off), power(&echo)), db(power(&off), power(&voice)));
                    if who == 0 {
                        let written = sing::hear(&hand, &take, "lead", None).map_or(0, |heard| heard.tones.len());
                        println!("count,{ways},{name},{loud},{written}");
                    }
                    let mut notes = Sung::all(&patina::tune::analyze(&v, RATE), start);
                    let loudest = notes.iter().map(|n| n.level).fold(f64::NEG_INFINITY, f64::max);
                    notes.retain(|n| n.level > loudest - 25.0);
                    for n in &notes {
                        let over = |up: f64| sing::over_the_song(&take, &v, &Sung { pitch: n.pitch + up, ..*n });
                        let at = |s: f64| (((s - start).max(0.0) * RATE as f64) as usize).min(v.len());
                        let span = at(n.start)..at(n.end);
                        let shared = |s: &&Sung| s.end.min(n.end) - s.start.max(n.start) > 0.5 * (n.end - n.start);
                        let class = match sung.iter().find(shared) {
                            _ if who == 0 => "nobody",
                            Some(s) if (s.pitch - n.pitch).abs() < 1.0 => "sung",
                            Some(_) => "wrong",
                            None => "between",
                        };
                        println!(
                            "note,{ways},{name},{loud},{who},{:.2},{:.2},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{whole:.1},{class}",
                            n.start - start, n.end - n.start, n.pitch, n.level, loudest - n.level,
                            over(0.0), over(12.0), over(-12.0), db(power(&v[span.clone()]), power(&gone[span]))
                        );
                    }
                    }
                }
            }
        }
    }
}
