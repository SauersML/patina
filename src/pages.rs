//! The front panel, page by page: where every control of `host_params` stands,
//! and the pictures between them. The app and the plugin show the same pages;
//! each lends them its parameters through `ParamHost`.
//!
//! Places are measured on a stage of `STAGE` points. A larger or smaller
//! window moves the places apart or together and scales what stands on them.

use egui::epaint::Mesh;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, Sense,
    Shape, Stroke, StrokeKind, UiBuilder, Vec2,
};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use crate::drums::{DrumMachine, DrumVoice, Kit};
use crate::host_params::{self, Display, ParamDef};
use crate::macros::{Wire, Wiring, MACROS};
use crate::oscillator::{CircuitModel, Oscillator, PROGRAM_V};
use crate::panel::{
    arc, contour, gr_meter, keys, knob, moved, ring, rotary_switch, wave_glyph, well, wheel_travel,
    Dial, Travel, BAR_DIAL, DULL, HERO_DIAL, INSET, LAMPLIGHT, LARGE_DIAL, MEDIUM_DIAL, PHOSPHOR,
    SMALL_DIAL, TOUCH, TOUCH_HI, TOUCH_INK, TOUCH_TXT, TXT, TXT_LOW, TXT_MID, WELL_LINE, WELL_TXT,
};
use crate::song::Param;
use crate::sources::{self, NoiseMode};
use crate::voice::{curve_power, touch};
use crate::voice_manager::{fan_position, stereo_position, turn_knob};
use crate::{filter, hpf, spectral};

/// What the panel needs from its host: parameter access by table index
/// (the index into `host_params::param_defs()`, which is also the AU
/// parameter ID), plus automation gesture brackets so hosts record touched
/// parameters correctly.
pub trait ParamHost: Send + Sync {
    fn get(&self, index: usize) -> f32;
    fn set(&self, index: usize, value: f32);
    fn begin_gesture(&self, index: usize);
    fn end_gesture(&self, index: usize);
    /// Where a double-click puts it, if that is not where Init has it.
    fn home(&self, _index: usize) -> Option<f32> {
        None
    }
    /// The macros of the sound that plays.
    fn wiring(&self) -> Wiring {
        Wiring::default()
    }
    /// Look whether another sound plays, for a host that isn't told: true if
    /// its macros are others now. A window on the screen asks a few times a
    /// second.
    fn look_again(&self) -> bool {
        false
    }
}

/// What the engine is doing, for a panel that can hear it.
pub struct Sound<'a> {
    pub scope: &'a [f32],
    pub sample_rate: f32,
    /// How hard each drum still rings: `VoiceManager::drum_activity`.
    pub drums: [f32; DrumVoice::COUNT],
    /// Where the needle of the gain-reduction meter is, dB.
    pub needle: f32,
}

/// The size the places are measured on.
pub const STAGE: Vec2 = vec2(1332.0, 676.0);

#[derive(Clone, Copy)]
enum Look {
    Knob(&'static Dial),
    /// The big ring round the glass.
    Ring,
    /// The four waves on keys, or named keys of this width.
    Waves,
    Keys(&'static [&'static str], f32),
    Switch,
}

/// A control: its id in `host_params`, the name on the panel, the middle of
/// its cap (keys: their upper left corner), and its look.
#[derive(Clone, Copy)]
struct Place(&'static str, &'static str, f32, f32, Look);

struct Page {
    name: &'static str,
    controls: &'static [Place],
    /// Headings, each over a line as wide as its group.
    groups: &'static [(&'static str, f32, f32, f32)],
}

const S: Look = Look::Knob(&SMALL_DIAL);
const M: Look = Look::Knob(&MEDIUM_DIAL);
const L: Look = Look::Knob(&LARGE_DIAL);
const HERO: Look = Look::Knob(&HERO_DIAL);

#[rustfmt::skip]
const PAGES: &[Page] = &[
    Page {
        name: "Synth",
        groups: &[("Blend", 0.0, 538.0, 312.0), ("Movement", 344.0, 538.0, 560.0), ("Unison", 936.0, 538.0, 396.0)],
        controls: &[
            Place("cutoff", "Cutoff", 666.0, 244.0, Look::Ring),
            Place("waveform", "", 7.0, 112.0, Look::Waves),
            Place("osc1_level", "Level", 216.0, 66.0, S),
            Place("pulse_width", "Width", 286.0, 66.0, S),
            Place("osc2_wave", "", 7.0, 278.0, Look::Waves),
            Place("osc2_level", "Level", 216.0, 232.0, S),
            Place("osc2_pitch", "Pitch", 286.0, 232.0, S),
            Place("detune", "Detune", 356.0, 232.0, S),
            Place("osc3_wave", "", 7.0, 444.0, Look::Waves),
            Place("osc3_level", "Level", 216.0, 398.0, S),
            Place("osc3_pitch", "Pitch", 286.0, 398.0, S),
            Place("resonance", "Resonance", 424.0, 444.0, L),
            Place("drive", "Drive", 516.0, 488.0, M),
            Place("hpf", "High-pass", 816.0, 488.0, M),
            Place("key_track", "Key track", 908.0, 444.0, L),
            Place("attack", "Attack", 990.0, 196.0, S),
            Place("decay", "Decay", 1064.0, 196.0, S),
            Place("sustain", "Sustain", 1138.0, 196.0, S),
            Place("release", "Release", 1212.0, 196.0, S),
            Place("glide", "Glide", 1286.0, 196.0, S),
            Place("filter_attack", "Attack", 990.0, 448.0, S),
            Place("filter_decay", "Decay", 1064.0, 448.0, S),
            Place("filter_sustain", "Sustain", 1138.0, 448.0, S),
            Place("filter_release", "Release", 1212.0, 448.0, S),
            Place("filter_env", "Amount", 1286.0, 448.0, S),
            Place("sub", "Sub", 44.0, 622.0, S),
            Place("noise", "Noise", 120.0, 622.0, S),
            Place("ring", "Ring", 196.0, 622.0, S),
            Place("osc_fm", "FM", 272.0, 622.0, S),
            Place("lfo_rate", "Rate", 500.0, 622.0, S),
            Place("lfo_per_beat", "Per beat", 574.0, 622.0, S),
            Place("lfo_shape", "Shape", 648.0, 622.0, S),
            Place("lfo_pitch", "Pitch", 722.0, 622.0, S),
            Place("lfo_filter", "Filter", 796.0, 622.0, S),
            Place("lfo_pwm", "Width", 870.0, 622.0, S),
            Place("unison", "Voices", 966.0, 622.0, S),
            Place("unison_detune", "Spread", 1038.0, 622.0, S),
            Place("spread", "Stereo", 1110.0, 622.0, S),
            Place("circuit", "", 1196.0, 568.0, Look::Keys(&["Moog", "ARP", "Digi"], 44.0)),
            Place("sync", "", 1196.0, 602.0, Look::Keys(&["Free", "Sync"], 66.0)),
            Place("mono", "", 1196.0, 636.0, Look::Keys(&["Poly", "Mono"], 66.0)),
        ],
    },
    Page {
        name: "Details",
        groups: &[
            ("Oscillator 1 as a mix", 0.0, 12.0, 640.0),
            ("Supersaw", 692.0, 12.0, 640.0),
            ("Noise oscillator", 0.0, 236.0, 640.0),
            ("Pitch envelope", 692.0, 236.0, 640.0),
            ("Touch", 0.0, 460.0, 640.0),
            ("Stereo and tone", 692.0, 460.0, 640.0),
        ],
        controls: &[
            Place("mix_saw", "Saw", 268.0, 122.0, M),
            Place("mix_pulse", "Pulse", 344.0, 122.0, M),
            Place("mix_tri", "Triangle", 420.0, 122.0, M),
            Place("mix_sine", "Sine", 496.0, 122.0, M),
            Place("key_sync", "Start", 544.0, 108.0, Look::Keys(&["Free", "Sync"], 46.0)),
            Place("supersaw", "Amount", 1005.0, 122.0, L),
            Place("supersaw_detune", "Detune", 1136.0, 122.0, L),
            Place("supersaw_mix", "Mix", 1267.0, 122.0, L),
            Place("noise_osc", "Level", 272.0, 346.0, M),
            Place("noise_cutoff", "Cutoff", 348.0, 346.0, M),
            Place("noise_res", "Resonance", 424.0, 346.0, M),
            Place("noise_mode", "Lets through", 484.0, 332.0, Look::Keys(&["Low", "Band", "High"], 50.0)),
            Place("pitch_env", "Amount", 1005.0, 346.0, L),
            Place("pitch_env_time", "Time", 1136.0, 346.0, L),
            Place("pitch_env_curve", "Curve", 1267.0, 346.0, L),
            Place("vel_amp", "Loudness", 313.0, 570.0, L),
            Place("vel_filter", "Filter", 444.0, 570.0, L),
            Place("vel_env", "Accent", 575.0, 570.0, L),
            Place("width", "Width", 1005.0, 570.0, L),
            Place("spread_mode", "Voices", 1090.0, 556.0, Look::Keys(&["Rotate", "Fan"], 66.0)),
            Place("saturation", "Saturation", 1284.0, 570.0, L),
        ],
    },
    Page {
        name: "Effects",
        groups: &[("Reverb", 0.0, 24.0, 640.0), ("Echo", 692.0, 24.0, 640.0), ("Chorus", 0.0, 420.0, 640.0), ("Drive and fuzz", 692.0, 420.0, 640.0)],
        controls: &[
            Place("reverb_wet", "Mix", 130.0, 210.0, HERO),
            Place("reverb_decay", "Decay", 320.0, 140.0, L),
            Place("reverb_pre", "Before it", 450.0, 140.0, L),
            Place("spring", "Spring", 580.0, 140.0, L),
            Place("reverb_tone", "Tone", 385.0, 290.0, L),
            Place("reverb_lowcut", "Low cut", 515.0, 290.0, L),
            Place("echo", "Mix", 822.0, 210.0, HERO),
            Place("echo_time", "Time", 980.0, 290.0, M),
            Place("echo_beats", "Sync", 1058.0, 290.0, Look::Switch),
            Place("echo_feedback", "Repeats", 1136.0, 290.0, M),
            Place("echo_tone", "Tone", 1214.0, 290.0, M),
            Place("echo_pingpong", "Ping-pong", 1292.0, 290.0, M),
            Place("chorus_mode", "", 30.0, 520.0, Look::Keys(&["Off", "I", "II", "III", "IV"], 40.0)),
            Place("chorus_rate", "Rate", 330.0, 540.0, L),
            Place("chorus_depth", "Depth", 450.0, 540.0, L),
            Place("chorus_hiss", "Hiss", 570.0, 540.0, L),
            Place("shaper", "Drive", 802.0, 540.0, L),
            Place("shaper_mode", "Curve", 880.0, 526.0, Look::Keys(&["Tanh", "Clip", "Fold"], 52.0)),
            Place("fuzz", "Fuzz", 1200.0, 540.0, L),
        ],
    },
    Page {
        name: "Drums",
        groups: &[
            ("Kick", 0.0, 12.0, 802.5),
            ("Snare", 830.5, 12.0, 501.5),
            ("Rim", 0.0, 234.0, 178.3),
            ("Clap", 206.3, 234.0, 178.3),
            ("Toms", 412.6, 234.0, 445.7),
            ("Hi-hat", 886.3, 234.0, 445.7),
            ("Crash", 0.0, 456.0, 276.0),
            ("Ride", 304.0, 456.0, 276.0),
            ("All drums", 608.0, 456.0, 724.0),
        ],
        controls: &[
            Place("bd_level", "Level", 50.2, 188.0, M),
            Place("bd_tune", "Tune", 150.5, 188.0, M),
            Place("bd_attack", "Attack", 250.8, 188.0, M),
            Place("bd_decay", "Decay", 351.1, 188.0, M),
            Place("bd_sweep", "Sweep", 451.4, 188.0, M),
            Place("bd_sweep_time", "Sweep time", 551.7, 188.0, M),
            Place("bd_sweep_curve", "Curve", 652.0, 188.0, M),
            Place("bd_drive", "Drive", 752.3, 188.0, M),
            Place("sd_level", "Level", 880.6, 188.0, M),
            Place("sd_tune", "Tune", 980.9, 188.0, M),
            Place("sd_tone", "Tone", 1081.2, 188.0, M),
            Place("sd_snappy", "Snappy", 1181.5, 188.0, M),
            Place("sd_decay", "Decay", 1281.8, 188.0, M),
            Place("rs_level", "Level", 44.6, 410.0, M),
            Place("rs_tune", "Tune", 133.7, 410.0, M),
            Place("cp_level", "Level", 250.9, 410.0, M),
            Place("cp_decay", "Decay", 340.0, 410.0, M),
            Place("tm_level", "Level", 457.1, 410.0, M),
            Place("tm_decay", "Decay", 546.3, 410.0, M),
            Place("lt_tune", "Low", 635.4, 410.0, M),
            Place("mt_tune", "Mid", 724.6, 410.0, M),
            Place("ht_tune", "High", 813.7, 410.0, M),
            Place("hh_level", "Level", 930.9, 410.0, M),
            Place("hh_tune", "Tune", 1020.0, 410.0, M),
            Place("hh_metal", "Metal", 1109.1, 410.0, M),
            Place("ch_decay", "Closed", 1198.3, 410.0, M),
            Place("oh_decay", "Open", 1287.4, 410.0, M),
            Place("cr_level", "Level", 46.0, 632.0, M),
            Place("cr_tune", "Tune", 138.0, 632.0, M),
            Place("cr_decay", "Decay", 230.0, 632.0, M),
            Place("rd_level", "Level", 350.0, 632.0, M),
            Place("rd_tune", "Tune", 442.0, 632.0, M),
            Place("rd_decay", "Decay", 534.0, 632.0, M),
            // (at the end of the heading's line)
            Place("dr_909", "", 1016.0, 458.0, Look::Keys(host_params::DRUM_909_NAMES, 104.0)),
            Place("dr_kit", "Kit", 626.0, 618.0, Look::Keys(&["909", "Break"], 60.0)),
            Place("dr_drive", "Drive", 815.0, 632.0, M),
            Place("dr_tone", "Tone", 909.0, 632.0, M),
            Place("br_room", "Room", 1003.0, 632.0, M),
            Place("br_dust", "Dust", 1097.0, 632.0, M),
            Place("dr_keys", "Keys play", 1176.0, 618.0, Look::Keys(&["Synth", "Drums"], 60.0)),
        ],
    },
    Page {
        name: "Mix",
        groups: &[("Bus compressor", 0.0, 254.0, 880.0), ("Out", 936.0, 254.0, 396.0), ("Tape", 0.0, 464.0, 880.0)],
        controls: &[
            Place("comp_in", "Compressor", 0.0, 346.0, Look::Keys(&["Out", "In"], 44.0)),
            Place("comp_threshold", "Threshold", 164.0, 360.0, M),
            Place("comp_ratio", "Ratio", 252.0, 360.0, Look::Switch),
            Place("comp_attack", "Attack", 340.0, 360.0, Look::Switch),
            Place("comp_release", "Release", 428.0, 360.0, Look::Switch),
            Place("comp_makeup", "Make-up", 516.0, 360.0, M),
            Place("comp_mix", "Mix", 604.0, 360.0, M),
            Place("comp_sc_hpf", "Deaf below", 692.0, 360.0, M),
            Place("volume", "Volume", 1134.0, 440.0, HERO),
            Place("tape_wow", "Wow", 88.0, 570.0, L),
            Place("tape_flutter", "Flutter", 264.0, 570.0, L),
            Place("tape_drive", "Drive", 440.0, 570.0, L),
            Place("tape_age", "Age", 616.0, 570.0, L),
            Place("tape_azimuth", "Azimuth", 792.0, 570.0, L),
        ],
    },
    // Last, because only a sound with macros has it. As many as it has share
    // the stage (`seat`); here stand all eight
    Page {
        name: "Play",
        groups: &[],
        controls: &[
            Place("macro1", "", 60.0, 94.75, L),
            Place("macro2", "", 740.0, 94.75, L),
            Place("macro3", "", 60.0, 267.25, L),
            Place("macro4", "", 740.0, 267.25, L),
            Place("macro5", "", 60.0, 439.75, L),
            Place("macro6", "", 740.0, 439.75, L),
            Place("macro7", "", 60.0, 612.25, L),
            Place("macro8", "", 740.0, 612.25, L),
        ],
    },
];

