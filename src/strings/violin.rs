// src/strings/violin.rs
//
// Physically modelled acoustic violin (`track NAME violin`, or
// `violin=strad|guarneri|chamber`) built on the shared `src/strings/` library:
//   - 4 Thomastik Dominant 135 fretless modal strings (0=E5, 1=A4, 2=D4, 3=G3)
//   - Strictly passive StandingBridge (bridge-hill formant, soundpost asymmetry, mute)
//   - Orthotropic Stradivarius / Guarneri / Chamber AcousticBody with stereo mics
//   - Full bidirectional string <-> bridge <-> body sympathetic coupling
//   - Dual-mode expressive bow controller:
//       * Score-driven mode (automatic alternating down/up bow, smooth S-curve
//         attacks, 20 ms cosine bow-change turnarounds, seamless legato slurs)
//       * Direct bow-lane mode (whenever `vln_bow` is set/automated, `vln_bow`
//         drives signed m/s directly while score tokens drive fingers/slurs/gliss)

use super::bank::StringBank;
use super::body::{AcousticBody, BodySpec, MicArray};
use super::bridge::{BridgeCoupling, StandingBridge, StandingBridgeSpec};
use super::excite::{BowParams, Finger, Touch};
use super::string::ModalString;
use super::{violin_dominant_strings, HumanSeed, MicPattern, Mics, BODY_SIZE};
use crate::song::Param;
use std::f64::consts::PI;

/// Four strings on a violin: index 0 = string 1 (E5) .. index 3 = string 4 (G3).
pub const VIOLIN_STRINGS: usize = 4;

/// Standard violin vibrating scale length (nut to bridge), m.
pub const VIOLIN_SCALE: f64 = 0.328;

/// Standard tuning, string 1 (E5) first: `[E5, A4, D4, G3]`.
pub const STANDARD_TUNING: [f32; VIOLIN_STRINGS] = [76.0, 69.0, 62.0, 55.0];

/// Song look-ahead in seconds for violin events (0: events arrive on beat).
pub const LEAD_S: f64 = 0.0;

/// Volts on the Patina mixer bus per pascal of sound pressure at the mics (1 m):
/// calibrated so a mezzo-forte bowed violin (~0.012 Pa RMS) sits near PROGRAM_V (~0.25 V).
pub(crate) const VOLTS_PER_PA: f64 = 20.0;

/// Per-string Schelleng force multipliers for score-driven bowing (`0=E5..3=G3`),
/// proportional to wave impedance Z0 so every string speaks effortlessly at one `vln_force`.
const STRING_FORCE_SCALE: [f64; VIOLIN_STRINGS] = [0.84, 0.98, 1.15, 1.35];

/// Violin body/bridge presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VlnPreset {
    Strad,
    Guarneri,
    Chamber,
}

impl VlnPreset {
    pub const NAMES: &'static str = "strad guarneri chamber";

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "strad" | "stradivari" | "stradivarius" => Some(VlnPreset::Strad),
            "guarneri" | "delgesu" => Some(VlnPreset::Guarneri),
            "chamber" | "intimate" => Some(VlnPreset::Chamber),
            _ => None,
        }
    }

    pub fn body_spec(self) -> BodySpec<VIOLIN_STRINGS> {
        match self {
            VlnPreset::Strad => BodySpec::<VIOLIN_STRINGS>::violin_strad(),
            VlnPreset::Guarneri => BodySpec::<VIOLIN_STRINGS>::violin_guarneri(),
            VlnPreset::Chamber => BodySpec::<VIOLIN_STRINGS>::violin_chamber(),
        }
    }

    pub fn bridge_spec(self) -> StandingBridgeSpec {
        match self {
            VlnPreset::Strad => StandingBridgeSpec::violin_strad(),
            VlnPreset::Guarneri => StandingBridgeSpec::violin_guarneri(),
            VlnPreset::Chamber => StandingBridgeSpec::violin_chamber(),
        }
    }
}

/// Static specification for a `track NAME violin` instrument.
#[derive(Clone, Debug, PartialEq)]
pub struct ViolinSpec {
    pub preset: VlnPreset,
    /// Open string MIDI pitches, string 1 (E5) first.
    pub tuning: [f32; VIOLIN_STRINGS],
    /// Optional custom stereo microphone positions in the body frame, m.
    pub mics: Option<Mics>,
    /// Deterministic per-track humanization seed.
    pub human: HumanSeed,
    /// Schelleng body scale factor (`BODY_SIZE`, default 1.0).
    pub body_size: f64,
}

impl Default for ViolinSpec {
    fn default() -> Self {
        ViolinSpec {
            preset: VlnPreset::Strad,
            tuning: STANDARD_TUNING,
            mics: None,
            human: HumanSeed::default(),
            body_size: 1.0,
        }
    }
}

impl ViolinSpec {
    /// Validate custom microphone positions against this preset and body size.
    pub fn check_mics_sized(preset: VlnPreset, mics: &Mics, size: f64) -> Result<(), String> {
        if !(BODY_SIZE.0..=BODY_SIZE.1).contains(&size) {
            return Err(format!("body_size={size}: {}-{}", BODY_SIZE.0, BODY_SIZE.1));
        }
        let spec = preset.body_spec();
        let geo = spec.geo.scaled(size);
        let sources = geo.sources(spec.radiation);
        MicArray::new(&sources, *mics, [MicPattern::Omni; 2], 48_000.0).map(|_| ())
    }
}

/// Whether a `Param` knob belongs to a violin track.
pub fn is_violin_param(p: Param) -> bool {
    matches!(
        p,
        Param::VlnBow
            | Param::VlnForce
            | Param::VlnPos
            | Param::VlnVib
            | Param::VlnVibRate
            | Param::VlnMute
            | Param::VlnLoss
            | Param::VlnHuman
            | Param::VlnDyn
            | Param::VlnPort
    )
}

