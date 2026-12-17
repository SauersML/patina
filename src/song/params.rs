// THE parameter table and what a parameter can do: its name, range and
// controller, its setter, and its line in a patch file.

use super::strip_comment;
use crate::chorus::ChorusMode;
use crate::oscillator::Waveform;
use crate::voice_manager::{ParamValues, VoiceManager};

/// How a parameter's range is traversed by a fader or knob.
#[derive(Clone, Copy, PartialEq)]
pub enum Curve {
    Lin,
    Log,
    Step,
}

/// One row of THE parameter table (see `param_table!` below).
pub struct ParamDef {
    pub name: &'static str,
    pub param: Param,
    pub cc: Option<u8>,
}

/// The structural unification: a single macro invocation declares every
/// parameter's variant, song-file name, MIDI CC, range, and taper in ONE
/// row, and generates the `Param` enum, `PARAM_DEFS`, and `range()` from
/// it. A variant cannot exist without its name/cc/range, and they cannot
/// disagree — the mismatch is unrepresentable, not merely tested-for.
macro_rules! param_table {
    ($( $(#[$meta:meta])* $variant:ident : $name:literal, $cc:expr, ($lo:expr, $hi:expr, $curve:ident); )+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Param {
            $( $(#[$meta])* $variant, )+
            /// Knob n of the `synth` block a track plays (synth/). The block
            /// names it, so it has no row below.
            Knob(u8),
        }

        /// Every parameter's name/cc row, in table order (`--params`,
        /// the parser, the CC chart, and the sweep test all walk this).
        pub const PARAM_DEFS: &[ParamDef] = &[
            $( ParamDef { name: $name, param: Param::$variant, cc: $cc }, )+
        ];

        impl Param {
            /// Bounds and taper, straight from the table row. Knobs,
            /// MIDI CCs, and setter clamps (via `Param::clamp`) all read
            /// this, so a range change lands everywhere at once.
            pub fn range(self) -> (f32, f32, Curve) {
                match self {
                    $( Param::$variant => ($lo, $hi, Curve::$curve), )+
                    // (the synth holds it in the range its block gives)
                    Param::Knob(_) => (-1e6, 1e6, Curve::Lin),
                }
            }
        }
    };
}

#[rustfmt::skip]
param_table! {
    // ------------------------------------------------------------------
    // THE parameter table. One row = one parameter: enum variant, song-
    // file name, MIDI CC, range and taper. The macro generates the Param
    // enum, PARAM_DEFS, and Param::range() from these SAME rows, so a
    // parameter cannot exist with a missing or contradictory name/cc/
    // range — the old three-place-edit class of bug is unrepresentable.
    // Setter clamps derive their bounds via Param::clamp (backstopped by
    // the no_silently_clamped_params sweep test).
    //
    // The CC chart keeps its standard assignments where they exist
    // (1 mod wheel, 5 portamento, 7 volume, 64 sustain, 71/74
    // resonance/cutoff, 72/73/75/79 envelope, 91/93 sends); the 102-119
    // block carries the engine-specific rest, the drums claim 20-31 and
    // 52-60, the tape deck the leftover low block.
    //
    // Envelope times run to 10 s, the Moog 911's own range (2 ms-10 s per
    // segment); a 2 s ceiling cut every slow swell and long bloom short.
    // ------------------------------------------------------------------
    Volume:          "volume",         Some(7),   (0.0, 1.0, Lin);
    Output:          "output",         None,      (0.0, 1.0, Lin);
    // Master mid/side after the tape: 0 folds the finished mix to mono,
    // 1 leaves it untouched, above 1 widens. The effects each add their
    // own decorrelation; this is the one knob that sets the image.
    Width:           "width",          None,      (0.0, 2.0, Lin);
    WaveformSel:     "waveform",       Some(113), (0.0, 3.0, Step);
    Detune:          "detune",         Some(83),  (0.0, 30.0, Lin);
    Cutoff:          "cutoff",         Some(74),  (20.0, 20000.0, Log);
    Resonance:       "resonance",      Some(71),  (0.0, 4.0, Lin);
    Drive:           "drive",          Some(103), (0.1, 5.0, Lin);
    Saturation:      "saturation",     Some(104), (0.0, 2.0, Lin);
    Attack:          "attack",         Some(73),  (0.0001, 10.0, Log);
    Decay:           "decay",          Some(75),  (0.001, 10.0, Log);
    Sustain:         "sustain",        Some(79),  (0.0, 1.0, Lin);
    Release:         "release",        Some(72),  (0.001, 10.0, Log);
    HpfCutoff:       "hpf",            Some(102), (16.0, 8000.0, Log);
    FuzzAmount:      "fuzz",           None,      (0.0, 1.0, Lin);
    NoiseLevel:      "noise",          Some(81),  (0.0, 1.0, Lin);
    SpringWet:       "spring",         Some(95),  (0.0, 1.0, Lin);
    Glide:           "glide",          Some(5),   (0.0, 2.0, Lin);
    // Mono voice mode, the SH-101's assigner: 1 = the track owns one
    // voice (or one unison stack), last-note priority, overlapped notes
    // slur without re-striking the envelopes
    MonoSel:         "mono",           None,      (0.0, 1.0, Step);
    // Channel-local pitch CV. Put chord voices on separate tracks to glide
    // each one independently to an exact destination note.
    PitchShift:      "pitch_shift",    None,      (-24.0, 24.0, Lin);
    SubLevel:        "sub",            Some(80),  (0.0, 1.0, Lin);
    Osc2Wave:        "osc2_wave",      Some(114), (0.0, 3.0, Step);
    Osc2Pitch:       "osc2_pitch",     Some(86),  (-24.0, 24.0, Step);
    Osc2Level:       "osc2_level",     Some(85),  (0.0, 1.0, Lin);
    Osc3Wave:        "osc3_wave",      Some(115), (0.0, 3.0, Step);
    Osc3Pitch:       "osc3_pitch",     Some(88),  (-24.0, 24.0, Step);
    Osc3Level:       "osc3_level",     Some(87),  (0.0, 1.0, Lin);
    CircuitSel:      "circuit",        Some(116), (0.0, 2.0, Step);
    KeyTrack:        "key_track",      Some(105), (0.0, 1.0, Lin);
    OscFm:           "osc_fm",         Some(89),  (0.0, 1.0, Lin);
    SyncSel:         "sync",           Some(117), (0.0, 1.0, Step);
    RingAmount:      "ring",           Some(90),  (0.0, 1.0, Lin);
    // Keyboard register the UI should sit at; patches set it so a bass
    // preset arrives with the keys already down where it lives
    UiOctave:        "octave",         None,      (0.0, 8.0, Step);
    PitchBendSemis:  "bend",           None,      (-2.0, 2.0, Lin);
    ModWheel:        "mod_wheel",      Some(1),   (0.0, 1.0, Lin);
    SustainPedal:    "pedal",          Some(64),  (0.0, 1.0, Lin);
    PulseWidth:      "pulse_width",    Some(82),  (0.05, 0.95, Lin);
    // Oscillator 1's source mixer: four 0..1 converter levels
    MixSaw:          "mix_saw",        None,      (0.0, 1.0, Lin);
    MixPulse:        "mix_pulse",      None,      (0.0, 1.0, Lin);
    MixTri:          "mix_tri",        None,      (0.0, 1.0, Lin);
    MixSine:         "mix_sine",       None,      (0.0, 1.0, Lin);
    LfoRate:         "lfo_rate",       Some(76),  (0.1, 30.0, Log);
    LfoShape:        "lfo_shape",      None,      (0.0, 1.0, Lin);
    LfoPitch:        "lfo_pitch",      Some(77),  (0.0, 200.0, Lin);
    LfoFilter:       "lfo_filter",     Some(78),  (0.0, 4.0, Lin);
    LfoPwm:          "lfo_pwm",        None,      (0.0, 0.45, Lin);
    // The LFO by the song's clock: cycles a beat, begun anew by each note
    // struck while no other is held (0 = lfo_rate)
    LfoPerBeat:      "lfo_per_beat",   None,      (0.0, 16.0, Lin);
    FilterEnvAmount: "filter_env",     Some(106), (-5.0, 5.0, Lin);
    FilterAttack:    "filter_attack",  Some(107), (0.001, 10.0, Log);
    FilterDecay:     "filter_decay",   Some(108), (0.01, 10.0, Log);
    FilterSustain:   "filter_sustain", Some(109), (0.0, 1.0, Lin);
    FilterRelease:   "filter_release", Some(110), (0.01, 10.0, Log);
    // Velocity sensitivity: how far a soft strike drops the VCA (0 =
    // velocity ignored), and how many octaves the full velocity swing
    // moves the cutoff
    VelAmp:          "vel_amp",        None,      (0.0, 1.0, Lin);
    VelFilter:       "vel_filter",     None,      (0.0, 4.0, Lin);
    // Accent: octaves the full velocity swing stretches the filter
    // envelope's decay, with a third as much in height
    VelEnv:          "vel_env",        None,      (0.0, 4.0, Lin);
    ReverbDecay:     "reverb_decay",   None,      (0.0, 0.99, Lin);
    ReverbWet:       "reverb_wet",     Some(91),  (0.0, 1.0, Lin);
    ReverbTone:      "reverb_tone",    None,      (800.0, 20000.0, Log);
    ReverbPre:       "reverb_pre",     None,      (0.0, 0.08, Lin);
    // the tank's input low cut, Hz; 20 (its floor) = out of the path
    ReverbLowcut:    "reverb_lowcut",  None,      (20.0, 2000.0, Log);
    // The echo (echo.rs): insert level, time in seconds or, above 0, in
    // beats, feedback, the loop lowpass, and how far repeats cross sides
    EchoWet:         "echo",           None,      (0.0, 1.0, Lin);
    EchoTime:        "echo_time",      None,      (0.02, 2.5, Log);
    EchoBeats:       "echo_beats",     None,      (0.0, 4.0, Lin);
    EchoFeedback:    "echo_feedback",  None,      (0.0, 0.95, Lin);
    EchoTone:        "echo_tone",      None,      (500.0, 12000.0, Log);
    EchoPingPong:    "echo_pingpong",  None,      (0.0, 1.0, Lin);
    Unison:          "unison",         None,      (1.0, 4.0, Step);
    UnisonDetune:    "unison_detune",  None,      (0.0, 40.0, Lin);
    // Stereo spread of the voice cards (0 = every note centered); how
    // notes are placed (0 = the rotating assigner: successive notes fan
    // out by the golden ratio; 1 = the fan: each held note takes the
    // lowest free slot of a center-out fan, so a chord struck low to high
    // spreads from its bass, right then left, its upper voices widest);
    // and the fan slot a track's first note takes (a part on a higher
    // group of cards)
    Spread:          "spread",         None,      (0.0, 1.0, Lin);
    SpreadMode:      "spread_mode",    None,      (0.0, 1.0, Step);
    SpreadCard:      "spread_card",    None,      (0.0, 15.0, Step);
    ChorusModeSel:   "chorus_mode",    Some(112), (0.0, 4.0, Step);
    ChorusRate:      "chorus_rate",    Some(111), (0.1, 10.0, Log);
    ChorusDepth:     "chorus_depth",   Some(93),  (0.0, 1.0, Lin);
    ChorusHiss:      "chorus_hiss",    None,      (0.0, 2.0, Lin);
    TapeWow:         "tape_wow",       Some(92),  (0.0, 1.0, Lin);
    TapeFlutter:     "tape_flutter",   Some(94),  (0.0, 1.0, Lin);
    TapeDrive:       "tape_drive",     Some(118), (0.0, 1.0, Lin);
    TapeAge:         "tape_age",       Some(119), (0.0, 1.0, Lin);
    // (microseconds the right channel is late: the head askew)
    TapeAzimuth:     "tape_azimuth",   None,      (-100.0, 100.0, Lin);
    // The mix-bus compressor (buscomp.rs): the console's centre section,
    // printing to the tape. Attack and release are stepped like the card's
    // switches (0.1..30 ms, 0.1..1.2 s + AUTO); the ratio is N:1 itself,
    // 1..20, of which the card's switch has 2, 4 and 10 (a panel or
    // plugin turns that switch: see `knob_range`).
    CompIn:          "comp_in",        None,      (0.0, 1.0, Step);
    CompThreshold:   "comp_threshold", None,      (-48.0, 0.0, Lin);
    CompRatio:       "comp_ratio",     None,      (1.0, 20.0, Log);
    CompAttack:      "comp_attack",    None,      (0.0, 5.0, Step);
    CompRelease:     "comp_release",   None,      (0.0, 4.0, Step);
    CompMakeup:      "comp_makeup",    None,      (0.0, 15.0, Lin);
    CompMix:         "comp_mix",       None,      (0.0, 1.0, Lin);
    CompScHpf:       "comp_sc_hpf",    None,      (20.0, 400.0, Log);
    // The rhythm section: the 909 panel. Unscoped (the panel, MIDI CCs,
    // patches, `automate bd_tune`) a knob turns every kit's board; scoped
    // (`automate beat.bd_tune`) it turns that kit track's board alone.
    // Unitless 0..1 panel knob rotations; the circuits map them onto
    // their electrical ranges. The six voice levels are linear gains
    // reaching 4 (+12 dB over a full panel level of 1), the hats' 16
    // (+24 dB, drums::HH_LEVEL_MAX): the stock knob positions (0..1)
    // sound exactly as they did, and a hat or rim can be brought up to
    // sit against the kick
    BdLevel:         "bd_level",       Some(20),  (0.0, 4.0, Lin);
    BdTune:          "bd_tune",        Some(21),  (0.0, 1.0, Lin);
    BdAttack:        "bd_attack",      Some(22),  (0.0, 1.0, Lin);
    BdDecay:         "bd_decay",       Some(23),  (0.0, 1.0, Lin);
    BdSweep:         "bd_sweep",       Some(24),  (0.0, 1.0, Lin);
    BdSweepTime:     "bd_sweep_time",  None,      (0.0, 2.0, Lin);
    BdSweepCurve:    "bd_sweep_curve", None,      (-1.0, 1.0, Lin);
    BdDrive:         "bd_drive",       Some(25),  (0.0, 1.0, Lin);
    SdLevel:         "sd_level",       Some(26),  (0.0, 4.0, Lin);
    SdTune:          "sd_tune",        Some(27),  (0.0, 1.0, Lin);
    SdTone:          "sd_tone",        Some(28),  (0.0, 1.0, Lin);
    SdSnappy:        "sd_snappy",      Some(29),  (0.0, 1.0, Lin);
    SdDecay:         "sd_decay",       Some(30),  (0.0, 1.0, Lin);
    RsLevel:         "rs_level",       Some(31),  (0.0, 4.0, Lin);
    RsTune:          "rs_tune",        Some(52),  (0.0, 1.0, Lin);
    CpLevel:         "cp_level",       Some(53),  (0.0, 4.0, Lin);
    CpDecay:         "cp_decay",       Some(54),  (0.0, 1.0, Lin);
    HhLevel:         "hh_level",       Some(55),  (0.0, 16.0, Lin);
    HhTune:          "hh_tune",        Some(56),  (0.0, 1.0, Lin);
    HhMetal:         "hh_metal",       Some(57),  (0.0, 1.0, Lin);
    ChDecay:         "ch_decay",       Some(58),  (0.0, 1.0, Lin);
    OhDecay:         "oh_decay",       Some(59),  (0.0, 1.0, Lin);
    // The toms' tuning is in semitones from their own notes: E2, A2, D3
    TomLevel:        "tm_level",       None,      (0.0, 4.0, Lin);
    TomDecay:        "tm_decay",       None,      (0.0, 1.0, Lin);
    LowTomTune:      "lt_tune",        None,      (-12.0, 12.0, Lin);
    MidTomTune:      "mt_tune",        None,      (-12.0, 12.0, Lin);
    HighTomTune:     "ht_tune",        None,      (-12.0, 12.0, Lin);
    // The cymbals of either kit; the tuning in semitones from their own
    CrashLevel:      "cr_level",       None,      (0.0, 4.0, Lin);
    CrashTune:       "cr_tune",        None,      (-12.0, 12.0, Lin);
    CrashDecay:      "cr_decay",       None,      (0.0, 1.0, Lin);
    RideLevel:       "rd_level",       None,      (0.0, 4.0, Lin);
    RideTune:        "rd_tune",        None,      (-12.0, 12.0, Lin);
    RideDecay:       "rd_decay",       None,      (0.0, 1.0, Lin);
    DrumDrive:       "dr_drive",       Some(60),  (0.0, 1.0, Lin);
    DrumTone:        "dr_tone",        Some(61),  (0.0, 1.0, Lin);
    // The kit on the board: 0 the 909, 1 break (drums/breaks.rs), and the
    // break kit's air and dirt
    DrumKit:         "dr_kit",         None,      (0.0, 1.0, Step);
    BreakRoom:       "br_room",        None,      (0.0, 1.0, Lin);
    BreakDust:       "br_dust",        None,      (0.0, 1.0, Lin);
    // Which 909: 0 today's, 1 today's with the first one's kick, 2 the first
    // one (drums/first.rs)
    Drum909:         "dr_909",         None,      (0.0, 2.0, Step);
    // What the player's keys play: 0 the panel's sound, 1 the drums, each
    // on its General MIDI note (the kit patches)
    DrumKeys:        "dr_keys",        None,      (0.0, 1.0, Step);
    // The voice box (vox.rs). vox_level reaches 2: the band vocoder's
    // per-band tanh caps its own output (see vocoder.rs's gain-staging
    // contract), so headroom above unity is the only push a song can
    // give a vocoder chorus.
    VoxLevel:        "vox_level",      Some(12),  (0.0, 2.0, Lin);
    VoxDry:          "vox_dry",        Some(13),  (0.0, 1.0, Lin);
    // CC2 is the MIDI breath controller -- it belongs to the voice
    VoxBreath:       "vox_breath",     Some(2),   (0.0, 1.0, Lin);
    // Talker circuit only: 0 = reference-matched caricature, 1 = legible
    VoxClarity:      "vox_clarity",    None,      (0.0, 1.0, Lin);
    VoxVibrato:      "vox_vibrato",    Some(14),  (0.0, 1.0, Lin);
    // 0 TalkBox / 1 studio vocoder / 2 Talker (LPC) / 3 spectral
    VoxModeSel:      "vox_mode",       Some(15),  (0.0, 3.0, Step);
    VoxIntonation:   "vox_intonation", Some(16),  (0.0, 1.0, Lin);
    // The tape deck (sampler.rs): per-slot transport controls, routed to
    // a slot by the track's channel (global automation reaches all slots)
    SmpPitch:        "smp_pitch",      Some(9),   (-48.0, 48.0, Lin);
    SmpStart:        "smp_start",      Some(17),  (0.0, 1.0, Lin);
    SmpGain:         "smp_gain",       Some(8),   (0.0, 2.0, Lin);
    // CC10 is the standard pan, which here pans the sampler
    SmpPan:          "smp_pan",        Some(10),  (-1.0, 1.0, Lin);
    SmpAttack:       "smp_attack",     Some(18),  (0.001, 4.0, Log);
    SmpRelease:      "smp_release",    Some(19),  (0.003, 8.0, Log);
    SmpCutoff:       "smp_cutoff",     Some(3),   (60.0, 20000.0, Log);
    SmpRes:          "smp_res",        Some(4),   (0.0, 1.0, Lin);
    // The mixer desk (voice_manager::ChannelMix): every track owns a
    // strip. Channel-scoped: address them as `automate <track>.<param>`.
    // Linear: 0 mutes, 4 is +12 dB
    TrackGain:       "gain",           None,      (0.0, 4.0, Lin);
    TrackPan:        "pan",            None,      (-1.0, 1.0, Lin);
    // The strip's stereo image (inserts::Imager): 1 as it is, 0 mono,
    // 2 widest (a mono source too; the mono sum never changes)
    TrackStereo:     "stereo",         None,      (0.0, 2.0, Lin);
    // ...above this frequency only, Hz (0 = all of it)
    StereoFrom:      "stereo_from",    None,      (0.0, 20000.0, Lin);
    // No side under this frequency, Hz (inserts::MonoBelow); 0 = out
    MonoBelow:       "mono_below",     None,      (0.0, 2000.0, Lin);
    ReverbSend:      "reverb_send",    None,      (0.0, 1.0, Lin);
    SpringSend:      "spring_send",    None,      (0.0, 1.0, Lin);
    ChorusSend:      "chorus_send",    None,      (0.0, 1.0, Lin);
    EchoSend:        "echo_send",      None,      (0.0, 1.0, Lin);
    DuckAmount:      "duck",           None,      (0.0, 1.0, Lin);
    DuckRelease:     "duck_release",   None,      (0.02, 2.0, Lin);
    // The duck envelope's attack (seconds to full depth; 0 = snap) and
    // hold (seconds at full depth before the release)
    DuckAttack:      "duck_attack",    None,      (0.0, 1.0, Lin);
    DuckHold:        "duck_hold",      None,      (0.0, 2.0, Lin);
    // How loud (dBFS, rms) a track has to be to dip this strip all the way
    // (`duck_from=TRACK.level`, inserts::LevelKey)
    DuckLevel:       "duck_level",     None,      (-80.0, 0.0, Lin);
    // A compressor on the track's own strip: threshold in dBFS, 0 = out.
    // The bus compressor glues the mix; this one shapes one part (a
    // drum loop) before it reaches the bus, the way a console channel does.
    TrackComp:       "comp",           None,      (-48.0, 0.0, Lin);
    // The tempo-synced volume shaper (`shape=` on the track line): how
    // far the curve pulls the strip down (0 = off, 1 = to silence), and
    // how long each step edge takes, seconds
    ShapeDepth:      "shape_depth",    None,      (0.0, 1.0, Lin);
    ShapeSmooth:     "shape_smooth",   None,      (0.0005, 0.05, Log);
    // The strip's drive stage (inserts.rs), before the fader: amount
    // (0 = out), the circuit (0 tanh, 1 hard clip, 2 foldback, 3 bitcrush,
    // 4 sample-rate reduce) and the wet/dry blend
    Dist:            "dist",           None,      (0.0, 1.0, Lin);
    DistMode:        "dist_mode",      None,      (0.0, 4.0, Step);
    DistMix:         "dist_mix",       None,      (0.0, 1.0, Lin);
    // Three bands behind the drive, each pulled towards the same level
    // (inserts::Ott): how far, 0 = out
    Ott:             "ott",            None,      (0.0, 1.0, Lin);
    // The strip's de-esser, behind the compressor (deess.rs): how far an s
    // comes down, dB, 0 = out
    DeEss:           "deess",          None,      (0.0, crate::deess::DeEss::MOST_DB, Lin);
    // The strip's three-band EQ, before the drive: gains in dB (0 = the
    // band is out), corners in Hz, the mid band's Q
    EqLow:           "eq_low",         None,      (-24.0, 24.0, Lin);
    EqLowFreq:       "eq_low_freq",    None,      (20.0, 1000.0, Log);
    EqMid:           "eq_mid",         None,      (-24.0, 24.0, Lin);
    EqMidFreq:       "eq_mid_freq",    None,      (100.0, 10000.0, Log);
    EqMidQ:          "eq_mid_q",       None,      (0.2, 10.0, Log);
    EqHigh:          "eq_high",        None,      (-24.0, 24.0, Lin);
    EqHighFreq:      "eq_high_freq",   None,      (1000.0, 20000.0, Log);
    // Strip resonant multimode filter (inserts.rs), after the drive:
    // 0 LP24, 1 BP24, 2 HP24, 3 LP12, 4 BP12, 5 HP12; cutoff Hz, Q, pre-drive
    // into resonant stage saturation (0 = linear) and wet/dry blend (default 1)
    FltMode:         "flt_mode",       None,      (0.0, 5.0, Step);
    FltCutoff:       "flt_cutoff",     None,      (20.0, 20000.0, Log);
    FltQ:            "flt_q",          None,      (0.5, 20.0, Log);
    FltDrive:        "flt_drive",      None,      (0.0, 1.0, Lin);
    FltMix:          "flt_mix",        None,      (0.0, 1.0, Lin);
    // The worn cassette the track (or bus) was recorded on (worn.rs), first
    // on the strip: slow pitch drift with a rare slip, fast flutter, treble
    // loss with drop-outs, and noise that follows the signal; 0 = out
    TrackWow:        "wow",            None,      (0.0, 1.0, Lin);
    TrackFlutter:    "flutter",        None,      (0.0, 1.0, Lin);
    TrackAge:        "age",            None,      (0.0, 1.0, Lin);
    TrackHiss:       "hiss",           None,      (0.0, 1.0, Lin);
    // Cross-track modulation (xmod.rs), on the strip of the track a
    // route drives, from the track its `fm_from=` (`filter_fm_from=`,
    // `ringmod_from=`, `feed_from=`) names: linear FM depth (the
    // frequency swings f0 (1 + fm m), m the source signal, 1 = 0 dBFS),
    // filter FM (cutoff octaves per unit m), the ring modulator (1 = the
    // carrier gone), and routed feedback: the feed's gain, its delay
    // (seconds), its lowpass (Hz) and its safety limiter's ceiling (dBFS)
    XFm:             "fm",             None,      (0.0, 16.0, Lin);
    XFilterFm:       "filter_fm",      None,      (-8.0, 8.0, Lin);
    XRing:           "ringmod",        None,      (0.0, 1.0, Lin);
    Feed:            "feed",           None,      (0.0, 2.0, Lin);
    FeedTime:        "feed_time",      None,      (0.0, 2.0, Lin);
    FeedTone:        "feed_tone",      None,      (20.0, 20000.0, Log);
    FeedLimit:       "feed_limit",     None,      (-24.0, 0.0, Lin);
    // The master bus's peak control (limiter.rs), after the width and
    // before the arrangement trim: clipper drive in dB (0 = out), limiter
    // threshold in dBFS (0 = out; the mix comes up by -threshold), the
    // shared ceiling in dBFS, and the limiter's release in seconds
    Clip:            "clip",           None,      (0.0, 24.0, Lin);
    Limit:           "limit",          None,      (-30.0, 0.0, Lin);
    LimitCeiling:    "limit_ceiling",  None,      (-12.0, 0.0, Lin);
    LimitRelease:    "limit_release",  None,      (0.005, 1.0, Log);
    // Global chorus insert mix override (the mode switch re-derives it)
    ChorusMix:       "chorus_mix",     None,      (0.0, 1.0, Lin);
    // The kick-bass voice (voice.rs): a pitch envelope fired by every
    // gate — the note starts `pitch_env` semitones from its own pitch
    // and lands on it after `pitch_env_time` s along `pitch_env_curve`
    // (0 straight, + dives early, - late); the tail holds the note.
    // `key_sync` restarts the oscillators on every gate. `shaper` drives
    // a waveshaper between the mixer and the ladder (dB, 0 = out;
    // `shaper_mode` 0 tanh, 1 hard clip, 2 sine fold), so the ladder
    // is the post-filter.
    PitchEnv:        "pitch_env",      None,      (-48.0, 96.0, Lin);
    PitchEnvTime:    "pitch_env_time", None,      (0.001, 4.0, Log);
    PitchEnvCurve:   "pitch_env_curve", None,     (-1.0, 1.0, Lin);
    KeySync:         "key_sync",       None,      (0.0, 1.0, Step);
    ShaperDrive:     "shaper",         None,      (0.0, 48.0, Lin);
    ShaperModeSel:   "shaper_mode",    None,      (0.0, 2.0, Step);
    // Walls and risers (sources.rs): seven detuned saws crossfaded over
    // oscillator 1, and each card's own filtered noise (cutoff Hz,
    // resonance, mode 0 lowpass / 1 bandpass / 2 highpass)
    Supersaw:        "supersaw",       None,      (0.0, 1.0, Lin);
    // Oscillator 1's level into the mixer (osc 2 and 3 have theirs);
    // 0 leaves a card to its noise oscillator, sub or other oscillators
    Osc1Level:       "osc1_level",     None,      (0.0, 1.0, Lin);
    SupersawDetune:  "supersaw_detune", None,     (0.0, 1.0, Lin);
    SupersawMix:     "supersaw_mix",   None,      (0.0, 1.0, Lin);
    NoiseOsc:        "noise_osc",      None,      (0.0, 1.0, Lin);
    NoiseCutoff:     "noise_cutoff",   None,      (20.0, 20000.0, Log);
    NoiseRes:        "noise_res",      None,      (0.0, 1.0, Lin);
    NoiseModeSel:    "noise_mode",     None,      (0.0, 2.0, Step);
    // The shape of a note bend (`C4:2>G3`): 0 straight, + early, - late
    BendCurve:       "bend_curve",     None,      (-1.0, 1.0, Lin);
    // The macros a patch names (macros.rs): one knob, many moved
    Macro1:          "macro1",         Some(44),  (0.0, 1.0, Lin);
    Macro2:          "macro2",         Some(45),  (0.0, 1.0, Lin);
    Macro3:          "macro3",         Some(46),  (0.0, 1.0, Lin);
    Macro4:          "macro4",         Some(47),  (0.0, 1.0, Lin);
    Macro5:          "macro5",         Some(48),  (0.0, 1.0, Lin);
    Macro6:          "macro6",         Some(49),  (0.0, 1.0, Lin);
    Macro7:          "macro7",         Some(50),  (0.0, 1.0, Lin);
    Macro8:          "macro8",         Some(51),  (0.0, 1.0, Lin);
    // The throat (sampler.rs, vox.rs): formants moved without moving the
    // pitch, in semitones, on a tape-deck slot or the voice box's voice;
    // and how much of each note's varispeed a slot's throat refuses
    // (1 = the recording's own formants at every key)
    SmpFormant:      "smp_formant",    None,      (-24.0, 24.0, Lin);
    SmpFormantKeep:  "smp_formant_keep", None,    (0.0, 1.0, Lin);
    VoxFormant:      "vox_formant",    None,      (-24.0, 24.0, Lin);
    // Glitch inserts (glitch.rs): a beat repeat of 1/N notes, a reverser
    // in 1/N-note slices (below 1 = off), and a tape stop over N beats
    // (0 = running). On one track's strip as `automate <track>.stutter`;
    // unscoped, across the whole mix bus.
    Stutter:         "stutter",        None,      (0.0, 64.0, Lin);
    Reverse:         "reverse",        None,      (0.0, 64.0, Lin);
    TapeStop:        "tape_stop",      None,      (0.0, 16.0, Lin);
    // ...and their shapes: a beat repeat that halves every N beats while
    // it runs (0 = it holds its division), and the tape stop's slowdown
    // curve, speed (1 - t/T)^C (1 = the constant rate)
    StutterHalve:    "stutter_halve",  None,      (0.0, 16.0, Lin);
    TapeStopCurve:   "tape_stop_curve", None,     (0.25, 4.0, Log);
    // The waveguide string (physical.rs, `track NAME string`): excitation
    // (0 pluck, 1 strike, 2 bow, 3 none: only the excite input), T60 of
    // the fundamental in seconds, high-partial damping (T60(f) = decay /
    // (1 + damp (f/f1 - 1))), stiffness as the inharmonicity coefficient B
    // (partial k at k f0 sqrt(1 + B k^2)), the pluck/hammer/bow point as a
    // fraction of the length from the bridge, plectrum/hammer hardness,
    // bow pressure, and how hard a note-off damps it
    StrExcite:       "str_excite",     None,      (0.0, 3.0, Step);
    StrDecay:        "str_decay",      None,      (0.05, 60.0, Log);
    StrDamp:         "str_damp",       None,      (0.0, 4.0, Lin);
    StrStiff:        "str_stiff",      None,      (0.0, 0.01, Lin);
    StrPos:          "str_pos",        None,      (0.01, 0.5, Lin);
    StrHard:         "str_hard",       None,      (0.0, 1.0, Lin);
    StrPressure:     "str_pressure",   None,      (0.0, 1.0, Lin);
    StrMute:         "str_mute",       None,      (0.0, 1.0, Lin);
    // The guitar (guitar/, `track NAME guitar`): the picking point as a
    // fraction of the scale from the saddle, plectrum 0 .. fingertip 1,
    // the edge the string slips off (0 hard: a plectrum's or a nail's ..
    // 1 a fingertip's flesh; unset, it follows the hand), palm mute,
    // string height times the setup's, seconds a strum takes across six
    // strings, the hands' scatter, vibrato rate in Hz, the longest a slide
    // takes to arrive (seconds; the hand's speed)
    GtrPos:          "gtr_pos",        None,      (0.03, 0.5, Lin);
    GtrFinger:       "gtr_finger",     None,      (0.0, 1.0, Lin);
    GtrEdge:         "gtr_edge",       None,      (0.0, 1.0, Lin);
    GtrPalm:         "gtr_palm",       None,      (0.0, 1.0, Lin);
    GtrAction:       "gtr_action",     None,      (0.2, 3.0, Log);
    GtrStrum:        "gtr_strum",      None,      (0.002, 0.2, Log);
    GtrHuman:        "gtr_human",      None,      (0.0, 2.0, Lin);
    GtrVibRate:      "gtr_vib_rate",   None,      (1.0, 12.0, Lin);
    // ...and the stroke's direction, degrees from the top's plane (+ a
    // free stroke pulling away from the top, - a rest stroke or slap
    // pushing into it; unset: from gtr_finger, -17 plectrum .. +43 finger)
    GtrAngle:        "gtr_angle",      None,      (-90.0, 90.0, Lin);
    // seconds the picking finger or thumb holds and loads the string
    // before it lets go (0: from gtr_finger, 1.5 ms plectrum .. 100 ms
    // fingertip): how fast the stroke is
    GtrPush:         "gtr_push",       None,      (0.0, 0.1, Lin);
    GtrLoss:         "gtr_loss",       None,      (0.0, 1.0, Lin);
    GtrSlide:        "gtr_slide",      None,      (0.005, 1.0, Log);
    // the squeak of a finger moving along a wound string (0: none)
    GtrSqueak:       "gtr_squeak",     None,      (0.0, 1.0, Lin);
    // The violin (strings/violin.rs, `track NAME violin`): signed bow velocity
    // (m/s, + down-bow / - up-bow when automated), normal force (N), contact
    // point beta from bridge, vibrato depth (semitones), vibrato rate (Hz),
    // physical bridge mute, extra high-frequency loss, organic humanization
    VlnBow:          "vln_bow",        None,      (-1.5, 1.5, Lin);
    VlnForce:        "vln_force",      None,      (0.0, 4.0, Lin);
    VlnPos:          "vln_pos",        None,      (0.02, 0.35, Lin);
    VlnVib:          "vln_vib",        None,      (0.0, 1.5, Lin);
    VlnVibRate:      "vln_vib_rate",   None,      (1.0, 12.0, Lin);
    VlnMute:         "vln_mute",       None,      (0.0, 1.0, Lin);
    VlnLoss:         "vln_loss",       None,      (0.0, 1.0, Lin);
    VlnHuman:        "vln_human",      None,      (0.0, 2.0, Lin);
    // The piano (piano/, `track NAME piano`): felt hardness (0.5 as voiced),
    // lid and brightness (0.5 as built), the unisons' mistuning, sustain
    // pedal (0..1, the dampers brush the strings between), una corda, how
    // strongly undamped strings answer, action noise, stereo width,
    // microphone distance (0 inside the lid .. 1 in the room), every
    // ringing time scaled, the tuner's stretch (0 none .. 1 as tuned)
    PnoTone:         "pno_tone",       None,      (0.0, 1.0, Lin);
    PnoLid:          "pno_lid",        None,      (0.0, 1.0, Lin);
    PnoDetune:       "pno_detune",     None,      (0.0, 12.0, Lin);
    PnoPedal:        "pno_pedal",      None,      (0.0, 1.0, Lin);
    PnoCorda:        "pno_corda",      None,      (0.0, 1.0, Lin);
    PnoRes:          "pno_res",        None,      (0.0, 3.0, Lin);
    PnoNoise:        "pno_noise",      None,      (0.0, 4.0, Lin);
    PnoWidth:        "pno_width",      None,      (0.0, 2.0, Lin);
    PnoMic:          "pno_mic",        None,      (0.0, 1.0, Lin);
    PnoDecay:        "pno_decay",      None,      (0.1, 4.0, Log);
    PnoStretch:      "pno_stretch",    None,      (0.0, 2.0, Lin);
    // how loud the bow arm plays, whisper to full voice: speed, force and
    // contact point move together (0.75 leaves every note as written)
    VlnDyn:          "vln_dyn",        None,      (0.0, 1.0, Lin);
    // how much slurred notes slide into each other
    VlnPort:         "vln_port",       None,      (0.0, 1.0, Lin);
    // The modal bank (physical.rs, `track NAME modal=bell`): excitation
    // (0 strike, 1 noise burst, 2 noise bow, 3 none), every T60 scaled,
    // high modes damped (t60 / (1 + damp (ratio - 1))), inharmonic stretch
    // (ratio * (1 + stretch (ratio - 1))), gain tilt (ratio^(bright - 1)),
    // odd modes left and even right by spread, how many modes sound, strike
    // hardness, the noise burst's length, how hard a note-off damps it
    ModalExcite:     "modal_excite",   None,      (0.0, 3.0, Step);
    ModalDecay:      "modal_decay",    None,      (0.01, 20.0, Log);
    ModalDamp:       "modal_damp",     None,      (0.0, 4.0, Lin);
    ModalStretch:    "modal_stretch",  None,      (-0.5, 0.5, Lin);
    ModalBright:     "modal_bright",   None,      (-1.0, 2.0, Lin);
    ModalSpread:     "modal_spread",   None,      (0.0, 1.0, Lin);
    ModalModes:      "modal_modes",    None,      (1.0, 512.0, Step);
    ModalHard:       "modal_hard",     None,      (0.0, 1.0, Lin);
    ModalBurst:      "modal_burst",    None,      (0.001, 4.0, Log);
    ModalMute:       "modal_mute",     None,      (0.0, 1.0, Lin);
    ModalSeed:       "modal_seed",     None,      (0.0, 65535.0, Step);
    ModalDiffuse:    "modal_diffuse",  None,      (0.0, 1.0, Lin);
    // The metal plate (plate/, `track NAME plate`): excitation (0 strike,
    // 1 bow, 2 only the excite input), the point it is touched at, mallet
    // hardness, bow pressure and speed, the mode a bowed note sings (0: the
    // nearest), whether that mode is tuned onto the note, whether the player
    // aims, the fingers' damping and place (-1: aimed), the stand's grip,
    // every T60 scaled, high losses scaled, how thin (nonlinear) it is, the
    // pickups' tilt and distance apart, cents between a mode pair's halves,
    // how hard a note-off damps it
    PltExcite:       "plt_excite",     None,      (0.0, 2.0, Step);
    PltX:            "plt_x",          None,      (0.0, 1.0, Lin);
    PltY:            "plt_y",          None,      (0.0, 1.0, Lin);
    PltHard:         "plt_hard",       None,      (0.0, 1.0, Lin);
    PltForce:        "plt_force",      None,      (0.0, 1.0, Lin);
    PltSpeed:        "plt_speed",      None,      (0.0, 2.0, Lin);
    PltMode:         "plt_mode",       None,      (0.0, 360.0, Step);
    PltTune:         "plt_tune",       None,      (0.0, 1.0, Lin);
    PltAim:          "plt_aim",        None,      (0.0, 1.0, Step);
    PltTouch:        "plt_touch",      None,      (0.0, 1.0, Lin);
    PltTouchX:       "plt_touch_x",    None,      (-1.0, 1.0, Lin);
    PltTouchY:       "plt_touch_y",    None,      (-1.0, 1.0, Lin);
    PltHold:         "plt_hold",       None,      (0.0, 4.0, Lin);
    PltDecay:        "plt_decay",      None,      (0.02, 10.0, Log);
    PltDamp:         "plt_damp",       None,      (0.0, 8.0, Lin);
    PltBloom:        "plt_bloom",      None,      (0.0, 4.0, Lin);
    PltBright:       "plt_bright",     None,      (-1.0, 2.0, Lin);
    PltSpread:       "plt_spread",     None,      (0.0, 1.0, Lin);
    PltSplit:        "plt_split",      None,      (0.0, 60.0, Lin);
    PltMute:         "plt_mute",       None,      (0.0, 1.0, Lin);
    // How hard an instrument's `excite=` track drives its body (linear)
    ExciteGain:      "excite_gain",    None,      (0.0, 16.0, Lin);
    // The granular engine (granular.rs): grains from a live capture
    // buffer, on one track's strip (`automate pad.gran`) or unscoped
    // across the mix bus. `gran` is the wet/dry blend (0 = out); grain
    // length in ms; grains a second; how far behind the live input they
    // read and the random spread around it (seconds); pitch and its
    // random spread (semitones); pan spread (0..1); the chance a grain
    // plays backwards; freeze (1 = stop recording); onset randomness
    // (0 = a clock, 1 = Poisson)
    Gran:            "gran",           None,      (0.0, 1.0, Lin);
    GranSize:        "gran_size",      None,      (2.0, 2000.0, Log);
    GranDensity:     "gran_density",   None,      (0.5, 500.0, Log);
    GranPos:         "gran_pos",       None,      (0.0, 10.0, Lin);
    GranSpray:       "gran_spray",     None,      (0.0, 10.0, Lin);
    GranPitch:       "gran_pitch",     None,      (-24.0, 24.0, Lin);
    GranPitchScatter: "gran_pitch_scatter", None, (0.0, 24.0, Lin);
    GranPanScatter:  "gran_pan_scatter", None,    (0.0, 1.0, Lin);
    GranReverse:     "gran_reverse",   None,      (0.0, 1.0, Lin);
    GranFreeze:      "gran_freeze",    None,      (0.0, 1.0, Step);
    GranJitter:      "gran_jitter",    None,      (0.0, 1.0, Lin);
    // A track's send into the granular send engine (a `grains` line for
    // its knobs), like echo_send: 0..1 of the strip's signal
    GranSend:        "gran_send",      None,      (0.0, 1.0, Lin);
    // Spectral inserts (spectral_fx.rs): one short-time FFT processor on
    // one track's strip (`automate pad.spec_freeze`) or unscoped across
    // the mix bus. Freeze (0..1: the frame caught as it left 0, against
    // the live one), blur (seconds each bin's level smears over), shift
    // (Hz added to every partial), pitch (semitones, time kept), morph
    // (0..1 toward the `spec_from=` track's spectrum), gate (keeps the
    // bins within this many dB of the loudest; 0 = out), tilt (dB per
    // octave about 1 kHz) and the wet/dry mix
    SpecFreeze:      "spec_freeze",    None,      (0.0, 1.0, Lin);
    SpecBlur:        "spec_blur",      None,      (0.0, 10.0, Lin);
    SpecShift:       "spec_shift",     None,      (-4000.0, 4000.0, Lin);
    SpecPitch:       "spec_pitch",     None,      (-24.0, 24.0, Lin);
    SpecMorph:       "spec_morph",     None,      (0.0, 1.0, Lin);
    SpecGate:        "spec_gate",      None,      (0.0, 96.0, Lin);
    SpecTilt:        "spec_tilt",      None,      (-12.0, 12.0, Lin);
    SpecMix:         "spec_mix",       None,      (0.0, 1.0, Lin);
    // Binaural placement (binaural.rs), on one track's strip in place of
    // its pan: azimuth (degrees: 0 ahead, 90 right, -90 left, 180
    // behind; past +-180 it keeps turning), elevation (degrees), distance
    // (m from the head's centre), orbit (degrees a second of continuous
    // turning), a cartesian offset (m: x right, y ahead, z up) for
    // straight paths, and doppler (0..1: how much of the travel time,
    // and the pitch bend it gives a moving source, is heard)
    Azimuth:         "azimuth",        None,      (-720.0, 720.0, Lin);
    Elevation:       "elevation",      None,      (-90.0, 90.0, Lin);
    Distance:        "distance",       None,      (0.15, 100.0, Log);
    Orbit:           "orbit",          None,      (-720.0, 720.0, Lin);
    PosX:            "pos_x",          None,      (-100.0, 100.0, Lin);
    PosY:            "pos_y",          None,      (-100.0, 100.0, Lin);
    PosZ:            "pos_z",          None,      (-100.0, 100.0, Lin);
    Doppler:         "doppler",        None,      (0.0, 1.0, Lin);
    // Bodies (body.rs): a track's strip (`body=glass`), or the mix bus
    // (a `body cathedral` line), heard inside a modelled object or room
    // through a convolution with its generated impulse response. Mix is
    // the wet share (1 = all inside the body, the default), morph runs
    // from the first body (0) to the second (`body=room..cathedral`, 1)
    BodyMix:         "body_mix",       None,      (0.0, 1.0, Lin);
    BodyMorph:       "body_morph",     None,      (0.0, 1.0, Lin);
    // The additive voice (additive.rs, `track NAME additive`): how many
    // partials sound, tilt (amp ratio^-tilt: 0 flat, 1 saw, 2 dark),
    // how far the even partials drop (1 leaves only the odd ones),
    // inharmonic stretch (ratio (1 + stretch (ratio - 1))), random detune
    // spread in cents, the comb through the spectrum (depth, cycles per
    // harmonic, phase in radians: move it to sweep), stereo fan width
    AddPartials:     "add_partials",   None,      (1.0, 512.0, Step);
    AddTilt:         "add_tilt",       None,      (-2.0, 4.0, Lin);
    AddOdd:          "add_odd",        None,      (0.0, 1.0, Lin);
    AddStretch:      "add_stretch",    None,      (-0.01, 0.05, Lin);
    AddSpread:       "add_spread",     None,      (0.0, 1200.0, Lin);
    AddCombDepth:    "add_comb_depth", None,      (0.0, 1.0, Lin);
    AddCombFreq:     "add_comb_freq",  None,      (0.0, 1.0, Lin);
    AddCombPhase:    "add_comb_phase", None,      (-10000.0, 10000.0, Lin);
    AddWidth:        "add_width",      None,      (-1.0, 1.0, Lin);
    // The growl (growl.rs, `track NAME growl`): how far the mouth is open
    // (0 an `m`, 1 the vowels as they are; the mod wheel opens the rest), how
    // far the folds above the glottis shut and how unsteady the glottis is,
    // those folds' own rate in Hz, the throat's length in cm (a man's is
    // 17.5), breath, which of the track's paths the next note takes, and
    // walks a beat (0 once over the note, below 0 from the first letter
    // each time)
    GrlOpen:         "grl_open",       None,      (0.0, 1.0, Lin);
    GrlRough:        "grl_rough",      None,      (0.0, 1.0, Lin);
    GrlFold:         "grl_fold",       None,      (5.0, 200.0, Log);
    GrlSize:         "grl_size",       None,      (10.0, 60.0, Log);
    GrlBreath:       "grl_breath",     None,      (0.0, 1.0, Lin);
    GrlPath:         "grl_path",       None,      (1.0, 256.0, Step);
    GrlWalk:         "grl_walk",       None,      (-32.0, 32.0, Lin);
}

pub(crate) fn waveform_from_value(value: f32) -> Waveform {
    match value.round() as i32 {
        i32::MIN..=0 => Waveform::Sine,
        1 => Waveform::Square,
        2 => Waveform::Sawtooth,
        _ => Waveform::Triangle,
    }
}

impl Param {
    /// Look a parameter up by its MIDI CC (the chart lives in PARAM_DEFS).
    pub fn from_cc(cc: u8) -> Option<Param> {
        PARAM_DEFS
            .iter()
            .find(|d| d.cc == Some(cc))
            .map(|d| d.param)
    }

    /// Clamp a value to this parameter's documented range. Setters use
    /// this instead of hand-written bounds, so a setter clamp can never
    /// drift from the table (the vox_mode disease). Engine-safety limits
    /// that are DELIBERATELY wider than the musical range (detune,
    /// glide, pitch bend) keep their own literals, with a comment.
    pub fn clamp(self, v: f32) -> f32 {
        let (lo, hi, _) = self.range();
        v.clamp(lo, hi)
    }

    /// The span a knob sweeps: a MIDI controller, a plugin's host
    /// parameter, the app's panel. The table range, except the eight drum
    /// voice levels: a song line reaches 4 (+12 dB, the desk channel's
    /// trim; the hats 16), while a knob turns the stock panel's 0..1, as it always has
    /// (CC 55 at full is hh_level 1, a saved plugin session holds its
    /// levels, a .mid file's level CCs render as they did).
    pub fn knob_range(self) -> (f32, f32, Curve) {
        match self {
            Param::BdLevel | Param::SdLevel | Param::RsLevel | Param::CpLevel | Param::HhLevel | Param::TomLevel
            | Param::CrashLevel | Param::RideLevel => {
                (0.0, 1.0, Curve::Lin)
            }
            // The card's ratio switch: three positions (2, 4, 10:1); a
            // song or patch writes the ratio itself (see `switch_value`)
            Param::CompRatio => (0.0, (crate::buscomp::RATIOS.len() - 1) as f32, Curve::Step),
            // Note lengths; a song or patch writes any number of beats
            Param::EchoBeats => (0.0, (crate::echo::SYNC_BEATS.len() - 1) as f32, Curve::Step),
            _ => self.range(),
        }
    }

    /// The engine value a panel or host switch position stands for: the
    /// position itself, except the compressor's ratio switch, whose
    /// positions are the ratios 2, 4 and 10, and the echo's note lengths.
    pub fn switch_value(self, index: f32) -> f32 {
        match self {
            Param::CompRatio => {
                let i = (index.round().max(0.0) as usize).min(crate::buscomp::RATIOS.len() - 1);
                crate::buscomp::RATIOS[i]
            }
            Param::EchoBeats => {
                let i = (index.round().max(0.0) as usize).min(crate::echo::SYNC_BEATS.len() - 1);
                crate::echo::SYNC_BEATS[i]
            }
            _ => index,
        }
    }

    /// The switch position showing an engine value (`switch_value`'s
    /// inverse; a ratio between positions shows the nearest).
    pub fn switch_index(self, value: f32) -> f32 {
        match self {
            Param::CompRatio => crate::buscomp::ratio_switch_index(value) as f32,
            Param::EchoBeats => crate::echo::sync_index(value) as f32,
            _ => value,
        }
    }

    /// Map a normalized controller position (0..1) onto this parameter's
    /// knob span, honoring its curve.
    pub fn midi_value(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let (lo, hi, curve) = self.knob_range();
        match curve {
            Curve::Lin => lo + (hi - lo) * t,
            Curve::Log => lo * (hi / lo).powf(t),
            Curve::Step => self.switch_value((lo + (hi - lo) * t).round()),
        }
    }

    /// Where `value` stands on this parameter's knob, 0..1: `midi_value` the
    /// other way round (a switch by its position).
    pub fn knob_place(self, value: f32) -> f32 {
        let (lo, hi, curve) = self.knob_range();
        match curve {
            Curve::Log => (value.max(lo) / lo).ln() / (hi / lo).ln(),
            _ => (value - lo) / (hi - lo),
        }
    }
}

impl Param {
    /// This parameter's setting in a snapshot, in the same units a song or
    /// patch line writes (selectors as their index). `None` = the value
    /// lives outside `ParamValues` (mixer strips, sampler slots, MIDI
    /// performance controls, the arrangement trim). Patch SAVE writes every
    /// `Some`, so a saved patch cannot leave a control behind; the sweep test
    /// drives every row through it.
    #[rustfmt::skip]
    pub fn read(self, v: &ParamValues) -> Option<f32> {
        Some(match self {
            Param::WaveformSel => v.waveform as u8 as f32,
            Param::Osc2Wave => v.osc2_wave as u8 as f32,
            Param::Osc3Wave => v.osc3_wave as u8 as f32,
            Param::CircuitSel => match v.circuit {
                crate::oscillator::CircuitModel::Moog => 0.0,
                crate::oscillator::CircuitModel::Arp => 1.0,
                crate::oscillator::CircuitModel::Digital => 2.0,
            },
            Param::SyncSel => if v.sync { 1.0 } else { 0.0 },
            Param::MonoSel => if v.mono { 1.0 } else { 0.0 },
            Param::ChorusModeSel => match v.chorus_mode {
                ChorusMode::Off => 0.0,
                ChorusMode::I => 1.0,
                ChorusMode::II => 2.0,
                ChorusMode::III => 3.0,
                ChorusMode::IV => 4.0,
            },
            Param::Volume => v.volume,
            Param::Width => v.width,
            Param::Detune => v.detune,
            Param::Cutoff => v.cutoff,
            Param::Resonance => v.resonance,
            Param::Drive => v.drive,
            Param::Saturation => v.saturation,
            Param::HpfCutoff => v.hpf_cutoff,
            Param::FuzzAmount => v.fuzz,
            Param::NoiseLevel => v.noise,
            Param::SpringWet => v.spring,
            Param::Glide => v.glide,
            Param::SubLevel => v.sub,
            Param::Osc2Pitch => v.osc2_pitch,
            Param::Osc2Level => v.osc2_level,
            Param::Osc3Pitch => v.osc3_pitch,
            Param::Osc3Level => v.osc3_level,
            Param::KeyTrack => v.key_track,
            Param::OscFm => v.osc_fm,
            Param::RingAmount => v.ring,
            Param::PulseWidth => v.pulse_width,
            Param::MixSaw => v.mix_saw,
            Param::MixPulse => v.mix_pulse,
            Param::MixTri => v.mix_tri,
            Param::MixSine => v.mix_sine,
            Param::UiOctave => v.ui_octave,
            Param::LfoRate => v.lfo_rate,
            Param::LfoShape => v.lfo_shape,
            Param::LfoPitch => v.lfo_pitch,
            Param::LfoFilter => v.lfo_filter,
            Param::LfoPwm => v.lfo_pwm,
            Param::LfoPerBeat => v.lfo_per_beat,
            Param::Attack => v.attack,
            Param::Decay => v.decay,
            Param::Sustain => v.sustain,
            Param::Release => v.release,
            Param::FilterEnvAmount => v.filter_env_amount,
            Param::FilterAttack => v.filter_attack,
            Param::FilterDecay => v.filter_decay,
            Param::FilterSustain => v.filter_sustain,
            Param::FilterRelease => v.filter_release,
            Param::VelAmp => v.vel_amp,
            Param::VelFilter => v.vel_filter,
            Param::VelEnv => v.vel_env,
            Param::ReverbDecay => v.reverb_decay,
            Param::ReverbWet => v.reverb_wet,
            Param::ReverbTone => v.reverb_tone,
            Param::ReverbPre => v.reverb_pre,
            Param::ReverbLowcut => v.reverb_lowcut,
            Param::EchoWet => v.echo,
            Param::EchoTime => v.echo_time,
            Param::EchoBeats => v.echo_beats,
            Param::EchoFeedback => v.echo_feedback,
            Param::EchoTone => v.echo_tone,
            Param::EchoPingPong => v.echo_pingpong,
            Param::Unison => v.unison,
            Param::UnisonDetune => v.unison_detune,
            Param::Spread => v.spread,
            Param::SpreadMode => v.spread_mode,
            Param::SpreadCard => v.spread_card,
            Param::ChorusRate => v.chorus_rate,
            Param::ChorusDepth => v.chorus_depth,
            Param::ChorusHiss => v.chorus_hiss,
            Param::TapeWow => v.tape_wow,
            Param::TapeFlutter => v.tape_flutter,
            Param::TapeDrive => v.tape_drive,
            Param::TapeAge => v.tape_age,
            Param::TapeAzimuth => v.tape_azimuth,
            Param::CompIn => v.comp_in,
            Param::CompThreshold => v.comp_threshold,
            Param::CompRatio => v.comp_ratio,
            Param::CompAttack => v.comp_attack,
            Param::CompRelease => v.comp_release,
            Param::CompMakeup => v.comp_makeup,
            Param::CompMix => v.comp_mix,
            Param::CompScHpf => v.comp_sc_hpf,
            Param::BdLevel => v.bd_level,
            Param::BdTune => v.bd_tune,
            Param::BdAttack => v.bd_attack,
            Param::BdDecay => v.bd_decay,
            Param::BdSweep => v.bd_sweep,
            Param::BdSweepTime => v.bd_sweep_time,
            Param::BdSweepCurve => v.bd_sweep_curve,
            Param::BdDrive => v.bd_drive,
            Param::SdLevel => v.sd_level,
            Param::SdTune => v.sd_tune,
            Param::SdTone => v.sd_tone,
            Param::SdSnappy => v.sd_snappy,
            Param::SdDecay => v.sd_decay,
            Param::RsLevel => v.rs_level,
            Param::RsTune => v.rs_tune,
            Param::CpLevel => v.cp_level,
            Param::CpDecay => v.cp_decay,
            Param::HhLevel => v.hh_level,
            Param::HhTune => v.hh_tune,
            Param::HhMetal => v.hh_metal,
            Param::ChDecay => v.ch_decay,
            Param::OhDecay => v.oh_decay,
            Param::TomLevel => v.tm_level,
            Param::TomDecay => v.tm_decay,
            Param::LowTomTune => v.lt_tune,
            Param::MidTomTune => v.mt_tune,
            Param::HighTomTune => v.ht_tune,
            Param::CrashLevel => v.cr_level,
            Param::CrashTune => v.cr_tune,
            Param::CrashDecay => v.cr_decay,
            Param::RideLevel => v.rd_level,
            Param::RideTune => v.rd_tune,
            Param::RideDecay => v.rd_decay,
            Param::DrumDrive => v.dr_drive,
            Param::DrumTone => v.dr_tone,
            Param::DrumKit => v.dr_kit,
            Param::BreakRoom => v.br_room,
            Param::BreakDust => v.br_dust,
            Param::Drum909 => v.dr_909,
            Param::DrumKeys => v.dr_keys,
            Param::VoxLevel => v.vox_level,
            Param::VoxDry => v.vox_dry,
            Param::VoxBreath => v.vox_breath,
            Param::VoxClarity => v.vox_clarity,
            Param::VoxVibrato => v.vox_vibrato,
            Param::VoxModeSel => v.vox_mode,
            Param::VoxIntonation => v.vox_intonation,
            Param::PitchEnv => v.pitch_env,
            Param::PitchEnvTime => v.pitch_env_time,
            Param::PitchEnvCurve => v.pitch_env_curve,
            Param::KeySync => v.key_sync,
            Param::ShaperDrive => v.shaper,
            Param::ShaperModeSel => v.shaper_mode,
            Param::Supersaw => v.supersaw,
            Param::Osc1Level => v.osc1_level,
            Param::SupersawDetune => v.supersaw_detune,
            Param::SupersawMix => v.supersaw_mix,
            Param::NoiseOsc => v.noise_osc,
            Param::NoiseCutoff => v.noise_cutoff,
            Param::NoiseRes => v.noise_res,
            Param::NoiseModeSel => v.noise_mode,
            Param::BendCurve => v.bend_curve,
            _ => return self.macro_slot().map(|i| v.macros[i]),
        })
    }

    /// Which of a patch's macros this is.
    pub fn macro_slot(self) -> Option<usize> {
        crate::macros::PARAMS.iter().position(|&p| p == self)
    }

    /// Look a parameter up by its song-file name (the table is PARAM_DEFS).
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        PARAM_DEFS.iter().find(|d| d.name == name).map(|d| d.param)
    }

    /// The song-file name of this parameter, from the same table.
    pub fn name(self) -> &'static str {
        PARAM_DEFS
            .iter()
            .find(|d| d.param == self)
            .map(|d| d.name)
            .unwrap_or("?")
    }

    pub(crate) fn apply(self, vm: &mut VoiceManager, value: f32) {
        if vm.macros_take(0, self, value) {
            return;
        }
        match self {
            Param::Volume => vm.set_volume(value),
            Param::Output => vm.set_output(value),
            Param::Width => vm.set_width(value),
            Param::TrackGain
            | Param::TrackPan
            | Param::TrackStereo
            | Param::StereoFrom
            | Param::MonoBelow
            | Param::ReverbSend
            | Param::SpringSend
            | Param::ChorusSend
            | Param::EchoSend
            | Param::GranSend
            | Param::DuckAmount
            | Param::DuckRelease
            | Param::DuckAttack
            | Param::DuckHold
            | Param::DuckLevel
            | Param::TrackComp
            | Param::ShapeDepth
            | Param::ShapeSmooth
            | Param::Dist
            | Param::DistMode
            | Param::DistMix
            | Param::Ott
            | Param::DeEss
            | Param::EqLow
            | Param::EqLowFreq
            | Param::EqMid
            | Param::EqMidFreq
            | Param::EqMidQ
            | Param::EqHigh
            | Param::EqHighFreq
            | Param::FltMode
            | Param::FltCutoff
            | Param::FltQ
            | Param::FltDrive
            | Param::FltMix
            | Param::TrackWow
            | Param::TrackFlutter
            | Param::TrackAge
            | Param::TrackHiss
            | Param::XFm
            | Param::XFilterFm
            | Param::XRing
            | Param::Feed
            | Param::FeedTime
            | Param::FeedTone
            | Param::FeedLimit => vm.set_track_mix(0, self, value),
            Param::Clip => vm.set_master_clip(value),
            Param::Limit => vm.set_limit(value),
            Param::LimitCeiling => vm.set_limit_ceiling(value),
            Param::LimitRelease => vm.set_limit_release(value),
            // unscoped, the glitch inserts sit across the bus
            Param::Stutter
            | Param::Reverse
            | Param::TapeStop
            | Param::StutterHalve
            | Param::TapeStopCurve => vm.set_glitch(0, self, value),
            // ...and so does the granular engine
            Param::Gran
            | Param::GranSize
            | Param::GranDensity
            | Param::GranPos
            | Param::GranSpray
            | Param::GranPitch
            | Param::GranPitchScatter
            | Param::GranPanScatter
            | Param::GranReverse
            | Param::GranFreeze
            | Param::GranJitter => vm.set_granular(0, self, value),
            Param::SpecFreeze
            | Param::SpecBlur
            | Param::SpecShift
            | Param::SpecPitch
            | Param::SpecMorph
            | Param::SpecGate
            | Param::SpecTilt
            | Param::SpecMix => vm.set_spectral(0, self, value),
            // a placement belongs to one track; the parser refuses it
            // unscoped, and the bus has none
            Param::Azimuth
            | Param::Elevation
            | Param::Distance
            | Param::Orbit
            | Param::PosX
            | Param::PosY
            | Param::PosZ
            | Param::Doppler => {}
            Param::BodyMix | Param::BodyMorph => vm.set_body(0, self, value),
            Param::ChorusMix => vm.set_chorus_mix(value),
            Param::WaveformSel => vm.set_waveform(waveform_from_value(value)),
            Param::Detune => vm.set_detune(value),
            Param::Cutoff => vm.set_filter_cutoff(value),
            Param::Resonance => vm.set_filter_resonance(value),
            Param::Drive => vm.set_filter_drive(value),
            Param::Saturation => vm.set_filter_saturation(value),
            Param::Attack => vm.set_attack(value),
            Param::Decay => vm.set_decay(value),
            Param::Sustain => vm.set_sustain(value),
            Param::Release => vm.set_release(value),
            Param::HpfCutoff => vm.set_hpf_cutoff(value),
            Param::FuzzAmount => vm.set_fuzz(value),
            Param::NoiseLevel => vm.set_noise(value),
            Param::SpringWet => vm.set_spring(value),
            Param::Glide => vm.set_glide(value),
            Param::MonoSel => vm.set_mono(value.round() as i32 >= 1),
            Param::PitchShift => vm.set_pitch_shift(value),
            Param::SubLevel => vm.set_sub(value),
            Param::Osc2Wave => vm.set_osc_wave(1, waveform_from_value(value)),
            Param::Osc2Pitch => vm.set_osc_pitch(1, value),
            Param::Osc2Level => vm.set_osc_level(1, value),
            Param::Osc3Wave => vm.set_osc_wave(2, waveform_from_value(value)),
            Param::Osc3Pitch => vm.set_osc_pitch(2, value),
            Param::Osc3Level => vm.set_osc_level(2, value),
            Param::CircuitSel => vm.set_circuit(crate::oscillator::CircuitModel::from_value(value)),
            Param::KeyTrack => vm.set_key_track(value),
            Param::OscFm => vm.set_osc_fm(value),
            Param::SyncSel => vm.set_sync(value.round() as i32 >= 1),
            Param::RingAmount => vm.set_ring(value),
            Param::UiOctave => vm.set_ui_octave(value),
            Param::PitchBendSemis => vm.set_pitch_bend(value),
            Param::ModWheel => vm.set_mod_wheel(value.clamp(0.0, 1.0)),
            Param::SustainPedal => vm.set_sustain_pedal(value >= 0.5),
            Param::PulseWidth => vm.set_pulse_width(value),
            Param::MixSaw => vm.set_osc1_mix_component(0, value),
            Param::MixPulse => vm.set_osc1_mix_component(1, value),
            Param::MixTri => vm.set_osc1_mix_component(2, value),
            Param::MixSine => vm.set_osc1_mix_component(3, value),
            Param::LfoRate => vm.set_lfo_rate(value),
            Param::LfoShape => vm.set_lfo_shape(value),
            Param::LfoPitch => vm.set_lfo_pitch(value),
            Param::LfoFilter => vm.set_lfo_filter(value),
            Param::LfoPwm => vm.set_lfo_pwm(value),
            Param::LfoPerBeat => vm.set_lfo_per_beat(value),
            Param::FilterEnvAmount => vm.set_filter_env_amount(value),
            Param::FilterAttack => vm.set_filter_attack(value),
            Param::FilterDecay => vm.set_filter_decay(value),
            Param::FilterSustain => vm.set_filter_sustain(value),
            Param::FilterRelease => vm.set_filter_release(value),
            Param::VelAmp => vm.set_vel_amp(value),
            Param::VelFilter => vm.set_vel_filter(value),
            Param::VelEnv => vm.set_vel_env(value),
            Param::ReverbDecay => vm.set_reverb_decay(value),
            Param::ReverbWet => vm.set_reverb_wet(value),
            Param::ReverbTone => vm.set_reverb_tone(value),
            Param::ReverbPre => vm.set_reverb_pre(value),
            Param::ReverbLowcut => vm.set_reverb_lowcut(value),
            Param::EchoWet => vm.set_echo(value),
            Param::EchoTime => vm.set_echo_time(value),
            Param::EchoBeats => vm.set_echo_beats(value),
            Param::EchoFeedback => vm.set_echo_feedback(value),
            Param::EchoTone => vm.set_echo_tone(value),
            Param::EchoPingPong => vm.set_echo_pingpong(value),
            Param::Unison => vm.set_unison(value),
            Param::UnisonDetune => vm.set_unison_detune(value),
            Param::Spread => vm.set_spread(value),
            Param::SpreadMode => vm.set_spread_mode(value),
            Param::SpreadCard => vm.set_spread_card(value),
            Param::ChorusModeSel => vm.set_chorus_mode(ChorusMode::of(value)),
            Param::ChorusRate => vm.set_chorus_rate(value),
            Param::ChorusDepth => vm.set_chorus_depth(value),
            Param::ChorusHiss => vm.set_chorus_hiss(value),
            Param::TapeWow => vm.set_tape_wow(value),
            Param::TapeFlutter => vm.set_tape_flutter(value),
            Param::TapeDrive => vm.set_tape_drive(value),
            Param::TapeAge => vm.set_tape_age(value),
            Param::TapeAzimuth => vm.set_tape_azimuth(value),
            Param::CompIn => vm.set_comp_in(value),
            Param::CompThreshold => vm.set_comp_threshold(value),
            Param::CompRatio => vm.set_comp_ratio(value),
            Param::CompAttack => vm.set_comp_attack(value),
            Param::CompRelease => vm.set_comp_release(value),
            Param::CompMakeup => vm.set_comp_makeup(value),
            Param::CompMix => vm.set_comp_mix(value),
            Param::CompScHpf => vm.set_comp_sc_hpf(value),
            Param::BdLevel
            | Param::BdTune
            | Param::BdAttack
            | Param::BdDecay
            | Param::BdSweep
            | Param::BdSweepTime
            | Param::BdSweepCurve
            | Param::BdDrive
            | Param::SdLevel
            | Param::SdTune
            | Param::SdTone
            | Param::SdSnappy
            | Param::SdDecay
            | Param::RsLevel
            | Param::RsTune
            | Param::CpLevel
            | Param::CpDecay
            | Param::HhLevel
            | Param::HhTune
            | Param::HhMetal
            | Param::ChDecay
            | Param::OhDecay
            | Param::TomLevel
            | Param::TomDecay
            | Param::LowTomTune
            | Param::MidTomTune
            | Param::HighTomTune
            | Param::CrashLevel
            | Param::CrashTune
            | Param::CrashDecay
            | Param::RideLevel
            | Param::RideTune
            | Param::RideDecay
            | Param::DrumDrive
            | Param::DrumTone
            | Param::DrumKit
            | Param::BreakRoom
            | Param::BreakDust
            | Param::Drum909 => vm.set_drum_knob(self, value),
            Param::DrumKeys => vm.set_drum_keys(value),
            Param::VoxLevel => vm.set_vox_level(value),
            Param::VoxDry => vm.set_vox_dry(value),
            Param::VoxBreath => vm.set_vox_breath(value),
            Param::VoxClarity => vm.set_vox_clarity(value),
            Param::VoxVibrato => vm.set_vox_vibrato(value),
            Param::VoxModeSel => vm.set_vox_mode(value),
            Param::VoxIntonation => vm.set_vox_intonation(value),
            Param::VoxFormant => vm.set_vox_formant(value),
            // Un-addressed sampler automation reaches every slot (the
            // per-track path routes by channel before it gets here)
            Param::SmpPitch
            | Param::SmpStart
            | Param::SmpGain
            | Param::SmpPan
            | Param::SmpAttack
            | Param::SmpRelease
            | Param::SmpCutoff
            | Param::SmpRes
            | Param::SmpFormant
            | Param::SmpFormantKeep => vm.set_sampler_all(self, value),
            Param::PitchEnv
            | Param::PitchEnvTime
            | Param::PitchEnvCurve
            | Param::KeySync
            | Param::ShaperDrive
            | Param::ShaperModeSel
            | Param::Supersaw
            | Param::Osc1Level
            | Param::SupersawDetune
            | Param::SupersawMix
            | Param::NoiseOsc
            | Param::NoiseCutoff
            | Param::NoiseRes
            | Param::NoiseModeSel
            | Param::BendCurve => vm.set_source_param(self, value),
            Param::Macro1
            | Param::Macro2
            | Param::Macro3
            | Param::Macro4
            | Param::Macro5
            | Param::Macro6
            | Param::Macro7
            | Param::Macro8 => {} // (taken above)
            // Un-addressed, an instrument knob turns every instrument
            // that has it (a track prefix routes by channel first)
            Param::StrExcite
            | Param::StrDecay
            | Param::StrDamp
            | Param::StrStiff
            | Param::StrPos
            | Param::StrHard
            | Param::StrPressure
            | Param::StrMute
            | Param::ModalExcite
            | Param::ModalDecay
            | Param::ModalDamp
            | Param::ModalStretch
            | Param::ModalBright
            | Param::ModalSpread
            | Param::ModalModes
            | Param::ModalHard
            | Param::ModalBurst
            | Param::ModalMute
            | Param::ModalSeed
            | Param::ModalDiffuse
            | Param::ExciteGain
            | Param::AddPartials
            | Param::AddTilt
            | Param::AddOdd
            | Param::AddStretch
            | Param::AddSpread
            | Param::AddCombDepth
            | Param::AddCombFreq
            | Param::AddCombPhase
            | Param::AddWidth
            | Param::GrlOpen
            | Param::GrlRough
            | Param::GrlFold
            | Param::GrlSize
            | Param::GrlBreath
            | Param::GrlPath
            | Param::GrlWalk
            | Param::GtrPos
            | Param::GtrFinger
            | Param::GtrEdge
            | Param::GtrPalm
            | Param::GtrAction
            | Param::GtrStrum
            | Param::GtrHuman
            | Param::GtrVibRate
            | Param::GtrAngle
            | Param::GtrLoss
            | Param::GtrPush
            | Param::GtrSlide
            | Param::GtrSqueak
            | Param::VlnBow
            | Param::VlnForce
            | Param::VlnPos
            | Param::VlnVib
            | Param::VlnVibRate
            | Param::VlnMute
            | Param::VlnLoss
            | Param::VlnHuman
            | Param::PnoTone
            | Param::PnoLid
            | Param::PnoDetune
            | Param::PnoPedal
            | Param::PnoCorda
            | Param::PnoRes
            | Param::PnoNoise
            | Param::PnoWidth
            | Param::PnoMic
            | Param::PnoDecay
            | Param::PnoStretch
            | Param::VlnDyn
            | Param::VlnPort
            | Param::PltExcite
            | Param::PltX
            | Param::PltY
            | Param::PltHard
            | Param::PltForce
            | Param::PltSpeed
            | Param::PltMode
            | Param::PltTune
            | Param::PltAim
            | Param::PltTouch
            | Param::PltTouchX
            | Param::PltTouchY
            | Param::PltHold
            | Param::PltDecay
            | Param::PltDamp
            | Param::PltBloom
            | Param::PltBright
            | Param::PltSpread
            | Param::PltSplit
            | Param::PltMute => vm.set_instrument_all(self, value),
            // (one track's own: there is none for all of them)
            Param::Knob(_) => {}
        }
    }

    /// Whether this knob is part of a voice's patch.
    pub(crate) fn is_voice(self) -> bool {
        self.apply_to_params(&mut ParamValues::default(), self.range().0)
    }

    /// Whether automation addressed to one track's channel lands on that
    /// track alone. Voice-level controls live in the channel's snapshot
    /// and strip controls on its desk strip; the tape deck's transport
    /// routes to its slot, and the 909 board and the voice box are whole
    /// instruments owned by their one track. Everything else -- the
    /// shared noise generator, the reverb, spring, chorus and tape, the
    /// master volume, the performance controllers -- is one circuit under
    /// every track, and `set_channel_param` hands it to the global path,
    /// so `automate buzz.noise` used to noise up the whole mix.
    pub(crate) fn reaches_track(self, channel: u16) -> bool {
        use Param as P;
        let glitch = matches!(
            self,
            P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve
        );
        // `bus mix` rides the finished mix: its fader, EQ, duck, shaper and
        // the bus glitch; a group bus is a strip and nothing else
        if channel == crate::voice_manager::MIX_CHANNEL {
            return glitch
                || crate::inserts::EqKnob::of_param(self).is_some()
                || matches!(
                    self,
                    P::TrackGain
                        | P::DuckAmount
                        | P::DuckRelease
                        | P::DuckAttack
                        | P::DuckHold
                        | P::DuckLevel
                        | P::ShapeDepth
                        | P::ShapeSmooth
                );
        }
        if crate::voice_manager::bus_for_channel(channel).is_some() {
            return glitch || self.is_strip() || self.is_strip_comp_knob();
        }
        if self.is_voice() {
            return true;
        }
        if self.is_strip() || self.is_strip_comp_knob() || self.is_strip_insert() {
            return true;
        }
        match self {
            P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve => true,
            P::SmpPitch
            | P::SmpStart
            | P::SmpGain
            | P::SmpPan
            | P::SmpAttack
            | P::SmpRelease
            | P::SmpCutoff
            | P::SmpRes
            | P::SmpFormant
            | P::SmpFormantKeep => crate::sampler::slot_for_channel(channel).is_some(),
            P::BdLevel
            | P::BdTune
            | P::BdAttack
            | P::BdDecay
            | P::BdSweep
            | P::BdSweepTime
            | P::BdSweepCurve
            | P::BdDrive
            | P::SdLevel
            | P::SdTune
            | P::SdTone
            | P::SdSnappy
            | P::SdDecay
            | P::RsLevel
            | P::RsTune
            | P::CpLevel
            | P::CpDecay
            | P::HhLevel
            | P::HhTune
            | P::HhMetal
            | P::ChDecay
            | P::OhDecay
            | P::TomLevel
            | P::TomDecay
            | P::LowTomTune
            | P::MidTomTune
            | P::HighTomTune
            | P::CrashLevel
            | P::CrashTune
            | P::CrashDecay
            | P::RideLevel
            | P::RideTune
            | P::RideDecay
            | P::DrumDrive
            | P::DrumTone
            | P::DrumKit
            | P::BreakRoom
            | P::BreakDust
            | P::Drum909 => crate::drums::kit_for_channel(channel).is_some(),
            P::VoxLevel
            | P::VoxDry
            | P::VoxBreath
            | P::VoxClarity
            | P::VoxVibrato
            | P::VoxModeSel
            | P::VoxIntonation
            | P::VoxFormant => channel == crate::vox::VOX_CHANNEL,
            _ if crate::physical::is_instrument_param(self) => {
                crate::physical::instrument_for_channel(channel).is_some()
            }
            _ => false,
        }
    }

    /// A control on a track's own mixer strip (voice_manager::ChannelMix):
    /// a track-line option (`gain=0.8`) and a scoped lane
    /// (`automate lead.gain`). Unscoped, it turns the panel channel's strip.
    pub(crate) fn is_strip(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::TrackGain
                | P::TrackPan
                | P::TrackStereo
                | P::StereoFrom
                | P::MonoBelow
                | P::ReverbSend
                | P::SpringSend
                | P::ChorusSend
                | P::EchoSend
                | P::GranSend
                | P::DuckAmount
                | P::DuckRelease
                | P::DuckAttack
                | P::DuckHold
                | P::DuckLevel
                | P::TrackComp
                | P::ShapeDepth
                | P::ShapeSmooth
                | P::Dist
                | P::DistMode
                | P::DistMix
                | P::Ott
                | P::DeEss
                | P::EqLow
                | P::EqLowFreq
                | P::EqMid
                | P::EqMidFreq
                | P::EqMidQ
                | P::EqHigh
                | P::EqHighFreq
                | P::FltMode
                | P::FltCutoff
                | P::FltQ
                | P::FltDrive
                | P::FltMix
                | P::TrackWow
                | P::TrackFlutter
                | P::TrackAge
                | P::TrackHiss
                | P::XFm
                | P::XFilterFm
                | P::XRing
                | P::Feed
                | P::FeedTime
                | P::FeedTone
                | P::FeedLimit
        )
    }

    /// The granular engine's knobs (granular.rs).
    pub(crate) fn is_granular(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::Gran
                | P::GranSize
                | P::GranDensity
                | P::GranPos
                | P::GranSpray
                | P::GranPitch
                | P::GranPitchScatter
                | P::GranPanScatter
                | P::GranReverse
                | P::GranFreeze
                | P::GranJitter
        )
    }

    /// An insert a track's strip builds when a song first touches it (or
    /// that sits across the mix bus, unscoped): a track-line option
    /// (`gran=0.5`) and a scoped lane (`automate pad.gran`) alike.
    pub(crate) fn is_strip_insert(self) -> bool {
        self.is_granular() || self.is_spectral() || self.is_binaural() || self.is_body()
    }

    /// Whatever a track's own strip keeps, behind the instrument: scoped to a
    /// track, none of these reaches what the track plays.
    pub(crate) fn is_on_the_strip(self) -> bool {
        self.is_glitch() || self.is_strip() || self.is_strip_insert() || self.is_strip_comp_knob()
    }

    /// The glitch inserts' controls (glitch.rs): on a track's strip, or unscoped on the bus.
    pub(crate) fn is_glitch(self) -> bool {
        use Param as P;
        matches!(self, P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve)
    }

    /// A body's controls (body.rs): on a track with `body=`, or unscoped
    /// on the bus's `body` line.
    pub(crate) fn is_body(self) -> bool {
        matches!(self, Param::BodyMix | Param::BodyMorph)
    }

    /// The binaural placement's controls (binaural.rs): one track's own.
    pub(crate) fn is_binaural(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::Azimuth
                | P::Elevation
                | P::Distance
                | P::Orbit
                | P::PosX
                | P::PosY
                | P::PosZ
                | P::Doppler
        )
    }

    /// The spectral inserts' knobs (spectral_fx.rs).
    pub(crate) fn is_spectral(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::SpecFreeze
                | P::SpecBlur
                | P::SpecShift
                | P::SpecPitch
                | P::SpecMorph
                | P::SpecGate
                | P::SpecTilt
                | P::SpecMix
        )
    }

    /// The bus compressor's knobs. Unscoped they turn the mix-bus
    /// compressor; scoped to a track (`automate drums.comp_ratio`, or
    /// `comp_ratio=` on its track line) they turn that track's strip
    /// compressor, the one `comp=` puts in.
    pub(crate) fn is_strip_comp_knob(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::CompThreshold
                | P::CompRatio
                | P::CompAttack
                | P::CompRelease
                | P::CompMakeup
                | P::CompMix
                | P::CompScHpf
        )
    }

    /// The values the engine takes for this parameter: the table range,
    /// except where an engine-safety limit is deliberately wider (see
    /// `clamp`). The song parser clamps to this and warns when it must.
    pub fn accepts(self) -> (f32, f32) {
        match self {
            Param::Detune => (0.0, 50.0),
            Param::Glide => (0.0, 5.0),
            Param::PitchBendSemis => (-24.0, 24.0),
            _ => {
                let (lo, hi, _) = self.range();
                (lo, hi)
            }
        }
    }

    /// Write a VOICE-LEVEL parameter into a snapshot (per-track patches).
    /// Returns false for master effects, noise, volume and performance
    /// controllers. Oscillator/filter/envelope controls and the track's
    /// own LFO live in this snapshot.
    pub(crate) fn apply_to_params(self, p: &mut ParamValues, value: f32) -> bool {
        match self {
            Param::WaveformSel => {
                // Same macro semantics as the live panel: `waveform` sets
                // all three oscillators; per-osc lines override after it
                let w = waveform_from_value(value);
                p.waveform = w;
                p.osc2_wave = w;
                p.osc3_wave = w;
            }
            Param::Detune => p.detune = value,
            Param::Cutoff => p.cutoff = value,
            Param::Resonance => p.resonance = value,
            Param::Drive => p.drive = value,
            Param::Saturation => p.saturation = value,
            Param::Attack => p.attack = value,
            Param::Decay => p.decay = value,
            Param::Sustain => p.sustain = value,
            Param::Release => p.release = value,
            Param::HpfCutoff => p.hpf_cutoff = value,
            Param::Glide => p.glide = value.clamp(0.0, 5.0),
            Param::PitchShift => p.pitch_shift = self.clamp(value),
            Param::SubLevel => p.sub = value,
            Param::Osc2Wave => p.osc2_wave = waveform_from_value(value),
            Param::Osc2Pitch => p.osc2_pitch = value,
            Param::Osc2Level => p.osc2_level = value,
            Param::Osc3Wave => p.osc3_wave = waveform_from_value(value),
            Param::Osc3Pitch => p.osc3_pitch = value,
            Param::Osc3Level => p.osc3_level = value,
            Param::CircuitSel => p.circuit = crate::oscillator::CircuitModel::from_value(value),
            Param::KeyTrack => p.key_track = value,
            Param::OscFm => p.osc_fm = value,
            Param::SyncSel => p.sync = value.round() as i32 >= 1,
            Param::RingAmount => p.ring = value,
            Param::PulseWidth => p.pulse_width = value.clamp(0.05, 0.95),
            Param::MixSaw => p.mix_saw = value.clamp(0.0, 1.0),
            Param::MixPulse => p.mix_pulse = value.clamp(0.0, 1.0),
            Param::MixTri => p.mix_tri = value.clamp(0.0, 1.0),
            Param::MixSine => p.mix_sine = value.clamp(0.0, 1.0),
            Param::LfoRate => p.lfo_rate = value,
            Param::LfoShape => p.lfo_shape = value,
            Param::LfoPitch => p.lfo_pitch = value,
            Param::LfoFilter => p.lfo_filter = value,
            Param::LfoPwm => p.lfo_pwm = value,
            Param::LfoPerBeat => p.lfo_per_beat = self.clamp(value),
            Param::FilterEnvAmount => p.filter_env_amount = value,
            Param::FilterAttack => p.filter_attack = value,
            Param::FilterDecay => p.filter_decay = value,
            Param::FilterSustain => p.filter_sustain = value,
            Param::FilterRelease => p.filter_release = value,
            Param::VelAmp => p.vel_amp = value,
            Param::VelFilter => p.vel_filter = value,
            Param::VelEnv => p.vel_env = self.clamp(value),
            // Mono is voice-level: it is how THIS track's notes claim cards
            Param::MonoSel => p.mono = value.round() as i32 >= 1,
            // Unison is voice-level: it decides how many cards THIS track's
            // notes claim, so it must live in the per-channel snapshot, not
            // the shared bus.
            Param::Unison => p.unison = value,
            Param::UnisonDetune => p.unison_detune = value,
            // Spread is voice-level too: where THIS track's notes sit
            Param::Spread => p.spread = value,
            Param::SpreadMode => p.spread_mode = self.clamp(value).round(),
            Param::SpreadCard => p.spread_card = self.clamp(value).round(),
            // The kick-bass, wall and riser controls are the card's own
            Param::PitchEnv => p.pitch_env = self.clamp(value),
            Param::PitchEnvTime => p.pitch_env_time = self.clamp(value),
            Param::PitchEnvCurve => p.pitch_env_curve = self.clamp(value),
            Param::KeySync => p.key_sync = self.clamp(value).round(),
            Param::ShaperDrive => p.shaper = self.clamp(value),
            Param::ShaperModeSel => p.shaper_mode = self.clamp(value).round(),
            Param::Supersaw => p.supersaw = self.clamp(value),
            Param::Osc1Level => p.osc1_level = self.clamp(value),
            Param::SupersawDetune => p.supersaw_detune = self.clamp(value),
            Param::SupersawMix => p.supersaw_mix = self.clamp(value),
            Param::NoiseOsc => p.noise_osc = self.clamp(value),
            Param::NoiseCutoff => p.noise_cutoff = self.clamp(value),
            Param::NoiseRes => p.noise_res = self.clamp(value),
            Param::NoiseModeSel => p.noise_mode = self.clamp(value).round(),
            Param::BendCurve => p.bend_curve = self.clamp(value),
            _ => match self.macro_slot() {
                Some(i) => p.macros[i] = self.clamp(value),
                None => return false,
            },
        }
        true
    }
}

