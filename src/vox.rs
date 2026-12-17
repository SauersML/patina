// The voice of the machine — a formant speech synthesizer, plus the
// plumbing that lets it talk through the vocoder.
//
// The voice here is built the way speech was built before data: a glottal
// pulse train (Rosenberg's two-piece flow model, 1971) and a noise source
// excite a cascade of second-order resonators standing in for the vocal
// tract — Dennis Klatt's cascade formant synthesizer (JASA 1980), the
// architecture inside DECtalk and, before it, the hand-operated Voder.
// Nothing is sampled and nothing is learned: every phoneme is a column of
// numbers (formant frequencies, bandwidths, source amplitudes), so every
// aspect of the delivery — pitch, duration, loudness, breath — is a knob
// that stays live down to the individual phoneme.
//
// In a song, a vox track's notes carry lyrics as ARPAbet phonemes:
//
//   track vocal vox
//     C4:2=HH-EH   G4:2=L-OW:300@0.8
//
// The syllable rides the note the way a singer sings it: the VOWEL owns
// the beat. The song scheduler fires each syllable `onset_lead_ms`
// early (`VoxLead`), so onset consonants speak INTO the beat — stealing
// their time from the previous note's tail, never the vowel's — and the
// nucleus lands on the note-on. The vowel sustains while the key is
// held (pitch follows the lowest held note), and coda consonants speak
// at note-off — which is how singers treat codas too. `:ms` fixes any
// phoneme's length in milliseconds
// (a vowel given an explicit length stops sustaining); `@amp` scales its
// loudness. Note velocity scales the whole syllable.
//
// Sung-diction rules (after taygetea's DICTION.md, the headless
// DiffSinger recipe — its mechanisms generalize to any sung synthesis):
// a held diphthong keeps its nucleus and turns only at the tail (the
// offglide is its own short segment fired at note-off); glide and coda
// begin before the note-off when the song's next syllable is due too soon,
// and take their time from the end of the vowel; coda nasals get
// duration floors (shorter murmurs read as a head cold); a `.`/`?`
// phrase edge releases a final stop (voiced -> faint schwa "gold-uh",
// unvoiced -> aspiration) so line-final consonants don't die; and a
// syllable starting with the consonant the last one ended on gets a
// re-articulation gap so "pale light" keeps both L's.
//
// The speech itself normally never reaches the output: it is the
// MODULATOR of the channel vocoder (vocoder.rs), articulating the synth
// voices that the same notes play as the CARRIER. `vox_dry` brings up the
// raw voice itself; `wav=` on the track replaces the internal voice with
// any recorded voice as modulator.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use crate::noise::NoiseSource;
use crate::oscillator::PROGRAM_V;
use crate::vocoder::Vocoder;

/// Reserved song channel for the voice box (the drums own u16::MAX).
pub const VOX_CHANNEL: u16 = u16::MAX - 1;

/// A knob write. Every voice-box control is also an automation lane, and
/// automation values are parsed floats — `automate vox_breath NaN` is a
/// song the parser accepts. `f32::clamp` returns NaN unchanged, and both
/// the tract (recursive resonators) and the smoothed output gains
/// (`level += (target - level) * k`) never recover from a single NaN: the
/// voice box goes silent for the rest of the session. A non-finite write
/// is dropped, so the knob keeps the position it had; infinities still
/// clamp to the stop.
#[inline]
fn knob(current: f32, v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() {
        current
    } else {
        v.clamp(lo, hi)
    }
}

/// Fourth formant: fixed, like the higher tract resonances it stands for.
pub(crate) const F4: f32 = 3300.0;
pub(crate) const B4: f32 = 280.0;

/// A vowel with no explicit length inside a multi-vowel syllable.
const INNER_VOWEL_MS: f32 = 160.0;

/// Diphthong offglide length: a singer holds the nucleus and turns in
/// the last ~140 ms — shorter when a coda still needs the air.
const OFFGLIDE_MS: f32 = 140.0;
const OFFGLIDE_CODA_MS: f32 = 100.0;

/// How strong that offglide is against its vowel while the note still sounds
/// in full, before the next syllable. On its way the first formant meets an
/// overtone, and behind the band vocoder an "I" as strong as its "aaa" ends in
/// a swell: over five diphthongs and 25 notes one in ten by 4.2 dB or more,
/// with this one in ten by 1.7.
const OFFGLIDE_LEVEL: f32 = 0.6;

/// Coda nasal murmur floors. Speech-length coda nasals read hyponasal
/// ("mine" -> "mide"); sung NG needs near-syllable weight ("-ings").
const CODA_NASAL_MS: f32 = 110.0;
const CODA_NG_MS: f32 = 180.0;

/// Re-articulation gap when a syllable starts with the consonant the
/// previous one ended on (geminate junctions otherwise fuse).
const GEMINATE_GAP_MS: f32 = 45.0;

// ---------------------------------------------------------------------------
// Phonemes
// ---------------------------------------------------------------------------

/// ARPAbet, the same alphabet CMUdict uses. Vowels and diphthongs first,
/// then glides/liquids, nasals, fricatives, stops, affricates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[rustfmt::skip]
pub enum Phoneme {
    AA, AE, AH, AO, EH, ER, IH, IY, UH, UW,
    AY, AW, EY, OW, OY,
    W, Y, L, R,
    M, N, NG,
    F, TH, S, SH, HH,
    V, DH, Z, ZH,
    P, B, T, D, K, G,
    CH, JH,
}

/// One phoneme of a lyric with its per-phoneme overrides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricPhone {
    pub ph: Phoneme,
    /// Explicit duration in milliseconds; None = the phoneme's own timing
    /// (and vowels sustain to the note-off).
    pub ms: Option<f32>,
    /// Loudness scale for this phoneme alone.
    pub amp: f32,
    /// CMUdict-style stress on vowels: 1 primary, 2 secondary, 0 reduced.
    /// None = let the prosody planner decide (first vowel primary).
    pub stress: Option<u8>,
}

/// How a syllable relates to its phrase edge, from lyric punctuation:
/// `=HH-OW-M.` falls (statement), `=HH-OW-M?` rises (question).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    None,
    Fall,
    Rise,
}

/// A parsed lyric: the phonemes plus any phrase-boundary mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Syllable {
    pub phones: Vec<LyricPhone>,
    pub boundary: Boundary,
}

/// Segments the queue and the coda hold without growing: two for each phone
/// of the longest syllable a live player sends, and the joins around them.
const SEGS: usize = 2 * MAX_LIVE_PHONES + 8;

/// The longest syllable a live player (osc.rs) may send.
pub const MAX_LIVE_PHONES: usize = 16;

/// Continuant targets: formants, bandwidths, source amplitudes, timing.
#[derive(Clone, Copy)]
struct Spec {
    f: [f32; 3],
    bw: [f32; 3],
    voiced: f32,
    fric: f32,
    fric_f: f32,
    fric_bw: f32,
    asp: f32,
    ms: f32,
    slew_ms: f32,
}

impl Phoneme {
    pub fn from_name(name: &str) -> Option<Self> {
        use Phoneme::*;
        Some(match name.to_ascii_uppercase().as_str() {
            "AA" => AA,
            "AE" => AE,
            "AH" => AH,
            "AO" => AO,
            "EH" => EH,
            "ER" => ER,
            "IH" => IH,
            "IY" => IY,
            "UH" => UH,
            "UW" => UW,
            "AY" => AY,
            "AW" => AW,
            "EY" => EY,
            "OW" => OW,
            "OY" => OY,
            "W" => W,
            "Y" => Y,
            "L" => L,
            "R" => R,
            "M" => M,
            "N" => N,
            "NG" => NG,
            "F" => F,
            "TH" => TH,
            "S" => S,
            "SH" => SH,
            "HH" => HH,
            "V" => V,
            "DH" => DH,
            "Z" => Z,
            "ZH" => ZH,
            "P" => P,
            "B" => B,
            "T" => T,
            "D" => D,
            "K" => K,
            "G" => G,
            "CH" => CH,
            "JH" => JH,
            _ => return None,
        })
    }

    /// Does this phoneme carry the syllable (sustain under a held note)?
    pub fn is_vowel(self) -> bool {
        use Phoneme::*;
        matches!(
            self,
            AA | AE | AH | AO | EH | ER | IH | IY | UH | UW | AY | AW | EY | OW | OY
        )
    }

    /// Where the first three formants are, and how wide, Hz.
    pub(crate) fn formants(self) -> ([f32; 3], [f32; 3]) {
        let s = self.spec();
        (s.f, s.bw)
    }

    /// Diphthongs glide from their Spec targets to a second vowel's.
    fn glide_to(self) -> Option<[f32; 3]> {
        use Phoneme::*;
        Some(match self {
            AY | OY => Phoneme::IY.spec().f, // "eye", "boy" end high-front
            AW => Phoneme::UW.spec().f,      // "how" ends high-back
            EY => Phoneme::IY.spec().f,      // "day"
            OW => Phoneme::UW.spec().f,      // "go"
            _ => return None,
        })
    }

    /// Stops: (closure ms, voiced bar, burst center, burst bw, burst amp).
    fn stop(self) -> Option<(f32, bool, f32, f32, f32)> {
        use Phoneme::*;
        Some(match self {
            P => (55.0, false, 900.0, 1600.0, 0.55),
            B => (50.0, true, 900.0, 1600.0, 0.45),
            T => (55.0, false, 4400.0, 2600.0, 0.8),
            D => (45.0, true, 4400.0, 2600.0, 0.6),
            K => (60.0, false, 1990.0, 1500.0, 0.75),
            G => (50.0, true, 1990.0, 1500.0, 0.6),
            // Affricates: a stop closure released into a long SH/ZH hiss
            CH => (60.0, false, 2300.0, 1300.0, 0.9),
            JH => (50.0, true, 2300.0, 1300.0, 0.7),
            _ => return None,
        })
    }

