//! How well does the vocal tuner hear? Takes whose pitch and note borders
//! are known, scored against what `tune::analyze` finds in them.
//!
//!   cargo run --release --no-default-features --example hearing
//!       a small choir of made-up singers (nothing is recorded)
//!   ... --example hearing -- vox/a.wav vox/b.wav
//!       real takes, each with a.f0.csv (seconds, Hz; 0 = unvoiced) and
//!       a.notes.csv (start s, Hz, length s) beside it
//!
//!   ... --example hearing -- --timing [vox/a.wav ...]
//!       how far from a written melody `timing=1` puts the vowels, and why
//!
//! Columns: `50c` true voiced frames heard within 50 cents, `oct` heard an
//! octave or more away, `miss` heard as unvoiced, `false` unvoiced frames
//! heard as voiced, `p50`/`p95` the pitch error in cents where it is right;
//! then notes: F1 of onsets within 50 ms, and of onsets whose pitch is also
//! within 50 cents (the usual tolerances, Molina et al., ISMIR 2014).
use patina::reverb::Reverb;
use patina::rng::Rng;
use patina::tune::{self, pyin};
use patina::vox::{onset_lead_ms, parse_lyric, VoxSource};
use std::f64::consts::{PI, TAU};

const RATE: f64 = 44100.0;

struct Take {
    name: String,
    x: Vec<f32>,
    rate: u32,
    /// (seconds, Hz): 0 Hz is unvoiced, NaN is not judged.
    f0: Vec<(f64, f64)>,
    notes: Vec<Sung>,
}

struct Sung {
    start: f64,
    end: f64,
    cents: f64,
    /// How it begins, as in `TUNE`; the voice box: Voiced or Unvoiced
    /// consonant; a recorded take: n.
    onset: char,
}

/// What the choir sings, one word per note: how it begins, semitones from
/// the singer's home note, seconds. It begins with a t, s, h or m, is
/// slurred from the note before (-), slides in slowly (/) or follows a
/// rest (.). The vowel owns the beat: a consonant takes the time before it.
const TUNE: &str = ".0:0.45 t0:0.35 t0:0.25 s0:0.35 m0:0.35 h0:0.3 m0:0.25 t4:0.9 \
    .7:0.5 -5:0.18 -4:0.16 -2:0.16 -0:0.5 t2:0.3 -4:0.07 -2:0.5 /7:0.8 \
    .7:0.3 s7:0.3 t9:0.2 t9:0.2 m9:0.3 -7:1.4 .5:0.25 m5:0.25 -4:0.25 m4:0.25 -2:0.3 s2:0.3 -0:1.6";

struct Singer {
    name: &'static str,
    home: f64,
    /// Rate (Hz) and depth (+/- cents), on the long notes.
    vibrato: (f64, f64),
    /// Period to period, a share of the period.
    jitter: f64,
    breath: f64,
    /// Every second pulse this much weaker: rasp and fry.
    rasp: f64,
    /// Vocal tract resonances, against a grown man's.
    throat: f64,
    room: f32,
    bleed: f64,
}

const PLAIN: Singer = Singer {
    name: "tenor",
    home: 52.0,
    vibrato: (5.5, 45.0),
    jitter: 0.004,
    breath: 0.03,
    rasp: 0.0,
    throat: 1.0,
    room: 0.0,
    bleed: 0.0,
};