/// The part of the stage that the `i`th of `count` macros has: up to three
/// stand one below the other, more in two columns.
fn strip(i: usize, count: usize) -> Rect {
    const GAP: Vec2 = vec2(28.0, 14.0);
    let columns = if count > 3 { 2 } else { 1 };
    let cells = vec2(columns as f32, count.div_ceil(columns) as f32);
    let cell = (STAGE + GAP) / cells;
    let corner = vec2((i % columns) as f32, (i / columns) as f32) * cell;
    Rect::from_min_size(corner.to_pos2(), cell - GAP)
}

/// The knob of a macro that has `strip`: as large as fits under the heading.
fn seat(id: &'static str, strip: Rect) -> Place {
    let dial = match strip.height() > 215.0 {
        true => &HERO_DIAL,
        false => &LARGE_DIAL,
    };
    let x = strip.left() + dial.cell.x / 2.0 + 16.0;
    Place(id, "", x, strip.center().y + 15.5, Look::Knob(dial))
}

/// The stage as it stands in the window.
#[derive(Clone, Copy)]
struct Stage {
    rect: Rect,
    /// How large what stands on it is drawn.
    size: f32,
}

impl Stage {
    fn new(rect: Rect) -> Self {
        let fit = rect.size() / STAGE;
        // In steps, so that a window being resized does not need new pictures
        // of its caps for every frame
        let size = (fit.min_elem() * 32.0).floor() / 32.0;
        Self {
            rect,
            size: size.clamp(0.5, 2.0),
        }
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + vec2(x, y) / STAGE * self.rect.size()
    }

    /// A box whose corner moves with the stage and whose size only scales. One
    /// that ends at the stage's right edge stays there.
    fn boxed(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let mut corner = self.at(x, y);
        if x + w >= STAGE.x {
            corner.x = self.rect.right() - w * self.size;
        }
        Rect::from_min_size(corner, vec2(w, h) * self.size)
    }

    fn font(&self, points: f32) -> FontId {
        FontId::proportional((points * self.size).max(12.0))
    }
}

pub struct Panel {
    host: Arc<dyn ParamHost>,
    defs: Vec<ParamDef>,
    index_of: HashMap<&'static str, usize>,
    page: usize,
    /// Parameter currently inside a begin/end gesture bracket.
    active_gesture: Option<usize>,
    /// Whether the active parameter moved this frame.
    touched: bool,
    /// The Drums page's pictures.
    hits: [Hit; 9],
}

impl Panel {
    pub fn new(host: Arc<dyn ParamHost>) -> Self {
        let defs = host_params::param_defs();
        let index_of = defs.iter().enumerate().map(|(i, d)| (d.id(), i)).collect();
        Self {
            host,
            defs,
            index_of,
            page: 0,
            active_gesture: None,
            touched: false,
            hits: Default::default(),
        }
    }

