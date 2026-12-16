// The wavetable: a row of single cycles that oscillator 1 plays in place
// of its own wave (`wt yawn`), and a place in that row (`wt_pos`, 0..1).
// It is read by the oscillator's own ramp, so detune, drift, glide, key
// sync, the sub, sync and FM reach it as they reach a saw.
//
// Nothing folds, because nothing above half the sample rate is ever read:
// a table is kept in bands, each a third of an octave (or less) shorter in
// harmonics than the one before, and a note reads the longest one that
// still fits. Just before a band stops fitting it has faded into the next,
// so a glide never drops a harmonic at once. All cycles have their
// harmonics in the same phase, so a place between two cycles is as full as
// the cycles themselves.
//
// Tables are built when a patch or song that names one is read, and stay
// for good; the voices find them without a lock. They come out the same to
// the bit on every machine: only + - * / and square roots, no C library.

use crate::oscillator::PROGRAM_V;
use std::sync::OnceLock;

/// Amplitude of harmonic `k` (1, 2, ...) at position `p` (0..1).
type Shape = fn(k: f64, p: f64) -> f64;

/// The tables, by the names a patch or song calls them. `wt` is a place in
/// this list, counted from 1, and a host's project keeps that number: a new
/// table goes to the end, and one that is given up keeps its name and
/// place and plays another's shape.
const TABLES: &[(&str, Shape)] = &[("yawn", yawn)];
static BUILT: [OnceLock<Table>; TABLES.len()] = [const { OnceLock::new() }; TABLES.len()];

/// The name for no table: oscillator 1 plays its own wave.
const NONE: &str = "none";

/// Cycles in a row, and harmonics in the fullest of them: enough for a C1
/// to reach 16.7 kHz.
const CYCLES: usize = 33;
const HARMONICS: usize = 512;
/// Points in the longest cycle (see `Band::new`).
const LONGEST: usize = 8 * HARMONICS;

/// Where a band starts to fade into the next, as a share of its limit.
const FADE_FROM: f32 = 0.97;
/// How fast a voice follows `wt_pos`: two poles of this many seconds. A
/// lane's steps leave no stairs, and a sweep in a sixteenth keeps its shape.
const GLIDE_S: f32 = 0.003;
/// How long another table takes to come in under a sounding note.
const SWAP_S: f32 = 0.005;

/// One hump climbing four octaves through the harmonics over a saw that
/// opens with it, the even harmonics coming in on the way: hollow and shut
/// at the bottom, wide open at the top.
fn yawn(k: f64, p: f64) -> f64 {
    let centre = 2.0 * crate::lanes::exp2([4.0 * p as f32])[0] as f64;
    let r = k / centre;
    // 1 at the centre, the same to both sides in octaves
    let near = 2.0 / (r + 1.0 / r);
    let near3 = near * near * near;
    let hump = near3 * near3 * near3 * near3;
    let open = 1.0 / (1.0 + r * r / 16.0);
    let even = if k % 2.0 == 0.0 { 0.25 + 0.75 * p } else { 1.0 };
    let top = ((k - 200.0) / 100.0).max(0.0);
    (0.3 + 8.0 * hump) * open * even / (k * (1.0 + top * top))
}

/// `wt`'s number for a table's name, the table built if it is the first to
/// ask. Not for the audio thread.
pub fn find(name: &str) -> Option<f32> {
    if name == NONE {
        return Some(0.0);
    }
    build(name).map(|(i, _)| (i + 1) as f32)
}

/// The table itself, for a caller with its own ramp (`Table::read`). Not
/// for the audio thread either.
pub fn table(name: &str) -> Option<&'static Table> {
    build(name).map(|(_, table)| table)
}

fn build(name: &str) -> Option<(usize, &'static Table)> {
    let i = TABLES.iter().position(|(n, _)| *n == name)?;
    Some((i, BUILT[i].get_or_init(|| Table::new(TABLES[i].1))))
}