    /// Formant and source targets. Vowel formants are the classic male
    /// averages (Peterson & Barney 1952, as tabulated by Klatt); consonant
    /// loci and frication spectra follow Klatt 1980's synthesis tables.
    #[rustfmt::skip]
    fn spec(self) -> Spec {
        use Phoneme::*;
        // (f1 f2 f3, bw1 bw2 bw3, voiced, fric, fric_f, fric_bw, asp, ms, slew)
        let t = |f: [f32; 3], bw: [f32; 3], voiced: f32, fric: f32,
                 fric_f: f32, fric_bw: f32, asp: f32, ms: f32, slew_ms: f32| Spec {
            f, bw, voiced, fric, fric_f, fric_bw, asp, ms, slew_ms,
        };
        match self {
            // Vowels: sustained, fully voiced
            AA => t([730.0, 1090.0, 2440.0], [90.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 180.0, 45.0),
            AE => t([660.0, 1720.0, 2410.0], [80.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 180.0, 45.0),
            AH => t([640.0, 1190.0, 2390.0], [80.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 150.0, 45.0),
            AO => t([570.0,  840.0, 2410.0], [80.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 180.0, 45.0),
            EH => t([530.0, 1840.0, 2480.0], [70.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 170.0, 45.0),
            ER => t([490.0, 1350.0, 1690.0], [80.0, 100.0, 140.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 180.0, 45.0),
            IH => t([390.0, 1990.0, 2550.0], [60.0,  90.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 140.0, 45.0),
            IY => t([270.0, 2290.0, 3010.0], [50.0,  90.0, 160.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 170.0, 45.0),
            UH => t([440.0, 1020.0, 2240.0], [70.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 140.0, 45.0),
            UW => t([300.0,  870.0, 2240.0], [60.0, 100.0, 150.0], 1.0, 0.0, 0.0, 1000.0, 0.02, 180.0, 45.0),
            // Diphthongs start at their first element (glide_to has the rest)
            AY | AW => Spec { ms: 220.0, ..AA.spec() },
            EY      => Spec { ms: 200.0, ..EH.spec() },
            OW | OY => Spec { ms: 220.0, ..AO.spec() },
            // Glides and liquids: voiced, slow-slewing formant gestures
            W  => t([300.0,  610.0, 2200.0], [60.0,  90.0, 150.0], 0.9, 0.0, 0.0, 1000.0, 0.0, 75.0, 55.0),
            Y  => t([270.0, 2290.0, 3010.0], [50.0,  90.0, 160.0], 0.9, 0.0, 0.0, 1000.0, 0.0, 65.0, 55.0),
            L  => t([360.0, 1300.0, 2700.0], [70.0, 100.0, 160.0], 0.9, 0.0, 0.0, 1000.0, 0.0, 70.0, 40.0),
            R  => t([310.0, 1060.0, 1380.0], [70.0, 100.0, 120.0], 0.9, 0.0, 0.0, 1000.0, 0.0, 80.0, 55.0),
            // Nasals: murmur through a damped tract
            M  => t([280.0,  900.0, 2200.0], [120.0, 200.0, 250.0], 0.55, 0.0, 0.0, 1000.0, 0.0, 70.0, 25.0),
            N  => t([280.0, 1700.0, 2600.0], [120.0, 200.0, 250.0], 0.55, 0.0, 0.0, 1000.0, 0.0, 65.0, 25.0),
            NG => t([280.0, 2300.0, 2750.0], [120.0, 200.0, 250.0], 0.55, 0.0, 0.0, 1000.0, 0.0, 90.0, 25.0),
            // Voiceless fricatives: shaped noise, no voicing
            F  => t([340.0, 1100.0, 2080.0], [90.0, 120.0, 180.0], 0.0, 0.35, 4500.0, 3500.0, 0.0, 95.0, 25.0),
            TH => t([320.0, 1290.0, 2540.0], [90.0, 120.0, 180.0], 0.0, 0.3, 5000.0, 3500.0, 0.0, 85.0, 25.0),
            S  => t([320.0, 1390.0, 2530.0], [90.0, 120.0, 180.0], 0.0, 1.0, 6000.0, 2600.0, 0.0, 105.0, 25.0),
            SH => t([300.0, 1840.0, 2750.0], [90.0, 120.0, 180.0], 0.0, 1.0, 2300.0, 1300.0, 0.0, 105.0, 25.0),
            HH => t([500.0, 1500.0, 2500.0], [150.0, 200.0, 250.0], 0.0, 0.0, 0.0, 1000.0, 0.7, 75.0, 30.0),
            // Voiced fricatives: buzz and noise together
            V  => t([340.0, 1100.0, 2080.0], [90.0, 120.0, 180.0], 0.55, 0.25, 4500.0, 3500.0, 0.0, 60.0, 25.0),
            DH => t([320.0, 1290.0, 2540.0], [90.0, 120.0, 180.0], 0.55, 0.2, 5000.0, 3500.0, 0.0, 50.0, 25.0),
            Z  => t([320.0, 1390.0, 2530.0], [90.0, 120.0, 180.0], 0.5, 0.7, 6000.0, 2600.0, 0.0, 85.0, 25.0),
            ZH => t([300.0, 1840.0, 2750.0], [90.0, 120.0, 180.0], 0.5, 0.7, 2300.0, 1300.0, 0.0, 85.0, 25.0),
            // Stops carry their vowel-transition locus here; closure and
            // burst are built as separate segments
            P | B => t([400.0, 1100.0, 2150.0], [90.0, 120.0, 180.0], 0.0, 0.0, 0.0, 1000.0, 0.0, 12.0, 8.0),
            T | D => t([320.0, 1800.0, 2600.0], [90.0, 120.0, 180.0], 0.0, 0.0, 0.0, 1000.0, 0.0, 12.0, 8.0),
            K | G => t([300.0, 1990.0, 2850.0], [90.0, 120.0, 180.0], 0.0, 0.0, 0.0, 1000.0, 0.0, 14.0, 8.0),
            CH | JH => t([300.0, 1840.0, 2750.0], [90.0, 120.0, 180.0], 0.0, 0.0, 0.0, 1000.0, 0.0, 70.0, 8.0),
        }
    }
}

/// Parse a lyric: dash-separated ARPAbet, each phoneme optionally
/// carrying a stress digit (vowels: `OW1`, `AH0`), `:ms` (length in
/// milliseconds), and/or `@amp` — `HH-OW1:180@0.7-L-D`. A trailing `.`
/// marks a phrase-final fall, `?` a rise: `=HH-OW1-M.`
pub fn parse_lyric(s: &str) -> Result<Syllable, String> {
    let (s, boundary) = if let Some(r) = s.strip_suffix('.') {
        (r, Boundary::Fall)
    } else if let Some(r) = s.strip_suffix('?') {
        (r, Boundary::Rise)
    } else {
        (s.strip_suffix(',').unwrap_or(s), Boundary::None)
    };
    let mut out = Vec::new();
    for raw in s.split('-').filter(|t| !t.is_empty()) {
        let mut part = raw;
        let mut amp = 1.0f32;
        let mut ms = None;
        if let Some(i) = part.rfind('@') {
            amp = part[i + 1..]
                .parse::<f32>()
                .map_err(|_| format!("lyric '{}': bad amplitude", raw))?;
            // clamp() would pass NaN through, and the tract is recursive:
            // one NaN sample poisons the voice for good
            if !amp.is_finite() {
                return Err(format!("lyric '{}': bad amplitude", raw));
            }
            part = &part[..i];
        }
        if let Some(i) = part.rfind(':') {
            let v = part[i + 1..]
                .parse::<f32>()
                .map_err(|_| format!("lyric '{}': bad duration (milliseconds)", raw))?;
            // `!(v > 0.0)` rather than `v <= 0.0`: NaN fails every
            // comparison, and a NaN length would silently become a
            // zero-sample segment
            if !(v > 0.0) || v.is_infinite() {
                return Err(format!("lyric '{}': duration must be positive", raw));
            }
            ms = Some(v);
            part = &part[..i];
        }
        let (name, stress) = match part.as_bytes().last() {
            Some(c) if c.is_ascii_digit() && part.len() > 1 => {
                let d = c - b'0';
                if d > 2 {
                    return Err(format!("lyric '{}': stress is 0, 1, or 2", raw));
                }
                (&part[..part.len() - 1], Some(d))
            }
            _ => (part, None),
        };
        let ph = Phoneme::from_name(name).ok_or_else(|| {
            format!(
                "unknown phoneme '{}' (ARPAbet: AA AE AH AO EH ER IH IY UH UW \
                 AY AW EY OW OY W Y L R M N NG F TH S SH HH V DH Z ZH P B T D K G CH JH)",
                name
            )
        })?;
        if stress.is_some() && !ph.is_vowel() {
            return Err(format!("lyric '{}': stress digits go on vowels", raw));
        }
        out.push(LyricPhone {
            ph,
            ms,
            amp: amp.clamp(0.0, 2.0),
            stress,
        });
    }
    if out.is_empty() {
        return Err("empty lyric".into());
    }
    Ok(Syllable {
        phones: out,
        boundary,
    })
}

/// Milliseconds of onset material before the sustaining nucleus. The
/// song scheduler subtracts this from the beat and fires the syllable
/// early (`VoxLead`), so the vowel — not the first consonant — lands on
/// the note. Mirrors `build_syllable`'s timing rules exactly.
pub fn onset_lead_ms(syl: &Syllable) -> f32 {
    let Some(nucleus) = syl.phones.iter().rposition(|p| p.ph.is_vowel()) else {
        return 0.0;
    };
    let mut first_vowel = true;
    let mut ms = 0.0;
    for lp in &syl.phones[..nucleus] {
        let spec = lp.ph.spec();
        ms += if let Some((closure_ms, ..)) = lp.ph.stop() {
            lp.ms.unwrap_or(closure_ms) + spec.ms // closure, then burst
        } else if let Some(v) = lp.ms {
            v
        } else if lp.ph.is_vowel() {
            let stress = lp.stress.unwrap_or(if first_vowel { 1 } else { 0 });
            first_vowel = false;
            let dur_scale = match stress {
                0 => 0.7,
                2 => 1.05,
                _ => 1.3,
            };
            INNER_VOWEL_MS * dur_scale
        } else {
            spec.ms
        };
    }
    ms
}

// ---------------------------------------------------------------------------
// The synthesizer
// ---------------------------------------------------------------------------

/// Klatt digital resonator: a two-pole bandpass with unity gain at its
/// center, the standard vocal-tract building block.
#[derive(Clone, Copy, Default)]
struct Resonator {
    b: f32,
    c: f32,
    a: f32,
    y1: f32,
    y2: f32,
}

impl Resonator {
    #[inline]
    fn set(&mut self, f: f32, bw: f32, sample_rate: f32) {
        let c = -(-TAU * bw / sample_rate).exp();
        let b = 2.0 * (-PI * bw / sample_rate).exp() * (TAU * f / sample_rate).cos();
        self.b = b;
        self.c = c;
        self.a = 1.0 - b - c;
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// One scheduled stretch of sound: targets the tract slews toward, and how
/// long they hold. `SUSTAIN` = until the note lifts.
#[derive(Clone, Copy)]
struct Seg {
    f: [f32; 3],
    bw: [f32; 3],
    voiced: f32,
    fric: f32,
    fric_f: f32,
    fric_bw: f32,
    asp: f32,
    dur: usize,
    glide_to: Option<[f32; 3]>,
    slew_ms: f32,
    /// Pitch-accent bump (semitones) fired when this segment begins —
    /// the stressed-syllable rise-fall.
    accent: f32,
}

const SUSTAIN: usize = usize::MAX;

pub struct VoxSource {
    sample_rate: f32,
    // The score: current segment, upcoming segments, and the coda held
    // back for note-off
    cur: Option<Seg>,
    pos: usize,
    queue: VecDeque<Seg>,
    coda: Vec<Seg>,
    /// Where a syllable's onset is built before it joins the queue.
    onset: Vec<Seg>,
    pending: Option<Syllable>,
    held: Vec<u8>,
    /// Semitones the voice sings away from its keys.
    shift: f32,
    /// A speak-ahead syllable has started but its note-on hasn't landed
    /// yet; the previous note's lift must not close it.
    armed: bool,
    /// Samples until the next syllable starts, as far as anyone knows.
    due: usize,
    /// `words=wait`: a syllable waits for the end of a glide or a coda.
    waits: bool,
    /// Final phoneme of the last syllable, for geminate re-articulation.
    last_ph: Option<Phoneme>,
    // Prosody: where we are in the phrase and what the pitch is doing
    // about it. All of it scales with the `intonation` knob.
    intonation: f32,
    syl_index: u32,
    phrase_done: bool,
    boundary: Boundary,
    decl_st: f32,   // declination, semitones (slewed via f0_target)
    accent_st: f32, // pitch-accent envelope, decaying
    fall_st: f32,   // phrase-final fall/rise envelope
    fall_target: f32,
    // Smoothed tract state
    f: [f32; 3],
    bw: [f32; 3],
    voiced: f32,
    fric: f32,
    fric_f: f32,
    fric_bw: f32,
    asp: f32,
    // Source state
    f0: f32,
    f0_target: f32,
    phase: f32,
    g_prev: f32,
    vib_phase: f32,
    vibrato: f32, // 0..1 panel knob -> cents inside
    jitter_lp: f32,
    shimmer_lp: f32,
    breath: f32,
    /// Spectral-tilt lowpass on the glottal pulse: vocal effort opens it
    /// (louder = brighter), softness closes it.
    tilt_lp: f32,
    noise: NoiseSource,
    res: [Resonator; 4],
    fric_res: Resonator,
    /// The throat (`vox_formant`): every resonance and its bandwidth
    /// scaled together, a bigger or smaller mouth on the same pitch.
    formant_scale: f32,
}

impl VoxSource {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            cur: None,
            pos: 0,
            // (room for any syllable a live player sends: see osc.rs)
            queue: VecDeque::with_capacity(SEGS),
            coda: Vec::with_capacity(SEGS),
            onset: Vec::with_capacity(SEGS),
            pending: None,
            held: Vec::with_capacity(128),
            shift: 0.0,
            armed: false,
            due: usize::MAX,
            waits: false,
            last_ph: None,
            intonation: 0.12,
            syl_index: 0,
            phrase_done: true,
            boundary: Boundary::None,
            decl_st: 0.0,
            accent_st: 0.0,
            fall_st: 0.0,
            fall_target: 0.0,
            f: [500.0, 1500.0, 2500.0],
            bw: [90.0, 110.0, 160.0],
            voiced: 0.0,
            fric: 0.0,
            fric_f: 4000.0,
            fric_bw: 2000.0,
            asp: 0.0,
            f0: 110.0,
            f0_target: 110.0,
            phase: 0.0,
            g_prev: 0.0,
            vib_phase: 0.0,
            vibrato: 0.25,
            jitter_lp: 0.0,
            shimmer_lp: 0.0,
            breath: 0.12,
            tilt_lp: 0.0,
            noise: NoiseSource::new(sample_rate),
            res: [Resonator::default(); 4],
            fric_res: Resonator::default(),
            formant_scale: 1.0,
        }
    }

    /// Move the throat `semitones` (resonances scale with it; the pitch
    /// does not).
    pub fn set_formant(&mut self, semitones: f32) {
        if semitones.is_finite() {
            self.formant_scale = (semitones.clamp(-24.0, 24.0) / 12.0).exp2();
        }
    }

    pub fn set_breath(&mut self, v: f32) {
        self.breath = knob(self.breath, v, 0.0, 1.0);
    }

    pub fn set_vibrato(&mut self, v: f32) {
        self.vibrato = knob(self.vibrato, v, 0.0, 1.0);
    }

    /// How much the voice performs on its own: pitch accents on stressed
    /// syllables, declination across the phrase, final falls and rises.
    /// Low for singing (the notes are the melody), high for speech.
    pub fn set_intonation(&mut self, v: f32) {
        self.intonation = knob(self.intonation, v, 0.0, 1.0);
    }

    /// The next note-on will sing this. Set from the song's lyric events,
    /// which land just before their note-ons.
    pub fn set_syllable(&mut self, syl: Syllable) {
        self.pending = Some(syl);
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if !self.held.contains(&note) {
            self.held.push(note);
        }
        self.retune();
        // A speak-ahead syllable is already in flight: this note-on is
        // the beat it was aimed at — pitch and hold it, don't restart
        self.armed = false;
        if let Some(syl) = self.pending.take() {
            self.start_syllable(&syl.phones, syl.boundary, velocity);
        }
    }

    /// Begin a syllable NOW, ahead of its note — the scheduler calls
    /// this `onset_lead_ms` early so the nucleus, not the first
    /// consonant, lands on the beat (sung diction: the vowel owns the
    /// beat; onset consonants steal time from the note before, whose
    /// sustaining tail this interrupts). The following note-on pitches
    /// and holds the already-sounding syllable.
    pub fn speak(&mut self, phones: &[LyricPhone], boundary: Boundary, note: u8, velocity: f32) {
        self.pending = None;
        if self.held.is_empty() {
            // Nothing sounding: voiced onsets approach on the incoming
            // pitch. In legato the old note's pitch carries the onset,
            // as a singer's would, until the new key retunes it.
            self.aim(note);
        }
        self.start_syllable(phones, boundary, velocity);
        self.armed = true;
    }

    /// The next syllable starts `seconds` from now: the one being sung closes
    /// in time to be over by then.
    pub fn next_syllable_in(&mut self, seconds: f32) {
        if !self.waits {
            self.due = (seconds * self.sample_rate) as usize;
        }
    }

    /// How long the glide of the syllable being sung takes, in samples.
    fn offglide(&self) -> usize {
        let ms = if self.coda.is_empty() { OFFGLIDE_MS } else { OFFGLIDE_CODA_MS };
        (ms * 0.001 * self.sample_rate) as usize
    }

    /// The closing of a held vowel, and what the syllable still has to say
    /// after it: the glide and the coda. In samples.
    fn tail(&self) -> (usize, usize) {
        let glide = self.cur.map_or(false, |s| s.dur == SUSTAIN && s.glide_to.is_some());
        let coda: usize = self.coda.iter().map(|s| s.dur).sum();
        ((0.02 * self.sample_rate) as usize, if glide { self.offglide() } else { 0 } + coda)
    }

    /// Stop mid-syllable, with every key up. (The mouth closes in the few
    /// milliseconds any segment's end takes.)
    pub fn hush(&mut self) {
        self.cur = None;
        self.queue.clear();
        self.coda.clear();
        self.held.clear();
        self.armed = false;
        self.phrase_done = true;
    }

    /// Sing `semitones` away from the keys (a slide between them).
    pub fn set_pitch_shift(&mut self, semitones: f32) {
        self.shift = semitones;
        self.retune();
    }

    fn start_syllable(&mut self, phones: &[LyricPhone], boundary: Boundary, velocity: f32) {
        {
            // Phrase bookkeeping: the count restarts after a boundary
            // syllable, and declination steps down as the phrase goes on
            if self.phrase_done {
                self.syl_index = 0;
                self.phrase_done = false;
                self.fall_st = 0.0;
                self.fall_target = 0.0;
            } else {
                self.syl_index += 1;
            }
            self.decl_st = (0.8 - 0.35 * self.syl_index as f32).max(-2.2) * self.intonation;
            self.boundary = boundary;

            // Velocity is a parsed float straight off the lyric line and
            // f32::clamp returns NaN unchanged. The tract is recursive —
            // one NaN sample makes every later sample NaN, forever, on
            // every later syllable — so a bad velocity must not reach it.
            let vel = if velocity.is_nan() {
                0.0
            } else {
                velocity.clamp(0.0, 1.0)
            };
            let gain = 0.4 + 0.6 * vel;
            self.build_syllable(phones, gain);
            self.due = usize::MAX;
            // A new syllable interrupts whatever still sounds or waits, or
            // it would come late (fast passages drop their codas, like a
            // hurried singer)
            self.queue.clear();
            if let Some(cur) = &mut self.cur {
                if cur.dur == SUSTAIN || !self.waits {
                    cur.dur = self.pos;
                }
            }
            // Geminate junction ("pale light"): the articulator must let
            // go and re-attack, or the two L's fuse into one
            let first = phones.first().unwrap().ph;
            if !first.is_vowel() && self.last_ph == Some(first) {
                let locus = first.spec();
                self.queue.push_back(Seg {
                    f: locus.f,
                    bw: locus.bw,
                    voiced: 0.0,
                    fric: 0.0,
                    fric_f: locus.fric_f.max(1000.0),
                    fric_bw: locus.fric_bw,
                    asp: 0.0,
                    dur: (GEMINATE_GAP_MS * 0.001 * self.sample_rate) as usize,
                    glide_to: None,
                    slew_ms: 15.0,
                    accent: 0.0,
                });
            }
            self.queue.extend(self.onset.drain(..));
            // Remember the final phoneme for geminate junctions
            let last = *phones.last().unwrap();
            self.last_ph = Some(last.ph);
            // Phrase edges: a statement-final coda stretches (phrase-final
            // lengthening), and a final stop is released
            if !self.coda.is_empty() && !matches!(boundary, Boundary::None) {
                if matches!(boundary, Boundary::Fall) {
                    for seg in &mut self.coda {
                        seg.dur = (seg.dur as f32 * 1.4) as usize;
                    }
                }
                let release = self.release_seg(last.ph, last.amp * gain);
                self.coda.extend(release);
            }
        }
    }

    pub fn note_off(&mut self, note: u8) {
        self.held.retain(|&n| n != note);
        if !self.held.is_empty() {
            self.retune();
            return;
        }
        // A speak-ahead syllable is in flight: this lift belongs to the
        // PREVIOUS note, whose tail the new onset already took. Closing
        // now would clip the incoming nucleus and misfire its coda.
        if self.armed {
            return;
        }
        // Last key up
        self.close(1.0);
    }

    /// Close the syllable: finish the vowel, speak the glide and the coda, all
    /// of it shorter when the next syllable is due before they would be over. The
    /// glide is sung at `level` of its vowel.
    fn close(&mut self, level: f32) {
        let (closing, rest) = self.tail();
        let short = (self.due as f32 / (closing + rest) as f32).min(1.0);
        let fit = |dur: usize| (dur as f32 * short) as usize;
        let offglide = self.offglide();
        if let Some(cur) = &mut self.cur {
            if cur.dur == SUSTAIN {
                cur.dur = self.pos + fit(closing);
                // Diphthong tail: the nucleus was held the whole note;
                // the offglide speaks now, as its own short segment
                if let Some(g) = cur.glide_to.take() {
                    let off = Seg {
                        f: g,
                        glide_to: None,
                        voiced: cur.voiced * level,
                        asp: cur.asp * level,
                        slew_ms: 60.0 * short,
                        accent: 0.0,
                        dur: fit(offglide),
                        ..*cur
                    };
                    self.queue.push_front(off);
                }
            }
        }
        let min_vowel = (0.09 * self.sample_rate) as usize;
        for seg in self.queue.iter_mut() {
            if seg.dur == SUSTAIN {
                seg.dur = min_vowel; // staccato: the vowel still speaks, briefly
            }
        }
        // Phrase edges: the pitch falls (or rises) through the coda
        match self.boundary {
            Boundary::Fall => {
                self.fall_target = -3.5 * self.intonation;
                self.phrase_done = true;
            }
            Boundary::Rise => {
                self.fall_target = 4.0 * self.intonation;
                self.phrase_done = true;
            }
            Boundary::None => {}
        }
        self.boundary = Boundary::None;
        self.queue.extend(self.coda.drain(..).map(|seg| Seg { dur: fit(seg.dur), ..seg }));
    }

    /// Phrase-final stops release so line-final consonants don't die in
    /// the fall: voiced stops open into a faint schwa ("gold-uh", the
    /// choral instruction), unvoiced stops into aspiration.
    fn release_seg(&self, ph: Phoneme, amp: f32) -> Option<Seg> {
        use Phoneme::*;
        let s = Phoneme::AH.spec();
        let ms_to = |ms: f32| (ms * 0.001 * self.sample_rate) as usize;
        let base = Seg {
            f: s.f,
            bw: s.bw,
            voiced: 0.0,
            fric: 0.0,
            fric_f: 1500.0,
            fric_bw: 1500.0,
            asp: 0.0,
            dur: 0,
            glide_to: None,
            slew_ms: 30.0,
            accent: 0.0,
        };
        match ph {
            B | D | G | JH => Some(Seg {
                voiced: 0.3 * amp,
                dur: ms_to(60.0),
                ..base
            }),
            P | T | K | CH => Some(Seg {
                asp: 0.4 * amp,
                dur: ms_to(45.0),
                ..base
            }),
            _ => None,
        }
    }

    /// Speech pitch follows the lowest held key — the voice sits on the
    /// root while the carrier chord stacks above it.
    fn retune(&mut self) {
        if let Some(&low) = self.held.iter().min() {
            self.aim(low);
        }
    }

    fn aim(&mut self, note: u8) {
        let hz = 440.0 * ((note as f32 + self.shift - 69.0) / 12.0).exp2();
        self.f0_target = hz.clamp(50.0, 350.0);
    }

    /// Stress → loudness, length, and pitch-accent size.
    fn stress_shape(&self, stress: Option<u8>) -> (f32, f32, f32) {
        match stress.unwrap_or(1) {
            0 => (0.78, 0.7, 0.0),
            2 => (1.0, 1.05, 1.2 * self.intonation),
            _ => (1.15, 1.3, 2.4 * self.intonation),
        }
    }

    fn seg_from(&self, lp: &LyricPhone, dur: usize) -> Seg {
        let s = lp.ph.spec();
        let (amp_scale, _, accent) = if lp.ph.is_vowel() {
            self.stress_shape(lp.stress)
        } else {
            (1.0, 1.0, 0.0)
        };
        Seg {
            f: s.f,
            bw: s.bw,
            voiced: s.voiced * lp.amp * amp_scale,
            fric: s.fric * lp.amp,
            fric_f: s.fric_f,
            fric_bw: s.fric_bw,
            asp: s.asp * lp.amp,
            dur,
            glide_to: lp.ph.glide_to(),
            slew_ms: s.slew_ms,
            accent,
        }
    }

    fn push_phone(&self, out: &mut Vec<Seg>, lp: &LyricPhone, sustains: bool) {
        let ms_to_samples = |ms: f32| (ms * 0.001 * self.sample_rate) as usize;
        if let Some((closure_ms, voiced_bar, bf, bbw, bamp)) = lp.ph.stop() {
            // Closure: silence (or the low voiced bar of B/D/G) at the
            // stop's articulation locus, so formants transition INTO the
            // closure the way they do out of it
            let locus = lp.ph.spec();
            out.push(Seg {
                f: locus.f,
                bw: locus.bw,
                voiced: if voiced_bar { 0.12 * lp.amp } else { 0.0 },
                fric: 0.0,
                fric_f: bf,
                fric_bw: bbw,
                asp: 0.0,
                dur: ms_to_samples(lp.ms.unwrap_or(closure_ms)),
                glide_to: None,
                slew_ms: 15.0,
                accent: 0.0,
            });
            // Burst: a short noise transient shaped by the place of
            // articulation (affricates hold theirs much longer)
            out.push(Seg {
                f: locus.f,
                bw: locus.bw,
                voiced: 0.0,
                fric: bamp * lp.amp,
                fric_f: bf,
                fric_bw: bbw,
                asp: 0.0,
                dur: ms_to_samples(locus.ms),
                glide_to: None,
                slew_ms: locus.slew_ms,
                accent: 0.0,
            });
            return;
        }
        let spec = lp.ph.spec();
        let dur = if let Some(ms) = lp.ms {
            ms_to_samples(ms)
        } else if sustains {
            SUSTAIN
        } else if lp.ph.is_vowel() {
            let (_, dur_scale, _) = self.stress_shape(lp.stress);
            ms_to_samples(INNER_VOWEL_MS * dur_scale)
        } else {
            ms_to_samples(spec.ms)
        };
        out.push(self.seg_from(lp, dur));
    }

    /// Split a lyric into what speaks at note-on (`onset`: the consonants
    /// plus the sustaining nucleus) and what waits for note-off (`coda`).
    fn build_syllable(&mut self, phones: &[LyricPhone], gain: f32) {
        let mut main = std::mem::take(&mut self.onset);
        let mut coda = std::mem::take(&mut self.coda);
        main.clear();
        coda.clear();
        // Unmarked stress defaults: the first vowel carries the syllable,
        // any further vowels reduce (English's trochaic habit)
        let first_vowel = phones.iter().position(|p| p.ph.is_vowel());
        let scaled = |i: usize| {
            let lp = phones[i];
            let stress = if lp.ph.is_vowel() {
                lp.stress.or(Some((Some(i) == first_vowel) as u8))
            } else {
                lp.stress
            };
            LyricPhone {
                amp: lp.amp * gain,
                stress,
                ..lp
            }
        };
        let last_vowel = phones.iter().rposition(|p| p.ph.is_vowel());
        let split = last_vowel.map(|i| i + 1).unwrap_or(phones.len());

        for i in 0..split {
            self.push_phone(&mut main, &scaled(i), Some(i) == last_vowel);
        }
        // No vowel at all ("S-S", a hiss pad): the final continuant sustains
        if last_vowel.is_none() && phones.last().map_or(false, |lp| lp.ms.is_none()) {
            if let Some(seg) = main.last_mut() {
                seg.dur = SUSTAIN;
            }
        }
        for i in split..phones.len() {
            // Coda nasals get sung-length floors — the speech-length
            // murmur reads as a head cold and the "-ing" G disappears
            let mut lp = scaled(i);
            if lp.ms.is_none() {
                lp.ms = match lp.ph {
                    Phoneme::M | Phoneme::N => Some(CODA_NASAL_MS),
                    Phoneme::NG => Some(CODA_NG_MS),
                    _ => None,
                };
            }
            self.push_phone(&mut coda, &lp, false);
        }
        self.onset = main;
        self.coda = coda;
    }

    /// Rosenberg glottal flow: cosine opening over 40% of the period,
    /// quarter-cosine closing over 16%, closed the rest.
    #[inline]
    fn glottal_flow(t: f32) -> f32 {
        if t < 0.4 {
            0.5 * (1.0 - (PI * t / 0.4).cos())
        } else if t < 0.56 {
            (PI * (t - 0.4) / 0.32).cos()
        } else {
            0.0
        }
    }

    /// One mono sample of speech, unit-level (roughly ±1).
    pub fn render(&mut self) -> f32 {
        // The next syllable is due before long: glide and coda take their time
        // from the end of the vowel, at most half of it
        if self.cur.map_or(false, |s| s.dur == SUSTAIN) {
            let (closing, rest) = self.tail();
            let vowel = self.pos.saturating_add(self.due);
            if rest > 0 && self.due <= (closing + rest).min(vowel / 2) {
                self.close(OFFGLIDE_LEVEL);
            }
        }
        // Advance the score
        if self
            .cur
            .map_or(false, |s| s.dur != SUSTAIN && self.pos >= s.dur)
        {
            self.cur = None;
        }
        if self.cur.is_none() {
            if let Some(s) = self.queue.pop_front() {
                // A stressed nucleus fires its pitch accent as it begins;
                // the f0 slew shapes the rise, the decay below the fall
                if s.accent > self.accent_st {
                    self.accent_st = s.accent;
                }
                self.cur = Some(s);
                self.pos = 0;
            }
        }
        self.pos = self.pos.saturating_add(1);
        self.due = self.due.saturating_sub(1);

        // Targets: the current segment's, or silence (formants hold their
        // last positions — the mouth doesn't snap shut)
        let (tf, tbw, mut tv, tfr, tff, tfbw, tasp, slew_ms) = match &self.cur {
            Some(s) => {
                let mut tf = s.f;
                let mut slew = s.slew_ms;
                if let Some(g) = s.glide_to {
                    // Diphthong with a known end: hold the nucleus, turn
                    // in the last ~140 ms. A sustaining diphthong never
                    // glides here — `close` appends its offglide as a
                    // segment of its own, so "I" held four beats stays
                    // "aaa" and turns "i" only at the release.
                    if s.dur != SUSTAIN {
                        let off =
                            ((OFFGLIDE_MS * 0.001 * self.sample_rate) as usize).min(s.dur / 2);
                        if self.pos + off >= s.dur {
                            tf = g;
                            slew = 60.0;
                        }
                    }
                }
                (tf, s.bw, s.voiced, s.fric, s.fric_f, s.fric_bw, s.asp, slew)
            }
            None => (
                self.f,
                self.bw,
                0.0,
                0.0,
                self.fric_f,
                self.fric_bw,
                0.0,
                25.0,
            ),
        };
        // Breath pressure eases over a long-held note — a sustained vowel
        // settles instead of holding organ-flat
        if self.cur.map_or(false, |s| s.dur == SUSTAIN) {
            tv *= 0.88 + 0.12 * (-(self.pos as f32) / (1.2 * self.sample_rate)).exp();
        }

        // Slew the tract toward its targets: formants at the segment's
        // pace, source amplitudes on a fast 12 ms envelope
        let kf = 1.0 - (-1000.0 / (slew_ms * self.sample_rate)).exp();
        let ka = 1.0 - (-1000.0 / (12.0 * self.sample_rate)).exp();
        for i in 0..3 {
            self.f[i] += (tf[i] - self.f[i]) * kf;
            self.bw[i] += (tbw[i] - self.bw[i]) * kf;
        }
        self.voiced += (tv - self.voiced) * ka;
        self.fric += (tfr - self.fric) * ka;
        self.asp += (tasp - self.asp) * ka;
        self.fric_f += (tff - self.fric_f) * kf;
        self.fric_bw += (tfbw - self.fric_bw) * kf;

        // Pitch: slew to the note, then let the prosody speak on top —
        // declination into the target (slewed with it), the decaying
        // pitch-accent bump, the phrase-final fall or rise — then vibrato
        // and the jitter no throat can suppress
        let n = self.noise.next();
        self.jitter_lp += 0.0015 * (n - self.jitter_lp);
        self.shimmer_lp += 0.0004 * (n - self.shimmer_lp);
        let target = self.f0_target * (self.decl_st / 12.0).exp2();
        self.f0 += (target - self.f0) * (1.0 - (-1000.0 / (35.0 * self.sample_rate)).exp());
        self.accent_st *= 1.0 - 1.0 / (0.2 * self.sample_rate); // ~200 ms decay
        self.fall_st += (self.fall_target - self.fall_st)
            * (1.0 - (-1000.0 / (150.0 * self.sample_rate)).exp());
        self.vib_phase = (self.vib_phase + 5.3 / self.sample_rate).fract();
        let vib_cents = self.vibrato * 40.0 * (TAU * self.vib_phase).sin();
        let f0 = self.f0
            * ((self.accent_st + self.fall_st) / 12.0
                + vib_cents / 1200.0
                + self.jitter_lp * 0.012)
                .exp2();

        // Glottal source: differentiated Rosenberg pulse through the
        // effort-dependent tilt filter (soft voice = darker pulse), with
        // shimmer on the pulse amplitude and breath in the throat
        self.phase += f0 / self.sample_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let g = Self::glottal_flow(self.phase);
        let dg = (g - self.g_prev) * self.sample_rate / (f0 * 6.0);
        self.g_prev = g;
        let tilt_fc = 700.0 + 5200.0 * self.voiced.clamp(0.0, 1.0);
        let kt = 1.0 - (-TAU * tilt_fc / self.sample_rate).exp();
        self.tilt_lp += kt * (dg - self.tilt_lp);
        let shimmer = 1.0 + self.shimmer_lp * 0.35;
        let source =
            self.tilt_lp * self.voiced * shimmer + n * (self.asp + self.breath * self.voiced * 0.5);

        // The tract: cascade resonators F1-F3 moving, F4 fixed — all of
        // them scaled by the throat (x1 when it is not moved), held under
        // Nyquist when it is moved up
        let fs = self.formant_scale;
        let top = 0.45 * self.sample_rate;
        let mut x = source;
        for i in 0..3 {
            self.res[i]
                .set((self.f[i] * fs).min(top), self.bw[i] * fs, self.sample_rate);
            x = self.res[i].tick(x);
        }
        self.res[3].set((F4 * fs).min(top), B4 * fs, self.sample_rate);
        x = self.res[3].tick(x);

        // Frication: noise through its own place-of-articulation resonator
        self.fric_res
            .set((self.fric_f * fs).min(top), self.fric_bw * fs, self.sample_rate);
        let hiss = self.fric_res.tick(n) * self.fric;

        // Voiced tract vs frication balance: vowels lead, but the
        // consonants stay hot enough to trip the vocoder's unvoiced
        // detector — diction beats strict realism here
        x * 0.28 + hiss * 0.45
    }

    /// The prosody's current pitch offset in semitones (test telemetry).
    #[cfg(test)]
    pub(crate) fn prosody_st(&self) -> f32 {
        self.decl_st + self.accent_st + self.fall_st
    }
}

// ---------------------------------------------------------------------------
// WAV modulator input
// ---------------------------------------------------------------------------

/// A recording mixed to mono, and its sample rate.
pub fn load_wav_mono(path: &str) -> Result<(Vec<f32>, u32), String> {
    let wav = crate::wav::Wav::read(path)?;
    Ok((wav.mono(), wav.rate))
}

/// Loader for pitch curves (`pitch=`): float ONLY. A PCM16 curve would
/// decode normalized to ±1, silently transposing the whole melody to
/// nonsense around MIDI 0 — better an error at parse time.
pub fn load_wav_mono_float(path: &str) -> Result<(Vec<f32>, u32), String> {
    let wav = crate::wav::Wav::read(path)?;
    if !wav.float {
        return Err(format!(
            "wav '{path}': pitch curves must be float32; \
             PCM would arrive normalized and transpose the melody to nonsense"
        ));
    }
    Ok((wav.mono(), wav.rate))
}

// ---------------------------------------------------------------------------
// The voice box: source + vocoder, wired to the bus
// ---------------------------------------------------------------------------

/// The highest note a pitch line gets, 20 kHz. One in cents would ask for an
/// infinite pitch, and an oscillator never comes back from there.
const LINE_TOP: f32 = 135.0;

pub struct VoxBox {
    pub source: VoxSource,
    vocoder: Vocoder,
    talker: crate::talker::Talker,
    spectral: crate::spectral::Spectral,
    mode: crate::vocoder::VocoderMode,
    sample_rate: f32,
    knob_smooth_k: f32,
    // Optional recorded modulator: any voice, poured through the same circuit
    wav: Option<Vec<f32>>,
    wav_pos: usize,
    wav_active: bool,
    /// a panic: the recording runs on unheard until the next note
    hushed: bool,
    /// Performance pitch line in MIDI notes, one value per engine
    /// sample, indexed by `wav_pos` — the modulator's own clock.
    pitch_curve: Option<Vec<f32>>,
    held: u32,
    /// The throat (`vox_formant`, semitones): the formant voice scales its
    /// resonances; a recorded modulator is read through a throat-only
    /// PSOLA (its epochs found once at load when a song moves the throat).
    formant: f32,
    formant_ready: bool,
    wav_epochs: Option<Vec<(f64, f64, bool)>>,
    throat: crate::sampler::ThroatReader,
    // Smoothed output gains
    level: f32,
    level_t: f32,
    dry: f32,
    dry_t: f32,
}

impl VoxBox {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            source: VoxSource::new(sample_rate),
            vocoder: Vocoder::new(sample_rate),
            talker: crate::talker::Talker::new(sample_rate),
            spectral: crate::spectral::Spectral::new(sample_rate),
            mode: crate::vocoder::VocoderMode::TalkBox,
            sample_rate,
            knob_smooth_k: crate::smoothing::approach(crate::smoothing::KNOB_SMOOTH_S, sample_rate),
            wav: None,
            wav_pos: 0,
            wav_active: false,
            hushed: false,
            pitch_curve: None,
            held: 0,
            formant: 0.0,
            formant_ready: false,
            wav_epochs: None,
            throat: crate::sampler::ThroatReader::new(),
            level: 0.8,
            level_t: 0.8,
            dry: 0.0,
            dry_t: 0.0,
        }
    }

    /// Up to 2: the band vocoder's per-band tanh saturates on any real
    /// carrier, so its loudness is fixed by post-tanh makeup — headroom
    /// above unity is the only way a song can push a vocoder chorus.
    pub fn set_level(&mut self, v: f32) {
        self.level_t = knob(self.level_t, v, 0.0, 2.0);
    }

    pub fn set_dry(&mut self, v: f32) {
        self.dry_t = knob(self.dry_t, v, 0.0, 1.0);
    }

    pub fn set_mode(&mut self, mode: crate::vocoder::VocoderMode) {
        // House rule: automation re-asserts values every block, so any
        // setter that rebuilds state early-returns on an unchanged value
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.vocoder.set_mode(mode);
    }

    /// Move the voice's throat `semitones` without moving its pitch.
    pub fn set_formant(&mut self, semitones: f32) {
        if !semitones.is_finite() {
            return;
        }
        self.formant = semitones.clamp(-24.0, 24.0);
        self.source.set_formant(self.formant);
    }

    /// A song moves the throat: find a recorded modulator's glottal
    /// epochs (now, or as it loads) so the throat can move it.
    pub fn prepare_formant(&mut self) {
        self.formant_ready = true;
        if self.wav_epochs.is_none() {
            self.wav_epochs = self
                .wav
                .as_ref()
                .map(|w| crate::sampler::epochs_of(w, self.sample_rate));
        }
    }

    /// Talker circuit only: caricature (0) <-> legible (1).
    pub fn set_clarity(&mut self, v: f32) {
        self.talker.set_clarity(v);
    }

    /// Linear resample of a loaded file onto the engine clock. Shared by
    /// the modulator and the pitch curve so the two can never disagree
    /// about length — they are indexed by the same `wav_pos`.
    ///
    /// Two edges the naive form gets wrong: a 0 Hz header (malformed, but
    /// nothing upstream promises otherwise) divides by zero and asks for a
    /// `usize::MAX` allocation, and a file shorter than the ratio (three
    /// frames at 192 kHz onto a 48 kHz engine) resamples to an EMPTY
    /// buffer that later gets a playhead pointed at it.
    fn resample(&self, samples: &[f32], source_rate: u32) -> Vec<f32> {
        if samples.is_empty() || source_rate == 0 {
            return Vec::new();
        }
        let ratio = source_rate as f64 / self.sample_rate as f64;
        let out_len = ((samples.len() as f64 / ratio) as usize).max(1);
        let mut out = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let t = i as f64 * ratio;
            let i0 = (t as usize).min(samples.len() - 1);
            let frac = (t - i0 as f64) as f32;
            let a = samples[i0];
            let b = samples[(i0 + 1).min(samples.len() - 1)];
            out.push(a + (b - a) * frac);
        }
        out
    }

    /// Load a recorded modulator, resampled to the engine rate and
    /// peak-normalized. It starts from the top at the next phrase (a vox
    /// note-on with no other vox notes held).
    pub fn set_wav(&mut self, samples: &[f32], source_rate: u32) {
        let mut out = self.resample(samples, source_rate);
        let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        if peak > 1e-6 {
            let g = 0.9 / peak;
            for s in &mut out {
                *s *= g;
            }
        }
        // An empty reel is no reel: leaving Some(vec![]) here would arm a
        // playhead on nothing at the next note-on
        self.wav = (!out.is_empty()).then_some(out);
        self.wav_active = false;
        self.wav_pos = 0;
        self.wav_epochs = None;
        if self.formant_ready {
            self.prepare_formant();
        }
    }

    /// Load the performance pitch line (`pitch=` on a vox track): MIDI
    /// note numbers sampled on the SAME clock as the modulator wav, so
    /// the melody and the mouth can never drift apart. Values pass
    /// through unnormalized — a float32 wav carries 62.0 as 62.0.
    pub fn set_pitch_curve(&mut self, samples: &[f32], source_rate: u32) {
        let mut out = self.resample(samples, source_rate);
        for m in &mut out {
            *m = m.min(LINE_TOP);
        }
        self.pitch_curve = (!out.is_empty()).then_some(out);
    }

    /// The performance line's pitch right now, as CV in octaves from
    /// A440 — None when no curve is loaded, the recording is idle, or
    /// the curve holds the release sentinel (values below MIDI 1, which
    /// no melody uses): sentinel spans hand pitch control back to the
    /// keys, so a song can drop from the pitch-line talkbox into
    /// chordal vocoder and back mid-performance.
    pub fn pitch_cv(&self) -> Option<f32> {
        let curve = self.pitch_curve.as_ref()?;
        if !self.wav_active || curve.is_empty() {
            return None;
        }
        let m = curve[self.wav_pos.min(curve.len() - 1)];
        if m < 1.0 {
            return None;
        }
        Some((m - 69.0) / 12.0)
    }

    /// The mixer knobs where they are set, not gliding there: nothing has
    /// been heard yet.
    pub fn settle(&mut self) {
        self.level = self.level_t;
        self.dry = self.dry_t;
    }

    /// Speak-ahead entry (`VoxLead`): the syllable starts sounding now;
    /// the note-on it was aimed at arrives `onset_lead_ms` later.
    pub fn speak(&mut self, phones: &[LyricPhone], boundary: Boundary, note: u8, velocity: f32) {
        self.source.speak(phones, boundary, note, velocity);
    }

    /// The next syllable starts `seconds` from now.
    pub fn next_syllable_in(&mut self, seconds: f32) {
        self.source.next_syllable_in(seconds);
    }

    /// `words=wait`: a syllable waits for the end of a glide or a coda.
    pub fn set_words_wait(&mut self, wait: bool) {
        self.source.waits = wait;
    }

    /// Stop mid-syllable, with every key up.
    pub fn hush(&mut self) {
        self.held = 0;
        self.hushed = true;
        self.source.hush();
    }

    /// Sing `semitones` away from the keys.
    pub fn set_pitch_shift(&mut self, semitones: f32) {
        self.source.set_pitch_shift(semitones);
    }

    #[cfg(test)]
    pub(crate) fn pitch_target_for_test(&self) -> f32 {
        self.source.f0_target
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        // The recording starts at a phrase start and then FLOWS: the brief
        // all-keys-up gap between legato chords must not rewind it. It
        // rearms only once it has played out.
        if self.wav.is_some() && self.held == 0 && !self.wav_active {
            self.wav_pos = 0;
            self.wav_active = true;
            self.throat.reset();
        }
        self.held += 1;
        self.hushed = false;
        self.source.note_on(note, velocity);
    }

    pub fn note_off(&mut self, note: u8) {
        self.held = self.held.saturating_sub(1);
        self.source.note_off(note);
    }

    /// One sample: take the modulator (recorded voice if loaded, the
    /// formant voice otherwise), vocode the carrier with it, and mix in
    /// however much raw voice `vox_dry` asks for. Carrier and output are
    /// in program volts.
    #[inline]
    pub fn process(&mut self, carrier: f32) -> f32 {
        let m = if self.wav_active {
            // `get`, not `[]`: this runs inside the host's audio callback,
            // where an index panic takes the whole DAW down
            let len = self.wav.as_ref().map_or(0, |w| w.len());
            let s = match (&self.wav, &self.wav_epochs) {
                // a moved throat reads the recording through its grains
                (Some(w), Some(ep)) if self.formant != 0.0 => self.throat.tick(
                    w,
                    ep,
                    self.wav_pos as f64,
                    (self.formant as f64 / 12.0).exp2(),
                ),
                _ => self
                    .wav
                    .as_ref()
                    .and_then(|w| w.get(self.wav_pos).copied())
                    .unwrap_or(0.0),
            };
            self.wav_pos += 1;
            if self.wav_pos >= len {
                self.wav_active = false;
            }
            if self.hushed {
                0.0
            } else {
                s
            }
        } else if self.wav.is_some() {
            0.0
        } else {
            self.source.render()
        };
        // Two different machines behind one knob: the band vocoder, or
        // the LPC formant tracker (vox_mode 2) — one continuous filter,
        // the true talk-box circuit
        let vocoded = match self.mode {
            crate::vocoder::VocoderMode::Talker => self.talker.process(m, carrier),
            crate::vocoder::VocoderMode::Spectral => self.spectral.process(m, carrier),
            _ => self.vocoder.process(m, carrier),
        };
        let k = self.knob_smooth_k;
        self.level += (self.level_t - self.level) * k;
        self.dry += (self.dry_t - self.dry) * k;
        vocoded * self.level + m * self.dry * (0.9 * PROGRAM_V)
    }

    /// Band-envelope sum, for panel metering.
    pub fn activity(&self) -> f32 {
        self.vocoder.activity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_parsing() {
        let l = parse_lyric("HH-EH:180@0.7-L-OW").unwrap();
        assert_eq!(l.boundary, Boundary::None);
        assert_eq!(l.phones.len(), 4);
        assert_eq!(
            l.phones[0],
            LyricPhone {
                ph: Phoneme::HH,
                ms: None,
                amp: 1.0,
                stress: None
            }
        );
        assert_eq!(l.phones[1].ph, Phoneme::EH);
        assert_eq!(l.phones[1].ms, Some(180.0));
        assert!((l.phones[1].amp - 0.7).abs() < 1e-6);
        assert_eq!(l.phones[3].ph, Phoneme::OW);
        // lowercase is fine
        assert_eq!(parse_lyric("s-ih-ng").unwrap().phones[2].ph, Phoneme::NG);
        // stress digits ride the vowels; punctuation marks the phrase edge
        let l = parse_lyric("HH-OW1-M.").unwrap();
        assert_eq!(l.boundary, Boundary::Fall);
        assert_eq!(l.phones[1].stress, Some(1));
        assert_eq!(parse_lyric("Y-UW0?").unwrap().boundary, Boundary::Rise);
        assert_eq!(parse_lyric("AA2:90").unwrap().phones[0].stress, Some(2));
        assert!(parse_lyric("AA3").is_err(), "stress is 0-2");
        assert!(parse_lyric("S1-AA").is_err(), "stress goes on vowels");
        assert!(parse_lyric("QX").is_err());
        assert!(parse_lyric("").is_err());
        assert!(parse_lyric("AA:-5").is_err());
        // "NaN"/"inf" parse as floats and slip past `<= 0.0` (NaN fails
        // every comparison); the tract is recursive, so one NaN sample
        // silences the voice for the rest of the session
        assert!(parse_lyric("AA:NaN").is_err(), "NaN duration");
        assert!(parse_lyric("AA:inf").is_err(), "infinite duration");
        assert!(parse_lyric("AA@NaN").is_err(), "NaN amplitude");
        assert!(parse_lyric("AA@inf").is_err(), "infinite amplitude");
    }

    fn zcr(samples: &[f32]) -> f32 {
        let mut c = 0;
        for w in samples.windows(2) {
            if (w[0] >= 0.0) != (w[1] >= 0.0) {
                c += 1;
            }
        }
        c as f32 / samples.len() as f32
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    // -- Instrumentation (DICTION.md: how to iterate deaf) ---------------

    /// Autocorrelation pitch tracker, cents-grade at speech f0: the
    /// integer-lag grid at 48 kHz is ~4 cents around 110 Hz.
    fn track_f0(samples: &[f32], sr: f32, lo: f32, hi: f32) -> f32 {
        let min_lag = (sr / hi) as usize;
        let max_lag = ((sr / lo) as usize).min(samples.len() / 2);
        let mut best = (f32::MIN, min_lag);
        for lag in min_lag..=max_lag {
            let n = samples.len() - lag;
            let (mut num, mut d1, mut d2) = (0.0f32, 0.0f32, 0.0f32);
            for i in 0..n {
                num += samples[i] * samples[i + lag];
                d1 += samples[i] * samples[i];
                d2 += samples[i + lag] * samples[i + lag];
            }
            let r = num / (d1 * d2).sqrt().max(1e-12);
            if r > best.0 {
                best = (r, lag);
            }
        }
        sr / best.1 as f32
    }

    fn cents(f: f32, reference: f32) -> f32 {
        1200.0 * (f / reference).log2()
    }

    /// RMS in consecutive windows — the closure-dip / murmur-length probe.
    fn rms_windows(samples: &[f32], sr: f32, win_s: f32) -> Vec<f32> {
        let w = (win_s * sr) as usize;
        samples
            .chunks(w)
            .filter(|c| c.len() == w)
            .map(rms)
            .collect()
    }

    /// Goertzel energy at one frequency.
    fn energy_at(samples: &[f32], sr: f32, freq: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, &s) in samples.iter().enumerate() {
            let a = TAU * freq * i as f32 / sr;
            re += s * a.cos();
            im += s * a.sin();
        }
        (re * re + im * im).sqrt()
    }

    fn render_secs(v: &mut VoxSource, secs: f32, sr: f32) -> Vec<f32> {
        (0..(secs * sr) as usize).map(|_| v.render()).collect()
    }

    /// Pitch: a held vowel must sit on the note within tracker error, and
    /// the vibrato knob must widen the measured f0 spread (in cents).
    #[test]
    fn pitch_tracks_the_note() {
        let sr = 48000.0;
        let spread_of = |vib: f32| -> (f32, f32) {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(vib);
            v.set_intonation(0.0);
            v.set_syllable(parse_lyric("AA").unwrap());
            v.note_on(45, 0.9); // A2 = 110 Hz
            let out = render_secs(&mut v, 1.0, sr);
            let hop = (0.025 * sr) as usize;
            let win = (0.05 * sr) as usize;
            let mut f0s = Vec::new();
            let mut i = (0.3 * sr) as usize;
            while i + win < (0.9 * sr) as usize {
                f0s.push(track_f0(&out[i..i + win], sr, 60.0, 400.0));
                i += hop;
            }
            let mean = f0s.iter().sum::<f32>() / f0s.len() as f32;
            let spread = f0s
                .iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), &f| (lo.min(f), hi.max(f)));
            (mean, cents(spread.1, spread.0))
        };
        let (mean, flat_spread) = spread_of(0.0);
        assert!(
            cents(mean, 110.0).abs() < 30.0,
            "held AA at A2 must sit on 110 Hz: got {mean} Hz ({} cents off)",
            cents(mean, 110.0)
        );
        assert!(
            flat_spread < 25.0,
            "vibrato off must be steady, spread {flat_spread} cents"
        );
        let (_, vib_spread) = spread_of(1.0);
        assert!(
            vib_spread > 45.0,
            "full vibrato (40-cent depth) must show in the tracker: spread {vib_spread} cents"
        );
    }

    /// Closures: a stop must carve a measurable energy dip out of the
    /// vowel stream — DICTION's lenition probe. A "closure" at -1 dB is
    /// no closure at all, whatever the transcript claims.
    #[test]
    fn stop_closures_measurably_dip() {
        let sr = 48000.0;
        let dip_of = |lyric: &str| -> f32 {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            v.set_syllable(parse_lyric(lyric).unwrap());
            v.note_on(45, 0.9);
            let out = render_secs(&mut v, 0.6, sr);
            let w = rms_windows(&out, sr, 0.01);
            // vowel reference: deep inside the first AA (windows 6..18)
            let vowel = w[6..18].iter().sum::<f32>() / 12.0;
            // closure hunt: from the first vowel's end into the second
            let dip = w[20..32].iter().cloned().fold(f32::MAX, f32::min);
            20.0 * (dip / vowel).log10()
        };
        let b = dip_of("AA:220-B-AA:220");
        let t = dip_of("AA:220-T-AA:220");
        assert!(b < -8.0, "B needs a real closure dip, got {b:.1} dB");
        assert!(t < -18.0, "T closure is silence, got {t:.1} dB");
        assert!(
            t < b,
            "unvoiced T must dip deeper than B's voiced bar ({t:.1} vs {b:.1})"
        );
    }

    /// A held diphthong keeps its nucleus for the whole note and turns
    /// only at the release — "I" is "aaa…i", never "a-eeee…".
    #[test]
    fn diphthong_offglide_waits_for_the_tail() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_vibrato(0.0);
        v.set_syllable(parse_lyric("AY").unwrap());
        v.note_on(45, 0.9);
        let held = render_secs(&mut v, 0.9, sr);
        v.note_off(45);
        let released = render_secs(&mut v, 0.3, sr);
        // Deep in the hold the nucleus (AA-like, F2 ~1.1 k) must rule
        let hold = &held[(0.55 * sr) as usize..(0.85 * sr) as usize];
        let (hold_lo, hold_hi) = (energy_at(hold, sr, 1100.0), energy_at(hold, sr, 2200.0));
        assert!(
            hold_lo > 1.5 * hold_hi,
            "held AY must stay on its nucleus: E(1.1k)={hold_lo} vs E(2.3k)={hold_hi}"
        );
        // After release the offglide drives F2 toward IY territory —
        // probe the late offglide (nucleus close-out done, F2 arrived)
        let tail = &released[(0.06 * sr) as usize..(0.17 * sr) as usize];
        let (tail_lo, tail_hi) = (energy_at(tail, sr, 1100.0), energy_at(tail, sr, 2200.0));
        let r_hold = hold_hi / hold_lo.max(1e-9);
        let r_tail = tail_hi / tail_lo.max(1e-9);
        assert!(
            r_tail > 2.0 * r_hold,
            "the offglide must speak at the tail: hi/lo {r_tail} after vs {r_hold} during"
        );
    }

    /// Coda nasals hold sung length: "AA-M." must murmur past the floor
    /// (the speech-length murmur is the "singer has a cold" percept).
    #[test]
    fn coda_nasals_hold_sung_length() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_vibrato(0.0);
        v.set_syllable(parse_lyric("AA-M.").unwrap());
        v.note_on(45, 0.9);
        let held = render_secs(&mut v, 0.35, sr);
        let vowel = rms(&held[(0.2 * sr) as usize..]);
        v.note_off(45);
        let tail = render_secs(&mut v, 0.6, sr);
        let w = rms_windows(&tail, sr, 0.01);
        let last = w.iter().rposition(|&r| r > 0.03 * vowel).unwrap_or(0);
        let sounding = last as f32 * 0.01;
        assert!(
            sounding >= 0.16,
            "coda M must murmur >=110 ms (x1.4 phrase-final): sounded {sounding:.3} s"
        );
    }

    /// A `.` boundary releases a final voiced stop into a faint schwa —
    /// "gold-uh" — where the unmarked coda just stops.
    #[test]
    fn final_voiced_stop_releases_at_the_boundary() {
        let sr = 48000.0;
        let tail_of = |lyric: &str| -> Vec<f32> {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            v.set_syllable(parse_lyric(lyric).unwrap());
            v.note_on(45, 0.9);
            render_secs(&mut v, 0.35, sr);
            v.note_off(45);
            render_secs(&mut v, 0.4, sr)
        };
        let marked = tail_of("AA-D.");
        let plain = tail_of("AA-D");
        // 110-160 ms after release: the schwa window (closure+burst done)
        let win = |t: &Vec<f32>| rms(&t[(0.11 * sr) as usize..(0.16 * sr) as usize]);
        let (m, p) = (win(&marked), win(&plain));
        assert!(m > 1e-3, "the released schwa must actually sound, rms={m}");
        assert!(
            m > 4.0 * p,
            "release only at the phrase edge: marked {m} vs plain {p}"
        );
    }

    /// The vowel owns the beat: with speak-ahead, "S-T-R-AA"'s nucleus
    /// opens at the note-on; without it, the vowel is late by the whole
    /// onset cluster (the laid-back-singer defect).
    #[test]
    fn speak_ahead_lands_the_vowel_on_the_beat() {
        let sr = 48000.0;
        let vowel_arrival = |ahead: bool| -> f32 {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            let syl = parse_lyric("S-T-R-AA").unwrap();
            if ahead {
                let lead = onset_lead_ms(&syl);
                v.speak(&syl.phones, syl.boundary, 45, 0.9);
                render_secs(&mut v, lead * 0.001, sr);
                v.note_on(45, 0.9); // the beat
            } else {
                v.set_syllable(syl);
                v.note_on(45, 0.9);
            }
            let out = render_secs(&mut v, 0.6, sr);
            let vowel = rms(&out[(0.35 * sr) as usize..(0.55 * sr) as usize]);
            let w = rms_windows(&out, sr, 0.01);
            w.iter().position(|&r| r > 0.75 * vowel).unwrap_or(w.len()) as f32 * 0.01
        };
        let led = vowel_arrival(true);
        let unled = vowel_arrival(false);
        assert!(
            led < 0.05,
            "speak-ahead must land the vowel on the beat, arrived {led:.3} s late"
        );
        assert!(
            unled > led + 0.1,
            "the un-led vowel should be late by the onset cluster: {unled:.3} vs {led:.3}"
        );
    }

    /// Legato: the previous note's lift arrives after the next syllable
    /// already started speaking ahead — it must not close the new
    /// nucleus or misfire the new coda.
    #[test]
    fn speak_ahead_survives_the_previous_note_off() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_vibrato(0.0);
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 0.9);
        render_secs(&mut v, 0.3, sr);
        let numb = parse_lyric("N-UW-M.").unwrap();
        v.speak(&numb.phones, numb.boundary, 47, 0.9);
        render_secs(&mut v, 0.03, sr);
        v.note_off(45); // the old key lifts mid-onset
        render_secs(&mut v, 0.05, sr);
        v.note_on(47, 0.9); // the new beat
        let out = render_secs(&mut v, 0.4, sr);
        let vowel = rms(&out[(0.25 * sr) as usize..(0.35 * sr) as usize]);
        assert!(
            vowel > 0.03,
            "the new nucleus must still be sounding after the old note's lift, rms={vowel}"
        );
    }

    /// Whatever the last syllable still has to say when the next one is due
    /// (its glide, its "ng"), the next vowel begins with its note: as long
    /// after it as when the word is sung alone.
    #[test]
    fn the_next_vowel_is_on_time_after_any_syllable() {
        let sr = 48000.0;
        // ms from the note to its vowel. The words begin without voice, so
        // that is where the low voice comes back for good
        let arrives = |before: Option<(&str, f32)>, told: bool, word: &str| -> f32 {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            let syl = parse_lyric(word).unwrap();
            let at = |secs: f32| (secs * sr) as usize;
            let beat = at(0.9);
            let speaks = beat - at(onset_lead_ms(&syl) * 0.001);
            let (mut a, mut b) = (0.0, 0.0);
            let low: Vec<f32> = (0..at(1.3))
                .map(|n| {
                    if let Some((lyric, gap)) = before {
                        if n == at(0.2) {
                            v.set_syllable(parse_lyric(lyric).unwrap());
                            v.note_on(45, 0.9);
                            if told {
                                v.next_syllable_in((speaks - n) as f32 / sr);
                            }
                        }
                        if n == beat - at(gap) {
                            v.note_off(45);
                        }
                    }
                    if n == speaks {
                        v.speak(&syl.phones, syl.boundary, 45, 0.9);
                    }
                    if n == beat {
                        v.note_on(45, 0.9);
                    }
                    a += 0.04 * (v.render() - a);
                    b += 0.04 * (a - b);
                    b
                })
                .collect();
            let loud = |n: usize| rms(&low[n - at(0.005)..n + at(0.005)]);
            let held = rms(&low[beat + at(0.25)..beat + at(0.35)]);
            let hole = (beat - at(0.1)..beat + at(0.25)).rev().step_by(48).find(|&n| loud(n) < 0.3 * held);
            (hole.unwrap() as f32 - beat as f32) * 1000.0 / sr
        };
        let mut late = Vec::new();
        for word in ["S-IY", "T-AA", "HH-EH", "K-UW"] {
            let alone = arrives(None, false, word);
            for before in ["OW", "AY", "EY", "AW", "OY", "OW-N", "AA-NG.", "IY-M", "EH-F"] {
                for gap in [0.02, 0.05, 0.08, 0.12, 0.16, 0.2, 0.3, 0.5] {
                    // live, where nobody knows the next word, and in a song
                    for told in [false, true] {
                        let by = arrives(Some((before, gap)), told, word) - alone;
                        if by.abs() > 10.0 {
                            late.push(format!("{before} {word} after {:.0} ms: {by:+.0}", gap * 1000.0));
                        }
                    }
                }
            }
        }
        assert!(late.is_empty(), "{} of 576 vowels off their note, in ms: {}", late.len(), late.join(", "));
    }

    /// "Go", and the next word soon: the glide is still sung, whether the
    /// next one waits for the key to lift or not, and never before it has to.
    #[test]
    fn a_glide_is_over_when_the_next_syllable_is_due() {
        let sr = 48000.0;
        let at = |secs: f32| (secs * sr) as usize;
        // (and the seconds of its glide and coda)
        for (ph, takes) in
            [("OW", 0.14), ("AY", 0.14), ("EY", 0.14), ("AW", 0.14), ("OY", 0.14), ("OW-N", 0.21)]
        {
            let syl = parse_lyric(ph).unwrap();
            let seg = syl.phones[0].ph;
            // F1 and F2 on their way from the nucleus to the glide's end
            let (from, to) = (seg.spec().f, seg.glide_to().unwrap());
            for due in [-0.1, -0.02, 0.0, 0.03, 0.08, 0.12, 0.15, 0.25, 0.6] {
                let mut v = VoxSource::new(sr);
                v.speak(&syl.phones, syl.boundary, 45, 0.9);
                v.next_syllable_in(0.6 + due);
                v.note_on(45, 0.9);
                let mut way = Vec::new();
                for n in 0..at(0.6 + due) {
                    if n == at(0.6) {
                        v.note_off(45);
                    }
                    v.render();
                    let i = if (to[1] - from[1]).abs() > 300.0 { 1 } else { 0 };
                    way.push((v.f[i] - from[i]) / (to[i] - from[i]));
                }
                let most = way.iter().fold(0.0f32, |a, b| a.max(*b));
                assert!(most > 0.75, "{ph}, next one {due} s after the key: only {most:.2} of the glide");
                // the key's lift starts it when there is time
                let begins = at((0.6 + due - takes - 0.005).min(0.6));
                let early = way[at(0.2)..begins].iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!(early < 0.05, "{ph}, next one {due} s after the key: turned too soon, {early:.2}");
            }
        }
    }

    /// "I am": on its way to the "ee" the "I" must not swell up under a synth
    /// that still plays its note in full.
    #[test]
    fn a_glide_before_the_next_word_does_not_swell() {
        let sr = 48000.0;
        let at = |secs: f32| (secs * sr) as usize;
        let mut swells = Vec::new();
        let words = ["AY", "OY", "AW", "EY", "OW"];
        let modes = [crate::vocoder::VocoderMode::TalkBox, crate::vocoder::VocoderMode::Vocoder];
        for (mode, ph, note) in modes.into_iter().flat_map(|m| {
            words.into_iter().flat_map(move |w| (45u8..=69).step_by(3).map(move |n| (m, w, n)))
        }) {
            let hz = 440.0 * ((note as f32 - 69.0) / 12.0).exp2();
            let mut v = VoxBox::new(sr);
            v.set_mode(mode);
            v.source.set_vibrato(0.0);
            v.source.set_intonation(0.0);
            let syl = parse_lyric(ph).unwrap();
            v.speak(&syl.phones, syl.boundary, note, 0.9);
            v.next_syllable_in(0.7);
            v.note_on(note, 0.9);
            let y: Vec<f32> = (0..at(0.7))
                .map(|n| {
                    let saw = |f: f32| 2.0 * (n as f32 / sr * f).fract() - 1.0;
                    v.process(2.0 * (saw(hz) + 0.45 * saw(2.0 * hz)))
                })
                .collect();
            let loud = |from: f32, to: f32| 20.0 * rms(&y[at(from)..at(to)]).log10();
            let most = (0..22).map(|i| 0.56 + 0.005 * i as f32).map(|t| loud(t, t + 0.03)).fold(f32::MIN, f32::max);
            swells.push((most - loud(0.36, 0.52), ph, note, mode));
        }
        swells.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (middle, high) = (swells[swells.len() / 2].0, swells[swells.len() * 9 / 10]);
        println!("the glides' swells: middle {middle:.1} dB, nine of ten below {high:.1?}, most {:.1?}", swells.last().unwrap());
        assert!(high.0 < 2.5, "one in ten glides swells by {high:.1?} or more");
    }

    /// "Man go", "sing it", "miss you": the last consonant is sung before the
    /// next word, on time from the vowel; a short note shortens it.
    #[test]
    fn a_coda_is_sung_before_the_next_syllable() {
        let sr = 48000.0;
        let at = |secs: f32| (secs * sr) as usize;
        // what 20 ms sound like: the levels of 12 bands up to 8 kHz, dB
        let bands = |y: &[f32], from: usize| -> Vec<f32> {
            (0..12)
                .map(|b| {
                    let line = |k: i32| 150.0 * 1.4f32.powf(b as f32 + k as f32 / 8.0);
                    let e: f32 = (0..8).map(|k| energy_at(&y[from..from + at(0.02)], sr, line(k)).powi(2)).sum();
                    10.0 * (e + 1e-6).log10()
                })
                .collect()
        };
        // a word held for `held` seconds, then the next one `gap` after the
        // key: the sound, its beat and where the next word starts to speak
        let sing = |word: &str, held: f32, next: Option<(&str, f32)>| {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            let syl = parse_lyric(word).unwrap();
            let lead = |s: &Syllable| at(onset_lead_ms(s) * 0.001);
            let beat = lead(&syl);
            let lifts = beat + at(held);
            let next = next.map(|(w, gap)| {
                let s = parse_lyric(w).unwrap();
                (lifts + at(gap) - lead(&s), lifts + at(gap), s)
            });
            let due = next.as_ref().map_or(lifts, |n| n.0);
            let y: Vec<f32> = (0..lifts + at(0.5))
                .map(|n| {
                    if n == 0 {
                        v.speak(&syl.phones, syl.boundary, 45, 0.9);
                        if next.is_some() {
                            v.next_syllable_in(due as f32 / sr);
                        }
                    }
                    if n == lifts {
                        v.note_off(45);
                    }
                    if let Some((speaks, on, s)) = &next {
                        if n == *speaks {
                            v.speak(&s.phones, s.boundary, 45, 0.9);
                        }
                        if n == *on {
                            v.note_on(45, 0.9);
                        }
                    }
                    if n == beat {
                        v.note_on(45, 0.9);
                    }
                    v.render()
                })
                .collect();
            (y, beat, due)
        };
        let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>();
        for (word, next) in [("M-AE-N", "G-OW"), ("S-IH-NG", "IH-T"), ("M-IH-S", "Y-UW")] {
            let (y, beat, lifts) = sing(word, 0.5, None);
            let (vowel, coda) = (bands(&y, beat + at(0.35)), bands(&y, lifts + at(0.075)));
            // how many ms before the next word sound like the coda
            let heard = |held: f32, gap: f32| {
                let (y, beat, due) = sing(word, held, Some((next, gap)));
                // (clear of the first consonant: an "m" is much like an "n")
                let from = (beat + at(0.04)).max(due.saturating_sub(at(0.25)));
                let like = |n: &usize| {
                    let b = bands(&y, *n);
                    apart(&b, &coda) < apart(&b, &vowel)
                };
                5 * (from..due - at(0.02)).step_by(at(0.005)).filter(like).count()
            };
            let long: Vec<usize> = [0.0, 0.05, 0.15].iter().map(|&gap| heard(0.6, gap)).collect();
            assert!(long.iter().all(|&ms| ms >= 60), "{word} {next}: the coda is there for {long:?} ms");
            let brief = heard(0.25, 0.0);
            assert!(brief >= 20 && brief < long[0], "{word} {next}, short: {brief} ms, {long:?} when long");
        }
    }

    /// "pale light": a syllable opening on the consonant the last one
    /// closed on must re-articulate across a silent gap, not fuse.
    #[test]
    fn geminate_junction_rearticulates() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_vibrato(0.0);
        v.set_syllable(parse_lyric("AA-L").unwrap());
        v.note_on(45, 0.9);
        render_secs(&mut v, 0.3, sr);
        v.note_off(45);
        v.set_syllable(parse_lyric("L-AA").unwrap());
        v.note_on(47, 0.9);
        let out = render_secs(&mut v, 0.6, sr);
        let vowel = rms(&out[(0.2 * sr) as usize..(0.4 * sr) as usize]);
        let head = &out[..(0.1 * sr) as usize];
        let min_win = head
            .windows((0.015 * sr) as usize)
            .step_by((0.005 * sr) as usize)
            .map(rms)
            .fold(f32::MAX, f32::min);
        assert!(
            min_win < 0.1 * vowel,
            "L|L junction needs a re-articulation gap: min {min_win} vs vowel {vowel}"
        );
    }