    /// The pages' names, in order.
    pub fn pages() -> impl Iterator<Item = &'static str> {
        PAGES.iter().map(|page| page.name)
    }

    /// Is this the page that is open?
    pub fn shows(&self, page: &str) -> bool {
        self.here().get(self.page).unwrap_or(&PAGES[0]).name == page
    }

    pub fn open(&mut self, page: usize) {
        self.page = page.min(PAGES.len() - 1);
    }

    /// The macros that move something here, by their places in the sound's
    /// list. (In a sound that comes from a song, one may have moved only what
    /// the song's track had.)
    fn macros(&self) -> Vec<usize> {
        let wiring = self.host.wiring();
        let all = wiring.macros().enumerate();
        let some = all.filter(|(_, (param, ..))| wiring.moves(*param).next().is_some());
        some.map(|(slot, _)| slot).collect()
    }

    /// The pages that the sound has.
    fn here(&self) -> &'static [Page] {
        let bare = self.macros().is_empty();
        &PAGES[..PAGES.len() - bare as usize]
    }

    /// How many tabs there are.
    pub fn count(&self) -> usize {
        self.here().len()
    }

    /// The controls of a page, where they stand now.
    fn places(&self, page: &Page) -> Vec<Place> {
        if page.name != "Play" {
            return page.controls.to_vec();
        }
        let macros = self.macros();
        let place =
            |(i, &slot): (usize, &usize)| seat(page.controls[slot].0, strip(i, macros.len()));
        macros.iter().enumerate().map(place).collect()
    }

    fn get(&self, id: &str) -> f32 {
        self.host.get(self.index_of[id])
    }

    /// Set a parameter inside a gesture bracket.
    fn set(&mut self, id: &str, value: f32) {
        let index = self.index_of[id];
        if self.active_gesture != Some(index) {
            self.let_go();
            self.host.begin_gesture(index);
            self.active_gesture = Some(index);
        }
        self.touched = true;
        self.host.set(index, value);
    }

    /// End the gesture of a knob that is still in the hand: a host that
    /// records automation waits for that, also when the window goes first.
    pub fn let_go(&mut self) {
        if let Some(index) = self.active_gesture.take() {
            self.host.end_gesture(index);
        }
    }

    /// Where a control stands until a hand moves it, and where a double-click
    /// puts it back.
    fn home(&self, id: &str) -> f32 {
        let index = self.index_of[id];
        let def = &self.defs[index];
        let start = || {
            def.param().macro_slot()?;
            let wiring = self.host.wiring();
            let found = wiring.macros().find(|(param, ..)| *param == def.param());
            found.map(|(.., start)| start)
        };
        let home = self.host.home(index).or_else(start);
        home.unwrap_or_else(|| def.default_value())
    }

    /// How a knob's range is travelled, and where it stands: now, and at home.
    fn travel(&self, id: &str) -> (Travel, f32, f32) {
        let index = self.index_of[id];
        let ParamDef::Float(def) = &self.defs[index] else {
            unreachable!("{id} is a selector")
        };
        let travel = Travel {
            min: def.min,
            max: def.max,
            logarithmic: matches!(def.display, Display::Seconds | Display::Hertz),
        };
        let now = travel.of(self.host.get(index));
        (travel, now, travel.of(self.home(id)))
    }

    /// Does this control stand anywhere but at home?
    fn is_moved(&self, id: &str) -> bool {
        let index = self.index_of[id];
        match &self.defs[index] {
            ParamDef::Float(_) => {
                let (_, now, init) = self.travel(id);
                moved(now, init)
            }
            ParamDef::Choice(_) => self.position(id) != self.home(id).round() as usize,
        }
    }

    /// Which position a selector is in.
    fn position(&self, id: &str) -> usize {
        self.get(id).round().max(0.0) as usize
    }

    /// The drum kit whose turn the next hit is.
    fn kit(&self) -> Kit {
        Kit::ALL[self.position("dr_kit").min(1)]
    }

    fn circuit(&self) -> CircuitModel {
        CircuitModel::from_value(self.get("circuit"))
    }

    /// Draw the open page into `rect`.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect, sound: Option<&Sound>) {
        let stage = Stage::new(rect);
        // (another sound may have no macros)
        let page = self.here().get(self.page).unwrap_or(&PAGES[0]);
        for &(title, x, y, width) in page.groups {
            heading(ui.painter(), stage, title, x, y, width);
        }
        match page.name {
            "Synth" => {
                self.lens(ui, stage, sound);
                self.waves(ui, stage);
                let loudness = ["attack", "decay", "sustain", "release"];
                self.envelope(
                    ui,
                    stage.boxed(944.0, 12.0, 388.0, 136.0),
                    "Loudness",
                    loudness,
                );
                let filter = [
                    "filter_attack",
                    "filter_decay",
                    "filter_sustain",
                    "filter_release",
                ];
                self.envelope(
                    ui,
                    stage.boxed(944.0, 264.0, 388.0, 136.0),
                    "Filter",
                    filter,
                );
            }
            "Effects" => self.repeats(ui, stage),
            "Details" => self.details(ui.painter(), stage),
            "Drums" => self.drums(ui.painter(), stage, page, sound),
            "Mix" => {
                scope(ui.painter(), stage, sound);
                if let Some(sound) = sound {
                    let meter = stage.boxed(748.0, 331.0, 132.0, 58.0);
                    let on = self.position("comp_in") == 1;
                    gr_meter(ui.painter(), meter, sound.needle, on);
                }
            }
            "Play" => self.play(ui, stage),
            _ => {}
        }
        for place in self.places(page) {
            self.control(ui, stage, &place);
        }

        // Close the gesture bracket once the pointer lets go and nothing
        // moved this frame (scroll/double-click settle one frame later).
        if !self.touched && !ui.input(|i| i.pointer.any_down()) {
            self.let_go();
        }
        self.touched = false;
    }

    fn control(&mut self, ui: &mut egui::Ui, stage: Stage, place: &Place) {
        let &Place(id, name, x, y, look) = place;
        let by_beat = self.by_beat(id);
        let idle = match by_beat && id == "echo_time" {
            true => Some("Sync is on and sets the time by the beat"),
            false if !uses(self.kit(), id) => Some("the kit that plays doesn't use it"),
            false => None,
        };
        let mut child = |rect| {
            let mut ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
            if idle.is_some() {
                ui.multiply_opacity(0.4);
            }
            ui
        };
        let cell = |dial: &Dial| {
            let corner = stage.at(x, y) - vec2(dial.cell.x / 2.0, dial.center);
            Rect::from_min_size(corner, dial.cell)
        };
        const STEP: &str = "drag, scroll or click · it steps";
        const PUSH: &str = "click";
        let worn = self.is_moved(id);
        let (response, how) = match look {
            Look::Ring => return, // drawn with its glass
            Look::Knob(dial) => {
                let dial = dial.scaled(stage.size);
                let ParamDef::Float(def) = &self.defs[self.index_of[id]] else {
                    unreachable!("{id} is a selector")
                };
                let (min, max, display) = (def.min, def.max, def.display);
                let init = self.home(id);
                let log = matches!(display, Display::Seconds | Display::Hertz);
                let mut value = self.get(id);
                let read = |v: f32| match by_beat {
                    true => "by beat".into(),
                    false => reading(id, v, display),
                };
                let mut ui = child(cell(&dial));
                let turned = knob(&mut ui, name, &mut value, min, max, init, log, read, &dial);
                if turned.changed() {
                    self.set(id, value);
                }
                (turned, DRAG)
            }
            Look::Switch => {
                let dial = MEDIUM_DIAL.scaled(stage.size);
                let ParamDef::Choice(def) = &self.defs[self.index_of[id]] else {
                    unreachable!("{id} is a knob")
                };
                let (now, variants) = (self.position(id), def.variants);
                let mut ui = child(cell(&dial));
                let (next, turned) = rotary_switch(&mut ui, name, now, variants, worn, &dial);
                if let Some(i) = next {
                    self.set(id, i as f32);
                }
                (turned, STEP)
            }
            Look::Waves => {
                let rect = stage.boxed(x, y, 164.0, 28.0);
                // Host order is the engine's; on the panel they stand by brightness
                const ORDER: [usize; 4] = [0, 3, 2, 1];
                let now = ORDER.iter().position(|&w| w == self.position(id));
                let glyph = |painter: &egui::Painter, key: Rect, i: usize, color| {
                    let wave = host_params::WAVEFORM_VARIANTS[ORDER[i]];
                    wave_glyph(painter, key, wave, color);
                };
                let (next, pushed) = keys(&mut child(rect), rect, 4, now, worn, glyph);
                if let Some(i) = next {
                    self.set(id, ORDER[i] as f32);
                }
                (pushed, PUSH)
            }
            Look::Keys(names, width) => {
                let rect = stage.boxed(x, y, width * names.len() as f32 + 4.0, 28.0);
                let font = stage.font(13.0);
                let mut ui = child(rect);
                let over = rect.center_top() - vec2(0.0, 5.0 * stage.size);
                let above = Align2::CENTER_BOTTOM;
                if !name.is_empty() {
                    let words = font.clone();
                    ui.painter().text(over, above, name, words, TXT_LOW);
                }
                let word = |painter: &egui::Painter, key: Rect, i: usize, color| {
                    let middle = Align2::CENTER_CENTER;
                    painter.text(key.center(), middle, names[i], font.clone(), color);
                };
                let now = Some(self.position(id));
                let (next, pushed) = keys(&mut ui, rect, names.len(), now, worn, word);
                if let Some(i) = next {
                    self.set(id, i as f32);
                }
                (pushed, PUSH)
            }
        };
        if PAGES[self.page].name == "Synth" && (response.contains_pointer() || response.dragged()) {
            reach(ui.painter(), stage, id, stage.at(x, y));
        }
        explain(response, id, idle.unwrap_or(how));
    }

    /// Does the beat set what this knob would, so that turning it changes nothing?
    fn by_beat(&self, id: &str) -> bool {
        match id {
            "lfo_rate" => self.get("lfo_per_beat") > 0.0,
            "echo_time" => self.position("echo_beats") > 0,
            _ => false,
        }
    }

    /// The volume in the bar at the top, within reach from every page. While
    /// the mouse is on it, its name makes room for its reading. For a layout
    /// from right to left.
    pub fn volume(&mut self, ui: &mut egui::Ui) {
        const ID: &str = "volume";
        let ParamDef::Float(def) = &self.defs[self.index_of[ID]] else {
            unreachable!("{ID} is a selector")
        };
        let (min, max, display) = (def.min, def.max, def.display);
        let init = self.home(ID);
        let mut value = self.get(ID);
        let none = |_| String::new();
        let turned = knob(ui, "", &mut value, min, max, init, false, none, &BAR_DIAL);
        if turned.changed() {
            self.set(ID, value);
        }
        let word = match turned.hovered() || turned.dragged() {
            true => reading(ID, value, display),
            false => "Volume".to_string(),
        };
        let (cell, _) = ui.allocate_exact_size(vec2(44.0, 20.0), Sense::hover());
        let color = if self.is_moved(ID) { TOUCH_TXT } else { TXT };
        let font = FontId::proportional(13.5);
        ui.painter()
            .text(cell.right_center(), Align2::RIGHT_CENTER, word, font, color);
        explain(turned, ID, DRAG);
    }

    /// The glass with the filter in it, and the ring that turns the cutoff.
    /// In the glass, brass is the filter's curve and green is what sounds:
    /// its tones under the curve, and its wave as a circle around both.
    fn lens(&mut self, ui: &mut egui::Ui, stage: Stage, sound: Option<&Sound>) {
        let middle = stage.at(666.0, 244.0);
        let size = stage.size;
        let (outer, inner, groove) = (214.0 * size, 164.0 * size, 227.0 * size);
        let whole = Rect::from_center_size(middle, Vec2::splat(2.0 * groove + 10.0));
        let response = ui.interact(whole, ui.id().with("lens"), Sense::click_and_drag());

        // The ring turns with the hand. In the glass, the hand holds the
        // curve: sideways the cutoff, upwards the resonance.
        let glass = Rect::from_center_size(middle, vec2(216.0, 144.0) * size);
        let (travel, mut cutoff, cutoff_init) = self.travel("cutoff");
        let (res_travel, mut resonance, res_init) = self.travel("resonance");
        let (before, res_before) = (cutoff, resonance);
        let id = response.id.with("held");
        let (origin, at, fine) = ui.input(|i| {
            let (origin, at) = (i.pointer.press_origin(), i.pointer.latest_pos());
            (origin, at.unwrap_or(middle), i.modifiers.shift)
        });
        if let (true, Some(origin)) = (response.drag_started(), origin) {
            ui.data_mut(|d| d.insert_temp(id, origin.distance(middle)));
        }
        let held = if response.dragged() {
            ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0)
        } else {
            at.distance(middle)
        };
        let (in_glass, on_ring) = (held < inner, held >= inner && held < groove + 5.0);
        let slow = if fine { 0.25 } else { 1.0 };
        if response.dragged() && on_ring {
            let turn = (at - middle).angle() - (at - response.drag_delta() - middle).angle();
            let turn = (turn + 3.0 * PI).rem_euclid(TAU) - PI; // the short way round
            cutoff += slow * turn / 270.0_f32.to_radians();
        } else if response.dragged() && in_glass {
            let step = response.drag_delta() * slow / glass.size();
            (cutoff, resonance) = (cutoff + step.x, resonance - step.y);
        }
        if response.double_clicked() && (on_ring || in_glass) {
            cutoff = cutoff_init;
            if in_glass {
                resonance = res_init;
            }
        }
        if on_ring || in_glass {
            cutoff += wheel_travel(ui, &response) * if fine { 0.0004 } else { 0.0015 };
        }
        (cutoff, resonance) = (cutoff.clamp(0.0, 1.0), resonance.clamp(0.0, 1.0));
        if resonance != res_before {
            self.set("resonance", res_travel.value(resonance));
        }
        if cutoff != before {
            self.set("cutoff", travel.value(cutoff));
        }
        let engaged = (response.hovered() || response.dragged()) && (on_ring || in_glass);
        if engaged {
            let hint = if in_glass {
                "The filter: it lets through what lies under the curve. Drag sideways for the cutoff, upwards for the resonance."
            } else {
                "Cutoff: how bright it sounds. The filter takes away what lies above. Turn it round; shift for fine, double-click resets."
            };
            let hand = CursorIcon::Grab;
            response.on_hover_cursor(hand).on_hover_text(hint);
        }

        let painter = ui.painter();
        painter.circle_filled(middle, inner + 2.0, INSET);
        let edge = Stroke::new(1.0_f32, Color32::BLACK.gamma_multiply(0.6));
        painter.circle_stroke(middle, inner - 1.0, edge);
        if let Some(sound) = sound {
            tones(painter, glass, sound);
            wave_ring(painter, middle, 143.0 * size, 18.0 * size, sound);
        }

        // The filter's curve, 48 dB down to 18 dB up
        let circuit = self.circuit();
        let (hz, res) = (travel.value(cutoff), res_travel.value(resonance));
        let high_pass = self.get("hpf");
        let level = |x: f32| {
            let freq = 20.0 * 1000.0_f32.powf(x);
            let gain = filter::response(circuit, hz, res, freq) * hpf::response(high_pass, freq);
            ((20.0 * gain.max(1e-6).log10() + 48.0) / 66.0).clamp(0.0, 1.0)
        };
        let worn = ["cutoff", "resonance", "hpf"].map(|id| self.is_moved(id));
        let color = match (worn.contains(&true), engaged) {
            (true, false) => TOUCH,
            (true, true) => TOUCH_HI,
            (false, false) => DULL,
            (false, true) => TXT_LOW,
        };
        const STEPS: usize = 128;
        let line = (0..=STEPS).map(|i| i as f32 / STEPS as f32);
        let line: Vec<Pos2> = line
            .map(|x| glass.left_bottom() + vec2(x, -level(x)) * glass.size())
            .collect();
        painter.add(under(&line, glass, color.gamma_multiply(0.2)));
        // (below the glass it is gone, not flat)
        let seen = |at: &Pos2| at.y < glass.bottom();
        let ends = (line.iter().position(seen), line.iter().rposition(seen));
        if let (Some(first), Some(last)) = ends {
            let part = &line[first.saturating_sub(1)..(last + 2).min(line.len())];
            glow(painter, part.to_vec(), color, 2.4 * size);
        }

        let [ring_worn, ..] = worn;
        ring(ui, middle, outer, inner, ring_worn);
        let angle = |part: f32| (135.0 + 270.0 * part).to_radians();
        let hand = Vec2::angled(angle(cutoff));
        let ink = if ring_worn { TOUCH_INK } else { TXT };
        let painter = ui.painter();
        painter.line_segment(
            [
                middle + hand * (inner + 9.0 * size),
                middle + hand * (outer - 14.0 * size),
            ],
            Stroke::new(5.0 * size, ink),
        );
        let bed = Stroke::new(7.0 * size, INSET);
        arc(painter, middle, groove, angle(0.0), angle(1.0), bed);
        let filled = Stroke::new(4.0 * size, if ring_worn { TOUCH } else { DULL });
        arc(painter, middle, groove, angle(0.0), angle(cutoff), filled);
        let below = middle + vec2(0.0, groove + 6.0 * size);
        let word = Align2::CENTER_CENTER;
        painter.text(below, word, "Cutoff", stage.font(16.0), TXT);
        painter.text(
            below + vec2(0.0, 21.0 * size),
            word,
            Display::Hertz.text(hz),
            stage.font(19.0),
            if ring_worn { TOUCH_TXT } else { TXT_LOW },
        );
    }

    /// Every oscillator's wave as it is set: its shape, its level, and how
    /// much faster or slower than the first it runs.
    fn waves(&mut self, ui: &mut egui::Ui, stage: Stage) {
        let painter = ui.painter();
        let oscillators = [
            ("1", "waveform", "osc1_level", None),
            ("2", "osc2_wave", "osc2_level", Some("osc2_pitch")),
            ("3", "osc3_wave", "osc3_level", Some("osc3_pitch")),
        ];
        for (i, (name, wave, level, pitch)) in oscillators.into_iter().enumerate() {
            let window = stage.boxed(0.0, 12.0 + 166.0 * i as f32, 178.0, 92.0);
            well(painter, window);
            let beside = window.left_center() + vec2(18.0, 0.0) * stage.size;
            let middle = Align2::CENTER_CENTER;
            painter.text(beside, middle, name, stage.font(15.0), TXT_MID);
            let mut inner = window.shrink(14.0 * stage.size);
            inner.min.x += 20.0 * stage.size;
            let semitones = pitch.map_or(0.0, |id| self.get(id));
            let cycles = (2.0 * 2.0_f32.powf(semitones / 12.0)).clamp(0.5, 12.0);
            let turn = self.turn(wave);
            let worn = [Some(wave), Some(level), pitch].into_iter().flatten();
            let pulse = self.position(wave) == 1;
            let mut worn = worn.chain(pulse.then_some("pulse_width"));
            let color = if worn.any(|id| self.is_moved(id)) {
                TOUCH
            } else {
                DULL
            };
            let steps = inner.width() as usize;
            let at_level = |level: f32| -> Vec<Pos2> {
                let across = (0..=steps).map(|i| i as f32 / steps as f32);
                let line = across.map(|x| {
                    let y = turn[(x * cycles * turn.len() as f32) as usize % turn.len()];
                    inner.left_center() + vec2(x, -y * level / 2.0) * inner.size()
                });
                line.collect()
            };
            let level = self.get(level).clamp(0.0, 1.0);
            if level < 1.0 {
                // Turned down, it still shows faintly what it would play
                let faint = Stroke::new(1.0_f32, WELL_TXT.gamma_multiply(0.35));
                painter.add(Shape::line(at_level(1.0), faint));
            }
            glow(painter, at_level(level), color, 1.8 * stage.size);
        }

        // The slow wave that moves things: its rise is as long as Shape says
        let window = stage.boxed(344.0, 570.0, 116.0, 80.0);
        well(painter, window);
        let inner = window.shrink(14.0 * stage.size);
        let rise = self.get("lfo_shape").clamp(0.0, 1.0);
        let mut line = vec![inner.left_bottom()];
        for turn in 0..2 {
            let top = turn as f32 + rise;
            for (x, y) in [(top, 0.0), (turn as f32 + 1.0, 1.0)] {
                line.push(inner.min + vec2(x / 2.0, y) * inner.size());
            }
        }
        let color = if self.is_moved("lfo_shape") {
            TOUCH
        } else {
            DULL
        };
        glow(painter, line, color, 1.8 * stage.size);
    }

    /// One turn of an oscillator's wave, from the engine's own oscillator.
    fn turn(&self, wave: &str) -> Vec<f32> {
        const POINTS: usize = 256;
        let mut osc = Oscillator::new(100.0 * POINTS as f32, 100.0, 1);
        osc.set_model(self.circuit());
        osc.set_waveform(host_params::WAVEFORM_VARIANTS[self.position(wave).min(3)]);
        if wave == "waveform" {
            osc.set_mix(MIX.map(|id| self.get(id)));
        }
        let width = self.get("pulse_width");
        // Up to the start of a turn, then one more
        for _ in 0..2 * POINTS {
            osc.next_sample(0.0, 1.0, width);
            if osc.wrap_frac().is_some() {
                break;
            }
        }
        let mut turn = [(); POINTS].map(|()| osc.next_sample(0.0, 1.0, width));
        let low = turn.into_iter().fold(f32::MAX, f32::min);
        let high = turn.into_iter().fold(f32::MIN, f32::max);
        // Around its middle: an ARP's pulse rises from zero
        for level in &mut turn {
            *level = (*level - (low + high) / 2.0) / (1.4 * PROGRAM_V);
        }
        turn.map(|level| level.clamp(-1.0, 1.0)).to_vec()
    }

    /// The pictures of the Details page, one for each group.
    fn details(&self, painter: &egui::Painter, stage: Stage) {
        // A dark window at the left of each group, brass if one of the
        // controls it shows was moved
        let window = |x: f32, y: f32, ids: &[&str]| {
            let window = stage.boxed(x, y + 32.0, 224.0, 150.0);
            well(painter, window);
            let worn = ids.iter().any(|id| self.is_moved(id));
            let color = if worn { TOUCH } else { DULL };
            (window.shrink(16.0 * stage.size), color)
        };
        let width = 1.8 * stage.size;
        const STEPS: usize = 96;
        let across = || (0..=STEPS).map(|i| i as f32 / STEPS as f32);

        let (rect, color) = window(0.0, 12.0, &MIX);
        let turn = self.turn("waveform");
        let line = (0..=2 * turn.len()).map(|i| {
            let x = i as f32 / (2 * turn.len()) as f32;
            let y = turn[i % turn.len()];
            rect.left_center() + vec2(x * rect.width(), -y * rect.height() / 2.0)
        });
        glow(painter, line.collect(), color, width);

        // Seven saws: how far each is from the note, and how loud
        let ids = ["supersaw", "supersaw_detune", "supersaw_mix"];
        let (rect, color) = window(692.0, 12.0, &ids);
        let ground = [rect.left_bottom(), rect.right_bottom()];
        painter.line_segment(ground, Stroke::new(1.0_f32, WELL_LINE));
        let saws = sources::saws(self.get("supersaw_detune"), self.get("supersaw_mix"));
        for (offset, level) in saws {
            let foot = rect.center_bottom() + vec2(offset / 0.12 * rect.width() / 2.0, 0.0);
            let head = foot - vec2(0.0, level * self.get("supersaw") * rect.height());
            painter.line_segment([foot, head], Stroke::new(1.6 * width, color));
        }

        // What the noise's filter lets through, 48 dB down to 24 dB up
        let ids = ["noise_osc", "noise_cutoff", "noise_res", "noise_mode"];
        let (rect, color) = window(0.0, 236.0, &ids);
        let mode = NoiseMode::from_value(self.get("noise_mode"));
        let (cutoff, res) = (self.get("noise_cutoff"), self.get("noise_res"));
        let line = across().map(|x| {
            let gain = sources::response(mode, cutoff, res, 20.0 * 1000.0_f32.powf(x));
            let y = ((20.0 * gain.max(1e-6).log10() + 48.0) / 72.0).clamp(0.0, 1.0);
            rect.left_bottom() + vec2(x, -y) * rect.size()
        });
        let line: Vec<Pos2> = line.collect();
        let level = 0.35 * self.get("noise_osc").clamp(0.0, 1.0);
        painter.add(under(&line, rect, color.gamma_multiply(level)));
        glow(painter, line, color, width);

        // From where the pitch falls onto the note, and on which way: the
        // window is as long as the longest time, from 4 octaves below the
        // note to 8 above
        let ids = ["pitch_env", "pitch_env_time", "pitch_env_curve"];
        let (rect, color) = window(692.0, 236.0, &ids);
        let at = |x: f32, semitones: f32| {
            rect.left_bottom() + vec2(x, -(semitones + 48.0) / 144.0) * rect.size()
        };
        let note = [at(0.0, 0.0), at(1.0, 0.0)];
        painter.line_segment(note, Stroke::new(1.0_f32, WELL_LINE));
        let (_, part, _) = self.travel("pitch_env_time");
        let part = part.max(0.02);
        let power = curve_power(self.get("pitch_env_curve"));
        let from = self.get("pitch_env");
        let fall = across().map(|x| at(x * part, from * (1.0 - x).powf(power)));
        let mut line: Vec<Pos2> = fall.collect();
        line.push(at(1.0, 0.0));
        glow(painter, line, color, width);

        // From the softest strike to the hardest: how loud, and how far the
        // filter opens or closes (dimmer, 2 octaves either way)
        let (rect, color) = window(0.0, 460.0, &["vel_filter"]);
        let octaves = self.get("vel_filter");
        let line = [0.0, 1.0].map(|v| {
            let y = 0.5 + (v - 0.5) * octaves / 4.0;
            rect.left_bottom() + vec2(v, -y) * rect.size()
        });
        painter.line_segment(line, Stroke::new(width, color.gamma_multiply(0.55)));
        let color = if self.is_moved("vel_amp") {
            TOUCH
        } else {
            DULL
        };
        let loud = self.get("vel_amp");
        let line = across().map(|v| rect.left_bottom() + vec2(v, -touch(loud, v)) * rect.size());
        let line: Vec<Pos2> = line.collect();
        painter.add(under(&line, rect, color.gamma_multiply(0.2)));
        glow(painter, line, color, width);

        // Where the next eight notes sit, left to right
        let ids = ["width", "spread_mode", "spread"];
        let (rect, color) = window(692.0, 460.0, &ids);
        let (spread, wide) = (self.get("spread"), self.get("width"));
        let fan = self.position("spread_mode") == 1;
        for note in 0..8 {
            let card = if fan {
                fan_position(note)
            } else {
                stereo_position(note as u64 + 1)
            };
            let (right, left) = ((card * spread + 1.0) * PI / 4.0).sin_cos();
            let side = wide * (right - left) / (right + left);
            let x = 0.5 + 0.5 * side.clamp(-1.0, 1.0);
            let y = (note as f32 + 0.5) / 8.0;
            let at = rect.min + vec2(x, y) * rect.size();
            painter.circle_filled(at, 4.0 * stage.size, color);
        }
    }

    /// Every drum's hit as it leaves the drum machine, over its knobs. It
    /// lights up while the drum rings.
    fn drums(&mut self, painter: &egui::Painter, stage: Stage, page: &Page, sound: Option<&Sound>) {
        let windows: Vec<Rect> = page
            .groups
            .iter()
            .map(|&(_, x, y, width)| {
                let corner = stage.at(x, y) + vec2(0.0, 32.0 * stage.size);
                let far = pos2(stage.at(x + width, y).x, corner.y + 92.0 * stage.size);
                Rect::from_min_max(corner, far)
            })
            .collect();
        self.play_hits(painter.ctx(), stage, page, &windows);
        let kit = self.kit();
        for (i, group) in page.groups.iter().enumerate() {
            let name = group.0;
            well(painter, windows[i]);
            if !Hit::strokes(name).iter().any(|s| kit.has(s.0)) {
                let (middle, words) = (Align2::CENTER_CENTER, "Not in the break kit");
                let font = stage.font(13.0);
                painter.text(windows[i].center(), middle, words, font, WELL_TXT);
                continue;
            }
            let rect = windows[i].shrink(14.0 * stage.size);
            let mut mesh = Mesh::default();
            let mut own = page.controls.iter().filter(|place| shapes(place, group));
            let worn = own.any(|place| self.is_moved(place.0));
            let ringing = sound.map_or(0.0, |sound| {
                let levels = DrumVoice::ALL.into_iter().zip(sound.drums);
                let own =
                    levels.filter(|(voice, _)| Hit::strokes(name).iter().any(|s| s.0 == *voice));
                own.map(|(_, level)| level)
                    .fold(0.0, f32::max)
                    .clamp(0.0, 1.0)
            });
            let color = if worn { TOUCH } else { DULL };
            let color = color.lerp_to_gamma(PHOSPHOR, ringing.sqrt());
            let columns = &self.hits[i].columns;
            for (column, &(low, high)) in columns.iter().enumerate() {
                let x = rect.left() + column as f32 / columns.len() as f32 * rect.width();
                let y = |level: f32| rect.center().y - level * rect.height() / 2.0;
                mesh.colored_vertex(pos2(x, y(high) - 0.7), color);
                mesh.colored_vertex(pos2(x, y(low) + 0.7), color);
                if column > 0 {
                    let n = 2 * column as u32;
                    mesh.add_triangle(n - 2, n - 1, n);
                    mesh.add_triangle(n, n - 1, n + 1);
                }
            }
            painter.add(Shape::mesh(mesh));
        }
    }

    /// Plays the hits whose knobs have moved. The drive and the tone of all
    /// drums change all of them at once, so only one is played for each frame, the
    /// one that has waited longest: turning them stays smooth.
    fn play_hits(&mut self, ctx: &egui::Context, stage: Stage, page: &Page, windows: &[Rect]) {
        let mut stale = Vec::new();
        for (i, group) in page.groups.iter().enumerate() {
            // What changes this hit: the drum's own knobs and the bus's
            let knobs = page.controls.iter().filter(|place| {
                let bus = place.0.starts_with("dr_") || place.0.starts_with("br_");
                let all = bus || group.0 == "All drums";
                shapes(place, group) || (all && place.0 != KEYS_PLAY)
            });
            let knobs: Vec<(Param, f32)> = knobs
                .map(|place| (self.defs[self.index_of[place.0]].param(), self.get(place.0)))
                .collect();
            let columns = (windows[i].width() - 28.0 * stage.size).max(1.0) as usize;
            let hit = &self.hits[i];
            if hit.knobs != knobs || hit.columns.len() != columns {
                stale.push((i, knobs, columns));
            }
        }
        let oldest = stale.iter().map(|(i, ..)| self.hits[*i].frame).min();
        let frame = ctx.cumulative_pass_nr();
        let mut played = false;
        for (i, knobs, columns) in stale {
            let hit = &mut self.hits[i];
            let its_turn = !played && Some(hit.frame) == oldest;
            if hit.columns.is_empty() || its_turn {
                *hit = Hit::played(page.groups[i].0, knobs, columns);
                hit.frame = frame;
                played = true;
            } else {
                ctx.request_repaint();
            }
        }
    }

    /// An envelope's curve, whose points turn its four knobs.
    fn envelope(&mut self, ui: &mut egui::Ui, rect: Rect, name: &str, ids: [&str; 4]) {
        let travels = ids.map(|id| self.travel(id));
        let before = travels.map(|(_, now, _)| now);
        let mut turned = before;
        let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
        let init = travels.map(|(_, _, init)| init);
        if contour(&mut child, rect.size(), self.circuit(), &mut turned, init) {
            for (i, id) in ids.into_iter().enumerate() {
                if turned[i] != before[i] {
                    self.set(id, travels[i].0.value(turned[i]));
                }
            }
        }
        let font = FontId::proportional((rect.height() * 0.1).max(12.0));
        let corner = rect.right_top() + vec2(-14.0, 9.0);
        ui.painter()
            .text(corner, Align2::RIGHT_TOP, name, font, TXT_MID);
    }

    /// The echo's repeats over two and a half seconds: when each comes and how
    /// loud it is. An echo by the beat stands among five beats, whatever the
    /// tempo. (Only the song knows when it is slow enough to halve a long one,
    /// `echo::delay_s`.)
    fn repeats(&mut self, ui: &mut egui::Ui, stage: Stage) {
        let window = stage.boxed(940.0, 64.0, 392.0, 140.0);
        let painter = ui.painter();
        well(painter, window);
        let inner = window.shrink(16.0 * stage.size);
        let beats = Param::EchoBeats.switch_value(self.get("echo_beats"));
        let time = crate::echo::delay_s(self.get("echo_time"), beats, 120.0).max(0.02);
        let mix = self.get("echo");
        let again = self.get("echo_feedback");
        let worn = ["echo", "echo_time", "echo_beats", "echo_feedback"].map(|id| self.is_moved(id));
        let color = if worn.contains(&true) { TOUCH } else { DULL };
        let ground = [inner.left_bottom(), inner.right_bottom()];
        painter.line_segment(ground, Stroke::new(1.0_f32, WELL_LINE));
        if beats > 0.0 {
            // (two and a half seconds are five beats at 120)
            for beat in 1..5 {
                let x = inner.left() + beat as f32 / 5.0 * inner.width();
                let line = [pos2(x, inner.top()), pos2(x, inner.bottom())];
                painter.line_segment(line, Stroke::new(1.0_f32, WELL_LINE));
            }
        }
        let stroke = |at: f32, level: f32, color: Color32| {
            let foot = inner.left_bottom() + vec2(at / 2.5 * inner.width(), 0.0);
            let head = foot - vec2(0.0, level * inner.height());
            painter.line_segment([foot, head], Stroke::new(3.0 * stage.size, color));
        };
        stroke(0.0, 1.0, TXT_MID); // the note itself
        let (mut at, mut level) = (time, mix);
        while at < 2.5 && level > 0.01 {
            stroke(at, level, color);
            (at, level) = (at + time, level * again);
        }
    }

    /// A strip for every macro. Beside its knob is a window in which each knob
    /// that it moves draws its way, from the macro at 0 on the left to 1 on the
    /// right; then their names, and where they are now. A hand in the window
    /// turns the macro.
    fn play(&mut self, ui: &mut egui::Ui, stage: Stage) {
        let wiring = self.host.wiring();
        let knobs = PAGES[PAGES.len() - 1].controls;
        let macros = self.macros();
        for (i, &slot) in macros.iter().enumerate() {
            let strip = strip(i, macros.len());
            let (left, top, right) = (strip.left(), strip.top(), strip.right());
            let Place(id, _, x, ..) = seat(knobs[slot].0, strip);
            let param = self.defs[self.index_of[id]].param();
            heading(
                ui.painter(),
                stage,
                &self.title(param),
                left,
                top,
                strip.width(),
            );
            if wiring.on_wheel(param) {
                ui.painter().text(
                    stage.at(right, top + 8.0),
                    Align2::RIGHT_TOP,
                    "the mod wheel turns it too",
                    stage.font(13.5),
                    TXT_LOW,
                );
            }
            let from = 2.0 * x - left;
            let width = 0.55 * (right - from - 24.0);
            let window = stage.boxed(from, top + 38.0, width, strip.height() - 42.0);
            let inner = window.shrink(14.0 * stage.size);

            let salt = ui.id().with((id, "window"));
            let hand = ui.interact(window, salt, Sense::click_and_drag());
            let to = hand.interact_pointer_pos();
            if let Some(to) = to.filter(|_| hand.dragged() || hand.clicked()) {
                let part = (to.x - inner.left()) / inner.width();
                self.set(id, part.clamp(0.0, 1.0));
            }
            if hand.double_clicked() {
                self.set(id, self.home(id));
            }
            explain(hand, id, "drag across · double-click resets");

            let row = |k: usize| {
                let y = top + 38.0 + 26.0 * k as f32;
                let start = stage.at(from + width + 24.0, y);
                Rect::from_min_max(start, stage.at(right, y + 26.0))
            };
            let wires: Vec<&Wire> = wiring.moves(param).collect();
            let room = ((strip.height() - 42.0) / 26.0) as usize;
            let named = match wires.len() > room {
                true => room - 1,
                false => wires.len(),
            };
            let lit = (0..named).find(|&k| ui.rect_contains_pointer(row(k)));

            let painter = ui.painter();
            well(painter, window);
            let at: [f32; MACROS] = std::array::from_fn(|slot| self.get(knobs[slot].0));
            let now = inner.left() + at[slot] * inner.width();
            let stands = [pos2(now, inner.top()), pos2(now, inner.bottom())];
            painter.line_segment(stands, Stroke::new(1.5_f32, WELL_TXT));
            let color = if self.is_moved(id) { TOUCH } else { DULL };
            let font = stage.font(13.5);
            for (k, wire) in wires.iter().enumerate() {
                let color = match lit {
                    Some(row) if row == k => TOUCH_HI,
                    Some(_) => color.gamma_multiply(0.35),
                    None => color,
                };
                let moved = self.moved_by(&wiring, wire);
                let spot = |x: f32, part: f32| inner.left_bottom() + vec2(x, -part) * inner.size();
                const STEPS: usize = 48;
                let way = (0..=STEPS).map(|n| {
                    let mut there = at;
                    there[slot] = n as f32 / STEPS as f32;
                    spot(there[slot], moved(&there).0)
                });
                glow(painter, way.collect(), color, 2.0 * stage.size);
                let (part, words) = moved(&at);
                painter.circle_filled(spot(at[slot], part), 4.5 * stage.size, color);
                if k < named {
                    let row = row(k);
                    let ink = if lit == Some(k) { TXT } else { TXT_MID };
                    let value = painter.text(
                        row.right_center(),
                        Align2::RIGHT_CENTER,
                        words,
                        font.clone(),
                        TXT_LOW,
                    );
                    let mut name =
                        LayoutJob::simple_singleline(self.title(wire.param), font.clone(), ink);
                    name.wrap = TextWrapping::truncate_at_width(value.left() - 8.0 - row.left());
                    let name = painter.layout_job(name);
                    let corner = row.left_center() - vec2(0.0, name.size().y / 2.0);
                    painter.galley(corner, name, ink);
                }
            }
            if named < wires.len() {
                let more = format!("and {} more", wires.len() - named);
                painter.text(
                    row(named).left_center(),
                    Align2::LEFT_CENTER,
                    more,
                    font,
                    TXT_LOW,
                );
            }
        }
    }

    /// Where the knob on `wire` is for any places of the macros: as a part of
    /// its range, and in words.
    fn moved_by(&self, wiring: &Wiring, wire: &Wire) -> impl Fn(&[f32; MACROS]) -> (f32, String) {
        let (wiring, param) = (*wiring, wire.param);
        let index = self.defs.iter().position(|def| def.param() == param);
        // What no host has a knob for stands where the macro begins
        let begins = wiring.begins(param).unwrap_or(wire.from);
        let stands = index.map_or(begins, |index| self.host.get(index));
        let (min, max, _) = param.range();
        let (id, display, travel) = match index.map(|index| &self.defs[index]) {
            Some(ParamDef::Float(def)) => {
                let (travel, ..) = self.travel(def.id);
                (def.id, Some(def.display), travel)
            }
            _ => (
                "",
                None,
                Travel {
                    min,
                    max,
                    logarithmic: false,
                },
            ),
        };
        move |at| {
            let value = wiring.carry(param, stands, at);
            let words = match display {
                Some(display) => reading(id, value, display),
                None => format!("{value:.2}"),
            };
            (travel.of(value), words)
        }
    }

    /// The pages' tabs, each a map of its page: a dot for every control where
    /// it stands, gold if it has been moved. `elsewhere` says that the window
    /// shows something else than one of these pages, until a tab is clicked.
    /// Returns how wide they all are.
    pub fn tabs(
        &mut self,
        ui: &mut egui::Ui,
        corner: Pos2,
        width: f32,
        elsewhere: &mut bool,
    ) -> f32 {
        let mut left = corner.x;
        if self.page >= self.count() {
            self.page = 0;
        }
        for (i, page) in self.here().iter().enumerate() {
            let open = i == self.page && !*elsewhere;
            let (response, map) = tab(ui, pos2(left, corner.y), width, page.name, open);
            left += width;
            if response.clicked() {
                self.page = i;
                *elsewhere = false;
            }
            let painter = ui.painter();
            let places = self.places(page);
            // Moved ones last, so that nothing covers them
            for gold in [false, true] {
                for &Place(id, _, x, y, _) in &places {
                    if self.is_moved(id) != gold {
                        continue;
                    }
                    let at = map.min + vec2(x, y) / STAGE * map.size();
                    if gold {
                        painter.circle_filled(at, 2.4, TOUCH_HI);
                    } else {
                        painter.circle_filled(at, 1.2, TXT.gamma_multiply(0.35));
                    }
                }
            }
            let gold = places.iter().filter(|place| self.is_moved(place.0));
            let param = |place: &Place| self.defs[self.index_of[place.0]].param();
            let mut names: Vec<String> = gold.map(|place| self.title(param(place))).collect();
            let more = names.len().saturating_sub(12);
            names.truncate(12);
            let mut hint = if names.is_empty() {
                "nothing moved here".to_string()
            } else {
                format!("moved: {}", names.join(", "))
            };
            if more > 0 {
                hint += &format!(" and {more} more");
            }
            response.on_hover_text(hint);
        }
        left - corner.x
    }

    /// What a host calls a parameter; one that no host has goes by its name in
    /// a patch.
    fn title(&self, param: Param) -> String {
        match self.defs.iter().position(|def| def.param() == param) {
            Some(index) => host_params::title(&self.defs, index, &self.host.wiring()),
            None => param.name().replace('_', " "),
        }
    }
}