/// The name `find` gives that number for.
pub fn name(id: f32) -> &'static str {
    (id as usize).checked_sub(1).and_then(|i| TABLES.get(i)).map_or(NONE, |t| t.0)
}

/// `none, yawn, ...`, for messages.
pub fn names() -> String {
    std::iter::once(NONE).chain(TABLES.iter().map(|t| t.0)).collect::<Vec<_>>().join(", ")
}

fn built(id: f32) -> Option<&'static Table> {
    BUILT.get((id as usize).checked_sub(1)?)?.get()
}

/// Every cycle of a table with its harmonics up to `limit`.
struct Band {
    /// Twice the harmonics: a step of `1 / limit` cycles a sample puts the
    /// highest of them at half the sample rate.
    limit: f32,
    len: usize,
    /// Cycle after cycle, each with its last point in front and its first
    /// two behind, for the curve.
    points: Vec<f32>,
}

pub struct Table {
    bands: Vec<Band>,
}

impl Table {
    fn new(shape: Shape) -> Self {
        let sines: Vec<f64> = (0..LONGEST).map(|i| sine(i as f64 / LONGEST as f64)).collect();
        let cycles: Vec<Vec<f64>> = (0..CYCLES)
            .map(|c| {
                let place = c as f64 / (CYCLES - 1) as f64;
                let cycle: Vec<f64> = (1..=HARMONICS).map(|k| shape(k as f64, place)).collect();
                // As loud as a saw at every place, all harmonics together.
                // One gain for all bands: a harmonic keeps its level when
                // its neighbours no longer fit, so a note sounds the same at
                // every sample rate, and FM doesn't pump it
                let power: f64 = cycle.iter().map(|a| a * a).sum();
                let half = 0.5 * (2.0 / (3.0 * power)).sqrt();
                cycle.iter().map(|a| half * a).collect()
            })
            .collect();
        let mut bands = Vec::new();
        let (mut top, mut last) = (HARMONICS as f64, usize::MAX);
        while top >= 1.0 {
            let harmonics = top as usize;
            if harmonics != last {
                bands.push(Band::new(&cycles, harmonics, &sines));
            }
            last = harmonics;
            // A third of an octave shorter, 2^(-1/3). From 64 harmonics down,
            // where a note's own end lies in its loudest part, a sixth: then
            // what a band leaves out for want of a better one is over 20 kHz
            // at 48 kHz
            top *= if harmonics > 64 { 0.793_700_525_984_1 } else { 0.890_898_718_140_4 };
        }
        Self { bands }
    }

    /// The table at `phase` (0..1, a cycle starts at zero and rises) and
    /// `pos` (held to 0..1, not smoothed), for a note that moves on by
    /// `step` cycles a sample, either way. `band` is the caller's note of
    /// where it read last, 0 to begin with. A low note has the power of a
    /// saw of -1..1 at every place, with peaks of about 4 at a bright one; a
    /// high note loses what lies above half the sample rate.
    #[inline]
    pub fn read(&self, band: &mut usize, phase: f64, step: f32, pos: f32) -> f32 {
        // (max first: what is no number reads the first cycle)
        let (step, pos) = (step.abs(), pos.max(0.0).min(1.0));
        while *band > 0 && self.bands[*band - 1].limit * step <= 1.0 {
            *band -= 1;
        }
        while self.bands.get(*band).is_some_and(|b| b.limit * step > 1.0) {
            *band += 1;
        }
        // (above half the sample rate there is no band left, and no sound)
        let Some(b) = self.bands.get(*band) else { return 0.0 };
        let y = b.read(phase, pos);
        let fade = (b.limit * step - FADE_FROM) * (1.0 / (1.0 - FADE_FROM));
        if fade <= 0.0 {
            return y;
        }
        let next = self.bands.get(*band + 1).map_or(0.0, |b| b.read(phase, pos));
        y + (next - y) * fade
    }
}

