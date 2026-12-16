use crate::buscomp::BusComp;
use crate::chorus::{Chorus, ChorusMode};
use crate::drums::{kit_for_channel, DrumMachine, DrumVoice, DRUM_CHANNEL};
use crate::fuzz::Fuzz;
use crate::lfo::Lfo;
use crate::noise::NoiseSource;
use crate::oscillator::{CircuitModel, Waveform, PROGRAM_V};
use crate::reverb::Reverb;
use crate::sampler::{slot_for_channel, SamplerBank, SamplerSlot};
use crate::song::Param;
use crate::spring::SpringReverb;
use crate::echo::Echo;
use crate::substrate::{SlewLimiter, Substrate, SubstrateState};
use crate::tape::Tape;
use crate::voice::Voice;
use crate::vox::{Boundary, LyricPhone, VoxBox, VOX_CHANNEL};
use std::collections::{HashMap, VecDeque};
use std::cell::UnsafeCell;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Capacitive trace-to-trace coupling between adjacent voice cards. The
/// coupling differentiates (it is a capacitor), so the bleed is presence-
/// tilted; this coefficient puts it around -64 dB.
const CROSSTALK: f32 = 0.0008;

/// Samples kept for the UI oscilloscope display.
pub(crate) const SCOPE_LEN: usize = 2048;

/// Canonical values of every automatable parameter, updated by the setters
/// below. The UI reads this each frame so sliders follow song automation,
/// and song automation and slider moves stay in sync.
#[derive(Clone, Copy)]
pub struct ParamValues {
    pub volume: f32,
    /// Post-effects output trim. Unlike volume, this also closes the
    /// reverb, chorus, and tape returns for a decisive arrangement stop.
    pub output: f32,
    pub width: f32,
    pub waveform: Waveform,
    pub detune: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub drive: f32,
    pub saturation: f32,
    pub hpf_cutoff: f32,
    pub fuzz: f32,
    pub noise: f32,
    pub spring: f32,
    pub glide: f32, // portamento time in seconds, 0 = off
    /// Channel-local pitch shift in semitones. Giving each chord voice its
    /// own track allows independent glides to exact destination notes.
    pub pitch_shift: f32,
    pub sub: f32, // sub-oscillator level, 0..1
    // The three-oscillator voice: osc 1 is the reference; 2 and 3 have
    // their own waveform, interval (semitones), and mix level
    pub osc2_wave: Waveform,
    pub osc2_pitch: f32,
    pub osc2_level: f32,
    pub osc3_wave: Waveform,
    pub osc3_pitch: f32,
    pub osc3_level: f32,
    pub circuit: CircuitModel,
    pub key_track: f32,
    pub osc_fm: f32,
    pub sync: bool,
    pub ring: f32,
    pub pulse_width: f32,
    /// Oscillator 1's source mixer [saw, pulse, tri, sine]; all zero =
    /// classic waveform selector mode.
    pub mix_saw: f32,
    pub mix_pulse: f32,
    pub mix_tri: f32,
    pub mix_sine: f32,
    pub lfo_rate: f32,
    pub lfo_shape: f32,
    pub lfo_pitch: f32,  // vibrato depth in cents
    pub lfo_filter: f32, // cutoff modulation in octaves
    pub lfo_pwm: f32,    // pulse-width swing, 0..0.45
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub filter_env_amount: f32,
    pub filter_attack: f32,
    pub filter_decay: f32,
    pub filter_sustain: f32,
    pub filter_release: f32,
    /// Velocity sensitivity: how far a soft strike drops the VCA (0..1)
    /// and how many octaves the velocity swing moves the cutoff.
    pub vel_amp: f32,
    pub vel_filter: f32,
    /// Mono voice mode (SH-101 assigner): the channel owns one card
    /// stack, and overlapping notes slur on it without re-striking.
    pub mono: bool,
    pub reverb_decay: f32,
    pub reverb_wet: f32,
    pub reverb_tone: f32,
    pub reverb_pre: f32,
    /// The reverb's input low cut, Hz (`reverb::LOW_CUT_OFF` = out).
    pub reverb_lowcut: f32,
    /// The echo (echo.rs): insert level, time (s), feedback, loop
    /// lowpass (Hz), ping-pong crossfeed.
    pub echo: f32,
    pub echo_time: f32,
    pub echo_feedback: f32,
    pub echo_tone: f32,
    pub echo_pingpong: f32,
    pub unison: f32,
    pub unison_detune: f32,
    /// How far the voice cards fan out across the stereo field, 0..1.
    pub spread: f32,
    /// How notes find their place in the field: 0 = the rotating assigner
    /// (`stereo_position`, successive notes), 1 = the fan (`fan_position`,
    /// each held note on the lowest free slot of a center-out fan).
    pub spread_mode: f32,
    /// On a fan track, the slot its first note takes: a part that plays
    /// on a higher group of the fan's cards (a split's upper part).
    pub spread_card: f32,
    pub chorus_mode: ChorusMode,
    /// Keyboard register the UI should sit at; patches set it so a bass
    /// preset arrives with the keys already down where it lives.
    pub ui_octave: f32,
    pub chorus_rate: f32,
    pub chorus_depth: f32,
    pub chorus_hiss: f32,
    pub tape_wow: f32,
    pub tape_flutter: f32,
    pub tape_drive: f32,
    pub tape_age: f32,
    // The mix-bus compressor (buscomp.rs). Switches hold their position
    // index: comp_in 0/1; comp_attack 0..5 = 0.1..30 ms; comp_release
    // 0..3 = 0.1..1.2 s, 4 = AUTO. comp_ratio is the ratio itself, N:1
    // (1..20; the panel's switch sits on 2, 4 and 10).
    pub comp_in: f32,
    /// dBFS peak.
    pub comp_threshold: f32,
    pub comp_ratio: f32,
    pub comp_attack: f32,
    pub comp_release: f32,
    /// dB.
    pub comp_makeup: f32,
    /// 0 = the dry bus, 1 = the compressor alone.
    pub comp_mix: f32,
    /// Sidechain high-pass corner, Hz (20 = the card's own coupling).
    pub comp_sc_hpf: f32,
    // The rhythm section's panel (all 0..1 knob rotations)
    pub bd_level: f32,
    pub bd_tune: f32,
    pub bd_attack: f32,
    pub bd_decay: f32,
    pub bd_sweep: f32,
    pub bd_sweep_time: f32,
    pub bd_sweep_curve: f32,
    pub bd_drive: f32,
    pub sd_level: f32,
    pub sd_tune: f32,
    pub sd_tone: f32,
    pub sd_snappy: f32,
    pub sd_decay: f32,
    pub rs_level: f32,
    pub rs_tune: f32,
    pub cp_level: f32,
    pub cp_decay: f32,
    pub hh_level: f32,
    pub hh_tune: f32,
    pub hh_metal: f32,
    pub ch_decay: f32,
    pub oh_decay: f32,
    pub dr_drive: f32,
    pub dr_tone: f32,
    // The voice box's panel (bus-level, like the effects)
    pub vox_level: f32,
    pub vox_dry: f32,
    pub vox_breath: f32,
    pub vox_vibrato: f32,
    /// 0 = TalkBox voicing, 1 = full-range vocoder.
    pub vox_mode: f32,
    /// Talker circuit: 0 = '97 caricature voicing, 1 = legible.
    pub vox_clarity: f32,
    /// How much the voice performs its own pitch prosody (accents,
    /// declination, final falls). Low for singing, high for speech.
    pub vox_intonation: f32,
    // The kick-bass voice: a pitch envelope on every gate (semitones the
    // note starts from its own pitch, seconds to land, curve -1..1), key
    // sync (0/1), and the drive stage before the ladder (dB, 0 = out;
    // curve 0 tanh / 1 clip / 2 fold) — see voice.rs and shaper.rs
    pub pitch_env: f32,
    pub pitch_env_time: f32,
    pub pitch_env_curve: f32,
    pub key_sync: f32,
    pub shaper: f32,
    pub shaper_mode: f32,
    // Walls and risers (sources.rs): the supersaw bank on oscillator 1
    // (crossfade, detune, side-saw mix) and the card's own noise
    // oscillator (level, filter cutoff Hz, resonance, mode 0 LP / 1 BP /
    // 2 HP)
    pub supersaw: f32,
    /// Oscillator 1's mixer level (1 = as every patch was voiced).
    pub osc1_level: f32,
    pub supersaw_detune: f32,
    pub supersaw_mix: f32,
    pub noise_osc: f32,
    pub noise_cutoff: f32,
    pub noise_res: f32,
    pub noise_mode: f32,
    /// The shape of a note bend (`C4:2>G3`), -1..1: 0 a straight line in
    /// pitch, + moves early, - holds and falls late.
    pub bend_curve: f32,
}

impl ParamValues {
    /// The song-channel base: a genuinely BASIC voice, unlike the live
    /// panel's musical default (which arrives with two extra sawtooths at
    /// 0.72, detune, and the saturation stage engaged). A patch file
    /// describes its sound against silence-plus-one-oscillator, so what
    /// you write is what you hear — nothing inherited "on it".
    pub fn neutral() -> Self {
        Self {
            osc2_level: 0.0,
            osc3_level: 0.0,
            detune: 0.0,
            sub: 0.0,
            key_track: 0.0,
            saturation: 0.0,
            drive: 1.0,
            cutoff: 18000.0,
            resonance: 0.0,
            filter_env_amount: 0.0,
            attack: 0.01,
            decay: 0.2,
            sustain: 0.8,
            release: 0.3,
            ..Self::default()
        }
    }

    /// The panel position of one 909 knob; None for anything else.
    pub(crate) fn drum_knob_mut(&mut self, param: Param) -> Option<&mut f32> {
        Some(match param {
            Param::BdLevel => &mut self.bd_level,
            Param::BdTune => &mut self.bd_tune,
            Param::BdAttack => &mut self.bd_attack,
            Param::BdDecay => &mut self.bd_decay,
            Param::BdSweep => &mut self.bd_sweep,
            Param::BdSweepTime => &mut self.bd_sweep_time,
            Param::BdSweepCurve => &mut self.bd_sweep_curve,
            Param::BdDrive => &mut self.bd_drive,
            Param::SdLevel => &mut self.sd_level,
            Param::SdTune => &mut self.sd_tune,
            Param::SdTone => &mut self.sd_tone,
            Param::SdSnappy => &mut self.sd_snappy,
            Param::SdDecay => &mut self.sd_decay,
            Param::RsLevel => &mut self.rs_level,
            Param::RsTune => &mut self.rs_tune,
            Param::CpLevel => &mut self.cp_level,
            Param::CpDecay => &mut self.cp_decay,
            Param::HhLevel => &mut self.hh_level,
            Param::HhTune => &mut self.hh_tune,
            Param::HhMetal => &mut self.hh_metal,
            Param::ChDecay => &mut self.ch_decay,
            Param::OhDecay => &mut self.oh_decay,
            Param::DrumDrive => &mut self.dr_drive,
            Param::DrumTone => &mut self.dr_tone,
            _ => return None,
        })
    }
}

impl Default for ParamValues {
    fn default() -> Self {
        Self {
            volume: 0.5,
            output: 1.0,
            width: 1.0,
            waveform: Waveform::Sawtooth,
            detune: 7.0,
            cutoff: 15000.0,
            resonance: 0.0,
            drive: 1.0,
            saturation: 1.0,
            hpf_cutoff: 16.0,
            fuzz: 0.0,
            noise: 0.0,
            spring: 0.0,
            glide: 0.0,
            pitch_shift: 0.0,
            sub: 0.0,
            osc2_wave: Waveform::Sawtooth,
            osc2_pitch: 0.0,
            osc2_level: 0.72,
            osc3_wave: Waveform::Sawtooth,
            osc3_pitch: 0.0,
            osc3_level: 0.72,
            circuit: CircuitModel::Moog,
            key_track: 0.4,
            osc_fm: 0.0,
            sync: false,
            ring: 0.0,
            pulse_width: 0.5,
            mix_saw: 0.0,
            mix_pulse: 0.0,
            mix_tri: 0.0,
            mix_sine: 0.0,
            lfo_rate: 1.0,
            lfo_shape: 0.5,
            lfo_pitch: 0.0,
            lfo_filter: 0.0,
            lfo_pwm: 0.0,
            attack: 0.1,
            decay: 0.1,
            sustain: 0.7,
            release: 0.2,
            filter_env_amount: 0.0,
            filter_attack: 0.005,
            filter_decay: 0.3,
            filter_sustain: 0.0,
            filter_release: 0.3,
            vel_amp: crate::voice::VEL_AMP,
            vel_filter: crate::voice::VEL_TRACK,
            mono: false,
            reverb_decay: 0.5,
            reverb_wet: 0.5,
            reverb_tone: 5500.0,
            reverb_pre: 0.012,
            reverb_lowcut: crate::reverb::LOW_CUT_OFF,
            echo: 0.0,
            echo_time: 0.5,
            echo_feedback: 0.35,
            echo_tone: 3000.0,
            echo_pingpong: 0.0,
            unison: 1.0,
            unison_detune: 12.0,
            spread: 0.0,
            spread_mode: 0.0,
            spread_card: 0.0,
            chorus_mode: ChorusMode::Off,
            ui_octave: 4.0,
            chorus_rate: 0.5,
            chorus_depth: 0.3,
            chorus_hiss: 1.0,
            tape_wow: 0.0,
            tape_flutter: 0.0,
            tape_drive: 0.0,
            tape_age: 0.0,
            // Out of the path; the rest is where the unit is usually left
            // on a mix bus (4:1, 10 ms, AUTO), ready for the IN switch
            comp_in: 0.0,
            comp_threshold: -20.0,
            comp_ratio: 4.0,
            comp_attack: 4.0,
            comp_release: 4.0,
            comp_makeup: 0.0,
            comp_mix: 1.0,
            comp_sc_hpf: 20.0,
            // 909 panel at rest: levels up, character knobs at the
            // factory-fresh center detents
            bd_level: 0.8,
            bd_tune: 0.35,
            bd_attack: 0.5,
            bd_decay: 0.45,
            bd_sweep: 0.5,
            bd_sweep_time: 0.0,
            bd_sweep_curve: 0.0,
            bd_drive: 0.25,
            sd_level: 0.75,
            sd_tune: 0.4,
            sd_tone: 0.5,
            sd_snappy: 0.6,
            sd_decay: 0.5,
            rs_level: 0.7,
            rs_tune: 0.5,
            cp_level: 0.75,
            cp_decay: 0.5,
            hh_level: 0.7,
            hh_tune: 0.5,
            hh_metal: 0.65,
            ch_decay: 0.35,
            oh_decay: 0.5,
            dr_drive: 0.0,
            dr_tone: 1.0,
            vox_level: 0.8,
            vox_dry: 0.0,
            vox_breath: 0.12,
            vox_vibrato: 0.25,
            vox_mode: 0.0,
            vox_clarity: 0.0,
            vox_intonation: 0.12,
            pitch_env: 0.0,
            pitch_env_time: 0.1,
            pitch_env_curve: 0.5,
            key_sync: 0.0,
            shaper: 0.0,
            shaper_mode: 0.0,
            supersaw: 0.0,
            osc1_level: 1.0,
            supersaw_detune: 0.4,
            supersaw_mix: 0.6,
            noise_osc: 0.0,
            noise_cutoff: 20000.0,
            noise_res: 0.0,
            noise_mode: 0.0,
            bend_curve: 0.0,
        }
    }
}

/// Where the `age`-th note sits in the stereo field, -1..+1, before
/// `spread` scales it.
///
/// A polysynth with a pan pot on every voice card (the Oberheim SEM
/// polys, the OB-X) and a rotating assigner puts successive notes on
/// successive cards, so a chord fans out across the field while any one
/// note stays where it was struck. Modelled here as the golden-ratio
/// sequence: any few consecutive notes are spread evenly across the field
/// and balance about the center, however many cards are busy, and a held
/// note never moves. The assigner itself stays idle-first, so turning
/// the spread up changes where notes sit and nothing else.
pub fn stereo_position(age: u64) -> f32 {
    const PHI_FRAC: f64 = 0.618_033_988_749_894_8;
    ((age as f64 * PHI_FRAC).fract() * 2.0 - 1.0) as f32
}

/// The other common way a polysynth's card pans are set: a fan out from
/// the center. Slot 0 sits in the middle, then each pair steps a quarter
/// of the way out, right then left (1 and 2 at a quarter, 3 and 4 at a
/// half, ... 7 at the edge, further slots on the edges). With an
/// assigner that gives each new note the lowest free slot, a chord struck
/// low to high fans out from its bass, its upper voices widest, and every
/// chord voiced alike lands alike.
pub fn fan_position(slot: u32) -> f32 {
    if slot == 0 {
        return 0.0;
    }
    let step = (slot.div_ceil(2) as f32 / 4.0).min(1.0);
    if slot % 2 == 1 {
        step
    } else {
        -step
    }
}

/// The output bus's DC blocker corner. It strips DC and leaves every
/// note's fundamental: the analog cards' 34.5 Hz output coupling
/// (`DC_BLOCK_HZ`), used here before, took 3 dB off a 35 Hz bass note and
/// 4.4 dB off A0 in every mix, on top of whatever the cards already did.
const OUTPUT_DC_HZ: f32 = 10.0;

/// One-pole high-pass at `OUTPUT_DC_HZ` that strips DC offset from the
/// output bus, ahead of the master's gain stages.
struct DcBlocker {
    x1: f32,
    y1: f32,
    pole: f32,
}