/// A line across the stage with its title under it.
fn heading(painter: &egui::Painter, stage: Stage, title: &str, x: f32, y: f32, width: f32) {
    let from = stage.at(x, y);
    groove(painter, from, stage.at(x + width, y));
    let corner = from + vec2(0.0, 7.0) * stage.size;
    painter.text(corner, Align2::LEFT_TOP, title, stage.font(14.5), TXT);
}

/// A tab that takes `width` of the rail, and the place for its map.
pub fn tab(
    ui: &egui::Ui,
    corner: Pos2,
    width: f32,
    name: &str,
    open: bool,
) -> (egui::Response, Rect) {
    let rect = Rect::from_min_size(corner, vec2(width - 6.0, 46.0));
    let response = ui.interact(rect, ui.id().with(name), Sense::click());
    let open = open || response.clicked();
    let painter = ui.painter();
    if open {
        let round = CornerRadius::same(9);
        painter.rect_filled(rect, round, Color32::from_black_alpha(90));
    }
    let bright = open || response.hovered();
    painter.text(
        rect.center_top() + vec2(0.0, 5.0),
        Align2::CENTER_TOP,
        name,
        FontId::proportional(14.5),
        if bright { TXT } else { TXT_MID },
    );
    let map = Rect::from_min_max(rect.min + vec2(10.0, 25.0), rect.max - vec2(10.0, 6.0));
    (response, map)
}

