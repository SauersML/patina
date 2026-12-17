//! Does `follow=` lay a voice onto the lead's words? Voices whose true places
//! are known, moved by known amounts, before and after.
//!
//!   ... --example together -- said LEAD DOUBLE [LEAD DOUBLE ...]
//!       two people saying the same sentence: X.wav with the start of every
//!       sound beside it in X.lab (CMU ARCTIC's form: end second, number, sound)
//!   ... --example together -- sung TAKE.wav ...
//!       a sung take against itself, sung by another throat 3 semitones higher,
//!       with noise 40 dB down, and with TAKE.notes.csv (start s, Hz, length s)
//!
//! Every vowel (or note) of the double is first put late or early by a known
//! amount that wanders from word to word (r.m.s. 50 ms, at most 150). Then
//! `follow` gets the two sounds and nothing else. Columns, all in ms from the
//! lead's vowel: the middle one, one in ten, and the share over 30 ms.
use patina::rng::Rng;
use patina::sampler::load_wav_stereo;
use patina::tune::follow::{follow, Follow, Kind, Take};
use patina::tune::resynth::TimeMap;
use patina::tune::{analyze, check, correct, mono_of, plan, Analysis, NoteSettings, PitchSet, Request};

struct Voice {
    x: Vec<f32>,
    an: Analysis,
    /// Starts of vowels (or notes), seconds.
    starts: Vec<f64>,
}

impl Voice {
    fn take(&self) -> Take {
        Take { mono: &self.x, an: &self.an, from: 0.0 }
    }
}

/// A lead, a double, and how late each start of the double truly is.
struct Pair {
    lead: Voice,
    double: Voice,
    late: Vec<f64>,
}

const VOWELS: &str = " aa ae ah ao aw ax axr ay eh er ey ih iy ow oy uh uw ";

fn read(path: &str) -> Voice {
    let wav = load_wav_stereo(&if path.ends_with(".wav") { path.into() } else { format!("{path}.wav") }).unwrap();
    let stem = path.trim_end_matches(".wav");
    let text = |end: &str| std::fs::read_to_string(format!("{stem}{end}"));
    let starts = if let Ok(lab) = text(".lab") {
        let rows: Vec<(f64, String)> = lab
            .lines()
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                Some((w.first()?.parse().ok()?, w.get(2)?.to_string()))
            })
            .collect();
        let vowel = |s: &str| VOWELS.contains(&format!(" {s} "));
        rows.windows(2).filter(|w| vowel(&w[1].1) && !vowel(&w[0].1)).map(|w| w[0].0).collect()
    } else {
        let csv = text(".notes.csv").unwrap();
        csv.lines().filter_map(|l| l.split(',').next()?.trim().parse().ok()).collect()
    };
    let x = mono_of(&wav.left, &wav.right);
    let an = analyze(&x, wav.rate);
    Voice { x, an, starts }
}

/// The take on another clock: `knots` are (output, take) seconds.
fn retime(t: &Voice, knots: Vec<(f64, f64)>, ask: NoteSettings, noise: f32, rng: &mut Rng) -> Voice {
    let mut an = t.an.clone();
    an.follow.map = TimeMap { knots };
    let req = Request { defaults: ask, ..Default::default() };
    let (plans, _) = plan(&an, &req, &|_| 0.5);
    let cor = correct(&t.x, &t.x, &an, &plans);
    let starts = t.starts.iter().map(|&s| an.follow.map.to_out(s)).collect();
    let mut x = cor.left[cor.lead..].to_vec();
    let loud = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    x.iter_mut().for_each(|x| *x += noise * loud * rng.bipolar());
    let an = analyze(&x, an.rate);
    Voice { x, an, starts }
}

fn wander(n: usize, rng: &mut Rng) -> Vec<f64> {
    let mut at = 0.0;
    (0..n)
        .map(|_| {
            let noise = (0..6).map(|_| rng.bipolar() as f64).sum::<f64>() / 1.414;
            at = 0.7 * at + 0.714 * 0.05 * noise;
            at.clamp(-0.15, 0.15)
        })
        .collect()
}

fn said(pair: &[String], rng: &mut Rng) -> Option<Pair> {
    let (lead, double) = (read(&pair[0]), read(&pair[1]));
    if lead.starts.len() != double.starts.len() || lead.starts.len() < 4 {
        return None; // said with other sounds
    }
    let late = wander(lead.starts.len(), rng);
    let to: Vec<f64> = lead.starts.iter().zip(&late).map(|(s, l)| s + l).collect();
    if to.windows(2).any(|w| w[1] - w[0] < 0.05) {
        return None;
    }
    let knots = to.iter().copied().zip(double.starts.iter().copied()).collect();
    let double = retime(&double, knots, NoteSettings::default(), 0.0, rng);
    Some(Pair { lead, double, late })
}