impl DcBlocker {
    fn new(sample_rate: f32) -> Self {
        Self {
            x1: 0.0,
            y1: 0.0,
            pole: crate::smoothing::dc_blocker_pole(OUTPUT_DC_HZ, sample_rate),
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = crate::smoothing::flush(x - self.x1 + self.pole * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Channel ids are small integers from the song parser, looked up for
/// every voice on every sample (strip, LFO, patch). SipHash — built to
/// resist adversarial keys — cost ~4% of a whole render doing it; a
/// golden-ratio multiply spreads the id across the hash bits the table
/// uses, and makes iteration order deterministic run to run.
#[derive(Default)]
pub struct ChannelHasher(u64);

impl Hasher for ChannelHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_u16(&mut self, n: u16) {
        self.0 = (self.0 ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// A map keyed by channel id.
pub type ChannelMap<V> = HashMap<u16, V, BuildHasherDefault<ChannelHasher>>;

/// One track's mixer strip, in signal order: the inserts (EQ, then the
/// drive stage), the fader (`gain`, times the duck and the volume
/// shaper), the strip compressor, `pan`, and the sends into the spring,
/// echo, reverb and chorus. `duck` is the sidechain: a key trigger (every
/// kick, or the notes of the track named by `duck_from=`) runs the
/// envelope through attack, hold and release, and the strip's gain dips
/// by `duck * env`.
#[derive(Clone)]
pub struct ChannelMix {
    pub gain: f32,
    pub pan: f32,
    pub rev_send: f32,
    pub spr_send: f32,
    pub cho_send: f32,
    pub echo_send: f32,
    /// The send into the granular send engine (`gran_send=`).
    pub gran_send: f32,
    pub duck: f32,
    duck_decay: f32,
    cur_gain: f32,
    cur_pan: f32,
    duck_env: f32,
    /// No note has played on this channel yet. While that holds, a fader
    /// or pan move lands where it is set instead of gliding there from
    /// unity: the de-zipper is for moves under sound, and gliding from 1
    /// let a kit track's first hit (`gain=0.2`, or `gain=0` meant to mute
    /// it) through at full level. A strip first set after its channel has
    /// played still glides from unity, where the channel stood.
    fresh: bool,
    /// Per-sample rise of the duck envelope (0 = it snaps to full, the
    /// kick duck's original behavior).
    duck_attack_step: f32,
    /// Samples the envelope holds at full before it releases.
    duck_hold: u32,
    duck_hold_left: u32,
    duck_stage: DuckStage,
    /// What keys the duck: None = every kit's kick.
    duck_key: Option<DuckKey>,
    /// `duck_at=` hits key it (the song's DuckHit events), so the kick
    /// does not unless `duck_from=` asks.
    duck_listed: bool,
    /// `duck_from=TRACK.onset`: the transient detector on that channel's
    /// raw output (read from its tap, one sample late).
    duck_onset: Option<Box<crate::inserts::OnsetDetector>>,
    /// The strip's own compressor (`comp=`), out when None.
    comp: Option<Box<crate::buscomp::BusComp>>,
    /// Its threshold (0 = out) and any knob a song has turned on it.
    comp_threshold: f32,
    comp_knobs: StripCompKnobs,
    eq: Option<Box<crate::inserts::Eq3>>,
    dist: Option<Box<crate::inserts::Dist>>,
    filter: Option<Box<crate::inserts::StripFilter>>,
    /// The tempo-synced volume shaper (`shape=`) and its smoothed gain.
    shaper: Option<Box<(crate::inserts::Shaper, f32)>>,
    shape_depth: f32,
    shape_k: f32,
    /// This sample's voice cards on the channel, summed: a strip with a
    /// stateful insert processes the channel's mix once a sample (see
    /// `ChannelMix::stateful`), and `voice_fed` marks it a voice channel
    /// so it runs on through silence and lets its tails ring out.
    voice_sum: (f32, f32),
    voice_fed: bool,
    /// The glitch insert (glitch.rs: beat repeat, reverse, tape stop),
    /// first on the strip; None until a song touches it.
    glitch: Option<Box<crate::glitch::Glitch>>,
    /// Cross-track routing (xmod.rs): the tap this strip lends, and the
    /// FM, filter FM, ring and feed its own routes bring it. None unless
    /// a route touches the strip.
    xmod: Option<Box<crate::xmod::StripXmod>>,
    /// The granular engine (granular.rs), after the glitch insert.
    gran: Option<Box<crate::granular::Granular>>,
    /// The spectral inserts (spectral_fx.rs), after the grains, and the
    /// morph source's sound this sample (see `VoiceManager::taps`).
    spec: Option<Box<crate::spectral_fx::SpectralFx>>,
    side: (f32, f32),
    /// Binaural placement (binaural.rs), in place of the pan.
    bin: Option<Box<crate::binaural::Binaural>>,
    /// The body the track sounds inside (`body=glass`), if any.
    body: Option<Box<crate::body::Body>>,
    /// The stereo image (`stereo=`), before the pan; out until set.
    image: Option<Box<crate::inserts::Imager>>,
    /// Runs through silence like a strip with a ringing insert, for an
    /// engine that stands in for the desk (`hold_strip_open`).
    held_open: bool,
}

/// The duck envelope's stage. Release is where it rests (decaying toward
/// 0); a trigger with no attack and no hold snaps to full and releases
/// from the very next sample, exactly the original kick duck.
#[derive(Clone, Copy, PartialEq)]
enum DuckStage {
    Attack,
    Hold,
    Release,
}

/// A track that lost sound to the voice cap: a new note found every voice
/// card (or every tape head) sounding and took one (see
/// `VoiceManager::voice_steals`). Recorded per track whose sound was cut.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceSteal {
    /// The channel whose card (or head) was taken.
    pub victim: u16,
    /// A tape-deck head (the deck's heads are shared by every sample
    /// track) rather than a voice card.
    pub head: bool,
    /// The first time a held note was cut, and the first time a release
    /// tail was: (seconds into the render, the channel that took it).
    pub first_held: Option<(f64, u16)>,
    pub first_tail: Option<(f64, u16)>,
    /// How many held notes and release tails were cut in all.
    pub held: u32,
    pub tails: u32,
}

/// A strip's sidechain key (`duck_from=`): the note-ons of one channel,
/// optionally only one drum voice or one note of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckKey {
    pub channel: u16,
    pub filter: KeyFilter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyFilter {
    Any,
    Note(u8),
    Drum(DrumVoice),
    /// The channel's audio, not its notes: an onset detector on its raw
    /// output (`duck_from=TRACK.onset`).
    Onset,
}

impl DuckKey {
    fn hears(&self, channel: u16, note: u8) -> bool {
        channel == self.channel
            && match self.filter {
                KeyFilter::Any => true,
                KeyFilter::Note(n) => n == note,
                KeyFilter::Drum(v) => DrumVoice::for_note(note) == Some(v),
                KeyFilter::Onset => false,
            }
    }
}

/// The bus compressor's knobs as a song has set them on one strip's
/// compressor (`automate drums.comp_ratio`); None keeps the strip's
/// channel-compressor voicing (see `ChannelMix::apply_comp`).
#[derive(Clone, Copy, Default)]
struct StripCompKnobs {
    /// N:1.
    ratio: Option<f32>,
    attack: Option<usize>,
    release: Option<usize>,
    makeup: Option<f32>,
    mix: Option<f32>,
    sc_hpf: Option<f32>,
}

/// A song track owns its modulation oscillator. Live panel voices still
/// share the instrument LFO, while independently patched tracks no longer
/// discard the LFO values written in their patch files.
struct ChannelLfo {
    generator: Lfo,
    depths: (f32, f32, f32),
    modulation: (f32, f32, f32),
}

impl ChannelLfo {
    fn new(sample_rate: f32, params: &ParamValues) -> Self {
        let mut generator = Lfo::new(sample_rate);
        generator.set_rate(params.lfo_rate);
        generator.set_shape(params.lfo_shape);
        Self {
            generator,
            depths: (params.lfo_pitch, params.lfo_filter, params.lfo_pwm),
            modulation: (1.0, 0.0, 0.0),
        }
    }

    fn configure(&mut self, params: &ParamValues) {
        self.generator.set_rate(params.lfo_rate);
        self.generator.set_shape(params.lfo_shape);
        self.depths = (params.lfo_pitch, params.lfo_filter, params.lfo_pwm);
    }
}

impl ChannelMix {
    fn new(sample_rate: f32) -> Self {
        ChannelMix {
            gain: 1.0,
            pan: 0.0,
            rev_send: 0.0,
            spr_send: 0.0,
            cho_send: 0.0,
            echo_send: 0.0,
            gran_send: 0.0,
            duck: 0.0,
            duck_decay: duck_decay_for(0.18, sample_rate),
            cur_gain: 1.0,
            cur_pan: 0.0,
            duck_env: 0.0,
            fresh: true,
            duck_attack_step: 0.0,
            duck_hold: 0,
            duck_hold_left: 0,
            duck_stage: DuckStage::Release,
            duck_key: None,
            duck_listed: false,
            duck_onset: None,
            comp: None,
            comp_threshold: 0.0,
            comp_knobs: StripCompKnobs::default(),
            eq: None,
            dist: None,
            filter: None,
            shaper: None,
            shape_depth: 1.0,
            shape_k: crate::smoothing::approach(0.002, sample_rate),
            voice_sum: (0.0, 0.0),
            voice_fed: false,
            glitch: None,
            xmod: None,
            gran: None,
            spec: None,
            side: (0.0, 0.0),
            bin: None,
            body: None,
            image: None,
            held_open: false,
        }
    }

    /// Put the strip's compressor in at `threshold` dBFS (0 = out).
    fn set_comp(&mut self, threshold: f32, sample_rate: f32) {
        self.comp_threshold = threshold;
        self.apply_comp(sample_rate);
    }

    /// (Re)voice the strip compressor. Unless a song turns its knobs, the
    /// voicing is a channel compressor on a drum loop: 4:1 with the fastest
    /// attack (0.1 ms) so it catches the hits' peaks — a drum's peak lives in
    /// its first millisecond, and anything slower lets it through while the
    /// body is clamped, which makes the part spikier, not denser (measured:
    /// 1 ms raised a 909 loop's crest from 11.6 to 15.5 dB) — program-
    /// dependent release so the room and tails come back up between hits,
    /// and make-up for about a third of the threshold. Every setter it
    /// calls stores a value (set_makeup is guarded), so re-asserting is
    /// free.
    fn apply_comp(&mut self, sample_rate: f32) {
        let threshold = self.comp_threshold;
        if threshold >= -0.01 {
            self.comp = None;
            return;
        }
        let k = self.comp_knobs;
        let comp = self
            .comp
            .get_or_insert_with(|| Box::new(crate::buscomp::BusComp::new(sample_rate)));
        comp.set_threshold(threshold);
        comp.set_ratio_value(k.ratio.unwrap_or(crate::buscomp::RATIOS[1]));
        comp.set_attack(k.attack.unwrap_or(0));
        comp.set_release(k.release.unwrap_or(4));
        comp.set_makeup(k.makeup.unwrap_or((-threshold * 0.33).min(12.0)));
        if let Some(mix) = k.mix {
            comp.set_mix(mix);
        }
        if let Some(hz) = k.sc_hpf {
            comp.set_sc_hpf(hz);
        }
        comp.set_engaged(true);
    }

    /// The strip holds an insert with memory (an EQ's filters, the drive
    /// stage's antialiasing and hold, the compressor's detector, the
    /// glitch insert's recorded slice). Such a
    /// strip must hear its channel's mix once a sample: run per voice
    /// card, as a plain strip is, its state would advance once per card
    /// and mix the cards' samples (a 4-note chord drove an EQ's biquad at
    /// four times the rate; a sample-rate reducer held one card's sample
    /// for all of them, +2.5 dB), and its nonlinearity would distort each
    /// note alone instead of the chord.
    fn stateful(&self) -> bool {
        self.comp.is_some() || self.rings_on()
    }

    /// The inserts that keep sounding after their input stops (filters
    /// ringing, a recorded slice, a grain cloud, a routed feedback loop):
    /// a sampler slot's strip with one runs on through the slot's silence.
    fn rings_on(&self) -> bool {
        self.held_open
            || self.eq.is_some()
            || self.dist.is_some()
            || self.filter.is_some()
            || self.glitch.is_some()
            || self.xmod.is_some()
            || self.gran.is_some()
            || self.spec.is_some()
            || self.bin.is_some()
            || self.body.is_some()
            || self.image.is_some()
    }

    /// A key trigger: run the duck envelope from where it stands.
    fn trigger_duck(&mut self) {
        if self.duck_attack_step > 0.0 {
            self.duck_stage = DuckStage::Attack;
        } else {
            self.duck_env = 1.0;
            self.start_hold();
        }
    }

    fn start_hold(&mut self) {
        if self.duck_hold > 0 {
            self.duck_stage = DuckStage::Hold;
            self.duck_hold_left = self.duck_hold;
        } else {
            self.duck_stage = DuckStage::Release;
        }
    }

    /// One sample of the duck envelope.
    #[inline]
    fn advance_duck(&mut self) {
        match self.duck_stage {
            DuckStage::Release => {
                self.duck_env = crate::smoothing::flush(self.duck_env * self.duck_decay);
            }
            DuckStage::Attack => {
                self.duck_env += self.duck_attack_step;
                if self.duck_env >= 1.0 {
                    self.duck_env = 1.0;
                    self.start_hold();
                }
            }
            DuckStage::Hold => {
                if self.duck_hold_left > 0 {
                    self.duck_hold_left -= 1;
                } else {
                    self.duck_stage = DuckStage::Release;
                    self.duck_env *= self.duck_decay;
                }
            }
        }
    }

    /// One sample of the volume shaper at song beat `beat`.
    #[inline]
    fn advance_shaper(&mut self, beat: f64) {
        if let Some(sh) = self.shaper.as_mut() {
            let target = 1.0 - self.shape_depth * (1.0 - sh.0.level(beat));
            sh.1 += (target - sh.1) * self.shape_k;
        }
    }
}

fn duck_decay_for(release_secs: f32, sample_rate: f32) -> f32 {
    (-1.0 / (release_secs.max(0.01) * sample_rate)).exp()
}

/// The effect-send buses, accumulated in volts like the main bus.
#[derive(Clone, Copy, Default)]
struct SendBus {
    spring: (f32, f32),
    echo: (f32, f32),
    reverb: (f32, f32),
    chorus: (f32, f32),
    /// The granular send engine's input (read only when a song builds it)
    gran: (f32, f32),
}

impl SendBus {
    fn add(&mut self, o: &SendBus) {
        for (a, b) in [
            (&mut self.spring, o.spring),
            (&mut self.echo, o.echo),
            (&mut self.reverb, o.reverb),
            (&mut self.chorus, o.chorus),
            (&mut self.gran, o.gran),
        ] {
            a.0 += b.0;
            a.1 += b.1;
        }
    }
}

/// What the desk hands the master chain each sample: the dry sum in volts,
/// the effect sends, and the finished mix's own fader (`bus mix`). The
/// signal only ever flows this way: nothing after the summing amp feeds back
/// into a source (the rail sags with the dry sum, `prev_current`), which is
/// what lets an offline render run the two halves on different cores
/// (pipeline.rs) or run several master chains off one desk (stems).
#[derive(Clone, Copy, Default)]
pub(crate) struct BusFrame {
    left: f32,
    right: f32,
    sends: SendBus,
    /// `bus mix`'s fader, duck and shaper this sample; None without one.
    mix_gain: Option<f32>,
}

/// One sample between the master chain's two halves.
#[derive(Clone, Copy, Default)]
pub(crate) struct MasterFrame {
    left: f32,
    right: f32,
    mix_gain: Option<f32>,
}

/// Per-strip outputs of one desk (`VoiceManager::tap_stems`): each tapped
/// channel's share of the dry sum and of the sends.
#[derive(Default)]
struct Stems {
    of: ChannelMap<usize>,
    frames: Vec<BusFrame>,
}

/// One channel's stereo sample through its strip and onto the desk: into
/// the dry mix (or its bus), the sends, and its stem if it is tapped.
#[inline]
fn onto_desk(
    mixes: &mut ChannelMap<ChannelMix>,
    buses: &mut Option<Box<Buses>>,
    stems: &mut Option<Box<Stems>>,
    ch: u16,
    (l, r): (f32, f32),
    sends: &mut SendBus,
    left: &mut f32,
    right: &mut f32,
) {
    let (l, r) = match stems.as_mut() {
        None => strip(mixes, ch, l, r, sends),
        Some(t) => {
            // (one strip's taps are single additions, so summing them apart
            // and then onto the sends adds the same numbers)
            let mut own = SendBus::default();
            let (l, r) = strip(mixes, ch, l, r, &mut own);
            sends.add(&own);
            if let Some(&i) = t.of.get(&ch) {
                let f = &mut t.frames[i];
                f.left += l;
                f.right += r;
                f.sends.add(&own);
            }
            (l, r)
        }
    };
    mix_out(buses, ch, l, r, left, right);
}

/// Pass one channel's contribution through its mixer strip: ducked gain,
/// constant-center balance pan, and taps into the send buses.
fn strip(
    mixes: &mut ChannelMap<ChannelMix>,
    ch: u16,
    l: f32,
    r: f32,
    sends: &mut SendBus,
) -> (f32, f32) {
    match mixes.get_mut(&ch) {
        Some(m) => strip_one(m, l, r, sends),
        None => (l, r),
    }
}

/// A routed strip a stem bounce leaves unheard still runs, so the tracks
/// it drives hear it; its output and sends go nowhere.
fn strip_unheard(mixes: &mut ChannelMap<ChannelMix>, ch: u16, l: f32, r: f32) {
    if let Some(m) = mixes.get_mut(&ch) {
        if m.xmod.is_some() {
            strip_one(m, l, r, &mut SendBus::default());
        }
    }
}

/// A channel the voice cards play (a synth track or the panel), as
/// opposed to the voice box, a kit board, a tape slot or an instrument,
/// which reach their strips by their own paths.
fn card_channel(ch: u16) -> bool {
    ch != VOX_CHANNEL
        && kit_for_channel(ch).is_none()
        && slot_for_channel(ch).is_none()
        && crate::physical::instrument_for_channel(ch).is_none()
        && bus_for_channel(ch).is_none()
        && ch != MIX_CHANNEL
}

/// One strip, one stereo sample (see `strip`).
#[inline]
fn strip_one(m: &mut ChannelMix, l: f32, r: f32, sends: &mut SendBus) -> (f32, f32) {
    // Strips run in volts; thresholds and drive are dBFS at the bus (after
    // the summing amp converts volts to sample units at unity volume).
    // Detecting in volts read every part ~20 dB hot.
    const TO_BUS: f32 = 0.7 / PROGRAM_V;
    let (mut l, mut r) = (l, r);
    // A routed feed comes in and the ring modulator multiplies, ahead of
    // every insert (xmod.rs)
    if let Some(x) = m.xmod.as_mut() {
        (l, r) = x.input(l, r);
    }
    // The glitch insert comes first, so everything on the strip (EQ,
    // drive, fader, compressor, sends) hears the repeat, the reversal or
    // the stop, as a beat-repeat pedal patched into the channel would be
    if let Some(g) = m.glitch.as_mut() {
        (l, r) = g.process(l, r);
    }
    // ...then the grain cloud, which hears the glitch's output
    if let Some(g) = m.gran.as_mut() {
        (l, r) = g.process(l, r);
    }
    // ...then the spectral inserts, a frame late
    if let Some(s) = m.spec.as_mut() {
        (l, r) = s.process(l, r, m.side);
    }
    // ...then the body the track sounds inside (before the EQ and the
    // drive, as an instrument's body comes before the desk)
    if let Some(b) = m.body.as_mut() {
        (l, r) = b.process(l, r);
    }
    // The inserts sit before the fader, as on a console channel: the EQ,
    // then the drive stage (so the EQ shapes what distorts)
    if let Some(eq) = m.eq.as_mut() {
        if eq.is_active() {
            (l, r) = eq.process(l, r);
        }
    }
    if let Some(d) = m.dist.as_mut() {
        if d.is_active() {
            let (dl, dr) = d.process(l * TO_BUS, r * TO_BUS);
            (l, r) = (dl / TO_BUS, dr / TO_BUS);
        }
    }
    if let Some(flt) = m.filter.as_mut() {
        if flt.is_active() {
            let (fl, fr) = flt.process(l * TO_BUS, r * TO_BUS);
            (l, r) = (fl / TO_BUS, fr / TO_BUS);
        }
    }
    // What this strip lends the tracks it drives: after the inserts,
    // before the fader
    if let Some(x) = m.xmod.as_mut() {
        x.tap = (l, r);
    }
    let mut g = m.cur_gain * (1.0 - m.duck * m.duck_env);
    if let Some(sh) = m.shaper.as_ref() {
        g *= sh.1;
    }
    let (mut l, mut r) = (l * g, r * g);
    // the strip's compressor sits after the fader and before pan and sends,
    // so the rooms hear the compressed part
    if let Some(c) = m.comp.as_mut() {
        let (cl, cr) = c.process(l * TO_BUS, r * TO_BUS);
        (l, r) = (cl / TO_BUS, cr / TO_BUS);
    }
    // the image comes before the pan and the sends: a widened part fills
    // the rooms as wide as it sounds dry
    if let Some(im) = m.image.as_mut() {
        (l, r) = im.process(l, r);
    }
    // A placed track goes to its point around the head instead of the
    // pan, and its sends hear the source at a constant level (the room
    // fills the same however far away it stands)
    let room = if let Some(b) = m.bin.as_mut() {
        let ((bl, br), room) = b.process(l, r);
        (l, r) = (bl, br);
        room
    } else {
        if m.cur_pan > 0.0 {
            l *= 1.0 - m.cur_pan;
        } else {
            r *= 1.0 + m.cur_pan;
        }
        (l, r)
    };
    let tap = |bus: &mut (f32, f32), amount: f32| {
        bus.0 += room.0 * amount;
        bus.1 += room.1 * amount;
    };
    tap(&mut sends.spring, m.spr_send);
    tap(&mut sends.echo, m.echo_send);
    tap(&mut sends.reverb, m.rev_send);
    tap(&mut sends.chorus, m.cho_send);
    tap(&mut sends.gran, m.gran_send);
    (l, r)
}

/// What one card reads this sample, gathered serially before any card runs.
#[derive(Clone, Copy, Default)]
struct CardIn {
    pitch_mult: f32,
    cutoff_mod: f32,
    pwm_mod: f32,
    bleed: f32,
    /// Another track FMs this card's track: its oscillators oversample.
    fm_os: bool,
}

/// The per-sample values every card shares.
#[derive(Clone, Copy)]
struct CardShared {
    noise: f32,
    substrate: SubstrateState,
    vox_cv: Option<f32>,
}

/// One card for one sample: exactly the body of the serial loop. `None`
/// when the card is asleep.
#[inline]
fn run_card(voice: &mut Voice, input: CardIn, shared: &CardShared) -> Option<(f32, f32)> {
    if voice.channel() == VOX_CHANNEL {
        voice.set_cv_override(shared.vox_cv);
    }
    if voice.skip_if_idle() {
        return None;
    }
    voice.set_fm_oversample(input.fm_os);
    Some(voice.render_next(
        shared.noise,
        input.pitch_mult,
        input.cutoff_mod,
        input.pwm_mod,
        shared.substrate,
        input.bleed,
    ))
}

/// Every card for one sample on this thread, their filters solved in
/// batches of one circuit: `run_card` for each, to the bit.
fn run_cards(
    voices: &mut [Voice],
    inputs: &[CardIn],
    outputs: &mut [Option<(f32, f32)>],
    shared: &CardShared,
) {
    use crate::filter::{LadderBatch, BATCH};
    use crate::oscillator::CircuitModel;
    use crate::voice::ToFilter;
    // the cards waiting on a filter of each circuit
    let mut waiting = [[(0usize, ToFilter::default()); BATCH]; 2];
    let mut n = [0usize; 2];
    let flush = |voices: &mut [Voice],
                 outputs: &mut [Option<(f32, f32)>],
                 model: CircuitModel,
                 cards: &[(usize, ToFilter)]| {
        // (one or two filters are quicker on their own)
        if cards.len() < 3 {
            for &(i, to) in cards {
                let y = voices[i].filter.process(to.input, to.octaves.exp2());
                outputs[i] = Some(voices[i].from_filter(y, to.amp_env));
            }
            return;
        }
        let mut batch = LadderBatch::new(model);
        for (lane, &(i, to)) in cards.iter().enumerate() {
            batch.load(lane, &mut voices[i].filter, to.input, to.octaves);
        }
        batch.solve();
        for (lane, &(i, to)) in cards.iter().enumerate() {
            let y = batch.store(lane, &mut voices[i].filter);
            outputs[i] = Some(voices[i].from_filter(y, to.amp_env));
        }
    };
    for i in 0..voices.len() {
        let voice = &mut voices[i];
        if voice.channel() == VOX_CHANNEL {
            voice.set_cv_override(shared.vox_cv);
        }
        if voice.skip_if_idle() {
            outputs[i] = None;
            continue;
        }
        let input = inputs[i];
        voice.set_fm_oversample(input.fm_os);
        let to = voice.to_filter(
            shared.noise,
            input.pitch_mult,
            input.cutoff_mod,
            input.pwm_mod,
            shared.substrate,
            input.bleed,
        );
        let c = match voice.filter.model() {
            CircuitModel::Moog => 0,
            CircuitModel::Arp => 1,
            CircuitModel::Digital => {
                let y = voice.filter.process(to.input, to.octaves.exp2());
                outputs[i] = Some(voice.from_filter(y, to.amp_env));
                continue;
            }
        };
        waiting[c][n[c]] = (i, to);
        n[c] += 1;
        if n[c] == BATCH {
            n[c] = 0;
            flush(voices, outputs, [CircuitModel::Moog, CircuitModel::Arp][c], &waiting[c]);
        }
    }
    flush(voices, outputs, CircuitModel::Moog, &waiting[0][..n[0]]);
    flush(voices, outputs, CircuitModel::Arp, &waiting[1][..n[1]]);
}

#[derive(Clone, Copy)]
struct CardJob {
    voices: *mut Voice,
    inputs: *const CardIn,
    outputs: *mut Option<(f32, f32)>,
    len: usize,
    shared: CardShared,
}

struct PoolShared {
    epoch: AtomicUsize,
    done: AtomicUsize,
    quit: AtomicBool,
    lanes: usize,
    job: UnsafeCell<Option<CardJob>>,
}

// SAFETY: `job` is written only by the owning thread between rounds (no
// worker reads it until the next epoch is published with Release), and each
// worker dereferences only the cards of its own lane, disjoint from every
// other lane's, until it reports done.
unsafe impl Sync for PoolShared {}
unsafe impl Send for PoolShared {}

/// Cards on several cores, for offline bounces. Within one sample the cards
/// do not read one another (see `render_next`), so lane k renders cards
/// k, k+lanes, k+2*lanes, ... into their own output slots, and the owner
/// sums the slots in voice order afterwards: the result is bit-identical to
/// the serial loop. Workers spin between samples, which is right for a
/// render that keeps them fed and wrong for an audio callback, so only the
/// offline renderer ever builds one.
///
/// A spin barrier per sample is only as fast as its slowest lane: on a
/// machine with more runnable threads than cores, one preempted lane holds
/// every sample for a scheduler quantum (milliseconds against a few
/// microseconds of work), and a bounce that takes seconds alone took most
/// of an hour. So the owner times any round that outlasts a few thousand
/// spins; past `STALL` it yields to the stalled lane and renders the next
/// `SERIAL_ROUNDS` samples' cards alone while the workers sleep, then tries
/// the lanes again. Either way every card renders into its own slot, so the
/// output stays bit-identical.
pub struct CardPool {
    shared: Arc<PoolShared>,
    workers: Vec<std::thread::JoinHandle<()>>,
    /// Rounds the owner still renders alone after a stall.
    serial_left: AtomicUsize,
}

/// A round that has not finished this long after the owner's own lane is
/// stalled on a preempted worker, not on work: a sample's cards take
/// microseconds.
const STALL: std::time::Duration = std::time::Duration::from_millis(1);
/// Samples rendered on the owner alone after a stall (a second at 48 kHz)
/// before the lanes are tried again.
const SERIAL_ROUNDS: usize = 48_000;

/// Render one lane's cards of a published job.
///
/// # Safety
/// `job`'s pointers must be valid for `job.len` elements, and no other
/// thread may touch the cards or output slots of this lane meanwhile.
unsafe fn run_lane(job: &CardJob, lane: usize, lanes: usize) {
    let mut i = lane;
    while i < job.len {
        unsafe {
            let voice = &mut *job.voices.add(i);
            *job.outputs.add(i) = run_card(voice, *job.inputs.add(i), &job.shared);
        }
        i += lanes;
    }
}

/// Ask the scheduler for this thread to run as user-interactive work. On
/// Apple silicon that is what keeps a lane on a performance core; a lane
/// left on an efficiency core runs at a third of the speed and every
/// other lane waits for it at the end of each sample.
pub fn prefer_performance_cores() {
    #[cfg(target_os = "macos")]
    {
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        // SAFETY: plain libpthread call on the current thread
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

fn card_worker(shared: &PoolShared, lane: usize) {
    let mut seen = 0usize;
    loop {
        let mut spins = 0u32;
        let epoch = loop {
            let e = shared.epoch.load(Ordering::Acquire);
            if e != seen {
                break e;
            }
            if shared.quit.load(Ordering::Acquire) {
                return;
            }
            // Stay hot across the owner's serial bus work (a few us per
            // sample): a yielded thread costs far more to wake than it
            // saves. Only a long gap (the owner rendering alone after a
            // stall, or between renders) sleeps, so idle lanes stop taking
            // cores from the ones doing work.
            spins = spins.saturating_add(1);
            if spins < 1 << 20 {
                std::hint::spin_loop();
            } else {
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        };
        seen = epoch;
        // SAFETY: published before the epoch this thread just acquired
        let job = unsafe { *shared.job.get() };
        if let Some(job) = job {
            unsafe { run_lane(&job, lane, shared.lanes) };
        }
        shared.done.fetch_add(1, Ordering::Release);
    }
}

impl CardPool {
    /// `lanes` threads in all: this one plus `lanes - 1` workers.
    pub fn new(lanes: usize) -> Self {
        prefer_performance_cores();
        let lanes = lanes.max(2);
        let shared = Arc::new(PoolShared {
            epoch: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            quit: AtomicBool::new(false),
            lanes,
            job: UnsafeCell::new(None),
        });
        let workers = (1..lanes)
            .map(|lane| {
                let s = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("patina-cards-{lane}"))
                    .spawn(move || {
                        prefer_performance_cores();
                        card_worker(&s, lane)
                    })
                    .expect("spawn card worker")
            })
            .collect();
        Self {
            shared,
            workers,
            serial_left: AtomicUsize::new(0),
        }
    }

    fn run(
        &self,
        voices: &mut [Voice],
        inputs: &[CardIn],
        outputs: &mut [Option<(f32, f32)>],
        shared: CardShared,
    ) {
        let len = voices.len().min(inputs.len()).min(outputs.len());
        let job = CardJob {
            voices: voices.as_mut_ptr(),
            inputs: inputs.as_ptr(),
            outputs: outputs.as_mut_ptr(),
            len,
            shared,
        };
        let left = self.serial_left.load(Ordering::Relaxed);
        if left > 0 {
            self.serial_left.store(left - 1, Ordering::Relaxed);
            // SAFETY: no round is in flight (the last one finished before
            // its call returned), so every card is this thread's alone.
            unsafe { run_lane(&job, 0, 1) };
            return;
        }
        // SAFETY: every worker reported done for the previous round before
        // the last call returned, and none reads the job again until the
        // epoch below is published.
        unsafe { *self.shared.job.get() = Some(job) };
        self.shared.done.store(0, Ordering::Relaxed);
        self.shared.epoch.fetch_add(1, Ordering::Release);
        // SAFETY: lane 0 is this thread's; the borrows above outlive the
        // wait below, which holds until every worker has finished.
        unsafe { run_lane(&job, 0, self.shared.lanes) };
        let want = self.shared.lanes - 1;
        let mut spins = 0u32;
        let mut since: Option<std::time::Instant> = None;
        let mut stalled = false;
        while self.shared.done.load(Ordering::Acquire) != want {
            if stalled {
                std::thread::yield_now();
                continue;
            }
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if spins % 4096 == 0
                && since.get_or_insert_with(std::time::Instant::now).elapsed() > STALL
            {
                stalled = true;
                self.serial_left.store(SERIAL_ROUNDS, Ordering::Relaxed);
            }
        }
    }

    /// Act as if a round just stalled: the owner renders the next `rounds`
    /// samples' cards alone (tests reach the fallback this way).
    #[cfg(test)]
    fn stall_for(&self, rounds: usize) {
        self.serial_left.store(rounds, Ordering::Relaxed);
    }
}

impl Drop for CardPool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Group buses (`bus NAME tracks=a,b`): bus i mixes on channel
/// BUS_CHANNEL_BASE + i, a strip whose input is its member tracks' strip
/// outputs summed, so the bus's own glitch, EQ, drive, fader, duck,
/// shaper, compressor, pan and sends act on the group. A reserved block
/// below the instruments'.
pub const MAX_BUSES: usize = 16;
pub const BUS_CHANNEL_BASE: u16 =
    crate::physical::INSTRUMENT_CHANNEL_BASE - MAX_BUSES as u16 - 1;
/// The whole mix (`bus mix`): a strip after the tape and the bus glitch
/// whose duck and shaper (and fader) ride the finished two-track.
pub const MIX_CHANNEL: u16 = BUS_CHANNEL_BASE + MAX_BUSES as u16;

/// Voices played by id (osc.rs): each has a channel, so a patch, a strip and
/// a pitch of its own. A reserved block below the buses'.
pub const OSC_VOICES: usize = 16;
pub const OSC_CHANNEL_BASE: u16 = BUS_CHANNEL_BASE - OSC_VOICES as u16;

fn is_osc_channel(channel: u16) -> bool {
    (OSC_CHANNEL_BASE..OSC_CHANNEL_BASE + OSC_VOICES as u16).contains(&channel)
}

/// Map a channel to its group bus, if it is one (the mix is not).
pub fn bus_for_channel(channel: u16) -> Option<usize> {
    (BUS_CHANNEL_BASE..BUS_CHANNEL_BASE + MAX_BUSES as u16)
        .contains(&channel)
        .then(|| (channel - BUS_CHANNEL_BASE) as usize)
}

/// The group buses' wiring and this sample's summed inputs.
#[derive(Default)]
struct Buses {
    /// member channel -> index into `chans`
    of: ChannelMap<usize>,
    chans: Vec<u16>,
    acc: Vec<(f32, f32)>,
}

/// Add one strip's output to the dry mix, or to its bus's input. With no
/// buses this is the plain sum, in the same order as ever.
#[inline]
fn mix_out(buses: &mut Option<Box<Buses>>, ch: u16, l: f32, r: f32, left: &mut f32, right: &mut f32) {
    if let Some(b) = buses.as_mut() {
        if let Some(&i) = b.of.get(&ch) {
            b.acc[i].0 += l;
            b.acc[i].1 += r;
            return;
        }
    }
    *left += l;
    *right += r;
}

/// One tapped channel's raw stereo output: this sample's running sum and
/// the last sample's whole one (what a reader gets when the channel has
/// not rendered yet this sample, so a loop between instruments is one
/// sample late instead of silent).
#[derive(Clone, Copy)]
struct Tap {
    channel: u16,
    cur: (f32, f32),
    prev: (f32, f32),
}

#[inline]
fn tap_add(taps: &mut [Tap], channel: u16, l: f32, r: f32) {
    for t in taps.iter_mut() {
        if t.channel == channel {
            t.cur.0 += l;
            t.cur.1 += r;
        }
    }
}

/// The pitch wheel's slew, 1/s: 10.4 ms, and exactly 0.002 a sample at
/// 48 kHz.
const BEND_SLEW: f32 = 96.0;

/// The channels a live engine sounds without a song (the panel and its 909
/// board), with room to spare.
const LIVE_CHANNELS: usize = 4;

pub struct VoiceManager {
    pub voices: Vec<Voice>,
    /// The rhythm section: 909-style analog drum boards sharing the
    /// chassis, the output bus, and the effects with the keyboard voices.
    /// This is board 0 on DRUM_CHANNEL: the live board (panel pads, MIDI
    /// channel 10, the plugin) and a song's first kit track.
    pub drums: DrumMachine,
    /// Every further kit track's own board, keyed by its channel
    /// (`drums::kit_channel`) and kept in kit order, so the bus sums the
    /// boards in the same order every run.
    kits: Vec<(u16, DrumMachine)>,
    /// The voice box: a formant speech synthesizer driving a channel
    /// vocoder whose carrier is the vox-channel synth voices.
    pub vox: VoxBox,
    /// The tape deck: sampler slots (`sample=` tracks) whose playback
    /// heads mix onto the same volt bus as everything else.
    pub sampler: SamplerBank,
    /// Physical-model instruments (`string` and `modal=` tracks), slot i
    /// on channel physical::INSTRUMENT_CHANNEL_BASE + i.
    instruments: Vec<Option<Box<crate::physical::Instrument>>>,
    /// Channels whose raw output (before their strip) another track
    /// listens to this sample: an instrument's `excite=` source.
    taps: Vec<Tap>,
    /// Tuned notes (song `Tune` events): the cents the next note-on of
    /// (channel, key) sounds at, then the cents of each tuned key held,
    /// for a mono channel falling back to it. Both empty in 12-TET.
    pending_tune: Vec<(u16, u8, f32)>,
    held_tune: Vec<(u16, u8, f32)>,
    reverb: Reverb,
    chorus: Chorus,
    /// The console's mix-bus compressor, printing to the tape.
    comp: BusComp,
    tape: Tape,
    fuzz: Fuzz,
    noise_source: NoiseSource,
    noise_gain: f32, // smoothed
    spring: SpringReverb,
    echo: Echo,
    lfo: Lfo,
    substrate: Substrate,
    prev_current: f32,
    slew_left: SlewLimiter,
    slew_right: SlewLimiter,
    sample_rate: f32,
    /// CV (octaves from A440) of the most recently triggered note — the
    /// "hold capacitor" that glide charges from (US 3,991,645).
    last_note_cv: Option<f32>,
    // Performance controllers (live playing state, not patch parameters):
    // pitch bend as a slewed frequency ratio, mod wheel adding vibrato
    // depth, and the sustain pedal with its held-note bookkeeping
    bend_target: f32,
    bend_ratio: f32,
    bend_smooth_k: f32,
    mod_wheel: f32,
    pedal_down: bool,
    sustained: [bool; 128],
    /// Every key down on each channel, oldest first. On a mono channel
    /// this is the SH-101's note stack: last-note priority, and lifting
    /// the sounding key falls back to the newest key still down.
    held_keys: ChannelMap<Vec<u8>>,
    note_counter: u64,
    /// Sample clock, for the chord-detection window on glide.
    samples_rendered: u64,
    last_note_on_sample: u64,
    /// Per-song-channel parameter snapshots (the per-track patches).
    channel_params: ChannelMap<ParamValues>,
    channel_lfos: ChannelMap<ChannelLfo>,
    /// Per-track mixer strip: gain, pan, effect sends, sidechain duck.
    /// Channels absent from the map pass through untouched.
    channel_mix: ChannelMap<ChannelMix>,
    /// Every channel a note has played on: a strip set up before its
    /// channel's first note lands its fader at once (ChannelMix::fresh).
    sounded: ChannelMap<()>,
    /// The song's beat clock (song `Clock` events), for tempo-synced
    /// strip shapers: the beat this sample is at, and beats per sample.
    song_beat: f64,
    beat_step: f64,
    /// The glitch insert across the mix bus (unscoped `stutter`,
    /// `reverse`, `tape_stop`), after the tape; None until a song uses it.
    bus_glitch: Option<Box<crate::glitch::Glitch>>,
    /// Group buses (`bus NAME tracks=...`); None until a song has one.
    buses: Option<Box<Buses>>,
    /// `bus mix` set a strip on MIX_CHANNEL: its fader, duck and shaper
    /// ride the finished mix.
    mix_strip: bool,
    /// Cross-track routes (xmod.rs); None until a song routes one track
    /// into another.
    routes: Option<Box<crate::xmod::RouteTable>>,
    /// The granular engine across the mix bus (unscoped `gran`), after the
    /// bus glitch; None until a song uses it.
    bus_gran: Option<Box<crate::granular::Granular>>,
    /// The granular send engine (`gran_send=` on the tracks, a `grains`
    /// line for its knobs): it hears the sends and returns its cloud ahead
    /// of the spring; None until a song uses it.
    send_gran: Option<Box<crate::granular::Granular>>,
    /// The spectral inserts across the mix bus (unscoped `spec_*`), after
    /// the bus grains; None until a song uses them.
    bus_spec: Option<Box<crate::spectral_fx::SpectralFx>>,
    /// The body the whole mix sounds inside (a song's `body` line).
    bus_body: Option<Box<crate::body::Body>>,
    /// `spec_from=` morphs: (listening strip's channel, source channel).
    /// The listener hears its source's tap from the last sample.
    spec_links: Vec<(u16, u16)>,
    /// The master clipper and look-ahead limiter (limiter.rs), between
    /// the stereo width and the arrangement trim.
    master_peak: crate::limiter::MasterPeak,
    /// Nothing will ever speak or play the voice box (`leave_out_vox`).
    vox_absent: bool,
    /// Instruments another thread renders ahead of this engine
    /// (pipeline.rs): slot i's sample, set before every `desk_next`.
    /// Outer None: rendered here. Inner None: silent, its strip skipped.
    ahead: Vec<Option<Option<(f32, f32)>>>,
    /// Channels tapped after their strips, for one-pass stems.
    stems: Option<Box<Stems>>,
    /// Solo channels (a stem bounce solos one, a song's `bounce` the
    /// tracks it names): every other channel still renders — oscillators
    /// free-run — but never reaches the bus.
    solo: Option<Vec<u16>>,
    /// The channels the solo named, before their buses joined them.
    solo_asked: Vec<u16>,
    /// Every track that lost a sounding voice card or tape head to a new
    /// note because all of them were busy (see `voice_steals`).
    steals: Vec<VoiceSteal>,
    /// Offline bounces may render the cards on several cores (see
    /// CardPool); the audio callback never does.
    card_pool: Option<CardPool>,
    card_in: Vec<CardIn>,
    card_out: Vec<Option<(f32, f32)>>,
    pub params: ParamValues,
    pub scope: VecDeque<f32>,
    gain: f32, // smoothed master gain
    output_gain: f32,
    width_gain: f32,
    output_smooth_k: f32,
    dc_left: DcBlocker,
    dc_right: DcBlocker,
    /// Master-volume de-zipper coefficient, derived from the rate so the
    /// fade lasts the same ~26 ms at 44.1, 48 and 96 kHz.
    gain_smooth_k: f32,
    /// The faster de-zipper, for the noise knob and the mixer strips.
    knob_smooth_k: f32,
}

impl VoiceManager {
    pub fn new(sample_rate: f32, num_voices: usize) -> Self {
        let params = ParamValues::default();
        // The vocoder's carrier patch: the voices a vox track's notes
        // play. A bright, steady saw stack — the vocoder needs harmonics
        // to sculpt and a sustain that doesn't sag mid-word. Vox tracks
        // can still automate any of it (`automate choir.cutoff`).
        let mut carrier = ParamValues::default();
        carrier.cutoff = 16000.0;
        carrier.attack = 0.008;
        carrier.sustain = 1.0;
        carrier.release = 0.12;
        carrier.key_track = 0.0;
        carrier.sub = 0.3;
        let mut channel_params = ChannelMap::default();
        channel_params.insert(VOX_CHANNEL, carrier);
        let mut channel_lfos = ChannelMap::default();
        channel_lfos.insert(VOX_CHANNEL, ChannelLfo::new(sample_rate, &carrier));
        // The panel plays from the audio callback: its first key press must
        // not be what sizes these (tests/live_budget.rs counts allocations)
        let mut held_keys = ChannelMap::default();
        held_keys.insert(0, Vec::with_capacity(128));
        Self {
            voices: (0..num_voices)
                .map(|i| Voice::new(sample_rate, i))
                .collect(),
            drums: DrumMachine::new(sample_rate),
            kits: Vec::new(),
            vox: VoxBox::new(sample_rate),
            sampler: SamplerBank::new(sample_rate),
            instruments: Vec::new(),
            taps: Vec::new(),
            pending_tune: Vec::new(),
            held_tune: Vec::new(),
            reverb: Reverb::new(sample_rate),
            chorus: Chorus::new(sample_rate),
            comp: BusComp::new(sample_rate),
            tape: Tape::new(sample_rate),
            fuzz: Fuzz::new(sample_rate),
            noise_source: NoiseSource::new(sample_rate),
            noise_gain: 0.0,
            spring: SpringReverb::new(sample_rate),
            echo: Echo::new(sample_rate),
            lfo: Lfo::new(sample_rate),
            substrate: Substrate::new(sample_rate),
            prev_current: 0.0,
            slew_left: SlewLimiter::new(sample_rate),
            slew_right: SlewLimiter::new(sample_rate),
            sample_rate,
            last_note_cv: None,
            bend_target: 1.0,
            bend_ratio: 1.0,
            bend_smooth_k: BEND_SLEW / sample_rate,
            mod_wheel: 0.0,
            pedal_down: false,
            sustained: [false; 128],
            held_keys,
            note_counter: 0,
            samples_rendered: 0,
            last_note_on_sample: u64::MAX,
            channel_params,
            channel_lfos,
            channel_mix: ChannelMap::default(),
            sounded: ChannelMap::with_capacity_and_hasher(LIVE_CHANNELS, Default::default()),
            song_beat: 0.0,
            beat_step: 120.0 / 60.0 / sample_rate as f64,
            bus_glitch: None,
            buses: None,
            mix_strip: false,
            routes: None,
            bus_gran: None,
            send_gran: None,
            bus_spec: None,
            bus_body: None,
            spec_links: Vec::new(),
            master_peak: crate::limiter::MasterPeak::new(sample_rate),
            vox_absent: false,
            ahead: Vec::new(),
            stems: None,
            solo: None,
            solo_asked: Vec::new(),
            steals: Vec::with_capacity(LIVE_CHANNELS),
            card_pool: None,
            card_in: vec![CardIn::default(); num_voices],
            card_out: vec![None; num_voices],
            params,
            scope: VecDeque::with_capacity(SCOPE_LEN),
            gain: params.volume,
            output_gain: params.output,
            width_gain: params.width,
            output_smooth_k: crate::smoothing::approach(0.002, sample_rate),
            dc_left: DcBlocker::new(sample_rate),
            dc_right: DcBlocker::new(sample_rate),
            gain_smooth_k: crate::smoothing::approach(crate::smoothing::GAIN_SMOOTH_S, sample_rate),
            knob_smooth_k: crate::smoothing::approach(crate::smoothing::KNOB_SMOOTH_S, sample_rate),
        }
    }

    /// Skip the chassis warm-up (offline bounces record a warmed instrument).
    pub fn warm_up(&mut self) {
        self.substrate.force_warm();
    }

    /// Sample rate the engine runs at, for UI time-axis labeling.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Marks which MIDI notes are currently held, for the UI keyboard display.
    pub fn held_note_states(&self) -> [bool; 128] {
        let mut states = [false; 128];
        for voice in &self.voices {
            if voice.is_held() {
                if let Some(note) = voice.note {
                    states[note as usize] = true;
                }
            }
        }
        states
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.note_on_channel(note, velocity, 0);
    }

    /// Store a per-channel parameter snapshot; voices triggered on that
    /// channel are configured from it (the song engine's per-track patches).
    pub fn set_channel_params(&mut self, channel: u16, p: ParamValues) {
        self.channel_params.insert(channel, p);
        self.channel_lfos
            .entry(channel)
            .and_modify(|lfo| lfo.configure(&p))
            .or_insert_with(|| ChannelLfo::new(self.sample_rate, &p));
        self.update_channel_pitch_shift(channel, p.pitch_shift);
    }

    /// Solo one channel for a stem bounce (None restores the full mix).
    pub fn set_solo(&mut self, channel: Option<u16>) {
        self.solo_asked = channel.into_iter().collect();
        self.solo = channel.map(|c| vec![c]);
        self.widen_solo();
    }

    /// Solo several channels at once (a song's `bounce` of some tracks).
    pub fn set_solo_set(&mut self, channels: Vec<u16>) {
        self.solo_asked = channels.clone();
        self.solo = Some(channels);
        self.widen_solo();
    }

    /// A soloed bus brings its members (a bus's stem is the group through
    /// it), and a soloed member brings its bus (a member's stem goes
    /// through the bus it is mixed on).
    fn widen_solo(&mut self) {
        let (Some(solo), Some(b)) = (self.solo.as_mut(), self.buses.as_ref()) else {
            return;
        };
        // (from the channels asked for: every further `set_bus` widens again,
        // and a bus opened for one member must not bring in the others)
        let asked = &self.solo_asked;
        for (&member, &i) in b.of.iter() {
            let bus = b.chans[i];
            let add = if asked.contains(&bus) {
                member
            } else if asked.contains(&member) {
                bus
            } else {
                continue;
            };
            if !solo.contains(&add) {
                solo.push(add);
            }
        }
    }

    /// Mix `members` (track channels) into the group bus on `bus` instead
    /// of the dry mix; `MIX_CHANNEL` (no members) puts a strip across the
    /// finished mix. A member already on a bus moves.
    pub fn set_bus(&mut self, bus: u16, members: &[u16]) {
        self.strip_mut(bus);
        if bus == MIX_CHANNEL {
            self.mix_strip = true;
            return;
        }
        let b = self.buses.get_or_insert_with(Default::default);
        let i = match b.chans.iter().position(|&c| c == bus) {
            Some(i) => i,
            None => {
                b.chans.push(bus);
                b.acc.push((0.0, 0.0));
                b.chans.len() - 1
            }
        };
        for &m in members {
            if m != bus && bus_for_channel(m).is_none() && m != MIX_CHANNEL {
                b.of.insert(m, i);
            }
        }
        self.widen_solo();
    }

    /// Every track whose sound a new note cut because all the voice cards
    /// (or the tape deck's heads) were sounding: when it first happened,
    /// to whom, and how often. Offline bounces print these.
    pub fn voice_steals(&self) -> &[VoiceSteal] {
        &self.steals
    }

    /// A new note on `by` took a card (or `head`) still sounding on
    /// `victim`: a held note (`held`) or a release tail.
    fn record_steal(&mut self, victim: u16, by: u16, held: bool, head: bool) {
        let seconds = self.samples_rendered as f64 / self.sample_rate as f64;
        let i = match self.steals.iter().position(|s| s.victim == victim && s.head == head) {
            Some(i) => i,
            None => {
                self.steals.push(VoiceSteal {
                    victim,
                    head,
                    first_held: None,
                    first_tail: None,
                    held: 0,
                    tails: 0,
                });
                self.steals.len() - 1
            }
        };
        let s = &mut self.steals[i];
        if held {
            s.held += 1;
            s.first_held.get_or_insert((seconds, by));
        } else {
            s.tails += 1;
            s.first_tail.get_or_insert((seconds, by));
        }
    }

    pub fn set_track_mix(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::inserts::EqKnob;
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let sr = self.sample_rate;
        let m = self.strip_mut(channel);
        // one clamp, from the table row of whichever strip control this is
        let value = param.clamp(value);
        let eq = |m: &mut ChannelMix, knob: EqKnob| {
            m.eq
                .get_or_insert_with(|| Box::new(crate::inserts::Eq3::new(sr)))
                .set(knob, value)
        };
        fn dist(m: &mut ChannelMix, sr: f32) -> &mut crate::inserts::Dist {
            m.dist
                .get_or_insert_with(|| Box::new(crate::inserts::Dist::new(sr)))
        }
        fn flt(m: &mut ChannelMix, sr: f32) -> &mut crate::inserts::StripFilter {
            m.filter
                .get_or_insert_with(|| Box::new(crate::inserts::StripFilter::new(sr)))
        }
        match param {
            P::TrackGain => {
                m.gain = value;
                if m.fresh {
                    m.cur_gain = value;
                }
            }
            P::TrackPan => {
                m.pan = value;
                if m.fresh {
                    m.cur_pan = value;
                }
            }
            P::TrackStereo => {
                // out (bit-identical) until a song moves it off 1
                if m.image.is_some() || value != 1.0 {
                    m.image
                        .get_or_insert_with(|| Box::new(crate::inserts::Imager::new(sr)))
                        .set_width(value);
                }
            }
            P::ReverbSend => m.rev_send = value,
            P::SpringSend => m.spr_send = value,
            P::ChorusSend => m.cho_send = value,
            P::EchoSend => m.echo_send = value,
            P::GranSend => m.gran_send = value,
            P::DuckAmount => m.duck = value,
            P::DuckRelease => m.duck_decay = duck_decay_for(value, sr),
            P::DuckAttack => {
                m.duck_attack_step = if value > 0.0 {
                    1.0 / (value * sr)
                } else {
                    0.0
                }
            }
            P::DuckHold => m.duck_hold = (value * sr).round() as u32,
            P::TrackComp | P::CompThreshold => m.set_comp(value, sr),
            P::CompRatio => {
                m.comp_knobs.ratio = Some(value);
                m.apply_comp(sr);
            }
            P::CompAttack => {
                m.comp_knobs.attack = Some(value.round() as usize);
                m.apply_comp(sr);
            }
            P::CompRelease => {
                m.comp_knobs.release = Some(value.round() as usize);
                m.apply_comp(sr);
            }
            P::CompMakeup => {
                m.comp_knobs.makeup = Some(value);
                m.apply_comp(sr);
            }
            P::CompMix => {
                m.comp_knobs.mix = Some(value);
                m.apply_comp(sr);
            }
            P::CompScHpf => {
                m.comp_knobs.sc_hpf = Some(value);
                m.apply_comp(sr);
            }
            P::ShapeDepth => m.shape_depth = value,
            P::ShapeSmooth => m.shape_k = crate::smoothing::approach(value, sr),
            P::Dist => dist(m, sr).set_amount(value),
            P::DistMode => dist(m, sr).set_mode(value),
            P::DistMix => dist(m, sr).set_mix(value),
            P::FltMode => flt(m, sr).set_mode(value),
            P::FltCutoff => flt(m, sr).set_cutoff(value),
            P::FltQ => flt(m, sr).set_q(value),
            P::FltDrive => flt(m, sr).set_drive(value),
            P::FltMix => flt(m, sr).set_mix(value),
            P::EqLow => eq(m, EqKnob::LowGain),
            P::EqLowFreq => eq(m, EqKnob::LowFreq),
            P::EqMid => eq(m, EqKnob::MidGain),
            P::EqMidFreq => eq(m, EqKnob::MidFreq),
            P::EqMidQ => eq(m, EqKnob::MidQ),
            P::EqHigh => eq(m, EqKnob::HighGain),
            P::EqHighFreq => eq(m, EqKnob::HighFreq),
            P::XFm
            | P::XFilterFm
            | P::XRing
            | P::Feed
            | P::FeedTime
            | P::FeedTone
            | P::FeedLimit => m
                .xmod
                .get_or_insert_with(Default::default)
                .set(param, value, sr),
            _ => {}
        }
    }

    /// Route one track's signal into another (song `fm_from=` and the
    /// rest; xmod.rs). Both strips run every sample from here on, sounding
    /// or not, so a source that falls silent lends silence and a track
    /// with no notes of its own can still take a feed.
    pub fn add_route(&mut self, route: crate::xmod::Route) {
        let sr = self.sample_rate;
        for ch in [route.src, route.dst] {
            let card = card_channel(ch);
            let m = self.strip_mut(ch);
            m.xmod.get_or_insert_with(Default::default);
            if card {
                m.voice_fed = true;
            }
        }
        self.strip_mut(route.dst)
            .xmod
            .as_mut()
            .unwrap()
            .enable(route.dest, sr);
        let t = self.routes.get_or_insert_with(Default::default);
        for ch in [route.src, route.dst] {
            if !t.chans.contains(&ch) {
                t.chans.push(ch);
            }
        }
        if route.dest.needs_pitch_or_filter() {
            if let Some(slot) = slot_for_channel(route.dst) {
                if !t.slots.contains(&(route.dst, slot)) {
                    t.slots.push((route.dst, slot));
                }
            }
        }
        t.routes.push(route);
        t.vals.push((0.0, 0.0));
    }

    /// The start of a sample: every route reads its source as the last
    /// sample left it, and delivers it to the strip it drives (FM and
    /// filter FM wait there for the cards, a tape slot takes them now).
    fn gather_routes(&mut self) {
        let Some(t) = self.routes.as_mut() else {
            return;
        };
        for (i, r) in t.routes.iter().enumerate() {
            t.vals[i] = self
                .channel_mix
                .get(&r.src)
                .and_then(|m| m.xmod.as_ref())
                .map_or((0.0, 0.0), |x| x.tap);
        }
        let k = self.knob_smooth_k;
        for ch in &t.chans {
            if let Some(x) = self.channel_mix.get_mut(ch).and_then(|m| m.xmod.as_mut()) {
                x.begin(k);
            }
        }
        for (i, r) in t.routes.iter().enumerate() {
            if let Some(x) = self.channel_mix.get_mut(&r.dst).and_then(|m| m.xmod.as_mut()) {
                x.deliver(r.dest, t.vals[i]);
            }
        }
        for &(ch, slot) in &t.slots {
            if let Some(x) = self.channel_mix.get(&ch).and_then(|m| m.xmod.as_ref()) {
                self.sampler.set_xmod(slot, x.pitch_ratio, x.cutoff_oct.exp2());
            }
        }
    }

    /// This sample's tap of a routed strip (after its inserts, before its
    /// fader, volts), for tests.
    #[cfg(test)]
    pub(crate) fn route_tap(&self, channel: u16) -> Option<(f32, f32)> {
        self.channel_mix
            .get(&channel)
            .and_then(|m| m.xmod.as_ref())
            .map(|x| x.tap)
    }

    /// Turn a glitch knob (`stutter`, `reverse`, `tape_stop`) on a track's
    /// strip, or with channel 0 on the bus insert. A stutter and a stop
    /// start from the moment they engage, so their insert is built at the
    /// first value that engages one, and until then a lane's zeros cost
    /// nothing. The reverser plays back the slice before it engaged, so
    /// any value builds it, and a lane's opening 0 sets it listening.
    pub fn set_glitch(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let build = value != 0.0 || param == P::Reverse;
        let sr = self.sample_rate;
        let spb = 1.0 / self.beat_step;
        let slot = if channel == 0 || channel == MIX_CHANNEL {
            &mut self.bus_glitch
        } else {
            if !build && self.channel_mix.get(&channel).map_or(true, |m| m.glitch.is_none()) {
                return;
            }
            &mut self.strip_mut(channel).glitch
        };
        if !build && slot.is_none() {
            return;
        }
        let g = slot.get_or_insert_with(|| {
            let mut g = crate::glitch::Glitch::new(sr);
            g.set_tempo(spb);
            Box::new(g)
        });
        match param {
            P::Stutter => g.set_stutter(value),
            P::StutterHalve => g.set_stutter_halve(value),
            P::TapeStopCurve => g.set_tape_stop_curve(value),
            P::Reverse => g.set_reverse(value),
            P::TapeStop => g.set_tape_stop(value),
            _ => {}
        }
    }

    /// Build a channel's granular engine (channel 0: the bus engine;
    /// GRAN_SEND_CHANNEL: the send engine, open at full return) at its
    /// defaults, so it records from now on. The song player arms every
    /// channel a granular lane touches at the downbeat.
    pub fn arm_granular(&mut self, channel: u16) {
        use crate::granular::{Granular, GRAN_SEND_CHANNEL};
        let sr = self.sample_rate;
        if channel == GRAN_SEND_CHANNEL {
            self.send_gran.get_or_insert_with(|| Box::new(Granular::new_send(sr)));
            return;
        }
        let slot = if channel == 0 {
            &mut self.bus_gran
        } else {
            &mut self.strip_mut(channel).gran
        };
        slot.get_or_insert_with(|| Box::new(Granular::new(sr)));
    }

    /// The engine behind a granular channel, if built.
    fn granular_mut(&mut self, channel: u16) -> Option<&mut crate::granular::Granular> {
        match channel {
            0 => self.bus_gran.as_deref_mut(),
            crate::granular::GRAN_SEND_CHANNEL => self.send_gran.as_deref_mut(),
            _ => self.channel_mix.get_mut(&channel).and_then(|m| m.gran.as_deref_mut()),
        }
    }

    /// A granular engine's pitch set (`gran_pitches=`), building it first.
    pub fn set_gran_pitches(&mut self, channel: u16, set: &[f32]) {
        self.arm_granular(channel);
        if let Some(g) = self.granular_mut(channel) {
            g.set_pitches(set);
        }
    }

    /// Turn a granular knob on a track's strip, or with channel 0 on the
    /// bus engine, building it at its defaults on first touch.
    pub fn set_granular(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::granular::Knob;
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::Gran => Knob::Mix,
            P::GranSize => Knob::Size,
            P::GranDensity => Knob::Density,
            P::GranPos => Knob::Pos,
            P::GranSpray => Knob::Spray,
            P::GranPitch => Knob::Pitch,
            P::GranPitchScatter => Knob::PitchScatter,
            P::GranPanScatter => Knob::PanScatter,
            P::GranReverse => Knob::Reverse,
            P::GranFreeze => Knob::Freeze,
            P::GranJitter => Knob::Jitter,
            _ => return,
        };
        self.arm_granular(channel);
        if let Some(g) = self.granular_mut(channel) {
            g.set(knob, value);
        }
    }

    /// Build a channel's spectral insert (channel 0: the bus one) at rest.
    /// The song player arms every channel a spectral lane touches before
    /// the first sample, so its frame of delay never appears mid-song.
    pub fn arm_spectral(&mut self, channel: u16) {
        let sr = self.sample_rate;
        let slot = if channel == 0 {
            &mut self.bus_spec
        } else {
            &mut self.strip_mut(channel).spec
        };
        slot.get_or_insert_with(|| Box::new(crate::spectral_fx::SpectralFx::new(sr)));
    }

    /// Turn a spectral knob on a track's strip, or with channel 0 on the
    /// bus insert, building it at rest on first touch.
    pub fn set_spectral(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        use crate::spectral_fx::Knob;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::SpecFreeze => Knob::Freeze,
            P::SpecBlur => Knob::Blur,
            P::SpecShift => Knob::Shift,
            P::SpecPitch => Knob::Pitch,
            P::SpecMorph => Knob::Morph,
            P::SpecGate => Knob::Gate,
            P::SpecTilt => Knob::Tilt,
            P::SpecMix => Knob::Mix,
            _ => return,
        };
        self.arm_spectral(channel);
        let slot = if channel == 0 {
            self.bus_spec.as_mut()
        } else {
            self.channel_mix.get_mut(&channel).and_then(|m| m.spec.as_mut())
        };
        if let Some(s) = slot {
            s.set(knob, value);
        }
    }

    /// Put a track's strip on the binaural placement (in place of its pan).
    /// The song player arms every placed track at the downbeat.
    pub fn arm_binaural(&mut self, channel: u16) {
        if channel == 0 {
            return;
        }
        let sr = self.sample_rate;
        self.strip_mut(channel)
            .bin
            .get_or_insert_with(|| Box::new(crate::binaural::Binaural::new(sr)));
    }

    /// Move a placed track (`automate bird.azimuth`); the bus has no
    /// placement, so channel 0 does nothing.
    pub fn set_binaural(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::binaural::Knob;
        use crate::song::Param as P;
        if value.is_nan() || channel == 0 {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::Azimuth => Knob::Azimuth,
            P::Elevation => Knob::Elevation,
            P::Distance => Knob::Distance,
            P::Orbit => Knob::Orbit,
            P::PosX => Knob::PosX,
            P::PosY => Knob::PosY,
            P::PosZ => Knob::PosZ,
            P::Doppler => Knob::Doppler,
            _ => return,
        };
        self.arm_binaural(channel);
        if let Some(b) = self.channel_mix.get_mut(&channel).and_then(|m| m.bin.as_mut()) {
            b.set(knob, value);
        }
    }

    /// Put a track's strip (channel 0: the mix bus) inside a body, or a
    /// morph from `a` to `b`. Every response is generated here.
    pub fn arm_body(
        &mut self,
        channel: u16,
        a: crate::body::BodyKind,
        b: Option<crate::body::BodyKind>,
    ) {
        let body = Box::new(crate::body::Body::new(self.sample_rate, a, b));
        if channel == 0 {
            self.bus_body = Some(body);
        } else {
            self.strip_mut(channel).body = Some(body);
        }
    }

    /// Turn a body's mix or morph; a strip with no body ignores it (the
    /// parser refuses a body lane without one).
    pub fn set_body(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let slot = if channel == 0 {
            self.bus_body.as_mut()
        } else {
            self.channel_mix.get_mut(&channel).and_then(|m| m.body.as_mut())
        };
        if let Some(b) = slot {
            match param {
                P::BodyMix => b.set_mix(value),
                P::BodyMorph => b.set_morph(value),
                _ => {}
            }
        }
    }

    /// Feed `source`'s raw sound into `channel`'s spectral insert as the
    /// morph target (`spec_from=`).
    pub fn set_spec_source(&mut self, channel: u16, source: u16) {
        if channel == 0 || channel == source {
            return;
        }
        self.arm_spectral(channel);
        if let Some(s) = self.channel_mix.get_mut(&channel).and_then(|m| m.spec.as_mut()) {
            s.set_side(true);
        }
        self.spec_links.retain(|&(c, _)| c != channel);
        self.spec_links.push((channel, source));
        if !self.taps.iter().any(|t| t.channel == source) {
            self.taps.push(Tap {
                channel: source,
                cur: (0.0, 0.0),
                prev: (0.0, 0.0),
            });
        }
    }

    /// A channel's strip, set up at unity on first use.
    fn strip_mut(&mut self, channel: u16) -> &mut ChannelMix {
        let sr = self.sample_rate;
        let fresh = !self.sounded.contains_key(&channel);
        self.channel_mix.entry(channel).or_insert_with(|| {
            let mut m = ChannelMix::new(sr);
            m.fresh = fresh;
            m
        })
    }

    /// Key a strip's duck off another channel's note-ons (`duck_from=`)
    /// instead of every kit's kick.
    pub fn set_duck_key(&mut self, channel: u16, key: DuckKey) {
        let sr = self.sample_rate;
        let m = self.strip_mut(channel);
        m.duck_key = Some(key);
        if key.filter == KeyFilter::Onset {
            m.duck_onset = Some(Box::new(crate::inserts::OnsetDetector::new(sr)));
            if !self.taps.iter().any(|t| t.channel == key.channel) {
                self.taps.push(Tap {
                    channel: key.channel,
                    cur: (0.0, 0.0),
                    prev: (0.0, 0.0),
                });
            }
        }
    }

    /// The strip's duck fires on the song's listed hits (`duck_at=`), not
    /// on every kick.
    pub fn set_duck_listed(&mut self, channel: u16) {
        self.strip_mut(channel).duck_listed = true;
    }

    /// One listed hit (`duck_at=`): the strip's duck fires now.
    pub fn duck_hit(&mut self, channel: u16) {
        if let Some(m) = self.channel_mix.get_mut(&channel) {
            m.trigger_duck();
        }
    }

    /// Give a strip a tempo-synced volume shaper (`shape=`).
    pub fn set_shaper(&mut self, channel: u16, shaper: crate::inserts::Shaper) {
        let beat = self.song_beat;
        let m = self.strip_mut(channel);
        let start = 1.0 - m.shape_depth * (1.0 - shaper.level(beat));
        m.shaper = Some(Box::new((shaper, start)));
    }

    /// The song's beat clock: at this sample the song is at `beat`,
    /// moving at `bpm`. Strip shapers ride it between events.
    pub fn set_song_clock(&mut self, beat: f64, bpm: f64) {
        if beat.is_finite() && bpm.is_finite() && bpm > 0.0 {
            self.song_beat = beat;
            self.beat_step = bpm / 60.0 / self.sample_rate as f64;
            let spb = 1.0 / self.beat_step;
            for m in self.channel_mix.values_mut() {
                if let Some(g) = m.glitch.as_mut() {
                    g.set_tempo(spb);
                }
            }
            if let Some(g) = self.bus_glitch.as_mut() {
                g.set_tempo(spb);
            }
        }
    }

    /// Run the master peak control from this sample on, catching only
    /// overs until a song sets its threshold: a song that limits or clips
    /// anywhere is armed at its downbeat, so engaging later never drops
    /// the look-ahead's 1.5 ms of silence into the middle of the mix.
    pub fn arm_master_peak(&mut self) {
        self.master_peak.arm();
    }

    /// The master clipper's drive, dB (0 = out).
    pub fn set_master_clip(&mut self, db: f32) {
        self.master_peak.set_clip(Param::Clip.clamp(db));
    }

    /// The master limiter's threshold, dBFS (0 = out).
    pub fn set_limit(&mut self, db: f32) {
        self.master_peak.set_threshold(Param::Limit.clamp(db));
    }

    pub fn set_limit_ceiling(&mut self, db: f32) {
        self.master_peak.set_ceiling(Param::LimitCeiling.clamp(db));
    }

    pub fn set_limit_release(&mut self, seconds: f32) {
        self.master_peak.set_release(Param::LimitRelease.clamp(seconds));
    }

    /// Make room for the voices played by id, and wake the voice box if the
    /// song left it out, so that playing them never allocates.
    pub fn open_osc_channels(&mut self) {
        self.vox_absent = false;
        let room = OSC_VOICES + 1;
        self.sounded.reserve(room);
        self.steals.reserve(room);
        self.pending_tune.reserve(room);
        self.held_tune.reserve(room);
        self.held_keys.insert(VOX_CHANNEL, Vec::with_capacity(128));
        for i in 0..OSC_VOICES as u16 {
            self.held_keys.insert(OSC_CHANNEL_BASE + i, Vec::with_capacity(8));
            self.reset_channel(OSC_CHANNEL_BASE + i);
        }
    }

    /// Give `channel` the panel's patch and a strip at rest, for a new voice.
    pub fn reset_channel(&mut self, channel: u16) {
        self.set_channel_params(channel, self.params);
        let strip = ChannelMix::new(self.sample_rate);
        *self.strip_mut(channel) = strip;
    }

    /// Update one parameter on a channel and re-assert it on that
    /// channel's sounding voices — per-track automation. Master effects
    /// and noise fall through to the global path; LFO routing is local.
    pub fn set_channel_param(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        // The glitch inserts: on the track's strip, or unscoped on the bus
        if matches!(
            param,
            P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve
        ) {
            self.set_glitch(channel, param, value);
            return;
        }
        if param.is_granular() {
            self.set_granular(channel, param, value);
            return;
        }
        if param.is_spectral() {
            self.set_spectral(channel, param, value);
            return;
        }
        if param.is_binaural() {
            self.set_binaural(channel, param, value);
            return;
        }
        if param.is_body() {
            self.set_body(channel, param, value);
            return;
        }
        // A strip control lands on the channel's strip. Scoped to a track,
        // the bus compressor's knobs turn that strip's compressor.
        if param.is_strip() || (channel != 0 && param.is_strip_comp_knob()) {
            self.set_track_mix(channel, param, value);
            return;
        }
        if channel == 0 {
            param.apply(self, value);
            return;
        }
        // A sampler track's transport automation lands on its own slot
        if let Some(slot) = slot_for_channel(channel) {
            if self.sampler.set_param(slot, param, value) {
                return;
            }
        }
        // A kit track's 909 knobs turn its own board, no other
        if kit_for_channel(channel).is_some() && self.set_kit_knob(channel, param, value) {
            return;
        }
        // An instrument track's own knobs turn its body
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            // (one rendered ahead has turned it already, on its own engine)
            let elsewhere = self.ahead.get(i).map_or(false, |a| a.is_some());
            if elsewhere && crate::physical::is_instrument_param(param) {
                return;
            }
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                if inst.set_param(param, value) {
                    return;
                }
            }
        }
        let mut p = self
            .channel_params
            .get(&channel)
            .copied()
            .unwrap_or(self.params);
        if param.apply_to_params(&mut p, value) {
            self.channel_params.insert(channel, p);
            self.channel_lfos
                .entry(channel)
                .and_modify(|lfo| lfo.configure(&p))
                .or_insert_with(|| ChannelLfo::new(self.sample_rate, &p));
            for voice in self.voices.iter_mut().filter(|v| v.channel() == channel) {
                voice.apply_params(&p);
            }
            // an instrument's bow and excite gate follow its track's
            // attack and release
            if let Some(i) = crate::physical::instrument_for_channel(channel) {
                if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                    inst.set_gate(crate::physical::Gate {
                        attack: p.attack,
                        release: p.release,
                    });
                }
            }
            if matches!(param, Param::PitchShift) {
                self.update_channel_pitch_shift(channel, p.pitch_shift);
            }
        } else {
            param.apply(self, value);
        }
    }

    /// One pick on a slice track (`slice=N`): a tape head on that slice,
    /// keying any strip ducked off this track as a note-on would.
    pub fn slice_on(&mut self, channel: u16, hit: &crate::sampler::SliceHit) {
        if self.sounded.insert(channel, ()).is_none() {
            if let Some(m) = self.channel_mix.get_mut(&channel) {
                m.fresh = false;
            }
        }
        for m in self.channel_mix.values_mut() {
            if m.duck_key.map_or(false, |k| k.hears(channel, hit.note)) {
                m.trigger_duck();
            }
        }
        if let Some(slot) = slot_for_channel(channel) {
            if let Some((victim, held)) = self.sampler.slice_on(slot, hit) {
                let victim = crate::sampler::SAMPLER_CHANNEL_BASE + victim as u16;
                self.record_steal(victim, channel, held, true);
            }
        }
    }

    pub fn note_on_channel(&mut self, note: u8, velocity: f32, channel: u16) {
        // A tuned note's cents (0 in 12-TET)
        let cents = self.take_tune(channel, note);
        // From its first note on, a channel's fader moves glide
        self.sounded.insert(channel, ());
        if let Some(m) = self.channel_mix.get_mut(&channel) {
            m.fresh = false;
        }
        // `duck_from=` keys: any strip keyed off this channel's notes
        for m in self.channel_mix.values_mut() {
            if m.duck_key.map_or(false, |k| k.hears(channel, note)) {
                m.trigger_duck();
            }
        }
        // The rhythm section is not a keyboard voice: a kit-channel note
        // is a trigger pulse onto that kit's 909 board's trigger bus,
        // velocity riding the accent line
        if kit_for_channel(channel).is_some() {
            // The kick is the sidechain source: every BD trigger, on any
            // kit's board, snaps the duck envelope of every strip that
            // asked to be ducked.
            // Ask the board which voice this note strikes rather than
            // re-deriving the GM row here — the hand-written test used to
            // miss the reserved low sliver's kick (note 0), which is the
            // ONLY kick a Logic user can play, so ducking silently did
            // nothing in the host it was most needed in.
            if DrumVoice::for_note(note) == Some(DrumVoice::Kick) {
                for m in self.channel_mix.values_mut() {
                    if m.duck > 0.0 && m.duck_key.is_none() && !m.duck_listed {
                        m.trigger_duck();
                    }
                }
            }
            if let Some(board) = self.kit_board(channel) {
                board.trigger_note(note, velocity);
            }
            return;
        }
        // Sampler notes start playback heads on their slot's reel; they
        // never claim a keyboard voice
        if let Some(slot) = slot_for_channel(channel) {
            if let Some((victim, held)) = self.sampler.note_on_tuned(slot, note, velocity, cents) {
                let victim = crate::sampler::SAMPLER_CHANNEL_BASE + victim as u16;
                self.record_steal(victim, channel, held, true);
            }
            return;
        }
        // An instrument track's notes strike, pluck or bow its body
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.note_on(note, cents, velocity);
            }
            return;
        }
        // A vox note both speaks (the modulator articulates a syllable)
        // and plays: it falls through to ordinary voice allocation, and
        // those voices become the vocoder's carrier
        if channel == VOX_CHANNEL {
            self.vox.note_on(note, velocity);
        }
        self.note_counter += 1;
        let age = self.note_counter;
        // A fresh press owns the note again; it is no longer the pedal's
        self.sustained[note as usize] = false;
        // Onto the channel's key stack. Whether another key was already
        // down is what makes a mono note legato.
        let keys = self.held_keys.entry(channel).or_default();
        keys.retain(|&k| k != note);
        let key_held = !keys.is_empty();
        keys.push(note);

        // Glide starts from the most recently played note, mono-synth
        // style — EXCEPT within a chord: notes struck together (within
        // ~25 ms) must not swoop in formation from one pitch, which was
        // the old glissando-comedy bug. Chord members start in tune.
        let chord_window = (self.sample_rate * 0.025) as u64;
        let is_chord = self
            .samples_rendered
            .checked_sub(self.last_note_on_sample)
            .map(|d| d < chord_window)
            .unwrap_or(false);
        let glide_from = if is_chord { None } else { self.last_note_cv };
        self.last_note_on_sample = self.samples_rendered;
        self.last_note_cv = Some(crate::voice::note_cv(note) + cents / 1200.0);

        let chan_params = self.channel_patch(channel);

        // Unison: a note may claim several voice CARDS at once. Each card
        // is a distinct circuit — its own V/oct tolerances, drift walk,
        // and stereo position — so a unison stack is an ENSEMBLE of
        // detuned instruments, the analog "thickness" one card cannot make
        // (a lone oscillator into a ladder is inherently thin). Count and
        // spread come from the channel's patch, or the live panel.
        let (unison_count, unison_detune, spread) = match &chan_params {
            Some(p) => (p.unison, p.unison_detune, p.spread),
            None => (
                self.params.unison,
                self.params.unison_detune,
                self.params.spread,
            ),
        };
        let (spread_mode, spread_card) = match &chan_params {
            Some(p) => (p.spread_mode, p.spread_card),
            None => (self.params.spread_mode, self.params.spread_card),
        };
        // A fan track's note takes the lowest slot its held notes leave
        // free (a stack shares its note's slot)
        let fan_slot = (spread_mode >= 0.5).then(|| {
            (0u8..=u8::MAX)
                .find(|&s| {
                    !self.voices.iter().any(|v| {
                        v.is_held() && v.channel() == channel && v.fan_slot() == s
                    })
                })
                .unwrap_or(0)
        });
        let note_position = match fan_slot {
            Some(s) => fan_position(s as u32 + spread_card.max(0.0).round() as u32),
            None => stereo_position(age),
        };
        let count = (unison_count.round() as usize).clamp(1, 4);

        // Mono: the channel's one card stack takes the note. Poly:
        // retrigger every card already holding this note on this channel.
        let reused = if self.is_mono(channel) {
            self.mono_note_on(note, cents, velocity, age, glide_from, channel, key_held)
        } else {
            let mut retriggered = false;
            for voice in self.voices.iter_mut() {
                if voice.is_held() && voice.note == Some(note) && voice.channel() == channel {
                    if let Some(p) = &chan_params {
                        voice.apply_params(p);
                    }
                    voice.set_tune_cents(cents);
                    voice.trigger(note, velocity, age, glide_from);
                    retriggered = true;
                }
            }
            retriggered
        };
        if reused {
            let shift = chan_params
                .as_ref()
                .map_or(self.params.pitch_shift, |p| p.pitch_shift);
            self.update_channel_pitch_shift(channel, shift);
            return;
        }

        for k in 0..count {
            // Symmetric detune spread across the stack (total = detune
            // cents); a single voice sits dead center.
            let offset = if count > 1 {
                unison_detune * (k as f32 / (count - 1) as f32 - 0.5)
            } else {
                0.0
            };
            let mut stack_position = if count > 1 {
                k as f32 / (count - 1) as f32 * 2.0 - 1.0
            } else {
                0.0
            };
            // Swap the outer cards on alternate notes. A fixed component
            // tolerance can then color the stack, but cannot pull an entire
            // performance persistently toward one speaker.
            if age & 1 == 0 {
                stack_position = -stack_position;
            }
            // Prefer a fully idle voice, then the longest-releasing voice,
            // then steal the oldest held voice.
            let idle = self.voices.iter().position(|v| !v.is_active());
            let index = idle
                .or_else(|| {
                    self.voices
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| !v.is_held())
                        .min_by_key(|(_, v)| v.age())
                        .map(|(i, _)| i)
                })
                .or_else(|| {
                    self.voices
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, v)| v.age())
                        .map(|(i, _)| i)
                });

            if let Some(i) = index {
                // Every card was sounding: this note cut one
                if idle.is_none() {
                    let (victim, held) = (self.voices[i].channel(), self.voices[i].is_held());
                    self.record_steal(victim, channel, held, false);
                }
                let handed_over = idle.is_some() && self.voices[i].channel() != channel;
                self.voices[i].set_channel(channel);
                if let Some(p) = &chan_params {
                    self.voices[i].apply_params(p);
                } else if channel == 0 {
                    // Panel voices follow the live global params; a voice
                    // previously claimed by a song channel comes home here
                    let p = self.params;
                    self.voices[i].apply_params(&p);
                }
                if handed_over {
                    self.voices[i].settle_for_new_patch();
                }
                self.voices[i].set_unison_cents(offset);
                self.voices[i].set_tune_cents(cents);
                self.voices[i].set_stereo_position(note_position, stack_position, count, spread);
                self.voices[i].set_fan_slot(fan_slot.unwrap_or(0));
                self.voices[i].trigger(note, velocity, age, glide_from);
            }
        }
        let shift = chan_params
            .as_ref()
            .map_or(self.params.pitch_shift, |p| p.pitch_shift);
        self.update_channel_pitch_shift(channel, shift);
    }

    /// Apply one pitch target to a song channel. A chord voice gets its own
    /// channel, so its glide is independent and can land on an exact tone.
    fn update_channel_pitch_shift(&mut self, channel: u16, semitones: f32) {
        let shift = crate::song::Param::PitchShift.clamp(semitones);
        for voice in self
            .voices
            .iter_mut()
            .filter(|v| v.is_held() && v.channel() == channel)
        {
            voice.set_pitch_shift_semitones(shift);
        }
    }

    /// The channel's own patch snapshot; None for the live panel
    /// (channel 0), whose voices follow `self.params`.
    fn channel_patch(&self, channel: u16) -> Option<ParamValues> {
        if channel > 0 {
            self.channel_params.get(&channel).copied()
        } else {
            None
        }
    }

    fn is_mono(&self, channel: u16) -> bool {
        self.channel_patch(channel)
            .map_or(self.params.mono, |p| p.mono)
    }

    /// A mono channel's sounding card stack, by its age: the newest strike
    /// still active there (every card of a unison stack shares one age).
    fn mono_stack_age(&self, channel: u16) -> Option<u64> {
        self.voices
            .iter()
            .filter(|v| v.channel() == channel && v.is_active())
            .map(|v| v.age())
            .max()
    }

    /// A note on a mono channel, SH-101 style: the channel's one card
    /// stack takes the new pitch — no fresh card, no steal discharge.
    /// With another of the channel's keys still down (`key_held`) the
    /// gate never dropped, so the move is legato and neither envelope
    /// re-strikes; otherwise it is a new gate, and both envelopes
    /// re-attack from the charge their caps still hold (a detached line
    /// flows without dipping). Returns false when the channel has no card
    /// sounding, leaving the note to ordinary allocation.
    #[allow(clippy::too_many_arguments)]
    fn mono_note_on(
        &mut self,
        note: u8,
        cents: f32,
        velocity: f32,
        age: u64,
        glide_from: Option<f32>,
        channel: u16,
        key_held: bool,
    ) -> bool {
        let Some(stack) = self.mono_stack_age(channel) else {
            return false;
        };
        let chan_params = self.channel_patch(channel);
        for voice in self
            .voices
            .iter_mut()
            .filter(|v| v.channel() == channel && v.is_active())
        {
            if voice.age() != stack {
                // A card still sounding from before mono was switched
                // on: the channel owns one stack now
                voice.release();
                continue;
            }
            if let Some(p) = &chan_params {
                voice.apply_params(p);
            }
            voice.set_tune_cents(cents);
            if key_held && voice.is_held() {
                voice.legato(note, age, glide_from);
            } else {
                voice.restrike(note, velocity, age, glide_from);
            }
        }
        true
    }

    /// A guitar track's event (src/guitar): strums, plucks, the fretting hand.
    /// `ahead`: seconds until it is due (a song sends them early); `at`:
    /// the song time it is due, s (part of a note's identity).
    pub fn guitar_event(&mut self, channel: u16, ev: &crate::guitar::GtrEvent, ahead: f64, at: f64) {
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.guitar_event(ev, ahead, at);
            }
        }
    }

    /// A violin track's event (src/strings/violin.rs): bowing, fingers, pizz, vibrato.
    pub fn violin_event(&mut self, channel: u16, ev: &crate::strings::violin::VlnEvent, ahead: f64, at: f64) {
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.violin_event(ev, ahead, at);
            }
        }
    }

    /// A note bend (`C4:2>G3` in a song): the sounding `note` on
    /// `channel` glides `semitones` away from its pitch over `seconds`
    /// (the note's held length), along the channel's `bend_curve`, then
    /// holds there. Keyboard cards and sampler heads bend; a kit hit has
    /// no pitch to bend. Sent right after the note's note-on.
    pub fn bend_note(&mut self, channel: u16, note: u8, semitones: f32, seconds: f32) {
        if !semitones.is_finite() || !seconds.is_finite() || semitones == 0.0 {
            return;
        }
        if kit_for_channel(channel).is_some() {
            return;
        }
        if let Some(slot) = slot_for_channel(channel) {
            let curve = self
                .channel_params
                .get(&channel)
                .map_or(self.params.bend_curve, |p| p.bend_curve);
            self.sampler.bend_note(
                slot,
                note,
                semitones,
                seconds,
                crate::voice::curve_power(curve),
            );
            return;
        }
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            let curve = self
                .channel_params
                .get(&channel)
                .map_or(self.params.bend_curve, |p| p.bend_curve);
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.bend(note, semitones, seconds, crate::voice::curve_power(curve));
            }
            return;
        }
        for voice in self
            .voices
            .iter_mut()
            .filter(|v| v.is_held() && v.channel() == channel && v.note == Some(note))
        {
            voice.start_bend(semitones, seconds);
        }
    }

    /// Release a note on one specific channel only.
    pub fn note_off_channel(&mut self, note: u8, channel: u16) {
        // Drum voices are one-shots fired by their trigger pulse; the
        // gate's falling edge does nothing on the hardware either
        if kit_for_channel(channel).is_some() {
            return;
        }
        if let Some(slot) = slot_for_channel(channel) {
            self.sampler.note_off(slot, note);
            return;
        }
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.note_off(note);
            }
            return;
        }
        // The voice hears the key lift (last one up speaks the coda);
        // the carrier voices release normally below
        if channel == VOX_CHANNEL {
            self.vox.note_off(note);
        }
        if !self.key_up(note, channel) {
            self.release_note(note, |ch| ch == channel);
        }
        if !self.held_tune.is_empty() {
            self.held_tune.retain(|&(c, n, _)| !(c == channel && n == note));
        }
    }

    /// The panel keyboard's key-up. Channel 0's key stack hears it first
    /// (a mono panel may slur back to a key still down); otherwise the
    /// note lets go on every channel holding it.
    pub fn note_off(&mut self, note: u8) {
        if !self.key_up(note, 0) {
            // (a voice played by id answers to its id alone)
            self.release_note(note, |ch| !is_osc_channel(ch));
        }
    }

    /// Lift the pedal and every key: MIDI's all-notes-off.
    pub fn all_notes_off(&mut self) {
        self.set_sustain_pedal(false);
        for note in 0..128 {
            self.note_off(note);
        }
    }

    /// Let go of every gated card sounding `note` on the channels `on`
    /// selects. While the sustain pedal is down, released keys keep
    /// ringing: the release is deferred until the pedal lifts.
    fn release_note(&mut self, note: u8, on: impl Fn(u16) -> bool) {
        let mut cards = self
            .voices
            .iter_mut()
            .filter(|v| v.is_held() && v.note == Some(note) && on(v.channel()));
        if self.pedal_down {
            if cards.next().is_some() {
                self.sustained[note as usize] = true;
            }
            return;
        }
        for voice in cards {
            voice.release();
        }
    }

    /// Take `note` off `channel`'s key stack. On a mono channel, lifting
    /// the SOUNDING key while others are still down returns the voice,
    /// legato, to the newest of them (last-note priority): the gate stays
    /// high, only the CV moves. Returns true when it did; otherwise the
    /// caller releases the note as usual — a mono channel's last key up
    /// (pedal-aware), a held key that was not sounding (nothing holds
    /// it), or any key on a poly channel.
    fn key_up(&mut self, note: u8, channel: u16) -> bool {
        let Some(keys) = self.held_keys.get_mut(&channel) else {
            return false;
        };
        keys.retain(|&k| k != note);
        let Some(back_to) = keys.last().copied() else {
            return false;
        };
        if !self.is_mono(channel) {
            return false;
        }
        let Some(stack) = self.mono_stack_age(channel) else {
            return false;
        };
        let from = Some(crate::voice::note_cv(note) + self.held_cents(channel, note) / 1200.0);
        let back_cents = self.held_cents(channel, back_to);
        let mut moved = false;
        for voice in self.voices.iter_mut().filter(|v| {
            v.is_held() && v.channel() == channel && v.age() == stack && v.note == Some(note)
        }) {
            voice.set_tune_cents(back_cents);
            voice.legato(back_to, stack, from);
            moved = true;
        }
        if moved {
            // The hold capacitor now carries the key it fell back to
            self.last_note_cv = Some(crate::voice::note_cv(back_to) + back_cents / 1200.0);
        }
        moved
    }

    /// Pitch bend in semitones (a wheel typically spans +/-2). Slewed in
    /// render_next so stepped MIDI bend values never zipper.
    pub fn set_pitch_bend(&mut self, semitones: f32) {
        self.bend_target = (semitones.clamp(-24.0, 24.0) / 12.0).exp2();
    }

    pub fn set_pitch_shift(&mut self, semitones: f32) {
        self.params.pitch_shift = Param::PitchShift.clamp(semitones);
        self.update_channel_pitch_shift(0, self.params.pitch_shift);
    }

    /// Mod wheel (CC1, 0..1): performance vibrato on top of the LFO>Pitch
    /// knob — full wheel adds 75 cents of swing.
    pub fn set_mod_wheel(&mut self, value: f32) {
        self.mod_wheel = Param::ModWheel.clamp(value);
    }

    /// Sustain pedal (CC64). On lift, every note released under the pedal
    /// is let go at once.
    pub fn set_sustain_pedal(&mut self, down: bool) {
        self.pedal_down = down;
        if !down {
            for voice in self.voices.iter_mut() {
                if let Some(note) = voice.note {
                    if voice.is_held() && self.sustained[note as usize] {
                        voice.release();
                    }
                }
            }
            self.sustained = [false; 128];
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        // Applied as a smoothed master gain in render_next
        self.params.volume = Param::Volume.clamp(volume);
    }

    pub fn set_output(&mut self, output: f32) {
        self.params.output = Param::Output.clamp(output);
    }

    pub fn set_width(&mut self, width: f32) {
        self.params.width = Param::Width.clamp(width);
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        // `waveform` is the MACRO that sets all three oscillators at once,
        // exactly like the song/patch path (Param::apply_to_params). The
        // per-oscillator setters override afterward. This must also write
        // osc2/osc3 into `self.params`: a channel-0 note-on reconfigures its
        // voice from `self.params` (apply_params), so if only `params.waveform`
        // moved here, oscs 2 and 3 would snap back to their snapshot waveforms
        // on the very next key press and the selector would appear inert.
        self.params.waveform = waveform;
        self.params.osc2_wave = waveform;
        self.params.osc3_wave = waveform;
        for voice in &mut self.voices {
            voice.set_waveform(waveform);
        }
    }

    pub fn set_detune(&mut self, cents: f32) {
        // engine-safety limit, deliberately wider than the table's 0..30
        self.params.detune = cents.clamp(0.0, 50.0);
        for voice in &mut self.voices {
            voice.set_detune(self.params.detune);
        }
    }

    pub fn set_attack(&mut self, attack: f32) {
        self.params.attack = attack;
        for voice in &self.voices {
            voice.envelope.set_attack(attack);
        }
    }

    pub fn set_decay(&mut self, decay: f32) {
        self.params.decay = decay;
        for voice in &self.voices {
            voice.envelope.set_decay(decay);
        }
    }

    pub fn set_sustain(&mut self, sustain: f32) {
        self.params.sustain = sustain;
        for voice in &self.voices {
            voice.envelope.set_sustain(sustain);
        }
    }

    pub fn set_release(&mut self, release: f32) {
        self.params.release = release;
        for voice in &self.voices {
            voice.envelope.set_release(release);
        }
    }

    pub fn set_filter_env_amount(&mut self, octaves: f32) {
        self.params.filter_env_amount = Param::FilterEnvAmount.clamp(octaves);
        for voice in &mut self.voices {
            voice.set_filter_env_amount(self.params.filter_env_amount);
        }
    }

    pub fn set_filter_attack(&mut self, attack: f32) {
        self.params.filter_attack = attack;
        for voice in &self.voices {
            voice.filter_env.set_attack(attack);
        }
    }

    pub fn set_filter_decay(&mut self, decay: f32) {
        self.params.filter_decay = decay;
        for voice in &self.voices {
            voice.filter_env.set_decay(decay);
        }
    }

    pub fn set_filter_sustain(&mut self, sustain: f32) {
        self.params.filter_sustain = sustain;
        for voice in &self.voices {
            voice.filter_env.set_sustain(sustain);
        }
    }

    pub fn set_filter_release(&mut self, release: f32) {
        self.params.filter_release = release;
        for voice in &self.voices {
            voice.filter_env.set_release(release);
        }
    }

    pub fn set_vel_amp(&mut self, depth: f32) {
        self.params.vel_amp = Param::VelAmp.clamp(depth);
        for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
            voice.set_vel_amp(self.params.vel_amp);
        }
    }

    pub fn set_vel_filter(&mut self, octaves: f32) {
        self.params.vel_filter = Param::VelFilter.clamp(octaves);
        for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
            voice.set_vel_filter(self.params.vel_filter);
        }
    }

    pub fn set_filter_cutoff(&mut self, cutoff: f32) {
        self.params.cutoff = cutoff;
        for voice in &mut self.voices {
            voice.set_filter_cutoff(cutoff);
        }
    }

    pub fn set_filter_resonance(&mut self, resonance: f32) {
        self.params.resonance = resonance;
        for voice in &mut self.voices {
            voice.set_filter_resonance(resonance);
        }
    }

    pub fn set_filter_drive(&mut self, drive: f32) {
        self.params.drive = drive;
        for voice in &mut self.voices {
            voice.filter.set_drive(drive);
        }
    }

    pub fn set_filter_saturation(&mut self, saturation: f32) {
        self.params.saturation = saturation;
        for voice in &mut self.voices {
            voice.filter.set_saturation(saturation);
        }
    }

    pub fn set_hpf_cutoff(&mut self, cutoff: f32) {
        self.params.hpf_cutoff = Param::HpfCutoff.clamp(cutoff);
        for voice in &mut self.voices {
            voice.hpf.set_cutoff(self.params.hpf_cutoff);
        }
    }

    pub fn set_fuzz(&mut self, amount: f32) {
        self.params.fuzz = Param::FuzzAmount.clamp(amount);
        self.fuzz.set_amount(self.params.fuzz);
    }

    pub fn set_noise(&mut self, level: f32) {
        self.params.noise = Param::NoiseLevel.clamp(level);
    }

    pub fn set_spring(&mut self, wet: f32) {
        self.params.spring = Param::SpringWet.clamp(wet);
        self.spring.set_wet(self.params.spring);
    }

    pub fn set_osc1_mix_component(&mut self, which: usize, level: f32) {
        // the four converter levels share MixSaw's 0..1 table row
        let level = Param::MixSaw.clamp(level);
        match which {
            0 => self.params.mix_saw = level,
            1 => self.params.mix_pulse = level,
            2 => self.params.mix_tri = level,
            _ => self.params.mix_sine = level,
        }
        let mix = [
            self.params.mix_saw,
            self.params.mix_pulse,
            self.params.mix_tri,
            self.params.mix_sine,
        ];
        for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
            voice.set_osc1_mix(mix);
        }
    }

    pub fn set_pulse_width(&mut self, width: f32) {
        self.params.pulse_width = Param::PulseWidth.clamp(width);
        for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
            voice.set_pulse_width(self.params.pulse_width);
        }
    }

    pub fn set_sub(&mut self, level: f32) {
        self.params.sub = Param::SubLevel.clamp(level);
        for voice in &mut self.voices {
            voice.set_sub_level(self.params.sub);
        }
    }

    pub fn set_osc_wave(&mut self, which: usize, waveform: Waveform) {
        match which {
            1 => self.params.osc2_wave = waveform,
            2 => self.params.osc3_wave = waveform,
            _ => return,
        }
        for voice in &mut self.voices {
            voice.set_osc_waveform(which, waveform);
        }
    }

    pub fn set_osc_pitch(&mut self, which: usize, semitones: f32) {
        // oscillators 2 and 3 share Osc2Pitch's table row
        let semitones = Param::Osc2Pitch.clamp(semitones);
        match which {
            1 => self.params.osc2_pitch = semitones,
            2 => self.params.osc3_pitch = semitones,
            _ => return,
        }
        for voice in &mut self.voices {
            voice.set_osc_pitch(which, semitones);
        }
    }

    pub fn set_osc_level(&mut self, which: usize, level: f32) {
        let level = Param::Osc2Level.clamp(level);
        match which {
            1 => self.params.osc2_level = level,
            2 => self.params.osc3_level = level,
            _ => return,
        }
        for voice in &mut self.voices {
            voice.set_osc_level(which, level);
        }
    }

    pub fn set_circuit(&mut self, model: CircuitModel) {
        self.params.circuit = model;
        for voice in &mut self.voices {
            voice.set_circuit(model);
        }
    }

    pub fn set_key_track(&mut self, amount: f32) {
        self.params.key_track = Param::KeyTrack.clamp(amount);
        for voice in &mut self.voices {
            voice.set_key_track(self.params.key_track);
        }
    }

    pub fn set_osc_fm(&mut self, amount: f32) {
        self.params.osc_fm = Param::OscFm.clamp(amount);
        for voice in &mut self.voices {
            voice.set_fm_amount(self.params.osc_fm);
        }
    }

    pub fn set_ui_octave(&mut self, oct: f32) {
        self.params.ui_octave = Param::UiOctave.clamp(oct);
    }

    pub fn set_sync(&mut self, on: bool) {
        self.params.sync = on;
        for voice in &mut self.voices {
            voice.set_sync(on);
        }
    }

    pub fn set_ring(&mut self, amount: f32) {
        self.params.ring = Param::RingAmount.clamp(amount);
        for voice in &mut self.voices {
            voice.set_ring(self.params.ring);
        }
    }

    pub fn set_glide(&mut self, seconds: f32) {
        // Seconds per OCTAVE of travel: the SH-101/303-style linear CV
        // slew. A semitone snaps, a leap takes proportionally longer, and
        // the pitch arrives exactly (no RC tail).
        self.params.glide = seconds.clamp(0.0, 5.0);
        let rate = if self.params.glide < 1e-3 {
            1.0
        } else {
            1.0 / (self.params.glide * self.sample_rate)
        };
        for voice in &mut self.voices {
            voice.set_glide_rate(rate);
        }
    }

    /// The panel's kick-bass, wall and riser controls (pitch envelope, key
    /// sync, drive stage, supersaw, noise oscillator, bend curve): one
    /// path, since each is a plain snapshot value its cards read through
    /// `Voice::apply_sources`.
    pub fn set_source_param(&mut self, param: Param, value: f32) {
        let mut p = self.params;
        if param.apply_to_params(&mut p, param.clamp(value)) {
            self.params = p;
            for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
                voice.apply_sources(&p);
            }
        }
    }

    /// Mono voice mode for the panel. Nothing is cut when it flips: the
    /// key stack is consulted only while the channel is mono, so notes
    /// already sounding release by whichever rule holds at their key-up.
    pub fn set_mono(&mut self, on: bool) {
        self.params.mono = on;
    }

    pub fn set_lfo_rate(&mut self, rate: f32) {
        self.params.lfo_rate = Param::LfoRate.clamp(rate);
        self.lfo.set_rate(self.params.lfo_rate);
    }

    pub fn set_lfo_shape(&mut self, shape: f32) {
        self.params.lfo_shape = Param::LfoShape.clamp(shape);
        self.lfo.set_shape(self.params.lfo_shape);
    }

    pub fn set_lfo_pitch(&mut self, cents: f32) {
        self.params.lfo_pitch = Param::LfoPitch.clamp(cents);
    }

    pub fn set_lfo_filter(&mut self, octaves: f32) {
        self.params.lfo_filter = Param::LfoFilter.clamp(octaves);
    }

    pub fn set_lfo_pwm(&mut self, depth: f32) {
        self.params.lfo_pwm = Param::LfoPwm.clamp(depth);
    }

    // --- The voice box --------------------------------------------------

    /// Speak a syllable ahead of its note (the vowel-on-the-beat lead):
    /// the onset consonants start now; the vox note-on that follows
    /// pitches and holds the nucleus.
    pub fn vox_speak(&mut self, phones: &[LyricPhone], boundary: Boundary, note: u8, velocity: f32) {
        self.vox.speak(phones, boundary, note, velocity);
    }

    /// Load a recorded modulator (any voice) for the vocoder.
    pub fn set_vox_wav(&mut self, samples: &[f32], source_rate: u32) {
        self.vox.set_wav(samples, source_rate);
    }

    // --- Tuned notes ----------------------------------------------------

    /// The next note-on of `note` on `channel` sounds `cents` away from
    /// the key's 12-TET pitch (a song's tuning, tuning.rs).
    pub fn set_note_tune(&mut self, channel: u16, note: u8, cents: f32) {
        let cents = if cents.is_finite() { cents.clamp(-2400.0, 2400.0) } else { 0.0 };
        self.pending_tune.retain(|&(c, n, _)| !(c == channel && n == note));
        self.pending_tune.push((channel, note, cents));
    }

    /// The cents a key is tuned to: taken from the pending note-on (and
    /// remembered while it is held), or 0.
    fn take_tune(&mut self, channel: u16, note: u8) -> f32 {
        if self.pending_tune.is_empty() && self.held_tune.is_empty() {
            return 0.0;
        }
        self.held_tune.retain(|&(c, n, _)| !(c == channel && n == note));
        match self.pending_tune.iter().position(|&(c, n, _)| c == channel && n == note) {
            Some(i) => {
                let (_, _, cents) = self.pending_tune.swap_remove(i);
                self.held_tune.push((channel, note, cents));
                cents
            }
            None => 0.0,
        }
    }

    /// A held key's cents (0 for a 12-TET key).
    fn held_cents(&self, channel: u16, note: u8) -> f32 {
        self.held_tune
            .iter()
            .find(|&&(c, n, _)| c == channel && n == note)
            .map_or(0.0, |t| t.2)
    }

    // --- The tape deck --------------------------------------------------

    /// Build instrument `index` (channel INSTRUMENT_CHANNEL_BASE + index)
    /// for a song's `string` / `modal=` track, and tap its excite source.
    pub fn set_instrument(&mut self, index: usize, spec: &crate::physical::InstrumentSpec) {
        if index >= crate::physical::MAX_INSTRUMENTS {
            return;
        }
        if self.instruments.len() <= index {
            self.instruments.resize_with(index + 1, || None);
        }
        let channel = crate::physical::INSTRUMENT_CHANNEL_BASE + index as u16;
        let p = *self
            .channel_params
            .entry(channel)
            .or_insert_with(ParamValues::default);
        let mut inst = crate::physical::Instrument::new(spec, self.sample_rate);
        inst.set_gate(crate::physical::Gate {
            attack: p.attack,
            release: p.release,
        });
        if let Some(src) = spec.excite {
            if !self.taps.iter().any(|t| t.channel == src) {
                self.taps.push(Tap {
                    channel: src,
                    cur: (0.0, 0.0),
                    prev: (0.0, 0.0),
                });
            }
        }
        self.instruments[index] = Some(Box::new(inst));
    }

    /// An instrument knob with no track prefix: every instrument that has it.
    pub fn set_instrument_all(&mut self, param: Param, value: f32) {
        for inst in self.instruments.iter_mut().flatten() {
            inst.set_param(param, value);
        }
    }

    /// Load a reel + transport into a sampler slot (song registration).
    pub fn set_sampler_slot(&mut self, index: usize, slot: SamplerSlot) {
        self.sampler.set_slot(index, slot);
    }

    /// Un-addressed (global / MIDI CC) sampler automation: every slot.
    pub fn set_sampler_all(&mut self, param: crate::song::Param, value: f32) {
        for i in 0..crate::sampler::MAX_SLOTS {
            self.sampler.set_param(i, param, value);
        }
    }

    pub fn set_vox_level(&mut self, v: f32) {
        self.params.vox_level = Param::VoxLevel.clamp(v);
        self.vox.set_level(self.params.vox_level);
    }

    pub fn set_vox_dry(&mut self, v: f32) {
        self.params.vox_dry = Param::VoxDry.clamp(v);
        self.vox.set_dry(self.params.vox_dry);
    }

    pub fn set_vox_clarity(&mut self, v: f32) {
        self.params.vox_clarity = Param::VoxClarity.clamp(v);
        self.vox.set_clarity(self.params.vox_clarity);
    }

    pub fn set_vox_pitch(&mut self, samples: &[f32], source_rate: u32) {
        self.vox.set_pitch_curve(samples, source_rate);
    }

    pub fn set_vox_breath(&mut self, v: f32) {
        self.params.vox_breath = Param::VoxBreath.clamp(v);
        self.vox.source.set_breath(self.params.vox_breath);
    }

    pub fn set_vox_vibrato(&mut self, v: f32) {
        self.params.vox_vibrato = Param::VoxVibrato.clamp(v);
        self.vox.source.set_vibrato(self.params.vox_vibrato);
    }

    pub fn set_vox_mode(&mut self, v: f32) {
        // 0 TalkBox / 1 studio vocoder / 2 Talker (LPC) / 3 spectral.
        // (A hand-written clamp here once stopped at 1.0, silently
        // rerouting circuits 2 and 3 — bounds now come from the table.)
        self.params.vox_mode = Param::VoxModeSel.clamp(v);
        self.vox.set_mode(crate::vocoder::VocoderMode::from_value(
            self.params.vox_mode,
        ));
    }

    /// The voice's throat, semitones (0 = as spoken or recorded).
    pub fn set_vox_formant(&mut self, v: f32) {
        self.vox.set_formant(Param::VoxFormant.clamp(v));
    }

    pub fn set_vox_intonation(&mut self, v: f32) {
        self.params.vox_intonation = Param::VoxIntonation.clamp(v);
        self.vox.source.set_intonation(self.params.vox_intonation);
    }

    /// One sample of the recordings alone, unheard: the tape deck's heads
    /// and the voice box's modulator move on, nothing else does. A song cut
    /// to start in its middle (audition.rs) runs them up to the cut.
    pub(crate) fn run_recordings(&mut self) {
        let mut out = [(0.0f32, 0.0f32); crate::sampler::MAX_SLOTS];
        self.sampler.render_next_slots(self.bend_ratio, &mut out);
        self.vox.process(0.0);
    }

    /// Leave the voice box out of a render that never sends it a note or a
    /// syllable. At rest it computes a silent throat through every band of
    /// the vocoder, twenty-odd filters a sample, to put out zero.
    pub(crate) fn leave_out_vox(&mut self) {
        self.vox_absent = true;
    }

    /// Render instrument `index` elsewhere: `desk_next` takes its samples
    /// from `feed_ahead` from now on.
    pub(crate) fn set_ahead(&mut self, index: usize) {
        if self.ahead.len() <= index {
            self.ahead.resize(index + 1, None);
        }
        self.ahead[index] = Some(None);
    }

    /// The sample instrument `index` plays next (None: it is silent).
    #[inline]
    pub(crate) fn feed_ahead(&mut self, index: usize, sample: Option<(f32, f32)>) {
        self.ahead[index] = Some(sample);
    }

    /// One sample of instrument `index` alone, for an engine that renders
    /// it ahead of the desk; the same skip the desk itself makes.
    #[inline]
    pub(crate) fn instrument_next(&mut self, index: usize) -> Option<(f32, f32)> {
        let inst = self.instruments[index].as_mut()?;
        let ch = crate::physical::INSTRUMENT_CHANNEL_BASE + index as u16;
        if inst.is_silent() && !self.channel_mix.get(&ch).map_or(false, |m| m.rings_on()) {
            return None;
        }
        Some(inst.render(0.0))
    }

    /// Whether a channel's strip runs on through silence.
    pub(crate) fn strip_rings(&self, channel: u16) -> bool {
        self.channel_mix.get(&channel).map_or(false, |m| m.rings_on())
    }

    /// Run a strip through silence whatever is in it: an engine rendering
    /// an instrument ahead does not build the desk's inserts, but must skip
    /// the same samples the desk would.
    pub(crate) fn hold_strip_open(&mut self, channel: u16) {
        self.strip_mut(channel).held_open = true;
    }

    /// Tap these channels after their strips from now on.
    pub(crate) fn tap_stems(&mut self, channels: &[u16]) {
        self.stems = Some(Box::new(Stems {
            of: channels.iter().enumerate().map(|(i, &c)| (c, i)).collect(),
            frames: vec![BusFrame::default(); channels.len()],
        }));
    }

    /// Each tapped channel's part of the last `desk_next`.
    pub(crate) fn stem_frames(&self) -> &[BusFrame] {
        self.stems.as_ref().map_or(&[], |s| &s.frames)
    }

    pub fn render_next(&mut self) -> (f32, f32) {
        let desk = self.desk_next();
        let master = self.master_effects(desk);
        self.master_out(master)
    }

    /// Every source and its strip, summed: all of the engine that listens
    /// to itself (the rail, the bleed, the cross-track routes).
    #[inline]
    pub(crate) fn desk_next(&mut self) -> BusFrame {
        if let Some(t) = self.stems.as_mut() {
            t.frames.fill(BusFrame::default());
        }
        self.samples_rendered = self.samples_rendered.wrapping_add(1);
        for t in self.taps.iter_mut() {
            t.prev = t.cur;
            t.cur = (0.0, 0.0);
        }
        // One shared noise generator distributed to every active voice
        // (903A / Juno-106 architecture) — filtered per voice, gated by
        // each voice's envelope, but a single correlated source
        self.noise_gain += (self.params.noise - self.noise_gain) * self.knob_smooth_k;
        let noise = if self.noise_gain > 1e-4 {
            // ARP spec: noise is ~20 V p-p at full level, twice program
            self.noise_source.next() * self.noise_gain * 0.8 * PROGRAM_V
        } else {
            0.0
        };

        // One global LFO drives every voice together — vibrato in CV space
        // (an exponential frequency ratio), filter in octaves, PWM on the
        // pulse comparator threshold
        let lfo = self.lfo.next();
        // Pitch bend slews (~10 ms) toward its target; mod wheel adds
        // performance vibrato on top of the patch's own LFO>Pitch depth
        self.bend_ratio += (self.bend_target - self.bend_ratio) * self.bend_smooth_k;
        // Each channel computes its modulation once, shared by all its
        // voices. Keep advancing generators even while their cards sleep.
        for channel in self.channel_lfos.values_mut() {
            let sample = channel.generator.next();
            let cents = channel.depths.0 + self.mod_wheel * 75.0;
            channel.modulation = (
                (sample * cents / 1200.0).exp2() * self.bend_ratio,
                sample * channel.depths.1,
                sample * channel.depths.2,
            );
        }
        let vibrato_cents = self.params.lfo_pitch + self.mod_wheel * 75.0;
        let panel_pitch_mult = if vibrato_cents > 0.01 {
            (lfo * vibrato_cents / 1200.0).exp2() * self.bend_ratio
        } else {
            self.bend_ratio
        };
        let lfo_cutoff_oct = lfo * self.params.lfo_filter;
        // Each voice holds its own base width (per-channel patches); only
        // the shared LFO's swing travels from here
        let pw_offset = lfo * self.params.lfo_pwm;

        // The shared chassis: rail sag/ripple driven by last sample's summed
        // current draw, warm-up heat — read by every voice this sample
        let substrate = self.substrate.step(self.prev_current);

        // Each card's neighbor bleed (capacitive: the neighbor's
        // differentiated pre-filter node from last sample)
        let mut deltas = [0.0f32; 16];
        let n = self.voices.len().min(16);
        for (i, voice) in self.voices.iter().enumerate().take(16) {
            deltas[i] = voice.prefilter_delta();
        }

        // Listening strips get their sources' sound from the last sample
        // (whatever order the channels render in)
        for &(dst, src) in &self.spec_links {
            let v = self.taps.iter().find(|t| t.channel == src).map_or((0.0, 0.0), |t| t.prev);
            if let Some(m) = self.channel_mix.get_mut(&dst) {
                m.side = v;
            }
        }

        // Advance every mixer strip once per sample: smoothed gain and
        // pan (no zipper under automation), duck envelopes breathing back
        let knob_k = self.knob_smooth_k;
        let beat = self.song_beat;
        for m in self.channel_mix.values_mut() {
            m.cur_gain += (m.gain - m.cur_gain) * knob_k;
            m.cur_pan += (m.pan - m.cur_pan) * knob_k;
            // an onset key hears its source's last whole sample
            if let (Some(d), Some(k)) = (m.duck_onset.as_mut(), m.duck_key) {
                const TO_BUS: f32 = 0.7 / PROGRAM_V;
                let (l, r) = self
                    .taps
                    .iter()
                    .find(|t| t.channel == k.channel)
                    .map_or((0.0, 0.0), |t| t.prev);
                if d.step(0.5 * (l + r) * TO_BUS) {
                    m.trigger_duck();
                }
            }
            m.advance_duck();
            m.advance_shaper(beat);
        }
        self.song_beat += self.beat_step;
        // Cross-track routes read last sample's taps (xmod.rs)
        self.gather_routes();

        let mut left = 0.0;
        let mut right = 0.0;
        let mut sends = SendBus::default();
        // Voices on the vox channel never reach the bus directly: they
        // are the vocoder's carrier, and only what the speech lets
        // through comes back
        let mut carrier = 0.0;
        // The performance line: when a vox pitch curve is playing, it IS
        // the carrier's pitch — portamento, scoops and vibrato included
        let vox_cv = self.vox.pitch_cv();
        // Gather what each waking card needs this sample. Every coupling
        // BETWEEN cards runs through last sample's state (the bleed deltas,
        // the rail sag), already read above — so from here the cards are
        // independent of one another, and may render on several cores.
        let count = self.voices.len();
        self.card_in.resize(count, CardIn::default());
        self.card_out.resize(count, None);
        for (i, voice) in self.voices.iter().enumerate() {
            if voice.channel() != VOX_CHANNEL && voice.is_sleeping() {
                continue;
            }
            let (mut pitch_mult, mut cutoff_mod, pwm_mod) = self
                .channel_lfos
                .get(&voice.channel())
                .map_or((panel_pitch_mult, lfo_cutoff_oct, pw_offset), |channel| {
                    channel.modulation
                });
            // FM and filter FM from another track, this sample
            let mut fm_os = false;
            if self.routes.is_some() {
                if let Some(x) = self
                    .channel_mix
                    .get(&voice.channel())
                    .and_then(|m| m.xmod.as_ref())
                {
                    pitch_mult *= x.pitch_ratio;
                    cutoff_mod += x.cutoff_oct;
                    fm_os = x.fm_routed;
                }
            }
            self.card_in[i] = CardIn {
                pitch_mult,
                cutoff_mod,
                pwm_mod,
                bleed: deltas[(i + n - 1) % n.max(1)] * CROSSTALK,
                fm_os,
            };
        }
        let shared = CardShared {
            noise,
            substrate,
            vox_cv,
        };
        match &self.card_pool {
            Some(pool) => pool.run(&mut self.voices, &self.card_in, &mut self.card_out, shared),
            None => run_cards(&mut self.voices, &self.card_in, &mut self.card_out, &shared),
        }
        // Sum in voice order on this thread, as the serial loop always
        // did: the strips (their compressors, the sends) and the bus see
        // exactly the same sequence of additions.
        for i in 0..count {
            let Some((l, r)) = self.card_out[i] else {
                continue;
            };
            let ch = self.voices[i].channel();
            // (the vox carrier is never heard: the vox channel taps its
            // vocoded output, below)
            if ch != VOX_CHANNEL && !self.taps.is_empty() {
                tap_add(&mut self.taps, ch, l, r);
            }
            if ch == VOX_CHANNEL {
                carrier += l + r;
            } else if self.solo.as_ref().map_or(true, |s| s.contains(&ch))
                || self.channel_mix.get(&ch).map_or(false, |m| m.xmod.is_some())
            {
                // (a routed strip sums its cards even when a stem bounce
                // leaves it unheard: the tracks it drives still hear it)
                match self.channel_mix.get_mut(&ch) {
                    // a strip with memory takes the channel's sum, below
                    Some(m) if m.stateful() => {
                        m.voice_sum.0 += l;
                        m.voice_sum.1 += r;
                        m.voice_fed = true;
                    }
                    _ => onto_desk(
                        &mut self.channel_mix,
                        &mut self.buses,
                        &mut self.stems,
                        ch,
                        (l, r),
                        &mut sends,
                        &mut left,
                        &mut right,
                    ),
                }
            }
        }
        // Voice channels whose strips have memory: the channel's summed
        // cards, once a sample, silence included (an EQ rings out, a
        // compressor releases in real time)
        for (&ch, m) in self.channel_mix.iter_mut() {
            let heard = self.solo.as_ref().map_or(true, |s| s.contains(&ch));
            if m.voice_fed && m.stateful() && (heard || m.xmod.is_some()) {
                let (l, r) = std::mem::take(&mut m.voice_sum);
                if heard {
                    let mut own = SendBus::default();
                    let (l, r) = strip_one(m, l, r, &mut own);
                    sends.add(&own);
                    if let Some(t) = self.stems.as_mut() {
                        if let Some(&i) = t.of.get(&ch) {
                            t.frames[i] = BusFrame { left: l, right: r, sends: own, mix_gain: None };
                        }
                    }
                    mix_out(&mut self.buses, ch, l, r, &mut left, &mut right);
                } else {
                    strip_one(m, l, r, &mut SendBus::default());
                }
            }
        }

        // The voice box: speech (formant voice or recorded wav) vocoding
        // the carrier, plus however much raw voice vox_dry lets out. Mono,
        // center — one mouth (with its own strip on the desk).
        // (a song that never speaks leaves it out: it would add zeros)
        if !self.vox_absent {
            let vox_out = self.vox.process(carrier);
            if !self.taps.is_empty() {
                tap_add(&mut self.taps, VOX_CHANNEL, vox_out, vox_out);
            }
            if self.solo.as_ref().map_or(true, |s| s.contains(&VOX_CHANNEL)) {
                onto_desk(
                    &mut self.channel_mix,
                    &mut self.buses,
                    &mut self.stems,
                    VOX_CHANNEL,
                    (vox_out, vox_out),
                    &mut sends,
                    &mut left,
                    &mut right,
                );
            } else {
                strip_unheard(&mut self.channel_mix, VOX_CHANNEL, vox_out, vox_out);
            }
        }

        // The rhythm section renders on the same bus, in the same volts.
        // It shares everything downstream — summing amp slew, fuzz,
        // reverbs, chorus, tape — and its current draw loads the same
        // rail, so a hard kick microscopically sags every oscillator:
        // the drum machine is IN the instrument, not beside it.
        let (dl, dr) = self.drums.render_next();
        if !self.taps.is_empty() {
            tap_add(&mut self.taps, DRUM_CHANNEL, dl, dr);
        }
        if self.solo.as_ref().map_or(true, |s| s.contains(&DRUM_CHANNEL)) {
            onto_desk(
                &mut self.channel_mix,
                &mut self.buses,
                &mut self.stems,
                DRUM_CHANNEL,
                (dl, dr),
                &mut sends,
                &mut left,
                &mut right,
            );
        } else {
            strip_unheard(&mut self.channel_mix, DRUM_CHANNEL, dl, dr);
        }
        // Every further kit track's board, each through its own strip
        for (ch, board) in self.kits.iter_mut() {
            let (dl, dr) = board.render_next();
            if !self.taps.is_empty() {
                tap_add(&mut self.taps, *ch, dl, dr);
            }
            if self.solo.as_ref().map_or(true, |s| s.contains(ch)) {
                onto_desk(
                    &mut self.channel_mix,
                    &mut self.buses,
                    &mut self.stems,
                    *ch,
                    (dl, dr),
                    &mut sends,
                    &mut left,
                    &mut right,
                );
            } else {
                strip_unheard(&mut self.channel_mix, *ch, dl, dr);
            }
        }

        // The tape deck too: same bus, same volts, same rail load — and
        // its varispeed follows the shared bend/vibrato bus, so the pitch
        // wheel bends tape and oscillators together. One strip for the
        // whole deck (its slots keep their own smp_gain/smp_pan).
        // Every sample track gets a REAL strip: per-slot buckets, each
        // through its own channel's gain/pan/sends/duck.
        let mut slot_out = [(0.0f32, 0.0f32); crate::sampler::MAX_SLOTS];
        self.sampler
            .render_next_slots(panel_pitch_mult, &mut slot_out);
        for (i, &(sl, sr)) in slot_out.iter().enumerate() {
            let ch = crate::sampler::SAMPLER_CHANNEL_BASE + i as u16;
            if !self.taps.is_empty() {
                tap_add(&mut self.taps, ch, sl, sr);
            }
            // A silent slot skips its strip, except one with an EQ or a
            // drive stage, which runs on so its filters ring out, and a
            // routed one, which lends (or takes) a signal every sample
            if sl == 0.0
                && sr == 0.0
                && !self
                    .channel_mix
                    .get(&ch)
                    .map_or(false, |m| m.rings_on())
            {
                continue;
            }
            if self.solo.as_ref().map_or(true, |s| s.contains(&ch)) {
                onto_desk(
                    &mut self.channel_mix,
                    &mut self.buses,
                    &mut self.stems,
                    ch,
                    (sl, sr),
                    &mut sends,
                    &mut left,
                    &mut right,
                );
            } else {
                strip_unheard(&mut self.channel_mix, ch, sl, sr);
            }
        }

        // The instruments: each body hears its excite track (this sample's,
        // or the last sample's for an instrument further down the list),
        // then rings through its own strip
        for i in 0..self.instruments.len().max(self.ahead.len()) {
            let ch = crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16;
            // (one rendered ahead has already decided whether it is silent)
            if let Some(Some(sample)) = self.ahead.get(i) {
                let Some((il, ir)) = *sample else { continue };
                self.instrument_out(ch, il, ir, &mut sends, &mut left, &mut right);
                continue;
            }
            let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) else {
                continue;
            };
            let input = match inst.excite {
                Some(src) => self.taps.iter().find(|t| t.channel == src).map_or(0.0, |t| {
                    let later = crate::physical::instrument_for_channel(src).map_or(false, |j| j >= i);
                    let (l, r) = if later { t.prev } else { t.cur };
                    0.5 * (l + r)
                }),
                None => 0.0,
            };
            // a silent body skips its strip, as a silent tape slot does
            // (an EQ, drive or glitch rings on; a routed strip runs always)
            if inst.is_silent()
                && input == 0.0
                && !self.channel_mix.get(&ch).map_or(false, |m| m.rings_on())
            {
                continue;
            }
            let (il, ir) = inst.render(input);
            self.instrument_out(ch, il, ir, &mut sends, &mut left, &mut right);
        }

        // The group buses: each member's strip output summed, through the
        // bus's own strip, onto the mix (its sends join the members')
        if let Some(b) = self.buses.as_mut() {
            for i in 0..b.chans.len() {
                let ch = b.chans[i];
                let (l, r) = std::mem::take(&mut b.acc[i]);
                if !self.taps.is_empty() {
                    tap_add(&mut self.taps, ch, l, r);
                }
                // (a bus never sounds a note, so its fader glides from the
                // first sample on rather than waiting for one)
                if let Some(m) = self.channel_mix.get_mut(&ch) {
                    m.fresh = false;
                }
                if self.solo.as_ref().map_or(true, |s| s.contains(&ch)) {
                    let mut own = SendBus::default();
                    let (l, r) = strip(&mut self.channel_mix, ch, l, r, &mut own);
                    sends.add(&own);
                    if let Some(t) = self.stems.as_mut() {
                        if let Some(&i) = t.of.get(&ch) {
                            t.frames[i] = BusFrame { left: l, right: r, sends: own, mix_gain: None };
                        }
                    }
                    left += l;
                    right += r;
                } else {
                    strip_unheard(&mut self.channel_mix, ch, l, r);
                }
            }
        }

        // What the supply just delivered — next sample's rail load
        // (normalized back from volts so the substrate scale is unchanged)
        self.prev_current = (left.abs() + right.abs()) / PROGRAM_V;

        // `bus mix`: the finished mix's own fader, duck and step gate, read
        // with every other strip's and applied at the end of the chain
        let mix_gain = match self.mix_strip {
            true => self.channel_mix.get_mut(&MIX_CHANNEL).map(|m| {
                m.fresh = false;
                let mut g = m.cur_gain * (1.0 - m.duck * m.duck_env);
                if let Some(sh) = m.shaper.as_ref() {
                    g *= sh.1;
                }
                g
            }),
            false => None,
        };
        if let Some(t) = self.stems.as_mut() {
            for f in &mut t.frames {
                f.mix_gain = mix_gain;
            }
        }
        BusFrame { left, right, sends, mix_gain }
    }

    /// An instrument's sample: its tap, its strip, the mix.
    #[inline]
    fn instrument_out(
        &mut self,
        ch: u16,
        il: f32,
        ir: f32,
        sends: &mut SendBus,
        left: &mut f32,
        right: &mut f32,
    ) {
        if !self.taps.is_empty() {
            tap_add(&mut self.taps, ch, il, ir);
        }
        if self.solo.as_ref().map_or(true, |s| s.contains(&ch)) {
            onto_desk(
                &mut self.channel_mix,
                &mut self.buses,
                &mut self.stems,
                ch,
                (il, ir),
                sends,
                left,
                right,
            );
        } else {
            strip_unheard(&mut self.channel_mix, ch, il, ir);
        }
    }

    /// The summing amp and the effects: the master chain's first half.
    #[inline]
    pub(crate) fn master_effects(&mut self, desk: BusFrame) -> MasterFrame {
        let BusFrame { mut left, mut right, sends, mix_gain } = desk;
        // Smoothed master gain: fixed headroom, no zipper on volume automation
        // The summing amp sees the full multi-voice swing IN VOLTS; its
        // finite slew rate shaves only the hottest, fastest edges
        // (transient intermodulation). Volts convert to sample units here,
        // once, at the bus — nowhere else.
        left = self.slew_left.process(left);
        right = self.slew_right.process(right);
        self.gain += (self.params.volume - self.gain) * self.gain_smooth_k;
        let g = self.gain * 0.7 / PROGRAM_V;
        left *= g;
        right *= g;

        // Fuzz first (a pedal in front of everything), then the spring, the
        // echo, the reverb and the chorus — each fed its per-track send bus
        // at unity alongside the global knob. The echo sits before the
        // reverb so its repeats are in the same room as the notes they
        // answer. Tape sits last, as if the whole mix were bounced to
        // cassette.
        let s = sends;
        let (left, right) = self.fuzz.process(left, right);
        // The granular send's cloud comes back onto the bus here, so its
        // grains sit in the same spring, echo and room as the notes
        let (left, right) = match self.send_gran.as_mut() {
            Some(c) => {
                let (cl, cr) = c.process_send(s.gran.0 * g, s.gran.1 * g);
                (left + cl, right + cr)
            }
            None => (left, right),
        };
        let (left, right) =
            self.spring
                .process_with_send(left, right, s.spring.0 * g, s.spring.1 * g);
        let (left, right) = self
            .echo
            .process_with_send(left, right, s.echo.0 * g, s.echo.1 * g);
        let (left, right) =
            self.reverb
                .process_with_send(left, right, s.reverb.0 * g, s.reverb.1 * g);
        let (left, right) =
            self.chorus
                .process_with_send(left, right, s.chorus.0 * g, s.chorus.1 * g);
        MasterFrame { left, right, mix_gain }
    }

    /// The bus compressor, the tape and the output stage: the master
    /// chain's second half.
    #[inline]
    pub(crate) fn master_out(&mut self, frame: MasterFrame) -> (f32, f32) {
        let MasterFrame { left, right, mix_gain } = frame;
        // The bus compressor sits where the console's does: across the mix
        // bus AFTER the effect returns have come back onto it and BEFORE
        // the two-track — here, the cassette. So it glues the whole mix,
        // reverb and chorus tails included (they breathe with the kick,
        // as they do on the records), and the tape then saturates a
        // program whose crest factor it has already brought down, instead
        // of clipping the peaks the compressor would have tucked in.
        let (left, right) = self.comp.process(left, right);
        let (left, right) = self.tape.process(left, right);
        // The bus glitch takes the finished two-track: the whole mix,
        // rooms and tape included, catches, plays backwards or stops
        let (left, right) = match self.bus_glitch.as_mut() {
            Some(g) => g.process(left, right),
            None => (left, right),
        };
        // ...and the bus grain cloud, the whole finished mix scattered
        let (left, right) = match self.bus_gran.as_mut() {
            Some(g) => g.process(left, right),
            None => (left, right),
        };
        // ...and the bus spectral inserts (no morph source on the bus)
        let (left, right) = match self.bus_spec.as_mut() {
            Some(s) => s.process(left, right, (0.0, 0.0)),
            None => (left, right),
        };
        // ...and the body the whole mix sounds inside
        let (left, right) = match self.bus_body.as_mut() {
            Some(b) => b.process(left, right),
            None => (left, right),
        };
        // The output DC blocker, before the master's own gain stages: a
        // `bus mix` gate, the width, the trim or a stop after it leaves
        // true silence, where a high-pass after them turned every hard
        // edge into a tail of the last sample decaying at its corner.
        let left = self.dc_left.process(left);
        let right = self.dc_right.process(right);

        // `bus mix`: the finished mix's own fader, duck and step gate
        let (left, right) = match mix_gain {
            Some(g) => (left * g, right * g),
            None => (left, right),
        };

        // Master width: scale the side signal of the finished mix, smoothed
        // like the output trim so automating it never clicks.
        self.width_gain += (self.params.width - self.width_gain) * self.output_smooth_k;
        let mid = 0.5 * (left + right);
        let side = 0.5 * (left - right) * self.width_gain;
        let (left, right) = (mid + side, mid - side);

        // Arrangement output sits after every effect return. Its short
        // de-clicking slew permits a decisive stop without leaving the
        // reverb tank audible or hard-truncating a non-zero sample.
        self.output_gain += (self.params.output - self.output_gain) * self.output_smooth_k;
        let (left, right) = if self.master_peak.is_active() {
            // The master clipper and limiter: the finished mix's peak
            // control, before the arrangement trim so a fade still fades.
            // Engaged, it is the engine's last word on peaks: the DC
            // blocker runs before it (a high-pass after a brickwall
            // rotates the kick's phase and put peaks 1.5 dB over the
            // ceiling), and the tanh soft limit gives way to a plain
            // safety clamp (tanh took a -1 dBFS ceiling down to -3 dBFS
            // and saturated everything held near it). The trim is at most
            // 1, so the ceiling is the output's true peak.
            let (left, right) = self.master_peak.process(left, right);
            (
                (left * self.output_gain).clamp(-1.0, 1.0),
                (right * self.output_gain).clamp(-1.0, 1.0),
            )
        } else {
            // Out (the default): the engine's original stage
            let left = left * self.output_gain;
            let right = right * self.output_gain;
            (soft_limit(left), soft_limit(right))
        };

        if self.scope.len() >= SCOPE_LEN {
            self.scope.pop_front();
        }
        self.scope.push_back((left + right) * 0.5);

        (left, right)
    }

    pub fn set_reverb_decay(&mut self, decay: f32) {
        self.params.reverb_decay = Param::ReverbDecay.clamp(decay);
        self.reverb.set_decay(self.params.reverb_decay);
    }

    pub fn set_reverb_wet(&mut self, wet: f32) {
        self.params.reverb_wet = Param::ReverbWet.clamp(wet);
        self.reverb.set_wet(self.params.reverb_wet);
    }

    pub fn set_reverb_tone(&mut self, cutoff: f32) {
        self.params.reverb_tone = Param::ReverbTone.clamp(cutoff);
        self.reverb.set_tone(self.params.reverb_tone);
    }

    pub fn set_reverb_pre(&mut self, seconds: f32) {
        self.params.reverb_pre = Param::ReverbPre.clamp(seconds);
        self.reverb.set_pre(self.params.reverb_pre);
    }

    pub fn set_reverb_lowcut(&mut self, hz: f32) {
        self.params.reverb_lowcut = Param::ReverbLowcut.clamp(hz);
        self.reverb.set_low_cut(self.params.reverb_lowcut);
    }

    /// Render the cards on `lanes` threads (1 = the serial loop). Offline
    /// bounces only: the workers spin between samples.
    pub fn set_card_lanes(&mut self, lanes: usize) {
        self.card_pool = (lanes > 1).then(|| CardPool::new(lanes));
    }

    /// Put the card lanes in their after-a-stall state for `rounds`
    /// samples (tests of the fallback; no-op without lanes).
    #[cfg(test)]
    pub(crate) fn stall_card_lanes(&mut self, rounds: usize) {
        if let Some(pool) = &self.card_pool {
            pool.stall_for(rounds);
        }
    }

    pub fn set_echo(&mut self, wet: f32) {
        self.params.echo = Param::EchoWet.clamp(wet);
        self.echo.set_wet(self.params.echo);
    }

    pub fn set_echo_time(&mut self, seconds: f32) {
        self.params.echo_time = Param::EchoTime.clamp(seconds);
        self.echo.set_time(self.params.echo_time);
    }

    pub fn set_echo_feedback(&mut self, feedback: f32) {
        self.params.echo_feedback = Param::EchoFeedback.clamp(feedback);
        self.echo.set_feedback(self.params.echo_feedback);
    }

    pub fn set_echo_tone(&mut self, cutoff: f32) {
        self.params.echo_tone = Param::EchoTone.clamp(cutoff);
        self.echo.set_tone(self.params.echo_tone);
    }

    pub fn set_echo_pingpong(&mut self, amount: f32) {
        self.params.echo_pingpong = Param::EchoPingPong.clamp(amount);
        self.echo.set_pingpong(self.params.echo_pingpong);
    }

    pub fn set_unison(&mut self, v: f32) {
        self.params.unison = Param::Unison.clamp(v);
    }

    pub fn set_unison_detune(&mut self, v: f32) {
        self.params.unison_detune = Param::UnisonDetune.clamp(v);
    }

    pub fn set_spread(&mut self, v: f32) {
        self.params.spread = Param::Spread.clamp(v);
    }

    pub fn set_spread_mode(&mut self, v: f32) {
        self.params.spread_mode = Param::SpreadMode.clamp(v.round());
    }

    pub fn set_spread_card(&mut self, v: f32) {
        self.params.spread_card = Param::SpreadCard.clamp(v.round());
    }

    pub fn set_chorus_mix(&mut self, mix: f32) {
        self.chorus.set_mix(mix);
    }

    pub fn set_chorus_mode(&mut self, mode: ChorusMode) {
        self.params.chorus_mode = mode;
        self.chorus.set_mode(mode);
    }

    pub fn set_chorus_rate(&mut self, rate: f32) {
        self.params.chorus_rate = Param::ChorusRate.clamp(rate);
        self.chorus.set_rate(self.params.chorus_rate);
    }

    pub fn set_chorus_hiss(&mut self, hiss: f32) {
        self.params.chorus_hiss = Param::ChorusHiss.clamp(hiss);
        self.chorus.set_hiss(self.params.chorus_hiss);
    }

    pub fn set_chorus_depth(&mut self, depth: f32) {
        self.params.chorus_depth = Param::ChorusDepth.clamp(depth);
        self.chorus.set_depth(self.params.chorus_depth);
    }

    pub fn set_tape_wow(&mut self, wow: f32) {
        self.params.tape_wow = Param::TapeWow.clamp(wow);
        self.tape.set_wow(self.params.tape_wow);
    }

    pub fn set_tape_flutter(&mut self, flutter: f32) {
        self.params.tape_flutter = Param::TapeFlutter.clamp(flutter);
        self.tape.set_flutter(self.params.tape_flutter);
    }

    pub fn set_tape_drive(&mut self, drive: f32) {
        self.params.tape_drive = Param::TapeDrive.clamp(drive);
        self.tape.set_drive(self.params.tape_drive);
    }

    pub fn set_tape_age(&mut self, age: f32) {
        self.params.tape_age = Param::TapeAge.clamp(age);
        self.tape.set_age(self.params.tape_age);
    }

    // --- The mix-bus compressor --------------------------------------------

    pub fn set_comp_in(&mut self, v: f32) {
        self.params.comp_in = Param::CompIn.clamp(v.round());
        self.comp.set_engaged(self.params.comp_in >= 1.0);
    }

    pub fn set_comp_threshold(&mut self, db: f32) {
        self.params.comp_threshold = Param::CompThreshold.clamp(db);
        self.comp.set_threshold(self.params.comp_threshold);
    }

    /// The bus compressor's ratio, N:1 (the panel switch sends 2, 4 or 10).
    pub fn set_comp_ratio(&mut self, v: f32) {
        if !v.is_finite() {
            return;
        }
        self.params.comp_ratio = Param::CompRatio.clamp(v);
        self.comp.set_ratio_value(self.params.comp_ratio);
    }

    pub fn set_comp_attack(&mut self, v: f32) {
        self.params.comp_attack = Param::CompAttack.clamp(v.round());
        self.comp.set_attack(self.params.comp_attack as usize);
    }

    pub fn set_comp_release(&mut self, v: f32) {
        self.params.comp_release = Param::CompRelease.clamp(v.round());
        self.comp.set_release(self.params.comp_release as usize);
    }

    pub fn set_comp_makeup(&mut self, db: f32) {
        self.params.comp_makeup = Param::CompMakeup.clamp(db);
        self.comp.set_makeup(self.params.comp_makeup);
    }

    pub fn set_comp_mix(&mut self, mix: f32) {
        self.params.comp_mix = Param::CompMix.clamp(mix);
        self.comp.set_mix(self.params.comp_mix);
    }

    pub fn set_comp_sc_hpf(&mut self, hz: f32) {
        self.params.comp_sc_hpf = Param::CompScHpf.clamp(hz);
        self.comp.set_sc_hpf(self.params.comp_sc_hpf);
    }

    /// The bus compressor's gain-reduction meter, dB (positive = reducing).
    /// The sidechain listens even while the unit is out, as the card's
    /// does, so this reads what IN would take.
    pub fn comp_gain_reduction_db(&self) -> f32 {
        self.comp.gain_reduction_db()
    }

    // --- The rhythm section's panel ---------------------------------------

    /// A 909 knob, unaddressed: the live panel, a patch line, a MIDI CC,
    /// or unscoped song automation (`automate bd_tune`). It turns the
    /// panel and every kit's board, as un-addressed sampler automation
    /// reaches every tape slot.
    pub fn set_drum_knob(&mut self, param: Param, v: f32) {
        let v = param.clamp(v);
        let Some(knob) = self.params.drum_knob_mut(param) else {
            return;
        };
        *knob = v;
        turn_knob(&mut self.drums, param, v);
        for (_, board) in self.kits.iter_mut() {
            turn_knob(board, param, v);
        }
    }

    /// A 909 knob addressed to one kit track (`automate beat.bd_tune`):
    /// that track's board alone. Board 0 is the panel's board, so its
    /// knobs still show on the panel. False for anything not a 909 knob.
    fn set_kit_knob(&mut self, channel: u16, param: Param, v: f32) -> bool {
        let v = param.clamp(v);
        let Some(knob) = self.params.drum_knob_mut(param) else {
            return false;
        };
        if channel == DRUM_CHANNEL {
            *knob = v;
        }
        if let Some(board) = self.kit_board(channel) {
            turn_knob(board, param, v);
        }
        true
    }

    /// The board a kit channel plays (None for any other channel). Boards
    /// past the first are built on first use, starting where the panel's
    /// knobs stand, as board 0 does.
    fn kit_board(&mut self, channel: u16) -> Option<&mut DrumMachine> {
        if channel == DRUM_CHANNEL {
            return Some(&mut self.drums);
        }
        let index = kit_for_channel(channel)?;
        let at = match self.kits.binary_search_by_key(&channel, |(c, _)| *c) {
            Ok(at) => at,
            Err(at) => {
                let mut board = DrumMachine::board(self.sample_rate, index);
                for def in crate::song::PARAM_DEFS {
                    if let Some(v) = def.param.read(&self.params) {
                        turn_knob(&mut board, def.param, v);
                    }
                }
                self.kits.insert(at, (channel, board));
                at
            }
        };
        Some(&mut self.kits[at].1)
    }

    /// Give a kit channel its board before playback starts (the song
    /// player registers every kit track), so no board is built mid-song.
    pub fn add_kit(&mut self, channel: u16) {
        let _ = self.kit_board(channel);
    }

    /// How many 909 boards the engine runs (board 0 always).
    pub fn kit_boards(&self) -> usize {
        1 + self.kits.len()
    }

    /// The panel pads' LEDs: each voice's VCA on whichever board rings
    /// loudest, so a song's second and third kits light the pads too.
    pub fn drum_activity(&self) -> [f32; 6] {
        let mut levels = self.drums.activity();
        for (_, board) in &self.kits {
            for (level, other) in levels.iter_mut().zip(board.activity()) {
                *level = level.max(other);
            }
        }
        levels
    }
}