/// Lights the rim of what a control of the Synth page works on. From the four
/// knobs round the filter, a line leads there.
fn reach(painter: &egui::Painter, stage: Stage, id: &str, from: Pos2) {
    // The windows of the oscillators, the envelopes and the slow wave
    const WINDOWS: [(f32, f32, f32, f32); 6] = [
        (0.0, 12.0, 178.0, 92.0),
        (0.0, 178.0, 178.0, 92.0),
        (0.0, 344.0, 178.0, 92.0),
        (944.0, 12.0, 388.0, 136.0),
        (944.0, 264.0, 388.0, 136.0),
        (344.0, 570.0, 116.0, 80.0),
    ];
    let (windows, filter): (&[usize], bool) = match id {
        "waveform" | "osc1_level" | "osc_fm" | "sub" => (&[0], false),
        "osc2_wave" | "osc2_level" | "osc2_pitch" | "sync" => (&[1], false),
        "osc3_wave" | "osc3_level" | "osc3_pitch" => (&[2], false),
        "ring" => (&[0, 1], false),
        "detune" => (&[1, 2], false),
        "pulse_width" | "glide" | "lfo_pitch" | "lfo_pwm" => (&[0, 1, 2], false),
        "circuit" => (&[0, 1, 2, 3, 4], true),
        "attack" | "decay" | "sustain" | "release" => (&[3], false),
        "filter_attack" | "filter_decay" | "filter_sustain" | "filter_release" => (&[4], false),
        "filter_env" => (&[4], true),
        "lfo_rate" | "lfo_per_beat" | "lfo_shape" => (&[5], false),
        "resonance" | "drive" | "hpf" | "key_track" | "noise" | "lfo_filter" => (&[], true),
        _ => (&[], false),
    };
    let halo = Stroke::new(5.0_f32, TOUCH.gamma_multiply(0.16));
    let line = Stroke::new(1.3_f32, TOUCH);
    for &(x, y, w, h) in windows.iter().map(|&i| &WINDOWS[i]) {
        let rect = stage.boxed(x, y, w, h).expand(2.0);
        let round = CornerRadius::same(12);
        painter.rect_stroke(rect, round, halo, StrokeKind::Middle);
        painter.rect_stroke(rect, round, line, StrokeKind::Middle);
    }
    if filter {
        let (middle, radius) = (stage.at(666.0, 244.0), 235.0 * stage.size);
        painter.circle_stroke(middle, radius, halo);
        painter.circle_stroke(middle, radius, line);
        if matches!(id, "resonance" | "drive" | "hpf" | "key_track") {
            let way = (middle - from).normalized();
            let (start, end) = (from + way * 42.0 * stage.size, middle - way * radius);
            if (end - start).dot(way) > 0.0 {
                painter.line_segment([start, end], halo);
                painter.line_segment([start, end], line);
            }
        }
    }
}

