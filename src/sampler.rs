// src/sampler.rs
//
// The tape deck: a polyphonic sampler in the Mellotron/SP lineage, fed by
// `track <name> sample=file.wav` in songs. Any recording becomes an
// instrument on the keys.
//
// Design, in this machine's terms: each sampler track is a SLOT — one reel
// of tape plus the settings of its transport. Notes start playback heads
// on that reel. A head is a varispeed capstan (keytracked resampling with
// 4-point Hermite interpolation), an amplitude envelope (linear attack,
// RC release), and a pan pot. The heads mix onto the same volt bus as the
// keyboard voices and the 909 — the sampler's output sags the power rail,
// runs through the fuzz/spring/reverb/chorus/tape chain, and bends with
// the pitch wheel and vibrato bus like everything else. The sampler is IN
// the instrument, not beside it.
//
// What a slot can do:
//   - keytrack repitch around a root note (classic sampler), or `fixed`
//     (every key plays natural speed — chop kits, vocal stabs)
//   - sustain-loop a region with an equal-power crossfade (`loop=a:b
//     xfade=0.05`) — the Mellotron that never runs out of tape
//   - `chop=N`: slice the region into N equal pads mapped chromatically
//     up from the root (the MPC workflow; slices play at natural speed)
//   - play `mode=gate` (note-off enters release) or `mode=oneshot`
//     (trigger and forget; chop defaults to this)
//   - `reverse` the transport
//   - `mono` (a.k.a. `choke`): each new note chokes the last, like the
//     909's hat pair or a turntablist's crossfader
//   - and be AUTOMATED per track while playing: smp_pitch is a varispeed
//     knob in semitones (tape-stop swoops, minor-third drops), smp_start
//     scrubs where in the region new notes drop the needle, smp_gain /
//     smp_pan / smp_attack / smp_release reshape the envelope live.
//
// Epistemic status: this is a digital sampler modeled on no single
// circuit; the varispeed math is exact, the envelope is the standard
// linear/RC pair, and all range choices are labeled by their defaults.

use std::sync::Arc;

use crate::oscillator::PROGRAM_V;
use crate::song::Param;

/// Sampler slots live on a reserved channel block just below the voice
/// box (u16::MAX - 1) and the drum board (u16::MAX): slot i is channel
/// SAMPLER_CHANNEL_BASE + i.
pub const MAX_SLOTS: usize = 32;
pub const SAMPLER_CHANNEL_BASE: u16 = u16::MAX - 2 - MAX_SLOTS as u16;

/// Map a song/MIDI channel to a sampler slot index, if it is one.
pub fn slot_for_channel(channel: u16) -> Option<usize> {
    let base = SAMPLER_CHANNEL_BASE;
    if (base..base + MAX_SLOTS as u16).contains(&channel) {
        Some((channel - base) as usize)
    } else {
        None
    }
}

/// The params the deck owns. One list: `set_param` uses it both to decide
/// whether to claim a value and to route it, so "claimed" and "applied"
/// can never disagree.
pub fn is_sampler_param(param: Param) -> bool {
    matches!(
        param,
        Param::SmpPitch
            | Param::SmpStart
            | Param::SmpGain
            | Param::SmpPan
            | Param::SmpAttack
            | Param::SmpRelease
            | Param::SmpCutoff
            | Param::SmpRes
            | Param::SmpFormant
            | Param::SmpFormantKeep
    )
}

/// Heads across the whole deck (not per slot): enough for thick pads on
/// one slot or a busy multi-slot arrangement, small enough to stay cheap.
pub const NUM_HEADS: usize = 24;

/// One-shot regions get a short fade approaching the region edge so a
/// `start=`/`end=` cut mid-waveform can't click.
const EDGE_DECLICK_SECS: f32 = 0.003;

/// Two hits on one key are further apart than this, seconds.
const NEAR_S: f64 = 0.002;
/// A choked head dies in ~4 ms — fast enough to read as a cut, slow
/// enough not to snap.
const CHOKE_RELEASE_SECS: f32 = 0.004;

/// An edited take comes in over this long, and the one before it goes.
const SEAM_SECS: f32 = 0.01;

/// Grains one head can overlap. Plain `psola` keeps its original four;
/// a moved throat stretches grains (formants down) while the pitch packs
/// them closer (notes up), so a formant head may need 2 x pitch / throat
/// at once.
const PSOLA_GRAINS: usize = 4;
const FORMANT_GRAINS: usize = 16;

/// The reel: decoded audio at its source rate. Shared by Arc so cloning a
/// slot (song loading, tests) never copies minutes of audio.
pub struct SampleData {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: u32,
}

impl SampleData {
    pub fn frames(&self) -> usize {
        self.left.len()
    }
}

/// Where the reel of a tuned take lies: the song's second it starts at, and
/// the reel's frame that is the take's own first sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub start: f64,
    pub zero: f64,
}

/// A take that was edited while the song plays, for the slot that has it.
pub struct Reel {
    pub slot: usize,
    pub data: Arc<SampleData>,
    pub placed: Placed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PlayMode {
    /// Note-off enters the release stage (default).
    Gate,
    /// Trigger and forget: the head runs to the region edge regardless.
    OneShot,
}

/// A slot's transport settings. Everything here is live — automation
/// mutates it mid-song and playing heads read it every sample.
#[derive(Clone, Copy, Debug)]
pub struct SlotConfig {
    /// The key that plays the reel at natural speed (MIDI note).
    pub root: u8,
    /// Playback region in seconds; `end <= 0` means "to the end of tape".
    pub start: f32,
    pub end: f32,
    /// Sustain loop points in seconds (within the sample), if looping.
    pub loop_pts: Option<(f32, f32)>,
    /// Loop crossfade length in seconds (equal-power).
    pub xfade: f32,
    /// 0 = off; N = slice the region into N chromatic pads from the root.
    pub chop: usize,
    pub mode: PlayMode,
    pub reverse: bool,
    /// Choke group of one: a new note fast-releases the previous head.
    pub mono: bool,
    /// false = every key plays natural speed (`fixed`; implied by chop).
    pub keytrack: bool,
    pub gain: f32,
    /// -1 (left) .. +1 (right), constant-power, center unity.
    pub pan: f32,
    pub attack: f32,
    pub release: f32,
    /// How much velocity shapes level: 0 = none, 1 = fully velocity.
    pub vel_amt: f32,
    /// Varispeed offset in semitones (smp_pitch — automatable).
    pub pitch_semis: f32,
    /// Where new notes drop the needle: 0..1 across the region
    /// (smp_start — automatable).
    pub scrub: f32,
    /// Per-slot resonant lowpass (smp_cutoff / smp_res — automatable):
    /// the sampler filter of the SP/Akai school. 20 kHz + no resonance
    /// is bypassed.
    pub cutoff: f32,
    pub res: f32,
    /// Extra speed multiplier on top of keytracking — `beats=N` computes
    /// this so a loop spans exactly N beats at the song's tempo.
    pub speed: f32,
    /// Zero-order-hold playback (set by `bits=`/`rate=` crunching): the
    /// vintage DAC's imaging instead of band-limited reconstruction.
    pub zoh: bool,
    /// Formant-preserving pitch (TD-PSOLA): keytracking and smp_pitch
    /// re-space pitch-synchronous grains instead of varispeeding the
    /// tape, so a voice changes NOTE without changing THROAT — and
    /// duration is independent of pitch (`speed` becomes time-stretch).
    /// Loop/reverse are ignored in this mode.
    pub psola: bool,
    /// The throat controls (`formant=`/`formant_keep=`, smp_formant,
    /// smp_formant_keep). A formant slot is analyzed for glottal epochs
    /// at load like a psola slot, and its heads play through the same
    /// pitch-synchronous grains, now read at a speed of their own: the
    /// grain read speed sets the throat, the grain spacing the pitch, the
    /// cursor the time. On a varispeed slot pitch and time stay the
    /// tape's; `formant_keep` (0..1) is how much of each note's varispeed
    /// the throat refuses (1 = the recording's own throat at every key),
    /// and `formant_semis` moves the throat on top. A psola slot already
    /// keeps its throat; `formant_semis` moves it.
    pub formant: bool,
    pub formant_semis: f32,
    pub formant_keep: f32,
    /// `slice=N`: the region cut into N slices that a slice track's picks
    /// play (`3 3 7 0r`); 0 = a keyboard track.
    pub slices: usize,
    /// `stretch`: a slice pick's transposition re-pitches grains read at
    /// the slice's own time (its length kept) instead of varispeeding it.
    pub stretch: bool,
    /// A `vocal=` track's take, and nothing else, has a place in the song.
    pub placed: Option<Placed>,
}

/// One pick on a slice track (`7r+3g-6p0.5`): which slice, reversed or
/// not, transposed by `semis`, at `gain` (linear) and `pan` (added to the
/// slot's). `note` is the id its note-off releases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliceHit {
    pub slice: u16,
    pub note: u8,
    pub velocity: f32,
    pub reverse: bool,
    pub semis: f32,
    pub gain: f32,
    pub pan: f32,
}

/// The stretch path's grains: 40 ms Hann windows at half overlap, each
/// aligned (WSOLA) to the waveform the last one is playing, searched over
/// +/-8 ms of the reel.
const STRETCH_GRAIN_SECS: f64 = 0.04;
const STRETCH_SEARCH_SECS: f64 = 0.008;
const STRETCH_GRAINS: usize = 3;

impl Default for SlotConfig {
    fn default() -> Self {
        Self {
            root: 60,
            start: 0.0,
            end: 0.0,
            loop_pts: None,
            xfade: 0.01,
            chop: 0,
            mode: PlayMode::Gate,
            reverse: false,
            mono: false,
            keytrack: true,
            gain: 0.8,
            pan: 0.0,
            attack: 0.002,
            release: 0.05,
            vel_amt: 1.0,
            pitch_semis: 0.0,
            scrub: 0.0,
            cutoff: 20000.0,
            res: 0.0,
            speed: 1.0,
            zoh: false,
            psola: false,
            formant: false,
            formant_semis: 0.0,
            formant_keep: 0.0,
            slices: 0,
            stretch: false,
            placed: None,
        }
    }
}

/// One loaded reel plus its transport: what a `sample=` track contributes
/// to a Song, and what the engine registers per slot.
#[derive(Clone)]
pub struct SamplerSlot {
    pub data: Arc<SampleData>,
    pub cfg: SlotConfig,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Off,
    Attack,
    Sustain,
    Release,
}

/// A playback head: one sounding note on one slot. The region, loop, and
/// direction are latched at note-on (a chop pad keeps its slice even if
/// the slot is re-automated); speed, gain, pan, and envelope times are
/// read live so automation breathes through held notes.
struct Head {
    stage: Stage,
    slot: usize,
    note: u8,
    held: bool,
    /// Position on the reel in SOURCE frames (fractional).
    pos: f64,
    /// Latched region and loop, in source frames.
    region: (f64, f64),
    looping: Option<(f64, f64)>,
    xfade_frames: f64,
    reverse: bool,
    keytrack: bool,
    env: f32,
    vel_gain: f32,
    /// Overrides the slot release when choked.
    choke: bool,
    age: u64,
    /// So many samples it has sounded for.
    played: u64,
    /// State-variable filter integrator states: [ic1_l, ic2_l, ic1_r, ic2_r].
    svf: [f32; 4],
    /// PSOLA: source-time cursor (frames), next grain onset (output
    /// samples since note-on), output sample counter, active grains as
    /// (epoch index, position within grain).
    ps_cursor: f64,
    ps_next: f64,
    ps_n: f64,
    ps_grains: [(usize, f64); FORMANT_GRAINS],
    ps_live: [bool; FORMANT_GRAINS],
    /// A note bend (`C4:2>G3`): `bend_semis` reached over the note's held
    /// length along 1 - (1 - x)^power, then held. 0 = no bend.
    bend_semis: f32,
    bend_x: f32,
    bend_inc: f32,
    bend_power: f32,
    /// A slice pick's own transposition, gain and pan offset (0, 1, 0 for
    /// a keyboard note), and whether it pitches by grains (`stretch`).
    hit_semis: f32,
    hit_gain: f32,
    hit_pan: f32,
    stretch: bool,
    /// The stretch path: the time cursor on the reel (source frames),
    /// output samples since the pick, and live grains as (start on the
    /// reel, output samples into the grain).
    st_cursor: f64,
    st_n: u64,
    st_grains: [(f64, f64); STRETCH_GRAINS],
    st_live: [bool; STRETCH_GRAINS],
    /// A tuned note's offset from its key, in semitones (0 in 12-TET)
    tune_semis: f32,
    /// How much of the reel before the last edit is still heard (1 to 0),
    /// how far ahead of it this one is, and where it ends (source frames).
    seam: f32,
    seam_by: f64,
    seam_end: f64,
}

impl Head {
    fn stop(&mut self) {
        if self.stage != Stage::Off {
            (self.held, self.choke, self.stage) = (false, true, Stage::Release);
        }
    }

    fn idle() -> Self {
        Self {
            stage: Stage::Off,
            slot: 0,
            note: 0,
            held: false,
            pos: 0.0,
            region: (0.0, 0.0),
            looping: None,
            xfade_frames: 0.0,
            reverse: false,
            keytrack: true,
            env: 0.0,
            vel_gain: 1.0,
            choke: false,
            age: 0,
            played: 0,
            svf: [0.0; 4],
            ps_cursor: 0.0,
            ps_next: 0.0,
            ps_n: 0.0,
            ps_grains: [(0, 0.0); FORMANT_GRAINS],
            ps_live: [false; FORMANT_GRAINS],
            bend_semis: 0.0,
            bend_x: 1.0,
            bend_inc: 1.0,
            bend_power: 1.0,
            hit_semis: 0.0,
            hit_gain: 1.0,
            hit_pan: 0.0,
            stretch: false,
            st_cursor: 0.0,
            st_n: 0,
            st_grains: [(0.0, 0.0); STRETCH_GRAINS],
            st_live: [false; STRETCH_GRAINS],
            tune_semis: 0.0,
            seam: 0.0,
            seam_by: 0.0,
            seam_end: 0.0,
        }
    }

    fn sounds_on(&self, slot: usize) -> bool {
        self.slot == slot && self.stage != Stage::Off
    }

    /// From the old reel's sample to the new one's, `(l, r)`: a straight line,
    /// because most of the two is the same recording, and where they agree it
    /// changes no bit. Each ends where it ends.
    #[cold]
    fn splice(&mut self, old: &SampleData, (l, r): (f32, f32), stretch: f32, out_rate: f64) -> (f32, f32) {
        let declick = (EDGE_DECLICK_SECS as f64 * old.rate as f64).max(1.0);
        let edge = |left: f64| (left / declick).clamp(0.0, 1.0) as f32;
        let at = self.pos - self.seam_by;
        let (a, b) = sinc_read(&old.left, &old.right, at, stretch);
        let (before, after) = (edge(self.seam_end - at), edge(self.region.1 - self.pos));
        let new = 1.0 - self.seam;
        let go = |a: f32, l: f32| a * before + (l * after - a * before) * new;
        self.seam = (self.seam - 1.0 / (SEAM_SECS * out_rate as f32)).max(0.0);
        (go(a, l), go(b, r))
    }
}