/// Every number in song and patch text must be finite. Rust's float
/// parser also accepts `nan`, `inf` and `infinity`, and those sail past the
/// range checks (every comparison with NaN is false; `clamp` passes NaN
/// through): `C4:inf` sized the tempo map past memory and panicked, `bpm
/// nan` timed every event at NaN, and a NaN cutoff poisons a recursive
/// filter for good.
pub(crate) trait ParseFinite {
    fn parse_finite<T: std::str::FromStr + Copy + Into<f64>>(&self) -> Result<T, ()>;
}

impl ParseFinite for str {
    fn parse_finite<T: std::str::FromStr + Copy + Into<f64>>(&self) -> Result<T, ()> {
        match self.parse::<T>() {
            Ok(v) if v.into().is_finite() => Ok(v),
            _ => Err(()),
        }
    }
}

/// Parse patch-file text (`param value` lines) into a parameter snapshot.
/// Bus-level lines are ignored — a channel patch describes a voice, not
/// the shared effects.
pub fn params_from_patch(text: &str) -> Result<ParamValues, String> {
    let mut p = ParamValues::neutral();
    p.wiring = crate::macros::Wiring::of_patch(text)?;
    for (param, value) in patch_lines(text)? {
        param.apply_to_params(&mut p, value);
    }
    Ok(p)
}

/// Every `name value` line of a patch, parsed and in file order — both
/// halves: the voice lines a snapshot keeps and the bus lines it does not.
pub(crate) fn patch_lines(text: &str) -> Result<Vec<(Param, f32)>, String> {
    let mut lines = Vec::new();
    let wiring = crate::macros::Wiring::of_patch(text)?;
    for (no, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if crate::macros::is_line(line) {
            lines.extend(wiring.settings(line));
            continue;
        }
        let mut it = line.split_whitespace();
        let name = it.next().unwrap();
        let value: f32 = it
            .next()
            .ok_or_else(|| format!("patch line {}: '{}' has no value", no + 1, name))?
            .parse_finite()
            .map_err(|_| format!("patch line {}: bad value for '{}'", no + 1, name))?;
        let param = Param::from_name(name)
            .ok_or_else(|| format!("patch line {}: unknown parameter '{}'", no + 1, name))?;
        lines.push((param, value));
    }
    Ok(lines)
}