/// What a control does, in plain words.
#[rustfmt::skip]
fn help(id: &str) -> &'static str {
    match id {
        "cutoff" => "How bright it sounds: the filter takes away what lies above.",
        "resonance" => "Lifts the tones at the cutoff until they whistle. All the way up, the filter sings by itself.",
        "drive" => "Pushes the sound harder into the filter, so it gets fuller and rougher. The Digital circuit stays clean.",
        "hpf" => "Takes away what lies below: thinner and lighter. All the way down, it is out.",
        "key_track" => "High notes open the filter and low notes close it, so both sound as bright.",
        "waveform" => "The first oscillator's wave: a sine is pure, a triangle soft, a saw bright, a pulse hollow.",
        "osc2_wave" => "The second oscillator's wave.",
        "osc3_wave" => "The third oscillator's wave.",
        "osc1_level" => "How loud the first oscillator is.",
        "osc2_level" => "How loud the second oscillator is.",
        "osc3_level" => "How loud the third oscillator is.",
        "osc2_pitch" => "How many semitones the second oscillator plays above or below the note.",
        "osc3_pitch" => "How many semitones the third oscillator plays above or below the note.",
        "detune" => "Puts oscillator 2 a little too high and 3 a little too low. The beating makes it wide and warm.",
        "pulse_width" => "How long the pulse wave stays up. In the middle it is hollow, at the ends thin and nasal.",
        "sub" => "Adds a square wave one octave below the first oscillator.",
        "noise" => "Adds hiss, like wind or breath.",
        "ring" => "Multiplies oscillators 1 and 2: bells and metal.",
        "osc_fm" => "Oscillator 2 shakes the pitch of oscillator 1 so fast that new tones appear.",
        "sync" => "Oscillator 2 starts again whenever oscillator 1 does. Turn its pitch and it screams.",
        "attack" => "How long a note takes to reach full loudness.",
        "decay" => "How long it takes to fall from there to the level it holds.",
        "sustain" => "How loud a note stays while you hold the key.",
        "release" => "How long it rings after you let go.",
        "glide" => "How long the pitch slides from one note to the next.",
        "filter_attack" => "How long the filter takes to open when a note starts.",
        "filter_decay" => "How long it takes to close again to the point it holds.",
        "filter_sustain" => "How far the filter stays open while you hold the key.",
        "filter_release" => "How long the filter takes to close after you let go.",
        "filter_env" => "How far this curve opens the filter, in octaves. Below zero it closes it.",
        "lfo_rate" => "How fast the slow wave goes round. Works while Per beat is off.",
        "lfo_per_beat" => "How often it goes round in one beat of the song, instead of Rate. A note struck alone starts it afresh.",
        "lfo_shape" => "Its shape: falls, goes up and down, or rises.",
        "lfo_pitch" => "How much the slow wave moves the pitch: vibrato.",
        "lfo_filter" => "How much the slow wave opens and closes the filter: a wobble.",
        "lfo_pwm" => "How much the slow wave changes the width of the pulse waves.",
        "unison" => "How many voices play each note together, up to four.",
        "unison_detune" => "How far those voices are out of tune with each other.",
        "spread" => "How far apart the notes stand, left and right.",
        "circuit" => "Whose parts it is built from. Moog is warm and a bit uneven, ARP cleaner, Digital exact.",
        "mono" => "Poly plays chords. Mono plays one note at a time, and notes that overlap are slurred.",
        "mix_saw" => "Saw in the first oscillator's mix. With all four at zero, it plays the wave chosen on the Synth page.",
        "mix_pulse" => "Pulse in the first oscillator's mix.",
        "mix_tri" => "Triangle in the first oscillator's mix.",
        "mix_sine" => "Sine in the first oscillator's mix.",
        "key_sync" => "Free lets the waves run on, so every note starts a little differently. Sync starts them at the same point.",
        "supersaw" => "Turns the first oscillator into seven saws at once.",
        "supersaw_detune" => "How far the six side saws are out of tune.",
        "supersaw_mix" => "How loud the six side saws are next to the one in the middle.",
        "noise_osc" => "Every voice's own hiss, through a filter of its own: for wind, risers and breath.",
        "noise_cutoff" => "Where that filter sits.",
        "noise_res" => "How much it whistles there.",
        "noise_mode" => "What it lets through: the low part, a band around the cutoff, or the high part.",
        "pitch_env" => "How far above or below the note each note starts. It then falls onto it: for kicks and zaps.",
        "pitch_env_time" => "How long that takes.",
        "pitch_env_curve" => "Up: it falls fast and lands gently. Down: it waits and then drops.",
        "vel_amp" => "How much softer a soft touch sounds.",
        "vel_filter" => "How much a hard touch opens the filter.",
        "vel_env" => "How much further and longer a hard touch opens the filter with its envelope.",
        "saturation" => "Rounds off the loud peaks after the Moog filter. ARP and Digital don't have this part.",
        "width" => "How wide the whole sound is: 0 is the same on both sides.",
        "spread_mode" => "Rotate puts every new note somewhere else. Fan spreads a chord from its lowest note outwards.",
        "reverb_wet" => "How much of the room you hear.",
        "reverb_decay" => "How long the room rings.",
        "reverb_pre" => "The pause before the room answers. Longer sounds larger.",
        "reverb_tone" => "How bright the room is.",
        "reverb_lowcut" => "Keeps low tones out of the room, so it doesn't get muddy.",
        "spring" => "A second reverb made of steel springs, as in a guitar amplifier.",
        "echo" => "How loud the echo is.",
        "echo_time" => "How long until it comes back.",
        "echo_beats" => "The time as a note length, instead of Time. It follows the song's tempo.",
        "echo_feedback" => "How much of each echo is echoed again.",
        "echo_tone" => "How bright the repeats are. Each one is darker than the one before.",
        "echo_pingpong" => "How far the repeats jump from side to side.",
        "chorus_mode" => "Thickens the sound with copies of itself that drift. Four kinds, from the Juno.",
        "chorus_rate" => "How fast the copies drift.",
        "chorus_depth" => "How far they drift.",
        "chorus_hiss" => "The faint hiss of the old delay chips. 1 is as built, 0 is silent.",
        "shaper" => "Distorts every voice before its filter.",
        "shaper_mode" => "How: Tanh rounds the peaks, Clip cuts them off, Fold turns them inside out.",
        "fuzz" => "A germanium fuzz pedal over everything.",
        "bd_level" | "sd_level" | "rs_level" | "cp_level" | "hh_level" | "cr_level" | "rd_level" => "How loud it is.",
        "tm_level" => "How loud the three toms are.",
        "bd_tune" | "sd_tune" | "rs_tune" | "hh_tune" | "cr_tune" | "rd_tune" => "How high it is tuned.",
        "bd_attack" => "How much click the start has.",
        "bd_decay" => "How long the kick booms.",
        "bd_sweep" => "How far above its note the kick starts.",
        "bd_sweep_time" => "How long it falls onto its note. 0 is the 909's own fall.",
        "bd_sweep_curve" => "Up: it falls fast and lands gently. Down: it waits. Works once Sweep time is above 0.",
        "bd_drive" => "From a clean boom to a dirty one.",
        "sd_tone" => "How bright its rattle is.",
        "sd_snappy" => "How much of the snare wires you hear.",
        "sd_decay" => "How long it rings.",
        "cp_decay" => "How long the room behind the clap rings.",
        "tm_decay" => "How long the toms ring.",
        "lt_tune" => "How far the low tom is from its E.",
        "mt_tune" => "How far the mid tom is from its A.",
        "ht_tune" => "How far the high tom is from its D.",
        "hh_metal" => "From noise to ringing metal.",
        "ch_decay" => "How long the closed hat rings.",
        "oh_decay" => "How long the open hat rings.",
        "cr_decay" => "How long the crash rings.",
        "rd_decay" => "How long the ride rings, and its bell.",
        "dr_kit" => "The 909, or a small acoustic kit for breaks. The next hit plays it.",
        "dr_909" => "Today's 909, the same with the kick of Patina's first one, or all of the first one. The next hit plays it.",
        "dr_keys" => "What your keys play: the synth, or the drums, each on its usual MIDI note. Keys without a drum stay silent.",
        "br_room" => "How much of the room you hear around the break kit.",
        "br_dust" => "How dirty the break kit is: an old tape in an old sampler.",
        "dr_drive" => "Pushes all drums into distortion together.",
        "dr_tone" => "How bright all drums are together.",
        "comp_in" => "The compressor evens out loud and soft and holds the mix together. Out leaves the sound untouched.",
        "comp_threshold" => "How loud it must get before the compressor works.",
        "comp_ratio" => "How hard it holds back what is louder.",
        "comp_attack" => "How fast it grabs. Slower lets the hits through.",
        "comp_release" => "How fast it lets go. Auto follows the music.",
        "comp_makeup" => "Brings back the loudness it took away.",
        "comp_mix" => "How much of the compressed sound is mixed with the untouched one.",
        "comp_sc_hpf" => "The compressor doesn't listen below this, so a kick doesn't push everything down.",
        "volume" => "How loud everything is.",
        "tape_wow" => "Slow drifting of the pitch, like a tired tape.",
        "tape_flutter" => "Fast shaking of the pitch.",
        "tape_drive" => "How hot the tape is recorded: rounder and thicker.",
        "tape_age" => "How worn the tape is: duller, noisier, with small gaps.",
        "tape_azimuth" => "How askew the tape's head stands: one side comes a hair late, and the treble goes wide.",
        "macro1" | "macro2" | "macro3" | "macro4" | "macro5" | "macro6" | "macro7" | "macro8" => "One knob that moves several others. The window beside it shows which, and how far.",
        _ => "",
    }
}

const DRAG: &str = "drag or scroll · shift for fine · double-click resets";

/// Does this kit use the knob? The break kit goes by most of the 909's; its
/// room and its dust are its own. What it doesn't use is drawn dim.
fn uses(kit: Kit, id: &str) -> bool {
    match kit {
        Kit::Tr909 | Kit::First | Kit::FirstKick => !matches!(id, "br_room" | "br_dust"),
        Kit::Break => !matches!(
            id,
            "tm_level"
                | "tm_decay"
                | "lt_tune"
                | "mt_tune"
                | "ht_tune"
                | "bd_sweep_time"
                | "bd_sweep_curve"
                | "bd_drive"
                | "dr_909"
                | "hh_metal"
        ),
    }
}

/// What a control does and how it is moved, for a mouse that rests on it.
fn explain(control: egui::Response, id: &str, how: &str) {
    control.on_hover_ui(|ui| {
        ui.set_max_width(260.0);
        ui.label(RichText::new(help(id)).size(14.0).color(TXT));
        ui.label(RichText::new(how).size(12.0).color(TXT_LOW));
    });
}

/// What stands under a knob: a word where a number would say little, else
/// what every host reads out.
fn reading(id: &str, v: f32, display: Display) -> String {
    match id {
        "glide" if v < 0.001 => "off".into(),
        "lfo_per_beat" if v <= 0.0 => "off".into(),
        "unison" if v < 1.5 => "off".into(),
        "unison" => format!("{v:.0}"),
        "lfo_shape" if v < 0.15 => "saw".into(),
        "lfo_shape" if v > 0.85 => "ramp".into(),
        "lfo_shape" if (0.4..=0.6).contains(&v) => "triangle".into(),
        _ => display.text(v),
    }
}