fn choir() -> Vec<Singer> {
    vec![
        PLAIN,
        Singer { name: "bass", home: 38.0, vibrato: (5.0, 40.0), throat: 0.92, ..PLAIN },
        Singer { name: "soprano", home: 67.0, vibrato: (6.0, 80.0), throat: 1.2, ..PLAIN },
        Singer { name: "top soprano", home: 76.0, vibrato: (6.2, 90.0), throat: 1.2, ..PLAIN },
        Singer { name: "breathy alto", home: 57.0, breath: 0.35, throat: 1.12, ..PLAIN },
        Singer { name: "raspy tenor", jitter: 0.015, breath: 0.12, rasp: 0.35, ..PLAIN },
        Singer { name: "fry bass", home: 34.0, vibrato: (5.0, 0.0), jitter: 0.02, rasp: 0.5, ..PLAIN },
        Singer { name: "tenor, room", room: 0.3, ..PLAIN },
        Singer { name: "tenor, bleed", bleed: 0.02, ..PLAIN },
    ]
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A two-pole resonance with unity gain at DC.
#[derive(Default)]
struct Pole {
    y: [f64; 2],
}

impl Pole {
    fn tick(&mut self, x: f64, hz: f64, width: f64) -> f64 {
        let r = (-PI * width / RATE).exp();
        let (b, c) = (2.0 * r * (TAU * hz / RATE).cos(), -r * r);
        let y = (1.0 - b - c) * x + b * self.y[0] + c * self.y[1];
        self.y = [y, self.y[0]];
        y
    }
}

/// Glottal pulses and noise through four resonances.
fn sing(s: &Singer) -> Take {
    let words: Vec<(char, f64, f64)> = TUNE
        .split_whitespace()
        .map(|w| {
            let (note, len) = w[1..].split_once(':').unwrap();
            (w.chars().next().unwrap(), note.parse().unwrap(), len.parse().unwrap())
        })
        .collect();
    // how long before the beat the consonant starts
    let lead = |c: char| match c {
        '.' => 0.4,
        's' => 0.11,
        't' => 0.07,
        'h' | 'm' => 0.06,
        _ => 0.0,
    };
    let mut notes: Vec<Sung> = Vec::new();
    let mut beat = 0.4;
    for &(onset, step, len) in &words {
        // an m is sung too: its note begins in the middle of it
        let start = if onset == 'm' { beat - 0.03 } else { beat };
        if let Some(last) = notes.last_mut() {
            last.end = if onset == 'm' { start } else { beat - lead(onset) };
        }
        notes.push(Sung { start, end: beat + len, cents: 100.0 * (s.home + step), onset });
        beat += len;
    }
    let secs = beat + 0.4;
    let line = |t: f64| -> f64 {
        let mut c = notes[0].cents;
        for w in notes.windows(2) {
            let (width, at) = match w[1].onset {
                '/' => (0.25, w[1].start),
                '-' => (0.07, w[1].start),
                o => (0.05, w[1].start - 0.5 * lead(o)),
            };
            c += (w[1].cents - w[0].cents) * smooth((t - at) / width + 0.5);
        }
        c += 8.0 * (TAU * 0.31 * t).sin() + 6.0 * (TAU * 0.83 * t).sin();
        for n in &notes {
            if t < n.start || t >= n.end {
                continue;
            }
            let (into, left) = (t - n.start, n.end - t);
            if n.onset == '.' {
                c -= 150.0 * (-into / 0.04).exp(); // scooped up to
            }
            if n.end - n.start > 0.45 {
                let deep = smooth((into - 0.15) / 0.2) * smooth(left / 0.08);
                c += s.vibrato.1 * deep * (TAU * s.vibrato.0 * into).sin();
            }
        }
        c
    };
    let mut rng = Rng::new(1420 + s.home as u32);
    let mut room = Reverb::new(RATE as f32);
    room.set_wet(s.room);
    room.set_decay(0.3);
    let mut tract: [Pole; 4] = Default::default();
    let mut teeth = Pole::default();
    let (mut phase, mut flow, mut wobble, mut weight, mut odd) = (0.0f64, 0.0f64, 0.0, 1.0, false);
    let (mut voice, mut murmur, mut hiss, mut puff) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut x = Vec::with_capacity((secs * RATE) as usize);
    let mut f0: Vec<(f64, f64)> = Vec::new();
    let mut k = 0;
    for i in 0..(secs * RATE) as usize {
        let t = i as f64 / RATE;
        // the note whose consonant or vowel this is
        let begins = |n: &Sung| if n.onset == 'm' { n.start - 0.03 } else { n.start - lead(n.onset) };
        while k + 1 < notes.len() && t >= begins(&notes[k + 1]) {
            k += 1;
        }
        let n = &notes[k];
        let to_vowel = n.start - t + if n.onset == 'm' { 0.03 } else { 0.0 };
        let vowel = to_vowel <= 0.0 && t < n.end;
        let (v, m, h, p) = match n.onset {
            _ if vowel => (1.0, 0.0, 0.0, 0.0),
            'm' if to_vowel > 0.0 => (0.45, 1.0, 0.0, 0.0),
            's' if to_vowel > 0.01 => (0.0, 0.0, 1.0, 0.0),
            't' if (0.012..0.027).contains(&to_vowel) => (0.0, 0.0, 1.0, 0.3),
            'h' if to_vowel > 0.0 => (0.0, 0.0, 0.0, 1.0),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        let ease = 1.0 - (-1.0 / (0.006 * RATE)).exp();
        voice += ease * (v - voice);
        murmur += ease * (m - murmur);
        hiss += ease * (h - hiss);
        puff += ease * (p - puff);
        let hz = pyin::hz_of(line(t));
        if i % 221 == 0 {
            // borders between voiced and unvoiced are not judged
            let sure = if v > 0.0 { voice > 0.4 } else { voice < 0.01 };
            f0.push((t, if !sure { f64::NAN } else if v > 0.0 { hz } else { 0.0 }));
        }
        phase += hz * (1.0 + wobble) / RATE;
        if phase >= 1.0 {
            phase -= 1.0;
            odd = !odd;
            wobble = s.jitter * (rng.bipolar() + rng.bipolar()) as f64;
            weight = 1.0 + 0.1 * rng.bipolar() as f64 - if odd { s.rasp } else { 0.0 };
        }
        // Rosenberg's glottal flow, its slope is the source
        let now = if phase < 0.4 {
            0.5 - 0.5 * (PI * phase / 0.4).cos()
        } else if phase < 0.56 {
            (PI * (phase - 0.4) / 0.32).cos()
        } else {
            0.0
        };
        let pulse = (now - flow) * RATE / (hz * 6.0) * weight;
        flow = now;
        let noise = rng.bipolar() as f64;
        let mut y = voice * (pulse + s.breath * noise * (0.4 + now)) + 0.35 * puff * noise;
        for (j, (open, shut)) in [(700.0, 250.0), (1150.0, 1050.0), (2600.0, 2200.0), (3500.0, 3300.0)]
            .into_iter()
            .enumerate()
        {
            let hz = (open + (shut - open) * murmur) * s.throat;
            y = tract[j].tick(y, hz, 60.0 + 0.04 * hz);
        }
        y = 0.12 * y + 0.25 * hiss * teeth.tick(noise, 6500.0, 2500.0);
        if s.bleed > 0.0 {
            // a quiet organ chord from the headphones
            let chord: f64 = [110.0, 164.8, 220.0, 277.2].iter().map(|f| (f * t).fract() - 0.5).sum();
            y += s.bleed * chord;
        }
        x.push(if s.room > 0.0 { room.process(y as f32, y as f32).0 } else { y as f32 });
    }
    level(&mut x);
    Take { name: s.name.into(), x, rate: RATE as u32, f0, notes }
}

/// Patina's own voice box: every consonant it has, on a level pitch. Its
/// pitch is judged only where a note has settled, its notes everywhere.
/// `home` can be MIDI 32 to 56: the box sings from 50 to 350 Hz.
fn voice_box(name: &str, home: u8, breath: f32, throat: f32) -> Take {
    let words: Vec<(&str, u8, f64)> = [
        "L-AA T-IY S-OW M-AA P-EH", // each line on one pitch
        "D-UW N-EH K-AA K-AA HH-AY",
        "B-AA Z-IY SH-UW V-OW F-IY",
        "R-IY G-OW CH-EH JH-AA TH-IY",
        "W-AA Y-UW DH-EH T-AA L-UW",
    ]
    .into_iter()
    .zip([0u8, 2, 5, 9, 4])
    .flat_map(|(line, step)| line.split(' ').map(move |w| (w, home + step)))
    .zip([0.5, 0.3, 0.22, 0.4].into_iter().cycle())
    .map(|((w, note), len)| (w, note, len))
    .collect();
    let mut v = VoxSource::new(RATE as f32);
    v.set_breath(breath);
    v.set_formant(throat);
    v.set_vibrato(0.0);
    v.set_intonation(0.0);
    let mut calls: Vec<(f64, u8, usize)> = Vec::new(); // when, speak/on/off, word
    let mut notes = Vec::new();
    let mut beat = 0.5;
    for (k, &(text, note, len)) in words.iter().enumerate() {
        let lead = onset_lead_ms(&parse_lyric(text).unwrap()) as f64 / 1000.0;
        let voiceless = ["T-", "S-", "P-", "K-", "HH", "SH", "F-", "CH", "TH"];
        let onset = if voiceless.iter().any(|c| text.starts_with(c)) { 'U' } else { 'V' };
        calls.extend([(beat - lead, 0, k), (beat, 1, k), (beat + len - 0.02, 2, k)]);
        notes.push(Sung { start: beat, end: beat + len, cents: 100.0 * note as f64, onset });
        beat += len;
    }
    calls.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut next = 0;
    let mut x = Vec::new();
    let mut f0 = Vec::new();
    for i in 0..((beat + 0.4) * RATE) as usize {
        let t = i as f64 / RATE;
        while next < calls.len() && calls[next].0 <= t {
            let (_, what, k) = calls[next];
            let (text, note, _) = words[k];
            match what {
                0 => {
                    let syl = parse_lyric(text).unwrap();
                    v.speak(&syl.phones, syl.boundary, note, 0.8)
                }
                1 => v.note_on(note, 0.8),
                _ => v.note_off(note),
            }
            next += 1;
        }
        x.push(v.render());
        if i % 221 == 0 {
            let settled = notes.iter().find(|n| t > n.start + 0.15 && t < n.end - 0.12);
            f0.push((t, settled.map_or(f64::NAN, |n| pyin::hz_of(n.cents))));
        }
    }
    level(&mut x);
    Take { name: name.into(), x, rate: RATE as u32, f0, notes }
}

fn level(x: &mut [f32]) {
    let peak = x.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    x.iter_mut().for_each(|v| *v *= 0.5 / peak);
}

fn csv(path: &str) -> Vec<Vec<f64>> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let row = |l: &str| -> Option<Vec<f64>> { l.split(',').map(|v| v.trim().parse().ok()).collect() };
    text.lines().filter_map(row).collect()
}

fn recorded(path: &str) -> Take {
    let stem = path.trim_end_matches(".wav");
    let take = patina::sampler::load_wav_stereo(path).unwrap();
    let note = |r: &Vec<f64>| Sung { start: r[0], end: r[0] + r[2], cents: pyin::cents_of(r[1]), onset: 'n' };
    Take {
        name: stem.rsplit('/').next().unwrap().into(),
        x: tune::mono_of(&take.left, &take.right),
        rate: take.rate,
        f0: csv(&format!("{stem}.f0.csv")).iter().map(|r| (r[0], r[1])).collect(),
        notes: csv(&format!("{stem}.notes.csv")).iter().map(note).collect(),
    }
}

#[derive(Default)]
struct Score {
    voiced: usize,
    unvoiced: usize,
    right: usize,
    octave: usize,
    missed: usize,
    invented: usize,
    off: Vec<f64>,
    sung: usize,
    heard: usize,
    onsets: usize,
    pitched: usize,
    /// Onset kind, found, sung.
    kinds: Vec<(char, usize, usize)>,
}

impl Score {
    fn add(&mut self, take: &Take, an: &tune::Analysis) {
        for (j, &heard) in an.track.f0.iter().enumerate() {
            let t = j as f64 * an.track.hop;
            let i = take.f0.partition_point(|f| f.0 < t);
            let near = [i.wrapping_sub(1), i].into_iter().filter_map(|i| take.f0.get(i));
            let Some(&(at, truth)) = near.min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())) else {
                continue;
            };
            if truth.is_nan() || (at - t).abs() > 0.01 {
                continue;
            }
            if truth == 0.0 {
                self.unvoiced += 1;
                self.invented += (heard > 0.0) as usize;
                continue;
            }
            self.voiced += 1;
            if heard == 0.0 {
                self.missed += 1;
                continue;
            }
            let off = 1200.0 * (heard / truth).log2();
            self.octave += (off.abs() > 1100.0) as usize;
            if off.abs() <= 50.0 {
                self.right += 1;
                self.off.push(off.abs());
            }
        }
        // each sung note takes the nearest free note heard within 50 ms
        let hits = |cents: f64, kinds: Option<&mut Vec<(char, usize, usize)>>| -> usize {
            let mut free = vec![true; an.notes.len()];
            let mut found = Vec::new();
            for n in &take.notes {
                let best = (0..an.notes.len())
                    .filter(|&k| free[k] && (an.notes[k].start - n.start).abs() <= 0.05)
                    .filter(|&k| (an.notes[k].center - n.cents).abs() <= cents)
                    .min_by(|&a, &b| {
                        let d = |k: usize| (an.notes[k].start - n.start).abs();
                        d(a).total_cmp(&d(b))
                    });
                if let Some(k) = best {
                    free[k] = false;
                }
                found.push((n.onset, best.is_some()));
            }
            if let Some(kinds) = kinds {
                for &(c, hit) in &found {
                    if !kinds.iter().any(|k| k.0 == c) {
                        kinds.push((c, 0, 0));
                    }
                    let k = kinds.iter_mut().find(|k| k.0 == c).unwrap();
                    k.1 += hit as usize;
                    k.2 += 1;
                }
            }
            found.iter().filter(|f| f.1).count()
        };
        self.onsets += hits(f64::INFINITY, Some(&mut self.kinds));
        self.pitched += hits(50.0, None);
        self.sung += take.notes.len();
        self.heard += an.notes.len();
    }

    fn print(&mut self, name: &str) {
        self.off.sort_by(f64::total_cmp);
        let at = |q: f64| self.off.get((q * self.off.len() as f64) as usize).copied().unwrap_or(f64::NAN);
        let share = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
        let f1 = |hits: usize| 200.0 * hits as f64 / (self.sung + self.heard).max(1) as f64;
        println!(
            "{:<14} {:>6.1} {:>6.2} {:>6.1} {:>6.1} {:>5.1} {:>5.1}   {:>4} {:>5} {:>6.1} {:>6.1}",
            name,
            share(self.right, self.voiced),
            share(self.octave, self.voiced),
            share(self.missed, self.voiced),
            share(self.invented, self.unvoiced),
            at(0.5),
            at(0.95),
            self.sung,
            self.heard,
            f1(self.onsets),
            f1(self.pitched),
        );
    }
}