fn sung(path: &str, rng: &mut Rng) -> Pair {
    let lead = read(path);
    let mut knots: Vec<(f64, f64)> = Vec::new();
    for (&s, l) in lead.starts.iter().zip(wander(lead.starts.len(), rng)) {
        if knots.last().is_none_or(|k| s + l > k.0 + 0.6 * (s - k.1)) {
            knots.push((s + l, s));
        }
    }
    let ask = NoteSettings { pitch: Some(PitchSet::By(300.0)), formant: Some(2.0), ..Default::default() };
    let double = retime(&lead, knots, ask, 0.01, rng);
    let late = double.starts.iter().zip(&lead.starts).map(|(d, s)| d - s).collect();
    Pair { lead, double, late }
}

fn part(v: &[f64], q: f64) -> f64 {
    let mut v: Vec<f64> = v.iter().map(|x| x.abs()).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() { f64::NAN } else { 1000.0 * v[((v.len() - 1) as f64 * q).round() as usize] }
}

fn row(name: &str, v: &[f64]) {
    let far = v.iter().filter(|x| x.abs() > 0.03).count() as f64 / v.len().max(1) as f64;
    println!("  {name:<34} middle {:5.1}  one in ten {:5.1}  over 30 ms {:3.0} %  ({})", part(v, 0.5), part(v, 0.9), 100.0 * far, v.len());
}