impl Band {
    fn new(cycles: &[Vec<f64>], harmonics: usize, sines: &[f64]) -> Self {
        // The curve through the points (`read`) keeps the images of a
        // harmonic (k / (len - k))^4 down: 94 dB at sixteen points to the
        // highest one, 68 at eight, for the bands whose top is quiet anyway
        let each = if harmonics > 128 { 8 } else { 16 };
        let len = (each * harmonics.max(16)).next_power_of_two();
        let mut points = Vec::with_capacity(cycles.len() * (len + 3));
        // Two cycles a transform: one in its real part, one in the other
        for pair in cycles.chunks(2) {
            let mut z = vec![[0.0f64; 2]; len];
            for (part, cycle) in pair.iter().enumerate() {
                for (i, a) in cycle[..harmonics].iter().enumerate() {
                    let (k, turned) = (i + 1, 1 - part);
                    // What the curve takes off a harmonic, given back here
                    let x = k as f64 / len as f64;
                    let curve = sine(0.5 * x) / (std::f64::consts::PI * x);
                    let a = a / (curve * curve * curve * curve);
                    // Every second one upside down: what is steep in the
                    // cycle lies in its middle, and its ends are calm
                    let a = if i % 2 == 0 { a } else { -a };
                    // a sine is -i/2 at k and +i/2 at -k; times i for the
                    // second cycle
                    let a = if part == 0 { -a } else { a };
                    z[k][turned] += a;
                    z[len - k][turned] -= a;
                }
            }
            transform(&mut z, sines);
            for part in 0..pair.len() {
                points.push(z[len - 1][part] as f32);
                points.extend(z.iter().map(|v| v[part] as f32));
                points.extend(z[..2].iter().map(|v| v[part] as f32));
            }
        }
        Self { limit: 2.0 * harmonics as f32, len, points }
    }

    #[inline]
    fn read(&self, phase: f64, pos: f32) -> f32 {
        let place = pos * (CYCLES - 1) as f32;
        // (by way of u32: plain x86-64 has no one instruction to usize)
        let cycle = (place as u32 as usize).min(CYCLES - 2);
        let between = place - cycle as f32;
        let at = phase * self.len as f64;
        let i = (at as u32 as usize).min(self.len - 1);
        let x = (at - i as f64) as f32;
        // The cubic B-spline over four points
        let (x2, x3) = (x * x, x * x * x);
        const SIXTH: f32 = 1.0 / 6.0;
        let w = [
            SIXTH * (1.0 - 3.0 * x + 3.0 * x2 - x3),
            SIXTH * (4.0 - 6.0 * x2 + 3.0 * x3),
            SIXTH * (1.0 + 3.0 * x + 3.0 * x2 - 3.0 * x3),
            SIXTH * x3,
        ];
        let start = cycle * (self.len + 3) + i;
        let (a, b) = (&self.points[start..start + 4], &self.points[start + self.len + 3..][..4]);
        let mut y = 0.0;
        for j in 0..4 {
            y += w[j] * (a[j] + (b[j] - a[j]) * between);
        }
        y
    }
}

/// sin(2 pi x) for 0 <= x <= 1, by its power series.
fn sine(x: f64) -> f64 {
    let x = if x > 0.75 { x - 1.0 } else if x > 0.25 { 0.5 - x } else { x };
    let t = std::f64::consts::TAU * x;
    let (mut term, mut sum) = (t, t);
    for n in 1..=10 {
        let m = (2 * n) as f64;
        term *= -t * t / (m * (m + 1.0));
        sum += term;
    }
    sum
}