/// The levels of oscillator 1's mixer, in the engine's order.
const MIX: [&str; 4] = ["mix_saw", "mix_pulse", "mix_tri", "mix_sine"];

/// The switch on the Drums page that is about the keyboard.
const KEYS_PLAY: &str = "dr_keys";

/// Does this control change the sound of the drum it stands under?
fn shapes(place: &Place, &(_, x, y, width): &(&str, f32, f32, f32)) -> bool {
    let under = (x..x + width).contains(&place.2) && (y..y + 222.0).contains(&place.3);
    under && place.0 != KEYS_PLAY
}

/// A drum's hit, played once by a drum machine of the panel's own.
#[derive(Default)]
struct Hit {
    /// Where the knobs stood for it.
    knobs: Vec<(Param, f32)>,
    /// When it was played.
    frame: u64,
    /// The lowest and the highest level in each column of its picture.
    columns: Vec<(f32, f32)>,
}

impl Hit {
    /// Which drums are struck for a picture, and when, in seconds.
    fn strokes(name: &str) -> &'static [(DrumVoice, f32)] {
        use DrumVoice::*;
        match name {
            "Kick" => &[(Kick, 0.0)],
            "Snare" => &[(Snare, 0.0)],
            "Rim" => &[(Rim, 0.0)],
            "Clap" => &[(Clap, 0.0)],
            "Toms" => &[(LowTom, 0.0), (MidTom, 0.4), (HighTom, 0.8)],
            "Hi-hat" => &[(ClosedHat, 0.0), (OpenHat, 0.15)],
            "Crash" => &[(Crash, 0.0)],
            // (the break kit's ride has no bell and rings on)
            "Ride" => &[(Ride, 0.0), (RideBell, 0.8)],
            _ => &[
                (Kick, 0.0),
                (ClosedHat, 0.15),
                (Snare, 0.3),
                (OpenHat, 0.45),
            ],
        }
    }

    fn played(name: &str, knobs: Vec<(Param, f32)>, columns: usize) -> Self {
        const RATE: f32 = 48_000.0;
        let seconds = match name {
            "Kick" | "Hi-hat" | "All drums" => 0.6,
            "Rim" => 0.1,
            "Toms" => 1.2,
            "Crash" | "Ride" => 1.6,
            _ => 0.3,
        };
        let mut board = DrumMachine::new(RATE);
        for &(param, value) in &knobs {
            turn_knob(&mut board, param, value);
        }
        // The bus's knobs glide to where they stand
        for _ in 0..(0.05 * RATE) as usize {
            board.render_next();
        }
        let mut strokes = Self::strokes(name).iter().peekable();
        let samples = (seconds * RATE) as usize;
        let mut levels = vec![(f32::MAX, f32::MIN); columns];
        for i in 0..samples {
            while let Some((voice, _)) = strokes.next_if(|(_, at)| at * RATE <= i as f32) {
                board.trigger(*voice, 0.8);
            }
            let (left, right) = board.render_next();
            let level = ((left + right) / (2.5 * PROGRAM_V)).clamp(-1.0, 1.0);
            let (low, high) = &mut levels[i * columns / samples];
            (*low, *high) = (low.min(level), high.max(level));
        }
        Self {
            knobs,
            frame: 0,
            columns: levels,
        }
    }
}

/// A fine line cut into the plate: shadow, and light on its far edge.
fn groove(painter: &egui::Painter, from: Pos2, to: Pos2) {
    let below = vec2(0.0, 1.0);
    let dark = Stroke::new(1.0_f32, Color32::from_black_alpha(90));
    let light = Stroke::new(1.0_f32, LAMPLIGHT.gamma_multiply(0.14));
    painter.line_segment([from, to], dark);
    painter.line_segment([from + below, to + below], light);
}

/// A line that gives off a little light.
fn glow(painter: &egui::Painter, line: Vec<Pos2>, color: Color32, width: f32) {
    let halo = Stroke::new(width * 3.2, color.gamma_multiply(0.13));
    painter.add(Shape::line(line.clone(), halo));
    painter.add(Shape::line(line, Stroke::new(width, color)));
}

/// What lies between a line and the bottom of `rect`, fading downwards.
fn under(line: &[Pos2], rect: Rect, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for (i, &point) in line.iter().enumerate() {
        let high = (rect.bottom() - point.y) / rect.height();
        mesh.colored_vertex(point, color.gamma_multiply(high.clamp(0.0, 1.0)));
        mesh.colored_vertex(pos2(point.x, rect.bottom()), Color32::TRANSPARENT);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n, n - 1, n + 1);
        }
    }
    Shape::mesh(mesh)
}

/// Where to start reading the scope so that the picture holds still: the
/// steepest rise through zero in the first half, which locks onto the
/// fundamental instead of whichever harmonic crosses first.
fn steady(samples: &[f32]) -> usize {
    let rise = |i: usize| samples[i] - samples[i - 1];
    (1..samples.len() / 2)
        .filter(|&i| samples[i - 1] <= 0.0 && samples[i] > 0.0)
        .max_by(|&a, &b| rise(a).total_cmp(&rise(b)))
        .unwrap_or(0)
}

/// The wave as a circle: still and round in silence.
fn wave_ring(painter: &egui::Painter, middle: Pos2, radius: f32, swing: f32, sound: &Sound) {
    const POINTS: usize = 360;
    let samples = sound.scope;
    let half = samples.len() / 2;
    let start = steady(samples);
    let level = |part: f32| {
        let at = start + (part * half as f32) as usize;
        samples.get(at).copied().unwrap_or(0.0).clamp(-1.0, 1.0)
    };
    let line = (0..POINTS).map(|i| {
        let part = i as f32 / POINTS as f32;
        // The last tenth leads back into the first point
        let blend = ((part - 0.9) / 0.1).max(0.0);
        let level = level(part) * (1.0 - blend) + level(0.0) * blend;
        middle + Vec2::angled(part * TAU - PI / 2.0) * (radius + swing * level)
    });
    let line: Vec<Pos2> = line.collect();
    let halo = Stroke::new(6.0_f32, PHOSPHOR.gamma_multiply(0.14));
    painter.add(Shape::closed_line(line.clone(), halo));
    painter.add(Shape::closed_line(line, Stroke::new(1.6_f32, PHOSPHOR)));
}

/// How strong every tone of the sound is, low to the left as in the filter's
/// curve: from 72 dB under full scale to full.
fn tones(painter: &egui::Painter, rect: Rect, sound: &Sound) {
    let n = sound.scope.len();
    if !n.is_power_of_two() || n < 64 || sound.scope.iter().all(|s| s.abs() < 1e-3) {
        return;
    }
    let window = |i: usize| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
    let windowed = sound.scope.iter().enumerate();
    let mut re: Vec<f32> = windowed.map(|(i, s)| s * window(i)).collect();
    let mut im = vec![0.0; n];
    spectral::fft(&mut re, &mut im, false);
    let level = |bin: usize| {
        // A full-scale sine reads 1 through this window
        let size = re[bin].hypot(im[bin]) * 4.0 / n as f32;
        ((20.0 * size.max(1e-6).log10() + 72.0) / 72.0).clamp(0.0, 1.0)
    };
    const COLUMNS: usize = 160;
    let bin = |x: f32| 20.0 * 1000.0_f32.powf(x) / sound.sample_rate * n as f32;
    let line = (0..=COLUMNS).map(|i| {
        let x = i as f32 / COLUMNS as f32;
        let (from, to) = (
            bin(x),
            bin(x + 1.0 / COLUMNS as f32).min(n as f32 / 2.0 - 1.0),
        );
        let first = (from as usize).min(n / 2 - 2);
        let y = if to - from > 1.0 {
            (first..=to as usize).map(level).fold(0.0, f32::max)
        } else {
            let part = (from - first as f32).clamp(0.0, 1.0);
            level(first) * (1.0 - part) + level(first + 1) * part
        };
        rect.left_bottom() + vec2(x, -y) * rect.size()
    });
    let line: Vec<Pos2> = line.collect();
    painter.add(under(&line, rect, PHOSPHOR.gamma_multiply(0.75)));
    let edge = Stroke::new(1.0_f32, PHOSPHOR.gamma_multiply(0.7));
    painter.add(Shape::line(line, edge));
}