/// Turn one of a 909 board's panel knobs. Anything not a 909 knob is
/// left alone.
fn turn_knob(board: &mut DrumMachine, param: Param, v: f32) {
    match param {
        Param::BdLevel => board.set_bd_level(v),
        Param::BdTune => board.set_bd_tune(v),
        Param::BdAttack => board.set_bd_attack(v),
        Param::BdDecay => board.set_bd_decay(v),
        Param::BdSweep => board.set_bd_sweep(v),
        Param::BdSweepTime => board.set_bd_sweep_time(v),
        Param::BdSweepCurve => board.set_bd_sweep_curve(v),
        Param::BdDrive => board.set_bd_drive(v),
        Param::SdLevel => board.set_sd_level(v),
        Param::SdTune => board.set_sd_tune(v),
        Param::SdTone => board.set_sd_tone(v),
        Param::SdSnappy => board.set_sd_snappy(v),
        Param::SdDecay => board.set_sd_decay(v),
        Param::RsLevel => board.set_rs_level(v),
        Param::RsTune => board.set_rs_tune(v),
        Param::CpLevel => board.set_cp_level(v),
        Param::CpDecay => board.set_cp_decay(v),
        Param::HhLevel => board.set_hh_level(v),
        Param::HhTune => board.set_hh_tune(v),
        Param::HhMetal => board.set_hh_metal(v),
        Param::ChDecay => board.set_ch_decay(v),
        Param::OhDecay => board.set_oh_decay(v),
        Param::DrumDrive => board.set_drive(v),
        Param::DrumTone => board.set_tone(v),
        _ => {}
    }
}