/// Mono linear read for the stretch path's alignment search.
#[inline]
fn mono_at(data: &SampleData, pos: f64) -> f32 {
    let n = data.left.len();
    if n == 0 || pos < 0.0 {
        return 0.0;
    }
    let i = pos.floor() as usize;
    if i + 1 >= n {
        return 0.0;
    }
    let t = (pos - i as f64) as f32;
    let a = data.left[i] + data.right[i];
    let b = data.left[i + 1] + data.right[i + 1];
    a + (b - a) * t
}

/// WSOLA: where near `nominal` a new grain should start so its opening
/// matches what the playing grain reads next from `cont` (both read at
/// `speed` frames a sample in direction `dir`), within `search` frames
/// and inside the region.
fn align_grain(
    data: &SampleData,
    cont: f64,
    nominal: f64,
    speed: f64,
    dir: f64,
    search: f64,
    region: (f64, f64),
    len: usize,
) -> f64 {
    let lo = (nominal - search).max(region.0);
    let hi = (nominal + search).min(region.1 - 1.0);
    if hi <= lo {
        return nominal.clamp(region.0, (region.1 - 1.0).max(region.0));
    }
    let (mut best, mut best_at) = (f32::NEG_INFINITY, nominal.clamp(lo, hi));
    let step_d = (search / 48.0).max(1.0);
    let mut d = lo;
    while d <= hi {
        let mut acc = 0.0f32;
        let mut i = 0usize;
        while i < len {
            let k = i as f64 * speed * dir;
            acc += mono_at(data, cont + k) * mono_at(data, d + k);
            i += 8;
        }
        if acc > best {
            best = acc;
            best_at = d;
        }
        d += step_d;
    }
    best_at
}

/// Pitch-synchronous analysis for psola playback: track f0 by
/// autocorrelation, then walk the reel one period at a time snapping
/// each mark to the local energy peak. Unvoiced stretches get uniform
/// 5 ms marks flagged unvoiced (played at unit spacing — Hann OLA at
/// 50% overlap reconstructs them nearly exactly).
pub fn analyze_epochs(data: &SampleData) -> Vec<(f64, f64, bool)> {
    let n = data.left.len();
    let mono: Vec<f32> = (0..n)
        .map(|i| 0.5 * (data.left[i] + data.right[i]))
        .collect();
    epochs_of(&mono, data.rate as f32)
}

/// `analyze_epochs` on one channel at `rate` (the voice box's recorded
/// modulator, already on the engine clock).
pub(crate) fn epochs_of(mono: &[f32], rate: f32) -> Vec<(f64, f64, bool)> {
    let n = mono.len();
    let frame = (rate * 0.025) as usize;
    let hop = (rate * 0.010) as usize;
    let lo = (rate / 500.0) as usize;
    let hi = ((rate / 70.0) as usize).min(frame.saturating_sub(1));
    let nf = if n > frame {
        (n - frame) / hop.max(1)
    } else {
        0
    };
    let mut f0 = vec![0.0f32; nf.max(1)];
    for j in 0..nf {
        let seg = &mono[j * hop..j * hop + frame];
        let mean = seg.iter().sum::<f32>() / frame as f32;
        let e0: f32 = seg.iter().map(|s| (s - mean) * (s - mean)).sum();
        if e0 < 1e-4 || hi <= lo {
            continue;
        }
        let (mut best, mut best_c) = (0usize, 0.0f32);
        for lag in lo..hi {
            let mut c = 0.0f32;
            let mut i = 0;
            while i + lag < frame {
                c += (seg[i] - mean) * (seg[i + lag] - mean);
                i += 2; // stride 2: analysis-grade, half the work
            }
            if c > best_c {
                best_c = c;
                best = lag;
            }
        }
        let mut e_half = 0.0f32;
        let mut i = 0;
        while i + best < frame {
            let a = seg[i] - mean;
            e_half += a * a;
            i += 2;
        }
        if best > 0 && best_c > 0.3 * e_half.max(1e-9) {
            f0[j] = rate / best as f32;
        }
    }
    // smoothed envelope for peak snapping
    let k = (rate / 1000.0) as usize + 1;
    let mut env = vec![0.0f32; n];
    let mut acc = 0.0f32;
    for i in 0..n {
        acc += mono[i].abs();
        if i >= k {
            acc -= mono[i - k].abs();
        }
        env[i] = acc;
    }
    // At least one frame per unvoiced mark: a reel claiming an absurdly
    // low rate would otherwise step by zero and walk this loop forever.
    let uv_step = ((rate * 0.005) as f64).max(1.0);
    let mut epochs = Vec::new();
    let mut i = 0.0f64;
    while (i as usize) < n.saturating_sub(2) {
        let j = ((i as usize) / hop.max(1)).min(f0.len().saturating_sub(1));
        let f = f0[j];
        if f > 0.0 {
            let t_frames = (rate / f) as f64;
            let a = ((i + 0.75 * t_frames) as usize).min(n.saturating_sub(2));
            let b = (((i + 1.25 * t_frames) as usize).min(n - 1)).max(a + 1);
            let mut peak = a;
            for m in a..b {
                if env[m] > env[peak] {
                    peak = m;
                }
            }
            epochs.push((peak as f64, t_frames, true));
            i = peak as f64;
        } else {
            epochs.push((i, uv_step, false));
            i += uv_step;
        }
    }
    epochs
}

/// Cached ZDF state-variable-filter coefficients for one slot; recomputed
/// only when its (cutoff, res) pair actually changes, never per sample.
#[derive(Clone, Copy)]
struct FiltCoeffs {
    cutoff: f32,
    res: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    bypass: bool,
}

impl FiltCoeffs {
    fn stale() -> Self {
        Self {
            cutoff: -1.0,
            res: -1.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            k: 0.0,
            bypass: true,
        }
    }

    fn update(&mut self, cutoff: f32, res: f32, sample_rate: f32) {
        if self.cutoff == cutoff && self.res == res {
            return;
        }
        self.cutoff = cutoff;
        self.res = res;
        self.bypass = cutoff >= 19000.0 && res <= 0.02;
        // Simper's trapezoidal SVF: stable under audio-rate coefficient
        // swings, which automated filter sweeps are
        let g = (std::f32::consts::PI * cutoff.clamp(20.0, 0.45 * sample_rate) / sample_rate).tan();
        self.k = 2.0 - 1.85 * res.clamp(0.0, 1.0);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// One lowpass tick on a (ic1, ic2) state pair.
    #[inline]
    fn tick(&self, x: f32, ic1: &mut f32, ic2: &mut f32) -> f32 {
        let v3 = x - *ic2;
        let v1 = self.a1 * *ic1 + self.a2 * v3;
        let v2 = *ic2 + self.a2 * *ic1 + self.a3 * v3;
        *ic1 = 2.0 * v1 - *ic1;
        *ic2 = 2.0 * v2 - *ic2;
        v2
    }
}

// ---------------------------------------------------------------------------
// Band-limited playback: windowed-sinc interpolation
// ---------------------------------------------------------------------------
//
// The read head is a Kaiser-windowed sinc kernel (16 taps at unit speed,
// beta = 8.6, ~-90 dB sidelobes) evaluated from one precomputed table.
// Pitching DOWN the kernel is used as-is; pitching UP it is time-stretched
// by the speed ratio, which lowers its cutoff to the post-shift Nyquist —
// proper decimation anti-aliasing, so playing high above the root stays
// clean instead of folding. Weights are normalized per read (exact unity
// DC, no ripple) and shared between the two channels.

/// Kernel half-width in source frames at unit stretch.
const SINC_HALF: usize = 8;
/// Table resolution: samples per unit of kernel time.
const SINC_RES: usize = 64;
/// Anti-alias stretch cap: beyond 4x down-pitch the residual images sit
/// below the -90 dB window floor of what a 64-tap read can promise.
const SINC_MAX_STRETCH: f32 = 4.0;

/// Zeroth-order modified Bessel function (power series — converges fast
/// for the argument range a Kaiser window uses).
pub(crate) fn bessel_i0(x: f32) -> f32 {
    let mut sum = 1.0f32;
    let mut term = 1.0f32;
    for k in 1..=24 {
        let t = x / (2.0 * k as f32);
        term *= t * t;
        sum += term;
        if term < 1e-9 * sum {
            break;
        }
    }
    sum
}

/// One-sided kernel table: sinc(0.97 x) * kaiser(x / HALF), x in [0, HALF].
fn sinc_table() -> &'static [f32] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let beta = 8.6f32;
        let denom = bessel_i0(beta);
        let n = SINC_HALF * SINC_RES + 2; // one guard entry past the edge
        (0..n)
            .map(|i| {
                let x = i as f32 / SINC_RES as f32;
                if x >= SINC_HALF as f32 {
                    return 0.0;
                }
                // Cutoff at 0.97 Nyquist: a hair of headroom for the
                // finite transition band of a 16-tap kernel
                let c = 0.97f32;
                let s = if x < 1e-6 {
                    c
                } else {
                    (std::f32::consts::PI * c * x).sin() / (std::f32::consts::PI * x)
                };
                let t = x / SINC_HALF as f32;
                s * bessel_i0(beta * (1.0 - t * t).sqrt()) / denom
            })
            .collect()
    })
}

/// A throat-only PSOLA read of one mono recording on its own clock (the
/// voice box's recorded modulator): grains cut at the recording's epochs
/// are laid back at their own spacing, so pitch and time stay put, and
/// each grain is read at `throat` times its own speed, so only the
/// formants move (2 = up an octave, 0.5 = down one).
pub(crate) struct ThroatReader {
    /// Clock position at which the next grain launches.
    next: f64,
    grains: [(usize, f64); FORMANT_GRAINS],
    live: [bool; FORMANT_GRAINS],
}

impl ThroatReader {
    pub(crate) fn new() -> Self {
        Self {
            next: 0.0,
            grains: [(0, 0.0); FORMANT_GRAINS],
            live: [false; FORMANT_GRAINS],
        }
    }

    /// Start over at clock 0 (the recording restarts from the top).
    pub(crate) fn reset(&mut self) {
        self.next = 0.0;
        self.live = [false; FORMANT_GRAINS];
    }

    /// One sample of `x` around clock position `pos` (frames).
    pub(crate) fn tick(&mut self, x: &[f32], ep: &[(f64, f64, bool)], pos: f64, throat: f64) -> f32 {
        if ep.is_empty() || x.is_empty() {
            return 0.0;
        }
        if pos >= self.next {
            let mut eix = match ep.binary_search_by(|e| e.0.total_cmp(&pos)) {
                Ok(i) => i,
                Err(i) => i.min(ep.len() - 1),
            };
            if eix > 0 && (ep[eix].0 - pos).abs() > (ep[eix - 1].0 - pos).abs() {
                eix -= 1;
            }
            if let Some(g) = self.live.iter().position(|&l| !l) {
                self.grains[g] = (eix, 0.0);
                self.live[g] = true;
            }
            self.next = pos + ep[eix].1.max(1.0);
        }
        let stretch = throat as f32;
        let mut out = 0.0f32;
        for g in 0..FORMANT_GRAINS {
            if !self.live[g] {
                continue;
            }
            let (eix, gpos) = self.grains[g];
            let (center, period, _) = ep[eix];
            let half = period.min(600.0);
            let width = 2.0 * half;
            if gpos >= width {
                self.live[g] = false;
                continue;
            }
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * gpos / width).cos();
            out += sinc_read(x, x, center - half + gpos, stretch).0 * w as f32;
            self.grains[g].1 = gpos + throat;
        }
        out
    }
}

/// Band-limited stereo read at a fractional source position. `stretch`
/// >= 1 widens the kernel for anti-aliased down-shifting (pass the read
/// speed when it exceeds 1). Edge-clamped; weights shared across L/R.
fn sinc_read(left: &[f32], right: &[f32], pos: f64, stretch: f32) -> (f32, f32) {
    let table = sinc_table();
    let n = left.len() as isize;
    if n == 0 {
        return (0.0, 0.0);
    }
    let stretch = stretch.clamp(1.0, SINC_MAX_STRETCH);
    let half = (SINC_HALF as f32 * stretch).ceil() as isize;
    let base = pos.floor() as isize;
    let frac = (pos - base as f64) as f32;
    let (mut al, mut ar, mut ws) = (0.0f32, 0.0f32, 0.0f32);
    let scale = SINC_RES as f32 / stretch;
    for j in (1 - half)..=half {
        let d = (j as f32 - frac).abs() * scale;
        let i = d as usize;
        if i + 1 >= table.len() {
            continue;
        }
        let t = d - i as f32;
        let w = table[i] + (table[i + 1] - table[i]) * t;
        let k = (base + j).clamp(0, n - 1) as usize;
        al += left[k] * w;
        ar += right[k] * w;
        ws += w;
    }
    if ws.abs() < 1e-6 {
        (0.0, 0.0)
    } else {
        (al / ws, ar / ws)
    }
}

/// Zero-order-hold read: the un-reconstructed DAC of the vintage boxes.
/// Crunched slots (`bits=`/`rate=`) play through this on purpose — the
/// imaging spray above the converter rate IS the SP-1200 sparkle.
#[inline]
fn zoh_read(left: &[f32], right: &[f32], pos: f64) -> (f32, f32) {
    let n = left.len();
    if n == 0 {
        return (0.0, 0.0);
    }
    let i = (pos.floor() as isize).clamp(0, n as isize - 1) as usize;
    (left[i], right[i])
}

/// Load-time converter emulation: optionally resample the reel to a
/// vintage converter rate (band-limited, via the same sinc kernel) and
/// truncate to a word size, as the old converters did (truncation, no
/// dither — the grit is authentic, the DC blocker downstream eats the
/// half-LSB offset). `bits=12 rate=26040` is the SP-1200's converter.
pub fn crunch(data: &SampleData, bits: Option<u32>, rate: Option<u32>) -> SampleData {
    let mut left = data.left.clone();
    let mut right = data.right.clone();
    let mut out_rate = data.rate;
    if let Some(to) = rate.filter(|&t| t != data.rate && t > 0) {
        let ratio = data.rate as f64 / to as f64;
        let stretch = (ratio as f32).max(1.0).min(8.0);
        let frames = (data.frames() as f64 / ratio).floor().max(1.0) as usize;
        let mut l = Vec::with_capacity(frames);
        let mut r = Vec::with_capacity(frames);
        for i in 0..frames {
            let (a, b) = sinc_read(&data.left, &data.right, i as f64 * ratio, stretch);
            l.push(a);
            r.push(b);
        }
        left = l;
        right = r;
        out_rate = to;
    }
    if let Some(b) = bits {
        let levels = (1u32 << b.clamp(2, 24).saturating_sub(1)) as f32;
        let q = |x: &mut f32| *x = (x.clamp(-1.0, 1.0) * levels).floor() / levels;
        left.iter_mut().for_each(&q);
        right.iter_mut().for_each(&q);
    }
    SampleData {
        left,
        right,
        rate: out_rate,
    }
}