/// The beat of a note is where its vowel starts.
fn vowel(n: &Sung) -> f64 {
    n.start + if n.onset == 'm' { 0.03 } else { 0.0 }
}

/// A melody, which of its notes each marked note of the take is, and the piano
/// key that each marked note means, written or not.
struct Melody {
    written: Vec<tune::Written>,
    of: Vec<Option<usize>>,
    keys: Vec<f64>,
}

/// How far a singer is from the piano's tuning over a whole take, cents.
fn tuning(take: &Take) -> f64 {
    let turn = |c: f64| std::f64::consts::TAU * c / 100.0;
    let x: f64 = take.notes.iter().map(|n| turn(n.cents).cos()).sum();
    let y: f64 = take.notes.iter().map(|n| turn(n.cents).sin()).sum();
    100.0 * y.atan2(x) / std::f64::consts::TAU
}

/// A melody the singer missed by about `spread` seconds, note for note, on
/// the piano's keys. `other`: they sang something else here and there: one in
/// ten of their notes is not written, and one in ten was written as two.
fn missed(take: &Take, spread: f64, other: bool, rng: &mut Rng, dice: &mut Rng) -> Melody {
    let mut starts: Vec<f64> = Vec::new();
    for n in &take.notes {
        let bell: f64 = (0..4).map(|_| rng.bipolar() as f64).sum::<f64>() / 1.155;
        let at = vowel(n) + spread * bell.clamp(-2.0, 2.0);
        starts.push(starts.last().map_or(at, |last| at.max(last + 0.08)));
    }
    let end = |k: usize| match take.notes.get(k + 1) {
        Some(next) if next.start - take.notes[k].end < 0.15 => starts[k + 1],
        _ => starts[k] + take.notes[k].end - take.notes[k].start,
    };
    let off = tuning(take);
    let mut melody = Melody { written: Vec::new(), of: Vec::new(), keys: Vec::new() };
    for k in 0..starts.len() {
        let cents = 100.0 * ((take.notes[k].cents - off) / 100.0).round();
        melody.keys.push(cents);
        let throw = if other { dice.unipolar() } else { 1.0 };
        if throw < 0.1 {
            melody.of.push(None);
            continue;
        }
        melody.of.push(Some(melody.written.len()));
        let (start, end) = (starts[k], end(k));
        if throw < 0.2 && end - start > 0.3 {
            let half = 0.5 * (start + end);
            melody.written.push(tune::Written { start, end: half, cents });
            melody.written.push(tune::Written { start: half, end, cents });
        } else {
            melody.written.push(tune::Written { start, end, cents });
        }
    }
    melody
}