/// Live continuous control parameters for a violin track.
#[derive(Clone, Copy, Debug)]
pub struct VlnParams {
    /// Signed bow velocity in m/s (`-1.5..1.5`, + down-bow, - up-bow) when automated.
    pub bow: f32,
    /// Bow normal force in N (`0.0..4.0`, default 0.68).
    pub force: f32,
    /// Bow contact point `beta` from bridge (`0.02..0.35`, default 0.115).
    pub pos: f32,
    /// Vibrato depth in semitones (`0.0..1.5`, default 0.0).
    pub vib: f32,
    /// Vibrato rate in Hz (`1.0..12.0`, default 5.6).
    pub vib_rate: f32,
    /// Physical bridge mute (`0.0..1.0`, default 0.0).
    pub mute: f32,
    /// Extra high-frequency string damping (`0.0..1.0`, default 0.0).
    pub loss: f32,
    /// Organic human micro-variation (`0.0..2.0`, default 0.35).
    pub human: f32,
    /// How much the left hand slides between slurred notes (`0.0..1.0`).
    pub port: f32,
}

impl Default for VlnParams {
    fn default() -> Self {
        VlnParams {
            bow: 0.0,
            force: 0.68,
            pos: 0.115,
            vib: 0.0,
            vib_rate: 5.6,
            mute: 0.0,
            loss: 0.0,
            human: 0.35,
            port: 0.3,
        }
    }
}

/// One timed musical gesture on a violin track (`song.rs EventKind::Violin`).
/// `glide_secs` holds the end beat while parsing and is converted to seconds
/// once the tempo map is resolved (see `VlnEvent::span_mut`).
#[derive(Clone, Debug, PartialEq)]
pub enum VlnEvent {
    /// No-op (cancelled event).
    Nop,
    /// Move left-hand finger on string `s` (`0=E5..3=G3`).
    /// `stop`: `None` = open string, `Some(semis)` = stopped semitones above open.
    /// `glide_secs`: `> 0` performs continuous portamento from current pitch.
    /// `harmonic`: optional harmonic partial (`Some(2)` = octave, `Some(3)` = 12th, etc.).
    Finger {
        s: u8,
        stop: Option<f32>,
        glide_secs: f64,
        harmonic: Option<usize>,
    },
    /// Bow one or more strings.
    /// `dir`: `+1` down-bow, `-1` up-bow, `0` auto-alternate (or preserve direction on slur).
    /// `slur`: `true` keeps the current bow stroke unbroken (no bow-change turnaround).
    /// `spiccato`: `true` triggers a bouncing spiccato stroke.
    Bow {
        strings: [bool; VIOLIN_STRINGS],
        vel: f32,
        dir: i8,
        slur: bool,
        spiccato: bool,
        pos_override: Option<f32>,
        vib: Option<f32>,
    },
    /// Smoothly lift the bow off all strings (strings ring freely in sympathy).
    BowLift,
    /// Pizzicato pluck on string `s`.
    Pizz {
        s: u8,
        vel: f32,
        harmonic: Option<usize>,
    },
    /// Update vibrato depth on string `s` (`255` = all currently bowed strings).
    Vib {
        s: u8,
        depth: f32,
    },
    /// Damp string `s` (`255` = all strings) and lift bow.
    Damp {
        s: u8,
    },
    /// A hairpin over the note just begun (`secs`: an end beat while parsing).
    Swell {
        from: f32,
        to: f32,
        secs: f64,
    },
    /// A section's note or divisi chord (`players=N`, strings/section.rs):
    /// everything one score token says, since each player does it in their own time.
    Desks {
        notes: Vec<DeskNote>,
        /// The note's written length (an end beat while parsing).
        secs: f64,
        vel: f32,
        /// Where a hairpin (`@0.2>0.9`) ends.
        vel_to: Option<f32>,
        dir: i8,
        slur: bool,
        spiccato: bool,
        pizz: bool,
        pos: Option<f32>,
        vib: Option<f32>,
        harmonic: Option<usize>,
        /// Tremolo strokes per second.
        trem: Option<f32>,
    },
}

/// One pitch of a section's (divisi) note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeskNote {
    pub midi: f32,
    /// Portamento target.
    pub to: Option<f32>,
    /// Forced string (0 = highest).
    pub string: Option<u8>,
}

impl VlnEvent {
    /// Time span carried by this event (an end beat during parsing, seconds after).
    pub fn span_mut(&mut self) -> Option<&mut f64> {
        match self {
            VlnEvent::Finger { glide_secs, .. } if *glide_secs > 0.0 => Some(glide_secs),
            VlnEvent::Desks { secs, .. } | VlnEvent::Swell { secs, .. } => Some(secs),
            _ => None,
        }
    }
}

/// A peaking filter on the radiated sound: +17 dB around 7 kHz.
///
/// Not physics. Against the University of Iowa's anechoic violin (mf and ff, all
/// four strings), the bridge and corpus above come out right to 3 kHz and then
/// fall 13-17 dB short between 4.5 and 9 kHz (narrow enough to leave the bridge
/// hill at 2.5 kHz alone): the modelled bridge blocks the
/// force above its hill more steeply than a real one does. Raising the
/// corpus's conductance there by 20 dB recovers less than half of it, so the
/// difference is made up here and named for what it is.
struct Presence {
    /// Two peaking sections, `[b0, b1, b2, a1, a2]`: the lift, and -3 dB at
    /// 2.4 kHz so its skirt does not raise the bridge hill.
    c: [[f64; 5]; 2],
    z: [[[f64; 2]; 2]; 2],
}

impl Presence {
    fn new(sr: f64) -> Self {
        let peak = |hz: f64, q: f64, db: f64| {
            let amp = 10f64.powf(db / 40.0);
            let (s, c) = (std::f64::consts::TAU * hz.min(0.4 * sr) / sr).sin_cos();
            let al = s / (2.0 * q);
            let a0 = 1.0 + al / amp;
            [(1.0 + al * amp) / a0, -2.0 * c / a0, (1.0 - al * amp) / a0, -2.0 * c / a0, (1.0 - al / amp) / a0]
        };
        Presence {
            c: [peak(7000.0, 1.0, 17.0), peak(2400.0, 1.2, -3.0)],
            z: [[[0.0; 2]; 2]; 2],
        }
    }

    #[inline]
    fn run(&mut self, ch: usize, mut x: f64) -> f64 {
        for (c, z) in self.c.iter().zip(&mut self.z[ch]) {
            let y = c[0] * x + z[0];
            z[0] = c[1] * x - c[3] * y + z[1];
            z[1] = c[2] * x - c[4] * y;
            x = y;
        }
        x
    }
}