/// The sound as one long wave.
fn scope(painter: &egui::Painter, stage: Stage, sound: Option<&Sound>) {
    let window = Rect::from_min_max(stage.at(0.0, 12.0), stage.at(STAGE.x, 226.0));
    well(painter, window);
    let inner = window.shrink(16.0);
    let samples = sound.map_or(&[][..], |sound| sound.scope);
    let half = samples.len() / 2;
    let start = if half > 0 { steady(samples) } else { 0 };
    // Two points a column, the lowest and the highest, so that no peak is lost
    let columns = inner.width() as usize;
    let mut line = Vec::with_capacity(2 * columns);
    for column in 0..columns {
        let part = |i: usize| start + i * half / columns;
        let heard = samples.get(part(column)..part(column + 1).max(part(column) + 1));
        let heard = heard.unwrap_or(&[]).iter();
        let low = heard.clone().fold(f32::MAX, |a, &b| a.min(b));
        let high = heard.fold(f32::MIN, |a, &b| a.max(b));
        let (low, high) = if low > high { (0.0, 0.0) } else { (low, high) };
        for level in [low, high] {
            let y = inner.center().y - level.clamp(-1.0, 1.0) * inner.height() / 2.0;
            line.push(pos2(inner.left() + column as f32, y));
        }
    }
    glow(painter, line, PHOSPHOR, 1.6);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every parameter a host sees stands on exactly one page, once.
    #[test]
    fn every_control_has_one_place() {
        let mut seen = HashSet::new();
        for place in PAGES.iter().flat_map(|page| page.controls) {
            assert!(seen.insert(place.0), "`{}` stands twice", place.0);
        }
        let all: HashSet<_> = host_params::param_defs().iter().map(|d| d.id()).collect();
        assert_eq!(seen, all);
    }

    #[test]
    fn every_control_says_what_it_does() {
        for def in host_params::param_defs() {
            assert!(!help(def.id()).is_empty(), "`{}` says nothing", def.id());
        }
    }

    /// No two controls of a page share a spot, and none leaves the stage.
    #[test]
    fn nothing_overlaps() {
        for page in PAGES {
            let mut taken: Vec<(&str, Rect)> = Vec::new();
            for &Place(id, _, x, y, look) in page.controls {
                let dial = match look {
                    Look::Knob(dial) => dial,
                    Look::Switch => &MEDIUM_DIAL,
                    Look::Ring => continue,
                    Look::Waves | Look::Keys(..) => {
                        let width = match look {
                            Look::Keys(names, width) => width * names.len() as f32 + 4.0,
                            _ => 164.0,
                        };
                        let rect = Rect::from_min_size(pos2(x, y), vec2(width, 28.0));
                        taken.push((id, rect));
                        continue;
                    }
                };
                let corner = pos2(x, y) - vec2(dial.cell.x / 2.0, dial.center);
                taken.push((id, Rect::from_min_size(corner, dial.cell)));
            }
            let stage = Rect::from_min_size(Pos2::ZERO, STAGE);
            for (i, (id, rect)) in taken.iter().enumerate() {
                assert!(
                    stage.contains_rect(*rect),
                    "{id} leaves the stage: {rect:?}"
                );
                for (other, there) in &taken[i + 1..] {
                    let both = rect.shrink(1.0).intersects(*there);
                    assert!(!both, "{id} {rect:?} lies on {other} {there:?}");
                }
            }
        }
    }

    /// However many macros a sound has, each has its knob on its own strip,
    /// under the heading. With all eight they stand as the table says.
    #[test]
    fn the_macros_share_the_stage() {
        let table = PAGES.last().unwrap().controls;
        let stage = Rect::from_min_size(Pos2::ZERO, STAGE);
        for count in 1..=MACROS {
            for i in 0..count {
                let strip = strip(i, count);
                assert!(
                    stage.expand(0.01).contains_rect(strip),
                    "{i} of {count}: {strip:?}"
                );
                let apart = |k| !strip.shrink(1.0).intersects(super::strip(k, count));
                assert!((0..i).all(apart), "{i} of {count} lies on another");
                let Place(_, _, x, y, Look::Knob(dial)) = seat("", strip) else {
                    panic!("a macro is a knob")
                };
                let corner = pos2(x, y) - vec2(dial.cell.x / 2.0, dial.center);
                let cell = Rect::from_min_size(corner, dial.cell);
                let free = strip.with_min_y(strip.top() + 24.0);
                assert!(
                    free.contains_rect(cell),
                    "{i} of {count}: {cell:?} in {free:?}"
                );
                if count == MACROS {
                    assert_eq!((table[i].2, table[i].3), (x, y));
                }
            }
        }
    }

    /// An engine's knobs as they stand.
    struct Still(crate::voice_manager::ParamValues);

    impl ParamHost for Still {
        fn get(&self, index: usize) -> f32 {
            let param = host_params::param_defs()[index].param();
            param.switch_index(param.read(&self.0).unwrap())
        }
        fn set(&self, _: usize, _: f32) {}
        fn begin_gesture(&self, _: usize) {}
        fn end_gesture(&self, _: usize) {}
        fn wiring(&self) -> Wiring {
            self.0.wiring
        }
    }

    /// The page Play draws a knob where the engine has it, also one that a
    /// hand has turned since; and only a sound with macros has the page.
    #[test]
    fn a_macros_lines_go_where_its_knobs_are_heard() {
        let mut vm = crate::voice_manager::VoiceManager::new(48_000.0, 1);
        assert_eq!(
            Panel::new(Arc::new(Still(vm.params))).count(),
            PAGES.len() - 1
        );
        // One that moves nothing here has no strip, and the next keeps its knob
        let song = "macro far=0.5\nmacro bright=0.2 cutoff=200..900\n";
        vm.params.wiring = Wiring::of_state(song).unwrap();
        let panel = Panel::new(Arc::new(Still(vm.params)));
        let places = panel.places(&PAGES[PAGES.len() - 1]);
        assert_eq!(
            places.iter().map(|place| place.0).collect::<Vec<_>>(),
            ["macro2"]
        );

        let growler = crate::patch::FACTORY
            .iter()
            .find(|patch| patch.0 == "Growler");
        crate::patch::load(&mut vm, growler.unwrap().1).unwrap();
        let on_wheel = |param| vm.params.wiring.on_wheel(param);
        assert!(on_wheel(Param::Macro1) && !on_wheel(Param::Macro2));
        Param::Resonance.apply(&mut vm, 0.9);
        for part in [0.0, 0.3, 0.7, 1.0] {
            Param::Macro1.apply(&mut vm, part);
            let panel = Panel::new(Arc::new(Still(vm.params)));
            assert_eq!(panel.count(), PAGES.len());
            assert_eq!(
                panel.is_moved("macro1"),
                part != 0.3,
                "home is where the patch starts it"
            );
            let wiring = vm.params.wiring;
            for wire in wiring.moves(Param::Macro1) {
                let id = panel
                    .defs
                    .iter()
                    .find(|def| def.param() == wire.param)
                    .unwrap()
                    .id();
                let heard = crate::macros::heard(&vm.params, wire.param).unwrap();
                let (drawn, words) = panel.moved_by(&wiring, wire)(&vm.params.macros);
                let there = panel.travel(id).0.of(heard);
                assert!(
                    (drawn - there).abs() < 1e-4,
                    "{id} at {part}: {drawn}, heard at {there}"
                );
                assert!(!words.is_empty());
            }
        }
    }

    /// Longer decay, longer picture; and the picture is not flat.
    #[test]
    fn a_drum_picture_follows_its_knobs() {
        let long = |decay: f32| {
            let hit = Hit::played("Kick", vec![(Param::BdDecay, decay)], 200);
            assert!(hit.columns.iter().any(|&(_, high)| high > 0.3));
            let loud = |&(low, high): &(f32, f32)| high - low > 0.05;
            hit.columns.iter().rposition(loud).unwrap()
        };
        assert!(long(0.9) > long(0.1) + 20, "{} {}", long(0.9), long(0.1));
        let snare = |kit: f32| Hit::played("Snare", vec![(Param::DrumKit, kit)], 200).columns;
        assert!(snare(0.0) != snare(1.0), "both kits draw the same snare");
    }

    /// The cymbals' pictures are not flat, and a longer ring stays up longer.
    #[test]
    fn a_cymbal_picture_follows_its_ring() {
        for (name, decay) in [("Crash", Param::CrashDecay), ("Ride", Param::RideDecay)] {
            let end = |value: f32| {
                let hit = Hit::played(name, vec![(decay, value)], 200);
                let high = hit.columns.iter().fold(0.0f32, |most, c| most.max(c.1));
                assert!(high > 0.05, "{name} is flat: {high}");
                let last = hit.columns[180..].iter();
                last.map(|&(low, high)| high - low).sum::<f32>()
            };
            let (short, long) = (end(0.0), end(1.0));
            assert!(long > 1.3 * short, "{name}: {short} short, {long} long");
        }
    }

    /// A knob is dim when turning it changes nothing in the kit that plays,
    /// and only then.
    #[test]
    fn the_dim_knobs_are_those_the_kit_does_not_use() {
        let page = PAGES.iter().find(|page| page.name == "Drums").unwrap();
        let on_page = |def: &&ParamDef| page.controls.iter().any(|place| place.0 == def.id());
        let defs = host_params::param_defs();
        // The knob, and how far it goes
        let knobs = defs.iter().filter(on_page).filter_map(|def| match def {
            ParamDef::Float(range) => Some((def.id(), def.param(), range.min, range.max)),
            ParamDef::Choice(_) => None,
        });
        let knobs: Vec<(&str, Param, f32, f32)> = knobs.collect();
        for kit in Kit::ALL {
            // Every drum once, with one knob turned and the others half-way
            let hits = |turned: Param, value: f32| {
                let mut board = DrumMachine::new(48_000.0);
                for &(_, param, min, max) in &knobs {
                    turn_knob(&mut board, param, (min + max) / 2.0);
                }
                turn_knob(&mut board, Param::DrumKit, kit as usize as f32);
                turn_knob(&mut board, turned, value);
                for voice in DrumVoice::ALL {
                    if voice != DrumVoice::OpenHat {
                        board.trigger(voice, 0.8);
                    }
                }
                let sample = |i| {
                    if i == 2000 {
                        board.trigger(DrumVoice::OpenHat, 0.8);
                    }
                    board.render_next()
                };
                (0..6000).map(sample).collect::<Vec<_>>()
            };
            for &(id, param, min, max) in &knobs {
                let heard = hits(param, min) != hits(param, max);
                assert_eq!(uses(kit, id), heard, "{id} in {kit:?}");
            }
        }
    }

    /// Dragging the volume in the bar turns the synth's volume.
    #[test]
    fn the_bar_turns_the_volume() {
        let values = host_params::param_defs();
        let values = values.iter().map(|d| d.default_value()).collect();
        let shelf = Arc::new(Shelf(std::sync::Mutex::new(values)));
        let mut panel = Panel::new(shelf.clone());
        let volume = panel.index_of["volume"];
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 58.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let bar = egui::CentralPanel::default().frame(egui::Frame::NONE);
                bar.show(ctx, |ui| {
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(layout, |ui| panel.volume(ui));
                });
            });
            shelf.get(volume)
        };
        let knob = pos2(400.0 - BAR_DIAL.cell.x / 2.0, 29.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let before = frame(vec![egui::Event::PointerMoved(knob)]);
        frame(vec![button(knob, true)]);
        let lower = knob + vec2(0.0, 20.0);
        frame(vec![egui::Event::PointerMoved(lower)]);
        let after = frame(vec![button(lower, false)]);
        assert!(after < before - 0.05, "{before} became {after}");
    }

    /// Echo Time does nothing while Sync is on, and says so.
    #[test]
    fn sync_takes_the_echo_time_out() {
        let values = host_params::param_defs();
        let values = values.iter().map(|d| d.default_value()).collect();
        let shelf = Arc::new(Shelf(std::sync::Mutex::new(values)));
        let panel = Panel::new(shelf.clone());
        assert!(!panel.by_beat("echo_time"));
        shelf.set(panel.index_of["echo_beats"], 1.0);
        assert!(panel.by_beat("echo_time") && !panel.by_beat("echo_feedback"));
    }

    /// A host with a song that starts with every knob at 0.3.
    struct Singing(Shelf);

    impl ParamHost for Singing {
        fn get(&self, index: usize) -> f32 {
            self.0.get(index)
        }
        fn set(&self, index: usize, value: f32) {
            self.0.set(index, value);
        }
        fn begin_gesture(&self, _index: usize) {}
        fn end_gesture(&self, _index: usize) {}
        fn home(&self, _index: usize) -> Option<f32> {
            Some(0.3)
        }
    }

    /// Over a song, a double-click puts a knob where the song starts, and there
    /// it is no longer brass.
    #[test]
    fn a_double_click_puts_a_knob_where_the_song_starts() {
        let values = host_params::param_defs();
        let values = values.iter().map(|d| d.default_value()).collect();
        let shelf = Shelf(std::sync::Mutex::new(values));
        let mut panel = Panel::new(Arc::new(Singing(shelf)));
        assert!(panel.is_moved("volume"));
        let ctx = egui::Context::default();
        let knob = pos2(400.0 - BAR_DIAL.cell.x / 2.0, 29.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: knob,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = [
            vec![egui::Event::PointerMoved(knob)],
            vec![button(true)],
            vec![button(false)],
            vec![button(true)],
            vec![button(false)],
        ];
        for (i, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 58.0))),
                time: Some(0.05 * i as f64),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let bar = egui::CentralPanel::default().frame(egui::Frame::NONE);
                bar.show(ctx, |ui| {
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(layout, |ui| panel.volume(ui));
                });
            });
        }
        assert_eq!(panel.get("volume"), 0.3);
        assert!(!panel.is_moved("volume"));
    }

    /// Writes down which knob is taken (true) and let go of.
    #[derive(Default)]
    struct Gestures(std::sync::Mutex<Vec<(usize, bool)>>);

    impl ParamHost for Gestures {
        fn get(&self, index: usize) -> f32 {
            host_params::param_defs()[index].default_value()
        }
        fn set(&self, _index: usize, _value: f32) {}
        fn begin_gesture(&self, index: usize) {
            self.0.lock().unwrap().push((index, true));
        }
        fn end_gesture(&self, index: usize) {
            self.0.lock().unwrap().push((index, false));
        }
    }

    /// The gesture of a knob ends once: when the next knob is taken, or when
    /// the panel is told to let go.
    #[test]
    fn a_knob_is_let_go_of_once() {
        let host = Arc::new(Gestures::default());
        let mut panel = Panel::new(host.clone());
        for value in [900.0, 1000.0] {
            panel.set("cutoff", value);
        }
        panel.set("drive", 0.5);
        panel.let_go();
        panel.let_go();
        let [cutoff, drive] = ["cutoff", "drive"].map(|id| panel.index_of[id]);
        let said = host.0.lock().unwrap();
        let want = [
            (cutoff, true),
            (cutoff, false),
            (drive, true),
            (drive, false),
        ];
        assert_eq!(said[..], want);
    }

    struct Shelf(std::sync::Mutex<Vec<f32>>);

    impl ParamHost for Shelf {
        fn get(&self, index: usize) -> f32 {
            self.0.lock().unwrap()[index]
        }
        fn set(&self, index: usize, value: f32) {
            self.0.lock().unwrap()[index] = value;
        }
        fn begin_gesture(&self, _index: usize) {}
        fn end_gesture(&self, _index: usize) {}
    }

    /// Turning the drive of all drums changes all the pictures. Each frame
    /// plays one, and they have caught up as many frames later.
    #[test]
    fn the_drum_pictures_take_turns() {
        let values = host_params::param_defs();
        let values = values.iter().map(|d| d.default_value()).collect();
        let shelf = Arc::new(Shelf(std::sync::Mutex::new(values)));
        let mut panel = Panel::new(shelf.clone());
        panel.open(Panel::pages().position(|name| name == "Drums").unwrap());
        let drive = panel.index_of["dr_drive"];
        let ctx = egui::Context::default();
        let mut frame = |turn: Option<f32>| {
            if let Some(value) = turn {
                shelf.set(drive, value);
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, STAGE)),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let frame = egui::Frame::NONE;
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                    let rect = ui.max_rect();
                    panel.show(ui, rect, None);
                });
            });
            let drive = shelf.get(drive);
            let fresh = |hit: &&Hit| hit.knobs.contains(&(Param::DrumDrive, drive));
            panel.hits.iter().filter(fresh).count()
        };
        let all = PAGES[3].groups.len();
        assert_eq!(frame(None), all, "all are there when the page opens");
        assert_eq!(frame(Some(0.5)), 1);
        for fresh in 2..=all {
            assert_eq!(frame(None), fresh);
        }
        // What the keys play is no reason to play them again
        let mut knobs = panel.hits.iter().flat_map(|hit| &hit.knobs);
        assert!(knobs.all(|knob| knob.0 != Param::DrumKeys));
    }

    #[test]
    fn a_silent_scope_draws_a_circle_and_a_loud_one_holds_still() {
        assert_eq!(steady(&[0.0; 2048]), 0);
        let wave: Vec<f32> = (0..2048).map(|i| (i as f32 * TAU / 200.0).sin()).collect();
        let start = steady(&wave);
        assert!(wave[start - 1] <= 0.0 && wave[start] > 0.0);
        let level = |by: usize| wave[start + by];
        assert!(level(50) > 0.99 && level(150) < -0.99);
    }
}
