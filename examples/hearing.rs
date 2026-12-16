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
            for (p, kind) in o.pitch().iter().zip(["", "    of these, the notes that nobody wrote"]) {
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

/// One melody sung, and what main makes of each heard note.
struct Case<'a> {
    way: usize,
    take: &'a Take,
    an: &'a tune::Analysis,
    melody: Melody,
    req: tune::Request,
    /// The marked note each heard one is.
    marked: Vec<Option<usize>>,
    /// Main: right, wrong or as sung.
    main: Vec<Option<bool>>,
    /// Where main puts every onset with `timing=1`.
    onsets: Vec<f64>,
}

/// Main's rule: the written note it overlaps most, else the nearest start
/// within 250 ms.
fn mains(n: &tune::notes::Note, melody: &[tune::Written]) -> Option<usize> {
    let (mut best, mut most) = (None, 0.0);
    for (i, w) in melody.iter().enumerate() {
        let over = n.end.min(w.end) - n.start.max(w.start);
        if over > most {
            (best, most) = (Some(i), over);
        }
    }
    best.or_else(|| {
        let far = |i: &usize| (melody[*i].start - n.start).abs();
        (0..melody.len()).filter(|i| far(i) < 0.25).min_by(|a, b| far(a).total_cmp(&far(b)))
    })
}

/// Marks shorter than this are not in the other table, seconds.
const BRIEF_S: f64 = 0.08;

/// The take without its shortest marks. Marks under `BRIEF_S` between two
/// longer ones give their time to the longer of the two, if they touch it (a
/// gap under 150 ms); else it is nobody's. Also where the short ones were, and
/// how many found no neighbour.
fn without_brief(take: &Take) -> (Take, Vec<(f64, f64)>, usize) {
    let long = |n: &Sung| n.end - n.start;
    let (mut notes, mut gone, mut lost): (Vec<Sung>, Vec<(f64, f64)>, usize) = (Vec::new(), Vec::new(), 0);
    let copy = |n: &Sung| Sung { start: n.start, end: n.end, cents: n.cents, onset: n.onset };
    let mut k = 0;
    while k < take.notes.len() {
        let from = k;
        while k < take.notes.len() && long(&take.notes[k]) < BRIEF_S {
            gone.push((take.notes[k].start, take.notes[k].end));
            k += 1;
        }
        let mut next = take.notes.get(k).map(copy);
        if k > from {
            let (start, end) = (take.notes[from].start, take.notes[k - 1].end);
            // (as marked, not as already made longer)
            let before = from.checked_sub(1).map(|b| &take.notes[b]).filter(|b| start - b.end < 0.15).map(long);
            let after = next.as_ref().filter(|n| n.start - end < 0.15).map(long);
            match (before, after) {
                (None, None) => lost += k - from,
                (b, a) if b > a => notes.last_mut().unwrap().end = end,
                _ => next.as_mut().unwrap().start = start,
            }
        }
        notes.extend(next);
        k += 1;
    }
    let short = Take { name: take.name.clone(), x: Vec::new(), rate: take.rate, f0: Vec::new(), notes };
    (short, gone, lost)
}

/// Heard notes that are two marked ones or more (at least half of each): what
/// main and this version make of them. Shown, not scored.
fn show_pairs(name: &str, cases: &[Case]) {
    println!("\n{name}: marked notes heard as one");
    println!(
        "  {:<72} {:<10} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6}",
        "", "", "", "main:", "", "", "", "now:", "", "", "", ""
    );
    println!(
        "  {:<72} {:<10} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6}",
        "the singers are", "pitches", "notes", "longer", "other", "wrong", "sung", "longer", "other", "wrong", "sung", "begins"
    );
    for (w, way) in WAYS.iter().enumerate() {
        for step in [false, true] {
            // all; main and now: the longer part's pitch, another part's,
            // elsewhere, as sung; begins where the first one is written
            let mut n = [0usize; 10];
            for case in cases.iter().filter(|c| c.way == w) {
                let (marks, melody) = (&case.take.notes, &case.melody);
                let (plans, _) = tune::plan(case.an, &case.req, &|_| 0.5);
                for (h, plan) in case.an.notes.iter().zip(&plans) {
                    let over = |m: usize| h.end.min(marks[m].end) - h.start.max(marks[m].start);
                    let holds = |m: &usize| over(*m) >= 0.5 * (marks[*m].end - marks[*m].start) && melody.of[*m].is_some();
                    let held: Vec<usize> = (0..marks.len()).filter(holds).collect();
                    let steps = held.iter().any(|&m| melody.keys[m] != melody.keys[held[0]]);
                    if held.len() < 2 || steps != step {
                        continue;
                    }
                    let longer = held.iter().copied().max_by(|&a, &b| over(a).total_cmp(&over(b))).unwrap();
                    let is = |to: f64, m: usize| (to - melody.keys[m]).abs() < 1.0;
                    let kind = |to: Option<f64>| match to {
                        None => 3,
                        Some(to) if is(to, longer) => 0,
                        Some(to) if held.iter().any(|&m| is(to, m)) => 1,
                        Some(_) => 2,
                    };
                    n[0] += 1;
                    n[1 + kind(mains(h, &melody.written).map(|i| melody.written[i].cents))] += 1;
                    let sung = matches!(plan.why, "keep" | "glide");
                    n[5 + kind((!sung).then_some(plan.to))] += 1;
                    let first = melody.written[melody.of[held[0]].unwrap()].start;
                    n[9] += ((plan.out_start - first).abs() <= 0.005) as usize;
                }
            }
            let pitches = if step { "a step" } else { "the same" };
            println!(
                "  {:<72} {:<10} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6}",
                way.0, pitches, n[0], n[1], n[2], n[3], n[4], n[5], n[6], n[7], n[8], n[9]
            );
        }
    }
}