/// z[n] becomes the sum over k of z[k] e^(2 pi i k n / N), N a power of two
/// up to LONGEST; `sines` is one cycle of LONGEST points.
fn transform(z: &mut [[f64; 2]], sines: &[f64]) {
    let n = z.len();
    for i in 1..n {
        let j = i.reverse_bits() >> (usize::BITS - n.ilog2());
        if i < j {
            z.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        for whole in z.chunks_exact_mut(2 * half) {
            let (a, b) = whole.split_at_mut(half);
            for k in 0..half {
                let turn = k * (LONGEST / (2 * half));
                let (cos, sin) = (sines[turn + LONGEST / 4], sines[turn]);
                let (re, im) = (b[k][0] * cos - b[k][1] * sin, b[k][0] * sin + b[k][1] * cos);
                b[k] = [a[k][0] - re, a[k][1] - im];
                a[k] = [a[k][0] + re, a[k][1] + im];
            }
        }
        half *= 2;
    }
}

/// One voice card's place in a table.
#[derive(Clone, Default)]
pub struct Reader {
    table: Option<&'static Table>,
    /// The table before this one (None: the oscillator's own wave) while it
    /// goes out, and how far this one is in, 0..1.
    was: Option<&'static Table>,
    out: bool,
    fade: f32,
    band: usize,
    /// `wt_pos` as set, and the two poles that follow it.
    target: f32,
    mid: f32,
    pos: f32,
}

impl Reader {
    /// The card's `wt` and `wt_pos`. A silent card starts right there.
    pub fn set(&mut self, id: f32, pos: f32, sounding: bool) {
        let table = built(id);
        self.target = pos;
        if !sounding || self.table.is_none() {
            (self.mid, self.pos) = (pos, pos);
        }
        let same = self.table.map(std::ptr::from_ref) == table.map(std::ptr::from_ref);
        if !same {
            (self.was, self.out, self.fade) = (self.table, sounding, 0.0);
            self.table = table;
        }
        self.out &= sounding;
    }

    /// Whether there is anything to read.
    #[inline]
    pub fn active(&self) -> bool {
        self.table.is_some() || self.out
    }

    /// Whether the oscillator's own wave is heard.
    #[inline]
    pub fn wants_own_wave(&self) -> bool {
        self.table.is_none() || self.out && self.was.is_none()
    }

    /// Oscillator 1's sample in volts, `own` being the one it made itself,
    /// its ramp at `phase` and moving at `hz`.
    #[inline]
    pub fn next(&mut self, own: f32, phase: f64, hz: f32, rate: f32) -> f32 {
        let dt = 1.0 / rate;
        let k = (dt * (1.0 / GLIDE_S)).min(1.0);
        // (arrived for good, or it would creep down among the denormals)
        let follow = |at: f32, to: f32| if (to - at).abs() < 1e-6 { to } else { at + (to - at) * k };
        self.mid = follow(self.mid, self.target);
        self.pos = follow(self.pos, self.mid);
        let (pos, step) = (self.pos, hz * dt);
        // Key sync restarts the ramp at 0.25: there a cycle begins, at zero
        let phase = if phase < 0.25 { phase + 0.75 } else { phase - 0.25 };
        let mut read = |table: Option<&Table>| match table {
            Some(t) => PROGRAM_V * t.read(&mut self.band, phase, step, pos),
            None => own,
        };
        let new = read(self.table);
        if !self.out {
            return new;
        }
        let old = read(self.was);
        self.fade += dt * (1.0 / SWAP_S);
        self.out = self.fade < 1.0;
        old + (new - old) * self.fade.min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;
    const N: usize = 1 << 15;

    /// N samples of a table on a note whose harmonics each fill one bin of a
    /// transform that long: `turns` cycles in all, `pos` at every sample.
    fn play(table: &Table, turns: usize, pos: impl Fn(usize) -> f32) -> Vec<f32> {
        let step = turns as f64 / N as f64;
        let mut band = 0;
        (0..N).map(|i| table.read(&mut band, (i as f64 * step + 0.137).fract(), step as f32, pos(i))).collect()
    }

    /// Power in every bin.
    fn spectrum(x: &[f32]) -> Vec<f64> {
        let (mut re, mut im) = (x.to_vec(), vec![0.0; x.len()]);
        crate::spectral::fft(&mut re, &mut im, false);
        re.iter().zip(&im).take(x.len() / 2).map(|(&a, &b)| (a as f64).powi(2) + (b as f64).powi(2)).collect()
    }

    fn turns(note: i32) -> usize {
        let hz = 440.0 * ((note - 69) as f64 / 12.0).exp2();
        (hz * N as f64 / SR) as usize | 1
    }

    /// From C1 to C8, at every place in every table, all that is not a
    /// harmonic of the note lies 80 dB under it.
    #[test]
    fn nothing_folds() {
        for (name, _) in TABLES {
            for note in (24..=108).step_by(3) {
                for pos in [0.0, 0.3, 0.52, 0.77, 1.0] {
                    let turns = turns(note);
                    let p = spectrum(&play(table(name).unwrap(), turns, |_| pos));
                    let all: f64 = p.iter().sum();
                    let folded: f64 = p.iter().enumerate().filter(|(i, _)| i % turns != 0).map(|(_, p)| p).sum();
                    let db = 10.0 * (folded / all).log10();
                    assert!(db < -80.0, "{name}, note {note}, {pos}: {db:.1} dB");
                }
            }
        }
    }

    /// A table gets brighter all the way, and is as loud between its cycles
    /// as on them.
    #[test]
    fn the_way_through_a_table_climbs_and_never_thins() {
        for (name, _) in TABLES {
            for note in [36, 48, 60] {
                let turns = turns(note);
                let mut before = 0.0;
                for i in 0..=64 {
                    let p = spectrum(&play(table(name).unwrap(), turns, |_| i as f32 / 64.0));
                    let all: f64 = p.iter().sum();
                    let rms = (2.0 * all).sqrt() / N as f64;
                    let db = 20.0 * (rms * 3f64.sqrt()).log10();
                    assert!(db.abs() < 0.5, "{name}, note {note}, {i}/64: {db:.2} dB");
                    if i % 4 != 0 {
                        continue;
                    }
                    let bright = p.iter().enumerate().map(|(i, p)| i as f64 * p).sum::<f64>() / all;
                    assert!(bright > before, "{name}, note {note}, {i}/64: {bright:.1} after {before:.1}");
                    before = bright;
                }
            }
        }
    }

    /// The same note at four times the rate, as under FM or in a song at
    /// 192 kHz, has the same harmonics.
    #[test]
    fn a_note_sounds_the_same_at_every_rate() {
        for (name, _) in TABLES {
            let t = table(name).unwrap();
            for (note, pos) in [(60, 0.4), (60, 1.0), (84, 0.4), (84, 1.0), (100, 0.7), (100, 1.0)] {
                let turns = turns(note) / 4;
                let once = spectrum(&play(t, 4 * turns, |_| pos));
                let four = spectrum(&play(t, turns, |_| pos));
                for k in (1..).take_while(|k| k * 4 * turns < N * 7 / 20) {
                    let db = 10.0 * (once[k * 4 * turns] / four[k * turns]).log10();
                    assert!(db.abs() < 0.1, "{name}, note {note}, {pos}, harmonic {k}: {db:.2} dB");
                }
            }
        }
    }

    /// A note gliding up four octaves through all the bands stays free of
    /// clicks: no sample is further from its neighbours' line than in held notes.
    #[test]
    fn a_glide_crosses_the_bands_without_a_click() {
        let bend = |x: &[f32]| x.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0f32, f32::max);
        let t = table("yawn").unwrap();
        let held = (48..=96).map(|n| bend(&play(t, turns(n), |_| 1.0))).fold(0.0, f32::max);
        let (mut phase, mut band) = (0.0f64, 0);
        let glide: Vec<f32> = (0..2 * N)
            .map(|i| {
                let step = 130.8 / SR * (4.0 * i as f64 / (2 * N) as f64).exp2();
                phase = (phase + step).fract();
                t.read(&mut band, phase, step as f32, 1.0)
            })
            .collect();
        assert!(bend(&glide) < 1.1 * held, "{} after {held}", bend(&glide));
    }

    /// A jump of the knob, a table going in and one going out: none clicks
    /// under a sounding note.
    #[test]
    fn moves_do_not_click() {
        let yawn = find("yawn").unwrap();
        let mut r = Reader::default();
        let mut phase = 0.0f64;
        let mut run = |r: &mut Reader, n: usize| {
            let mut last = None;
            (0..n).fold(0.0f32, |worst, _| {
                phase = (phase + 65.4 / SR).fract();
                let own = PROGRAM_V * (2.0 * phase as f32 - 1.0).abs();
                let y = r.next(own, phase, 65.4, SR as f32);
                let step = (y - last.replace(y).unwrap_or(y)).abs();
                worst.max(step)
            })
        };
        r.set(yawn, 1.0, false);
        let bright = run(&mut r, 4_800);
        let mut worst = 0.0f32;
        for (id, pos) in [(yawn, 0.0), (yawn, 1.0), (0.0, 1.0), (yawn, 0.4), (0.0, 0.0)] {
            r.set(id, pos, true);
            worst = worst.max(run(&mut r, 2_400));
        }
        assert!(worst < 1.2 * bright, "{worst} after {bright}");
        assert!(!r.active(), "none is none once it has faded");
    }

    /// A formula in a song may send the place anywhere: it stays in the table.
    #[test]
    fn a_wild_place_is_held_in_the_table() {
        let t = table("yawn").unwrap();
        let at = |step: f32, pos: f32| t.read(&mut 0, 0.3, step, pos);
        assert_eq!((at(0.01, 40.0), at(0.01, -3.0)), (at(0.01, 1.0), at(0.01, 0.0)));
        assert_eq!((at(0.01, f32::NAN), at(-0.01, 0.5)), (at(0.01, 0.0), at(0.01, 0.5)));
    }

    /// Key sync starts a note at 0.25 on the ramp, and a table at zero.
    #[test]
    fn a_synced_key_starts_from_silence() {
        for (name, _) in TABLES {
            for pos in [0.0, 0.4, 1.0] {
                let mut r = Reader::default();
                r.set(find(name).unwrap(), pos, false);
                let y = r.next(0.0, 0.25, 110.0, SR as f32);
                assert!(y.abs() < 1e-3 * PROGRAM_V, "{name} at {pos} starts at {y}");
            }
        }
    }

    #[test]
    fn names_and_numbers_agree() {
        assert_eq!((find("none"), name(0.0)), (Some(0.0), "none"));
        for (n, _) in TABLES {
            assert_eq!(name(find(n).unwrap()), *n);
        }
        assert_eq!(find("no such table"), None);
        assert!(names().starts_with("none, yawn"));
    }

    #[test]
    fn a_patch_and_a_song_call_it_by_name() {
        use crate::song::{params_from_patch, parse_song_text};
        let p = params_from_patch("wt yawn\nwt_pos 0.25\n").unwrap();
        assert!(crate::patch::serialize(&p).contains("wt yawn\nwt_pos 0.25\n"));
        for wrong in ["howl", "3", "1"] {
            let error = params_from_patch(&format!("wt {wrong}\n")).err().unwrap();
            assert!(error.contains("none, yawn"), "a table goes by its name: {error}");
        }
        let song = |line: &str| parse_song_text(&format!("bpm 120\ntrack a\nC3:4\n{line}\n"));
        assert!(song("set a.wt=yawn a.wt_pos=0.5").is_ok());
        assert!(song("automate a.wt_pos\n0 1:4").is_ok());
        assert!(song("set a.wt=1").is_err());
        assert!(song("automate a.wt\n1").is_err(), "and stays for the song");
    }

    /// The same bits on every machine: the sum was worked out with the same steps in
    /// Python, on another one.
    #[test]
    fn every_machine_builds_the_same_table() {
        let sum = table("yawn").unwrap().bands.iter().flat_map(|b| &b.points).fold(0u64, |sum, p| {
            (sum ^ p.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3)
        });
        assert_eq!(sum, 0x9664_76bf_81b1_f43a, "{sum:#x}");
    }
}