/// Physically modelled stereo violin instrument for Patina.
pub struct ViolinInstrument {
    presence: Presence,
    sr: f64,
    dt: f64,
    spec: ViolinSpec,
    p: VlnParams,
    bank: StringBank<VIOLIN_STRINGS>,

    /// True once `vln_bow` has been explicitly set or automated by the song.
    bow_automated: bool,
    /// Which strings the bow is currently aimed at.
    bow_strings: [bool; VIOLIN_STRINGS],
    /// Per-string smooth bow contact gain (0..1) for clickless string crossings & lifts.
    str_gain: [f64; VIOLIN_STRINGS],
    /// Current bow direction (+1.0 down, -1.0 up) in score-driven mode.
    bow_dir: f64,
    /// Score-driven target bow speed (signed m/s).
    target_vel: f64,
    /// Score-driven current note velocity (0..1) for dynamic force scaling.
    note_vel: f64,
    /// `vln_dyn` once a song has set it, smoothed.
    dynamic: Option<f64>,
    sm_dyn: f64,
    /// A hairpin: from, to, seconds in, seconds long.
    swell: Option<(f64, f64, f64, f64)>,
    /// The note's written velocity, before `vln_dyn` and hairpins.
    written: f64,
    fade: f64,
    /// Optional per-note contact point override (sul tasto / sul ponticello).
    note_pos: Option<f64>,
    /// Per-string note-level vibrato override (cleared when `vln_vib` automation moves).
    note_vib: [Option<f64>; VIOLIN_STRINGS],
    /// Whether score-driven bow is currently resting on the strings.
    score_bow_on: bool,
    /// Smooth overall bow attack/release envelope (0..1).
    bow_env: f64,
    /// Time since current stroke started, s (for subtle rosin-catch attack kiss).
    stroke_age: f64,
    /// Current smoothed signed bow velocity, m/s.
    cur_vel: f64,
    /// Bow-change turnaround state (cosine S-curve reversal through zero).
    turn_active: bool,
    turn_was_connected: bool,
    turn_t: f64,
    turn_dur: f64,
    turn_from_vel: f64,
    /// Smoothed continuous parameters (zero zipper noise on automation lanes).
    sm_bow: f64,
    sm_force: f64,
    sm_pos: f64,
    /// Spiccato active countdown per string (while > 0, spiccato env owns that string bow).
    spicc_rem: [u32; VIOLIN_STRINGS],
    /// Active MIDI-style keys per string (`note_on` / `note_off` fallback).
    keys: [Option<u8>; VIOLIN_STRINGS],
    /// Pending look-ahead events by sample index.
    pending: Vec<(u64, VlnEvent)>,
    /// Deterministic organic phase offsets for `vln_human` bow breathing.
    human_phase: f64,
    clock: u64,
    n: u32,
    quiet: u32,
    asleep: bool,
}

impl ViolinInstrument {
    pub fn new(spec: &ViolinSpec, sr: f32) -> Self {
        let sr_f = sr as f64;
        let phys = violin_dominant_strings();
        let track_seed = (spec.human.track as u32) ^ ((spec.human.track >> 32) as u32);

        let strings: [ModalString; VIOLIN_STRINGS] = std::array::from_fn(|i| {
            let mut s = ModalString::new_fretless(phys[i], VIOLIN_SCALE, spec.tuning[i], sr_f);
            let bow_seed = track_seed.wrapping_add(0x5808u32.wrapping_mul(i as u32 + 1));
            s.attach_bow(BowParams::default(), bow_seed);
            s.lift_bow();
            s
        });

        let body_spec = spec.preset.body_spec();
        let body = AcousticBody::new(
            &body_spec,
            sr_f,
            spec.body_size,
            spec.mics,
            [MicPattern::Omni; 2],
        );
        let bridge = BridgeCoupling::StandingBridge(StandingBridge::new(
            spec.preset.bridge_spec(),
            sr_f,
            spec.body_size,
        ));
        let bank = StringBank::new(strings, bridge, body);
        let p = VlnParams::default();
        let h_phase = ((spec.human.track.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as f64)
            / ((1u64 << 24) as f64)
            * std::f64::consts::TAU;

        ViolinInstrument {
            presence: Presence::new(sr_f),
            sr: sr_f,
            dt: 1.0 / sr_f,
            spec: spec.clone(),
            p,
            bank,
            bow_automated: false,
            bow_strings: [false; VIOLIN_STRINGS],
            str_gain: [0.0; VIOLIN_STRINGS],
            bow_dir: 1.0,
            target_vel: 0.0,
            note_vel: 0.75,
            dynamic: None,
            sm_dyn: 0.75,
            swell: None,
            written: 0.75,
            fade: 1.0,
            note_pos: None,
            note_vib: [None; VIOLIN_STRINGS],
            score_bow_on: false,
            bow_env: 0.0,
            stroke_age: 0.0,
            cur_vel: 0.0,
            turn_active: false,
            turn_was_connected: false,
            turn_t: 0.0,
            turn_dur: 0.028,
            turn_from_vel: 0.0,
            sm_bow: 0.0,
            sm_force: p.force as f64,
            sm_pos: p.pos as f64,
            spicc_rem: [0; VIOLIN_STRINGS],
            keys: [None; VIOLIN_STRINGS],
            pending: Vec::with_capacity(32),
            human_phase: h_phase,
            clock: 0,
            n: 0,
            quiet: 0,
            asleep: true,
        }
    }

    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        match param {
            Param::VlnBow => {
                self.p.bow = v;
                self.bow_automated = true;
                if v.abs() > 1e-4 {
                    self.wake();
                }
            }
            Param::VlnForce => {
                self.p.force = v;
                if self.bow_automated && v > 1e-4 && self.p.bow.abs() > 1e-4 {
                    self.wake();
                }
            }
            Param::VlnPos => {
                self.p.pos = v;
                self.note_pos = None;
            }
            Param::VlnVib => {
                self.p.vib = v;
                for nv in &mut self.note_vib {
                    *nv = None;
                }
                self.sync_vibrato();
            }
            Param::VlnVibRate => {
                self.p.vib_rate = v;
                self.sync_vibrato();
            }
            Param::VlnMute => {
                self.p.mute = v;
                if let BridgeCoupling::StandingBridge(sb) = &mut self.bank.bridge {
                    sb.set_mute(v as f64);
                }
            }
            Param::VlnLoss => {
                self.p.loss = v;
                for s in &mut self.bank.strings {
                    s.set_loss(v as f64);
                }
            }
            Param::VlnDyn => self.dynamic = Some(v as f64),
            Param::VlnPort => self.p.port = v,
            Param::VlnHuman => {
                self.p.human = v;
            }
            _ => return false,
        }
        true
    }