pub struct SamplerBank {
    sample_rate: f32,
    slots: Vec<Option<SamplerSlot>>,
    /// The slots up to the last one with a reel, or with a strip on the desk.
    /// The others are silent, and the desk does not ask after them.
    in_use: usize,
    heads: Vec<Head>,
    /// Pitch-synchronous analysis per slot (psola mode), computed once
    /// at registration: (source frame, source period frames, voiced).
    epochs: Vec<Option<Arc<Vec<(f64, f64, bool)>>>>,
    filt: Vec<FiltCoeffs>,
    counter: u64,
    /// Per slot, this sample's FM ratio and filter-FM cutoff factor from
    /// another track (xmod.rs); exactly 1 when nothing drives the slot.
    xmod: [(f32, f32); MAX_SLOTS],
    /// The reels that edited ones took the place of, until `take_back`.
    replaced: [Option<Arc<SampleData>>; MAX_SLOTS],
}

impl SamplerBank {
    pub fn new(sample_rate: f32) -> Self {
        // Built now, not in the audio callback that plays the first sample
        sinc_table();
        Self {
            sample_rate,
            slots: (0..MAX_SLOTS).map(|_| None).collect(),
            in_use: 0,
            heads: (0..NUM_HEADS).map(|_| Head::idle()).collect(),
            epochs: (0..MAX_SLOTS).map(|_| None).collect(),
            filt: (0..MAX_SLOTS).map(|_| FiltCoeffs::stale()).collect(),
            counter: 0,
            xmod: [(1.0, 1.0); MAX_SLOTS],
            replaced: std::array::from_fn(|_| None),
        }
    }

    /// This sample's cross-track FM ratio and cutoff factor for a slot.
    pub fn set_xmod(&mut self, index: usize, pitch_ratio: f32, cutoff_mult: f32) {
        if index < MAX_SLOTS {
            self.xmod[index] = (pitch_ratio, cutoff_mult);
        }
    }

    /// Load a reel into a slot (kills anything still playing from it —
    /// the old tape is off the deck).
    pub fn set_slot(&mut self, index: usize, slot: SamplerSlot) {
        if index >= MAX_SLOTS {
            return;
        }
        for h in self.heads.iter_mut().filter(|h| h.slot == index) {
            h.stage = Stage::Off;
        }
        self.epochs[index] = if slot.cfg.psola || slot.cfg.formant {
            Some(Arc::new(analyze_epochs(&slot.data)))
        } else {
            None
        };
        self.slots[index] = Some(slot);
        self.use_slot(index);
    }

    /// Take over the slots that are loaded there (`VoiceManager::take_in`).
    pub(crate) fn take_in(&mut self, with: &mut SamplerBank) {
        for i in 0..MAX_SLOTS {
            if with.slots[i].is_some() {
                std::mem::swap(&mut self.slots[i], &mut with.slots[i]);
                std::mem::swap(&mut self.epochs[i], &mut with.epochs[i]);
                self.use_slot(i);
            }
        }
    }

    /// Something is set up for a slot (below MAX_SLOTS): the desk asks after
    /// it from now on.
    pub fn use_slot(&mut self, index: usize) {
        self.in_use = self.in_use.max(index + 1);
    }

    pub fn in_use(&self) -> usize {
        self.in_use
    }

    /// Play an edited take in place of the one on its slot: what sounds goes on
    /// at the same place of the take. Only for the slot of a `vocal=` track, which
    /// has no loop, no reverse and no crunch. The audio callback may call this; it
    /// neither makes nor frees anything. The reel comes back while the last one
    /// it replaced is still here (`take_back`), and where it hasn't begun yet but
    /// the old one has.
    pub fn change_reel(&mut self, reel: Reel) -> Result<(), Reel> {
        let index = reel.slot;
        let Some(slot) = self.slots.get_mut(index).and_then(|s| s.as_mut()) else {
            return Err(reel);
        };
        // (grains are cut at marks that were found when the slot was loaded, and
        // another recording would be read past its end)
        let grains = slot.cfg.psola || slot.cfg.formant;
        let alike = reel.data.rate == slot.data.rate && reel.data.left.len() == reel.data.right.len();
        if self.replaced[index].is_some() || grains || !alike {
            return Err(reel);
        }
        let by = reel.placed.zero - slot.cfg.placed.map_or(0.0, |p| p.zero);
        if self.heads.iter().any(|h| h.sounds_on(index) && h.pos + by < 0.0) {
            return Err(reel);
        }
        let frames = reel.data.frames() as f64;
        let end = match slot.cfg.end as f64 * reel.data.rate as f64 {
            end if end > 0.0 => end.min(frames),
            _ => frames,
        };
        for h in self.heads.iter_mut().filter(|h| h.sounds_on(index)) {
            (h.seam, h.seam_by, h.seam_end) = (1.0, by, h.region.1);
            h.pos += by;
            h.region.1 = end;
        }
        slot.cfg.placed = Some(reel.placed);
        self.replaced[index] = Some(std::mem::replace(&mut slot.data, reel.data));
        Ok(())
    }

    /// A reel that was replaced and isn't heard any more.
    pub fn take_back(&mut self) -> Option<Arc<SampleData>> {
        let heads = &self.heads;
        let heard = |slot: usize| heads.iter().any(|h| h.sounds_on(slot) && h.seam > 0.0);
        let mut old = self.replaced.iter_mut().enumerate();
        old.find(|(slot, old)| old.is_some() && !heard(*slot))?.1.take()
    }

    /// Is there still one to take back, now or later?
    pub fn has_replaced(&self) -> bool {
        self.replaced.iter().any(Option::is_some)
    }

    /// Live per-slot automation. Returns false for non-sampler params so
    /// the caller can fall through to the ordinary channel path.
    pub fn set_param(&mut self, index: usize, param: Param, value: f32) -> bool {
        // The deck claims its own params whether or not the slot has
        // loaded (a set before load is a no-op, not a global fall-through)
        // and whatever the value is — one list, so the two answers cannot
        // drift apart.
        if !is_sampler_param(param) {
            return false;
        }
        // Automation values are whatever the song or host wrote, and
        // f32::clamp returns NaN unchanged. A single non-finite write would
        // live in the transport forever: a NaN read position never reaches
        // the end of tape, so the head sounds NaN until the plugin is
        // reloaded. Drop the write, keep the param.
        if !value.is_finite() {
            return true;
        }
        let Some(slot) = self.slots.get_mut(index).and_then(|s| s.as_mut()) else {
            return true;
        };
        // ONE clamp, from the parameter table row — the same bounds the
        // host's knob, the DSL's `pitch=`/`gain=`/... options and this
        // setter all get. Writing the numbers out here again is how
        // `smp_pitch` came to accept +-48 semitones while the table
        // advertised +-24 to every host that asked.
        let value = param.clamp(value);
        let c = &mut slot.cfg;
        match param {
            Param::SmpPitch => c.pitch_semis = value,
            Param::SmpStart => c.scrub = value,
            Param::SmpGain => c.gain = value,
            Param::SmpPan => c.pan = value,
            Param::SmpAttack => c.attack = value,
            Param::SmpRelease => c.release = value,
            Param::SmpCutoff => c.cutoff = value,
            Param::SmpRes => c.res = value,
            Param::SmpFormant => c.formant_semis = value,
            Param::SmpFormantKeep => c.formant_keep = value,
            _ => return false,
        }
        true
    }

    /// A slot's live transport settings (the sweep test reads these back).
    #[cfg(test)]
    pub(crate) fn slot_cfg(&self, index: usize) -> Option<SlotConfig> {
        self.slots
            .get(index)
            .and_then(|s| s.as_ref())
            .map(|s| s.cfg)
    }

    /// Start a head. Returns the slot whose sound it cut when every head
    /// was sounding (and whether that was a held note rather than a
    /// release tail), so the engine can say the deck ran out.
    pub fn note_on(&mut self, slot_idx: usize, note: u8, velocity: f32) -> Option<(usize, bool)> {
        self.note_on_tuned(slot_idx, note, velocity, 0.0)
    }

    /// A note `cents` off its key's pitch (a song's tuning): a keytracked
    /// head runs that much faster or slower. Returns what `note_on` does.
    pub fn note_on_tuned(
        &mut self,
        slot_idx: usize,
        note: u8,
        velocity: f32,
        cents: f32,
    ) -> Option<(usize, bool)> {
        self.start_head(slot_idx, note, velocity, None, cents)
    }

    /// Start a head on one slice of a slice track (`slice=N`): the pick's
    /// slice, direction, transposition, gain and pan latched on it.
    pub fn slice_on(&mut self, slot_idx: usize, hit: &SliceHit) -> Option<(usize, bool)> {
        self.start_head(slot_idx, hit.note, hit.velocity, Some(hit), 0.0)
    }

