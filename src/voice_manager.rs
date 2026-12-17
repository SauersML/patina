use crate::buscomp::BusComp;
use crate::chorus::{Chorus, ChorusMode};
use crate::drums::{kit_for_channel, DrumMachine, DrumVoice, Kit, DRUM_CHANNEL};
use crate::fuzz::Fuzz;
use crate::lfo::Lfo;
use crate::macros::{Gang, Wiring};
use crate::noise::NoiseSource;
use crate::oscillator::{CircuitModel, Waveform, PROGRAM_V};
use crate::reverb::Reverb;
use crate::sampler::{slot_for_channel, SamplerBank, SamplerSlot, SAMPLER_CHANNEL_BASE};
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Cycles a beat (0 = `lfo_rate`, in Hz).
    pub lfo_per_beat: f32,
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
    /// Accent: octaves of filter-envelope decay across the velocity swing,
    /// and a third as much height (0 = out).
    pub vel_env: f32,
    /// Mono voice mode (SH-101 assigner): the channel owns one card
    /// stack, and overlapping notes slur on it without re-striking.
    pub mono: bool,
    pub reverb_decay: f32,
    pub reverb_wet: f32,
    pub reverb_tone: f32,
    pub reverb_pre: f32,
    /// The reverb's input low cut, Hz (`reverb::LOW_CUT_OFF` = out).
    pub reverb_lowcut: f32,
    /// The echo (echo.rs): insert level, time (s, or beats if above 0),
    /// feedback, loop lowpass (Hz), ping-pong crossfeed.
    pub echo: f32,
    pub echo_time: f32,
    pub echo_beats: f32,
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
    pub tape_azimuth: f32,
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
    // The rhythm section's panel (0..1 knob rotations, semitones for the toms)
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
    pub tm_level: f32,
    pub tm_decay: f32,
    pub lt_tune: f32,
    pub mt_tune: f32,
    pub ht_tune: f32,
    pub cr_level: f32,
    pub cr_tune: f32,
    pub cr_decay: f32,
    pub rd_level: f32,
    pub rd_tune: f32,
    pub rd_decay: f32,
    pub dr_drive: f32,
    pub dr_tone: f32,
    pub dr_kit: f32,
    pub br_room: f32,
    pub br_dust: f32,
    /// The player's keys: 0 play the panel's sound, 1 the drums.
    pub dr_keys: f32,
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
    /// The patch's `macro` lines and where its macros are turned (macros.rs).
    pub wiring: Wiring,
    pub macros: [f32; crate::macros::MACROS],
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
            Param::TomLevel => &mut self.tm_level,
            Param::TomDecay => &mut self.tm_decay,
            Param::LowTomTune => &mut self.lt_tune,
            Param::MidTomTune => &mut self.mt_tune,
            Param::HighTomTune => &mut self.ht_tune,
            Param::CrashLevel => &mut self.cr_level,
            Param::CrashTune => &mut self.cr_tune,
            Param::CrashDecay => &mut self.cr_decay,
            Param::RideLevel => &mut self.rd_level,
            Param::RideTune => &mut self.rd_tune,
            Param::RideDecay => &mut self.rd_decay,
            Param::DrumDrive => &mut self.dr_drive,
            Param::DrumTone => &mut self.dr_tone,
            Param::DrumKit => &mut self.dr_kit,
            Param::BreakRoom => &mut self.br_room,
            Param::BreakDust => &mut self.br_dust,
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
            lfo_per_beat: 0.0,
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
            vel_env: 0.0,
            mono: false,
            reverb_decay: crate::reverb::DECAY,
            reverb_wet: crate::reverb::WET,
            reverb_tone: 5500.0,
            reverb_pre: 0.012,
            reverb_lowcut: crate::reverb::LOW_CUT_OFF,
            echo: 0.0,
            echo_time: 0.5,
            echo_beats: 0.0,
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
            tape_azimuth: 0.0,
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
            tm_level: 0.8,
            tm_decay: 0.5,
            lt_tune: 0.0,
            mt_tune: 0.0,
            ht_tune: 0.0,
            cr_level: 0.8,
            cr_tune: 0.0,
            cr_decay: 0.5,
            rd_level: 0.8,
            rd_tune: 0.0,
            rd_decay: 0.5,
            dr_drive: 0.0,
            dr_tone: 1.0,
            dr_kit: 0.0,
            br_room: crate::drums::BR_ROOM,
            br_dust: crate::drums::BR_DUST,
            dr_keys: 0.0,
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
            wiring: Default::default(),
            macros: [0.0; crate::macros::MACROS],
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

/// One track's mixer strip, in signal order: the inserts (EQ, the drive
/// stage, the three bands of `ott=`, the filter), the fader (`gain`, times
/// the duck and the volume shaper), the strip compressor, `pan`, and the sends into the spring,
/// echo, reverb and chorus. `duck` is the sidechain: a key trigger (every
/// kick, or the notes of the track named by `duck_from=`) runs the
/// envelope through attack, hold and release, and the strip's gain dips
/// by `duck * env`. With several keys, each as deep as it says, the
/// deepest counts at every moment.
#[derive(Clone)]
pub struct ChannelMix {
    pub gain: f32,
    pub pan: f32,
    /// The sends into the spring, the echo, the reverb, the chorus and the
    /// granular send engine: where they are set, and where they stand on
    /// their way there.
    sends: [f32; 5],
    cur_sends: [f32; 5],
    /// Samples until every send has arrived; at 0 they stand where they are
    /// set.
    gliding: u32,
    /// When a note last started on this track, or on one of this bus's, in
    /// samples rendered.
    struck: u64,
    /// A guitar or a violin plays here, or on this bus. Its strokes are sent
    /// ahead of their beat, so the desk can't tell when one starts, and the
    /// sends jump.
    strokes: bool,
    pub duck: f32,
    /// It has a key, or something has fired its duck. Until then the envelope
    /// rests at 0, and so does `dip`, whatever `duck` says.
    ducks: bool,
    duck_times: DuckTimes,
    /// The level, dBFS, from which a `.level` key dips all the way.
    duck_level: f32,
    cur_gain: f32,
    cur_pan: f32,
    /// Fired by the kick, the listed hits, and every key at full depth.
    duck_env: DuckEnv,
    /// Nothing has sounded on this channel yet. While that holds, a fader,
    /// pan or send move lands where it is set instead of gliding there from
    /// unity: the de-zipper is for moves under sound, and gliding from 1
    /// let a kit track's first hit (`gain=0.2`, or `gain=0` meant to mute
    /// it) through at full level. A strip first set after its channel has
    /// played still glides from unity, where the channel stood.
    fresh: bool,
    /// What it takes off the gain this sample, worked out once by
    /// `advance_duck`: `duck` times the deepest envelope with no band.
    dip: f32,
    /// What keys the duck: none = every kit's kick.
    duck_keys: Vec<KeyedDuck>,
    /// The strip in parts, if a key names a band: it takes `dip` off too.
    duck_split: Option<Box<crate::inserts::SplitDuck>>,
    /// `duck_at=` hits key it (the song's DuckHit events), so the kick
    /// does not unless `duck_from=` asks.
    duck_listed: bool,
    /// The strip's own compressor (`comp=`), out when None.
    comp: Option<Box<crate::buscomp::BusComp>>,
    /// Where it waits while it is out: a lane or a macro may bring it back
    /// while the song plays, when nothing may ask for memory.
    comp_spare: Option<Box<crate::buscomp::BusComp>>,
    /// Its threshold (0 = out) and any knob a song has turned on it.
    comp_threshold: f32,
    comp_knobs: StripCompKnobs,
    eq: Option<Box<crate::inserts::Eq3>>,
    dist: Option<Box<crate::inserts::Dist>>,
    ott: crate::inserts::Ott,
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
    /// The worn cassette the part comes off (worn.rs), ahead of every insert.
    worn: Option<Box<crate::worn::Worn>>,
    /// The glitch insert (glitch.rs: beat repeat, reverse, tape stop),
    /// first of the inserts; None until a song touches it.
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
    /// Turns an s down (`deess=`), behind the compressor.
    deess: crate::deess::DeEss,
    /// The stereo image (`stereo=`), before the pan; out until set.
    image: Option<Box<crate::inserts::Imager>>,
    /// ...and no side below a frequency (`mono_below=`).
    mono_below: crate::inserts::MonoBelow,
    /// Runs through silence like a strip with a ringing insert, for an
    /// engine that stands in for the desk (`hold_strip_open`).
    held_open: bool,
    /// Someone has fetched the strip to put an insert on it (`strip_mut`).
    /// Until then it has none, and no sample asks after them one by one.
    inserts: bool,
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

/// The times all of a strip's duck envelopes keep.
#[derive(Clone, Copy)]
struct DuckTimes {
    /// Rise per sample (0 = it snaps to full, the kick duck's original
    /// behavior).
    attack_step: f32,
    /// Samples it holds at full before it releases.
    hold: u32,
    decay: f32,
}

#[derive(Clone, Copy)]
struct DuckEnv {
    level: f32,
    stage: DuckStage,
    hold_left: u32,
}

impl DuckEnv {
    fn new() -> Self {
        Self { level: 0.0, stage: DuckStage::Release, hold_left: 0 }
    }

    /// A key trigger: run the envelope from where it stands.
    fn trigger(&mut self, times: DuckTimes) {
        if times.attack_step > 0.0 {
            self.stage = DuckStage::Attack;
        } else {
            self.level = 1.0;
            self.start_hold(times);
        }
    }

    fn start_hold(&mut self, times: DuckTimes) {
        if times.hold > 0 {
            self.stage = DuckStage::Hold;
            self.hold_left = times.hold;
        } else {
            self.stage = DuckStage::Release;
        }
    }

    /// One sample.
    #[inline]
    fn advance(&mut self, times: DuckTimes) {
        match self.stage {
            DuckStage::Release => {
                self.level = crate::smoothing::flush(self.level * times.decay);
            }
            DuckStage::Attack => {
                self.level += times.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.start_hold(times);
                }
            }
            DuckStage::Hold => {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.stage = DuckStage::Release;
                    self.level *= times.decay;
                }
            }
        }
    }

    /// One sample behind a level instead of a trigger: down with it as fast
    /// as the attack lets it (`quickest` a sample if there is none), and up
    /// again after the hold, at the release.
    #[inline]
    fn follow(&mut self, to: f32, quickest: f32, times: DuckTimes) {
        if to >= self.level {
            let step = if times.attack_step > 0.0 { times.attack_step } else { quickest };
            self.level = (self.level + step).min(to);
            self.hold_left = times.hold;
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
        } else {
            self.level = crate::smoothing::flush(self.level * times.decay).max(to);
        }
    }
}

/// One of a strip's sidechain keys at work.
#[derive(Clone)]
struct KeyedDuck {
    key: DuckKey,
    /// Its own envelope, unless it dips the whole strip all the way: then it
    /// fires the strip's. A level always has its own, to follow.
    env: Option<DuckEnv>,
    ear: Ear,
}