fn soft_limit(x: f32) -> f32 {
    x.tanh()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The output bus's DC blocker takes DC and leaves the lowest notes:
    /// a 35 Hz sine (Db1) comes through within half a dB, and a constant
    /// offset is gone a fifth of a second later.
    #[test]
    fn output_dc_blocker_keeps_the_bass_and_takes_the_dc() {
        let sr = 48000.0;
        let mut dc = DcBlocker::new(sr);
        let (mut peak, n) = (0.0f32, (sr * 2.0) as usize);
        for i in 0..n {
            let x = (std::f32::consts::TAU * 35.0 * i as f32 / sr).sin();
            let y = dc.process(x);
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        assert!(20.0 * peak.log10() > -0.5, "35 Hz through at {peak}");
        let mut dc = DcBlocker::new(sr);
        let mut y = 1.0;
        for _ in 0..(sr * 0.2) as usize {
            y = dc.process(1.0);
        }
        assert!(y.abs() < 0.01, "DC left: {y}");
    }

    /// A strip's own compressor (`comp=`): out is bit-identical to no
    /// compressor at all, and in, it makes the part denser (lower crest).
    /// The wheel takes as long to arrive at every sample rate.
    #[test]
    fn the_pitch_wheel_slews_in_time_not_samples() {
        let after_10_ms = |rate: f32| {
            let mut vm = VoiceManager::new(rate, 1);
            vm.set_pitch_bend(2.0);
            run(&mut vm, 0.01);
            vm.bend_ratio
        };
        assert_eq!(BEND_SLEW / 48000.0, 0.002);
        let (at_48k, at_96k) = (after_10_ms(48000.0), after_10_ms(96000.0));
        assert!(at_48k > 1.05, "the wheel never moved: {at_48k}");
        assert!((at_48k - at_96k).abs() < 2e-4, "{at_48k} against {at_96k}");
    }

    /// The output DC blocker's tail must end in zeros: unflushed, rounding
    /// held it at a denormal for good, slowing this engine and everything
    /// after it in a host's chain on x86.
    #[test]
    fn a_finished_note_leaves_silence_not_denormals() {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.set_reverb_wet(0.0);
        vm.note_on(45, 1.0);
        run(&mut vm, 0.2);
        vm.note_off(45);
        for i in 0..4 * 48000 {
            let (l, r) = vm.render_next();
            assert!(!l.is_subnormal() && !r.is_subnormal(), "sample {i}: {l:e} {r:e}");
        }
    }

    #[test]
    fn a_track_compressor_densifies_its_part_and_out_is_transparent() {
        let take = |comp: Option<f32>| {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.warm_up();
            if let Some(t) = comp {
                vm.set_track_mix(DRUM_CHANNEL, crate::song::Param::TrackComp, t);
            }
            let mut out = Vec::new();
            for i in 0..96000 {
                if i % 12000 == 0 {
                    vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
                    vm.note_on_channel(42, 0.5, DRUM_CHANNEL);
                }
                out.push(vm.render_next().0);
            }
            out
        };
        let crest = |x: &[f32]| {
            let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
            let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
            20.0 * (peak / rms).log10()
        };
        let (dry, off, on) = (take(None), take(Some(0.0)), take(Some(-30.0)));
        assert_eq!(dry, off, "comp 0 must leave the strip untouched");
        // judged in steady state: the detector starts from rest, so the very
        // first hit is always let through at full level
        let (dry, on) = (&dry[24000..], &on[24000..]);
        let rms = |x: &[f32]| 20.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt().log10();
        // The compressed loop sits near 10.1 dB of crest. The dry loop with
        // its full bass (the output keeps everything over 10 Hz) is about
        // 10.9 dB, so the margin is half a dB, not the 1 dB that held while
        // the output shaved the kick's body under 35 Hz.
        assert!(
            crest(on) < crest(dry) - 0.5,
            "compressed crest {:.1} dB (rms {:.1}) vs dry {:.1} dB (rms {:.1})",
            crest(on), rms(on), crest(dry), rms(dry)
        );
    }

    /// Width scales only the side signal of the finished mix: 0 folds it to
    /// mono, and a narrower image keeps the mid untouched.
    #[test]
    fn width_scales_the_side_and_keeps_the_mid() {
        let take = |width: f32| {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.warm_up();
            crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
            vm.set_spread(0.8);
            vm.set_chorus_depth(0.6);
            vm.set_width(width);
            for n in [48, 55, 60, 64, 67, 71] {
                vm.note_on(n, 0.8);
            }
            let (mut m2, mut s2) = (0.0f64, 0.0f64);
            for i in 0..48000 {
                let (l, r) = vm.render_next();
                if i > 4800 {
                    m2 += ((l + r) * (l + r)) as f64;
                    s2 += ((l - r) * (l - r)) as f64;
                }
            }
            (m2, s2)
        };
        let (m_full, s_full) = take(1.0);
        let (m_half, s_half) = take(0.5);
        let (_, s_mono) = take(0.0);
        assert!(s_full > 1e-3 * m_full, "the reference take must be stereo");
        assert!(
            s_mono < 1e-9 * m_full,
            "width 0 must be mono: side {s_mono}"
        );
        let ratio = s_half / s_full;
        assert!(
            (ratio - 0.25).abs() < 0.03,
            "width 0.5 must quarter the side power: {ratio}"
        );
        assert!(
            (m_half / m_full - 1.0).abs() < 0.01,
            "width must leave the mid alone"
        );
    }

    /// Spread 0 keeps every note dead center (exactly mono); spread up fans
    /// a chord across both speakers, balanced about the middle.
    #[test]
    fn spread_fans_a_chord_across_the_field() {
        let chord = |spread: f32| {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.warm_up();
            crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
            vm.set_spread(spread);
            for n in [48, 55, 60, 64, 67, 71] {
                vm.note_on(n, 0.8);
            }
            let (mut l2, mut r2, mut s2) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..48000 {
                let (l, r) = vm.render_next();
                if i > 4800 {
                    l2 += (l * l) as f64;
                    r2 += (r * r) as f64;
                    s2 += ((l - r) * (l - r)) as f64;
                }
            }
            (l2, r2, s2 / (l2 + r2))
        };
        let (_, _, side) = chord(0.0);
        assert!(side < 1e-9, "spread 0 must be mono, side ratio {side}");
        let (l2, r2, side) = chord(0.7);
        assert!(side > 0.05, "spread 0.7 barely widened the chord: {side}");
        let balance = 10.0 * (l2 / r2).log10();
        assert!(
            balance.abs() < 1.5,
            "chord leans {balance:.2} dB to one side"
        );
    }

    /// The fan: slot 0 in the middle, then right and left a quarter of the
    /// way out per pair, the edges from slot 7 on; a fan track's note takes
    /// the lowest slot its held notes leave free, and a stack shares it.
    #[test]
    fn a_fan_track_takes_the_lowest_free_slot() {
        let fan: Vec<f32> = (0..11).map(fan_position).collect();
        assert_eq!(fan, [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75, 1.0, -1.0, 1.0, -1.0]);
        let mut vm = VoiceManager::new(48000.0, 16);
        let mut p = ParamValues::neutral();
        p.spread = 0.8;
        p.spread_mode = 1.0;
        vm.set_channel_params(1, p);
        let slot_of = |vm: &VoiceManager, note: u8| {
            let slots: Vec<u8> = vm
                .voices
                .iter()
                .filter(|v| v.is_held() && v.note == Some(note))
                .map(|v| v.fan_slot())
                .collect();
            assert_eq!(slots.len(), 1, "note {note} on {} cards", slots.len());
            slots[0]
        };
        for n in [36, 43, 52, 55, 60] {
            vm.note_on_channel(n, 0.8, 1);
        }
        let slots: Vec<u8> = [36, 43, 52, 55, 60].iter().map(|&n| slot_of(&vm, n)).collect();
        assert_eq!(slots, [0, 1, 2, 3, 4]);
        // a note let go frees its slot; the next note takes it
        vm.note_off_channel(43, 1);
        vm.note_on_channel(47, 0.8, 1);
        assert_eq!(slot_of(&vm, 47), 1);
        // another track's notes keep their own slots
        let mut q = ParamValues::neutral();
        q.spread_mode = 1.0;
        vm.set_channel_params(2, q);
        vm.note_on_channel(72, 0.8, 2);
        assert_eq!(slot_of(&vm, 72), 0);
    }

    /// Successive notes land spread across the field and balance about the
    /// center: the rotating-assigner model behind `spread`.
    #[test]
    fn stereo_positions_balance_over_any_few_notes() {
        for start in 1..200u64 {
            let p: Vec<f32> = (start..start + 4).map(stereo_position).collect();
            let mean = p.iter().sum::<f32>() / 4.0;
            let (lo, hi) = p
                .iter()
                .fold((1f32, -1f32), |(a, b), &x| (a.min(x), b.max(x)));
            // the golden-ratio sequence's worst four-note mean is 0.382
            assert!(mean.abs() < 0.39, "notes {start}..+4 lean {mean}");
            assert!(hi - lo > 1.0, "notes {start}..+4 bunch up: {p:?}");
        }
    }

    /// A unison patch must claim COUNT cards for one note, each a distinct
    /// circuit — the mechanism behind analog thickness. A count of 3 with
    /// spread must light three voices whose pitches straddle the target.
    #[test]
    fn unison_stacks_detuned_cards() {
        let sr = 48000.0;
        let mut vm = VoiceManager::new(sr, 16);
        let mut p = ParamValues::neutral();
        p.unison = 3.0;
        p.unison_detune = 20.0;
        vm.set_channel_params(1, p);
        vm.note_on_channel(69, 0.9, 1); // A4 on channel 1
        let mut offsets: Vec<_> = vm
            .voices
            .iter()
            .filter(|v| v.is_held())
            .map(|v| v.unison_cents_for_test())
            .collect();
        offsets.sort_by(f32::total_cmp);
        assert_eq!(offsets.len(), 3, "unison 3 should claim three cards");
        assert_eq!(offsets, [-10.0, 0.0, 10.0]);
        // A plain note claims exactly one.
        let mut vm2 = VoiceManager::new(sr, 16);
        vm2.note_on(69, 0.9);
        assert_eq!(vm2.voices.iter().filter(|v| v.is_held()).count(), 1);
    }

    #[test]
    fn pitch_shift_is_independent_and_lands_on_exact_semitones() {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.set_channel_params(1, ParamValues::neutral());
        vm.set_channel_params(2, ParamValues::neutral());
        vm.note_on_channel(60, 0.8, 1);
        vm.note_on_channel(64, 0.8, 2);
        vm.set_channel_param(1, Param::PitchShift, -12.0);
        vm.set_channel_param(2, Param::PitchShift, 7.0);

        let low = vm
            .voices
            .iter()
            .find(|v| v.is_held() && v.channel() == 1)
            .unwrap()
            .pitch_shift_target_for_test();
        let high = vm
            .voices
            .iter()
            .find(|v| v.is_held() && v.channel() == 2)
            .unwrap()
            .pitch_shift_target_for_test();
        assert!(
            (low - 0.5).abs() < 1e-6,
            "-12 semitones must land one octave down"
        );
        assert!((high - (7.0f32 / 12.0).exp2()).abs() < 1e-6);
    }

    #[test]
    fn output_trim_closes_voice_and_effect_returns() {
        let sr = 48000.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_reverb_wet(0.8);
        vm.set_reverb_decay(0.98);
        vm.note_on(57, 0.9);
        for _ in 0..(sr as usize / 2) {
            vm.render_next();
        }
        vm.set_output(0.0);
        let mut final_peak = 0.0f32;
        for i in 0..(sr as usize / 20) {
            let (l, r) = vm.render_next();
            if i > sr as usize / 25 {
                final_peak = final_peak.max(l.abs()).max(r.abs());
            }
        }
        assert!(
            final_peak < 1e-3,
            "post-effects output must close a held voice and its hall, peak={final_peak}"
        );
    }

    /// The bus compressor is OUT by default and OUT means a wire: an engine
    /// whose compressor knobs have all been moved (but not switched in)
    /// renders bit-for-bit what an untouched engine renders.
    #[test]
    fn an_out_bus_compressor_leaves_the_mix_bit_identical() {
        let sr = 48000.0;
        let render = |touch: bool| {
            let mut vm = VoiceManager::new(sr, 8);
            if touch {
                for (p, v) in [
                    (Param::CompThreshold, -48.0),
                    (Param::CompRatio, 10.0),
                    (Param::CompAttack, 0.0),
                    (Param::CompRelease, 0.0),
                    (Param::CompMakeup, 15.0),
                    (Param::CompMix, 0.4),
                    (Param::CompScHpf, 250.0),
                ] {
                    p.apply(&mut vm, v);
                }
            }
            vm.set_reverb_wet(0.5);
            vm.note_on(57, 0.9);
            vm.note_on_channel(36, 0.9, crate::drums::DRUM_CHANNEL);
            (0..sr as usize)
                .map(|_| {
                    let (l, r) = vm.render_next();
                    (l.to_bits(), r.to_bits())
                })
                .collect::<Vec<_>>()
        };
        assert!(
            render(false) == render(true),
            "an OUT compressor touched the mix"
        );
        // ...and switched IN it does compress the same program
        let mut vm = VoiceManager::new(sr, 8);
        Param::CompIn.apply(&mut vm, 1.0);
        Param::CompThreshold.apply(&mut vm, -40.0);
        vm.note_on(57, 0.9);
        for _ in 0..(sr as usize / 2) {
            vm.render_next();
        }
        assert!(
            vm.comp_gain_reduction_db() > 3.0,
            "the meter should show the compressor working: {}",
            vm.comp_gain_reduction_db()
        );
    }

    /// `duck_from=`: the strip's envelope rises over the attack, sits at
    /// full for the hold, and releases, keyed by its source channel's
    /// notes alone — a keyed strip no longer hears every kick.
    #[test]
    fn a_keyed_duck_attacks_holds_and_releases() {
        let sr = 48000.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_channel_param(1, Param::DuckAmount, 1.0);
        vm.set_channel_param(1, Param::DuckAttack, 0.01);
        vm.set_channel_param(1, Param::DuckHold, 0.05);
        vm.set_channel_param(1, Param::DuckRelease, 0.02);
        vm.set_duck_key(
            1,
            DuckKey {
                channel: 2,
                filter: KeyFilter::Any,
            },
        );
        let env = |vm: &VoiceManager| vm.channel_mix[&1].duck_env;
        vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
        vm.render_next();
        assert_eq!(env(&vm), 0.0, "a keyed strip must ignore the kick");
        vm.note_on_channel(60, 1.0, 2);
        let mut seen = Vec::new();
        for _ in 0..(sr * 0.2) as usize {
            vm.render_next();
            seen.push(env(&vm));
        }
        assert!((seen[239] - 0.5).abs() < 0.01, "5 ms into a 10 ms attack: {}", seen[239]);
        assert!(seen[480..2880].iter().all(|&e| e == 1.0), "the hold must sit at full");
        assert!(seen[2900] < 1.0, "the release must start after the hold");
        assert!(seen[7680] < 0.01, "five time constants on: {}", seen[7680]);
        // a filtered key: only that drum voice
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_channel_param(1, Param::DuckAmount, 1.0);
        vm.set_duck_key(
            1,
            DuckKey {
                channel: DRUM_CHANNEL,
                filter: KeyFilter::Drum(DrumVoice::Snare),
            },
        );
        vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
        assert_eq!(env(&vm), 0.0);
        vm.note_on_channel(38, 1.0, DRUM_CHANNEL);
        assert_eq!(env(&vm), 1.0);
    }

    /// With no attack and no hold the envelope is the original kick duck,
    /// sample for sample: snap to 1, then `env *= decay` from the very
    /// next render.
    #[test]
    fn the_plain_kick_duck_is_unchanged() {
        let sr = 48000.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_channel_param(1, Param::DuckAmount, 0.8);
        vm.set_channel_param(1, Param::DuckRelease, 0.3);
        vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
        let decay = duck_decay_for(0.3, sr);
        let mut want = 1.0f32;
        for _ in 0..4800 {
            vm.render_next();
            want *= decay;
            assert_eq!(vm.channel_mix[&1].duck_env, want);
        }
    }

    /// The strip compressor answers the bus compressor's knobs: 10:1
    /// takes more off the same loop than the default 4:1, and a knob set
    /// before `comp=` puts it in is remembered.
    #[test]
    fn the_strip_compressor_takes_the_bus_knobs() {
        let take = |ratio: Option<f32>| {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.warm_up();
            if let Some(r) = ratio {
                vm.set_channel_param(DRUM_CHANNEL, Param::CompRatio, r);
            }
            vm.set_channel_param(DRUM_CHANNEL, Param::TrackComp, -30.0);
            let mut e = 0.0f64;
            for i in 0..96000 {
                if i % 12000 == 0 {
                    vm.note_on_channel(36, 1.0, DRUM_CHANNEL);
                }
                let (l, _) = vm.render_next();
                if i > 24000 {
                    e += (l * l) as f64;
                }
            }
            e
        };
        let (four, ten) = (take(None), take(Some(10.0)));
        assert!(ten < four * 0.8, "10:1 {ten} vs 4:1 {four}");
        // the ratio is continuous: 6:1 lands between the two, and asking
        // for 4 is exactly the default 4:1 position
        let six = take(Some(6.0));
        assert!(ten < six && six < four, "6:1 {six} between 10:1 {ten} and 4:1 {four}");
        assert_eq!(take(Some(4.0)), four);
        // unscoped, the same knob is the bus compressor's, not a strip's
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.set_channel_param(0, Param::CompRatio, 10.0);
        assert!(vm.channel_mix.get(&0).is_none());
        assert_eq!(vm.params.comp_ratio, 10.0);
        // past the old switch's top: 20:1 is a ratio, not a clamp to 2
        vm.set_channel_param(0, Param::CompRatio, 20.0);
        assert_eq!(vm.params.comp_ratio, 20.0);
    }

    /// The sidechain must hear the kick by EITHER route. The reserved low
    /// sliver (note 0) exists because Logic gives software-instrument
    /// tracks no MIDI channel control, so in that host it is the only
    /// kick a user can play — and the duck used to test raw GM note
    /// numbers, so `duck=` silently did nothing there.
    #[test]
    fn the_duck_fires_from_either_kick_route() {
        let sr = 48000.0;
        let fired = |note: u8| -> bool {
            let mut vm = VoiceManager::new(sr, 8);
            vm.set_channel_param(1, Param::DuckAmount, 0.8);
            vm.note_on_channel(note, 0.9, crate::drums::DRUM_CHANNEL);
            vm.channel_mix.get(&1).map_or(false, |m| m.duck_env > 0.5)
        };
        assert!(fired(36), "GM kick must duck");
        assert!(fired(35), "the GM kick's alias must duck");
        assert!(fired(0), "the reserved low-sliver kick must duck too");
        // and only the kick
        for note in [1u8, 2, 3, 4, 5, 37, 38, 39, 42, 46] {
            assert!(
                !fired(note),
                "note {note} is not the kick and must not duck"
            );
        }
    }

    /// The host picks the sample rate and hosts do probe them. Every
    /// circuit whose corner frequency is written in Hz has to be pinned
    /// under Nyquist, or it does not detune — it OSCILLATES, and the
    /// host gets a diverging buffer from a plugin it already suspects.
    /// This drives the whole engine, effects included, at every rate in
    /// the supported band.
    #[test]
    fn the_whole_engine_is_stable_across_the_supported_rate_band() {
        for sr in [
            crate::MIN_SAMPLE_RATE as f32,
            11025.0,
            12000.0,
            16000.0,
            22050.0,
            44100.0,
            96000.0,
            192000.0,
        ] {
            let mut vm = VoiceManager::new(sr, 8);
            // every effect on, so nothing hides behind a dry default
            vm.set_chorus_mix(0.6);
            for (p, v) in [
                (Param::ReverbWet, 0.6),
                (Param::SpringWet, 0.6),
                (Param::FuzzAmount, 0.7),
                (Param::TapeDrive, 0.7),
                (Param::TapeAge, 0.6),
                (Param::TapeWow, 0.5),
                (Param::TapeFlutter, 0.5),
                (Param::CompIn, 1.0),
                (Param::CompThreshold, -40.0),
                (Param::CompRatio, 10.0),
                (Param::CompAttack, 0.0),
                (Param::CompMakeup, 15.0),
            ] {
                p.apply(&mut vm, v);
            }
            vm.note_on(57, 0.9);
            vm.note_on(64, 0.8);
            for note in [36u8, 38, 37, 39, 42, 46] {
                vm.note_on_channel(note, 0.9, crate::drums::DRUM_CHANNEL);
            }
            let mut peak = 0.0f32;
            for k in 0..(2 * sr as usize) {
                let (l, r) = vm.render_next();
                assert!(l.is_finite() && r.is_finite(), "sr {sr} non-finite at {k}");
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(peak < 1e3, "sr {sr} blew up, peak {peak}");
        }
    }

    /// A note bend (`C4:2>G3`) read off oscillator 1's running frequency
    /// against the same card unbent: halfway along a straight bend the
    /// note sits half the interval away, it lands on the target when the
    /// held length runs out, and it holds there through the release.
    #[test]
    fn a_note_bend_lands_on_its_target_and_holds() {
        let sr = 48000.0;
        let (semis, secs) = (-5.0f32, 0.25f32);
        let run = |bend: bool| -> Vec<f32> {
            let mut vm = VoiceManager::new(sr, 4);
            vm.set_channel_params(1, ParamValues::default());
            vm.note_on_channel(60, 1.0, 1);
            if bend {
                vm.bend_note(1, 60, semis, secs);
            }
            let mut hz = Vec::new();
            for n in 0..(0.45 * sr) as usize {
                if n == (secs * sr) as usize {
                    vm.note_off_channel(60, 1);
                }
                vm.render_next();
                let v = vm.voices.iter().find(|v| v.note == Some(60)).unwrap();
                hz.push(v.oscs[0].last_hz());
            }
            hz
        };
        let (bent, flat) = (run(true), run(false));
        let ratio = |n: usize| bent[n] / flat[n];
        let want = |frac: f32| (semis * frac / 12.0).exp2();
        let half = (0.5 * secs * sr) as usize;
        assert!((ratio(half) / want(0.5) - 1.0).abs() < 2e-3, "halfway: {}", ratio(half));
        let end = (secs * sr) as usize + 10;
        assert!((ratio(end) / want(1.0) - 1.0).abs() < 2e-3, "landed: {}", ratio(end));
        let late = (0.44 * sr) as usize;
        assert!((ratio(late) / want(1.0) - 1.0).abs() < 2e-3, "held: {}", ratio(late));
        // a bend on a note nobody holds, or on a kit, does nothing
        let mut vm = VoiceManager::new(sr, 4);
        vm.bend_note(1, 61, 3.0, 0.1);
        vm.bend_note(DRUM_CHANNEL, 36, 3.0, 0.1);
        vm.render_next();
    }

    #[test]
    fn renders_sound_and_decays() {
        let sr = 44100;
        let mut vm = VoiceManager::new(sr as f32, 8);
        vm.set_filter_env_amount(2.0);
        vm.note_on(57, 0.9);
        vm.note_on(64, 0.8);

        let mut peak: f32 = 0.0;
        for _ in 0..sr {
            let (l, r) = vm.render_next();
            assert!(l.is_finite() && r.is_finite(), "non-finite sample");
            assert!(l.abs() <= 1.0 && r.abs() <= 1.0, "sample out of range");
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0.05, "held notes should be audible, peak={}", peak);

        vm.note_off(57);
        vm.note_off(64);
        // Render 4 s of tail; the last quarter second should be near-silent
        let mut tail: f32 = 0.0;
        for i in 0..(4 * sr) {
            let (l, r) = vm.render_next();
            if i >= 4 * sr - sr / 4 {
                tail = tail.max(l.abs()).max(r.abs());
            }
        }
        assert!(
            tail < 0.02,
            "output should decay after release, tail={}",
            tail
        );
    }

    /// US 3,991,645: glide lags the CV before the expo converter, so a new
    /// note starts at the previous note's pitch and settles exponentially.
    #[test]
    fn glide_swoops_from_previous_note() {
        let sr = 44100.0;
        // Schmitt-trigger crossing counter: hysteresis at 20% of the window
        // peak, so harmonic ripple near zero can't double-count cycles
        let count_crossings = |samples: &[f32]| -> usize {
            let peak = samples.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
            let th = peak * 0.2;
            let mut low = true;
            let mut count = 0;
            for &s in samples {
                if low && s > th {
                    count += 1;
                    low = false;
                } else if !low && s < -th {
                    low = true;
                }
            }
            count
        };
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_glide(0.3);
        // Sine, zero detune, no reverb: exactly one rising crossing per cycle
        vm.set_waveform(Waveform::Sine);
        vm.set_detune(0.0);
        vm.set_attack(0.003);
        vm.set_sustain(1.0);
        vm.set_release(0.01);
        vm.set_reverb_wet(0.0);

        // Establish the "previous note", then let it fully die away so the
        // measurement hears only the gliding voice
        vm.note_on(57, 0.9);
        for _ in 0..22050 {
            vm.render_next();
        }
        vm.note_off(57);
        for _ in 0..8820 {
            vm.render_next();
        }
        vm.note_on(69, 0.9);

        let mut early = Vec::with_capacity(4410);
        let mut late = Vec::with_capacity(4410);
        for i in 0..(sr as usize) {
            let (l, _) = vm.render_next();
            if i < 4410 {
                early.push(l);
            } else if i >= 39690 {
                late.push(l);
            }
        }
        let early_f = count_crossings(&early);
        let late_f = count_crossings(&late);
        assert!(
            (early_f as f32) < late_f as f32 * 0.85,
            "glide should start near the old pitch: early={early_f}, late={late_f} crossings"
        );
    }

    /// Glide is a linear constant-rate slew now: it must ARRIVE exactly
    /// (no RC tail), a small interval must travel faster than a leap,
    /// and chord members struck together must NOT glide in formation.
    #[test]
    fn glide_slews_linearly_and_chords_stay_in_tune() {
        let sr = 44100.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.warm_up();
        vm.set_glide(0.2); // 0.2 s per octave
        vm.note_on(45, 0.8);
        for _ in 0..(0.1 * sr) as usize {
            vm.render_next();
        }
        // Legato leap of one octave: should be mid-glide at 0.1 s and
        // ARRIVED (exactly zero) shortly after 0.2 s
        vm.note_on(57, 0.8);
        for _ in 0..(0.1 * sr) as usize {
            vm.render_next();
        }
        let v57 = vm.voices.iter().find(|v| v.note == Some(57)).unwrap();
        let mid = v57.glide_remaining().abs();
        assert!(
            mid > 0.3 && mid < 0.7,
            "octave glide at halfway should have ~half remaining, got {mid}"
        );
        for _ in 0..(0.15 * sr) as usize {
            vm.render_next();
        }
        let v57 = vm.voices.iter().find(|v| v.note == Some(57)).unwrap();
        assert_eq!(
            v57.glide_remaining(),
            0.0,
            "linear glide must arrive EXACTLY, no asymptotic tail"
        );
        // A chord struck together must not swoop from the last note
        for _ in 0..(0.2 * sr) as usize {
            vm.render_next();
        }
        vm.note_on(60, 0.8);
        vm.note_on(64, 0.8);
        vm.note_on(67, 0.8);
        for &n in &[64u8, 67u8] {
            let v = vm.voices.iter().find(|v| v.note == Some(n)).unwrap();
            assert_eq!(
                v.glide_remaining(),
                0.0,
                "chord member {n} must start in tune, not glide in formation"
            );
        }
        // ...but the chord's FIRST note may glide from the previous line
        let v60 = vm.voices.iter().find(|v| v.note == Some(60)).unwrap();
        assert!(v60.glide_remaining().abs() > 0.0);
    }

    /// Channel isolation: a dark channel patch and the bright panel must
    /// coexist — the channel's voice keeps its own filter while panel
    /// voices follow the global params.
    #[test]
    fn channel_patches_isolate_voices() {
        let sr = 44100.0;
        let brightness_of = |use_channel: bool| -> f32 {
            let mut vm = VoiceManager::new(sr, 8);
            vm.warm_up();
            vm.set_waveform(Waveform::Sawtooth);
            vm.set_filter_cutoff(12000.0);
            vm.set_reverb_wet(0.0);
            vm.set_attack(0.005);
            vm.set_sustain(1.0);
            let mut dark = vm.params;
            dark.cutoff = 300.0;
            vm.set_channel_params(1, dark);
            if use_channel {
                vm.note_on_channel(69, 0.9, 1);
            } else {
                vm.note_on_channel(69, 0.9, 0);
            }
            let n = sr as usize / 2;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(vm.render_next().0);
            }
            let goertzel = |freq: f32| -> f32 {
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, &s) in out[n / 2..].iter().enumerate() {
                    let a = std::f32::consts::TAU * freq * i as f32 / sr;
                    re += s * a.cos();
                    im += s * a.sin();
                }
                (re * re + im * im).sqrt()
            };
            // 7th harmonic of A440: passes a 12 kHz filter, dies at 300 Hz
            goertzel(7.0 * 440.0) / goertzel(440.0).max(1e-9)
        };
        let panel = brightness_of(false);
        let channel = brightness_of(true);
        assert!(
            channel < 0.25 * panel,
            "channel-1 voice should be far darker than the panel voice: channel {channel:.4}, panel {panel:.4}"
        );
    }

    /// The ring modulator multiplies the two oscillators: sine carriers at
    /// f1 and f2 must yield sum and difference tones with the carriers
    /// suppressed (ARP: nulls trimmed below 10 mV of a 5 V program level).
    #[test]
    fn ring_produces_sidebands_and_suppresses_carriers() {
        let sr = 44100.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.warm_up();
        vm.set_waveform(Waveform::Sine);
        vm.set_detune(0.0);
        vm.set_ring(1.0);
        vm.set_osc_pitch(1, 7.02); // ~perfect fifth: f2 = 1.5 f1
        vm.set_attack(0.005);
        vm.set_sustain(1.0);
        vm.set_reverb_wet(0.0);
        vm.note_on(69, 0.9); // f1 = 440, f2 ~= 660
        let n = sr as usize;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(vm.render_next().0);
        }
        let goertzel = |freq: f32| -> f32 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, &s) in out[n / 2..].iter().enumerate() {
                let a = std::f32::consts::TAU * freq * i as f32 / sr;
                re += s * a.cos();
                im += s * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        let sum_tone = goertzel(440.0 + 660.5);
        let diff_tone = goertzel(660.5 - 440.0);
        let carrier1 = goertzel(440.0);
        let sidebands = sum_tone.max(diff_tone);
        assert!(
            sidebands > 3.0 * carrier1,
            "ring should make sidebands dominate the carrier: sum={sum_tone:.1}, \
             diff={diff_tone:.1}, carrier={carrier1:.1}"
        );
    }

    #[test]
    fn cutoff_modulation_brightens() {
        // With a big positive filter-env amount the note's spectrum should
        // open up: compare short-window energy of high-passed signal right at
        // the attack (envelope peak) vs later (envelope decayed).
        let sr = 44100.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_attack(0.003);
        vm.set_sustain(1.0);
        vm.set_filter_cutoff(200.0);
        vm.set_filter_env_amount(4.0);
        vm.set_filter_decay(0.1);
        vm.set_filter_sustain(0.0);
        vm.note_on(45, 1.0);

        // crude one-pole highpass probe; compare HF share of total energy so
        // overall amplitude differences cancel out
        let mut hp_state = 0.0f32;
        let mut probe = |x: f32| {
            hp_state += 0.3 * (x - hp_state);
            (x - hp_state).abs()
        };

        let (mut early_hf, mut early_total) = (0.0f32, 1e-9f32);
        let (mut late_hf, mut late_total) = (0.0f32, 1e-9f32);
        for i in 0..(sr as usize) {
            let (l, _) = vm.render_next();
            let hf = probe(l);
            if i > 200 && i < 2200 {
                early_hf += hf;
                early_total += l.abs();
            } else if i > 30000 && i < 32000 {
                late_hf += hf;
                late_total += l.abs();
            }
        }
        let early_ratio = early_hf / early_total;
        let late_ratio = late_hf / late_total;
        assert!(
            early_ratio > late_ratio * 1.3,
            "attack should be brighter than decayed sustain: early={early_ratio}, late={late_ratio}"
        );
    }

    #[test]
    fn sustain_pedal_holds_released_notes() {
        let sr = 44100;
        let mut vm = VoiceManager::new(sr as f32, 8);
        vm.set_sustain_pedal(true);
        vm.note_on(60, 0.9);
        vm.note_off(60); // released under the pedal — must keep ringing
        for _ in 0..(sr / 2) {
            vm.render_next();
        }
        assert!(
            vm.voices.iter().any(|v| v.is_held()),
            "pedal down: released note should still be held"
        );

        vm.set_sustain_pedal(false);
        assert!(
            vm.voices.iter().all(|v| !v.is_held()),
            "pedal lift should release the sustained note"
        );

        // A key still physically down must survive the pedal lift
        vm.set_sustain_pedal(true);
        vm.note_on(64, 0.9);
        vm.set_sustain_pedal(false);
        assert!(
            vm.voices.iter().any(|v| v.is_held() && v.note == Some(64)),
            "pedal lift must not cut a key that is still down"
        );
    }

    #[test]
    fn pitch_bend_shifts_frequency() {
        let sr = 44100.0;
        // Fundamental period by autocorrelation, FX bypassed. Zero
        // crossings cannot probe this voice: three free-running saws with
        // random start phases sum to a wave that crosses zero several
        // times a cycle, and how often depends on where the phases fell.
        // The shortest lag that correlates nearly as well as the best one
        // is the fundamental rather than one of its multiples.
        let period_with_bend = |semitones: f32| {
            let mut vm = VoiceManager::new(sr, 8);
            vm.set_reverb_wet(0.0);
            vm.set_detune(0.0);
            vm.set_pitch_bend(semitones);
            vm.note_on(69, 1.0);
            // Skip the bend slew and attack before measuring
            let x: Vec<f32> = (0..sr as usize).map(|_| vm.render_next().0).collect();
            let x = &x[20000..28000];
            let n = x.len() / 2;
            let r: Vec<f32> = (0..400)
                .map(|lag| (0..n).map(|i| x[i] * x[i + lag]).sum())
                .collect();
            let best = r[40..].iter().cloned().fold(f32::MIN, f32::max);
            (40..400).find(|&lag| r[lag] >= 0.9 * best).unwrap() as f32
        };
        let base = period_with_bend(0.0);
        let bent = period_with_bend(2.0);
        let ratio = base / bent;
        // +2 semitones = x1.1225
        assert!(
            (1.10..1.145).contains(&ratio),
            "bend +2 st should raise pitch ~12%: base period {base}, bent {bent}, ratio {ratio}"
        );
    }

    // --- Velocity response and mono voice mode ---------------------------

    /// The new controls at their defaults are the engine as it was: a
    /// render with `vel_amp 0.7`, `vel_filter 0.8` and `mono 0` written
    /// out must match one where they are absent, sample for sample, on
    /// the panel and on a song channel alike.
    #[test]
    fn default_velocity_and_mono_render_bit_identically() {
        let render = |extra: &str| {
            let mut vm = VoiceManager::new(48000.0, 8);
            vm.warm_up();
            crate::patch::load(&mut vm, crate::patch::FACTORY[1].1).unwrap();
            crate::patch::apply(&mut vm, extra).unwrap();
            let track = format!("cutoff 2500\nfilter_env 2\nglide 0.05\n{extra}");
            vm.set_channel_params(1, crate::song::params_from_patch(&track).unwrap());
            let mut out = Vec::new();
            // Overlaps, a detached re-press, and a range of velocities
            let score: [(u8, f32, u16, bool); 10] = [
                (48, 0.3, 0, true),
                (60, 0.9, 1, true),
                (55, 0.6, 0, true),
                (64, 1.0, 1, true),
                (48, 0.0, 0, false),
                (60, 0.0, 1, false),
                (60, 0.45, 1, true),
                (55, 0.0, 0, false),
                (64, 0.0, 1, false),
                (60, 0.0, 1, false),
            ];
            for (note, vel, ch, on) in score {
                if on {
                    vm.note_on_channel(note, vel, ch);
                } else {
                    vm.note_off_channel(note, ch);
                }
                for _ in 0..3000 {
                    let (l, r) = vm.render_next();
                    out.push((l.to_bits(), r.to_bits()));
                }
            }
            out
        };
        let absent = render("");
        assert!(
            absent.iter().any(|&(l, _)| f32::from_bits(l).abs() > 1e-3),
            "the reference render is silent"
        );
        assert!(
            absent == render("vel_amp 0.7\nvel_filter 0.8\nmono 0\n"),
            "the defaults written out changed the render"
        );
    }

    /// A panel voice with a contour slow enough to watch every stage,
    /// switched to mono.
    fn mono_panel() -> VoiceManager {
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.warm_up();
        crate::patch::load(&mut vm, crate::patch::FACTORY[0].1).unwrap();
        vm.set_attack(0.02);
        vm.set_decay(0.1);
        vm.set_sustain(0.6);
        vm.set_release(0.6);
        vm.set_mono(true);
        vm
    }

    fn run(vm: &mut VoiceManager, seconds: f32) {
        for _ in 0..(seconds * vm.sample_rate()) as usize {
            vm.render_next();
        }
    }

    /// The cards sounding (gated or ringing out), by index.
    fn sounding(vm: &VoiceManager) -> Vec<usize> {
        (0..vm.voices.len())
            .filter(|&i| vm.voices[i].is_active())
            .collect()
    }

    /// The one card a mono channel may have sounding.
    fn mono_card(vm: &VoiceManager) -> usize {
        let cards = sounding(vm);
        assert_eq!(
            cards.len(),
            1,
            "a mono channel must own one card: {cards:?}"
        );
        cards[0]
    }

    /// Mono legato: a note struck while another key is down moves the
    /// pitch and nothing else. Neither envelope re-strikes, so the level
    /// holds through the slur.
    #[test]
    fn mono_legato_moves_the_pitch_without_retriggering() {
        use crate::envelope::EnvelopeStage;
        let mut vm = mono_panel();
        vm.note_on(60, 0.8);
        run(&mut vm, 0.5);
        let i = mono_card(&vm);
        let before = vm.voices[i].envelope.level_for_test();
        assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain);

        vm.note_on(64, 0.8); // 60 still down
        assert_eq!(mono_card(&vm), i, "legato must stay on the same card");
        assert_eq!(vm.voices[i].note, Some(64));
        assert!(
            vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain,
            "legato re-struck the amp envelope"
        );
        assert!(
            !matches!(
                vm.voices[i].filter_env.stage_for_test(),
                EnvelopeStage::Attack | EnvelopeStage::Steal
            ),
            "legato re-struck the filter envelope"
        );
        for _ in 0..2400 {
            vm.render_next();
            let level = vm.voices[i].envelope.level_for_test();
            assert!(
                (level - before).abs() < 1e-3,
                "the level moved through a slur: {before} -> {level}"
            );
        }
    }

    /// Mono, detached: the next note re-strikes the SAME card, and its
    /// attack charges on from the release's level. No steal discharge, so
    /// no dip — and never a second card.
    #[test]
    fn mono_restrike_charges_on_from_the_release() {
        use crate::envelope::EnvelopeStage;
        let mut vm = mono_panel();
        vm.note_on(60, 0.8);
        run(&mut vm, 0.4);
        vm.note_off(60);
        run(&mut vm, 0.1);
        let i = mono_card(&vm);
        assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Release);
        let before = vm.voices[i].envelope.level_for_test();
        assert!(before > 0.1, "expected a ringing release, got {before}");

        vm.note_on(62, 0.8);
        assert_eq!(
            mono_card(&vm),
            i,
            "a detached note must re-strike the same card"
        );
        assert_eq!(vm.voices[i].note, Some(62));
        assert!(
            vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Attack,
            "a detached note must re-strike the envelope"
        );
        // Through the whole attack (it then turns into the decay)
        let mut prev = before;
        while vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Attack {
            vm.render_next();
            assert_eq!(mono_card(&vm), i);
            let level = vm.voices[i].envelope.level_for_test();
            assert!(level >= prev, "the re-strike dipped: {prev} -> {level}");
            prev = level;
        }
        assert!(prev >= 1.0, "the attack never completed: {prev}");
    }

    /// Last-note priority: lifting the sounding key falls back, legato, to
    /// the newest key still down; lifting a key that is not sounding only
    /// takes it off the stack; the last key up releases the voice.
    #[test]
    fn mono_note_stack_returns_to_the_held_key() {
        use crate::envelope::EnvelopeStage;
        let mut vm = mono_panel();
        for n in [60, 64, 67] {
            vm.note_on(n, 0.8);
            run(&mut vm, 0.05);
        }
        run(&mut vm, 0.3);
        let i = mono_card(&vm);
        assert_eq!(vm.voices[i].note, Some(67));

        vm.note_off(67);
        assert_eq!(mono_card(&vm), i);
        assert_eq!(
            vm.voices[i].note,
            Some(64),
            "must fall back to the newest held key"
        );
        assert!(vm.voices[i].is_held());
        assert!(
            vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Sustain,
            "the fall-back must be legato"
        );

        vm.note_off(60); // held, not sounding
        assert_eq!(vm.voices[i].note, Some(64));
        assert!(vm.voices[i].is_held(), "lifting a silent key cut the voice");

        vm.note_off(64);
        assert_eq!(mono_card(&vm), i);
        assert!(
            !vm.voices[i].is_held(),
            "the last key up must release the voice"
        );
        assert!(vm.voices[i].envelope.stage_for_test() == EnvelopeStage::Release);
    }

    /// The sustain pedal holds the mono gate open exactly where it would
    /// hold a poly key: the keys still decide the pitch, and the pedal's
    /// lift lets the voice go.
    #[test]
    fn mono_keeps_the_sustain_pedal() {
        let mut vm = mono_panel();
        vm.set_sustain_pedal(true);
        vm.note_on(60, 0.8);
        run(&mut vm, 0.2);
        vm.note_off(60);
        run(&mut vm, 0.1);
        let i = mono_card(&vm);
        assert!(vm.voices[i].is_held(), "the pedal must hold the lifted key");

        // No key down: a new gate, re-struck on the same card
        let before = vm.voices[i].envelope.level_for_test();
        vm.note_on(64, 0.8);
        vm.render_next();
        assert_eq!(mono_card(&vm), i);
        assert!(vm.voices[i].envelope.level_for_test() >= before);

        vm.note_on(67, 0.8); // 64 down: legato
        vm.note_off(67);
        assert_eq!(
            vm.voices[i].note,
            Some(64),
            "the stack still steers the pitch"
        );
        vm.note_off(64);
        assert!(
            vm.voices[i].is_held(),
            "the pedal must hold the last key too"
        );

        vm.set_sustain_pedal(false);
        assert!(sounding(&vm).iter().all(|&c| !vm.voices[c].is_held()));
    }

    /// Mono off is the polysynth, untouched: overlapping notes take their
    /// own cards, lifting one leaves the other alone, and a detached note
    /// goes to a fresh card.
    #[test]
    fn poly_allocation_is_unchanged() {
        let mut vm = mono_panel();
        vm.set_mono(false);
        vm.note_on(60, 0.8);
        run(&mut vm, 0.1);
        vm.note_on(64, 0.8);
        run(&mut vm, 0.1);
        assert_eq!(sounding(&vm).len(), 2);
        vm.note_off(64);
        let held: Vec<_> = vm.voices.iter().filter(|v| v.is_held()).collect();
        assert_eq!(held.len(), 1);
        assert_eq!(
            held[0].note,
            Some(60),
            "poly has no note stack to fall back on"
        );
        vm.note_off(60);
        run(&mut vm, 0.05);
        vm.note_on(62, 0.8);
        assert_eq!(
            sounding(&vm).len(),
            3,
            "a detached poly note takes a fresh card"
        );
    }

    /// Mono switched on or off in the middle of held notes (per-track
    /// automation) must leave nothing stuck: every key-up still finds
    /// the card it owes a release.
    #[test]
    fn switching_mono_mid_phrase_leaves_no_stuck_notes() {
        let held = |vm: &VoiceManager| vm.voices.iter().filter(|v| v.is_held()).count();
        let mut vm = VoiceManager::new(48000.0, 8);
        vm.set_channel_params(1, crate::song::params_from_patch("sustain 0.8\n").unwrap());

        // Poly chord, then mono arrives under it
        vm.note_on_channel(60, 0.8, 1);
        vm.note_on_channel(64, 0.8, 1);
        run(&mut vm, 0.1);
        assert_eq!(held(&vm), 2);
        vm.set_channel_param(1, Param::MonoSel, 1.0);
        vm.note_on_channel(67, 0.8, 1);
        assert_eq!(held(&vm), 1, "mono owns one card");
        vm.note_off_channel(67, 1);
        assert_eq!(held(&vm), 1, "67 up falls back to 64, still down");
        for n in [60, 64] {
            vm.note_off_channel(n, 1);
        }
        assert_eq!(held(&vm), 0, "a key-up was lost switching mono on");

        // Mono phrase, then poly returns before the keys lift
        vm.note_on_channel(60, 0.8, 1);
        vm.note_on_channel(64, 0.8, 1);
        assert_eq!(held(&vm), 1);
        vm.set_channel_param(1, Param::MonoSel, 0.0);
        for n in [60, 64] {
            vm.note_off_channel(n, 1);
        }
        assert_eq!(held(&vm), 0, "a key-up was lost switching mono off");
    }

    /// The voice cap is never silent: a note that finds every card
    /// sounding records whose sound it cut, a held note or a release
    /// tail, once per track with the first time and a count. Notes with a
    /// card free record nothing.
    #[test]
    fn a_stolen_note_is_recorded_once_per_track() {
        let sr = 48000.0;
        let mut vm = VoiceManager::new(sr, 8);
        vm.set_channel_params(1, ParamValues::default());
        vm.set_channel_params(2, ParamValues::default());
        for n in 0..8u8 {
            vm.note_on_channel(40 + n, 0.8, 1);
        }
        assert!(vm.voice_steals().is_empty(), "eight notes fit eight cards");
        for _ in 0..4800 {
            vm.render_next();
        }
        // the ninth note, 0.1 s in, takes the oldest held card from track 1
        vm.note_on_channel(70, 0.8, 2);
        vm.note_on_channel(71, 0.8, 2);
        let s = vm.voice_steals();
        assert_eq!(s.len(), 1, "one record per track that lost sound");
        assert_eq!(s[0].victim, 1);
        assert!(!s[0].head);
        assert_eq!(s[0].held, 2);
        assert_eq!(s[0].tails, 0);
        let (t, by) = s[0].first_held.unwrap();
        assert!((t - 0.1).abs() < 1e-9 && by == 2, "first at {t} s by {by}");
        // release everything; a new note on a full bank of release tails
        // cuts a tail, which is recorded apart from the held notes
        for n in 0..8u8 {
            vm.note_off_channel(40 + n, 1);
        }
        vm.note_off_channel(70, 2);
        vm.note_off_channel(71, 2);
        vm.render_next();
        vm.note_on_channel(80, 0.8, 2);
        let s = vm.voice_steals();
        let tails: u32 = s.iter().map(|s| s.tails).sum();
        assert_eq!(tails, 1, "{s:?}");
    }

    /// The tape deck's shared heads run out too, and say so.
    #[test]
    fn the_tape_deck_running_out_of_heads_is_recorded() {
        let mut vm = VoiceManager::new(48000.0, 8);
        let n = 48000;
        let data = std::sync::Arc::new(crate::sampler::SampleData {
            left: (0..n).map(|i| (i as f32 * 0.01).sin()).collect(),
            right: (0..n).map(|i| (i as f32 * 0.01).sin()).collect(),
            rate: 48000,
        });
        vm.set_sampler_slot(
            0,
            crate::sampler::SamplerSlot {
                data,
                cfg: Default::default(),
            },
        );
        let ch = crate::sampler::SAMPLER_CHANNEL_BASE;
        for k in 0..crate::sampler::NUM_HEADS as u8 {
            vm.note_on_channel(40 + k, 0.8, ch);
        }
        assert!(vm.voice_steals().is_empty());
        vm.note_on_channel(90, 0.8, ch);
        let s = vm.voice_steals();
        assert_eq!(s.len(), 1);
        assert!(s[0].head && s[0].victim == ch && s[0].held == 1, "{s:?}");
    }
}