    fn start_head(
        &mut self,
        slot_idx: usize,
        note: u8,
        velocity: f32,
        hit: Option<&SliceHit>,
        cents: f32,
    ) -> Option<(usize, bool)> {
        let Some(slot) = self.slots.get(slot_idx).and_then(|s| s.as_ref()) else {
            return None;
        };
        let data = &slot.data;
        let cfg = slot.cfg;
        let rate = data.rate as f64;
        let frames = data.frames() as f64;
        if frames < 2.0 {
            return None;
        }

        // The playback region in source frames
        let mut r0 = (cfg.start as f64 * rate).clamp(0.0, frames - 1.0);
        let mut r1 = if cfg.end > 0.0 {
            (cfg.end as f64 * rate).clamp(r0 + 1.0, frames)
        } else {
            frames
        };

        // A slice pick: slice k of N, wrapped into range
        if let (Some(hit), true) = (hit, cfg.slices > 0) {
            let n = cfg.slices as f64;
            let k = (hit.slice as usize % cfg.slices) as f64;
            let slice = (r1 - r0) / n;
            r1 = r0 + slice * (k + 1.0);
            r0 += slice * k;
        } else if cfg.chop > 1 {
            // Chop: the key picks a slice of the region, wrapped so every
            // key lands on some pad
            let n = cfg.chop as i32;
            let k = (note as i32 - cfg.root as i32).rem_euclid(n) as f64;
            let slice = (r1 - r0) / n as f64;
            r1 = r0 + slice * (k + 1.0);
            r0 += slice * k;
        }

        // Scrub: drop the needle partway into the (possibly sliced)
        // region — from the far end when the transport runs backwards
        let reverse = cfg.reverse ^ hit.map_or(false, |h| h.reverse);
        let len = r1 - r0;
        let scrub = (cfg.scrub as f64).clamp(0.0, 0.98) * len;
        let start = if reverse {
            r1 - 1.0 - scrub
        } else {
            r0 + scrub
        };

        // Latch the sustain loop, clamped into the region; a degenerate
        // loop disables itself. `chop` can slice the region below one
        // frame (128 pads out of a 64-frame click), which would leave the
        // loop-start window inverted — f64::clamp panics on min > max, so
        // the window is built from the region, not assumed wider than it.
        let looping = cfg.loop_pts.and_then(|(a, b)| {
            let a = (a as f64 * rate).clamp(r0, (r1 - 1.0).max(r0));
            let b = (b as f64 * rate).clamp(r0, r1);
            (b - a >= 4.0).then_some((a, b))
        });
        let xfade_frames = looping
            .map(|(a, b)| ((cfg.xfade as f64) * rate).clamp(0.0, (b - a) * 0.5))
            .unwrap_or(0.0);

        if cfg.mono {
            for h in self.heads.iter_mut() {
                if h.slot == slot_idx && h.stage != Stage::Off {
                    h.stage = Stage::Release;
                    h.held = false;
                    h.choke = true;
                }
            }
        }

        // A head: prefer an idle one, then the quietest releasing one,
        // then steal the oldest
        let idx = self
            .heads
            .iter()
            .position(|h| h.stage == Stage::Off)
            .or_else(|| {
                self.heads
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| h.stage == Stage::Release)
                    .min_by(|a, b| a.1.env.total_cmp(&b.1.env))
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.heads
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, h)| h.age)
                    .map(|(i, _)| i)
            });
        let Some(idx) = idx else { return None };
        // a head still sounding (not one a choke is already fading) is
        // the deck running out
        let old = &self.heads[idx];
        let cut = (old.stage != Stage::Off && !old.choke).then_some((old.slot, old.held));

        self.counter += 1;
        // Song velocities are parsed floats and never validated (`C4@NaN`
        // is a legal token). f32::clamp passes NaN through, and a NaN
        // vel_gain would multiply into the slot bus for the life of the
        // plugin — every later note on any slot included.
        let vel = if velocity.is_nan() {
            0.0
        } else {
            velocity.clamp(0.0, 1.0)
        };
        self.heads[idx] = Head {
            stage: Stage::Attack,
            slot: slot_idx,
            note,
            held: true,
            pos: start,
            region: (r0, r1),
            looping,
            xfade_frames,
            reverse,
            // Chop pads are drum pads: natural speed unless keytracking
            // is explicitly wanted (there is no option for that — CHOICE);
            // a slice pick is transposed by its own `+S`, not by a key
            keytrack: cfg.keytrack && cfg.chop <= 1 && hit.is_none(),
            env: 0.0,
            // Velocity curve ^1.5: quiet notes usefully quiet, full
            // velocity unity — the response players expect from pads
            vel_gain: 1.0 - cfg.vel_amt + cfg.vel_amt * vel.powf(1.5),
            choke: false,
            age: self.counter,
            played: 0,
            svf: [0.0; 4],
            ps_cursor: 0.0,
            ps_next: 0.0,
            ps_n: 0.0,
            ps_grains: [(0, 0.0); FORMANT_GRAINS],
            ps_live: [false; FORMANT_GRAINS],
            bend_semis: 0.0,
            bend_x: 1.0,
            bend_inc: 1.0,
            bend_power: 1.0,
            hit_semis: hit.map_or(0.0, |h| h.semis),
            hit_gain: hit.map_or(1.0, |h| h.gain.max(0.0)),
            hit_pan: hit.map_or(0.0, |h| h.pan),
            stretch: cfg.stretch && hit.is_some(),
            st_cursor: start,
            st_n: 0,
            st_grains: [(0.0, 0.0); STRETCH_GRAINS],
            st_live: [false; STRETCH_GRAINS],
            tune_semis: cents / 100.0,
            seam: 0.0,
            seam_by: 0.0,
            seam_end: 0.0,
        };
        cut
    }

    /// Bend the held heads playing `note` on a slot by `semitones` over
    /// `seconds`, shaped by `power` (see `voice::curve_power`).
    pub fn bend_note(&mut self, slot_idx: usize, note: u8, semitones: f32, seconds: f32, power: f32) {
        if !semitones.is_finite() || !seconds.is_finite() || !power.is_finite() {
            return;
        }
        let inc = 1.0 / (seconds.max(1e-3) * self.sample_rate);
        for h in self.heads.iter_mut() {
            if h.slot == slot_idx && h.note == note && h.held && h.stage != Stage::Off {
                h.bend_semis = semitones.clamp(-48.0, 48.0);
                h.bend_x = 0.0;
                h.bend_inc = inc;
                h.bend_power = power;
            }
        }
    }

    pub fn note_off(&mut self, slot_idx: usize, note: u8) {
        for h in self.heads.iter_mut() {
            if h.slot == slot_idx && h.note == note && h.held {
                h.held = false;
                if h.stage != Stage::Off {
                    let oneshot = self
                        .slots
                        .get(h.slot)
                        .and_then(|s| s.as_ref())
                        .map(|s| s.cfg.mode == PlayMode::OneShot)
                        .unwrap_or(false);
                    if !oneshot {
                        h.stage = Stage::Release;
                    }
                }
            }
        }
    }

    /// Every head lets go, one-shots too, and fades as fast as a choked one.
    pub fn stop(&mut self) {
        self.heads.iter_mut().for_each(Head::stop);
    }

    /// The same for the one that was struck on this key `ago` seconds ago, if it sounds.
    pub fn stop_hit(&mut self, slot_idx: usize, note: u8, ago: f64) {
        let rate = self.sample_rate as f64;
        let is_it = |h: &&mut Head| h.slot == slot_idx && h.note == note && (h.played as f64 / rate - ago).abs() < NEAR_S;
        self.heads.iter_mut().filter(is_it).for_each(Head::stop);
    }

    /// Mix all heads for one output sample, in volts. `pitch_mult` is the
    /// shared bend/vibrato bus ratio — tape speed follows the wheel.
    pub fn render_next(&mut self, pitch_mult: f32) -> (f32, f32) {
        let mut slots = [(0.0f32, 0.0f32); MAX_SLOTS];
        self.render_next_slots(|_| pitch_mult, &mut slots);
        slots.iter().fold((0.0, 0.0), |a, s| (a.0 + s.0, a.1 + s.1))
    }

    /// Per-slot render: each slot's heads land in its own bucket so the
    /// mixer can give every sample track a REAL strip. (The old single
    /// summed output meant one strip governed the whole deck — per-track
    /// gain/pan/sends/duck on all but the first slot were silently dead.)
    /// Each slot has its own `pitch_mult`: the player's wheel or the song's.
    pub fn render_next_slots(
        &mut self,
        pitch_mult: impl Fn(usize) -> f32,
        out: &mut [(f32, f32); MAX_SLOTS],
    ) {
        let out_rate = self.sample_rate as f64;

        for h in self.heads.iter_mut() {
            if h.stage == Stage::Off {
                continue;
            }
            let Some(slot) = self.slots[h.slot].as_ref() else {
                h.stage = Stage::Off;
                continue;
            };
            h.played += 1;
            let cfg = &slot.cfg;
            let data = &slot.data;
            let src_rate = data.rate as f64;
            // Cross-track FM rides the bend bus, filter FM the cutoff
            // (both exactly 1 unless a route drives this slot)
            let (x_ratio, x_cut) = self.xmod[h.slot];
            let pitch_mult = pitch_mult(h.slot) * x_ratio;
            let cutoff = cfg.cutoff * x_cut;

            // Varispeed: keytrack interval * live pitch knob * tempo-fit
            // speed * bend bus
            let semis = if h.keytrack {
                (h.note as i16 - cfg.root as i16) as f32 + cfg.pitch_semis + h.tune_semis
            } else {
                cfg.pitch_semis
            };
            // A slice pick's own transposition (by resample; the stretch
            // path takes it as grain pitch below)
            let semis = if h.hit_semis != 0.0 && !h.stretch {
                semis + h.hit_semis
            } else {
                semis
            };
            // A note bend rides on top, keytracked or not
            let semis = if h.bend_semis != 0.0 {
                let shape = if h.bend_x >= 1.0 {
                    1.0
                } else {
                    1.0 - (1.0 - h.bend_x).powf(h.bend_power)
                };
                h.bend_x = (h.bend_x + h.bend_inc).min(1.0);
                semis + h.bend_semis * shape
            } else {
                semis
            };
            let step = (src_rate / out_rate)
                * ((semis / 12.0).exp2() as f64)
                * cfg.speed.clamp(0.03, 32.0) as f64
                * pitch_mult.max(0.01) as f64;
            // Backstop: a non-finite transport can never reach the end of
            // tape (every comparison against NaN is false), so the head
            // would sound NaN forever and poison the whole mix bus. Lift
            // it off the reel instead. The setters above keep automation
            // finite; this catches anything latched at load time.
            if !step.is_finite() || !h.pos.is_finite() {
                h.stage = Stage::Off;
                continue;
            }

            // The envelope
            match h.stage {
                Stage::Attack => {
                    h.env += 1.0 / (cfg.attack.max(0.001) * self.sample_rate);
                    if h.env >= 1.0 {
                        h.env = 1.0;
                        h.stage = Stage::Sustain;
                    }
                }
                Stage::Release => {
                    let secs = if h.choke {
                        CHOKE_RELEASE_SECS
                    } else {
                        cfg.release
                    };
                    h.env *= (-1.0 / (secs.max(0.003) * self.sample_rate)).exp();
                    if h.env < 1e-3 {
                        h.stage = Stage::Off;
                        continue;
                    }
                }
                _ => {}
            }

            // Read the tape (with the loop's equal-power crossfade region
            // pre-blending the wrap destination). Band-limited sinc for
            // hi-fi slots — the kernel stretched by the read speed when
            // pitching up, so nothing folds — or the raw ZOH of a
            // crunched slot's vintage DAC.
            let (r0, r1) = h.region;
            let stretch = step as f32;
            let zoh = cfg.zoh;
            let mut l = 0.0f32;
            let mut r = 0.0f32;

            // Stretch: a slice pick pitched by grains. The cursor walks the
            // slice at the tape's own time (`speed` and all), and every
            // half grain a 40 ms Hann grain starts there, aligned to the
            // waveform the last grain reads next, read at the pitch's
            // speed; so the pick keeps its length at any transposition.
            if h.stretch {
                let rate_ratio = src_rate / out_rate;
                let time = rate_ratio * cfg.speed.clamp(0.03, 32.0) as f64;
                let pitch = ((semis + h.hit_semis) as f64 / 12.0).exp2() * pitch_mult.max(0.01) as f64;
                let read = rate_ratio * pitch;
                let dir = if h.reverse { -1.0 } else { 1.0 };
                let glen = (STRETCH_GRAIN_SECS * out_rate).max(8.0);
                let hop = (glen * 0.5).floor().max(1.0) as u64;
                let past = if h.reverse { h.st_cursor <= r0 } else { h.st_cursor >= r1 - 1.0 };
                if h.st_n % hop == 0 && !past {
                    // align to the grain that started a hop ago
                    let prev = (0..STRETCH_GRAINS)
                        .filter(|&g| h.st_live[g])
                        .min_by(|&a, &b| (h.st_grains[a].1 - hop as f64).abs().total_cmp(&(h.st_grains[b].1 - hop as f64).abs()));
                    let at = match prev {
                        Some(g) => {
                            let (g0, gp) = h.st_grains[g];
                            align_grain(
                                data,
                                g0 + dir * gp * read,
                                h.st_cursor,
                                read,
                                dir,
                                STRETCH_SEARCH_SECS * src_rate,
                                (r0, r1),
                                (hop as usize).min(2048),
                            )
                        }
                        None => h.st_cursor,
                    };
                    if let Some(g) = (0..STRETCH_GRAINS).find(|&g| !h.st_live[g]) {
                        h.st_grains[g] = (at, 0.0);
                        h.st_live[g] = true;
                    }
                }
                for g in 0..STRETCH_GRAINS {
                    if !h.st_live[g] {
                        continue;
                    }
                    let (g0, gp) = h.st_grains[g];
                    if gp >= glen {
                        h.st_live[g] = false;
                        continue;
                    }
                    let src_pos = g0 + dir * gp * read;
                    if src_pos >= r0 && src_pos < r1 {
                        // the pick's first grain opens at full level, so
                        // a hit keeps its attack (the next grain's fade-in
                        // meets this one's fade-out)
                        let first = h.st_n as f64 == gp;
                        let w = if first && gp < 0.5 * glen {
                            1.0
                        } else {
                            0.5 - 0.5 * (std::f64::consts::TAU * gp / glen).cos()
                        };
                        // and fades into the slice's far edge, as the
                        // resample path does, so a grain running off the
                        // slice does not click
                        let dist = if h.reverse { src_pos - r0 } else { r1 - src_pos };
                        let edge = (dist / (EDGE_DECLICK_SECS as f64 * src_rate).max(1.0)).clamp(0.0, 1.0);
                        let w = (w * edge) as f32;
                        let (a, b) = sinc_read(&data.left, &data.right, src_pos, read as f32);
                        l += a * w;
                        r += b * w;
                    }
                    h.st_grains[g].1 = gp + 1.0;
                }
                h.st_cursor += dir * time;
                h.st_n += 1;
                if past && !h.st_live.contains(&true) {
                    h.stage = Stage::Off;
                    continue;
                }
                let fc = &mut self.filt[h.slot];
                fc.update(cutoff, cfg.res, self.sample_rate);
                if fc.bypass {
                    h.svf[1] = l;
                    h.svf[3] = r;
                    h.svf[0] = 0.0;
                    h.svf[2] = 0.0;
                } else {
                    let [mut i1l, mut i2l, mut i1r, mut i2r] = h.svf;
                    l = fc.tick(l, &mut i1l, &mut i2l);
                    r = fc.tick(r, &mut i1r, &mut i2r);
                    h.svf = [i1l, i2l, i1r, i2r];
                }
                let ph = (cfg.pan + h.hit_pan).clamp(-1.0, 1.0);
                let ph = (ph + 1.0) * std::f32::consts::FRAC_PI_4;
                let g = h.env * h.vel_gain * cfg.gain * h.hit_gain * PROGRAM_V;
                out[h.slot].0 += l * g * ph.cos() * std::f32::consts::SQRT_2;
                out[h.slot].1 += r * g * ph.sin() * std::f32::consts::SQRT_2;
                continue;
            }

            // PSOLA: the note changes, the throat doesn't. Grains cut at
            // the reel's glottal epochs, re-spaced at the target period;
            // the cursor advances at natural (or `speed`-stretched) time,
            // so pitch and duration are independent. A formant slot runs
            // the same grains at the tape's own pitch and time, and reads
            // each grain at a speed of its own: that speed is the throat.
            if cfg.psola || cfg.formant {
                // A reel too short to hold one analysis step yields no
                // epochs at all; grain launching would index an empty
                // table. Fall through to the ordinary varispeed read.
                if let Some(ep) = self.epochs[h.slot].as_ref().filter(|e| !e.is_empty()) {
                    if h.ps_n == 0.0 {
                        h.ps_cursor = h.pos.max(r0);
                    }
                    let rate_ratio = src_rate / out_rate;
                    // Pitch (the grain spacing), time (source frames the
                    // cursor moves per output sample) and throat (how fast
                    // a grain is read: 1 = the reel's own formants)
                    let moved = if cfg.formant_semis != 0.0 {
                        (cfg.formant_semis as f64 / 12.0).exp2()
                    } else {
                        1.0
                    };
                    let (ratio, advance, throat) = if cfg.psola {
                        (
                            ((semis / 12.0).exp2() * pitch_mult.max(0.01)) as f64,
                            rate_ratio * cfg.speed.clamp(0.03, 32.0) as f64,
                            moved,
                        )
                    } else {
                        // the tape's varispeed: keytrack, smp_pitch,
                        // speed, bend bus and note bend, as `step` has it
                        let tape = step / rate_ratio;
                        let keep = cfg.formant_keep.clamp(0.0, 1.0) as f64;
                        (tape, step, tape.powf(1.0 - keep) * moved)
                    };
                    // Plain psola ignores loop and reverse, as it always
                    // has; a formant slot plays both
                    let back = !cfg.psola && h.reverse;
                    let looping = if cfg.psola { None } else { h.looping };
                    let legacy = cfg.psola && throat == 1.0;
                    let grains = if legacy { PSOLA_GRAINS } else { FORMANT_GRAINS };
                    let past_end = if back {
                        h.ps_cursor <= r0
                    } else {
                        h.ps_cursor >= r1
                    };
                    // launch a grain when its time comes (a formant head
                    // out of tape launches no more)
                    if h.ps_n >= h.ps_next && (cfg.psola || !past_end) {
                        // nearest epoch to the cursor
                        let mut eix =
                            match ep.binary_search_by(|e| e.0.partial_cmp(&h.ps_cursor).unwrap()) {
                                Ok(i) => i,
                                Err(i) => i.min(ep.len() - 1),
                            };
                        if eix > 0
                            && (ep[eix].0 - h.ps_cursor).abs() > (ep[eix - 1].0 - h.ps_cursor).abs()
                        {
                            eix -= 1;
                        }
                        for g in 0..grains {
                            if !h.ps_live[g] {
                                h.ps_grains[g] = (eix, 0.0);
                                h.ps_live[g] = true;
                                break;
                            }
                        }
                        let (_, period, voiced) = ep[eix];
                        let r_eff = if voiced { ratio } else { 1.0 };
                        h.ps_next += (period / r_eff) / rate_ratio;
                    }
                    // mix the live grains, each read at the throat's speed
                    // (band-limited when that reads faster than the reel)
                    let read_speed = rate_ratio * throat;
                    let stretch = if legacy { 1.0 } else { read_speed as f32 };
                    let floor = if cfg.psola { 0.0 } else { r0 };
                    for g in 0..grains {
                        if !h.ps_live[g] {
                            continue;
                        }
                        let (eix, gpos) = h.ps_grains[g];
                        let (center, period, _v) = ep[eix];
                        let half = period.min(600.0);
                        let width = 2.0 * half;
                        if gpos >= width {
                            h.ps_live[g] = false;
                            continue;
                        }
                        // a reversed head plays every grain backwards
                        let src_pos = if back {
                            center + half - gpos
                        } else {
                            center - half + gpos
                        };
                        if src_pos >= floor && src_pos < r1 {
                            let w = 0.5 - 0.5 * (std::f64::consts::TAU * gpos / width).cos();
                            let (a, b) = sinc_read(&data.left, &data.right, src_pos, stretch);
                            l += a * w as f32;
                            r += b * w as f32;
                        }
                        h.ps_grains[g].1 = gpos + read_speed;
                    }
                    if back {
                        h.ps_cursor -= advance;
                    } else {
                        h.ps_cursor += advance;
                    }
                    // a looping formant head wraps its cursor; the grains'
                    // overlap is the crossfade
                    if let Some((la, lb)) = looping {
                        let body = (lb - la).max(1e-9);
                        if back && h.ps_cursor <= la {
                            h.ps_cursor = lb - (la - h.ps_cursor).rem_euclid(body);
                        } else if !back && h.ps_cursor >= lb {
                            h.ps_cursor = la + (h.ps_cursor - lb).rem_euclid(body);
                        }
                    }
                    h.ps_n += 1.0;
                    if cfg.psola {
                        if h.ps_cursor >= r1 {
                            if h.held {
                                // hold the tail like a gate reaching tape end
                                h.stage = Stage::Release;
                                h.held = false;
                            } else {
                                h.stage = Stage::Release;
                            }
                        }
                    } else if past_end && looping.is_none() && !h.ps_live[..grains].contains(&true) {
                        // out of tape and the last grain played out
                        h.stage = Stage::Off;
                    }
                    // shared filter/pan path, mirrored from below
                    let fc = &mut self.filt[h.slot];
                    fc.update(cutoff, cfg.res, self.sample_rate);
                    if fc.bypass {
                        h.svf[1] = l;
                        h.svf[3] = r;
                        h.svf[0] = 0.0;
                        h.svf[2] = 0.0;
                    } else {
                        let [mut i1l, mut i2l, mut i1r, mut i2r] = h.svf;
                        l = fc.tick(l, &mut i1l, &mut i2l);
                        r = fc.tick(r, &mut i1r, &mut i2r);
                        h.svf = [i1l, i2l, i1r, i2r];
                    }
                    let ph = ((cfg.pan + h.hit_pan).clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
                    let g = h.env * h.vel_gain * cfg.gain * h.hit_gain * PROGRAM_V;
                    out[h.slot].0 += l * g * ph.cos() * std::f32::consts::SQRT_2;
                    out[h.slot].1 += r * g * ph.sin() * std::f32::consts::SQRT_2;
                    continue;
                }
            }
            let mut read = |pos: f64, g: f32| {
                let (a, b) = if zoh {
                    zoh_read(&data.left, &data.right, pos)
                } else {
                    sinc_read(&data.left, &data.right, pos, stretch)
                };
                l += a * g;
                r += b * g;
            };
            match h.looping {
                Some((la, lb))
                    if !h.reverse && h.xfade_frames > 0.0 && h.pos >= lb - h.xfade_frames =>
                {
                    let t = ((h.pos - (lb - h.xfade_frames)) / h.xfade_frames) as f32;
                    let ph = t * std::f32::consts::FRAC_PI_2;
                    read(h.pos, ph.cos());
                    read(la + (h.pos - (lb - h.xfade_frames)), ph.sin());
                }
                _ => read(h.pos, 1.0),
            }
            let seam = h.seam > 0.0;
            if let (true, Some(old)) = (seam, &self.replaced[h.slot]) {
                (l, r) = h.splice(old, (l, r), stretch, out_rate);
            }

            // The slot's lowpass (coefficients cached per slot, state per
            // head). Bypassed wide-open; the integrator tracks the input
            // meanwhile so a sweep re-engaging the filter doesn't thump.
            let fc = &mut self.filt[h.slot];
            fc.update(cutoff, cfg.res, self.sample_rate);
            if fc.bypass {
                h.svf[1] = l;
                h.svf[3] = r;
                h.svf[0] = 0.0;
                h.svf[2] = 0.0;
            } else {
                let [mut i1l, mut i2l, mut i1r, mut i2r] = h.svf;
                l = fc.tick(l, &mut i1l, &mut i2l);
                r = fc.tick(r, &mut i1r, &mut i2r);
                h.svf = [i1l, i2l, i1r, i2r];
            }

            // Edge declick so a region cut mid-waveform can't click. A
            // forward loop never reaches the edge (it wraps at its end and
            // its crossfade makes the seam), so it takes none: a loop
            // ending at the region end -- `loop` alone, or `loop=a:b` up
            // to `end=` -- used to fade to -17 dB on every pass.
            // (A seam has both reels' edges in it.)
            let edge = if h.looping.is_some() && !h.reverse || seam {
                1.0
            } else {
                let declick = EDGE_DECLICK_SECS as f64 * src_rate;
                let dist = if h.reverse { h.pos - r0 } else { r1 - h.pos };
                (dist / declick.max(1.0)).clamp(0.0, 1.0) as f32
            };

            // Constant-power pan, center unity (a slice pick's pan and gain
            // ride on the slot's; 0 and 1 for a keyboard note)
            let ph = ((cfg.pan + h.hit_pan).clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
            let g = h.env * h.vel_gain * cfg.gain * h.hit_gain * edge * PROGRAM_V;
            out[h.slot].0 += l * g * ph.cos() * std::f32::consts::SQRT_2;
            out[h.slot].1 += r * g * ph.sin() * std::f32::consts::SQRT_2;

            // Advance the transport
            h.pos += if h.reverse { -step } else { step };
            match h.looping {
                Some((la, lb)) => {
                    if h.reverse {
                        if h.pos <= la {
                            h.pos = lb - 1.0; // reverse loop: hard wrap (no xfade)
                        }
                    } else if h.pos >= lb {
                        // The crossfade already played la..la+xfade; land
                        // past it. Wrap MODULO the loop body, not by one
                        // length: a step wider than the loop (a short loop
                        // played far above the root, or `beats=` fitting a
                        // 32x speed) would otherwise overshoot further
                        // every wrap and walk clean off the end of the
                        // tape — where the declick reads zero and the head
                        // never terminates, because looping heads are
                        // never tested for end-of-tape.
                        let body = (lb - h.xfade_frames) - la;
                        h.pos = la + h.xfade_frames + (h.pos - lb).rem_euclid(body.max(1e-9));
                    }
                }
                None => {}
            }
            let out_of_tape = if h.reverse {
                h.pos <= r0
            } else {
                h.pos >= r1 - 1.0
            };
            if out_of_tape && h.looping.is_none() && h.seam <= 0.0 {
                h.stage = Stage::Off;
            }
        }
    }

    /// True if any head is sounding (tests and the panel meter).
    pub fn any_active(&self) -> bool {
        self.heads.iter().any(|h| h.stage != Stage::Off)
    }
}

// ---------------------------------------------------------------------------
// WAV loading (stereo)
// ---------------------------------------------------------------------------

/// A recording for the tape deck. Keeps the first two channels (mono
/// duplicates onto both) at the file's own rate: the heads resample on
/// playback.
pub fn load_wav_stereo(path: &str) -> Result<SampleData, String> {
    let wav = crate::wav::Wav::read(path)?;
    let mut left = Vec::with_capacity(wav.length());
    let mut right = Vec::with_capacity(wav.length());
    wav.frames(|f| {
        left.push(f[0]);
        right.push(*f.get(1).unwrap_or(&f[0]));
    });
    Ok(SampleData { left, right, rate: wav.rate })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 440 Hz sine reel, one second at 48 kHz.
    fn sine_reel(rate: u32, secs: f32, hz: f32) -> Arc<SampleData> {
        let n = (rate as f32 * secs) as usize;
        let w = std::f32::consts::TAU * hz / rate as f32;
        let s: Vec<f32> = (0..n).map(|i| (i as f32 * w).sin() * 0.5).collect();
        Arc::new(SampleData {
            left: s.clone(),
            right: s,
            rate,
        })
    }

    fn bank_with(cfg: SlotConfig) -> SamplerBank {
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(
            0,
            SamplerSlot {
                data: sine_reel(48000, 1.0, 440.0),
                cfg,
            },
        );
        bank
    }

    /// A take of the test's: `ahead` frames of silence, then `sine_reel`'s sine
    /// from a quarter turn times `turns` on.
    fn take(ahead: usize, secs: f32, turns: f32) -> Reel {
        let w = std::f32::consts::TAU * 440.0 / 48000.0;
        let on = |i: usize| (i as f32 * w + turns * std::f32::consts::FRAC_PI_2).sin() * 0.5;
        let mut x = vec![0.0; ahead];
        x.extend((0..(48000.0 * secs) as usize).map(on));
        let data = Arc::new(SampleData { left: x.clone(), right: x, rate: 48000 });
        Reel { slot: 0, data, placed: Placed { start: 0.0, zero: ahead as f64 } }
    }

    #[test]
    fn an_edited_take_comes_in_without_a_step() {
        let cfg = || SlotConfig { mode: PlayMode::OneShot, vel_amt: 0.0, gain: 1.0, ..Default::default() };
        let play = |change: Option<Reel>, n: usize| -> Vec<f32> {
            let mut bank = bank_with(cfg());
            bank.note_on(0, 60, 1.0);
            let mut out: Vec<f32> = (0..9_627).map(|_| bank.render_next(1.0).0).collect();
            if let Some(reel) = change {
                assert!(bank.change_reel(reel).is_ok());
                // (the last one is still being heard)
                assert!(bank.take_back().is_none() && bank.has_replaced());
                assert!(bank.change_reel(take(0, 1.0, 0.0)).is_err());
            }
            out.extend((0..n).map(|_| bank.render_next(1.0).0));
            if bank.has_replaced() {
                assert!(bank.take_back().is_some() && bank.take_back().is_none());
            }
            out
        };
        let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let plain = play(None, 40_000);
        // The same take again: the same bits
        assert!(play(Some(Reel { data: sine_reel(48000, 1.0, 440.0), ..take(0, 1.0, 0.0) }), 40_000) == plain);
        // and with something put before it: nothing to hear
        let moved = play(Some(take(700, 1.0, 0.0)), 40_000);
        let off = plain.iter().zip(&moved).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-3 * PROGRAM_V, "the seam is heard: {off}");
        // The worst there is, the sine upside down: it swings no faster
        let turned = play(Some(take(0, 1.0, 2.0)), 40_000);
        assert!(step(&turned) < 1.1 * step(&plain), "{} after {}", step(&turned), step(&plain));
        assert!((turned[20_000] + plain[20_000]).abs() < 1e-3 * PROGRAM_V);
        // Longer and shorter: each to its own end, and then silence
        let loud = |x: &[f32]| x.iter().any(|x| x.abs() > 0.1 * PROGRAM_V);
        let long = play(Some(take(0, 1.5, 0.0)), 65_000);
        assert!(loud(&long[70_000..71_000]) && !loud(&play(None, 65_000)[48_000..]));
        assert_eq!(long[72_001..].iter().fold(0.0f32, |m, x| m.max(x.abs())), 0.0);
        let short = play(Some(take(0, 0.1, 0.0)), 40_000);
        assert!(step(&short) < 1.1 * step(&plain));
        assert_eq!(short[9_627 + 482..].iter().fold(0.0f32, |m, x| m.max(x.abs())), 0.0);
    }

    #[test]
    fn an_edited_take_that_begins_later_waits_for_its_beginning() {
        let mut bank = bank_with(SlotConfig { mode: PlayMode::OneShot, ..Default::default() });
        assert!(bank.change_reel(take(700, 1.0, 0.0)).is_ok());
        assert!(bank.take_back().is_some(), "nothing sounds, and it is kept");
        bank.note_on(0, 60, 1.0);
        (0..699).for_each(|_| assert!(bank.render_next(1.0).0.is_finite()));
        let Err(reel) = bank.change_reel(take(0, 1.0, 0.0)) else {
            panic!("it is read before its first sample");
        };
        bank.render_next(1.0);
        assert!(bank.change_reel(reel).is_ok());
    }

    /// Count rising zero crossings over n samples of the left channel.
    fn crossings(bank: &mut SamplerBank, n: usize) -> usize {
        let mut prev = 0.0f32;
        let mut count = 0;
        for _ in 0..n {
            let (l, _) = bank.render_next(1.0);
            if prev <= 0.0 && l > 0.0 {
                count += 1;
            }
            prev = l;
        }
        count
    }

    #[test]
    fn keytrack_repitches() {
        // Root at 60 → playing 72 doubles the frequency: ~880 crossings/s
        let mut bank = bank_with(SlotConfig {
            attack: 0.001,
            ..Default::default()
        });
        bank.note_on(0, 72, 1.0);
        let c = crossings(&mut bank, 24000); // half a second
        assert!(
            (410..470).contains(&c),
            "expected ~440 crossings, got {}",
            c
        );
    }

    #[test]
    fn fixed_mode_ignores_the_key() {
        let cfg = SlotConfig {
            keytrack: false,
            attack: 0.001,
            ..Default::default()
        };
        let mut bank = bank_with(cfg);
        bank.note_on(0, 72, 1.0);
        let c = crossings(&mut bank, 24000);
        assert!(
            (200..240).contains(&c),
            "expected ~220 crossings, got {}",
            c
        );
    }

    #[test]
    fn loop_sustains_past_the_reel() {
        let cfg = SlotConfig {
            loop_pts: Some((0.1, 0.3)),
            xfade: 0.02,
            ..Default::default()
        };
        let mut bank = bank_with(cfg);
        bank.note_on(0, 60, 1.0);
        // Render three reel-lengths; the loop must still be sounding
        let mut alive = 0.0f32;
        for _ in 0..(48000 * 3) {
            alive = bank.render_next(1.0).0.abs().max(alive * 0.999);
        }
        assert!(bank.any_active(), "looped head died");
        assert!(alive > 0.01, "looped head fell silent");
    }

    #[test]
    fn oneshot_runs_out_of_tape_and_gate_releases() {
        let mut bank = bank_with(SlotConfig {
            mode: PlayMode::OneShot,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        bank.note_off(0, 60); // ignored: one-shots don't gate
        for _ in 0..24000 {
            bank.render_next(1.0);
        }
        assert!(bank.any_active(), "one-shot stopped at note-off");
        for _ in 0..(48000 + 4800) {
            bank.render_next(1.0);
        }
        assert!(!bank.any_active(), "one-shot outlived the reel");

        let mut bank = bank_with(SlotConfig {
            release: 0.02,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        for _ in 0..4800 {
            bank.render_next(1.0);
        }
        bank.note_off(0, 60);
        for _ in 0..9600 {
            bank.render_next(1.0); // 0.2 s >> 5 release time constants
        }
        assert!(!bank.any_active(), "gated head ignored its release");
    }

    #[test]
    fn chop_slices_map_chromatically() {
        // 8 slices over 1 s: pad k starts at k/8 s. The reel is a ramp so
        // the first sample read identifies the slice.
        let n = 48000usize;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let data = Arc::new(SampleData {
            left: ramp.clone(),
            right: ramp,
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        let cfg = SlotConfig {
            chop: 8,
            attack: 0.001,
            mode: PlayMode::OneShot,
            ..Default::default()
        };
        bank.set_slot(0, SamplerSlot { data, cfg });

        for (key, slice) in [(60u8, 0.0f32), (63, 3.0 / 8.0), (72, 4.0 / 8.0)] {
            bank.note_on(0, key, 1.0);
            // Skip the attack, then read: position ≈ slice start
            let mut v = 0.0;
            for _ in 0..480 {
                v = bank.render_next(1.0).0;
            }
            let v = v / (PROGRAM_V * cfg.gain); // undo the volt/gain scale
            assert!(
                (v - slice).abs() < 0.05,
                "key {} read {:.3}, expected slice at {:.3}",
                key,
                v,
                slice
            );
            bank.note_off(0, key);
            for _ in 0..48000 {
                bank.render_next(1.0);
            }
        }
    }

    #[test]
    fn mono_chokes_the_previous_note() {
        let mut bank = bank_with(SlotConfig {
            mono: true,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        for _ in 0..4800 {
            bank.render_next(1.0);
        }
        bank.note_on(0, 67, 1.0);
        // After the choke fade reaches the -60 dB floor (~28 ms at the
        // 4 ms time constant) only one head survives
        for _ in 0..1920 {
            bank.render_next(1.0);
        }
        let sounding = bank.heads.iter().filter(|h| h.stage != Stage::Off).count();
        assert_eq!(sounding, 1, "choke left {} heads sounding", sounding);
    }

    #[test]
    fn varispeed_automation_bends_a_held_note() {
        // A long reel: both measurements must stay on tape at 2x speed
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(
            0,
            SamplerSlot {
                data: sine_reel(48000, 4.0, 440.0),
                cfg: SlotConfig {
                    attack: 0.001,
                    ..Default::default()
                },
            },
        );
        bank.note_on(0, 60, 1.0);
        let base = crossings(&mut bank, 24000);
        assert!(bank.set_param(0, Param::SmpPitch, 12.0));
        let up = crossings(&mut bank, 24000);
        assert!(
            up > base * 3 / 2,
            "smp_pitch +12 should ~double the rate ({} → {})",
            base,
            up
        );
    }

    #[test]
    fn reverse_plays_backwards() {
        let n = 48000usize;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let data = Arc::new(SampleData {
            left: ramp.clone(),
            right: ramp,
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        let cfg = SlotConfig {
            reverse: true,
            attack: 0.001,
            ..Default::default()
        };
        bank.set_slot(0, SamplerSlot { data, cfg });
        bank.note_on(0, 60, 1.0);
        let mut a = 0.0;
        for _ in 0..480 {
            a = bank.render_next(1.0).0;
        }
        let mut b = 0.0;
        for _ in 0..4800 {
            b = bank.render_next(1.0).0;
        }
        assert!(a > b, "reverse ramp should descend ({:.3} → {:.3})", a, b);
    }

    fn rms(bank: &mut SamplerBank, n: usize) -> f32 {
        let mut acc = 0.0f64;
        for _ in 0..n {
            let (l, _) = bank.render_next(1.0);
            acc += (l as f64) * (l as f64);
        }
        ((acc / n as f64) as f32).sqrt()
    }

    /// The accuracy claim: pitching UP is band-limited. A 15 kHz partial
    /// played +12 lands at 30 kHz — beyond Nyquist — and must be filtered
    /// by the stretched kernel, not folded back as an 18 kHz alias.
    /// (Hermite/ZOH reads keep nearly all of it.)
    #[test]
    fn upshift_is_antialiased() {
        let hot = |bank: &mut SamplerBank, note: u8| {
            bank.note_on(0, note, 1.0);
            for _ in 0..480 {
                bank.render_next(1.0); // past the attack
            }
            rms(bank, 9600)
        };
        // Re-tune the reel to 15 kHz
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(
            0,
            SamplerSlot {
                data: sine_reel(48000, 1.0, 15000.0),
                cfg: SlotConfig {
                    attack: 0.001,
                    ..Default::default()
                },
            },
        );
        let natural = hot(&mut bank, 60);
        let mut bank2 = SamplerBank::new(48000.0);
        bank2.set_slot(
            0,
            SamplerSlot {
                data: sine_reel(48000, 1.0, 15000.0),
                cfg: SlotConfig {
                    attack: 0.001,
                    ..Default::default()
                },
            },
        );
        let shifted = hot(&mut bank2, 72);
        assert!(
            natural > 0.1,
            "natural read lost the partial, rms={natural}"
        );
        assert!(
            shifted < natural * 0.05,
            "aliasable content must be filtered when pitching up: {natural} -> {shifted}"
        );
    }

    /// The vintage converters: `crunch` truncates onto the exact bit grid
    /// and resamples the reel to the converter rate.
    #[test]
    fn crunch_quantizes_and_resamples() {
        let data = sine_reel(48000, 1.0, 440.0);
        let c = crunch(&data, Some(8), None);
        let levels = 128.0f32;
        for &s in c.left.iter().step_by(97) {
            let snapped = (s * levels).round() / levels;
            assert!(
                (s - snapped).abs() < 1e-6,
                "sample {} not on the 8-bit grid",
                s
            );
        }
        let c = crunch(&data, None, Some(24000));
        assert_eq!(c.rate, 24000);
        assert!((c.frames() as i64 - 24000).abs() <= 2);
        // The 440 Hz tone survives decimation at full level
        let peak = c.left.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(
            (peak - 0.5).abs() < 0.05,
            "tone lost in resample, peak={peak}"
        );
    }

    /// The slot filter: an 8 kHz partial through a 500 Hz lowpass.
    #[test]
    fn slot_filter_darkens() {
        let open = {
            let mut bank = SamplerBank::new(48000.0);
            bank.set_slot(
                0,
                SamplerSlot {
                    data: sine_reel(48000, 1.0, 8000.0),
                    cfg: SlotConfig {
                        attack: 0.001,
                        ..Default::default()
                    },
                },
            );
            bank.note_on(0, 60, 1.0);
            rms(&mut bank, 9600)
        };
        let dark = {
            let mut bank = SamplerBank::new(48000.0);
            bank.set_slot(
                0,
                SamplerSlot {
                    data: sine_reel(48000, 1.0, 8000.0),
                    cfg: SlotConfig {
                        attack: 0.001,
                        cutoff: 500.0,
                        ..Default::default()
                    },
                },
            );
            bank.note_on(0, 60, 1.0);
            rms(&mut bank, 9600)
        };
        assert!(open > 0.1, "open filter should pass the tone, rms={open}");
        assert!(
            dark < open * 0.05,
            "500 Hz lowpass should crush an 8 kHz tone: {open} -> {dark}"
        );
    }

    /// `beats=` fit: a half-speed slot takes twice the tape time.
    #[test]
    fn speed_scales_playback_time() {
        let mut bank = bank_with(SlotConfig {
            attack: 0.001,
            mode: PlayMode::OneShot,
            speed: 0.5,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        for _ in 0..(48000 + 24000) {
            bank.render_next(1.0);
        }
        assert!(
            bank.any_active(),
            "half-speed one-shot ended a reel-length early"
        );
        for _ in 0..48000 {
            bank.render_next(1.0);
        }
        assert!(
            !bank.any_active(),
            "half-speed one-shot should end by 2 reel-lengths"
        );
    }

    /// Reverse honors the needle-drop scrub: scrub 0.5 on a rising ramp
    /// starts the backwards read from the middle, not the end.
    #[test]
    fn reverse_scrub_starts_midway() {
        let n = 48000usize;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let data = Arc::new(SampleData {
            left: ramp.clone(),
            right: ramp,
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        let cfg = SlotConfig {
            reverse: true,
            scrub: 0.5,
            attack: 0.001,
            ..Default::default()
        };
        bank.set_slot(0, SamplerSlot { data, cfg });
        bank.note_on(0, 60, 1.0);
        let mut v = 0.0;
        for _ in 0..480 {
            v = bank.render_next(1.0).0;
        }
        let v = v / (PROGRAM_V * cfg.gain);
        assert!(
            (v - 0.5).abs() < 0.05,
            "reverse scrub 0.5 should read near ramp level 0.5, got {v}"
        );
    }

    /// A stereo WAV at 44.1 kHz in the temp dir. `wide`: the extensible
    /// header. `riff` and `data`: the lengths it says these have.
    fn wav_file(
        name: &str,
        (format, bits): (u16, u16),
        wide: bool,
        [riff, data]: [u32; 2],
        audio: &[u8],
    ) -> String {
        let tag = if wide { 0xFFFE } else { format };
        let mut d = b"RIFF".to_vec();
        d.extend(riff.to_le_bytes());
        d.extend(b"WAVEfmt ");
        d.extend((if wide { 40u32 } else { 16 }).to_le_bytes());
        d.extend(tag.to_le_bytes());
        d.extend(2u16.to_le_bytes());
        d.extend(44100u32.to_le_bytes());
        d.extend((44100 * bits as u32 / 4).to_le_bytes());
        d.extend((bits / 4).to_le_bytes());
        d.extend(bits.to_le_bytes());
        if wide {
            d.extend(22u16.to_le_bytes());
            d.extend(bits.to_le_bytes());
            d.extend(0u32.to_le_bytes()); // channel mask
            d.extend(format.to_le_bytes()); // SubFormat
            d.extend([0u8, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        }
        d.extend(b"data");
        d.extend(data.to_le_bytes());
        d.extend(audio);
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, d).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// What recorders, DAWs and converters write, in the tape deck and in the
    /// voice box: every width, both headers, and lengths that are right,
    /// unknown (a pipe), too long (a recording that broke off) or never
    /// filled in (a recorder that crashed leaves 0, or counts the header).
    #[test]
    fn every_ordinary_wav_loads() {
        let left: Vec<f32> = (0..64).map(|i| (i - 32) as f32 / 64.0).collect();
        let right: Vec<f32> = left.iter().map(|x| x / 2.0).collect();
        let mono: Vec<f32> = left.iter().map(|x| x * 0.75).collect();
        let mut wrong = Vec::new();
        for kind in [(1, 8), (1, 16), (1, 24), (1, 32), (3, 32), (3, 64)] {
            let mut audio: Vec<u8> = Vec::new();
            for &x in left.iter().zip(&right).flat_map(|(l, r)| [l, r]) {
                match kind {
                    (1, 8) => audio.push((x * 128.0 + 128.0) as u8),
                    (1, bits) => {
                        let whole = ((x * 2147483648.0) as i32).to_le_bytes();
                        audio.extend(&whole[4 - bits as usize / 8..]);
                    }
                    (_, 32) => audio.extend(x.to_le_bytes()),
                    _ => audio.extend((x as f64).to_le_bytes()),
                }
            }
            for wide in [false, true] {
                let (n, head) = (audio.len() as u32, if wide { 60 } else { 36 });
                for says in [[head + n, n], [u32::MAX; 2], [head + n + 1000, n + 1000], [0, 0], [head, 0]] {
                    let path = wav_file("patina-ordinary-test.wav", kind, wide, says, &audio);
                    let case = format!("{kind:?}, wide {wide}, says {says:?}");
                    match load_wav_stereo(&path) {
                        Ok(s) if s.left == left && s.right == right && s.rate == 44100 => {}
                        Ok(_) => wrong.push(format!("the deck misreads {case}")),
                        Err(e) => wrong.push(format!("the deck, {case}: {e}")),
                    }
                    match crate::vox::load_wav_mono(&path) {
                        Ok((s, 44100)) if s == mono => {}
                        Ok(_) => wrong.push(format!("the voice box misreads {case}")),
                        Err(e) => wrong.push(format!("the voice box, {case}: {e}")),
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} of 120:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// A float file can hold NaN and infinity, and either would stay in the
    /// first filter it meets.
    #[test]
    fn a_broken_number_in_a_float_wav_is_silence() {
        let audio: Vec<u8> = [0.5, f32::NAN, f32::INFINITY, -0.5].iter().flat_map(|x| x.to_le_bytes()).collect();
        let path = wav_file("patina-broken-number-test.wav", (3, 32), false, [52, 16], &audio);
        let s = load_wav_stereo(&path).unwrap();
        assert_eq!((s.left, s.right), (vec![0.5, 0.0], vec![0.0, -0.5]));
        assert_eq!(crate::vox::load_wav_mono(&path).unwrap().0, [0.25, -0.25]);
    }

    /// A recording that broke off plays what is there and says how much that
    /// is. Lengths that only mean "unknown" promise nothing, and a few samples
    /// too few are none.
    #[test]
    fn a_take_that_breaks_off_says_how_much_is_there() {
        let audio = [0u8; 44_100]; // (a quarter of a second)
        let says = |data: u32| {
            let head = data.saturating_add(36);
            let path = wav_file("patina-breaks-off-test.wav", (1, 16), false, [head, data], &audio);
            crate::wav::Wav::read(&path).unwrap().breaks_off()
        };
        assert_eq!(says(176_400).as_deref(), Some("breaks off: 0.25 s are there, its header says 1.00 s"));
        for whole in [44_100, 44_102, 45_700, 0, 0x7FFF_F000, u32::MAX] {
            assert_eq!(says(whole), None, "{whole} bytes");
        }
    }

    /// What Logic can record as well as WAV: the error says what to do.
    #[test]
    fn an_aiff_or_a_caf_hears_to_come_as_wav() {
        for head in [b"FORM\0\0\0\x2eAIFFCOMM", b"caff\0\x01\0\0desc\0\0\0\0"] {
            let path = std::env::temp_dir().join("patina-other-kind-test.aif");
            std::fs::write(&path, head).unwrap();
            let said = load_wav_stereo(path.to_str().unwrap()).err().unwrap();
            assert!(said.contains("patina-other-kind-test.aif") && said.contains("export it as WAV"), "{said}");
        }
    }

    /// Nothing recorded, and a chunk of text behind it: no sound, not noise.
    #[test]
    fn an_empty_wav_with_text_behind_it_is_refused() {
        let path = wav_file("patina-empty-test.wav", (1, 16), false, [48, 0], b"LIST\x04\0\0\0text");
        assert!(load_wav_stereo(&path).is_err_and(|e| e.contains("empty")));
        assert!(crate::vox::load_wav_mono(&path).is_err_and(|e| e.contains("empty")));
    }

    /// Worst-case throughput: every head sounding, all reading through
    /// the widest stretched kernel (+24 semis = 4x stretch, 64 taps).
    /// Run by hand: cargo test --release perf_worst_case -- --ignored --nocapture
    #[test]
    #[ignore]
    fn perf_worst_case() {
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(
            0,
            SamplerSlot {
                data: sine_reel(48000, 30.0, 440.0),
                cfg: SlotConfig {
                    loop_pts: Some((0.5, 29.0)),
                    xfade: 0.2,
                    cutoff: 2000.0,
                    res: 0.3,
                    ..Default::default()
                },
            },
        );
        for i in 0..24 {
            bank.note_on(0, 84 + (i % 3) as u8, 1.0); // +24..+26: full stretch
        }
        let n = 48000 * 4;
        let t = std::time::Instant::now();
        let mut acc = 0.0f32;
        for _ in 0..n {
            acc += bank.render_next(1.0).0;
        }
        let secs = t.elapsed().as_secs_f64();
        println!(
            "24 heads at 4x stretch: {:.1}x realtime (sink {acc})",
            (n as f64 / 48000.0) / secs
        );
    }

    /// A loop shorter than one read step must still LOOP. The wrap has to
    /// fold the whole overshoot back, or every wrap lands further past the
    /// loop end than the last and the head walks off the reel — and a
    /// looping head is never checked for end-of-tape, so it stays there
    /// forever, silent (the edge declick reads zero past the region).
    #[test]
    fn a_loop_narrower_than_the_step_still_loops() {
        let n = 48000usize;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let data = Arc::new(SampleData {
            left: ramp.clone(),
            right: ramp,
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        // ~9.6-frame loop at the middle of the reel, read 32 frames a step
        // (no crossfade, so the probe reads the ramp itself)
        let cfg = SlotConfig {
            loop_pts: Some((0.5, 0.5002)),
            xfade: 0.0,
            speed: 32.0,
            attack: 0.001,
            ..Default::default()
        };
        bank.set_slot(0, SamplerSlot { data, cfg });
        bank.note_on(0, 60, 1.0);
        for _ in 0..2000 {
            bank.render_next(1.0); // reach and pass the loop point
        }
        for _ in 0..20000 {
            let v = bank.render_next(1.0).0 / (PROGRAM_V * cfg.gain);
            assert!(
                (v - 0.5).abs() < 0.02,
                "the head left its loop: read {v:.3}, loop sits at ramp level 0.5"
            );
        }
        assert!(bank.any_active(), "looped head died");
    }

    /// A loop that runs to the end of the region holds its level through
    /// every wrap: the region-edge declick is for heads that stop there.
    #[test]
    fn a_loop_to_the_region_end_does_not_dip_at_the_wrap() {
        // 0.5 s of a 2 kHz sine: every loop body below is a whole number
        // of cycles, so the crossfade joins in phase and cannot dip
        let s: Vec<f32> = (0..24000)
            .map(|i| (std::f32::consts::TAU * 2000.0 * i as f32 / 48000.0).sin() * 0.5)
            .collect();
        let data = Arc::new(SampleData {
            left: s.clone(),
            right: s,
            rate: 48000,
        });
        for loop_pts in [(0.0, f32::MAX), (0.1, 0.5)] {
            let cfg = SlotConfig {
                root: 69,
                loop_pts: Some(loop_pts),
                xfade: 0.01,
                attack: 0.001,
                ..Default::default()
            };
            let mut bank = SamplerBank::new(48000.0);
            bank.set_slot(0, SamplerSlot { data: data.clone(), cfg });
            bank.note_on(0, 69, 1.0);
            let out: Vec<f32> = (0..96000).map(|_| bank.render_next(1.0).0).collect();
            // Peak per millisecond (two cycles) after the attack, through
            // several wraps, against the level before the first one
            let peaks: Vec<f32> = out[4800..]
                .chunks(48)
                .map(|c| c.iter().fold(0.0f32, |a, &b| a.max(b.abs())))
                .collect();
            let (level, lo) = (peaks[10], peaks.iter().cloned().fold(f32::MAX, f32::min));
            assert!(lo > 0.9 * level, "loop {loop_pts:?} dipped to {lo} of {level}");
        }
    }

    /// A short reel sliced into many pads: every slice can be under one
    /// source frame. The latched loop must clamp into that sliver without
    /// asking f64::clamp for an inverted range (min > max = panic).
    #[test]
    fn sub_frame_chop_slices_survive_a_loop() {
        let n = 64usize; // 64 frames / 128 pads = half a frame per pad
        let s = vec![0.5f32; n];
        let data = Arc::new(SampleData {
            left: s.clone(),
            right: s,
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        let cfg = SlotConfig {
            chop: 128,
            loop_pts: Some((0.0, f32::MAX)), // what bare `loop` parses to
            ..Default::default()
        };
        bank.set_slot(0, SamplerSlot { data, cfg });
        for note in [60u8, 61, 127] {
            bank.note_on(0, note, 1.0);
            for _ in 0..256 {
                let (l, r) = bank.render_next(1.0);
                assert!(l.is_finite() && r.is_finite());
            }
        }
    }

    /// A reel too short to hold a single pitch period yields no epochs;
    /// psola playback must decline rather than index an empty table.
    #[test]
    fn psola_on_a_two_frame_reel_does_not_panic() {
        let data = Arc::new(SampleData {
            left: vec![0.2, -0.2],
            right: vec![0.2, -0.2],
            rate: 48000,
        });
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(
            0,
            SamplerSlot {
                data,
                cfg: SlotConfig {
                    psola: true,
                    ..Default::default()
                },
            },
        );
        bank.note_on(0, 67, 1.0);
        for _ in 0..1000 {
            let (l, r) = bank.render_next(1.0);
            assert!(l.is_finite() && r.is_finite());
        }
    }

    /// A malformed reel claiming 0 Hz would divide the epoch walker by
    /// zero and loop forever; the loader must reject it first.
    #[test]
    fn zero_rate_wav_is_rejected() {
        let n = 32usize;
        let mut d = Vec::new();
        d.extend_from_slice(b"RIFF");
        d.extend_from_slice(&(4 + 8 + 16 + 8 + n as u32 * 2).to_le_bytes());
        d.extend_from_slice(b"WAVEfmt ");
        d.extend_from_slice(&16u32.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes()); // PCM
        d.extend_from_slice(&1u16.to_le_bytes()); // mono
        d.extend_from_slice(&0u32.to_le_bytes()); // sample rate 0
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&2u16.to_le_bytes());
        d.extend_from_slice(&16u16.to_le_bytes());
        d.extend_from_slice(b"data");
        d.extend_from_slice(&(n as u32 * 2).to_le_bytes());
        d.extend_from_slice(&vec![0u8; n * 2]);
        let path = std::env::temp_dir().join("patina-zero-rate-test.wav");
        std::fs::write(&path, d).unwrap();
        assert!(load_wav_stereo(path.to_str().unwrap()).is_err());
    }

    /// Velocity and automation arrive unvalidated (a song may write
    /// `@NaN` or `pitch=NaN`). f32::clamp passes NaN straight through, so
    /// an unguarded write poisons the head's gain or read position for
    /// the life of the plugin — every later note mixes into NaN too.
    #[test]
    fn non_finite_input_cannot_poison_the_deck() {
        let mut bank = bank_with(SlotConfig {
            attack: 0.001,
            ..Default::default()
        });
        bank.note_on(0, 60, f32::NAN);
        for _ in 0..4800 {
            let (l, r) = bank.render_next(1.0);
            assert!(
                l.is_finite() && r.is_finite(),
                "NaN velocity poisoned the mix"
            );
        }

        let mut bank = bank_with(SlotConfig {
            attack: 0.001,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        bank.set_param(0, Param::SmpPitch, f32::NAN);
        bank.set_param(0, Param::SmpStart, f32::NAN);
        for _ in 0..4800 {
            let (l, r) = bank.render_next(1.0);
            assert!(
                l.is_finite() && r.is_finite(),
                "NaN automation poisoned the mix"
            );
        }
        // And a head that somehow already holds a non-finite transport
        // must die instead of sounding forever
        let mut bank = bank_with(SlotConfig {
            pitch_semis: f32::NAN,
            ..Default::default()
        });
        bank.note_on(0, 60, 1.0);
        for _ in 0..4800 {
            let (l, r) = bank.render_next(1.0);
            assert!(
                l.is_finite() && r.is_finite(),
                "NaN slot config poisoned the mix"
            );
        }
    }

    /// The deck's own "no silently clamped params" sweep. `song.rs`'s
    /// table-wide version cannot reach these: they need a loaded slot, so
    /// its `readback` skips them — which is exactly how `smp_pitch` sat at
    /// +-48 in both setters while the table told every host +-24 for as
    /// long as it did. Drive each param to both documented extremes and
    /// require the slot to hold them EXACTLY.
    #[test]
    fn every_sampler_param_reaches_its_documented_range() {
        let params = [
            Param::SmpPitch,
            Param::SmpStart,
            Param::SmpGain,
            Param::SmpPan,
            Param::SmpAttack,
            Param::SmpRelease,
            Param::SmpCutoff,
            Param::SmpRes,
            Param::SmpFormant,
            Param::SmpFormantKeep,
        ];
        let read = |cfg: &SlotConfig, p: Param| match p {
            Param::SmpPitch => cfg.pitch_semis,
            Param::SmpStart => cfg.scrub,
            Param::SmpGain => cfg.gain,
            Param::SmpPan => cfg.pan,
            Param::SmpAttack => cfg.attack,
            Param::SmpRelease => cfg.release,
            Param::SmpCutoff => cfg.cutoff,
            Param::SmpRes => cfg.res,
            Param::SmpFormant => cfg.formant_semis,
            Param::SmpFormantKeep => cfg.formant_keep,
            _ => unreachable!(),
        };
        for p in params {
            assert!(
                is_sampler_param(p),
                "{} is missing from the deck's claim list",
                p.name()
            );
            let (lo, hi, _) = p.range();
            for target in [lo, hi] {
                let mut bank = bank_with(SlotConfig::default());
                assert!(bank.set_param(0, p, target), "{} was not claimed", p.name());
                let got = read(&bank.slot_cfg(0).unwrap(), p);
                assert!(
                    (got - target).abs() <= target.abs() * 1e-6 + 1e-6,
                    "'{}' set to {} but the deck recorded {} — a stale clamp?",
                    p.name(),
                    target,
                    got
                );
            }
            // And past the ends it clamps TO the table, not past it
            let mut bank = bank_with(SlotConfig::default());
            let span = (hi - lo).abs() + 1.0;
            bank.set_param(0, p, hi + span);
            let got = read(&bank.slot_cfg(0).unwrap(), p);
            assert!(
                (got - hi).abs() < 1e-4,
                "'{}' overshot its top: {got}",
                p.name()
            );
            bank.set_param(0, p, lo - span);
            let got = read(&bank.slot_cfg(0).unwrap(), p);
            assert!(
                (got - lo).abs() < 1e-4,
                "'{}' undershot its floor: {got}",
                p.name()
            );
        }
        // The claim list holds nothing that is not a deck param, and
        // misses none that is
        for def in crate::song::PARAM_DEFS {
            assert_eq!(
                is_sampler_param(def.param),
                params.contains(&def.param),
                "'{}' is on the wrong side of is_sampler_param",
                def.name
            );
        }
    }

    /// A note bend on a sampler head: a 440 Hz reel played at its root
    /// and bent up an octave over 0.25 s ends up reading at 880 Hz, and
    /// holds there.
    #[test]
    fn a_bent_head_lands_an_octave_up() {
        let mut bank = bank_with(SlotConfig {
            root: 69,
            attack: 0.001,
            loop_pts: Some((0.1, 0.9)),
            ..Default::default()
        });
        bank.note_on(0, 69, 1.0);
        bank.bend_note(0, 69, 12.0, 0.25, 1.0);
        let _ = crossings(&mut bank, 12000); // the bend itself
        let up = crossings(&mut bank, 24000); // half a second after it
        assert!((up as i32 - 440).abs() <= 3, "bent up an octave: {up} crossings in 0.5 s");
        // another key's bend leaves this head alone
        let mut bank = bank_with(SlotConfig {
            root: 69,
            attack: 0.001,
            loop_pts: Some((0.1, 0.9)),
            ..Default::default()
        });
        bank.note_on(0, 69, 1.0);
        bank.bend_note(0, 70, 12.0, 0.25, 1.0);
        let _ = crossings(&mut bank, 12000);
        let same = crossings(&mut bank, 24000);
        assert!((same as i32 - 220).abs() <= 3, "unbent: {same} crossings in 0.5 s");
    }

    /// A 150 Hz pulse train ringing a two-pole resonator at `formant` Hz:
    /// the pitch lives in the pulse spacing, the throat in the ring.
    fn throat_reel(rate: usize, secs: f32, f0: usize, formant: f32) -> Arc<SampleData> {
        let n = (rate as f32 * secs) as usize;
        let mut x = vec![0.0f32; n];
        let period = rate / f0;
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        let w = std::f32::consts::TAU * formant / rate as f32;
        let rq = 0.995f32;
        for (i, s) in x.iter_mut().enumerate() {
            let imp = if i % period == 0 { 1.0 } else { 0.0 };
            let y = imp + 2.0 * rq * w.cos() * y1 - rq * rq * y2;
            y2 = y1;
            y1 = y;
            *s = y * 0.05;
        }
        Arc::new(SampleData {
            left: x.clone(),
            right: x,
            rate: rate as u32,
        })
    }

    /// f0 by autocorrelation over 70..500 Hz.
    fn f0_of(seg: &[f32], rate: f32) -> f32 {
        let mean = seg.iter().sum::<f32>() / seg.len() as f32;
        let (mut best, mut best_c) = (1usize, f32::MIN);
        for lag in (rate / 500.0) as usize..(rate / 60.0) as usize {
            let c: f32 = (0..seg.len() - lag)
                .map(|i| (seg[i] - mean) * (seg[i + lag] - mean))
                .sum();
            if c > best_c {
                best_c = c;
                best = lag;
            }
        }
        rate / best as f32
    }

    /// Where the throat rings: the harmonics of `seg`'s own f0 between
    /// `lo` and `hi` Hz, read at their exact frequencies (a fixed scan
    /// grid lands between the harmonics of a low voice), and the power
    /// centroid of the strongest and its two neighbours on each side.
    fn peak_of(seg: &[f32], rate: f32, lo: f32, hi: f32) -> f32 {
        let f0 = f0_of(seg, rate);
        let power = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, s) in seg.iter().enumerate() {
                let ph = std::f64::consts::TAU * f as f64 * i as f64 / rate as f64;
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
        let c: f64 = near.map(|j| p[j] * ks[j] as f64).sum::<f64>() / w;
        c as f32 * f0
    }

    /// Render `note` on a slot built from `cfg` over the throat reel for
    /// `secs`, left channel.
    fn throat_take(cfg: SlotConfig, note: u8, secs: f32) -> Vec<f32> {
        let rate = 48000usize;
        let mut bank = SamplerBank::new(rate as f32);
        bank.set_slot(
            0,
            SamplerSlot {
                data: throat_reel(rate, 1.2, 150, 1400.0),
                cfg,
            },
        );
        bank.note_on(0, note, 1.0);
        (0..(secs * rate as f32) as usize)
            .map(|_| bank.render_next(1.0).0)
            .collect()
    }

    /// The throat on a varispeed slot. Played an octave under its root,
    /// plain tape halves the pitch AND the formant (the monster voice);
    /// `formant` (keep 1) halves the pitch, keeps the 1400 Hz throat, and
    /// still takes the tape's time (the reel lasts twice as long).
    #[test]
    fn a_kept_throat_drops_the_pitch_not_the_formant() {
        let rate = 48000.0;
        let base = SlotConfig {
            root: 60,
            attack: 0.001,
            release: 0.01,
            ..Default::default()
        };
        let tape = throat_take(base, 48, 2.6);
        let kept = throat_take(
            SlotConfig {
                formant: true,
                formant_keep: 1.0,
                ..base
            },
            48,
            2.6,
        );
        for (name, out, formant) in [("tape", &tape, 700.0), ("kept", &kept, 1400.0)] {
            let seg = &out[24000..24000 + 8192];
            let f0 = f0_of(seg, rate);
            assert!((f0 / 75.0).log2().abs() < 0.05, "{name}: f0 {f0:.1}, want 75");
            let peak = peak_of(seg, rate, 400.0, 2400.0);
            assert!((peak / formant).log2().abs() < 0.15, "{name}: formant {peak:.0}, want {formant}");
            // the tape's time: 1.2 s of reel takes 2.4 s an octave down
            let late = &out[(2.2 * rate) as usize..(2.3 * rate) as usize];
            let rms = (late.iter().map(|s| s * s).sum::<f32>() / late.len() as f32).sqrt();
            assert!(rms > 1e-3, "{name}: the slowed reel should still sound at 2.2 s: {rms}");
        }
    }

    /// smp_formant moves the throat alone: on a psola slot at the root,
    /// +12 puts the 1400 Hz ring at 2800 Hz and leaves 150 Hz alone; -7
    /// on a kept varispeed slot played a fifth up holds the pitch up and
    /// lowers the throat.
    #[test]
    fn smp_formant_moves_the_throat_not_the_pitch() {
        let rate = 48000.0;
        let psola = SlotConfig {
            root: 60,
            psola: true,
            formant_semis: 12.0,
            attack: 0.001,
            ..Default::default()
        };
        let out = throat_take(psola, 60, 0.8);
        let seg = &out[12000..12000 + 8192];
        assert!((f0_of(seg, rate) / 150.0).log2().abs() < 0.05);
        let peak = peak_of(seg, rate, 1500.0, 4000.0);
        assert!((peak / 2800.0).log2().abs() < 0.12, "+12: formant {peak:.0}");
        let kept_down = SlotConfig {
            root: 60,
            formant: true,
            formant_keep: 1.0,
            attack: 0.001,
            ..Default::default()
        };
        let mut bank = SamplerBank::new(rate);
        bank.set_slot(
            0,
            SamplerSlot {
                data: throat_reel(48000, 1.2, 150, 1400.0),
                cfg: kept_down,
            },
        );
        assert!(bank.set_param(0, Param::SmpFormant, -7.0));
        bank.note_on(0, 67, 1.0);
        let out: Vec<f32> = (0..30000).map(|_| bank.render_next(1.0).0).collect();
        let seg = &out[12000..12000 + 8192];
        let f0 = f0_of(seg, rate);
        assert!((f0 / 224.7).log2().abs() < 0.05, "a fifth up: {f0:.1}");
        let peak = peak_of(seg, rate, 500.0, 2400.0);
        let want = 1400.0 * (-7.0f32 / 12.0).exp2();
        assert!((peak / want).log2().abs() < 0.15, "-7: formant {peak:.0}, want {want:.0}");
    }

    /// A formant head plays reverse and loops like a tape head: reversed,
    /// a reel that decays plays as a swell; looped, a short reel sustains.
    #[test]
    fn a_formant_head_reverses_and_loops() {
        let rate = 48000usize;
        let n = rate; // one second, decaying
        let base = throat_reel(rate, 1.0, 150, 1000.0);
        let x: Vec<f32> = base
            .left
            .iter()
            .enumerate()
            .map(|(i, s)| s * (-3.0 * i as f32 / n as f32).exp())
            .collect();
        let data = Arc::new(SampleData {
            left: x.clone(),
            right: x,
            rate: rate as u32,
        });
        let take = |cfg: SlotConfig, secs: f32| -> Vec<f32> {
            let mut bank = SamplerBank::new(rate as f32);
            bank.set_slot(0, SamplerSlot { data: data.clone(), cfg });
            bank.note_on(0, 60, 1.0);
            (0..(secs * rate as f32) as usize)
                .map(|_| bank.render_next(1.0).0)
                .collect()
        };
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let cfg = SlotConfig {
            root: 60,
            formant: true,
            formant_keep: 1.0,
            attack: 0.001,
            ..Default::default()
        };
        let back = take(SlotConfig { reverse: true, ..cfg }, 1.0);
        let (early, late) = (rms(&back[2400..12000]), rms(&back[36000..45600]));
        assert!(late > 4.0 * early, "reversed decay must swell: {early} then {late}");
        let looped = take(
            SlotConfig {
                loop_pts: Some((0.1, 0.3)),
                ..cfg
            },
            2.0,
        );
        let tail = rms(&looped[84000..93600]);
        assert!(tail > 1e-3, "a looped formant head must sustain: {tail}");
        // and with no loop it lifts off the reel when the tape runs out
        let once = take(cfg, 1.31);
        assert!(rms(&once[52800..62400]) < 1e-6, "out of tape must go quiet");
    }

    #[test]
    fn channel_mapping() {
        assert_eq!(slot_for_channel(SAMPLER_CHANNEL_BASE), Some(0));
        assert_eq!(slot_for_channel(SAMPLER_CHANNEL_BASE + 31), Some(31));
        assert_eq!(slot_for_channel(crate::vox::VOX_CHANNEL), None);
        assert_eq!(slot_for_channel(crate::drums::DRUM_CHANNEL), None);
        assert_eq!(slot_for_channel(0), None);
        // The block sits strictly below the voice box
        assert!(SAMPLER_CHANNEL_BASE + MAX_SLOTS as u16 <= crate::vox::VOX_CHANNEL);
    }

    #[test]
    fn psola_shifts_pitch_but_not_formant_or_duration() {
        // a 150 Hz pulse train ringing a 1400 Hz one-pole resonator:
        // pitch lives in the pulse spacing, the formant in the ring
        let rate = 48000usize;
        let dur = 0.6f32;
        let n = (rate as f32 * dur) as usize;
        let mut x = vec![0.0f32; n];
        let period = rate / 150;
        let mut ring = 0.0f32;
        let mut ring2 = 0.0f32;
        let w = std::f32::consts::TAU * 1400.0 / rate as f32;
        let rq = 0.995f32;
        for i in 0..n {
            let imp = if i % period == 0 { 1.0 } else { 0.0 };
            let y = imp + 2.0 * rq * w.cos() * ring - rq * rq * ring2;
            ring2 = ring;
            ring = y;
            x[i] = y * 0.05;
        }
        let data = std::sync::Arc::new(SampleData {
            left: x.clone(),
            right: x,
            rate: rate as u32,
        });
        let mut cfg = SlotConfig::default();
        cfg.root = 60;
        cfg.psola = true;
        cfg.attack = 0.001;
        cfg.release = 0.01;
        let mut bank = SamplerBank::new(rate as f32);
        bank.set_slot(0, SamplerSlot { data, cfg });
        bank.note_on(0, 67, 1.0); // +7 st
        let mut out = Vec::with_capacity(n + rate / 2);
        for _ in 0..(n + rate / 4) {
            let (l, _r) = bank.render_next(1.0);
            out.push(l);
        }
        // duration: energy must persist to ~90% of natural length
        let tail = &out[(n as f32 * 0.85) as usize..(n as f32 * 0.95) as usize];
        let tail_rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(
            tail_rms > 1e-4,
            "psola must preserve duration, tail rms {tail_rms}"
        );
        // pitch: autocorrelation over the middle
        let seg = &out[rate / 5..rate / 5 + 4096];
        let mean = seg.iter().sum::<f32>() / seg.len() as f32;
        let mut best = 0usize;
        let mut best_c = 0.0f32;
        for lag in (rate / 400)..(rate / 90) {
            let mut c = 0.0f32;
            for i in 0..(seg.len() - lag) {
                c += (seg[i] - mean) * (seg[i + lag] - mean);
            }
            if c > best_c {
                best_c = c;
                best = lag;
            }
        }
        let f0 = rate as f32 / best as f32;
        let target = 150.0 * (7.0f32 / 12.0).exp2();
        assert!(
            (f0 / target).log2().abs() < 0.12,
            "psola pitch: got {f0:.1} Hz, want ~{target:.1}"
        );
        // formant: spectral peak in 900..2200 must stay near 1400 Hz
        let m = 8192.min(seg.len());
        let mut best_f = 0.0f32;
        let mut best_e = 0.0f32;
        let mut f = 900.0f32;
        while f < 2200.0 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, s) in seg[..m].iter().enumerate() {
                let ph = std::f32::consts::TAU * f * i as f32 / rate as f32;
                re += s * ph.cos();
                im += s * ph.sin();
            }
            let e = re * re + im * im;
            if e > best_e {
                best_e = e;
                best_f = f;
            }
            f += 25.0;
        }
        assert!(
            (best_f - 1400.0).abs() < 220.0,
            "psola must hold the formant: peak at {best_f:.0} Hz, want ~1400"
        );
    }

    fn hit(slice: u16) -> SliceHit {
        SliceHit {
            slice,
            note: slice as u8,
            velocity: 1.0,
            reverse: false,
            semis: 0.0,
            gain: 1.0,
            pan: 0.0,
        }
    }

    /// Render a head until the deck falls silent (or `max` samples): the
    /// left channel.
    fn take_all(bank: &mut SamplerBank, max: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for _ in 0..max {
            out.push(bank.render_next(1.0).0);
            if !bank.any_active() {
                break;
            }
        }
        out
    }

    /// A slice pick plays its slice: on a reel of four steps of level, pick
    /// 2 holds the third step's level, and `r` plays a ramp backwards.
    #[test]
    fn a_slice_pick_plays_its_slice() {
        let levels = [0.1f32, 0.2, 0.3, 0.4];
        let n = 48000;
        let steps: Vec<f32> = (0..n).map(|i| levels[i * 4 / n]).collect();
        let mut bank = SamplerBank::new(48000.0);
        let cfg = SlotConfig { slices: 4, attack: 0.001, ..Default::default() };
        bank.set_slot(0, SamplerSlot {
            data: Arc::new(SampleData { left: steps.clone(), right: steps, rate: 48000 }),
            cfg,
        });
        let mut level = |slice: u16| {
            bank.slice_on(0, &hit(slice));
            let out = take_all(&mut bank, 20000);
            out[2000..8000].iter().sum::<f32>() / 6000.0
        };
        let (a, c) = (level(0), level(2));
        assert!((c / a - 3.0).abs() < 0.01, "slice 2 / slice 0 = {}", c / a);
        // a ramp, reversed: falling where the forward pick rises
        let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let mut bank = SamplerBank::new(48000.0);
        bank.set_slot(0, SamplerSlot {
            data: Arc::new(SampleData { left: ramp.clone(), right: ramp, rate: 48000 }),
            cfg,
        });
        bank.slice_on(0, &SliceHit { reverse: true, ..hit(1) });
        let out = take_all(&mut bank, 20000);
        assert!(out[1000] > out[6000] && out[6000] > out[11000], "{} {} {}", out[1000], out[6000], out[11000]);
        // slice 1 of the ramp spans 0.25..0.5: reversed it starts at 0.5,
        // so 1000 samples in it reads 0.5 - 1000/48000
        let g = out[1000] / (1.0 * 0.8 * PROGRAM_V);
        assert!((g - (0.5 - 1000.0 / 48000.0)).abs() < 0.002, "{g}");
    }

    /// `+12` by resample is an octave up in half the time; with `stretch`
    /// it is an octave up in the slice's own time; `g-6` halves the level
    /// and `p1` pans hard right.
    #[test]
    fn picks_transpose_by_resample_or_stretch() {
        let run = |stretch: bool, h: SliceHit| {
            let mut bank = SamplerBank::new(48000.0);
            bank.set_slot(0, SamplerSlot {
                data: sine_reel(48000, 1.0, 220.0),
                cfg: SlotConfig { slices: 2, attack: 0.001, stretch, ..Default::default() },
            });
            bank.slice_on(0, &h);
            let mut l = Vec::new();
            let mut r = Vec::new();
            for _ in 0..40000 {
                let (a, b) = bank.render_next(1.0);
                l.push(a);
                r.push(b);
                if !bank.any_active() {
                    break;
                }
            }
            (l, r)
        };
        let hz = |x: &[f32]| {
            let w = &x[2400..9600];
            w.windows(2).filter(|p| p[0] <= 0.0 && p[1] > 0.0).count() as f32 / 0.15
        };
        // the slice is half a second
        let (plain, _) = run(false, hit(0));
        assert!((hz(&plain) - 220.0).abs() < 10.0, "{}", hz(&plain));
        assert!((plain.len() as i32 - 24000).abs() < 400, "{}", plain.len());
        let (up, _) = run(false, SliceHit { semis: 12.0, ..hit(0) });
        assert!((hz(&up) - 440.0).abs() < 15.0, "{}", hz(&up));
        assert!((up.len() as i32 - 12000).abs() < 400, "resampled up is half as long: {}", up.len());
        for (semis, want) in [(12.0f32, 440.0f32), (-12.0, 110.0), (7.0, 329.6)] {
            let (st, _) = run(true, SliceHit { semis, ..hit(0) });
            assert!((hz(&st) - want).abs() < 0.05 * want, "stretch {semis}: {} Hz", hz(&st));
            assert!(
                (st.len() as i32 - 24000).abs() < 2400,
                "stretched {semis} keeps the slice's length: {}",
                st.len()
            );
            // and its level holds steady through the grains (no comb dips)
            let rms = |a: usize| (st[a..a + 2400].iter().map(|v| v * v).sum::<f32>() / 2400.0).sqrt();
            let (lo, hi) = (2400..18000)
                .step_by(2400)
                .map(rms)
                .fold((f32::MAX, 0.0f32), |(lo, hi), v| (lo.min(v), hi.max(v)));
            assert!(hi / lo < 1.5, "stretch {semis}: level swings {lo}..{hi}");
        }
        let rms = |x: &[f32]| (x[2400..9600].iter().map(|v| v * v).sum::<f32>() / 7200.0).sqrt();
        let (quiet, _) = run(false, SliceHit { gain: 0.5, ..hit(0) });
        assert!((rms(&quiet) / rms(&plain) - 0.5).abs() < 0.01);
        let (l, r) = run(false, SliceHit { pan: 1.0, ..hit(0) });
        assert!(rms(&l) < 1e-4 && rms(&r) > 0.1, "{} {}", rms(&l), rms(&r));
    }
}