/// What a key listens to: note-ons, or its channel's raw output (read from
/// the channel's tap, one sample late).
#[derive(Clone)]
enum Ear {
    Notes,
    /// `duck_from=TRACK.onset`
    Onset(Box<crate::inserts::OnsetDetector>),
    /// `duck_from=TRACK.level`
    Level(crate::inserts::LevelKey),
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

/// One of a strip's sidechain keys (`duck_from=`): the note-ons of one
/// channel, optionally only one drum voice or one note of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckKey {
    pub channel: u16,
    pub filter: KeyFilter,
    /// Its share of the strip's `duck=` (over 0, to 1), however hard the
    /// note is struck.
    pub depth: f32,
    /// What of the strip it dips, from and to in Hz (0 and infinity: an open
    /// end); None is all of it.
    pub band: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyFilter {
    Any,
    Note(u8),
    Drum(DrumVoice),
    /// The channel's audio, not its notes: an onset detector on its raw
    /// output (`duck_from=TRACK.onset`).
    Onset,
    /// How loud that audio is (`duck_from=TRACK.level`).
    Level,
}

impl DuckKey {
    fn hears(&self, channel: u16, note: u8) -> bool {
        channel == self.channel
            && match self.filter {
                KeyFilter::Any => true,
                KeyFilter::Note(n) => n == note,
                KeyFilter::Drum(v) => DrumVoice::for_note(note) == Some(v),
                KeyFilter::Onset | KeyFilter::Level => false,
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
    /// The full mod wheel's vibrato, cents.
    wheel_cents: f32,
    modulation: (f32, f32, f32),
    per_beat: f32,
    own: Option<OwnWheels>,
}

/// A pitch wheel and a mod wheel that are one channel's alone, as every
/// instrument of a .mid file has them. A channel without follows the song's.
#[derive(Clone, Copy)]
struct OwnWheels {
    bend: f32,
    bend_target: f32,
    vibrato: f32,
}

impl ChannelLfo {
    fn new(sample_rate: f32, params: &ParamValues) -> Self {
        let mut generator = Lfo::new(sample_rate);
        generator.set_rate(params.lfo_rate);
        generator.set_shape(params.lfo_shape);
        Self {
            generator,
            depths: (params.lfo_pitch, params.lfo_filter, params.lfo_pwm),
            wheel_cents: WHEEL_CENTS,
            modulation: (1.0, 0.0, 0.0),
            per_beat: params.lfo_per_beat,
            own: None,
        }
    }

    fn configure(&mut self, params: &ParamValues) {
        self.generator.set_rate(params.lfo_rate);
        self.generator.set_shape(params.lfo_shape);
        self.depths = (params.lfo_pitch, params.lfo_filter, params.lfo_pwm);
        self.per_beat = params.lfo_per_beat;
    }
}

/// A send set this soon after a note's start belongs to that note, s. (A note
/// goes out ahead of its beat where it plays off a worn tape, by 27 ms at most
/// for its track's and as much again for its bus's.)
const WITH_A_NOTE_S: f32 = 0.06;
/// How long a send glides, s: twelve times the glide's time constant. Before
/// that `f32` has stopped getting nearer, 90 dB under the send, and it lands.
const SEND_GLIDE_S: f32 = 0.25;
/// How much of the room that the whole mix gets a recorded voice gets, in a
/// song that names neither. A fifth: 14 dB less.
pub(crate) const VOICE_ROOM: f32 = 0.2;

/// Take the glitch from `there`, or the stages that this one doesn't have.
fn take_glitch(here: &mut Option<Box<crate::glitch::Glitch>>, there: &mut Option<Box<crate::glitch::Glitch>>) {
    if here.is_none() {
        std::mem::swap(here, there);
    } else if let (Some(here), Some(there)) = (here, there) {
        here.take_missing(there);
    }
}

impl ChannelMix {
    fn new(sample_rate: f32) -> Self {
        ChannelMix {
            gain: 1.0,
            pan: 0.0,
            sends: [0.0; 5],
            cur_sends: [0.0; 5],
            gliding: 0,
            struck: 0,
            strokes: false,
            duck: 0.0,
            ducks: false,
            duck_times: DuckTimes {
                attack_step: 0.0,
                hold: 0,
                decay: duck_decay_for(0.18, sample_rate),
            },
            duck_level: crate::inserts::LevelKey::FULL_DB,
            cur_gain: 1.0,
            cur_pan: 0.0,
            duck_env: DuckEnv::new(),
            dip: 0.0,
            fresh: true,
            duck_keys: Vec::new(),
            duck_split: None,
            duck_listed: false,
            comp: None,
            comp_spare: None,
            comp_threshold: 0.0,
            comp_knobs: StripCompKnobs::default(),
            eq: None,
            dist: None,
            ott: crate::inserts::Ott::new(sample_rate),
            filter: None,
            shaper: None,
            shape_depth: 1.0,
            shape_k: crate::smoothing::approach(0.002, sample_rate),
            voice_sum: (0.0, 0.0),
            voice_fed: false,
            worn: None,
            glitch: None,
            xmod: None,
            gran: None,
            spec: None,
            side: (0.0, 0.0),
            bin: None,
            body: None,
            image: None,
            mono_below: crate::inserts::MonoBelow::new(sample_rate),
            deess: crate::deess::DeEss::new(sample_rate),
            held_open: false,
            inserts: false,
        }
    }

    /// False: nothing that `stateful` or `rings_on` asks after is there.
    #[inline]
    fn may_have_inserts(&self) -> bool {
        #[cfg(test)]
        assert!(self.inserts || self.comp.is_none() && !self.any_that_ring(), "an insert came in by `plain_strip`");
        self.inserts
    }

    /// Set a send (in `sends`' order) at the sample `now`. Under a held sound
    /// it glides, or the room would ring with the click. Set together with a
    /// note it lands: that note's attack is what a throw on the beat is for,
    /// and it covers the step. (A legato note has none; there it just jumps.)
    fn set_send(&mut self, i: usize, value: f32, now: u64, sample_rate: f32) {
        self.sends[i] = value;
        let since = now.saturating_sub(self.struck) as f32;
        if self.fresh || self.strokes || since < WITH_A_NOTE_S * sample_rate {
            self.cur_sends[i] = value;
        } else if self.cur_sends[i] != value {
            self.gliding = (SEND_GLIDE_S * sample_rate) as u32;
        }
    }

    /// A note starts at the sample `now`: a send still on its way lands.
    fn land_sends(&mut self, now: u64) {
        self.struck = now;
        self.cur_sends = self.sends;
        self.gliding = 0;
    }

    /// Take the inserts from `with` that are missing here, as they were built.
    fn take_missing(&mut self, with: &mut ChannelMix) {
        fn take<T>(here: &mut Option<T>, there: &mut Option<T>) {
            if here.is_none() {
                std::mem::swap(here, there);
            }
        }
        take(&mut self.eq, &mut with.eq);
        take(&mut self.dist, &mut with.dist);
        take(&mut self.filter, &mut with.filter);
        take(&mut self.image, &mut with.image);
        take_glitch(&mut self.glitch, &mut with.glitch);
        if self.comp.is_none() {
            let one = if with.comp.is_some() { &mut with.comp } else { &mut with.comp_spare };
            take(&mut self.comp_spare, one);
        }
        self.inserts |= with.inserts;
    }

    #[cfg(test)]
    pub(crate) fn has_built(&self) -> bool {
        let glitch = self.glitch.as_ref().is_some_and(|g| g.stages().contains(&true));
        self.eq.is_some() || self.dist.is_some() || self.filter.is_some() || self.image.is_some() || self.comp_spare.is_some() || glitch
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
            self.comp_spare = self.comp.take().or(self.comp_spare.take());
            return;
        }
        let k = self.comp_knobs;
        let comp = self
            .comp
            .get_or_insert_with(|| {
                let new = crate::buscomp::BusComp::new(sample_rate);
                match self.comp_spare.take() {
                    Some(mut spare) => {
                        *spare = new;
                        spare
                    }
                    None => Box::new(new),
                }
            });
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
        self.may_have_inserts() && (self.comp.is_some() || self.any_that_ring())
    }

    /// The inserts that keep sounding after their input stops (filters
    /// ringing, a recorded slice, a grain cloud, a routed feedback loop):
    /// a sampler slot's strip with one runs on through the slot's silence.
    fn rings_on(&self) -> bool {
        self.may_have_inserts() && self.any_that_ring()
    }

    fn any_that_ring(&self) -> bool {
        self.held_open
            || self.duck_split.is_some()
            || self.eq.is_some()
            || self.dist.is_some()
            || self.ott.is_active()
            || self.filter.is_some()
            || self.worn.is_some()
            || self.glitch.is_some()
            || self.xmod.is_some()
            || self.gran.is_some()
            || self.spec.is_some()
            || self.bin.is_some()
            || self.body.is_some()
            || self.image.is_some()
            || self.mono_below.is_active()
            || self.deess.is_active()
    }

    /// The kick, or a listed hit: the strip's duck fires.
    fn trigger_duck(&mut self) {
        self.ducks = true;
        self.duck_env.trigger(self.duck_times);
    }

    /// Fire the duck of every key that `hears`.
    #[inline]
    fn key_duck(&mut self, mut hears: impl FnMut(&mut KeyedDuck) -> bool) {
        for k in &mut self.duck_keys {
            if hears(k) {
                k.env.as_mut().unwrap_or(&mut self.duck_env).trigger(self.duck_times);
            }
        }
    }

    /// One sample of the duck envelopes.
    #[inline]
    fn advance_duck(&mut self) {
        if !self.ducks {
            return;
        }
        self.duck_env.advance(self.duck_times);
        for k in &mut self.duck_keys {
            match (&mut k.env, &k.ear) {
                (Some(env), Ear::Level(source)) => env.follow(source.depth, source.quickest, self.duck_times),
                (Some(env), _) => env.advance(self.duck_times),
                (None, _) => {}
            }
        }
        self.dip = self.duck * self.duck_dip();
        // ...and in each band the deepest of those that reach it
        if let Some(split) = self.duck_split.as_mut() {
            split.set_all(1.0 - self.dip);
            for k in &self.duck_keys {
                if let (Some(env), Some(band)) = (&k.env, k.key.band) {
                    split.dip(band, self.duck * k.key.depth * env.level);
                }
            }
        }
    }

    /// How far the whole strip is ducked, 0..1 of its `duck`: the deepest key
    /// with no band.
    #[inline]
    fn duck_dip(&self) -> f32 {
        self.duck_keys.iter().fold(self.duck_env.level, |dip, k| match &k.env {
            Some(env) if k.key.band.is_none() => dip.max(k.key.depth * env.level),
            _ => dip,
        })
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
    pub(crate) left: f32,
    pub(crate) right: f32,
    sends: SendBus,
    /// `bus mix`'s fader, duck and shaper this sample; None without one.
    mix_gain: Option<f32>,
}

/// One sample between the master chain's two halves.
#[derive(Clone, Copy, Default)]
pub(crate) struct MasterFrame {
    pub(crate) left: f32,
    pub(crate) right: f32,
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

/// A source's sample as the desk takes it, in volts. One that isn't a number,
/// or lies 100 dB over anything a source plays, is silence: the filters behind
/// it would keep it to the end of the song, and over the bleed it would break
/// one voice card after the other. (An instrument looks at its own, where it
/// is made: `physical::guard`.)
#[inline(always)]
fn sound((l, r): (f32, f32)) -> (f32, f32) {
    match l.abs() + r.abs() < 1e6 {
        true => (l, r),
        false => silence(),
    }
}

/// (Kept out of the way: a sample that is a number never gets here.)
#[cold]
#[inline(never)]
fn silence() -> (f32, f32) {
    (0.0, 0.0)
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

/// A strip a stem bounce leaves unheard still runs if something listens to it:
/// a track it drives, or whatever hears the bus it is on (a duck's key, an
/// exciter). Its output reaches that bus's tap and nothing else.
fn strip_unheard(
    mix: Option<&mut ChannelMix>,
    buses: &Option<Box<Buses>>,
    taps: &mut [Tap],
    ch: u16,
    (l, r): (f32, f32),
) {
    let bus = bus_of(buses, ch).filter(|bus| taps.iter().any(|t| t.channel == *bus));
    if bus.is_none() && !mix.as_ref().is_some_and(|m| m.xmod.is_some()) {
        return;
    }
    let (l, r) = match mix {
        Some(m) => strip_one(m, l, r, &mut SendBus::default()),
        None => (l, r),
    };
    if let Some(bus) = bus {
        tap_add(taps, bus, l, r);
    }
}

/// Whether a player's hands play `channel` (the keyboard, a voice played by id
/// over OSC, or the voice box unless the song sings), and not the song.
fn by_hand(hands: &crate::keys::Hands, channel: u16) -> bool {
    hands.own(channel) || is_osc_channel(channel) || channel == VOX_CHANNEL && !hands.song_sings
}

/// Whether a macro of `channel`'s has its mod wheel, which then does nothing
/// else there.
fn wheel_is_taken(macros: &[Gang], channel: u16) -> bool {
    macros.iter().any(|g| g.channel == channel && g.takes_wheel())
}

fn bend_ratio(semitones: f32) -> f32 {
    (semitones.clamp(-24.0, 24.0) / 12.0).exp2()
}

fn is_piano(instruments: &[Option<Box<crate::physical::Instrument>>], channel: u16) -> bool {
    crate::physical::instrument_for_channel(channel)
        .and_then(|i| instruments.get(i)?.as_ref())
        .is_some_and(|inst| matches!(inst.body, crate::physical::Body::Piano(_)))
}

/// Whether a key let go on `channel` waits for the pedal to go up. The voice
/// cards hold their own notes, a piano has its dampers, a drum just rings.
fn waits_for_pedal(instruments: &[Option<Box<crate::physical::Instrument>>], channel: u16) -> bool {
    slot_for_channel(channel).is_some()
        || crate::stand::place(channel).is_some()
        || (crate::physical::instrument_for_channel(channel).is_some() && !is_piano(instruments, channel))
}

/// A channel the voice cards play (a synth track or the panel), as
/// opposed to the voice box, a kit board, a tape slot or an instrument,
/// which reach their strips by their own paths.
fn card_channel(ch: u16) -> bool {
    ch != VOX_CHANNEL
        && kit_for_channel(ch).is_none()
        && slot_for_channel(ch).is_none()
        && crate::physical::instrument_for_channel(ch).is_none()
        && crate::stand::place(ch).is_none()
        && bus_for_channel(ch).is_none()
        && ch != MIX_CHANNEL
}

/// Strips run in volts; thresholds and drive are dBFS at the bus (after the
/// summing amp converts volts to sample units at unity volume). Detecting in
/// volts read every part ~20 dB hot.
const TO_BUS: f32 = 0.7 / PROGRAM_V;

/// The inserts a strip's fader comes after.
fn ahead_of_the_fader(m: &mut ChannelMix, mut l: f32, mut r: f32) -> (f32, f32) {
    // A routed feed comes in and the ring modulator multiplies, ahead of
    // every insert (xmod.rs)
    if let Some(x) = m.xmod.as_mut() {
        (l, r) = x.input(l, r);
    }
    // The tape the part was recorded on, before anything the desk does
    if let Some(w) = m.worn.as_mut() {
        (l, r) = w.process(l, r);
    }
    // The glitch insert comes next, so everything else on the strip (EQ,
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
    // (ahead of the fader and the duck, which it would undo)
    if m.ott.is_active() {
        let (ol, or) = m.ott.process(l * TO_BUS, r * TO_BUS);
        (l, r) = (ol / TO_BUS, or / TO_BUS);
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
    (l, r)
}

/// The inserts between a strip's fader and its pan.
fn behind_the_fader(m: &mut ChannelMix, mut l: f32, mut r: f32) -> (f32, f32) {
    // the strip's compressor sits after the fader and before pan and sends,
    // so the rooms hear the compressed part
    if let Some(c) = m.comp.as_mut() {
        let (cl, cr) = c.process(l * TO_BUS, r * TO_BUS);
        (l, r) = (cl / TO_BUS, cr / TO_BUS);
    }
    // (last of what shapes the tone, so it meets the s that the EQ, the
    // drive and the compressor made, and the rooms hear it tamed)
    if m.deess.is_active() {
        (l, r) = m.deess.process(l, r);
    }
    // the image comes before the pan and the sends: a widened part fills
    // the rooms as wide as it sounds dry
    if let Some(im) = m.image.as_mut() {
        (l, r) = im.process(l, r);
    }
    if m.mono_below.is_active() {
        (l, r) = m.mono_below.process(l, r);
    }
    (l, r)
}

/// One strip, one stereo sample (see `strip`).
#[inline]
fn strip_one(m: &mut ChannelMix, l: f32, r: f32, sends: &mut SendBus) -> (f32, f32) {
    let (mut l, mut r) = (l, r);
    // Not every track plays notes: a guitar and a violin send events, ahead
    // of their beat, and the voice box speaks. They have entered once they
    // are heard.
    m.fresh &= l == 0.0 && r == 0.0;
    if m.may_have_inserts() {
        (l, r) = ahead_of_the_fader(m, l, r);
    }
    let mut g = m.cur_gain;
    match m.duck_split.as_mut() {
        Some(split) => (l, r) = split.process(l, r),
        None => g *= 1.0 - m.dip,
    }
    if let Some(sh) = m.shaper.as_ref() {
        g *= sh.1;
    }
    let (mut l, mut r) = (l * g, r * g);
    if m.may_have_inserts() {
        (l, r) = behind_the_fader(m, l, r);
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
    let [spring, echo, reverb, chorus, gran] = m.cur_sends;
    tap(&mut sends.spring, spring);
    tap(&mut sends.echo, echo);
    tap(&mut sends.reverb, reverb);
    tap(&mut sends.chorus, chorus);
    tap(&mut sends.gran, gran);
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
                let y = voices[i].filter.process(to.input, to.cutoff_mult());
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
                let y = voice.filter.process(to.input, to.cutoff_mult());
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

/// The note a player struck last: where the next one glides from, the "hold
/// capacitor" of US 3,991,645.
#[derive(Clone, Copy)]
struct LastNote {
    /// Octaves from A440.
    cv: f32,
    /// When it was struck, on the clock of `samples_rendered`.
    at: u64,
    /// The age of its cards.
    age: u64,
}

/// Whose last note a note on `channel` glides from: its own track's. The voices
/// played by id are one player, though each has a channel of its own.
fn glide_hand(channel: u16) -> u16 {
    if is_osc_channel(channel) { OSC_CHANNEL_BASE } else { channel }
}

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

/// The bus `ch` is mixed on, if any.
fn bus_of(buses: &Option<Box<Buses>>, ch: u16) -> Option<u16> {
    let b = buses.as_ref()?;
    b.of.get(&ch).map(|&i| b.chans[i])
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

/// What the full mod wheel adds to the vibrato, cents, unless the patch gives
/// the wheel to a macro.
const WHEEL_CENTS: f32 = 75.0;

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
    /// The synth block the keyboard plays in place of the panel's sound.
    stand: crate::stand::Stand,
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
    /// The seconds the echo was last given: by the knob, or by a macro that has
    /// it, and then `params` says where the knob stands instead.
    echo_time: f32,
    lfo: Lfo,
    substrate: Substrate,
    prev_current: f32,
    slew_left: SlewLimiter,
    slew_right: SlewLimiter,
    sample_rate: f32,
    /// By `glide_hand`.
    last_notes: ChannelMap<LastNote>,
    /// Whoever struck it.
    last_note: Option<LastNote>,
    /// Tracks that glide from `last_note` (`glide_from=any`).
    glide_from_any: Vec<u16>,
    // Performance controllers (live playing state, not patch parameters):
    // pitch bend as a slewed frequency ratio, mod wheel adding vibrato
    // depth, and the sustain pedal with its held-note bookkeeping
    bend_target: f32,
    bend_ratio: f32,
    bend_smooth_k: f32,
    mod_wheel: f32,
    /// Samples since the tracks on the keys last heard of the wheels.
    wheel_wait: u32,
    /// The song's own wheels (`automate bend`, `automate mod_wheel`); those
    /// above are the player's.
    song_bend_target: f32,
    song_bend_ratio: f32,
    song_mod_wheel: f32,
    /// `WHEEL_CENTS` for the panel's voices, or 0.
    wheel_cents: f32,
    pedal_down: bool,
    /// The song's own sustain pedal (`automate pedal`).
    song_pedal: bool,
    /// What the keyboard plays, and which of its keys are down.
    hands: crate::keys::Hands,
    /// No sound output asks for blocks. Keys and pads that begin now would all
    /// strike at once in the next one, so they don't begin. All else passes.
    pub nobody_listens: bool,
    /// Every key down on each channel, oldest first. On a mono channel
    /// this is the SH-101's note stack: last-note priority, and lifting
    /// the sounding key falls back to the newest key still down.
    held_keys: ChannelMap<Vec<u8>>,
    note_counter: u64,
    /// Sample clock, for the chord-detection window on glide.
    samples_rendered: u64,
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
    /// The strips that stand outside the room, and each one's own send into
    /// it (`set_aside`).
    aside: Vec<(u16, f32)>,
    /// `bus mix`'s EQ, out until a song turns one of its gains.
    mix_eq: crate::inserts::Eq3,
    /// Cross-track routes (xmod.rs); None until a song routes one track
    /// into another.
    routes: Option<Box<crate::xmod::RouteTable>>,
    /// A panic has shut every feed; the next note of a routed track opens them.
    feeds_shut: bool,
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
    /// Something has spoken to or played the voice box (`wake_vox`).
    vox_awake: bool,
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
    /// The macros at work, a gang for each channel that has some.
    macros: Vec<Gang>,
    /// The channel whose macros are turning their knobs right now.
    turning: Option<u16>,
    /// Offline bounces may render the cards on several cores (see
    /// CardPool); the audio callback never does.
    card_pool: Option<CardPool>,
    card_in: Vec<CardIn>,
    card_out: Vec<Option<(f32, f32)>>,
    pub params: ParamValues,
    /// What the song on this engine sets on the panel as it begins; None: there
    /// is no song.
    pub(crate) song_sets: Option<Vec<(Param, f32)>>,
    /// The place in `patch::FACTORY` a MIDI program change last loaded, and
    /// the knobs as it left them. For the panel, which takes it.
    pub program: Option<(usize, ParamValues)>,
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
            stand: crate::stand::Stand::new(sample_rate),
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
            echo_time: params.echo_time,
            lfo: Lfo::new(sample_rate),
            substrate: Substrate::new(sample_rate),
            prev_current: 0.0,
            slew_left: SlewLimiter::new(sample_rate),
            slew_right: SlewLimiter::new(sample_rate),
            sample_rate,
            last_notes: ChannelMap::with_capacity_and_hasher(128, Default::default()),
            last_note: None,
            glide_from_any: Vec::new(),
            bend_target: 1.0,
            bend_ratio: 1.0,
            bend_smooth_k: BEND_SLEW / sample_rate,
            mod_wheel: 0.0,
            wheel_wait: 0,
            song_bend_target: 1.0,
            song_bend_ratio: 1.0,
            song_mod_wheel: 0.0,
            wheel_cents: WHEEL_CENTS,
            pedal_down: false,
            song_pedal: false,
            hands: crate::keys::Hands::default(),
            nobody_listens: false,
            held_keys,
            note_counter: 0,
            samples_rendered: 0,
            channel_params,
            channel_lfos,
            // (room for the panel's strip, and no more than the first strip
            // would ask for: with more, the strips would be summed in another
            // order)
            channel_mix: ChannelMap::with_capacity_and_hasher(1, Default::default()),
            sounded: ChannelMap::with_capacity_and_hasher(LIVE_CHANNELS, Default::default()),
            song_beat: 0.0,
            beat_step: 120.0 / 60.0 / sample_rate as f64,
            bus_glitch: None,
            buses: None,
            mix_strip: false,
            aside: Vec::new(),
            mix_eq: crate::inserts::Eq3::new(sample_rate),
            routes: None,
            feeds_shut: false,
            bus_gran: None,
            send_gran: None,
            bus_spec: None,
            bus_body: None,
            spec_links: Vec::new(),
            master_peak: crate::limiter::MasterPeak::new(sample_rate),
            vox_awake: false,
            ahead: Vec::new(),
            stems: None,
            solo: None,
            solo_asked: Vec::new(),
            steals: Vec::with_capacity(LIVE_CHANNELS),
            macros: Vec::with_capacity(LIVE_CHANNELS),
            turning: None,
            card_pool: None,
            card_in: vec![CardIn::default(); num_voices],
            card_out: vec![None; num_voices],
            params,
            song_sets: None,
            program: None,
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

    /// The chassis is as warm as after so many seconds.
    pub(crate) fn on_for(&mut self, seconds: f64) {
        self.substrate.on_for(seconds);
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
        for (note, down) in states.iter_mut().enumerate() {
            *down |= self.hands.holds(note as u8);
        }
        states
    }

    /// A key of the keyboard goes down: the panel's sound (with `dr_keys` its
    /// drums), or the track's that `play_keys_on` chose.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if self.nobody_listens {
            return;
        }
        // (a drum is hit, not held: its key has nothing to let go of)
        if self.params.dr_keys > 0.5 && self.hands.channel() == 0 {
            return self.note_on_channel(note, velocity, DRUM_CHANNEL);
        }
        let (channel, before) = self.hands.press(note, velocity, self.samples_rendered);
        if before != channel {
            self.note_off_channel(note, before);
        }
        self.note_on_channel(note, velocity, channel);
    }

    /// Put a track's sound within the keyboard's reach, for `play_keys_on`.
    /// Makes the room that its first key would otherwise have to ask for,
    /// however many tracks have sounded by then, so call it before the audio
    /// starts.
    pub(crate) fn offer_keys(&mut self, offer: crate::keys::Offer) {
        self.held_keys.entry(offer.channel).or_insert_with(|| Vec::with_capacity(128));
        self.sounded.reserve(128);
        self.steals.reserve(64);
        self.hands.offer(offer);
        // (it was the song's until now, and so was its wheel)
        self.wheel_to_macros(true);
    }

    /// Room for a strip of the panel's own, however many the song has: the macros
    /// of a sound picked while it plays may be the first to turn it. (Not for every
    /// song: in a list that has grown the strips are summed in another order, which
    /// would change the last bits of a render.)
    pub(crate) fn make_room_for_the_panel(&mut self) {
        self.channel_mix.reserve(1);
    }

    /// Set up tracks that are to join another engine: these of `song`, with their knobs
    /// standing so.
    pub(crate) fn joining(song: &crate::song::Song, tracks: &[u16], sample_rate: f32) -> Self {
        let mut vm = VoiceManager::new(sample_rate, 0);
        crate::song::register_part(&mut vm, song, crate::song::Part::Joining(tracks));
        vm
    }

    /// A strip at rest for a track that plays on another engine, with the inserts on it
    /// that these knobs ask for (`lend`). Channel 0's carries the whole mix's glitch.
    pub(crate) fn strip_with<'a>(
        &mut self,
        channel: u16,
        knobs: impl Iterator<Item = &'a crate::song::EventKind>,
    ) -> ChannelMix {
        knobs.for_each(|kind| crate::song::dispatch(self, kind));
        let mut strip = ChannelMix::new(self.sample_rate);
        // (its track may be sounding)
        strip.fresh = false;
        if channel == 0 {
            strip.glitch = self.bus_glitch.take();
        } else if let Some(mut set) = self.channel_mix.remove(&channel) {
            strip.take_missing(&mut set);
        }
        strip
    }

    /// Put the inserts of these strips on the tracks on these channels, where they are
    /// missing, or the strip itself. After `take_in`, which has brought room for them. The
    /// audio callback calls this, and it neither makes nor frees anything.
    pub(crate) fn lend(&mut self, strips: &mut [(u16, Option<ChannelMix>)]) {
        for (channel, strip) in strips {
            let Some(lent) = strip else { continue };
            if *channel == 0 {
                take_glitch(&mut self.bus_glitch, &mut lent.glitch);
            } else if let Some(here) = self.channel_mix.get_mut(channel) {
                here.take_missing(lent);
            } else if let Some(strip) = strip.take() {
                self.channel_mix.insert(*channel, strip);
            }
        }
    }

    /// Nothing but these tracks is wanted of this engine: the rest goes, and there is
    /// room for `more` tracks beside them. Before `take_in`.
    pub(crate) fn make_room_for(&mut self, tracks: &[u16], more: usize) {
        fn only<V>(all: &mut ChannelMap<V>, tracks: &[u16], more: usize) {
            all.retain(|channel, _| tracks.contains(channel));
            all.reserve(more);
        }
        only(&mut self.channel_params, tracks, more);
        only(&mut self.channel_lfos, tracks, more);
        only(&mut self.channel_mix, tracks, more);
        self.held_keys = tracks.iter().map(|channel| (*channel, Vec::with_capacity(16))).collect();
        self.held_keys.reserve(more);
        self.sounded.reserve(more);
        self.macros.retain(|gang| tracks.contains(&gang.channel));
        self.macros.reserve(more);
        self.kits.reserve(more);
        self.taps.reserve(more);
        self.spec_links.reserve(more);
    }

    /// The song on this engine goes on with more tracks: those that `with` was set up
    /// for, on channels that nothing here has. The audio callback calls this, and it
    /// neither makes nor frees anything: `with` has room for what is here, and takes
    /// what is done with.
    pub(crate) fn take_in(&mut self, with: &mut VoiceManager) {
        fn join<V>(here: &mut ChannelMap<V>, with: &mut ChannelMap<V>) {
            with.extend(here.drain());
            std::mem::swap(here, with);
        }
        join(&mut self.channel_params, &mut with.channel_params);
        join(&mut self.channel_lfos, &mut with.channel_lfos);
        join(&mut self.channel_mix, &mut with.channel_mix);
        join(&mut self.held_keys, &mut with.held_keys);
        join(&mut self.sounded, &mut with.sounded);
        // (in the order of their channels, and the new ones come last)
        let new = with.kits.len();
        with.kits.append(&mut self.kits);
        with.kits.rotate_left(new);
        std::mem::swap(&mut self.kits, &mut with.kits);
        if with.instruments.len() > self.instruments.len() {
            for (here, there) in self.instruments.iter_mut().zip(&mut with.instruments) {
                std::mem::swap(here, there);
            }
            std::mem::swap(&mut self.instruments, &mut with.instruments);
        }
        self.sampler.take_in(&mut with.sampler);
        with.macros.append(&mut self.macros);
        std::mem::swap(&mut self.macros, &mut with.macros);
        with.taps.retain(|tap| !self.taps.iter().any(|t| t.channel == tap.channel));
        with.taps.append(&mut self.taps);
        std::mem::swap(&mut self.taps, &mut with.taps);
        with.spec_links.append(&mut self.spec_links);
        std::mem::swap(&mut self.spec_links, &mut with.spec_links);
        std::mem::swap(&mut self.glide_from_any, &mut with.glide_from_any);
        std::mem::swap(&mut self.buses, &mut with.buses);
    }

    /// The keyboard plays `channel`'s sound from its next key on: 0, the
    /// panel's, or one of `keys_offers`.
    pub fn play_keys_on(&mut self, channel: u16) {
        self.hands.play_on(channel);
    }

    /// Where the keyboard plays the panel's sound, it plays `block` from its next
    /// key on. The keys that are down keep the sound they have. What had to make
    /// room for it comes back: free it once the engine is unlocked.
    #[must_use]
    pub fn play_block(&mut self, block: Box<crate::stand::Block>) -> Option<Box<crate::stand::Block>> {
        let old = self.stand.put(block);
        self.stand.set_clock(self.song_beat, self.beat_step);
        self.hands.panel = self.stand.channel();
        old
    }

    /// And the panel's own sound again. A block's notes ring on.
    pub fn play_panel(&mut self) {
        self.stand.leave();
        self.hands.panel = 0;
    }

    /// The block that sounds in place of the panel.
    pub fn block(&self) -> Option<&crate::stand::Block> {
        self.stand.block()
    }

    /// A hand turns knob `i` of that block.
    pub fn turn_block(&mut self, i: usize, value: f32) {
        if let Some(b) = self.stand.block_mut() {
            b.turn(i, value);
        }
    }

    /// A block that is done with and has died away, for the caller to free, once
    /// the engine is unlocked. None when there is none.
    pub fn spare_block(&mut self) -> Option<Box<crate::stand::Block>> {
        self.stand.spare()
    }

    /// Follow on `other`, whose place this engine takes: the blocks go on as they
    /// sound, with the keys that hold them. It asks for no memory.
    pub(crate) fn take_over_blocks(&mut self, other: &mut VoiceManager) {
        if other.stand.is_empty() {
            return;
        }
        self.stand.take_over(&mut other.stand);
        self.stand.set_clock(self.song_beat, self.beat_step);
        self.hands.take_over(&other.hands, self.samples_rendered, other.samples_rendered);
    }

    /// The channel whose sound the next key plays.
    pub fn keys_channel(&self) -> u16 {
        self.hands.channel()
    }

    /// The keys a player holds, with a finger or with the pedal. None of the
    /// song's notes. By note, and it asks for no memory.
    pub fn keys_held(&self) -> impl Iterator<Item = crate::keys::HeldKey> + '_ {
        (0..=u8::MAX).filter_map(|note| self.hands.held(note, self.samples_rendered))
    }

    /// The tracks' sounds within the keyboard's reach.
    pub fn keys_offers(&self) -> &[crate::keys::Offer] {
        self.hands.offers()
    }

    /// Store a per-channel parameter snapshot; voices triggered on that
    /// channel are configured from it (the song engine's per-track patches).
    pub fn set_channel_params(&mut self, channel: u16, p: ParamValues) {
        self.channel_params.insert(channel, p);
        self.channel_lfos
            .entry(channel)
            .and_modify(|lfo| {
                lfo.configure(&p);
                // (they were the last song's)
                lfo.own = None;
            })
            .or_insert_with(|| ChannelLfo::new(self.sample_rate, &p));
        self.update_channel_pitch_shift(channel, p.pitch_shift);
        self.set_gang(channel, &p);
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
        self.plain_strip(bus);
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

    /// Recorded voices stand outside the room: `reverb_wet` sends the whole
    /// mix into it, and each of these strips takes its own part back with its
    /// send, but for VOICE_ROOM of it. (Send and mix leave the strip at the
    /// same place, so they cancel. What the summing amp or the fuzz adds to a
    /// voice stays in the room.)
    pub(crate) fn set_aside(&mut self, strips: &[u16]) {
        let (now, sr) = (self.samples_rendered, self.sample_rate);
        for (channel, own) in std::mem::take(&mut self.aside) {
            self.plain_strip(channel).set_send(2, own, now, sr);
        }
        self.aside = strips.iter().map(|&channel| (channel, 0.0)).collect();
        self.keep_aside();
    }

    /// Their sends, after the room's share or a send of their own has moved.
    fn keep_aside(&mut self) {
        let (now, sr) = (self.samples_rendered, self.sample_rate);
        // (the reverb's own number: the panel's may not have reached it)
        let back = self.reverb.wet() * (1.0 - VOICE_ROOM);
        for i in 0..self.aside.len() {
            let (channel, own) = self.aside[i];
            self.plain_strip(channel).set_send(2, own - back, now, sr);
        }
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
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let sr = self.sample_rate;
        // one clamp, from the table row of whichever strip control this is
        let value = param.clamp(value);
        if let Some(knob) = crate::inserts::EqKnob::of_param(param) {
            // (the mix's own sits in the master chain, not on the desk)
            let eq: &mut crate::inserts::Eq3 = match channel {
                MIX_CHANNEL => &mut self.mix_eq,
                _ => {
                    let strip = self.strip_mut(channel);
                    strip.eq.get_or_insert_with(|| Box::new(crate::inserts::Eq3::new(sr)))
                }
            };
            eq.set(knob, value);
            return;
        }
        if param == P::ReverbSend {
            if let Some(voice) = self.aside.iter_mut().find(|a| a.0 == channel) {
                voice.1 = value;
                self.keep_aside();
                return;
            }
        }
        let now = self.samples_rendered;
        // (these build nothing; one missing here only has its strip asked)
        let plain = matches!(
            param,
            P::TrackGain
                | P::TrackPan
                | P::SpringSend
                | P::EchoSend
                | P::ReverbSend
                | P::ChorusSend
                | P::GranSend
                | P::DuckAmount
                | P::DuckRelease
                | P::DuckAttack
                | P::DuckHold
                | P::DuckLevel
                | P::ShapeDepth
                | P::ShapeSmooth
        );
        let m = match plain {
            true => self.plain_strip(channel),
            false => self.strip_mut(channel),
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
            P::StereoFrom => {
                let at_once = m.fresh;
                if m.image.is_some() || value != 0.0 {
                    m.image
                        .get_or_insert_with(|| Box::new(crate::inserts::Imager::new(sr)))
                        .set_from(value, at_once);
                }
            }
            P::MonoBelow => m.mono_below.set(value, m.fresh),
            P::SpringSend => m.set_send(0, value, now, sr),
            P::EchoSend => m.set_send(1, value, now, sr),
            P::ReverbSend => m.set_send(2, value, now, sr),
            P::ChorusSend => m.set_send(3, value, now, sr),
            P::GranSend => m.set_send(4, value, now, sr),
            P::DuckAmount => m.duck = value,
            P::DuckRelease => m.duck_times.decay = duck_decay_for(value, sr),
            P::DuckAttack => {
                m.duck_times.attack_step = if value > 0.0 {
                    1.0 / (value * sr)
                } else {
                    0.0
                }
            }
            P::DuckHold => m.duck_times.hold = (value * sr).round() as u32,
            P::DuckLevel => m.duck_level = value,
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
            P::Ott => m.ott.set_amount(value, m.fresh),
            P::DeEss => m.deess.set(value, m.fresh),
            P::FltMode => flt(m, sr).set_mode(value),
            P::FltCutoff => flt(m, sr).set_cutoff(value),
            P::FltQ => flt(m, sr).set_q(value),
            P::FltDrive => flt(m, sr).set_drive(value),
            P::FltMix => flt(m, sr).set_mix(value),
            P::TrackWow | P::TrackFlutter | P::TrackAge | P::TrackHiss => {
                // out (bit-identical) until a song turns one up; a song's
                // machines are there from its start (`arm_worn`)
                if m.worn.is_none() && value > 0.0 {
                    self.arm_worn(channel, crate::worn::steps(1.0, 1.0));
                }
                if let Some(w) = &mut self.strip_mut(channel).worn {
                    w.set(param, value);
                }
            }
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
        if route.dest == crate::xmod::Dest::Fm {
            self.voices.iter_mut().for_each(Voice::ready_for_fm);
        }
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

    /// A note begins on `channel`: after a panic, the feeds between tracks
    /// open again if it is one of theirs.
    #[inline]
    fn open_feeds(&mut self, channel: u16) {
        if self.feeds_shut && self.routes.as_ref().is_some_and(|t| t.chans.contains(&channel)) {
            self.feeds_shut = false;
            self.channel_mix.values_mut().filter_map(|m| m.xmod.as_mut()).for_each(|x| x.open());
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

    /// Put a track's (or a bus's) worn cassette on its strip, playing `steps`
    /// late (worn.rs). The song player does it before the first sample.
    pub fn arm_worn(&mut self, channel: u16, steps: u32) {
        let sr = self.sample_rate;
        let full = PROGRAM_V / 0.7;
        self.strip_mut(channel)
            .worn
            .get_or_insert_with(|| Box::new(crate::worn::Worn::new(sr, channel, steps, full)));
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
        let mut body = Box::new(crate::body::Body::new(self.sample_rate, a, b));
        body.sit(usize::from(channel));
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

    /// A channel's strip, to put an insert on it.
    fn strip_mut(&mut self, channel: u16) -> &mut ChannelMix {
        let m = self.plain_strip(channel);
        m.inserts = true;
        m
    }

    /// A channel's strip, set up at unity on first use, for what is not an
    /// insert: fader, pan, sends, duck and shaper.
    fn plain_strip(&mut self, channel: u16) -> &mut ChannelMix {
        let sr = self.sample_rate;
        let fresh = !self.sounded.contains_key(&channel);
        if let Some(slot) = slot_for_channel(channel) {
            self.sampler.use_slot(slot);
        }
        self.channel_mix.entry(channel).or_insert_with(|| {
            let mut m = ChannelMix::new(sr);
            m.fresh = fresh;
            m
        })
    }

    /// `SamplerBank::stop_hit` on the tape slot of this channel.
    pub(crate) fn stop_hit(&mut self, channel: u16, note: u8, ago: f64) {
        if let Some(slot) = slot_for_channel(channel) {
            self.sampler.stop_hit(slot, note, ago);
        }
    }

    /// Key a strip's duck off another channel's note-ons (`duck_from=`),
    /// next to the keys it has, instead of every kit's kick.
    pub fn add_duck_key(&mut self, channel: u16, key: DuckKey) {
        let ear = match key.filter {
            KeyFilter::Onset => Ear::Onset(Box::new(crate::inserts::OnsetDetector::new(self.sample_rate))),
            KeyFilter::Level => Ear::Level(crate::inserts::LevelKey::new(self.sample_rate)),
            _ => Ear::Notes,
        };
        if !matches!(ear, Ear::Notes) && !self.taps.iter().any(|t| t.channel == key.channel) {
            self.taps.push(Tap {
                channel: key.channel,
                cur: (0.0, 0.0),
                prev: (0.0, 0.0),
            });
        }
        let whole = key.depth == 1.0 && key.band.is_none() && key.filter != KeyFilter::Level;
        let env = (!whole).then(DuckEnv::new);
        let sr = self.sample_rate;
        let m = self.plain_strip(channel);
        if let Some(band) = key.band {
            m.inserts = true;
            m.duck_split
                .get_or_insert_with(|| Box::new(crate::inserts::SplitDuck::new(sr)))
                .split(band);
        }
        m.duck_keys.push(KeyedDuck { key, env, ear });
        m.ducks = true;
    }

    /// The track glides from the last note of any synth track, not from its
    /// own (`glide_from=any`).
    pub fn set_glide_from_any(&mut self, channel: u16) {
        self.glide_from_any.push(channel);
    }

    /// The strip's duck fires on the song's listed hits (`duck_at=`), not
    /// on every kick.
    pub fn set_duck_listed(&mut self, channel: u16) {
        self.plain_strip(channel).duck_listed = true;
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
        let m = self.plain_strip(channel);
        let start = 1.0 - m.shape_depth * (1.0 - shaper.level(beat));
        m.shaper = Some(Box::new((shaper, start)));
    }

    /// The song's beat clock: at this sample the song is at `beat`,
    /// moving at `bpm`. Strip shapers ride it between events.
    pub fn set_song_clock(&mut self, beat: f64, bpm: f64) {
        if beat.is_finite() && bpm.is_finite() && bpm > 0.0 {
            self.song_beat = beat;
            self.set_tempo(bpm);
        }
    }

    /// The beat this sample is at, and the tempo in beats per minute.
    pub fn song_clock(&self) -> (f64, f64) {
        (self.song_beat, self.beat_step * 60.0 * self.sample_rate as f64)
    }

    /// The tempo alone: the beat runs on from where it is.
    pub fn set_tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            let step = bpm / 60.0 / self.sample_rate as f64;
            // (a host names it in every block; a new glitch is built with it)
            if step == self.beat_step {
                return;
            }
            self.beat_step = step;
            self.time_echo();
            for inst in self.instruments.iter_mut().flatten() {
                inst.set_clock(self.song_beat, step);
            }
            self.stand.set_clock(self.song_beat, step);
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

    /// `limit_holds samples`: see MasterPeak::hold_samples.
    pub fn limit_holds_samples(&mut self) {
        self.master_peak.hold_samples();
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

    /// Make room for the voices played by id, so that playing them never
    /// allocates.
    pub fn open_osc_channels(&mut self) {
        let room = OSC_VOICES + 1;
        self.sounded.reserve(room);
        self.steals.reserve(room);
        self.pending_tune.reserve(room);
        self.held_tune.reserve(room);
        self.macros.reserve(room + 1);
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
        *self.plain_strip(channel) = strip;
    }

    /// Update one parameter on a channel and re-assert it on that
    /// channel's sounding voices — per-track automation. Master effects
    /// and noise fall through to the global path; LFO routing is local.
    pub fn set_channel_param(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if self.macros_take(channel, param, value) {
            return;
        }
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
            // A song's voice knob with no track name. The tracks that play
            // it have it on their own channels (song.rs), so here it turns
            // the panel's cards and no other track's sounding notes.
            let mut p = self.params;
            if !param.apply_to_params(&mut p, value) {
                param.apply(self, value);
                return;
            }
            self.params = p;
            self.lfo.set_rate(p.lfo_rate);
            self.lfo.set_shape(p.lfo_shape);
            for voice in self.voices.iter_mut().filter(|v| v.channel() == 0 && v.is_active()) {
                voice.apply_params(&p);
            }
            self.update_channel_pitch_shift(0, p.pitch_shift);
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

    /// A note starts on `channel`: from its first one on, the channel's fader
    /// moves glide, and the sends of its strip and of its bus's land.
    fn note_starts(&mut self, channel: u16) {
        self.sounded.insert(channel, ());
        let now = self.samples_rendered;
        if let Some(m) = self.channel_mix.get_mut(&channel) {
            m.fresh = false;
            m.land_sends(now);
        }
        let bus = bus_of(&self.buses, channel);
        if let Some(m) = bus.and_then(|bus| self.channel_mix.get_mut(&bus)) {
            m.land_sends(now);
        }
    }

    /// Has a note begun on this engine, on any channel?
    pub(crate) fn has_sounded(&self) -> bool {
        !self.sounded.is_empty() || self.stand.sounded
    }

    /// A guitar or a violin plays on `channel` (`ChannelMix::strokes`).
    fn plays_strokes(&mut self, channel: u16) {
        for ch in [Some(channel), bus_of(&self.buses, channel)].into_iter().flatten() {
            if let Some(m) = self.channel_mix.get_mut(&ch) {
                m.strokes = true;
            }
        }
    }

    /// One pick on a slice track (`slice=N`): a tape head on that slice,
    /// keying any strip ducked off this track as a note-on would.
    pub fn slice_on(&mut self, channel: u16, hit: &crate::sampler::SliceHit) {
        self.open_feeds(channel);
        self.note_starts(channel);
        for m in self.channel_mix.values_mut() {
            m.key_duck(|k| k.key.hears(channel, hit.note));
        }
        if let Some(slot) = slot_for_channel(channel) {
            if let Some((victim, held)) = self.sampler.slice_on(slot, hit) {
                let victim = crate::sampler::SAMPLER_CHANNEL_BASE + victim as u16;
                self.record_steal(victim, channel, held, true);
            }
        }
    }

    pub fn note_on_channel(&mut self, note: u8, velocity: f32, channel: u16) {
        if self.nobody_listens && channel == DRUM_CHANNEL {
            return;
        }
        // (a block has no strip, and no song feeds or ducks it)
        if let Some(place) = crate::stand::place(channel) {
            return self.stand.note_on(place, note, 0.0, velocity, self.song_beat, self.beat_step);
        }
        self.open_feeds(channel);
        // A tuned note's cents (0 in 12-TET)
        let cents = self.take_tune(channel, note);
        self.note_starts(channel);
        // `duck_from=` keys: any strip keyed off this channel's notes
        for m in self.channel_mix.values_mut() {
            m.key_duck(|k| k.key.hears(channel, note));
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
                    if m.duck > 0.0 && m.duck_keys.is_empty() && !m.duck_listed {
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
                inst.set_clock(self.song_beat, self.beat_step);
                inst.note_on(note, cents, velocity);
            }
            return;
        }
        // A vox note both speaks (the modulator articulates a syllable)
        // and plays: it falls through to ordinary voice allocation, and
        // those voices become the vocoder's carrier
        if channel == VOX_CHANNEL {
            self.wake_vox();
            self.vox.note_on(note, velocity);
        }
        self.note_counter += 1;
        let age = self.note_counter;
        // Onto the channel's key stack. Whether another key was already
        // down is what makes a mono note legato.
        let keys = self.held_keys.entry(channel).or_default();
        keys.retain(|&k| k != note);
        let key_held = !keys.is_empty();
        keys.push(note);
        if !key_held {
            self.restart_beat_lfo(channel);
        }

        // Glide starts from the track's most recently played note, mono-synth
        // style — EXCEPT within a chord: notes struck together (within
        // ~25 ms) must not swoop in formation from one pitch, which was
        // the old glissando-comedy bug. Chord members start in tune, and
        // the first one, which couldn't know, lands when the second comes.
        let chord_window = (self.sample_rate * 0.025) as u64;
        let struck = LastNote { cv: crate::voice::note_cv(note) + cents / 1200.0, at: self.samples_rendered, age };
        let own = self.last_notes.insert(glide_hand(channel), struck);
        let anyones = self.last_note.replace(struck);
        let from_any = self.glide_from_any.contains(&channel);
        let last = if from_any { anyones } else { own };
        let glide_from = match last {
            Some(last) if self.samples_rendered.wrapping_sub(last.at) < chord_window => {
                // (anyone's last note may be another track's: it slides on)
                for voice in self.voices.iter_mut().filter(|v| !from_any && v.age() == last.age) {
                    voice.end_glide();
                }
                None
            }
            last => last.map(|last| last.cv),
        };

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
                .map_or_else(|| self.with_macros(0, &self.params).pitch_shift, |p| p.pitch_shift);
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
                    let p = self.with_macros(0, &self.params);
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
            .map_or_else(|| self.with_macros(0, &self.params).pitch_shift, |p| p.pitch_shift);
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
            self.channel_params.get(&channel).map(|p| self.with_macros(channel, p))
        } else {
            None
        }
    }

    /// An LFO that counts beats begins again, at its low end, with a note
    /// struck while no other key is down (cards still fading jump with it):
    /// the wobble starts with the note, on keys as in a song. A slurred note or a chord's next one leaves it running,
    /// and so does everything when the rate is in Hz.
    fn restart_beat_lfo(&mut self, channel: u16) {
        match self.channel_lfos.get_mut(&channel) {
            Some(c) if c.per_beat > 0.0 => c.generator.restart(),
            None if self.params.lfo_per_beat > 0.0 => self.lfo.restart(),
            _ => {}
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
        if matches!(ev, crate::guitar::GtrEvent::Pluck { .. } | crate::guitar::GtrEvent::Strum { .. }) {
            self.open_feeds(channel);
        }
        self.plays_strokes(channel);
        if let Some(i) = crate::physical::instrument_for_channel(channel) {
            if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                inst.guitar_event(ev, ahead, at);
            }
        }
    }

    /// A plate track's modes as they ring now, `None` for any other channel.
    pub fn plate_amplitudes(&self, channel: u16) -> Option<Vec<f32>> {
        let i = crate::physical::instrument_for_channel(channel)?;
        Some(self.instruments.get(i)?.as_ref()?.plate()?.amplitudes())
    }

    /// A violin track's event (src/strings/violin.rs): bowing, fingers, pizz, vibrato.
    pub fn violin_event(&mut self, channel: u16, ev: &crate::strings::violin::VlnEvent, ahead: f64, at: f64) {
        use crate::strings::violin::VlnEvent;
        if matches!(ev, VlnEvent::Bow { .. } | VlnEvent::Pizz { .. } | VlnEvent::Desks { .. }) {
            self.open_feeds(channel);
        }
        self.plays_strokes(channel);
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
        if let Some(place) = crate::stand::place(channel) {
            return self.stand.note_off(place, note);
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

    /// The panel keyboard's key-up: it ends what `note_on` started, and no
    /// note of a song playing along.
    pub fn note_off(&mut self, note: u8) {
        let (down, instruments) = (self.pedal_down, &self.instruments);
        if let Some(channel) = self.hands.lift(note, down, |c| waits_for_pedal(instruments, c)) {
            self.note_off_channel(note, channel);
        }
    }

    /// Lift the player's pedal and every key of theirs: MIDI's all-notes-off.
    /// A playing song goes on, because some keyboards may send this whenever
    /// the last key goes up. (A voice played by id answers to its id alone.)
    pub fn all_notes_off(&mut self) {
        self.set_sustain_pedal(false);
        for note in 0..128 {
            self.note_off(note);
        }
        self.hands.let_go();
    }

    /// Silence: MIDI's all-sound-off, OSC's panic. Every key comes up, the
    /// player's and the song's, whatever pedal is down, and what would ring
    /// on is stopped by hand: long releases, one-shot samples, undamped
    /// strings, gongs. A song that plays goes on with its next notes.
    pub fn panic(&mut self) {
        self.all_notes_off();
        for voice in &mut self.voices {
            voice.stop();
        }
        for keys in self.held_keys.values_mut() {
            keys.clear();
        }
        self.held_tune.clear();
        self.vox.hush();
        self.sampler.stop();
        for instrument in self.instruments.iter_mut().flatten() {
            instrument.stop();
        }
        self.stand.stop();
        // (nothing of a loop that sings by itself may stay)
        self.feeds_shut = true;
        self.channel_mix.values_mut().filter_map(|m| m.xmod.as_mut()).for_each(|x| x.stop());
    }

    /// Let go of every gated card sounding `note` on the channels `on`
    /// selects. While their sustain pedal is down, released keys keep
    /// ringing: the release is deferred until the pedal lifts.
    fn release_note(&mut self, note: u8, on: impl Fn(u16) -> bool) {
        let cards = self
            .voices
            .iter_mut()
            .filter(|v| v.is_held() && v.note == Some(note) && on(v.channel()));
        for voice in cards {
            let pedal = if by_hand(&self.hands, voice.channel()) { self.pedal_down } else { self.song_pedal };
            if pedal {
                voice.leave_to_pedal();
            } else {
                voice.release();
            }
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
            let own = self.last_notes.get_mut(&glide_hand(channel));
            for last in own.into_iter().chain(&mut self.last_note) {
                last.cv = crate::voice::note_cv(back_to) + back_cents / 1200.0;
            }
        }
        moved
    }

    /// The player's pitch bend in semitones (a wheel typically spans +/-2).
    /// Slewed in render_next so stepped MIDI bend values never zipper.
    pub fn set_pitch_bend(&mut self, semitones: f32) {
        self.bend_target = bend_ratio(semitones);
    }

    /// The song's: it bends the song's notes, and none of the player's.
    pub fn set_song_bend(&mut self, semitones: f32) {
        self.song_bend_target = bend_ratio(semitones);
    }

    pub fn set_pitch_shift(&mut self, semitones: f32) {
        self.params.pitch_shift = Param::PitchShift.clamp(semitones);
        self.update_channel_pitch_shift(0, self.params.pitch_shift);
    }

    /// Where the pitch wheel has the sound now, in semitones.
    #[cfg(all(test, feature = "au", target_os = "macos"))]
    pub(crate) fn pitch_bend(&self) -> f32 {
        self.bend_ratio.log2() * 12.0
    }

    /// The player's mod wheel (CC1, 0..1): performance vibrato on top of the
    /// LFO>Pitch knob — full wheel adds 75 cents of swing — or the macros of
    /// a patch that wants them there.
    pub fn set_mod_wheel(&mut self, value: f32) {
        self.mod_wheel = Param::ModWheel.clamp(value);
        self.wheel_to_macros(true);
    }

    /// The song's (`automate mod_wheel`).
    pub fn set_song_mod_wheel(&mut self, value: f32) {
        self.song_mod_wheel = Param::ModWheel.clamp(value);
        self.wheel_to_macros(false);
    }

    /// The player's wheel, or the song's, turns the macros that are on it.
    fn wheel_to_macros(&mut self, by_player: bool) {
        let value = if by_player { self.mod_wheel } else { self.song_mod_wheel };
        for at in 0..self.macros.len() {
            let channel = self.macros[at].channel;
            let own = !by_player && self.channel_lfos.get(&channel).is_some_and(|lfo| lfo.own.is_some());
            if by_hand(&self.hands, channel) == by_player && !own {
                let silent = self.is_silent(channel);
                self.macros[at].turn_wheel(value, silent);
                self.turn_gang(at);
            }
        }
    }

    /// One channel's own pitch wheel. From its first turn on, or that of its
    /// mod wheel, the song's two leave the channel alone.
    pub fn set_channel_bend(&mut self, channel: u16, semitones: f32) {
        self.own_wheels(channel).bend_target = bend_ratio(semitones);
    }

    /// One channel's own mod wheel.
    pub fn set_channel_mod_wheel(&mut self, channel: u16, value: f32) {
        let value = Param::ModWheel.clamp(value);
        self.own_wheels(channel).vibrato = value;
        if let Some(at) = self.macros.iter().position(|g| g.channel == channel) {
            let silent = self.is_silent(channel);
            self.macros[at].turn_wheel(value, silent);
            self.turn_gang(at);
        }
    }

    fn own_wheels(&mut self, channel: u16) -> &mut OwnWheels {
        let p = self.channel_params.get(&channel).unwrap_or(&self.params);
        // (a song's channels all have their LFO before it plays)
        let lfo = self.channel_lfos.entry(channel).or_insert_with(|| ChannelLfo::new(self.sample_rate, p));
        lfo.own.get_or_insert(OwnWheels { bend: 1.0, bend_target: 1.0, vibrato: 0.0 })
    }

    /// Whether the song has words for the voice box, which is then the song's:
    /// it follows the song's wheels and pedal, and not the player's.
    pub(crate) fn set_song_sings(&mut self, sings: bool) {
        self.hands.song_sings = sings;
    }

    /// The player's sustain pedal (CC64). On lift, every note released under
    /// the pedal is let go at once. The song has a pedal of its own.
    pub fn set_sustain_pedal(&mut self, down: bool) {
        self.pedal_down = down;
        // (a piano on the keys has the pedal itself, and its dampers)
        for i in 0..self.hands.offers().len() {
            let channel = self.hands.offers()[i].channel;
            if is_piano(&self.instruments, channel) {
                self.set_channel_param(channel, Param::PnoPedal, down as u8 as f32);
            }
        }
        if !down {
            self.lift_cards(true);
            for note in 0..=u8::MAX {
                if let Some(channel) = self.hands.off_pedal(note) {
                    self.note_off_channel(note, channel);
                }
            }
        }
    }

    /// The song's sustain pedal (`automate pedal`): it holds the notes of the
    /// song's synth tracks, and none of the player's.
    pub fn set_song_pedal(&mut self, down: bool) {
        self.song_pedal = down;
        if !down {
            self.lift_cards(false);
        }
    }

    /// Where the player's wheels and pedal stand.
    pub fn wheels(&self) -> crate::keys::Wheels {
        crate::keys::Wheels { bend: self.bend_target, modulation: self.mod_wheel, pedal: self.pedal_down }
    }

    pub fn set_wheels(&mut self, to: crate::keys::Wheels) {
        self.bend_target = to.bend;
        self.set_mod_wheel(to.modulation);
        self.set_sustain_pedal(to.pedal);
    }

    /// Let go of the cards that only a pedal still holds: the player's, or
    /// the song's.
    fn lift_cards(&mut self, by_hands: bool) {
        let hands = &self.hands;
        for voice in self.voices.iter_mut().filter(|v| by_hand(hands, v.channel()) == by_hands) {
            voice.lift_pedal();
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

    pub fn set_vel_env(&mut self, octaves: f32) {
        self.params.vel_env = Param::VelEnv.clamp(octaves);
        for voice in self.voices.iter_mut().filter(|v| v.channel() == 0) {
            voice.set_vel_env(self.params.vel_env);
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

    // --- Macros (macros.rs) ---------------------------------------------

    /// Give `channel` these macros, each at its start. The knobs of the ones
    /// it had go back to where they stand, and on the panel to rest where the
    /// next patch doesn't say. (A track's come before the song plays: on a strip
    /// that has sounded, a compressor that is out at one end starts anew.)
    pub fn set_macros(&mut self, channel: u16, wiring: Wiring) {
        if let Some(at) = self.macros.iter().position(|g| g.channel == channel) {
            self.macros[at].rest();
            self.turn_gang(at);
            for i in 0..self.macros[at].knobs() {
                if let Some((param, rest)) = self.macros[at].left_behind(i).filter(|_| channel == 0) {
                    self.set_channel_param(0, param, rest);
                }
            }
        }
        let mut p = match self.channel_params.get(&channel) {
            Some(p) if channel != 0 => *p,
            _ => self.params,
        };
        p.wiring = wiring;
        p.macros = wiring.starts();
        // (a host has no knob that would say so)
        if let Some(begins) = wiring.begins(Param::PitchShift) {
            p.pitch_shift = begins;
        }
        if channel == 0 {
            self.params = p;
        } else if let Some(kept) = self.channel_params.get_mut(&channel) {
            *kept = p;
        }
        self.set_gang(channel, &p);
    }

    /// Where the panel's macros have `param` at this moment, if one moves it.
    pub(crate) fn macros_have(&self, param: Param) -> Option<f32> {
        self.macros.iter().find(|g| g.channel == 0)?.place_of(param, &self.params)
    }

    /// The panel has new macros, and each knob is where it was heard before.
    /// Under a note they go from their starts to where the wheel has them.
    pub(crate) fn macros_come_in(&mut self) {
        let sounds = self.voices.iter().any(|v| v.channel() == 0 && v.is_active());
        if let Some(gang) = self.macros.iter_mut().find(|g| sounds && g.channel == 0) {
            gang.come_in();
        }
    }

    fn set_gang(&mut self, channel: u16, p: &ParamValues) {
        self.macros.retain(|g| g.channel != channel);
        if !p.wiring.is_empty() {
            let wheel = if by_hand(&self.hands, channel) { self.mod_wheel } else { self.song_mod_wheel };
            // (a track's come before the song plays, the panel's at any time)
            self.macros.reserve(if channel == 0 { 1 } else { 2 });
            self.macros.push(Gang::new(channel, p, wheel, self.sample_rate));
            let at = self.macros.len() - 1;
            // What a strip builds at a knob's first move it builds now: the
            // macro may make that move while the song plays
            let outer = self.turning.replace(channel);
            for i in 0..self.macros[at].knobs() {
                let Some((param, ends)) = self.macros[at].ends(i) else { continue };
                ends.into_iter().for_each(|end| self.turn_on_desk(channel, param, end));
            }
            self.turning = outer;
            self.turn_gang(at);
            // (once more before the first sample: what it turns may be made
            // after this)
            self.macros[at].forget();
        }
        let cents = if p.wiring.takes_wheel() { 0.0 } else { WHEEL_CENTS };
        if channel == 0 {
            self.wheel_cents = cents;
        } else if let Some(lfo) = self.channel_lfos.get_mut(&channel) {
            lfo.wheel_cents = cents;
        }
    }

    /// `param` is about to be turned on `channel`. True if that is done with
    /// it: it was a macro, or a knob off the cards that a macro moves.
    pub(crate) fn macros_take(&mut self, channel: u16, param: Param, value: f32) -> bool {
        if value.is_nan() {
            return param.macro_slot().is_some();
        }
        if self.turning == Some(channel) {
            return false; // (that's the macro's own hand)
        }
        let value = param.clamp(value);
        let at = self.macros.iter().position(|g| g.channel == channel);
        let Some(slot) = param.macro_slot() else {
            let Some(moved) = at.and_then(|at| self.macros[at].notice(param, value)) else {
                return false;
            };
            // (now: a note may come with it)
            let outer = self.turning.replace(channel);
            if channel == 0 {
                self.set_channel_param(0, param, value);
            }
            self.turn_on_desk(channel, param, moved);
            self.turning = outer;
            return true;
        };
        if channel == 0 {
            self.params.macros[slot] = value;
        } else if let Some(p) = self.channel_params.get_mut(&channel) {
            p.macros[slot] = value;
        }
        if let Some(at) = at {
            let silent = self.is_silent(channel);
            self.macros[at].turn(slot, value, silent);
            self.turn_gang(at);
        }
        true
    }

    /// Nothing has sounded on this track yet, so its macros go to their places
    /// at once, as its fader does: the first note finds them there. The panel's
    /// move what all tracks share, and always glide.
    fn is_silent(&self, channel: u16) -> bool {
        let strip = self.channel_mix.get(&channel);
        channel != 0 && strip.map_or(!self.sounded.contains_key(&channel), |m| m.fresh)
    }

    /// `p`, the patch of `channel`, as its macros have it now.
    fn with_macros(&self, channel: u16, p: &ParamValues) -> ParamValues {
        self.macros.iter().find(|g| g.channel == channel).map_or(*p, |g| g.heard(p))
    }

    /// Before each sample: the macros on their way move on, and their knobs
    /// with them.
    pub(crate) fn turn_macros(&mut self) {
        for at in 0..self.macros.len() {
            if self.macros[at].is_moving() {
                self.macros[at].step();
                self.turn_gang(at);
            }
        }
    }

    fn turn_gang(&mut self, at: usize) {
        let channel = self.macros[at].channel;
        let outer = self.turning.replace(channel);
        for i in 0..self.macros[at].knobs() {
            let p = if channel == 0 { Some(&self.params) } else { self.channel_params.get(&channel) };
            let Some((param, value)) = self.macros[at].knob(i, p) else { continue };
            if crate::macros::on_card(param) {
                for voice in self.voices.iter_mut().filter(|v| v.channel() == channel) {
                    voice.turn(param, value);
                }
                // an instrument's gate follows its track's attack and release
                let inst = crate::physical::instrument_for_channel(channel)
                    .filter(|_| matches!(param, Param::Attack | Param::Release))
                    .and_then(|i| self.instruments.get_mut(i)?.as_mut());
                if let (Some(inst), Some(p)) = (inst, self.channel_params.get(&channel)) {
                    let ParamValues { attack, release, .. } = self.macros[at].heard(p);
                    inst.set_gate(crate::physical::Gate { attack, release });
                }
            } else {
                self.turn_on_desk(channel, param, value);
            }
        }
        self.turning = outer;
    }

    /// Turn a knob where a macro has it. The panel's values go on saying where
    /// it stands.
    fn turn_on_desk(&mut self, channel: u16, param: Param, value: f32) {
        let stand = self.params;
        self.set_channel_param(channel, param, value);
        self.params = stand;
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

    pub fn set_lfo_per_beat(&mut self, cycles: f32) {
        self.params.lfo_per_beat = Param::LfoPerBeat.clamp(cycles);
    }

    // --- The voice box --------------------------------------------------

    /// Speak a syllable ahead of its note (the vowel-on-the-beat lead):
    /// the onset consonants start now; the vox note-on that follows
    /// pitches and holds the nucleus.
    pub fn vox_speak(&mut self, phones: &[LyricPhone], boundary: Boundary, note: u8, velocity: f32) {
        self.wake_vox();
        self.vox.speak(phones, boundary, note, velocity);
    }

    /// `words=wait` on a vox track.
    pub fn set_words_wait(&mut self, wait: bool) {
        self.vox.set_words_wait(wait);
    }

    /// The syllable after it starts `seconds` from now.
    pub fn vox_next_in(&mut self, seconds: f32) {
        self.vox.next_syllable_in(seconds);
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

    /// How long the next note on an instrument's channel is written, s.
    pub fn set_note_length(&mut self, channel: u16, seconds: f64) {
        let i = crate::physical::instrument_for_channel(channel);
        if let Some(inst) = i.and_then(|i| self.instruments.get_mut(i)).and_then(|s| s.as_mut()) {
            inst.set_length(seconds);
        }
    }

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
        for i in 0..self.instruments.len() {
            // (a macro of the track's takes it on from there)
            if self.macros_take(crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16, param, value) {
                continue;
            }
            if let Some(inst) = &mut self.instruments[i] {
                inst.set_param(param, value);
            }
        }
    }

    /// Load a reel + transport into a sampler slot (song registration).
    pub fn set_sampler_slot(&mut self, index: usize, slot: SamplerSlot) {
        self.sampler.set_slot(index, slot);
    }

    /// Un-addressed (global / MIDI CC) sampler automation: every slot.
    pub fn set_sampler_all(&mut self, param: crate::song::Param, value: f32) {
        for i in 0..crate::sampler::MAX_SLOTS {
            if !self.macros_take(SAMPLER_CHANNEL_BASE + i as u16, param, value) {
                self.sampler.set_param(i, param, value);
            }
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
        let bend = self.song_bend_ratio;
        self.sampler.render_next_slots(|_| bend, &mut out);
        // (asleep, nobody will hear it: a song that speaks has woken it)
        if self.vox_awake {
            self.vox.process(0.0);
        }
    }

    /// Run the drum boards alone, unheard.
    pub(crate) fn run_boards(&mut self) {
        self.drums.render_next();
        for (_, board) in &mut self.kits {
            board.render_next();
        }
    }

    /// Run what wanders in the master chain, sound or no sound: of its effects
    /// the room's and the chorus's slow turns, on its way out the tape.
    pub(crate) fn run_master(&mut self, effects: bool, out: bool) {
        if effects {
            self.reverb.process(0.0, 0.0);
            self.chorus.process(0.0, 0.0);
        }
        if out {
            self.tape.run_on();
        }
    }

    /// Hit a kit's board and nothing else: no strip, key or duck hears of it.
    pub(crate) fn hit_board(&mut self, channel: u16, note: u8, velocity: f32) {
        if let Some(board) = self.kit_board(channel) {
            board.trigger_note(note, velocity);
        }
    }

    /// Run the voice box from now on. Until its first note or syllable it is
    /// left out: at rest it computes a silent throat through every band of
    /// the vocoder, twenty-odd filters a sample, to put out zero. (A song
    /// that will speak wakes it at the downbeat, so its breath and vibrato
    /// have run as long as they always had.)
    // (choosing a circuit does not: without a voice all four are silent)
    pub(crate) fn wake_vox(&mut self) {
        if !self.vox_awake {
            self.vox_awake = true;
            self.vox.settle();
        }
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
        // (the desk's own clock, for a synth block that reads the beat)
        self.song_beat += self.beat_step;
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

    /// The gain the master limiter held the last sample at (1: nothing).
    pub(crate) fn limiter_holds(&self) -> f32 {
        self.master_peak.holding()
    }

    pub fn render_next(&mut self) -> (f32, f32) {
        self.turn_macros();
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
        let lfo = if self.params.lfo_per_beat > 0.0 {
            self.lfo.step((self.params.lfo_per_beat as f64 * self.beat_step) as f32)
        } else {
            self.lfo.next()
        };
        // Pitch bend slews (~10 ms) toward its target; mod wheel adds
        // performance vibrato on top of the patch's own LFO>Pitch depth
        self.bend_ratio += (self.bend_target - self.bend_ratio) * self.bend_smooth_k;
        // (the slew alone stops a twentieth of a cent short: too small a step
        // to add. This is a sixth of one)
        if (self.bend_target - self.bend_ratio).abs() < 1e-4 {
            self.bend_ratio = self.bend_target;
        }
        self.song_bend_ratio += (self.song_bend_target - self.song_bend_ratio) * self.bend_smooth_k;
        // The song's, and the player's: `by_hand` says whose turn a channel
        let wheels = [(self.song_bend_ratio, self.song_mod_wheel), (self.bend_ratio, self.mod_wheel)];
        // (mostly both rest, and it doesn't matter whose turn it is)
        let alike = wheels[0] == wheels[1];
        // (an additive track and a growl follow the player's, on the keys. The
        // song's never reach them: where `automate bend` turns the synths, they
        // stay, and a growl has lanes of its own. An additive voice
        // reads the wheel once in 64 samples, each from its own start on, so it
        // is told once in 16: what a voice finds is a third of a millisecond old
        // at most)
        self.wheel_wait = (self.wheel_wait + 1) % 16;
        if self.wheel_wait == 0 {
            for offer in self.hands.offers() {
                if let Some(i) = crate::physical::instrument_for_channel(offer.channel) {
                    if let Some(inst) = self.instruments.get_mut(i).and_then(|s| s.as_mut()) {
                        let taken = wheel_is_taken(&self.macros, offer.channel);
                        let modulation = if taken { 0.0 } else { self.mod_wheel };
                        inst.set_wheels(self.bend_ratio as f64, modulation as f64);
                    }
                }
            }
        }
        if self.wheel_wait == 0 && !self.stand.is_empty() {
            let modulation = if wheel_is_taken(&self.macros, 0) { 0.0 } else { self.mod_wheel };
            self.stand.set_wheels(self.bend_ratio as f64, modulation);
        }
        // Each channel computes its modulation once, shared by all its
        // voices. Keep advancing generators even while their cards sleep.
        for (&id, channel) in self.channel_lfos.iter_mut() {
            let (bend, wheel) = match channel.own.as_mut() {
                None => wheels[(!alike && by_hand(&self.hands, id)) as usize],
                Some(own) => {
                    own.bend += (own.bend_target - own.bend) * self.bend_smooth_k;
                    (own.bend, own.vibrato)
                }
            };
            let sample = if channel.per_beat > 0.0 {
                channel.generator.step((channel.per_beat as f64 * self.beat_step) as f32)
            } else {
                channel.generator.next()
            };
            let cents = channel.depths.0 + wheel * channel.wheel_cents;
            // (few tracks have vibrato, and without it this is 2^0)
            let vibrato = if cents == 0.0 { 1.0 } else { (sample * cents / 1200.0).exp2() };
            channel.modulation = (
                vibrato * bend,
                sample * channel.depths.1,
                sample * channel.depths.2,
            );
        }
        // (samples, and what has no LFO of its own, swing with the panel's)
        let panel_lfo_pitch = self.params.lfo_pitch;
        let swing = move |(bend, wheel): (f32, f32), full: f32| {
            let vibrato_cents = panel_lfo_pitch + wheel * full;
            if vibrato_cents > 0.01 {
                (lfo * vibrato_cents / 1200.0).exp2() * bend
            } else {
                bend
            }
        };
        let pitch_mults = [swing(wheels[0], WHEEL_CENTS), swing(wheels[1], self.wheel_cents)];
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
        let mut all = 0.0f32;
        let n = self.voices.len().min(16);
        for (i, voice) in self.voices.iter().enumerate().take(16) {
            deltas[i] = voice.prefilter_delta();
            all += deltas[i];
        }
        // (one look at their sum: as a rule they are all numbers, and one that
        // isn't stays in it)
        let numbers = all.abs() < 1e6;
        if !numbers {
            deltas = deltas.map(|d| sound((d, 0.0)).0);
        }

        // Listening strips get their sources' sound from the last sample
        // (whatever order the channels render in)
        for &(dst, src) in &self.spec_links {
            let v = self.taps.iter().find(|t| t.channel == src).map_or((0.0, 0.0), |t| t.prev);
            if let Some(m) = self.channel_mix.get_mut(&dst) {
                m.side = v;
            }
        }

        // Advance every mixer strip once per sample: smoothed gain, pan and
        // sends (no zipper under automation), duck envelopes breathing back
        let knob_k = self.knob_smooth_k;
        let beat = self.song_beat;
        for m in self.channel_mix.values_mut() {
            m.cur_gain += (m.gain - m.cur_gain) * knob_k;
            m.cur_pan += (m.pan - m.cur_pan) * knob_k;
            if m.gliding > 0 {
                m.gliding -= 1;
                for (cur, to) in m.cur_sends.iter_mut().zip(m.sends) {
                    *cur = crate::smoothing::flush(*cur + (to - *cur) * knob_k);
                }
                if m.gliding == 0 {
                    m.cur_sends = m.sends;
                }
            }
            // an onset or a level key hears its source's last whole sample
            let taps = &self.taps;
            let full = m.duck_level;
            m.key_duck(|k| {
                if matches!(k.ear, Ear::Notes) {
                    return false;
                }
                let (l, r) = taps
                    .iter()
                    .find(|t| t.channel == k.key.channel)
                    .map_or((0.0, 0.0), |t| t.prev);
                match &mut k.ear {
                    Ear::Notes => false,
                    Ear::Onset(d) => d.step(0.5 * (l + r) * TO_BUS),
                    Ear::Level(d) => {
                        d.step(l * TO_BUS, r * TO_BUS, full);
                        false
                    }
                }
            });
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
                .map_or_else(
                    || {
                        let by_hand = by_hand(&self.hands, voice.channel());
                        (pitch_mults[by_hand as usize], lfo_cutoff_oct, pw_offset)
                    },
                    |channel| channel.modulation,
                );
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
            // (`sound` in one look: both sides are one signal, panned, and
            // can't cancel. A broken card is left out, as one that sleeps is:
            // writing silence in its place costs up to 0.9 % of a song)
            let (l, r) = match self.card_out[i] {
                Some((l, r)) if (l + r).abs() < 1e6 => (l, r),
                _ => continue,
            };
            let ch = self.voices[i].channel();
            // (the vox carrier is never heard: the vox channel taps its
            // vocoded output, below)
            if ch != VOX_CHANNEL && !self.taps.is_empty() {
                tap_add(&mut self.taps, ch, l, r);
            }
            if ch == VOX_CHANNEL {
                carrier += l + r;
            } else {
                let heard = self.solo.as_ref().map_or(true, |s| s.contains(&ch));
                match self.channel_mix.get_mut(&ch) {
                    // a strip with memory takes the channel's sum, below
                    Some(m) if m.stateful() => {
                        m.voice_sum.0 += l;
                        m.voice_sum.1 += r;
                        m.voice_fed = true;
                    }
                    mix if !heard => strip_unheard(mix, &self.buses, &mut self.taps, ch, (l, r)),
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
            if m.voice_fed && m.stateful() {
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
                    strip_unheard(Some(m), &self.buses, &mut self.taps, ch, (l, r));
                }
            }
        }

        // The voice box: speech (formant voice or recorded wav) vocoding
        // the carrier, plus however much raw voice vox_dry lets out. Mono,
        // center — one mouth (with its own strip on the desk).
        // (left out until something speaks: it would add zeros)
        if self.vox_awake {
            let (vox_out, _) = sound((self.vox.process(carrier), 0.0));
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
                let mix = self.channel_mix.get_mut(&VOX_CHANNEL);
                strip_unheard(mix, &self.buses, &mut self.taps, VOX_CHANNEL, (vox_out, vox_out));
            }
        }

        // The rhythm section renders on the same bus, in the same volts.
        // It shares everything downstream — summing amp slew, fuzz,
        // reverbs, chorus, tape — and its current draw loads the same
        // rail, so a hard kick microscopically sags every oscillator:
        // the drum machine is IN the instrument, not beside it.
        let (dl, dr) = sound(self.drums.render_next());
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
            let mix = self.channel_mix.get_mut(&DRUM_CHANNEL);
            strip_unheard(mix, &self.buses, &mut self.taps, DRUM_CHANNEL, (dl, dr));
        }
        // Every further kit track's board, each through its own strip
        for (ch, board) in self.kits.iter_mut() {
            let (dl, dr) = sound(board.render_next());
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
                let mix = self.channel_mix.get_mut(ch);
                strip_unheard(mix, &self.buses, &mut self.taps, *ch, (dl, dr));
            }
        }

        // The tape deck too: same bus, same volts, same rail load — and
        // its varispeed follows the bend/vibrato bus of whoever plays it, so
        // the pitch wheel bends tape and oscillators together. One strip for the
        // whole deck (its slots keep their own smp_gain/smp_pan).
        // Every sample track gets a REAL strip: per-slot buckets, each
        // through its own channel's gain/pan/sends/duck.
        let mut slot_out = [(0.0f32, 0.0f32); crate::sampler::MAX_SLOTS];
        let (hands, macros) = (&self.hands, &self.macros);
        self.sampler.render_next_slots(
            |slot| {
                let channel = SAMPLER_CHANNEL_BASE + slot as u16;
                let whose = by_hand(hands, channel) as usize;
                if macros.is_empty() {
                    return pitch_mults[whose];
                }
                // (a tape's wheel is given away by its own macros, not the panel's)
                swing(wheels[whose], if wheel_is_taken(macros, channel) { 0.0 } else { WHEEL_CENTS })
            },
            &mut slot_out,
        );
        for (i, &out) in slot_out.iter().enumerate().take(self.sampler.in_use()) {
            // (most slots are silent, and that is a number)
            let (sl, sr) = if out == (0.0, 0.0) { out } else { sound(out) };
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
                let mix = self.channel_mix.get_mut(&ch);
                strip_unheard(mix, &self.buses, &mut self.taps, ch, (sl, sr));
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
                // (a bus this body is on would ring it with its own sound)
                Some(src) if bus_of(&self.buses, ch) != Some(src) => {
                    self.taps.iter().find(|t| t.channel == src).map_or(0.0, |t| {
                        // (the buses are summed after the instruments)
                        let later = bus_for_channel(src).is_some()
                            || crate::physical::instrument_for_channel(src).map_or(false, |j| j >= i);
                        let (l, r) = if later { t.prev } else { t.cur };
                        0.5 * (l + r)
                    })
                }
                _ => 0.0,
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

        // A block under the keyboard has the panel's place: no strip, and the
        // same effects behind it
        if self.stand.sounds() {
            let (l, r) = sound(self.stand.render());
            if self.solo.as_ref().map_or(true, |s| s.contains(&0)) {
                left += l;
                right += r;
            }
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
                    // (a bus is on no bus)
                    strip_unheard(self.channel_mix.get_mut(&ch), &None, &mut self.taps, ch, (l, r));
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
                let mut g = m.cur_gain * (1.0 - m.dip);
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
            let mix = self.channel_mix.get_mut(&ch);
            strip_unheard(mix, &self.buses, &mut self.taps, ch, (il, ir));
        }
    }

    /// What the summing amp's volts are worth on the bus, at the gliding
    /// volume of this sample.
    #[inline]
    pub(crate) fn bus_gain(&self) -> f32 {
        self.gain * 0.7 / PROGRAM_V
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
        let g = self.bus_gain();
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

        // `bus mix`'s EQ, ahead of its gate, so that a shut gate is silent
        // and no filter rings on behind it
        let (left, right) = match self.mix_eq.is_active() {
            true => self.mix_eq.process(left, right),
            false => (left, right),
        };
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
            // 1, so the limiter's ceiling is the output's true peak.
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
        self.keep_aside();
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
        self.echo_time = Param::EchoTime.clamp(seconds);
        self.params.echo_time = self.echo_time;
        self.time_echo();
    }

    /// The echo's time in beats of the song's or the host's tempo (0: the
    /// time in seconds counts).
    pub fn set_echo_beats(&mut self, beats: f32) {
        self.params.echo_beats = Param::EchoBeats.clamp(beats);
        self.time_echo();
    }

    fn time_echo(&mut self) {
        let (_, bpm) = self.song_clock();
        self.echo.set_time(crate::echo::delay_s(self.echo_time, self.params.echo_beats, bpm));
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

    pub fn set_tape_azimuth(&mut self, us: f32) {
        self.params.tape_azimuth = Param::TapeAzimuth.clamp(us);
        self.tape.set_azimuth(self.params.tape_azimuth);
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

    /// What the player's next keys play: the panel's sound, or from 0.5 up
    /// the drums.
    pub fn set_drum_keys(&mut self, v: f32) {
        self.params.dr_keys = Param::DrumKeys.clamp(v).round();
    }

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
        if !self.macros_take(DRUM_CHANNEL, param, v) {
            turn_knob(&mut self.drums, param, v);
        }
        for i in 0..self.kits.len() {
            let channel = self.kits[i].0;
            if !self.macros_take(channel, param, v) {
                turn_knob(&mut self.kits[i].1, param, v);
            }
        }
    }

    /// Turn these 909 knobs on these kits to where they stand on the panel.
    pub(crate) fn follow_panel(&mut self, kits: &[u16], knobs: &[Param]) {
        for &param in knobs {
            let Some(v) = param.read(&self.params) else { continue };
            for &channel in kits {
                if !self.macros_take(channel, param, v) {
                    self.set_kit_knob(channel, param, v);
                }
            }
        }
    }

    /// The panel's values for somebody to look at: `params`, but a chorus whose
    /// rate or depth nobody has turned shows its mode's own. They don't go back
    /// into the engine: a rate that is set draws the lines' speeds anew.
    pub fn as_played(&self) -> ParamValues {
        let mut p = self.params;
        if let Some((rate, depth)) = p.chorus_mode.own() {
            let untouched = self.chorus.untouched();
            p.chorus_rate = if untouched.0 { rate } else { p.chorus_rate };
            p.chorus_depth = if untouched.1 { depth } else { p.chorus_depth };
        }
        p
    }

    /// Where the song on this engine has `param` as it begins, if there is one.
    pub fn song_start(&self, param: Param) -> Option<f32> {
        // (`waveform` turns the other two oscillators as well)
        let all = matches!(param, Param::Osc2Wave | Param::Osc3Wave).then_some(Param::WaveformSel);
        let set = self.song_sets.as_ref()?.iter().rev().find(|s| s.0 == param || Some(s.0) == all);
        let own = || {
            let is_rate = match param {
                Param::ChorusRate => true,
                Param::ChorusDepth => false,
                _ => return None,
            };
            let (rate, depth) = ChorusMode::of(self.song_start(Param::ChorusModeSel)?).own()?;
            Some(if is_rate { rate } else { depth })
        };
        set.map(|s| s.1).or_else(own).or_else(|| param.read(&ParamValues::default()))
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

    /// The kit channels whose 909 is Patina's first one, and those with only
    /// its kick; every other board's is today's.
    pub fn set_first_kits(&mut self, whole: &[u16], kicks: &[u16]) {
        let kit = |channel: u16| match channel {
            c if whole.contains(&c) => Kit::First,
            c if kicks.contains(&c) => Kit::FirstKick,
            _ => Kit::Tr909,
        };
        self.drums.set_first(kit(DRUM_CHANNEL));
        for (channel, board) in &mut self.kits {
            board.set_first(kit(*channel));
        }
    }

    /// How many 909 boards the engine runs (board 0 always).
    pub fn kit_boards(&self) -> usize {
        1 + self.kits.len()
    }

    /// The panel pads' LEDs: each voice's VCA on whichever board rings
    /// loudest, so a song's second and third kits light the pads too.
    pub fn drum_activity(&self) -> [f32; DrumVoice::COUNT] {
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
pub(crate) fn turn_knob(board: &mut DrumMachine, param: Param, v: f32) {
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
        Param::TomLevel => board.set_tom_level(v),
        Param::TomDecay => board.set_tom_decay(v),
        Param::LowTomTune => board.set_tom_tune(0, v),
        Param::MidTomTune => board.set_tom_tune(1, v),
        Param::HighTomTune => board.set_tom_tune(2, v),
        Param::CrashLevel => board.set_crash_level(v),
        Param::CrashTune => board.set_crash_tune(v),
        Param::CrashDecay => board.set_crash_decay(v),
        Param::RideLevel => board.set_ride_level(v),
        Param::RideTune => board.set_ride_tune(v),
        Param::RideDecay => board.set_ride_decay(v),
        Param::DrumDrive => board.set_drive(v),
        Param::DrumTone => board.set_tone(v),
        Param::DrumKit => board.set_kit(v),
        Param::BreakRoom => board.set_br_room(v),
        Param::BreakDust => board.set_br_dust(v),
        _ => {}
    }
}

fn soft_limit(x: f32) -> f32 {
    x.tanh()
}

#[cfg(test)]
mod tests;