/// Guesses at where a note's vowel starts: the note's own start, the first
/// frame within so many dB of its loudest, and the steepest rise.
const GUESSES: [&str; 5] = ["start", "-9 dB", "-6 dB", "-3 dB", "steep"];

fn guesses(an: &tune::Analysis, n: &tune::notes::Note) -> [f64; 5] {
    let (hop, level) = (an.track.hop, &an.track.level_db);
    let to = n.b.min(n.a + (0.4 / hop) as usize);
    let loud = level[n.a..to].iter().copied().fold(f64::MIN, f64::max);
    let early = n.a..(n.a + n.b).div_ceil(2).min(n.a + (0.2 / hop) as usize);
    let within = |db: f64| early.clone().find(|&j| level[j] >= loud - db).unwrap_or(n.a);
    let rise = |j: usize| level[(j + 2).min(level.len() - 1)] - level[j.saturating_sub(2)];
    let steep = early.clone().max_by(|&i, &j| rise(i).total_cmp(&rise(j))).unwrap_or(n.a);
    let steep = if loud - level[n.a] > 6.0 { steep } else { n.a };
    [n.a, within(9.0), within(6.0), within(3.0), steep].map(|j| j as f64 * hop)
}

const CAUSES: [&str; 8] = [
    "in place (10 ms)",
    "consonant: the note starts before its vowel, or after",
    "waited: the note before it had not ended",
    "went to another written note",
    "left where it was sung",
    "taken for a piece of the note before it",
    "something else",
    "no note starts within 100 ms of it",
];