    /// Receive a timed event from `song.rs`.
    pub fn event_song(&mut self, ev: &VlnEvent, ahead: f64, _at: f64) {
        if matches!(ev, VlnEvent::Nop) {
            return;
        }
        self.wake();
        if ahead <= 0.5 / self.sr {
            self.apply(ev);
        } else {
            let due = self.clock + (ahead * self.sr).round() as u64;
            self.pending.push((due, ev.clone()));
        }
    }

    /// Apply a `VlnEvent` immediately.
    pub fn event(&mut self, ev: &VlnEvent) {
        if matches!(ev, VlnEvent::Nop) {
            return;
        }
        self.wake();
        self.apply(ev);
    }

    fn wake(&mut self) {
        self.asleep = false;
        self.quiet = 0;
    }

    fn sync_vibrato(&mut self) {
        let rate = self.p.vib_rate as f64;
        for s in 0..VIOLIN_STRINGS {
            let depth = self.note_vib[s].unwrap_or(self.p.vib as f64);
            self.bank.strings[s].set_vibrato(depth, rate);
        }
    }

    fn apply(&mut self, ev: &VlnEvent) {
        match ev {
            VlnEvent::Nop | VlnEvent::Desks { .. } => {}
            VlnEvent::Swell { from, to, secs } => self.swell = Some((*from as f64, *to as f64, 0.0, secs.max(1e-3))),
            VlnEvent::Finger { s, stop, glide_secs, harmonic } => {
                let si = *s as usize;
                if si >= VIOLIN_STRINGS {
                    return;
                }
                let st = &mut self.bank.strings[si];
                st.untouch(Touch::Mute);
                let target_semi = stop.map(|x| x as f64).unwrap_or(0.0).max(0.0);
                if *glide_secs > 1e-4 {
                    st.gliss_to(target_semi, *glide_secs);
                } else {
                    st.set_fretless_pos(target_semi);
                }
                if let Some(h) = *harmonic {
                    st.set_harmonic(h);
                } else {
                    st.clear_harmonic();
                }
            }
            VlnEvent::Bow { strings, vel, dir, slur, spiccato, pos_override, vib } => {
                self.bow_strings = *strings;
                self.written = *vel as f64;
                self.swell = None;
                self.note_vel = (self.written * self.dynamic.unwrap_or(0.75) / 0.75).clamp(0.05, 1.0);
                self.note_pos = pos_override.map(|p| p as f64);

                for s in 0..VIOLIN_STRINGS {
                    if strings[s] {
                        self.bank.strings[s].untouch(Touch::Mute);
                        if let Some(vd) = *vib {
                            self.note_vib[s] = Some(vd as f64);
                        } else if !*slur {
                            self.note_vib[s] = None;
                        }
                    }
                }
                self.sync_vibrato();

                if *spiccato {
                    let next_dir = match *dir {
                        d if d > 0 => 1.0,
                        d if d < 0 => -1.0,
                        _ => -self.bow_dir,
                    };
                    self.bow_dir = next_dir;
                    self.score_bow_on = false;
                    let vel_mps = next_dir * (0.14 + 0.28 * self.note_vel);
                    let beta = self.note_pos.unwrap_or(self.p.pos as f64).clamp(0.02, 0.35);
                    let dur = 0.055 + 0.030 * (1.0 - self.note_vel);
                    let active_n = strings.iter().filter(|&&b| b).count().max(1);
                    let ds_scale = if active_n > 1 { 0.75 } else { 1.0 };
                    for s in 0..VIOLIN_STRINGS {
                        if strings[s] {
                            let f_peak = (self.p.force as f64)
                                * STRING_FORCE_SCALE[s]
                                * ds_scale
                                * (0.85 + 0.65 * self.note_vel);
                            self.bank.strings[s].trigger_spiccato(vel_mps, f_peak, beta, dur);
                            self.spicc_rem[s] = ((dur + 0.015) * self.sr).round() as u32;
                            self.str_gain[s] = 0.0;
                        } else {
                            self.spicc_rem[s] = 0;
                        }
                    }
                    return;
                }

                for s in 0..VIOLIN_STRINGS {
                    if strings[s] {
                        self.spicc_rem[s] = 0;
                    }
                }

                if !self.bow_automated {
                    let vel_mag = 0.09 + 0.31 * self.note_vel;
                    if *slur && self.score_bow_on {
                        if *dir > 0 {
                            self.bow_dir = 1.0;
                        } else if *dir < 0 {
                            self.bow_dir = -1.0;
                        }
                        self.target_vel = self.bow_dir * vel_mag;
                    } else {
                        let was_bowing = self.score_bow_on && self.bow_env > 0.12;
                        let next_dir = match *dir {
                            d if d > 0 => 1.0,
                            d if d < 0 => -1.0,
                            _ => {
                                if was_bowing || self.stroke_age > 0.0 {
                                    -self.bow_dir
                                } else {
                                    1.0
                                }
                            }
                        };
                        self.bow_dir = next_dir;
                        self.target_vel = next_dir * vel_mag;
                        self.score_bow_on = true;
                        self.stroke_age = 0.0;
                        if was_bowing {
                            self.turn_active = true;
                            self.turn_was_connected = true;
                            self.turn_t = 0.0;
                            self.turn_dur = 0.018 + 0.008 * (1.0 - self.note_vel);
                            self.turn_from_vel = self.cur_vel;
                        } else {
                            self.turn_active = false;
                            self.turn_was_connected = false;
                            self.cur_vel = 0.0;
                        }
                    }
                } else {
                    self.score_bow_on = true;
                }
            }
            VlnEvent::BowLift => {
                self.score_bow_on = false;
                self.bow_strings = [false; VIOLIN_STRINGS];
                self.turn_active = false;
                self.turn_was_connected = false;
                self.note_pos = None;
            }
            VlnEvent::Pizz { s, vel, harmonic } => {
                let si = *s as usize;
                if si >= VIOLIN_STRINGS {
                    return;
                }
                self.bow_strings[si] = false;
                self.str_gain[si] = 0.0;
                self.spicc_rem[si] = 0;
                self.bank.strings[si].lift_bow();
                self.bank.strings[si].untouch(Touch::Mute);
                if let Some(h) = *harmonic {
                    self.bank.strings[si].set_harmonic(h);
                } else {
                    self.bank.strings[si].clear_harmonic();
                }
                let len = self.bank.strings[si].length();
                let x = (0.22 * len).clamp(0.02, 0.45 * len);
                let spec = Finger::pizzicato(x, (*vel as f64).clamp(0.05, 1.0), false);
                self.bank.strings[si].pluck(spec);
            }
            VlnEvent::Vib { s, depth } => {
                if *s == 255 {
                    for si in 0..VIOLIN_STRINGS {
                        if self.bow_strings[si] {
                            self.note_vib[si] = Some(*depth as f64);
                        }
                    }
                } else if (*s as usize) < VIOLIN_STRINGS {
                    self.note_vib[*s as usize] = Some(*depth as f64);
                }
                self.sync_vibrato();
            }
            VlnEvent::Damp { s } => {
                self.score_bow_on = false;
                self.turn_active = false;
                self.turn_was_connected = false;
                for si in 0..VIOLIN_STRINGS {
                    if *s == 255 || *s as usize == si {
                        self.bow_strings[si] = false;
                        self.str_gain[si] = 0.0;
                        self.spicc_rem[si] = 0;
                        self.bank.strings[si].lift_bow();
                        let x = 0.25 * self.bank.strings[si].length();
                        self.bank.strings[si].touch(Touch::Mute, x, 0.03, 3.0);
                    }
                }
            }
        }
    }