/// The pairs with the version in the code, and with it but without idea d.
fn show_pairs_twice(cases: &[Case]) {
    show_pairs("the final version", cases);
    tune::follow::set(13, f64::INFINITY);
    show_pairs("the final version without idea d", cases);
    tune::follow::set(13, f64::NAN);
}

/// Singing that no round has used, on melodies without the short marks.
fn unseen(takes: &[Take]) {
    let heard: Vec<tune::Analysis> = takes.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    let (takes, heard): (Vec<&Take>, Vec<&tune::Analysis>) = (takes.iter().collect(), heard.iter().collect());
    println!("{} recordings that no round has used, melodies without the marks under 80 ms", takes.len());
    println!("main: wrong pitch on main; wrong: now; gone: of main's, not wrong any more;");
    println!("left: right on main and as sung now; kept: all as sung; vowels: with timing=1");
    show_without_brief("the final version", &takes, &heard);
    let all: Vec<(Take, Vec<(f64, f64)>, usize)> = takes.iter().map(|t| without_brief(t)).collect();
    let short: Vec<&Take> = all.iter().map(|t| &t.0).collect();
    show_pairs_twice(&cases(&short, &heard, &[]));
}

/// The other table: no short marks, and a heard note that lies at least half
/// over them is not counted.
fn show_without_brief(name: &str, takes: &[&Take], heard: &[&tune::Analysis]) {
    let all: Vec<(Take, Vec<(f64, f64)>, usize)> = takes.iter().map(|t| without_brief(t)).collect();
    let short: Vec<&Take> = all.iter().map(|t| &t.0).collect();
    let gone: Vec<&[(f64, f64)]> = all.iter().map(|t| &t.1[..]).collect();
    let marks: usize = gone.iter().map(|g| g.len()).sum();
    let lost: usize = all.iter().map(|t| t.2).sum();
    // is anything stretched? two starts closer than what missed() allows
    let close = |t: &&Take| t.notes.windows(2).filter(|w| vowel(&w[1]) - vowel(&w[0]) < 0.08).count();
    let close: usize = short.iter().map(close).sum();
    println!("\n{marks} marks under 80 ms left out, {lost} of them without a neighbour; {close} starts moved to make room");
    show(name, &weigh(&cases(&short, heard, &gone)));
}