/// Milliseconds: how many, the median, nine in ten, the worst, share over 50.
fn spread_of(off: &[f64]) -> String {
    let mut v: Vec<f64> = off.iter().map(|x| 1000.0 * x.abs()).collect();
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        return format!("{:>5}", 0);
    }
    let at = |q: f64| v[((q * v.len() as f64) as usize).min(v.len() - 1)];
    let over = 100.0 * v.iter().filter(|x| **x > 50.0).count() as f64 / v.len() as f64;
    format!("{:>5} {:>6.0} {:>6.0} {:>6.0} {:>6.1}", v.len(), at(0.5), at(0.9), v[v.len() - 1], over)
}

/// How far off the singers are, and whether they sing something else.
const WAYS: [(&str, f64, bool); 4] = [
    ("in time", 0.0, false),
    ("about 40 ms off", 0.04, false),
    ("about 80 ms off", 0.08, false),
    ("about 40 ms off, one note in ten not written, one in ten written twice", 0.04, true),
];

/// Where a heard note's pitch goes. The marked note it is sung over for at
/// least half its length says what is right.
#[derive(Clone, Default)]
struct Pitches {
    heard: usize,
    right: usize,
    /// As sung.
    kept: usize,
    /// Under 100 ms and slurred: moves with its neighbours.
    glides: usize,
    /// To a wrong pitch, by 1, 2, 3 and more semitones.
    wrong: [usize; 4],
}

impl Pitches {
    fn wrongs(&self) -> usize {
        self.wrong.iter().sum()
    }

    fn add(&mut self, o: &Pitches) {
        self.heard += o.heard;
        self.right += o.right;
        self.kept += o.kept;
        self.glides += o.glides;
        for (a, b) in self.wrong.iter_mut().zip(&o.wrong) {
            *a += b;
        }
    }
}

/// What the tuner does to melodies that the takes missed.
#[derive(Default)]
struct Outcome {
    /// Per vowel: how it begins, off as sung, off as tuned, why.
    all: Vec<(char, f64, f64, usize)>,
    /// Melodies sung, and those with more vowels over 50 ms than as sung.
    sung: usize,
    worse: usize,
    /// Per take, its melodies together: written notes, and those nobody wrote.
    pitches: Vec<[Pitches; 2]>,
    /// Notes, and those that stay where they were sung.
    notes: usize,
    stay: usize,
}

impl Outcome {
    /// Vowels more than 50 ms further from the beat than they were sung.
    fn away(&self) -> usize {
        self.all.iter().filter(|v| v.2.abs() > v.1.abs() + 0.05).count()
    }

    fn pitch(&self) -> [Pitches; 2] {
        let mut sum: [Pitches; 2] = Default::default();
        for p in &self.pitches {
            sum[0].add(&p[0]);
            sum[1].add(&p[1]);
        }
        sum
    }
}

/// (The pitches a take goes to don't depend on `timing=`.)
fn pitches(take: &Take, an: &tune::Analysis, plans: &[tune::Plan], melody: &Melody) -> [Pitches; 2] {
    let mut both: [Pitches; 2] = Default::default();
    for (n, plan) in an.notes.iter().zip(plans) {
        let over = |m: &Sung| n.end.min(m.end) - n.start.max(m.start);
        let most = (0..take.notes.len()).max_by(|&a, &b| over(&take.notes[a]).total_cmp(&over(&take.notes[b])));
        let Some(m) = most.filter(|&m| over(&take.notes[m]) >= 0.5 * n.len()) else {
            continue;
        };
        let p = &mut both[melody.of[m].is_none() as usize];
        p.heard += 1;
        let off = (plan.to - melody.keys[m]).abs();
        match plan.why {
            "glide" => p.glides += 1,
            "keep" => p.kept += 1,
            _ if off < 1.0 => p.right += 1,
            _ => p.wrong[((off / 100.0).round() as usize).clamp(1, 4) - 1] += 1,
        }
    }
    both
}