    // --- MIDI / plain-note fallback ---------------------------------------

    pub fn note_on(&mut self, key: u8, _hz: f64, vel: f32) {
        let mut best: Option<(i32, usize, f32)> = None;
        for s in 0..VIOLIN_STRINGS {
            let semi = key as f32 - self.spec.tuning[s];
            if !(0.0..=24.0).contains(&semi) {
                continue;
            }
            let busy = self.keys[s].is_some() as i32 * 100;
            let score = busy + semi.round() as i32;
            if best.map_or(true, |b| score < b.0) {
                best = Some((score, s, semi));
            }
        }
        let Some((_, s, semi)) = best else { return };
        self.keys[s] = Some(key);
        let mut strings = [false; VIOLIN_STRINGS];
        for i in 0..VIOLIN_STRINGS {
            if self.keys[i].is_some() {
                strings[i] = true;
            }
        }
        self.event(&VlnEvent::Finger {
            s: s as u8,
            stop: if semi > 1e-3 { Some(semi) } else { None },
            glide_secs: 0.0,
            harmonic: None,
        });
        self.event(&VlnEvent::Bow {
            strings,
            vel,
            dir: 0,
            slur: false,
            spiccato: false,
            pos_override: None,
            vib: None,
        });
    }

    pub fn note_off(&mut self, key: u8) {
        let mut any = false;
        let mut strings = [false; VIOLIN_STRINGS];
        for s in 0..VIOLIN_STRINGS {
            if self.keys[s] == Some(key) {
                self.keys[s] = None;
            }
            if self.keys[s].is_some() {
                strings[s] = true;
                any = true;
            }
        }
        if any {
            self.bow_strings = strings;
        } else {
            self.event(&VlnEvent::BowLift);
        }
    }

    /// The bow up, a finger on every string, and no stroke that is under way.
    pub fn stop(&mut self) {
        self.pending.retain(|e| !matches!(e.1, VlnEvent::Bow { .. } | VlnEvent::Pizz { .. }));
        self.keys = [None; VIOLIN_STRINGS];
        self.event(&VlnEvent::Damp { s: 255 });
    }

    pub fn bend_key(&mut self, key: u8, semitones: f32, seconds: f32) {
        for s in 0..VIOLIN_STRINGS {
            if self.keys[s] == Some(key) {
                let target = (key as f32 + semitones - self.spec.tuning[s]).max(0.0);
                self.event(&VlnEvent::Finger {
                    s: s as u8,
                    stop: Some(target),
                    glide_secs: seconds.max(0.0) as f64,
                    harmonic: None,
                });
            }
        }
    }

    pub fn is_silent(&self) -> bool {
        self.asleep
    }