/// All pairs, laid; and every double against the lead of the pair before, which says
/// other words.
fn lay(pairs: &[Pair], short: bool) {
    let all: Vec<(Follow, Follow)> = std::thread::scope(|s| {
        let work: Vec<_> = (0..pairs.len())
            .map(|k| {
                s.spawn(move || {
                    let p = &pairs[k];
                    let other = &pairs[(k + pairs.len() - 3) % pairs.len()];
                    (follow(p.double.take(), p.lead.take(), 1.0), follow(p.double.take(), other.lead.take(), 1.0))
                })
            })
            .collect();
        work.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let (mut before, mut after, mut sure, mut unsure, mut odds) = (vec![], vec![], vec![], vec![], vec![]);
    let (mut places, mut strange, mut strange_unsure) = (0, vec![], 0);
    let (mut fit, mut unfit) = (vec![], vec![]);
    for (p, (f, g)) in pairs.iter().zip(&all) {
        for (&s, &l) in p.double.starts.iter().zip(&p.late) {
            before.push(l);
            after.push(l + f.map.to_out(s) - s);
            let near = f.places.iter().filter(|p| p.kind != Kind::End).min_by(|a, b| (a.at - s).abs().total_cmp(&(b.at - s).abs()));
            let Some(q) = near.filter(|q| (q.at - s).abs() < 0.05) else { continue };
            if q.unsure() {
                unsure.push(q.late - l);
            } else {
                sure.push(q.late - l);
                odds.push(((q.late - l) / q.give.max(0.0025)).powi(2));
            }
        }
        places += f.places.len();
        fit.extend(f.places.iter().map(|p| p.fit / 1000.0));
        unfit.extend(g.places.iter().map(|p| p.fit / 1000.0));
        strange.extend(g.places.iter().map(|p| p.moved));
        strange_unsure += g.places.iter().filter(|p| p.unsure()).count();
    }
    let z = (odds.iter().sum::<f64>() / odds.len().max(1) as f64).sqrt();
    let of = |v: &[f64]| format!("{:.2} {:.2} {:.2}", part(v, 0.1), part(v, 0.5), part(v, 0.9));
    let fits = format!("fit {} other {}", of(&fit), of(&unfit));
    if short {
        let (a, b, c, d) = (part(&after, 0.5), part(&after, 0.9), part(&sure, 0.5), part(&sure, 0.9));
        println!(
            "after {a:.1} {b:.1} sure {c:.1} {d:.1} n {} unsure {:.1} n {} z {z:.2} strange {:.1} {:.1} {} of {} {fits}",
            sure.len(), part(&unsure, 0.5), unsure.len(), part(&strange, 0.9), part(&strange, 0.98), strange.len() - strange_unsure, strange.len()
        );
        return;
    }
    let mut plain = vec![];
    for (p, (f, _)) in pairs.iter().zip(&all) {
        let late = patina::tune::follow::plain(p.double.take(), p.lead.take());
        for (&s, &l) in p.double.starts.iter().zip(&p.late) {
            if f.places.iter().any(|q| q.kind != Kind::End && (q.at - s).abs() < 0.05) {
                plain.push(late[((s / 0.005) as usize).min(late.len() - 1)] - l);
            }
        }
    }
    row("wrong, by plain time warping", &plain);
    let both: Vec<f64> = sure.iter().chain(&unsure).copied().collect();
    row("wrong, by this chain", &both);
    row("from the lead, as sung", &before);
    row("from the lead, following", &after);
    row("wrong about a sure word", &sure);
    row("wrong about an unsure word", &unsure);
    println!("  {fits}");
    println!("  {places} places; off by {z:.2} of its own standard deviations (1 is honest)");
    row("other words: moved all the same", &strange);
    println!("  other words: {strange_unsure} of {} places unsure", strange.len());
}

/// A note that begins with an m or a b starts before its vowel. By how much, and is the
/// vowel's own start found?
fn vowels(pairs: &[Pair]) {
    let (mut note, mut vowel) = (vec![], vec![]);
    for t in pairs.iter().map(|p| &p.lead) {
        let places = follow(t.take(), t.take(), 1.0).places;
        for n in t.an.notes.iter().filter(|n| !n.joined) {
            let Some(&v) = t.starts.iter().find(|&&v| v > n.start - 0.02 && v < n.start + 0.2) else { continue };
            let own = places.iter().find(|p| p.kind == Kind::Vowel && p.at > n.start + 0.03 && p.at < n.start + 0.2);
            note.push(n.start - v);
            vowel.push(own.map_or(n.start, |p| p.at) - v);
        }
    }
    row("a note's start from its vowel's", &note);
    row("the vowel that is heard from it", &vowel);
}

/// What following costs the sound.
fn sound(pairs: &[Pair]) {
    let mut rows: Vec<[f64; 6]> = Vec::new();
    let mut alike = Vec::new();
    for p in pairs {
        let mut an = p.double.an.clone();
        an.follow = follow(p.double.take(), p.lead.take(), 1.0);
        let (plans, _) = plan(&an, &Request::default(), &|_| 0.5);
        let cor = correct(&p.double.x, &p.double.x, &an, &plans);
        let c = check::run(&an, &cor, &p.double.x, &p.double.x);
        rows.push([c.hnr.0, c.hnr.1, c.jitter.0, c.jitter.1, c.shimmer.0, c.shimmer.1]);
        alike.extend(c.unvoiced);
    }
    let mean = |k: usize| {
        let v: Vec<f64> = rows.iter().map(|r| r[k]).filter(|x| x.is_finite()).collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    println!("  HNR {:.1} to {:.1} dB, jitter {:.2} to {:.2} %, shimmer {:.2} to {:.2} dB", mean(0), mean(1), mean(2), mean(3), mean(4), mean(5));
    let count: usize = alike.iter().map(|a| a.0).sum();
    println!(
        "  {count} breaths and consonants that kept their length are {:.3} like the take, the worst {:.3}",
        alike.iter().map(|a| a.0 as f64 * a.1).sum::<f64>() / count.max(1) as f64,
        alike.iter().fold(1.0, |m: f64, a| m.min(a.2))
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut rng = Rng::new(20261217);
    let pairs: Vec<Pair> = match args.first().map(String::as_str) {
        Some("said") => args[1..].chunks(2).filter_map(|p| said(p, &mut rng)).collect(),
        Some("sung") => args[1..].iter().map(|p| sung(p, &mut rng)).collect(),
        _ => return eprintln!("together said LEAD DOUBLE ... | together sung TAKE.wav ..."),
    };
    // one line of settings after the other
    let sets = std::fs::read_to_string("../lab-sets.txt").unwrap_or_default();
    for set in sets.lines().chain([""]) {
        let words: Vec<(&str, &str)> = set.split_whitespace().filter_map(|w| w.split_once('=')).collect();
        words.iter().for_each(|(k, v)| std::env::set_var(k, v));
        if set.is_empty() {
            println!("== {} {}: as it is", args[0], pairs.len());
        } else {
            print!("== {} {set} : ", args[0]);
        }
        lay(&pairs, !set.is_empty());
        words.iter().for_each(|(k, _)| std::env::remove_var(k));
    }
    vowels(&pairs);
    sound(&pairs);
}