fn outcome(takes: &[&Take], heard: &[&tune::Analysis], way: &(&str, f64, bool), scale: bool) -> Outcome {
    let (spread, other) = (way.1, way.2);
    let scale = scale.then(|| tune::Scale::parse("chromatic").unwrap());
    let (mut rng, mut dice) = (Rng::new(7), Rng::new(11));
    let mut o = Outcome::default();
    for (take, an) in takes.iter().zip(heard) {
        let mut of_take: [Pitches; 2] = Default::default();
        for _ in 0..3 {
            let melody = missed(take, spread, other, &mut rng, &mut dice);
            let first = o.all.len();
            let req = tune::Request {
                timing: Some(1.0),
                melody: melody.written.clone(),
                scale: scale.clone(),
                ..Default::default()
            };
            let (plans, warnings) = tune::plan(an, &req, &|_| 0.5);
            let both = pitches(take, an, &plans, &melody);
            of_take[0].add(&both[0]);
            of_take[1].add(&both[1]);
            // plan() says which notes had to wait. (A legato note always
            // starts as the one before ends: that alone says nothing.)
            let waited = |k: usize| {
                let start = format!("tune: note {} would start before", k + 1);
                warnings.iter().any(|w| w.starts_with(&start))
            };
            let moved = |k: usize| plans[k].out_start - an.notes[k].start;
            let is_at = |k: usize, w: &tune::Written| (plans[k].out_start - w.start).abs() <= 0.005;
            o.notes += plans.len();
            o.stay += (0..plans.len()).filter(|&k| moved(k).abs() < 1e-6).count();
            let map = tune::time_map(&an.notes, &plans, 1.0);
            for (n, of) in take.notes.iter().zip(&melody.of) {
                let Some(w) = of.map(|i| &melody.written[i]) else {
                    continue;
                };
                let at = vowel(n);
                let off = map.to_out(at) - w.start;
                let far = |k: &usize| (an.notes[*k].start - at).abs();
                let near = (0..an.notes.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
                let why = match near.filter(|k| far(k) <= 0.1) {
                    _ if off.abs() <= 0.01 => 0,
                    None => 7,
                    Some(k) if is_at(k, w) => 1,
                    Some(k) if waited(k) => 2,
                    Some(k) if melody.written.iter().any(|v| is_at(k, v)) => 3,
                    Some(k) if moved(k).abs() < 1e-6 => 4,
                    Some(k) if k > 0 && (moved(k) - moved(k - 1)).abs() < 1e-6 => 5,
                    Some(_) => 6,
                };
                o.all.push((n.onset, at - w.start, off, why));
            }
            let over = |pick: fn(&(char, f64, f64, usize)) -> f64| {
                o.all[first..].iter().filter(|v| pick(v).abs() > 0.05).count()
            };
            let worse = over(|v| v.2) > over(|v| v.1);
            o.sung += 1;
            o.worse += worse as usize;
        }
        o.pitches.push(of_take);
    }
    o
}

fn percent(part: usize, all: usize) -> f64 {
    100.0 * part as f64 / all.max(1) as f64
}

/// Which pitch the notes go to, and every take by name.
fn pitch_table(takes: &[Take], heard: &[tune::Analysis]) {
    let (takes_, heard_): (Vec<&Take>, Vec<&tune::Analysis>) = (takes.iter().collect(), heard.iter().collect());
    let mut all: Vec<Outcome> = Vec::new();
    println!("heard notes and the pitch they go to, %, three melodies per take");
    for scale in [false, true] {
        println!(
            "\n  {:<72} {:>6} {:>6} {:>6} {:>6} | {:>6} {:>5} {:>5} {:>5} {:>5}",
            if scale { "scale=chromatic, the singers are" } else { "no scale=, the singers are" },
            "heard", "right", "kept", "glide", "wrong", "1", "2", "3", "more"
        );
        for way in &WAYS {
            let o = outcome(&takes_, &heard_, way, scale);
            for (p, kind) in o.pitch().iter().zip(["", "    and the notes between them that nobody wrote"]) {
                if p.heard == 0 {
                    continue;
                }
                let of = |n: usize| percent(n, p.heard);
                println!(
                    "  {:<72} {:>6} {:>6.1} {:>6.1} {:>6.1} | {:>6.1} {:>5.1} {:>5.1} {:>5.1} {:>5.1}",
                    if kind.is_empty() { way.0 } else { kind },
                    p.heard,
                    of(p.right),
                    of(p.kept),
                    of(p.glides),
                    of(p.wrongs()),
                    of(p.wrong[0]),
                    of(p.wrong[1]),
                    of(p.wrong[2]),
                    of(p.wrong[3])
                );
            }
            all.push(o);
        }
    }
    println!("\nevery take: written notes heard (three melodies); wrong and kept without a scale, one pair");
    println!("for each kind of singer above; then wrong with scale=chromatic, one number for each");
    for (t, take) in takes.iter().enumerate() {
        let (none, scale) = all.split_at(WAYS.len());
        let p = |o: &Outcome| (o.pitches[t][0].wrongs(), o.pitches[t][0].kept);
        let pairs: Vec<String> = none.iter().map(|o| format!("{:>4} {:>4}", p(o).0, p(o).1)).collect();
        let wrongs: Vec<String> = scale.iter().map(|o| format!("{:>4}", p(o).0)).collect();
        println!(
            "  {:<24} {:>5} | {} | {}",
            take.name,
            all[0].pitches[t][0].heard,
            pairs.join(" | "),
            wrongs.join(" ")
        );
    }
    println!();
}

/// Every heard note and what becomes of its pitch, for `notes_join.py`.
fn notes(takes: &[Take]) {
    let heard: Vec<tune::Analysis> = takes.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    println!("way\tscale\ttake\tround\tnote\tstart_s\twritten\twhat\tsung\tto\tkey");
    for (w, way) in WAYS.iter().enumerate() {
        for scale in [false, true] {
            let (mut rng, mut dice) = (Rng::new(7), Rng::new(11));
            for (take, an) in takes.iter().zip(&heard) {
                for round in 0..3 {
                    let melody = missed(take, way.1, way.2, &mut rng, &mut dice);
                    let req = tune::Request {
                        timing: Some(1.0),
                        melody: melody.written.clone(),
                        scale: scale.then(|| tune::Scale::parse("chromatic").unwrap()),
                        ..Default::default()
                    };
                    let (plans, _) = tune::plan(an, &req, &|_| 0.5);
                    for (k, (n, plan)) in an.notes.iter().zip(&plans).enumerate() {
                        let over = |m: usize| n.end.min(take.notes[m].end) - n.start.max(take.notes[m].start);
                        let most = (0..take.notes.len()).max_by(|&a, &b| over(a).total_cmp(&over(b)));
                        let Some(m) = most.filter(|&m| over(m) >= 0.5 * n.len()) else {
                            continue;
                        };
                        let what = match plan.why {
                            "glide" | "keep" => plan.why,
                            _ if (plan.to - melody.keys[m]).abs() < 1.0 => "right",
                            _ => "wrong",
                        };
                        println!(
                            "{}\t{}\t{}\t{}\t{}\t{:.3}\t{}\t{}\t{:.0}\t{:.0}\t{:.0}",
                            w,
                            scale as u8,
                            take.name,
                            round,
                            k + 1,
                            n.start,
                            melody.of[m].is_some() as u8,
                            what,
                            n.center,
                            plan.to,
                            melody.keys[m]
                        );
                    }
                }
            }
        }
    }
}

/// Vowels with no note start heard within 100 ms: where, and what was heard.
fn unheard(takes: &[Take]) {
    println!("take\tvowel_s\tnearest_start_s\toff_ms\tinside_heard_from_s\tto_s\tcents_from_marked_before\tgap_before_ms");
    for take in takes {
        let an = tune::analyze(&take.x, take.rate);
        for (k, n) in take.notes.iter().enumerate() {
            let at = vowel(n);
            let off = |h: &tune::notes::Note| h.start - at;
            let near = an.notes.iter().min_by(|a, b| off(a).abs().total_cmp(&off(b).abs()));
            if near.map_or(false, |h| off(h).abs() <= 0.1) {
                continue;
            }
            let near = near.map_or("-\t-".into(), |h| format!("{:.3}\t{:+.0}", h.start, 1000.0 * off(h)));
            let inside = an.notes.iter().find(|h| h.start <= at && at < h.end);
            let inside = inside.map_or("-\t-".into(), |h| format!("{:.3}\t{:.3}", h.start, h.end));
            let before = k.checked_sub(1).map(|b| &take.notes[b]);
            let before = before
                .map_or("-\t-".into(), |b| format!("{:+.0}\t{:.0}", n.cents - b.cents, 1000.0 * (n.start - b.end)));
            println!("{}\t{:.3}\t{}\t{}\t{}", take.name, at, near, inside, before);
        }
    }
}

/// Every price a bit lower and a bit higher, one at a time, on every other
/// take (the first, the third ...): the rest is kept for checking.
fn sweep(takes: &[Take]) {
    let some: Vec<&Take> = takes.iter().step_by(2).collect();
    let heard: Vec<tune::Analysis> = some.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    let heard: Vec<&tune::Analysis> = heard.iter().collect();
    println!("{} takes, every other one; ms from the beat; ways: 1 40 ms, 2 80 ms, 3 something else", some.len());
    println!(
        "{:<20} {:>3} | {:>5} {:>6} {:>6} {:>6} {:>6} | {:>5} {:>5} {:>6} | {:>6} {:>6} {:>6}",
        "price", "way", "n", "p50", "p90", "worst", ">50 %", "away", "worse", "stay%", "wrong%", "kept%", "chrom."
    );
    let tries: [(&str, &[f64]); 9] = [
        ("as it is", &[0.0]),
        ("LATE_S", &[0.05, 0.07, 0.15]),
        ("OFF_CENTS", &[35.0, 80.0]),
        ("WRONG_PITCH", &[1.5, 5.0]),
        ("UNWRITTEN", &[2.5, 5.0]),
        ("UNSUNG", &[2.0, 4.5]),
        ("PIECE", &[0.5, 2.0]),
        ("APART", &[0.0, 1.5]),
        ("CLEAR", &[0.0, 0.5, 2.0, 3.0, 4.0]),
    ];
    for (name, values) in tries {
        for value in values {
            std::env::set_var(name, value.to_string());
            for (k, way) in WAYS.iter().enumerate().skip(1) {
                let o = outcome(&some, &heard, way, false);
                let chromatic = &outcome(&some, &heard, way, true).pitch()[0];
                let off: Vec<f64> = o.all.iter().map(|v| v.2).collect();
                let p = &o.pitch()[0];
                println!(
                    "{:<12} {:>7} {:>3} | {} | {:>5} {:>5} {:>6.1} | {:>6.1} {:>6.1} {:>6.1}",
                    name,
                    value,
                    k,
                    spread_of(&off),
                    o.away(),
                    o.worse,
                    percent(o.stay, o.notes),
                    percent(p.wrongs(), p.heard),
                    percent(p.kept, p.heard),
                    percent(chromatic.wrongs(), chromatic.heard)
                );
            }
            std::env::remove_var(name);
        }
    }
}

fn timing(takes: &[Take]) {
    let heard: Vec<tune::Analysis> = takes.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    pitch_table(takes, &heard);
    // (the last column: the share of all vowels more than 50 ms off)
    println!(
        "{:<46} {:>5} {:>6} {:>6} {:>6} {:>6} {:>6}",
        "ms from the beat", "n", "p50", "p90", "worst", ">50 %", "of all"
    );
    for way in WAYS.iter().skip(1) {
        let name = way.0;
        let o = outcome(&takes.iter().collect::<Vec<_>>(), &heard.iter().collect::<Vec<_>>(), way, false);
        let (all, sung, worse) = (&o.all, o.sung, o.worse);
        let of = |pick: &dyn Fn(&(char, f64, f64, usize)) -> Option<f64>| -> String {
            spread_of(&all.iter().filter_map(|v| pick(v)).collect::<Vec<_>>())
        };
        println!("\nsung {name}");
        println!("  {:<44} {}", "as sung", of(&|v| Some(v.1)));
        println!("  {:<44} {}", "timing=1", of(&|v| Some(v.2)));
        println!("  takes with more vowels over 50 ms than as sung: {worse} of {sung}");
        println!("  vowels more than 50 ms further off than as sung: {} of {}", o.away(), all.len());
        println!("  notes that stay where they were sung: {} of {}", o.stay, o.notes);
        let late = |v: &&(char, f64, f64, usize)| v.2.abs() > 0.05;
        let bad = all.iter().filter(late).count().max(1);
        for (i, cause) in CAUSES.iter().enumerate() {
            let part = all.iter().filter(late).filter(|v| v.3 == i).count();
            let row = of(&|v| (v.3 == i).then_some(v.2));
            println!("    {:<42.42} {:<33} {:>6.1}", cause, row, 100.0 * part as f64 / bad as f64);
        }
        let mut kinds: Vec<char> = all.iter().map(|v| v.0).collect();
        kinds.sort();
        kinds.dedup();
        for kind in kinds {
            println!("    begins with {:<30} {}", kind, of(&|v| (v.0 == kind).then_some(v.2)));
        }
    }
    println!("\nwhere the vowel starts, by five guesses (vowels with a note within 100 ms)");
    let mut found: Vec<(char, [f64; 5])> = Vec::new();
    for (take, an) in takes.iter().zip(&heard) {
        for n in &take.notes {
            let off = |k: &tune::notes::Note| (k.start - vowel(n)).abs();
            let near = an.notes.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
            if let Some(k) = near.filter(|k| off(k) <= 0.1) {
                found.push((n.onset, guesses(an, k).map(|t| t - vowel(n))));
            }
        }
    }
    let mut kinds: Vec<char> = found.iter().map(|v| v.0).collect();
    kinds.sort();
    kinds.dedup();
    for kind in std::iter::once(None).chain(kinds.into_iter().map(Some)) {
        println!("  {}", kind.map_or("all".to_string(), |c| format!("begins with {c}")));
        for (i, name) in GUESSES.iter().enumerate() {
            let off: Vec<f64> =
                found.iter().filter(|v| kind.map_or(true, |c| v.0 == c)).map(|v| v.1[i]).collect();
            let mean = 1000.0 * off.iter().sum::<f64>() / off.len().max(1) as f64;
            println!("    {:<34} {:>+6.0} {}", name, mean, spread_of(&off));
        }
    }
}

fn main() {
    let mut paths: Vec<String> = std::env::args().skip(1).collect();
    let asked = paths.first().filter(|p| p.starts_with("--")).cloned();
    if asked.is_some() {
        paths.remove(0);
    }
    let takes: Vec<Take> = if paths.is_empty() {
        let boxes = [
            voice_box("box, low", 36, 0.12, -2.0),
            voice_box("box", 48, 0.12, 0.0),
            voice_box("box, breathy", 56, 0.6, 2.0),
        ];
        boxes.into_iter().chain(choir().iter().map(sing)).collect()
    } else {
        paths.iter().map(|p| recorded(p)).collect()
    };
    match asked.as_deref() {
        Some("--timing") => return timing(&takes),
        Some("--sweep") => return sweep(&takes),
        Some("--notes") => return notes(&takes),
        Some("--unheard") => return unheard(&takes),
        Some(other) => panic!("{other}?"),
        None => {}
    }
    println!(
        "{:<14} {:>6} {:>6} {:>6} {:>6} {:>5} {:>5}   {:>4} {:>5} {:>6} {:>6}",
        "take", "50c%", "oct%", "miss%", "false%", "p50", "p95", "sung", "heard", "onset", "+pitch"
    );
    let mut all = Score::default();
    for take in &takes {
        let an = tune::analyze(&take.x, take.rate);
        let mut one = Score::default();
        one.add(take, &an);
        all.add(take, &an);
        one.print(&take.name);
    }
    all.print("all");
    println!("\nonsets found, by how the note begins:");
    for (kind, hit, sung) in &all.kinds {
        println!("  {kind}  {hit:>4} of {sung}");
    }
    // speed, on four minutes of the first take
    let first = &takes[0];
    let long: Vec<f32> = first.x.iter().copied().cycle().take(240 * first.rate as usize).collect();
    let clock = std::time::Instant::now();
    let an = tune::analyze(&long, first.rate);
    println!("\n4 minutes analysed in {:.2} s, {} notes", clock.elapsed().as_secs_f64(), an.notes.len());
}