    /// Render one stereo sample in volts.
    pub fn render(&mut self) -> (f32, f32) {
        if self.asleep {
            self.clock += 1;
            return (0.0, 0.0);
        }

        while let Some(i) = self.pending.iter().position(|e| e.0 <= self.clock) {
            let (_, ev) = self.pending.remove(i);
            self.apply(&ev);
        }
        self.clock += 1;

        let dt = self.dt;
        let shaped = self.dynamic.is_some() || self.swell.is_some();
        if shaped {
            // A dynamics lane or hairpin steers the stroke while it sounds: speed
            // and force through `note_vel`, the contact point below
            let want = self.dynamic.unwrap_or(0.75);
            self.sm_dyn += (1.0 - (-dt / 0.040).exp()) * (want - self.sm_dyn);
            let mut v = self.written;
            if let Some((from, to, t, dur)) = &mut self.swell {
                *t = (*t + dt).min(*dur);
                v = *from + (*to - *from) * *t / *dur;
            }
            let v = v * self.sm_dyn / 0.75;
            self.note_vel = v.clamp(0.02, 1.0);
            if self.score_bow_on && !self.bow_automated {
                self.target_vel = self.bow_dir * (0.03 + 0.37 * self.note_vel);
            }
            // under the softest stroke that speaks, fade to nothing
            let n = (v / 0.06).clamp(0.0, 1.0);
            self.fade = n * n * (3.0 - 2.0 * n);
        }
        let a_bow = 1.0 - (-dt / 0.008).exp();
        let a_force = 1.0 - (-dt / 0.006).exp();
        let a_pos = 1.0 - (-dt / 0.008).exp();
        self.sm_bow += a_bow * (self.p.bow as f64 - self.sm_bow);
        self.sm_force += a_force * (self.p.force as f64 - self.sm_force);
        let place = if shaped { (0.170 - 0.085 * self.note_vel) / 0.115 } else { 1.0 };
        let pos_target = self.note_pos.unwrap_or(self.p.pos as f64 * place).clamp(0.02, 0.35);
        self.sm_pos += a_pos * (pos_target - self.sm_pos);

        let t_now = self.clock as f64 * dt;
        let h_amt = (self.p.human as f64).clamp(0.0, 2.0);
        let h_vel = 1.0
            + h_amt
                * (0.024 * (2.0 * PI * 0.73 * t_now + self.human_phase).sin()
                    + 0.013 * (2.0 * PI * 1.91 * t_now + 1.7 * self.human_phase).sin());
        let h_frc = 1.0
            + h_amt
                * (0.032 * (2.0 * PI * 0.61 * t_now + 0.8 * self.human_phase).sin()
                    + 0.016 * (2.0 * PI * 1.47 * t_now + 2.3 * self.human_phase).sin());

        let (v_bow, f_mult) = if self.bow_automated {
            let on = self.bow_strings.iter().any(|&b| b) && self.sm_force > 0.004;
            let env_tau = if on { 0.010 } else { 0.016 };
            let target_env = if on { 1.0 } else { 0.0 };
            self.bow_env += (1.0 - (-dt / env_tau).exp()) * (target_env - self.bow_env);
            (self.sm_bow * h_vel, self.bow_env * h_frc)
        } else {
            let env_tau = 0.018;
            let target_env = if self.score_bow_on { 1.0 } else { 0.0 };
            self.bow_env += (1.0 - (-dt / env_tau).exp()) * (target_env - self.bow_env);

            let mut turn_dip = 1.0;
            if self.turn_active {
                self.turn_t += dt;
                let u = (self.turn_t / self.turn_dur).min(1.0);
                // Smoothly brake outgoing Helmholtz motion to rest under lightened contact,
                // then let the normal smooth vel_tau acceleration launch the new stroke.
                let brake = 0.5 + 0.5 * (PI * u).cos();
                self.cur_vel = self.turn_from_vel * brake;
                turn_dip = 1.0 - 0.15 * (PI * u).sin();
                if u >= 1.0 {
                    self.turn_active = false;
                    self.cur_vel = 0.0;
                }
            } else if self.score_bow_on {
                let vel_tau = 0.034 - 0.016 * self.note_vel;
                self.cur_vel += (1.0 - (-dt / vel_tau).exp()) * (self.target_vel - self.cur_vel);
            } else {
                self.cur_vel *= (-dt / 0.030).exp();
            }

            if self.score_bow_on {
                self.stroke_age += dt;
            }
            let catch_kiss = if self.score_bow_on && !self.turn_active && !self.turn_was_connected {
                1.0 + 0.10 * (-self.stroke_age / 0.020).exp()
            } else {
                1.0
            };
            let vel_dyn = 0.65 + 0.55 * self.note_vel;
            (self.cur_vel * h_vel, self.bow_env * turn_dip * catch_kiss * vel_dyn * h_frc)
        };

        let active_n = self.bow_strings.iter().filter(|&&b| b).count();
        let ds_scale = if active_n >= 2 { 0.74 } else { 1.0 };
        let a_str_on = 1.0 - (-dt / 0.012).exp();
        let a_str_off = 1.0 - (-dt / 0.014).exp();

        for s in 0..VIOLIN_STRINGS {
            if self.spicc_rem[s] > 0 {
                self.spicc_rem[s] -= 1;
                if self.spicc_rem[s] == 0 {
                    self.bank.strings[s].lift_bow();
                }
                continue;
            }
            let want = self.bow_strings[s] && (self.bow_automated || self.score_bow_on);
            if want {
                self.str_gain[s] += a_str_on * (1.0 - self.str_gain[s]);
            } else {
                self.str_gain[s] -= a_str_off * self.str_gain[s];
            }

            if self.str_gain[s] > 1e-4 && f_mult > 1e-4 && self.sm_force > 1e-4 {
                let (f_scale, v_scale) = if self.bow_automated {
                    (ds_scale, 1.0)
                } else {
                    // Schelleng (1973): F_max ~ 1/beta, F_min ~ 1/beta^2.
                    // Lighten bow force and gently brighten speed over the fingerboard
                    // (sul tasto) so Helmholtz motion stays H1-dominant instead of
                    // over-pressing into high-harmonic double-slip.
                    let beta_f = (0.115 / self.sm_pos).powf(1.45).clamp(0.36, 1.45);
                    let beta_v = (self.sm_pos / 0.115).powf(0.35).clamp(0.85, 1.26);
                    (STRING_FORCE_SCALE[s] * ds_scale * beta_f, beta_v)
                };
                let fb = self.sm_force * f_scale * f_mult * self.str_gain[s];
                let hw = (0.0044 * (self.sm_pos / 0.115).powf(0.95)).clamp(0.0026, 0.0080);
                self.bank.strings[s].set_bow_hair_width(hw);
                self.bank.strings[s].bow_control(v_bow * v_scale, fb, self.sm_pos);
            } else {
                self.str_gain[s] = 0.0;
                self.bank.strings[s].lift_bow();
            }
        }

        let (l, r) = self.bank.step();

        self.n = self.n.wrapping_add(1);
        if self.n % 256 == 0 {
            let bowing = self.score_bow_on
                || (self.bow_automated && self.p.bow.abs() > 1e-4 && self.p.force > 1e-4 && active_n > 0)
                || self.spicc_rem.iter().any(|&c| c > 0);
            let e = self.bank.total_energy();
            if !bowing && e < 1e-13 && self.pending.is_empty() && (l.abs() + r.abs()) < 1e-7 {
                self.quiet += 1;
                if self.quiet > 8 {
                    self.asleep = true;
                }
            } else {
                self.quiet = 0;
            }
        }

        let (l, r) = (self.presence.run(0, l), self.presence.run(1, r));
        let volts = VOLTS_PER_PA * self.fade;
        ((l * volts) as f32, (r * volts) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn violin_instrument_score_and_lane_modes_are_stable_and_musical() {
        let sr = 48_000.0;
        let spec = ViolinSpec {
            preset: VlnPreset::Strad,
            human: HumanSeed::for_track("vln"),
            ..ViolinSpec::default()
        };
        let mut v = ViolinInstrument::new(&spec, sr as f32);

        v.event(&VlnEvent::Finger { s: 2, stop: Some(3.0), glide_secs: 0.0, harmonic: None });
        v.event(&VlnEvent::Bow {
            strings: [false, false, true, false],
            vel: 0.78,
            dir: 1,
            slur: false,
            spiccato: false,
            pos_override: None,
            vib: Some(0.18),
        });

        let mut peak = 0.0f32;
        let mut energy = 0.0f64;
        let total = (2.2 * sr) as usize;
        for i in 0..total {
            if i == (0.55 * sr) as usize {
                v.event(&VlnEvent::Finger { s: 2, stop: Some(5.0), glide_secs: 0.0, harmonic: None });
                v.event(&VlnEvent::Bow {
                    strings: [false, false, true, false],
                    vel: 0.80,
                    dir: 0,
                    slur: true,
                    spiccato: false,
                    pos_override: None,
                    vib: Some(0.24),
                });
            }
            if i == (1.05 * sr) as usize {
                v.event(&VlnEvent::Finger { s: 2, stop: Some(7.0), glide_secs: 0.18, harmonic: None });
            }
            if i == (1.50 * sr) as usize {
                v.event(&VlnEvent::Bow {
                    strings: [false, false, true, false],
                    vel: 0.75,
                    dir: -1,
                    slur: false,
                    spiccato: false,
                    pos_override: None,
                    vib: Some(0.20),
                });
            }
            if i == (1.90 * sr) as usize {
                v.event(&VlnEvent::BowLift);
            }
            let (l, r) = v.render();
            assert!(l.is_finite() && r.is_finite(), "non-finite sample at {i}");
            peak = peak.max(l.abs().max(r.abs()));
            energy += (l as f64) * (l as f64) + (r as f64) * (r as f64);
        }
        let rms = (energy / (2.0 * total as f64)).sqrt();
        assert!(rms > 0.03 && peak < 4.0, "calibrated level expected: rms={rms:.4} peak={peak:.4}");
    }

    #[test]
    fn violin_lane_driven_bow_and_pizzicato_work() {
        let sr = 48_000.0;
        let mut v = ViolinInstrument::new(&ViolinSpec::default(), sr as f32);
        v.set_param(Param::VlnForce, 0.72);
        v.set_param(Param::VlnPos, 0.11);
        v.set_param(Param::VlnBow, 0.24);
        v.event(&VlnEvent::Finger { s: 1, stop: Some(2.0), glide_secs: 0.0, harmonic: None });
        v.event(&VlnEvent::Bow {
            strings: [false, true, false, false],
            vel: 0.8,
            dir: 1,
            slur: false,
            spiccato: false,
            pos_override: None,
            vib: None,
        });
        let mut bowed_sq = 0.0f64;
        for i in 0..(0.6 * sr) as usize {
            if i == (0.3 * sr) as usize {
                v.set_param(Param::VlnBow, -0.24);
                v.set_param(Param::VlnVib, 0.22);
            }
            let (l, r) = v.render();
            assert!(l.is_finite() && r.is_finite());
            bowed_sq += (l as f64).powi(2) + (r as f64).powi(2);
        }
        assert!(bowed_sq > 1.0, "lane-driven violin should sound cleanly");

        v.event(&VlnEvent::BowLift);
        v.set_param(Param::VlnBow, 0.0);
        v.event(&VlnEvent::Finger { s: 3, stop: Some(0.0), glide_secs: 0.0, harmonic: None });
        v.event(&VlnEvent::Pizz { s: 3, vel: 0.9, harmonic: None });
        let mut pizz_peak = 0.0f32;
        for _ in 0..(0.3 * sr) as usize {
            let (l, r) = v.render();
            assert!(l.is_finite() && r.is_finite());
            pizz_peak = pizz_peak.max(l.abs().max(r.abs()));
        }
        assert!(pizz_peak > 0.02, "pizzicato should sound cleanly, peak={pizz_peak}");
    }

    fn band_power(samples: &[f64], sr: f64, f_lo: f64, f_hi: f64) -> f64 {
        let n = samples.len();
        let k_lo = ((f_lo * n as f64 / sr).floor() as usize).max(1);
        let k_hi = ((f_hi * n as f64 / sr).ceil() as usize).min(n / 2);
        let mut total = 0.0f64;
        for k in k_lo..=k_hi {
            let w = std::f64::consts::TAU * k as f64 / n as f64;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in samples.iter().enumerate() {
                let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                let xw = x * win;
                let ph = w * i as f64;
                re += xw * ph.cos();
                im -= xw * ph.sin();
            }
            total += re * re + im * im;
        }
        total
    }

    #[test]
    fn violin_e5_bridge_hill_bow_transitions_and_timbre_are_balanced() {
        let sr = 48_000.0;
        // (a) E5 (659.25 Hz) on Strad: 1.85-3.1 kHz bridge hill must not overwhelm f0
        let mut v = ViolinInstrument::new(
            &ViolinSpec { preset: VlnPreset::Strad, human: HumanSeed::for_track("e5cal"), ..ViolinSpec::default() },
            sr as f32,
        );
        v.event(&VlnEvent::Finger { s: 0, stop: Some(0.0), glide_secs: 0.0, harmonic: None });
        v.event(&VlnEvent::Bow {
            strings: [true, false, false, false],
            vel: 0.74,
            dir: 1,
            slur: false,
            spiccato: false,
            pos_override: None,
            vib: None,
        });
        let mut buf = Vec::with_capacity(sr as usize);
        for i in 0..(1.1 * sr) as usize {
            let (l, r) = v.render();
            if i >= (0.45 * sr) as usize && i < (0.85 * sr) as usize {
                buf.push(0.5 * (l as f64 + r as f64));
            }
        }
        // Downsample 4x (12 kHz Nyquist=6 kHz) for fast exact DFT over 4800 samples
        let ds: Vec<f64> = buf.iter().step_by(4).copied().collect();
        let e_f0 = band_power(&ds, sr / 4.0, 580.0, 760.0);
        let e_bh = band_power(&ds, sr / 4.0, 1850.0, 3100.0);
        let ratio_db = 10.0 * ((e_bh + 1e-18) / (e_f0 + 1e-18)).log10();
        assert!(
            ratio_db < 1.5,
            "E5 bridge-hill (1.85-3.1kHz) should stay controlled relative to f0, got {ratio_db:+.1} dB"
        );

        // (b) Connected d->u bow turnaround on A4: no >3.5 dB post-reversal overshoot lump
        let mut v2 = ViolinInstrument::new(
            &ViolinSpec { preset: VlnPreset::Strad, human: HumanSeed::for_track("turn"), ..ViolinSpec::default() },
            sr as f32,
        );
        v2.event(&VlnEvent::Finger { s: 1, stop: Some(0.0), glide_secs: 0.0, harmonic: None });
        v2.event(&VlnEvent::Bow {
            strings: [false, true, false, false],
            vel: 0.74,
            dir: 1,
            slur: false,
            spiccato: false,
            pos_override: None,
            vib: None,
        });
        let n_turn = (0.70 * sr) as usize;
        let mut pre_sq = 0.0f64;
        let mut pre_n = 0usize;
        let mut post_sq = 0.0f64;
        let mut post_n = 0usize;
        for i in 0..(0.95 * sr) as usize {
            if i == n_turn {
                v2.event(&VlnEvent::Bow {
                    strings: [false, true, false, false],
                    vel: 0.74,
                    dir: -1,
                    slur: false,
                    spiccato: false,
                    pos_override: None,
                    vib: None,
                });
            }
            let (l, r) = v2.render();
            let m = 0.5 * (l as f64 + r as f64);
            if i >= n_turn - (0.08 * sr) as usize && i < n_turn - (0.01 * sr) as usize {
                pre_sq += m * m;
                pre_n += 1;
            }
            if i >= n_turn + (0.015 * sr) as usize && i < n_turn + (0.075 * sr) as usize {
                post_sq += m * m;
                post_n += 1;
            }
        }
        let pre_db = 10.0 * (pre_sq / pre_n as f64 + 1e-18).log10();
        let post_db = 10.0 * (post_sq / post_n as f64 + 1e-18).log10();
        assert!(
            post_db - pre_db < 3.5 && post_db - pre_db > -4.0,
            "bow turnaround must stay balanced without overshoot/dropout, got pre={pre_db:.1} dB post={post_db:.1} dB (diff={:+.1} dB)",
            post_db - pre_db,
        );

        // (c) Sul tasto (beta=0.22) must be darker than sul ponticello (beta=0.055) on A4
        let render_hf_ratio = |pos: f32| -> f64 {
            let mut vt = ViolinInstrument::new(
                &ViolinSpec { preset: VlnPreset::Strad, human: HumanSeed::for_track("tmb"), ..ViolinSpec::default() },
                sr as f32,
            );
            vt.event(&VlnEvent::Finger { s: 1, stop: Some(0.0), glide_secs: 0.0, harmonic: None });
            vt.event(&VlnEvent::Bow {
                strings: [false, true, false, false],
                vel: 0.72,
                dir: 1,
                slur: false,
                spiccato: false,
                pos_override: Some(pos),
                vib: None,
            });
            let mut seg = Vec::new();
            for i in 0..(0.85 * sr) as usize {
                let (l, r) = vt.render();
                if i >= (0.40 * sr) as usize && i < (0.70 * sr) as usize {
                    seg.push(0.5 * (l as f64 + r as f64));
                }
            }
            let ds: Vec<f64> = seg.iter().step_by(4).copied().collect();
            let lo = band_power(&ds, sr / 4.0, 380.0, 500.0);
            let hi = band_power(&ds, sr / 4.0, 1400.0, 4500.0);
            10.0 * ((hi + 1e-18) / (lo + 1e-18)).log10()
        };
        let tasto_db = render_hf_ratio(0.21);
        let pont_db = render_hf_ratio(0.055);
        assert!(
            tasto_db < pont_db - 2.0,
            "sul tasto ({tasto_db:+.1} dB) must be darker than sul ponticello ({pont_db:+.1} dB)"
        );
        // Verify sul tasto sustains H1-dominant Helmholtz (never collapses into H2 octave double-slip)
        for track in ["v", "tmb", "solo"] {
            let mut vt = ViolinInstrument::new(
                &ViolinSpec { preset: VlnPreset::Strad, human: HumanSeed::for_track(track), ..ViolinSpec::default() },
                sr as f32,
            );
            vt.event(&VlnEvent::Finger { s: 1, stop: Some(0.0), glide_secs: 0.0, harmonic: None });
            vt.event(&VlnEvent::Bow {
                strings: [false, true, false, false], vel: 0.72, dir: 1, slur: false, spiccato: false, pos_override: Some(0.21), vib: None,
            });
            let mut seg = Vec::new();
            for i in 0..(1.35 * sr) as usize {
                let (l, r) = vt.render();
                if i >= (0.80 * sr) as usize && i < (1.20 * sr) as usize {
                    seg.push(0.5 * (l as f64 + r as f64));
                }
            }
            let ds: Vec<f64> = seg.iter().step_by(4).copied().collect();
            let h1 = band_power(&ds, sr / 4.0, 410.0, 470.0);
            let h2 = band_power(&ds, sr / 4.0, 850.0, 910.0);
            let h1_re_h2 = 10.0 * ((h1 + 1e-18) / (h2 + 1e-18)).log10();
            assert!(
                h1_re_h2 > 2.0,
                "sul tasto ({track}) must remain H1-dominant, got H1-H2={h1_re_h2:+.1} dB"
            );
        }
    }
}