/// `gone`: per take, what lies at least half over it isn't counted.
fn cases<'a>(takes: &[&'a Take], heard: &[&'a tune::Analysis], gone: &[&[(f64, f64)]]) -> Vec<Case<'a>> {
    let mut all = Vec::new();
    for (w, way) in WAYS.iter().enumerate() {
        let (mut rng, mut dice) = (Rng::new(7), Rng::new(11));
        for (t, (&take, &an)) in takes.iter().zip(heard).enumerate() {
            let gone = gone.get(t).copied().unwrap_or(&[]);
            for _ in 0..3 {
                let melody = missed(take, way.1, way.2, &mut rng, &mut dice);
                let mark = |n: &tune::notes::Note| {
                    let over = |m: usize| n.end.min(take.notes[m].end) - n.start.max(take.notes[m].start);
                    let most = (0..take.notes.len()).max_by(|&a, &b| over(a).total_cmp(&over(b)));
                    let brief: f64 = gone.iter().map(|g| (n.end.min(g.1) - n.start.max(g.0)).max(0.0)).sum();
                    most.filter(|&m| over(m) >= 0.5 * n.len() && brief < 0.5 * n.len())
                };
                let marked: Vec<Option<usize>> = an.notes.iter().map(mark).collect();
                let main = an
                    .notes
                    .iter()
                    .zip(&marked)
                    .map(|(n, m)| {
                        let to = mains(n, &melody.written).map(|i| melody.written[i].cents)?;
                        m.map(|m| (to - melody.keys[m]).abs() < 1.0)
                    })
                    .collect();
                let req = tune::Request { timing: Some(1.0), melody: melody.written.clone(), ..Default::default() };
                let onsets = tune::mains_plan(an, &req, &|_| 0.5).0.iter().map(|p| p.out_start).collect();
                all.push(Case { way: w, take, an, melody, req, marked, main, onsets });
            }
        }
    }
    all
}

/// Notes and vowels for each of the four kinds of singer.
#[derive(Clone, Default)]
struct Sum {
    notes: [usize; 4],
    before: [usize; 4],
    after: [usize; 4],
    /// Right on main, as sung now; and wrong on main, not wrong now.
    left: [usize; 4],
    gone: [usize; 4],
    kept: [usize; 4],
    nobody: usize,
    nobody_wrong: usize,
    vowels: [usize; 4],
    far: [usize; 4],
    away: usize,
    worst: [(f64, String); 4],
    moved: [Moved; 4],
    /// Per take and kind of singer: wrong on main and now.
    takes: std::collections::BTreeMap<(usize, String), (usize, usize)>,
}

impl Sum {
    /// What the search makes small. Decided before the first run: a wrong
    /// pitch counts 1, a right one that is left alone now a half, a vowel
    /// moved more than 50 ms away from its beat a quarter; and so does a note
    /// left alone that main moves to the right place (timing-5/price.txt).
    fn cost(&self) -> f64 {
        let sum = |of: &[usize; 4]| of.iter().sum::<usize>() as f64;
        let missed: usize = self.moved.iter().map(|m| m.missed).sum();
        sum(&self.after) + 0.5 * sum(&self.left) + self.nobody_wrong as f64 + 0.25 * (self.away + missed) as f64
    }

    fn worse(&self) -> Vec<String> {
        let more = self.takes.iter().filter(|(_, n)| n.1 > n.0);
        more.map(|((w, take), n)| format!("{take} {}: {} to {}", WAYS[*w].0, n.0, n.1)).collect()
    }
}

fn weigh(cases: &[Case]) -> Sum {
    let mut s = Sum::default();
    for c in cases {
        let (plans, _) = tune::plan(c.an, &c.req, &|_| 0.5);
        let w = c.way;
        count_moved(c, &plans.iter().map(|p| p.out_start).collect::<Vec<_>>(), &mut s.moved[w]);
        let per_take = s.takes.entry((w, c.take.name.clone())).or_default();
        for (k, plan) in plans.iter().enumerate() {
            let Some(m) = c.marked[k] else {
                continue;
            };
            let kept = plan.why == "keep";
            let wrong = !kept && plan.why != "glide" && (plan.to - c.melody.keys[m]).abs() >= 1.0;
            if c.melody.of[m].is_none() {
                s.nobody += 1;
                s.nobody_wrong += wrong as usize;
                continue;
            }
            s.notes[w] += 1;
            s.after[w] += wrong as usize;
            s.kept[w] += kept as usize;
            per_take.1 += wrong as usize;
            if plan.why == "glide" {
                continue;
            }
            match c.main[k] {
                Some(true) => s.left[w] += kept as usize,
                Some(false) => {
                    s.before[w] += 1;
                    per_take.0 += 1;
                    s.gone[w] += !wrong as usize;
                }
                None => {}
            }
        }
        let map = tune::time_map(&c.an.notes, &plans, 1.0);
        for (n, of) in c.take.notes.iter().zip(&c.melody.of) {
            let Some(i) = of else {
                continue;
            };
            let start = c.melody.written[*i].start;
            let off = (map.to_out(vowel(n)) - start).abs();
            s.vowels[w] += 1;
            s.far[w] += (off > 0.05) as usize;
            s.away += (off > (vowel(n) - start).abs() + 0.05) as usize;
            if 1000.0 * off > s.worst[w].0 {
                s.worst[w] = (1000.0 * off, c.take.name.clone());
            }
        }
    }
    s
}

const PRICES: [&str; 11] =
    ["LATE_S", "PROMPT_S", "OFF_CENTS", "WRONG_PITCH", "UNWRITTEN", "UNSUNG", "PIECE", "APART", "CLEAR", "unclear", "TWO_IN_ONE"];
/// From, to, step.
const RANGES: [(f64, f64, f64); 11] = [
    (0.07, 0.14, 0.01),
    (0.02, 0.06, 0.01),
    (35.0, 90.0, 5.0),
    (2.0, 6.0, 0.5),
    (3.0, 6.0, 0.25),
    (1.0, 4.0, 0.25),
    (0.2, 2.5, 0.1),
    (0.0, 1.6, 0.2),
    (0.2, 1.6, 0.1),
    (1.0, 2.0, 1.0),
    (0.5, 3.0, 0.25),
];

/// The prices in the code, with this rule for an unclear note.
fn in_the_code(rule: f64) -> [f64; 11] {
    let mut p = [f64::NAN; 11];
    p[9] = rule;
    p
}

const IDEAS: [&str; 5] = [
    "a: unclear goes to what is written there",
    "b: a piece costs what it reaches into the next note",
    "c1: the take read twice, for the singer's lateness",
    "c2: the take read twice, for the singer's tuning",
    "d: a sung note may be two written ones",
];

/// These prices, and only the ideas that are on.
fn put(prices: &[f64; 11], on: &[bool; 5]) {
    prices[..9].iter().enumerate().for_each(|(k, v)| tune::follow::set(k, *v));
    tune::follow::set(9, on[2] as u8 as f64);
    tune::follow::set(10, on[3] as u8 as f64);
    tune::follow::set(11, on[1] as u8 as f64);
    tune::follow::set(12, if on[0] { prices[9] } else { 0.0 });
    tune::follow::set(13, if on[4] { prices[10] } else { f64::INFINITY });
}

fn show(name: &str, s: &Sum) {
    println!("\n{name}: cost {:.0}", s.cost());
    println!(
        "  {:<72} {:>6} | {:>5} {:>5} {:>5} | {:>5} {:>5} | {:>6} {:>6} {:>6}",
        "the singers are", "notes", "main", "wrong", "gone", "left", "kept", "vowels", ">50 %", "worst"
    );
    for (w, way) in WAYS.iter().enumerate() {
        println!(
            "  {:<72} {:>6} | {:>5} {:>5} {:>5} | {:>5} {:>5} | {:>6} {:>6.1} {:>6.0} take {}",
            way.0,
            s.notes[w],
            s.before[w],
            s.after[w],
            s.gone[w],
            s.left[w],
            s.kept[w],
            s.vowels[w],
            percent(s.far[w], s.vowels[w]),
            s.worst[w].0,
            s.worst[w].1
        );
    }
    println!("  nobody wrote: {} notes, {} to a wrong pitch; vowels moved away: {}", s.nobody, s.nobody_wrong, s.away);
    let left_alone: Vec<usize> = s.moved.iter().map(|m| m.alone.iter().flatten().sum()).collect();
    let missed: Vec<usize> = s.moved.iter().map(|m| m.missed).collect();
    println!("  timing=1 leaves alone {left_alone:?} notes, of these main moves {missed:?} to the right place");
    let worse = s.worse();
    println!("  takes with more wrong notes than on main: {}  {}", worse.len(), worse.join("; "));
    // maestro's bar: in time not more than main, else at most half; a take at
    // most one note worse (three melodies together: three); left under gone
    let half = (1..4).all(|w| 2 * s.after[w] <= s.before[w]);
    let most = s.takes.values().map(|n| n.1 as i64 - n.0 as i64).max().unwrap_or(0);
    let (left, gone) = (s.left.iter().sum::<usize>(), s.gone.iter().sum::<usize>());
    let say = |ok: bool| if ok { "yes" } else { "NO" };
    println!(
        "  the bar: in time {}, the others halved {}, takes {} (at most {} more in three melodies), left {} under gone {} {}",
        say(s.after[0] <= s.before[0]),
        say(half),
        say(most <= 3),
        most,
        left,
        gone,
        say(left < gone)
    );
    let nowhere = (0..4).all(|w| s.after[w] <= s.before[w]) && most <= 3;
    println!("  nowhere worse than main (each kind of singer, and no take by more than 3): {}", say(nowhere));
    let kinds = (0..4).all(|w| s.after[w] <= s.before[w]);
    println!("  none of the four kinds of singer with more wrong pitches than on main: {}", say(kinds));
}

/// The version in the code on every take, the even ones by themselves, and
/// the other table. This is the one look at the even takes.
fn last_look(takes: &[Take]) {
    let heard: Vec<tune::Analysis> = takes.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    let some = |first: usize, step: usize| -> (Vec<&Take>, Vec<&tune::Analysis>) {
        (takes.iter().skip(first).step_by(step).collect(), heard.iter().skip(first).step_by(step).collect())
    };
    let (all, odd, even) = (some(0, 1), some(0, 2), some(1, 2));
    println!("main: wrong pitch on main; wrong: now; gone: of main's, not wrong any more;");
    println!("left: right on main and as sung now; kept: all as sung; vowels: with timing=1");
    println!("\n=== THE BAR: all takes, the melodies of every round so far");
    let every = cases(&all.0, &all.1, &[]);
    show("all takes", &weigh(&every));
    show("takes 1, 3, 5 ... (chosen on these)", &weigh(&cases(&odd.0, &odd.1, &[])));
    show("takes 2, 4, 6 ...", &weigh(&cases(&even.0, &even.1, &[])));
    println!("\n=== the other table: without the marks under 80 ms");
    show_without_brief("all takes", &all.0, &all.1);
    show_without_brief("takes 2, 4, 6 ...", &even.0, &even.1);
    println!("\n=== THE NEW LINES OF THE BAR (timing-5/bar.txt), all takes");
    let say = |ok: bool| if ok { "yes" } else { "NO" };
    println!("\nold melodies");
    show_moved("main with the waiting fix, 81a40ced", &moved(&every, true));
    let now = moved(&every, false);
    show_moved("the final version", &now);
    let of_100: Vec<f64> = now.iter().map(|m| percent(m.alone.iter().flatten().sum(), m.all)).collect();
    let few = of_100.iter().zip([6.0, 8.0, 12.0, 8.0]).all(|(n, most)| *n <= most);
    println!("  B: left alone, of 100: {of_100:.2?}, at most 6, 8, 12, 8: {}", say(few));
    let brief: Vec<(Take, Vec<(f64, f64)>, usize)> = all.0.iter().map(|t| without_brief(t)).collect();
    let short: Vec<&Take> = brief.iter().map(|t| &t.0).collect();
    let gone: Vec<&[(f64, f64)]> = brief.iter().map(|t| &t.1[..]).collect();
    let short = cases(&short, &all.1, &gone);
    println!("\nwithout the marks under 80 ms: the 5 ms table, shown, decides nothing");
    let (main, now) = (moved(&short, true), moved(&short, false));
    show_moved("main with the waiting fix, 81a40ced", &main);
    show_moved("the final version", &now);
    println!("\nwithout the marks under 80 ms: all first heard notes of a written one that end up more than 50 ms off");
    let mut near = true;
    for ((way, m), n) in WAYS.iter().zip(&main).zip(&now) {
        assert_eq!(m.firsts, n.firsts);
        let more = percent(n.over, n.firsts) - percent(m.over, m.firsts);
        near &= more <= 0.5;
        println!(
            "  {:<72} {:>6} | main {:>5} {:>6.2} | now {:>5} {:>6.2} | {:>+6.2} of 100",
            way.0, m.firsts, m.over, percent(m.over, m.firsts), n.over, percent(n.over, n.firsts), more
        );
    }
    println!("  C: for no kind of singer more than 0.5 of 100 above main: {}", say(near));
    println!("  D, its second half: the twelve early notes are clear: {}", say(early_ones_are_clear()));
    println!("\n=== shown, not scored: all takes, the melodies of the bar");
    show_pairs_twice(&every);
}

/// The prices that the last search chose, without b (e489b578).
const CHOSEN: [f64; 11] = [0.1, 0.03, 35.0, 6.0, 4.25, 1.0, 0.9, 1.6, 1.4, 2.0, 0.5];

/// What becomes of the notes that `timing=1` has to move.
#[derive(Clone, Copy, Default)]
struct Moved {
    /// First heard notes of a written one, and those that end up more than
    /// 50 ms from its start.
    firsts: usize,
    over: usize,
    /// Of the first ones, those sung more than 5 ms from it.
    all: usize,
    right: usize,
    elsewhere: usize,
    /// Left where they were sung: slurred to the note before or not, early or
    /// late; and those more than 50 ms off.
    alone: [[usize; 2]; 2],
    far: usize,
    /// Left alone, and main moves them to the right place; the slurred and
    /// early ones of these; those more than 50 ms off.
    missed: usize,
    missed_early: usize,
    missed_far: usize,
}

/// `onsets`: where the notes of this case end up.
fn count_moved(c: &Case, onsets: &[f64], s: &mut Moved) {
    for (k, n) in c.an.notes.iter().enumerate() {
        let first = c.marked[k].filter(|_| !c.marked[..k].contains(&c.marked[k]));
        let Some(i) = first.and_then(|m| c.melody.of[m]) else {
            continue;
        };
        let to = c.melody.written[i].start;
        s.firsts += 1;
        s.over += ((onsets[k] - to).abs() > 0.05) as usize;
        let there = |t: f64| (t - to).abs() <= 0.005;
        if there(n.start) {
            continue;
        }
        s.all += 1;
        if there(onsets[k]) {
            s.right += 1;
        } else if (onsets[k] - n.start).abs() > 1e-6 {
            s.elsewhere += 1;
        } else {
            let (early, far) = (n.start < to, (n.start - to).abs() > 0.05);
            s.alone[!n.joined as usize][!early as usize] += 1;
            s.far += far as usize;
            if there(c.onsets[k]) {
                s.missed += 1;
                s.missed_early += (n.joined && early) as usize;
                s.missed_far += far as usize;
            }
        }
    }
}

fn moved(cases: &[Case], mains: bool) -> [Moved; 4] {
    let mut sum = [Moved::default(); 4];
    for c in cases {
        let now = || tune::plan(c.an, &c.req, &|_| 0.5).0.iter().map(|p| p.out_start).collect();
        let onsets = if mains { c.onsets.clone() } else { now() };
        count_moved(c, &onsets, &mut sum[c.way]);
    }
    sum
}

fn show_moved(name: &str, sum: &[Moved; 4]) {
    println!("\n{name}");
    println!(
        "  {:<72} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6}",
        "", "", "", "", "", "", "slur,", "slur,", "rest,", "rest,", "main", "slur,", ""
    );
    println!(
        "  {:<72} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6}",
        "the singers are", "notes", "right", "else", "alone", ">50 ms", "early", "late", "early", "late", "right", "early", ">50 ms"
    );
    for (way, m) in WAYS.iter().zip(sum) {
        let [[a, b], [c, d]] = m.alone;
        println!(
            "  {:<72} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6}",
            way.0, m.all, m.right, m.elsewhere, a + b + c + d, m.far, a, b, c, d, m.missed, m.missed_early, m.missed_far
        );
    }
}

/// Twelve made-up slurred notes, all sung this much too late: how many have a
/// clear place.
fn clear_of_twelve(off: f64) -> usize {
    const STEPS: [i32; 12] = [0, 2, 4, 5, 7, 5, 4, 2, 0, 4, 2, 0];
    let line = |k: usize| (0.5 * k as f64, 0.5 * k as f64 + 0.5, 6000.0 + 100.0 * STEPS[k] as f64);
    let melody: Vec<tune::Written> =
        (0..12).map(line).map(|(start, end, cents)| tune::Written { start, end, cents }).collect();
    let note = |k: usize| {
        let (start, end, center) = line(k);
        tune::notes::Note {
            a: (200.0 * start) as usize,
            b: (200.0 * end) as usize,
            start: start + off,
            end: end + off,
            center,
            drift: 0.0,
            vibrato: None,
            level_db: -20.0,
            joined: k > 0,
        }
    };
    let found = tune::follow::follow(&(0..12).map(note).collect::<Vec<_>>(), &melody);
    let clear = |k: &usize| found[*k].place && found[*k].part == tune::follow::Part::Begins(*k);
    (0..12).filter(clear).count()
}

fn early_ones_are_clear() -> bool {
    [-0.08, -0.04, -0.01].iter().all(|&off| clear_of_twelve(off) == 12)
}

type Test = (&'static str, fn());

use tune::follow::tests as reading;
use tune::tests as tuner;

const OF_D: &str = "two_written_notes_heard_as_one_keep_their_place_and_pitch";

/// The tests that a written melody goes through, the likeliest to be red first.
const QUICK: [Test; 17] = [
    ("a_note_in_two_pieces_is_one_and_a_ghost_is_none", reading::a_note_in_two_pieces_is_one_and_a_ghost_is_none),
    ("a_run_that_nobody_wrote_stays_a_run", tuner::a_run_that_nobody_wrote_stays_a_run),
    (OF_D, reading::two_written_notes_heard_as_one_keep_their_place_and_pitch),
    ("a_singer_who_is_flat_as_a_whole_is_understood", reading::a_singer_who_is_flat_as_a_whole_is_understood),
    ("a_late_run_is_read_note_for_note", reading::a_late_run_is_read_note_for_note),
    (
        "pieces_of_a_note_move_along_between_the_notes_around_them",
        tuner::pieces_of_a_note_move_along_between_the_notes_around_them,
    ),
    ("a_slide_up_to_a_note_belongs_to_it", reading::a_slide_up_to_a_note_belongs_to_it),
    ("a_note_sung_twice_shifts_nobody", tuner::a_note_sung_twice_shifts_nobody),
    ("a_note_that_could_be_either_stays_and_is_named", tuner::a_note_that_could_be_either_stays_and_is_named),
    ("a_written_chord_squashes_no_note", tuner::a_written_chord_squashes_no_note),
    ("a_missing_note_shifts_nobody", reading::a_missing_note_shifts_nobody),
    ("a_note_between_two_is_not_clear", reading::a_note_between_two_is_not_clear),
    ("a_late_singer_goes_to_their_own_notes", tuner::a_late_singer_goes_to_their_own_notes),
    ("an_unclear_note_gets_the_pitch_that_is_written_there", tuner::an_unclear_note_gets_the_pitch_that_is_written_there),
    ("what_is_left_out_shifts_nobody", tuner::what_is_left_out_shifts_nobody),
    ("a_note_moved_on_to_the_next_makes_room_for_it", tuner::a_note_moved_on_to_the_next_makes_room_for_it),
    ("a_shift_moves_only_the_note_it_names", tuner::a_shift_moves_only_the_note_it_names),
];
const SLOW: [Test; 3] = [
    ("no_reading_is_better_than_the_one_found", reading::no_reading_is_better_than_the_one_found),
    ("onsets_go_to_the_grid_and_keep_their_order", tuner::onsets_go_to_the_grid_and_keep_their_order),
    ("a_vocal_track_plays_its_tuned_take_from_its_beat", tuner::a_vocal_track_plays_its_tuned_take_from_its_beat),
];

static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Which of these tests are red with the prices that are set (`all`), or only
/// the first. `d`: ask the test that was written for idea d too.
fn red(tests: &[Test], d: bool, all: bool) -> Vec<&'static str> {
    QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
    let asked = tests.iter().filter(|t| d || t.0 != OF_D);
    let fails = asked.filter(|t| std::panic::catch_unwind(t.1).is_err()).map(|t| t.0);
    let red = fails.take(if all { usize::MAX } else { 1 }).collect();
    QUIET.store(false, std::sync::atomic::Ordering::Relaxed);
    red
}

/// May the search try the prices that are set?
fn holds(d: bool) -> bool {
    red(&QUICK, d, false).is_empty() && early_ones_are_clear()
}

/// A difference in cost of up to this share is none.
const SAME: f64 = 1.02;

/// 800 sets of prices anywhere, then 800 near one of the best ten; only such
/// that keep the tests green and the early notes clear. The cheapest first;
/// none if there are too few.
fn tries(cost: &dyn Fn(&[f64; 11], &[bool; 5]) -> f64, on: &[bool; 5], d: bool) -> Vec<(f64, [f64; 11])> {
    let mut dice = Rng::new(3);
    let mut tried: Vec<(f64, [f64; 11])> = Vec::new();
    let steps = |k: usize| ((RANGES[k].1 - RANGES[k].0) / RANGES[k].2).round();
    let price = |k: usize, at: f64| RANGES[k].0 + RANGES[k].2 * at.clamp(0.0, steps(k));
    let mut draws = 0usize;
    while tried.len() < 800 && draws < 2_000_000 {
        draws += 1;
        let p: [f64; 11] = std::array::from_fn(|k| price(k, (steps(k) * dice.unipolar() as f64).round()));
        put(&p, on);
        if holds(d) {
            tried.push((cost(&p, on), p));
        }
    }
    println!("  anywhere: {} sets keep every test green and the early notes clear, in {} draws", tried.len(), draws);
    if tried.len() < 100 {
        return Vec::new();
    }
    tried.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut draws, mut none) = (0usize, 0);
    for round in 0..800 {
        let parent = tried[round % 10].1;
        let next = (0..20_000).find_map(|_| {
            draws += 1;
            let p: [f64; 11] = std::array::from_fn(|k| {
                let at = ((parent[k] - RANGES[k].0) / RANGES[k].2).round();
                let by = if dice.unipolar() < 0.7 { 0.0 } else { (3.0 * dice.bipolar() as f64).round() };
                price(k, at + by)
            });
            put(&p, on);
            holds(d).then_some(p)
        });
        match next {
            Some(p) => tried.push((cost(&p, on), p)),
            None => none += 1,
        }
        tried.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    println!("  near the best: {} more, in {} draws; {} times none was found", 800 - none, draws, none);
    println!("  {:>6} {}", "cost", PRICES.map(|n| format!("{n:>12}")).join(""));
    let mut last = f64::NAN;
    for (cost, p) in tried.iter().filter(|t| std::mem::replace(&mut last, t.0) != t.0).take(25) {
        println!("  {:>6.0} {}", cost, p.map(|v| format!("{v:>12.2}")).join(""));
    }
    tried
}

/// The cheapest set; a2 is meant, a1 only if it is clearly better. The slow
/// tests are asked here.
fn pick(tried: &[(f64, [f64; 11])], on: &[bool; 5], d: bool) -> Option<[f64; 11]> {
    let good = |t: &&(f64, [f64; 11])| {
        put(&t.1, on);
        let red = red(&SLOW, d, true);
        if !red.is_empty() {
            println!("  cost {:.0} is out, red: {}", t.0, red.join(", "));
        }
        red.is_empty()
    };
    let best = tried.iter().find(good)?;
    if !on[0] || best.1[9] == 2.0 {
        return Some(best.1);
    }
    let a2 = tried.iter().filter(|t| t.1[9] == 2.0 && t.0 <= SAME * best.0).find(good);
    println!("  the best a1 {:.0}, a2 within 2 %: {}", best.0, a2.map_or("none".into(), |t| format!("{:.0}", t.0)));
    Some(a2.unwrap_or(best).1)
}

/// Prices and ideas, chosen on takes 1, 3, 5 ... The others are not analysed.
/// The rules: timing-5/bar.txt.
fn search(takes: &[Take]) {
    let loud = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !QUIET.load(std::sync::atomic::Ordering::Relaxed) {
            loud(info)
        }
    }));
    let odd: Vec<&Take> = takes.iter().step_by(2).collect();
    let heard: Vec<tune::Analysis> = odd.iter().map(|t| tune::analyze(&t.x, t.rate)).collect();
    let heard: Vec<&tune::Analysis> = heard.iter().collect();
    let cases = cases(&odd, &heard, &[]);
    let cost = |p: &[f64; 11], on: &[bool; 5]| {
        put(p, on);
        weigh(&cases).cost()
    };
    println!("takes 1, 3, 5 ... only");
    println!("main: wrong pitch on main; wrong: now; gone: of main's, not wrong any more;");
    println!("left: right on main and as sung now; kept: all as sung; vowels: with timing=1");
    println!("\n=== do the tests in here say what they should?");
    let every = |d: bool| [red(&QUICK, d, true), red(&SLOW, d, true)].concat();
    put(&in_the_code(2.0), &[true; 5]);
    let (tests, early) = (every(true), early_ones_are_clear());
    println!("  5b6e8fd1: red {tests:?}, early notes clear: {early}");
    assert!(tests.is_empty() && early, "5b6e8fd1 has to be green");
    println!("\n5b6e8fd1 without one idea at a time:");
    let needed: [bool; 5] = std::array::from_fn(|k| {
        let mut less = [true; 5];
        less[k] = false;
        put(&in_the_code(2.0), &less);
        let tests = every(true);
        println!("  {:<52} red {tests:?}, early notes clear: {}", IDEAS[k], early_ones_are_clear());
        !tests.is_empty() || !early_ones_are_clear()
    });
    put(&CHOSEN, &[true, false, true, true, true]);
    println!("  e489b578: red {:?}, early notes clear: {}", every(true), early_ones_are_clear());

    println!("\n=== first rule: what brings nothing by itself goes out, unless a test needs it");
    let none = cost(&in_the_code(2.0), &[false; 5]);
    let mut on = [true; 5];
    for k in 0..5 {
        let mut only = [false; 5];
        only[k] = true;
        let with = |rule: f64| cost(&in_the_code(rule), &only);
        let by_itself = if k == 0 { with(1.0).min(with(2.0)) } else { with(2.0) };
        on[k] = needed[k] || by_itself < none;
        let why = if !on[k] {
            "OUT"
        } else if by_itself < none {
            "stays"
        } else {
            "stays, a test needs it"
        };
        println!("  {:<52} {:>6.0} against {:.0}: {}", IDEAS[k], by_itself, none, why);
    }

    println!("\n=== 1600 tries");
    let Some(best) = pick(&tries(&cost, &on, true), &on, true) else {
        println!("TOO FEW: matching rests");
        return;
    };
    let with_all = cost(&best, &on);
    println!("\n=== second rule: the idea that is missed least goes out, while the whole");
    println!("    costs at most 2 % more than with all of them ({:.0}), unless a test needs it", with_all);
    loop {
        let mut without: Vec<(f64, usize)> = Vec::new();
        for k in (0..5).filter(|&k| on[k]) {
            let mut less = on;
            less[k] = false;
            let c = cost(&best, &less);
            let tests = every(true);
            let free = tests.is_empty() && early_ones_are_clear();
            println!("  without {:<52} {:>6.0}{}", IDEAS[k], c, if free { "" } else { "  (a test needs it)" });
            if free {
                without.push((c, k));
            }
        }
        match without.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
            Some(&(c, k)) if c <= SAME * with_all => {
                on[k] = false;
                println!("  OUT: {}", IDEAS[k]);
            }
            _ => break,
        }
    }
    println!("\n=== CHOSEN, on takes 1, 3, 5 ...");
    for (k, name) in IDEAS.iter().enumerate().filter(|(k, _)| on[*k]) {
        println!("  {}{}", name, if k == 0 { format!(", rule a{}", best[9]) } else { String::new() });
    }
    PRICES.iter().zip(&best).for_each(|(name, v)| println!("  {name:<12} {v:.2}"));
    put(&best, &on);
    println!("  red {:?}, early notes clear: {}", every(true), early_ones_are_clear());
    show("the chosen one", &weigh(&cases));
    println!("\n=== the other table, for the chosen one: without the marks under 80 ms");
    show_without_brief("the chosen one", &odd, &heard);

    println!("\n=== from the chosen one, one price at a time");
    for (k, name) in PRICES.iter().enumerate() {
        let (from, to, step) = RANGES[k];
        for by in [-2.0, -1.0, 1.0, 2.0] {
            let v = best[k] + by * step;
            if v < from - 1e-9 || v > to + 1e-9 {
                continue;
            }
            let mut p = best;
            p[k] = v;
            put(&p, &on);
            let s = weigh(&cases);
            let missed: Vec<usize> = s.moved.iter().map(|m| m.missed).collect();
            println!(
                "  {name:<12} {v:>7.2} cost {:>5.0}  wrong {:?} of {:?}  left {:?}  alone {:?}  {}",
                s.cost(),
                s.after,
                s.before,
                s.left,
                missed,
                red(&QUICK, true, true).join(", ")
            );
        }
    }

    println!("\n=== what is d worth? Decides nothing: 1600 tries without it, its own test left out");
    let mut less = on;
    less[4] = false;
    match pick(&tries(&cost, &less, false), &less, false) {
        None => println!("  too few sets without d"),
        Some(p) => {
            put(&p, &less);
            show("the best set without d", &weigh(&cases));
        }
    }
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
        Some("--search") => return search(&takes),
        Some("--final") => return last_look(&takes),
        Some("--unseen") => return unseen(&takes),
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