    /// "S-AA": the fricative onset must be hissy (high zero-crossing
    /// rate), the vowel voiced (low ZCR, more energy), and the vowel must
    /// sustain as long as the note is held.
    #[test]
    fn syllables_speak_in_order() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_syllable(parse_lyric("S-AA").unwrap());
        v.note_on(45, 0.9);
        let mut out = Vec::new();
        for _ in 0..(sr as usize) {
            out.push(v.render());
        }
        let n = sr as usize;
        let hiss = &out[n / 100..n / 12]; // ~10-83 ms: inside the S
        let vowel = &out[n / 2..n * 3 / 4]; // deep in the sustained AA
        assert!(
            zcr(hiss) > 2.0 * zcr(vowel),
            "S should hiss: {} vs {}",
            zcr(hiss),
            zcr(vowel)
        );
        assert!(
            rms(vowel) > 1.5 * rms(hiss),
            "AA should be louder than S: vowel rms={}, hiss rms={}",
            rms(vowel),
            rms(hiss)
        );
        assert!(
            rms(vowel) > 0.03,
            "vowel must actually sound, rms={}",
            rms(vowel)
        );
        assert!(out.iter().all(|s| s.is_finite() && s.abs() < 4.0));

        // Release: the voice must fall silent shortly after note-off
        v.note_off(45);
        let mut tail = Vec::new();
        for _ in 0..(sr as usize / 2) {
            tail.push(v.render());
        }
        let quiet = &tail[tail.len() - 4800..];
        assert!(
            rms(quiet) < 0.01,
            "voice should stop after release, rms={}",
            rms(quiet)
        );
    }

    /// Vowel identity: AA and IY must differ where F2 lives.
    #[test]
    fn vowels_have_distinct_formants() {
        let sr = 48000.0;
        let energy_at = |lyric: &str, freq: f32| -> f32 {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            v.set_syllable(parse_lyric(lyric).unwrap());
            v.note_on(45, 0.9); // A2 = 110 Hz
            let n = sr as usize / 2;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(v.render());
            }
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, &s) in out[n / 2..].iter().enumerate() {
                let a = TAU * freq * i as f32 / sr;
                re += s * a.cos();
                im += s * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        // Probe near IY's F2 (2290 Hz) vs AA's F2 (1090 Hz)
        let iy_hi = energy_at("IY", 2310.0);
        let aa_hi = energy_at("AA", 2310.0);
        let aa_lo = energy_at("AA", 1100.0);
        let iy_lo = energy_at("IY", 1100.0);
        assert!(
            iy_hi > 3.0 * aa_hi,
            "IY needs F2 energy at 2.3k: {iy_hi} vs {aa_hi}"
        );
        assert!(
            aa_lo > 3.0 * iy_lo,
            "AA needs F2 energy at 1.1k: {aa_lo} vs {iy_lo}"
        );
    }

    /// An explicit `:ms` on the vowel overrides sustain: the phoneme ends
    /// on its own clock even though the note stays down.
    #[test]
    fn explicit_duration_overrides_sustain() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_syllable(parse_lyric("AA:120").unwrap());
        v.note_on(45, 0.9);
        let mut out = Vec::new();
        for _ in 0..(sr as usize) {
            out.push(v.render()); // note held the whole second
        }
        let during = &out[(0.03 * sr) as usize..(0.10 * sr) as usize];
        let after = &out[(0.6 * sr) as usize..];
        assert!(rms(during) > 0.03, "vowel speaks, rms={}", rms(during));
        assert!(
            rms(after) < 0.1 * rms(during),
            "vowel must end at its :ms even while held: {} vs {}",
            rms(after),
            rms(during)
        );
    }

    /// The coda waits for the note-off: "AA-T" keeps the T's burst in its
    /// pocket until the key lifts.
    #[test]
    fn coda_speaks_at_note_off() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_syllable(parse_lyric("AA-T").unwrap());
        v.note_on(45, 0.9);
        let mut held = Vec::new();
        for _ in 0..(sr as usize / 2) {
            held.push(v.render());
        }
        v.note_off(45);
        let mut released = Vec::new();
        for _ in 0..(sr as usize / 4) {
            released.push(v.render());
        }
        // While held: pure vowel, low ZCR everywhere. After release the T
        // burst appears: a stretch with fricative-grade ZCR.
        let vowel_zcr = zcr(&held[held.len() / 2..]);
        let burst_zcr = released
            .windows(480)
            .step_by(240)
            .map(|w| zcr(w))
            .fold(0.0f32, f32::max);
        assert!(
            burst_zcr > 2.5 * vowel_zcr,
            "T burst should follow release: {burst_zcr} vs vowel {vowel_zcr}"
        );
    }

    /// Stress shapes loudness: a reduced vowel (AA0) must sing quieter
    /// than a stressed one (AA1).
    #[test]
    fn stress_scales_loudness() {
        let sr = 48000.0;
        let level_of = |lyric: &str| -> f32 {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            v.set_syllable(parse_lyric(lyric).unwrap());
            v.note_on(45, 0.8);
            let n = (0.4 * sr) as usize;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(v.render());
            }
            rms(&out[n / 2..])
        };
        let stressed = level_of("AA1");
        let reduced = level_of("AA0");
        assert!(
            stressed > 1.25 * reduced,
            "AA1 should outsing AA0: {stressed} vs {reduced}"
        );
    }

    /// The phrase has a shape: pitch accents bump each syllable onset,
    /// declination lowers later syllables, and a `.` boundary drives the
    /// pitch down through the coda after the last key lifts.
    #[test]
    fn prosody_declines_and_falls() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_intonation(1.0);
        let sing = |v: &mut VoxSource, secs: f32| {
            for _ in 0..(secs * sr) as usize {
                v.render();
            }
        };
        // Three-syllable phrase; the last is marked with a final fall
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 0.8);
        sing(&mut v, 0.05);
        let first = v.prosody_st();
        sing(&mut v, 0.25);
        v.note_off(45);
        sing(&mut v, 0.1);
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 0.8);
        sing(&mut v, 0.3);
        v.note_off(45);
        sing(&mut v, 0.1);
        v.set_syllable(parse_lyric("HH-OW-M.").unwrap());
        v.note_on(45, 0.8);
        sing(&mut v, 0.05);
        let last_onset = v.prosody_st();
        sing(&mut v, 0.25);
        v.note_off(45);
        sing(&mut v, 0.35); // the coda speaks while the fall takes hold
        let after_fall = v.prosody_st();
        assert!(
            first > last_onset + 0.4,
            "declination: first syllable should sit higher ({first} vs {last_onset})"
        );
        assert!(
            after_fall < -2.0,
            "a `.` boundary must drive the pitch down through the coda, got {after_fall}"
        );
        // A fresh phrase after the boundary starts high again
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 0.8);
        sing(&mut v, 0.05);
        assert!(v.prosody_st() > 0.0, "new phrase should reset declination");
    }

    /// VoxBox: speech articulates the carrier; silence doesn't.
    #[test]
    fn voxbox_vocodes_the_carrier() {
        let sr = 48000.0;
        let mut vb = VoxBox::new(sr);
        vb.set_level(1.0);
        let saw = |n: usize| (((n as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0;
        // No note: modulator silent, carrier must stay shut
        let mut quiet = 0.0f32;
        for n in 0..(sr as usize / 4) {
            quiet = quiet.max(vb.process(saw(n)).abs());
        }
        vb.source.set_syllable(parse_lyric("AA").unwrap());
        vb.note_on(45, 1.0);
        let mut loud = 0.0f32;
        for n in 0..(sr as usize / 2) {
            loud = loud.max(vb.process(saw(n)).abs());
        }
        assert!(
            loud > 10.0 * quiet.max(0.02),
            "speech must open the vocoder: {loud} vs {quiet}"
        );
    }

    /// Every voice-box knob is an automation lane, and automation values
    /// are parsed floats — `automate vox_breath NaN` is a song the parser
    /// accepts. clamp() passes NaN through, and both the tract and the
    /// smoothed output gains are recursive: one NaN write silences the
    /// voice box for the rest of the session.
    #[test]
    fn a_non_finite_knob_cannot_poison_the_voice_box() {
        let sr = 48000.0;
        type Knob = fn(&mut VoxBox, f32);
        let knobs: [(&str, Knob); 6] = [
            ("vox_level", VoxBox::set_level),
            ("vox_dry", VoxBox::set_dry),
            ("vox_clarity", VoxBox::set_clarity),
            ("vox_breath", |vb, v| vb.source.set_breath(v)),
            ("vox_vibrato", |vb, v| vb.source.set_vibrato(v)),
            ("vox_intonation", |vb, v| vb.source.set_intonation(v)),
        ];
        let saw = |n: usize| (((n as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0;
        for (name, set) in knobs {
            for mode in [
                crate::vocoder::VocoderMode::TalkBox,
                crate::vocoder::VocoderMode::Talker,
                crate::vocoder::VocoderMode::Spectral,
            ] {
                let mut vb = VoxBox::new(sr);
                vb.set_mode(mode);
                set(&mut vb, f32::NAN);
                vb.source.set_syllable(parse_lyric("AA").unwrap());
                vb.note_on(45, 1.0);
                let mut peak = 0.0f32;
                for n in 0..(sr as usize / 4) {
                    let y = vb.process(saw(n));
                    assert!(y.is_finite(), "{name} = NaN poisoned {mode:?}");
                    peak = peak.max(y.abs());
                }
                assert!(peak > 1e-4, "{name} = NaN silenced {mode:?}");
            }
        }
    }

    /// A recording shorter than the resampling ratio (a handful of frames
    /// at a rate above the engine's) resamples to NOTHING. The box must
    /// not then arm a playhead on an empty buffer — that is an index
    /// panic inside the host's audio callback.
    #[test]
    fn a_wav_too_short_to_resample_does_not_panic() {
        let sr = 48000.0;
        let mut vb = VoxBox::new(sr);
        vb.set_wav(&[0.1, -0.1, 0.2], 192_000); // 3 frames / ratio 4 = 0 out
        vb.note_on(45, 1.0);
        for k in 0..2000 {
            let y = vb.process((((k as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0);
            assert!(y.is_finite());
        }
        // A 0 Hz header would divide the resampler by zero (and ask for a
        // usize::MAX allocation); it must be refused, not survived.
        let mut vb = VoxBox::new(sr);
        vb.set_wav(&[0.1, -0.1, 0.2], 0);
        vb.set_pitch_curve(&[62.0, 62.0], 0);
        vb.note_on(45, 1.0);
        for k in 0..2000 {
            let y = vb.process((((k as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0);
            assert!(y.is_finite());
        }
    }

    /// A card that played a pitch line in cents was silent from then on, for
    /// other tracks too: its oscillators had been at an infinite pitch.
    #[test]
    fn a_pitch_line_in_cents_breaks_no_card() {
        let sr = 48000.0;
        let calm = crate::substrate::SubstrateState { pitch_mult: 1.0, cutoff_oct: 0.0 };
        let next_note = |line: f32| {
            let mut vb = VoxBox::new(sr);
            vb.set_wav(&[0.1; 4800], 48_000);
            vb.set_pitch_curve(&[line; 4800], 48_000);
            vb.note_on(45, 1.0);
            let mut card = crate::voice::Voice::new(sr, 0);
            card.trigger(45, 1.0, 0, None);
            for _ in 0..480 {
                let cv = vb.pitch_cv();
                assert!(cv.is_some(), "the line doesn't play");
                card.set_cv_override(cv);
                vb.process(card.render_next(0.0, 1.0, 0.0, 0.0, calm, 0.0).0);
            }
            card.set_cv_override(None);
            card.trigger(57, 1.0, 1, None);
            let out: Vec<f32> = (0..9600).map(|_| card.render_next(0.0, 1.0, 0.0, 0.0, calm, 0.0).0).collect();
            // (from top to bottom: a broken oscillator holds one voltage)
            let end = &out[7200..];
            end.iter().fold(f32::MIN, |m, &y| m.max(y)) - end.iter().fold(f32::MAX, |m, &y| m.min(y))
        };
        let (notes, cents) = (next_note(62.0), next_note(6200.0));
        assert!(notes > 0.1 && cents > 0.5 * notes, "the next note swings {cents} V, after a line in notes {notes} V");
    }

    /// Velocity comes off the song parser unvalidated (`C4@NaN` parses).
    /// f32::clamp passes NaN through, and the voice's tract state is
    /// recursive: one NaN sample makes every later sample NaN, for the
    /// life of the plugin, on every later syllable.
    #[test]
    fn a_non_finite_velocity_cannot_poison_the_voice() {
        let sr = 48000.0;
        let mut v = VoxSource::new(sr);
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, f32::NAN);
        let out = render_secs(&mut v, 0.3, sr);
        assert!(
            out.iter().all(|s| s.is_finite()),
            "NaN velocity poisoned the tract"
        );
        v.note_off(45);
        render_secs(&mut v, 0.2, sr);
        // The next syllable must still speak
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 0.9);
        let out = render_secs(&mut v, 0.4, sr);
        assert!(out.iter().all(|s| s.is_finite()));
        assert!(
            rms(&out[out.len() / 2..]) > 0.03,
            "the voice never recovered"
        );
    }

    /// Audio-thread cost of each vox circuit, per sample, in the host's
    /// callback. Run by hand:
    ///   cargo test --release perf_vox -- --ignored --nocapture
    #[test]
    #[ignore]
    fn perf_vox() {
        let sr = 48000.0;
        let n = 48000 * 5;
        let saw = |k: usize| (((k as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0;
        for mode in [
            crate::vocoder::VocoderMode::TalkBox,
            crate::vocoder::VocoderMode::Vocoder,
            crate::vocoder::VocoderMode::Talker,
            crate::vocoder::VocoderMode::Spectral,
        ] {
            let mut vb = VoxBox::new(sr);
            vb.set_mode(mode);
            vb.source.set_syllable(parse_lyric("AA").unwrap());
            vb.note_on(45, 1.0);
            let t = std::time::Instant::now();
            let mut acc = 0.0f32;
            for k in 0..n {
                acc += vb.process(saw(k));
            }
            let secs = t.elapsed().as_secs_f64();
            println!(
                "vox {mode:?}: {:.1}x realtime, {:.2}% of one core (sink {acc:.1})",
                (n as f64 / sr as f64) / secs,
                100.0 * secs / (n as f64 / sr as f64)
            );
        }
        // The formant voice on its own (the modulator half of the above)
        let mut v = VoxSource::new(sr);
        v.set_syllable(parse_lyric("AA").unwrap());
        v.note_on(45, 1.0);
        let t = std::time::Instant::now();
        let mut acc = 0.0f32;
        for _ in 0..n {
            acc += v.render();
        }
        let secs = t.elapsed().as_secs_f64();
        println!(
            "vox source alone: {:.1}x realtime, {:.2}% of one core (sink {acc:.1})",
            (n as f64 / sr as f64) / secs,
            100.0 * secs / (n as f64 / sr as f64)
        );
    }

    /// The vox circuits are full of corners fixed in Hz: the talk box's
    /// 4.8 kHz tube edge, the vocoder's 120 Hz..7.2 kHz bank, the wah's
    /// sweep top. Every one is an RBJ biquad, which does not merely
    /// detune above Nyquist — alpha goes negative, a2 leaves the unit
    /// circle and it oscillates. Measured before the fix: TalkBox mode
    /// went non-finite within 700 samples at an 8 kHz host rate.
    #[test]
    fn every_mode_is_stable_across_the_supported_rate_band() {
        for sr in [
            crate::MIN_SAMPLE_RATE as f32,
            11025.0,
            16000.0,
            22050.0,
            44100.0,
            96000.0,
        ] {
            for mode in [
                crate::vocoder::VocoderMode::TalkBox,
                crate::vocoder::VocoderMode::Vocoder,
                crate::vocoder::VocoderMode::Talker,
                crate::vocoder::VocoderMode::Spectral,
            ] {
                let mut vb = VoxBox::new(sr);
                vb.set_mode(mode);
                vb.source.set_syllable(parse_lyric("AA").unwrap());
                vb.note_on(45, 1.0);
                let mut peak = 0.0f32;
                for k in 0..(sr as usize) {
                    let y = vb.process((((k as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0);
                    assert!(y.is_finite(), "sr {sr} {mode:?} went non-finite at {k}");
                    peak = peak.max(y.abs());
                }
                assert!(peak < 1e3, "sr {sr} {mode:?} blew up, peak {peak}");
            }
        }
    }

    /// WAV round trip: write a file with the engine's own writer format
    /// (float32 stereo), read it back mono, use it as the modulator.
    /// Power-weighted frequency of the strongest harmonic of `f0` in
    /// `lo..hi` Hz and its two neighbours on each side: where the throat
    /// rings, read at the harmonics a voice actually has.
    fn throat_peak(seg: &[f32], sr: f32, f0: f32, lo: f32, hi: f32) -> f32 {
        let power = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, s) in seg.iter().enumerate() {
                let ph = std::f64::consts::TAU * f as f64 * i as f64 / sr as f64;
                re += *s as f64 * ph.cos();
                im += *s as f64 * ph.sin();
            }
            re * re + im * im
        };
        let ks: Vec<usize> = ((lo / f0).ceil() as usize..=(hi / f0) as usize).collect();
        let p: Vec<f64> = ks.iter().map(|&k| power(k as f32 * f0)).collect();
        let top = (0..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
        let near = top.saturating_sub(2)..(top + 3).min(p.len());
        let w: f64 = p[near.clone()].iter().sum();
        near.map(|j| p[j] * ks[j] as f64).sum::<f64>() as f32 / w as f32 * f0
    }

    /// vox_formant on the formant voice scales every resonance and leaves
    /// the pitch alone: AA's second formant moves up by 2^(5/12) with +5,
    /// and the 110 Hz note stays 110 Hz.
    #[test]
    fn vox_formant_scales_the_formant_voice() {
        let sr = 48000.0;
        let take = |semis: f32| -> Vec<f32> {
            let mut v = VoxSource::new(sr);
            v.set_vibrato(0.0);
            v.set_intonation(0.0);
            v.set_formant(semis);
            v.set_syllable(parse_lyric("AA").unwrap());
            v.note_on(45, 0.9); // A2 = 110 Hz
            let out: Vec<f32> = (0..sr as usize / 2).map(|_| v.render()).collect();
            out[12000..12000 + 8192].to_vec()
        };
        let (plain, moved) = (take(0.0), take(5.0));
        let f2 = throat_peak(&plain, sr, 110.0, 950.0, 1400.0);
        let f2_moved = throat_peak(&moved, sr, 110.0, 1250.0, 1900.0);
        let want = f2 * (5.0f32 / 12.0).exp2();
        assert!(
            (f2_moved / want).log2().abs() < 0.08,
            "F2 {f2:.0} Hz moved to {f2_moved:.0}, want ~{want:.0}"
        );
        // the pitch: the strongest low harmonic spacing is still 110 Hz
        let h = |seg: &[f32], f: f32| throat_peak(seg, sr, f, f * 0.9, f * 1.1);
        assert!((h(&moved, 110.0) / 110.0 - 1.0).abs() < 0.02);
    }

    /// vox_formant on a recorded modulator: the throat-only PSOLA moves
    /// a 1400 Hz ring to 2800 Hz with +12 and keeps the recording's 150 Hz
    /// pitch and its clock.
    #[test]
    fn vox_formant_moves_a_recorded_throat() {
        let sr = 48000.0;
        let n = sr as usize;
        let period = 320; // 150 Hz
        let w = TAU * 1400.0 / sr;
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        let rec: Vec<f32> = (0..n)
            .map(|i| {
                let imp = if i % period == 0 { 1.0 } else { 0.0 };
                let y = imp + 2.0 * 0.995 * w.cos() * y1 - 0.995 * 0.995 * y2;
                y2 = y1;
                y1 = y;
                y * 0.05
            })
            .collect();
        let take = |semis: f32| -> Vec<f32> {
            let mut vb = VoxBox::new(sr);
            vb.prepare_formant();
            vb.set_wav(&rec, sr as u32);
            vb.set_formant(semis);
            vb.set_level(0.0);
            vb.set_dry(1.0);
            vb.note_on(45, 1.0);
            let out: Vec<f32> = (0..n / 2).map(|_| vb.process(0.0)).collect();
            out[12000..12000 + 8192].to_vec()
        };
        let (plain, moved) = (take(0.0), take(12.0));
        let f_plain = throat_peak(&plain, sr, 150.0, 900.0, 2000.0);
        let f_moved = throat_peak(&moved, sr, 150.0, 2000.0, 3600.0);
        assert!((f_plain / 1400.0).log2().abs() < 0.1, "plain throat at {f_plain:.0}");
        assert!((f_moved / 2800.0).log2().abs() < 0.1, "+12 throat at {f_moved:.0}");
        // pitch: the 150 Hz harmonic still dominates its neighbours at
        // 140/160 Hz (a moved pitch would leave the 150 Hz bin empty)
        let at = |f: f32| throat_peak(&moved, sr, f, f * 0.99, f * 1.01);
        assert!((at(150.0) - 150.0).abs() < 2.0);
        let e = |f: f32| {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, s) in moved.iter().enumerate() {
                let a = TAU * f * i as f32 / sr;
                re += s * a.cos();
                im += s * a.sin();
            }
            re * re + im * im
        };
        assert!(e(150.0) > 10.0 * e(165.0), "the 150 Hz pitch must survive");
    }

    #[test]
    fn wav_modulator_loads_and_speaks() {
        let dir = std::env::temp_dir().join("patina_vox_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mod.wav").to_string_lossy().into_owned();
        // 0.5 s of 200 Hz square at 24 kHz, PCM16 mono
        let rate = 24000u32;
        let n = rate as usize / 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(n as u32 * 2).to_le_bytes());
        for i in 0..n {
            let v = if (i as f32 * 200.0 / rate as f32) % 1.0 < 0.5 {
                12000i16
            } else {
                -12000
            };
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();

        let (samples, r) = load_wav_mono(&path).unwrap();
        assert_eq!(r, rate);
        assert!(samples.len() > 11000);

        let sr = 48000.0;
        let mut vb = VoxBox::new(sr);
        vb.set_wav(&samples, r);
        vb.note_on(45, 1.0);
        let saw = |k: usize| (((k as f32 * 110.0 / sr) % 1.0) * 2.0 - 1.0) * 5.0;
        let mut peak = 0.0f32;
        for k in 0..(sr as usize / 4) {
            peak = peak.max(vb.process(saw(k)).abs());
        }
        assert!(
            peak > 0.3,
            "recorded modulator should articulate the carrier, peak={peak}"
        );
        // After the wav runs out, the box goes quiet (no fallback buzz)
        for _ in 0..(sr as usize / 2) {
            vb.process(saw(0));
        }
        let mut tail = 0.0f32;
        for k in 0..4800 {
            tail = tail.max(vb.process(saw(k)).abs());
        }
        assert!(
            tail < 0.05,
            "spent wav must leave the carrier shut, tail={tail}"
        );
    }
}
