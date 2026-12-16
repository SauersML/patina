use eframe::egui::epaint::Mesh;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Rect, RichText,
    Sense, Shape, Stroke, TextureOptions, Vec2,
};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::Duration;

use crate::aurora_gpu;
use crate::chorus::ChorusMode;
use crate::oscillator::{CircuitModel, Waveform};
use crate::panel_render;
use crate::song::{Curve, Param};
use crate::voice_manager::{ParamValues, VoiceManager, SCOPE_LEN};

// The design system and widget set live in crate::panel, shared with the
// plugin editor (src/editor.rs) so every surface speaks the same language.
use crate::panel::{
    card, drum_glyph, fmt_hz, fmt_pct, fmt_time, fmt_x, gloss_fill, gr_meter, gr_needle_step,
    gradient_quad, knob, knob_sized, legend, rail_shapes, rotary_switch, segmented, step_button,
    sublegend, tracked, vseparator, waveform_selector, Textures, BG0, BG2, BG2_HOVER, CYAN,
    CYAN_BRIGHT, EBONY, EBONY_EDGE, GLASS_RECTS, GPU_ON, HAIRLINE, HAIRLINE_HI, INSET, IVORY,
    IVORY_SHADE, TOUCH, TOUCH_DEEP, TOUCH_HI, TOUCH_INK, TXT, TXT_LOW, TXT_MID, WELL_LINE,
    WELL_TXT, WELL_TXT_HOVER,
};

mod sounds;

/// The size the window opens with, and the smallest it can be made.
pub const WINDOW: [f32; 2] = [1380.0, 980.0];
pub const WINDOW_MIN: [f32; 2] = [1000.0, 640.0];

const OCTAVES: usize = 3;
const WHITE_KEY_INDICES: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
const BLACK_KEY_INDICES: [usize; 5] = [1, 3, 6, 8, 10];

/// The right-hand 909 pad grid on the QWERTY keyboard, mirrored as
/// clickable pads beside the piano: (drum name, key hint, key, base
/// velocity, ghost). Top row K L ; ' sits over bottom row , . / — hats
/// and colors above, kick/snare/clap backbone below. Shift is the accent
/// line; the ' pad is a ghost snare for rolls. Pads carry pictographic
/// glyphs, not abbreviations.
///
/// The name is the pad's ONLY identity: which envelope lights it and
/// which note it puts on the trigger bus both come from
/// `drums::DrumVoice`. These rows used to carry a hand-written index
/// into `activity()` as well, which is a second opinion about what "CH"
/// means — a pad could glow with one voice's VCA while striking another.
const PAD_TOP: [(&str, &str, Key, f32, bool); 4] = [
    ("CH", "K", Key::K, 0.7, false),
    ("OH", "L", Key::L, 0.7, false),
    ("RS", ";", Key::Semicolon, 0.75, false),
    ("SD", "'", Key::Quote, 0.35, true),
];
const PAD_BOTTOM: [(&str, &str, Key, f32, bool); 3] = [
    ("BD", ",", Key::Comma, 0.85, false),
    ("SD", ".", Key::Period, 0.8, false),
    ("CP", "/", Key::Slash, 0.8, false),
];

/// A pad's slot in `DrumMachine::activity()`, from its name. Unknown
/// names (which the pad tables never hold) fall back to the kick's slot.
fn pad_activity_index(name: &str) -> usize {
    crate::drums::DrumVoice::from_name(name).map_or(0, |v| v.pad_index())
}

/// Reused display data. Copy under one short engine lock, then release it
/// before calculating meters, laying out controls, or drawing waveforms.
struct DisplaySnapshot {
    params: ParamValues,
    scope: [f32; SCOPE_LEN],
    scope_len: usize,
    notes: [bool; 128],
    drums: [f32; crate::drums::DrumVoice::COUNT],
    /// The bus compressor's control voltage: what its meter reads.
    comp_gr: f32,
    /// The channel whose sound the next key plays.
    keys: u16,
}

impl DisplaySnapshot {
    fn new() -> Self {
        Self {
            params: ParamValues::default(),
            scope: [0.0; SCOPE_LEN],
            scope_len: 0,
            notes: [false; 128],
            drums: [0.0; crate::drums::DrumVoice::COUNT],
            comp_gr: 0.0,
            keys: 0,
        }
    }

    fn capture(&mut self, vm: &VoiceManager) {
        self.params = vm.params;
        self.notes = vm.held_note_states();
        self.drums = vm.drum_activity();
        self.comp_gr = vm.comp_gain_reduction_db();
        self.keys = vm.keys_channel();
        let (a, b) = vm.scope.as_slices();
        self.scope[..a.len()].copy_from_slice(a);
        self.scope[a.len()..a.len() + b.len()].copy_from_slice(b);
        self.scope_len = a.len() + b.len();
    }

    /// Is there anything to see on the scope or the drum pads?
    fn sounding(&self) -> bool {
        let scope = &self.scope[..self.scope_len];
        scope.iter().chain(&self.drums).any(|v| v.abs() > AUDIBLE)
    }
}

/// -60 dB: a tenth of a pixel on the scope.
pub const AUDIBLE: f32 = 1e-3;

/// What the audio callback last saw of the panel.
pub type Seen = Option<(ParamValues, [bool; 128])>;

/// The doorbell of the sleeping window. The audio callback rings it when a
/// song or a MIDI keyboard moves the panel, or when there is sound to draw.
/// It never waits for whoever answers, and whoever answers never takes the
/// engine.
#[derive(Default)]
pub struct Doorbell {
    changed: AtomicBool,
    loud: AtomicBool,
}

impl Doorbell {
    /// From the audio callback, while it holds the engine anyway.
    pub fn ring(&self, vm: &VoiceManager, seen: &mut Seen, loud: bool) {
        let now = Some((vm.params, vm.held_note_states()));
        if *seen != now {
            *seen = now;
            self.changed.store(true, AtomicOrdering::Relaxed);
        }
        if loud {
            self.loud.store(true, AtomicOrdering::Relaxed);
        }
    }

    /// Has it rung since the last call, and what for: (changed, loud).
    fn rung(&self) -> (bool, bool) {
        let take = |bell: &AtomicBool| bell.swap(false, AtomicOrdering::Relaxed);
        (take(&self.changed), take(&self.loud))
    }

    /// Wakes the window when it rings.
    pub fn answer(self: Arc<Self>, ctx: egui::Context) {
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(50));
            match self.rung() {
                (true, _) => ctx.request_repaint(),
                (_, true) => ctx.request_repaint_after(Duration::from_millis(50)),
                _ => {}
            }
        });
    }
}

struct Chosen {
    name: String,
    text: String,
    /// The controls as the patch has them.
    set: ParamValues,
}

pub struct SynthUI {
    /// The tracks the keyboard can play (`--keys`).
    offers: Vec<crate::keys::Offer>,
    /// The notes of the song's vocal, and whether they are shown in place of
    /// the knobs.
    tuner: Option<crate::tune::roll::Page>,
    tuner_open: bool,
    current_octave: i32,
    volume: f32,
    waveform: Waveform,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    filter_cutoff: f32,
    filter_resonance: f32,
    filter_drive: f32,
    filter_saturation: f32,
    hpf_cutoff: f32,
    fuzz: f32,
    noise: f32,
    spring: f32,
    echo: f32,
    echo_time: f32,
    echo_feedback: f32,
    glide: f32,
    sub: f32,
    osc2_wave: Waveform,
    osc2_pitch: f32,
    osc2_level: f32,
    osc3_wave: Waveform,
    osc3_pitch: f32,
    osc3_level: f32,
    circuit: CircuitModel,
    key_track: f32,
    osc_fm: f32,
    sync: bool,
    ring: f32,
    pulse_width: f32,
    lfo_rate: f32,
    lfo_shape: f32,
    lfo_pitch: f32,
    lfo_filter: f32,
    lfo_pwm: f32,
    detune: f32,
    fenv_amount: f32,
    fenv_attack: f32,
    fenv_decay: f32,
    fenv_sustain: f32,
    fenv_release: f32,
    active_mouse_note: Option<u8>,
    /// The patch last chosen or saved.
    patch: Option<Chosen>,
    /// What the patch menu found in patches/ when it was opened.
    saved: Vec<(String, String)>,
    save_error: Option<String>,
    voice_manager: Arc<Mutex<VoiceManager>>,
    chorus_rate: f32,
    chorus_depth: f32,
    chorus_mode: ChorusMode,
    reverb_decay: f32,
    reverb_wet: f32,
    tape_wow: f32,
    tape_flutter: f32,
    tape_drive: f32,
    tape_age: f32,
    // The mix-bus compressor (mirrors ParamValues; switches as positions)
    comp_in: bool,
    comp_threshold: f32,
    comp_ratio: usize,
    comp_attack: usize,
    comp_release: usize,
    comp_makeup: f32,
    comp_mix: f32,
    comp_sc_hpf: f32,
    /// Where the gain-reduction meter's needle is, and how fast it swings.
    comp_needle: f32,
    comp_needle_vel: f32,
    // The rhythm section's panel (mirrors ParamValues like everything else)
    bd_level: f32,
    bd_tune: f32,
    bd_attack: f32,
    bd_decay: f32,
    bd_sweep: f32,
    bd_drive: f32,
    sd_level: f32,
    sd_tune: f32,
    sd_tone: f32,
    sd_snappy: f32,
    sd_decay: f32,
    rs_level: f32,
    rs_tune: f32,
    cp_level: f32,
    cp_decay: f32,
    hh_level: f32,
    hh_tune: f32,
    hh_metal: f32,
    ch_decay: f32,
    oh_decay: f32,
    dr_drive: f32,
    dr_kit: f32,
    /// QWERTY keys currently sounding, mapped to the MIDI note each one
    /// started (so note-off always matches, even if the octave changed).
    pressed_keys: HashMap<Key, u8>,
    /// Drum-pad keys currently held (edge detection only — drum voices
    /// are one-shots with no note-off).
    pressed_drum_keys: HashSet<Key>,
    /// Which on-screen pad the mouse is currently striking.
    mouse_pad_down: Option<usize>,
    /// Strike flash for the ghost-snare pad: it shares the snare VOICE,
    /// so lighting it from voice activity would double-light with the
    /// main snare pad — it flashes only on its own strikes.
    ghost_flash: f32,
    theme_applied: bool,
    /// There is no sound output; the scope says so.
    sound_missing: bool,
    notes_active: bool,
    display: DisplaySnapshot,
    textures: Option<Textures>,
    /// Slow-smoothed engine signals feeding the sky: loudness, filter
    /// openness, and an integrated cloud-drift phase.
    mood_energy: f32,
    mood_bright: f32,
    sky_phase: f32,
    /// Seconds the sky has moved for; it rests while the window sleeps.
    sky_time: f32,
    /// Resize debounce: the backdrop rebakes once the size holds still.
    pending_size: [usize; 2],
    size_stable_frames: u32,
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

/// Rotary control in the language of hardware panel legends: etched tick
/// marks, a dome-shaded cap, a thin amber value arc (grown from 12 o'clock
/// for bipolar ranges), and a quiet tabular readout. Drag vertically or
/// scroll; Shift for fine control; double-click to reset.
/// A knob bound to a `Param`: range and taper come from THE range table
/// (`Param::range`), and changes flow through `Param::apply` — the same
/// path songs, patches, and MIDI use. The UI is just another performer.
fn param_knob(
    ui: &mut egui::Ui,
    vm: &Arc<Mutex<VoiceManager>>,
    label: &str,
    param: Param,
    value: &mut f32,
    fmt: impl Fn(f32) -> String,
) {
    let (lo, hi, curve) = param.knob_range();
    if knob(ui, label, value, lo, hi, || home(vm, param), curve == Curve::Log, fmt) {
        param.apply(&mut vm.lock(), *value);
    }
}

/// Where a double-click puts a knob: where the song starts with it, or without a
/// song where Init has it. The panel's reset position is the power-on patch, not
/// a second list of defaults.
fn home(vm: &Mutex<VoiceManager>, param: Param) -> f32 {
    let song = vm.lock().song_start(param);
    song.or_else(|| crate::patch::init_value(param)).unwrap_or(param.knob_range().0)
}

/// Compact knob bound to a `Param` — the rhythm card's 21 controls fit a
/// single row only at this density.
fn param_knob_sm(
    ui: &mut egui::Ui,
    vm: &Arc<Mutex<VoiceManager>>,
    label: &str,
    param: Param,
    value: &mut f32,
) {
    let (lo, hi, curve) = param.knob_range();
    if knob_sized(
        ui,
        label,
        value,
        lo,
        hi,
        || home(vm, param),
        curve == Curve::Log,
        fmt_pct,
        true,
    ) {
        param.apply(&mut vm.lock(), *value);
    }
}

/// The way to the notes of the song's vocal, and back to the knobs.
fn tuner_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (cell, response) = ui.allocate_exact_size(vec2(58.0, 24.0), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(cell, CornerRadius::same(6), INSET);
    painter.rect_stroke(
        cell,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, WELL_LINE),
        egui::StrokeKind::Inside,
    );
    if open {
        gloss_fill(painter, cell.shrink(3.0), 5.0);
    }
    let color = match (open, response.hovered()) {
        (true, _) => TOUCH_INK,
        (false, true) => WELL_TXT_HOVER,
        (false, false) => WELL_TXT,
    };
    let font = FontId::proportional(10.5);
    painter.text(cell.center(), Align2::CENTER_CENTER, "Tuner", font, color);
    response.on_hover_text(if open {
        "back to the knobs"
    } else {
        "the notes of the song's vocal, to be moved by hand"
    })
}

impl SynthUI {
    /// The window of a synth without a song. Hardware powers on IN a state —
    /// the Polymoog test sheet notes "Preset 8 always comes on first". Patina
    /// comes on in Init.
    pub fn new(voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        let mut ui = Self::over_a_song(voice_manager);
        // Push the UI defaults into the engine so what you see is what you hear
        ui.apply_all_settings();
        let (name, text) = crate::patch::FACTORY[0];
        ui.select_patch(name, text);
        ui
    }

    /// The window over an engine that has a song. It moves nothing, because the
    /// song starts from the settings its render starts from: the controls show
    /// what the engine has, and no patch is lit.
    pub fn over_a_song(voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        let mut display = DisplaySnapshot::new();
        let offers = {
            let vm = voice_manager.lock();
            display.capture(&vm);
            vm.keys_offers().to_vec()
        };
        Self {
            voice_manager,
            offers,
            tuner: None,
            tuner_open: false,
            current_octave: 4,
            volume: 0.5,
            waveform: Waveform::Sawtooth,
            attack: 0.1,
            decay: 0.1,
            sustain: 0.7,
            release: 0.2,
            filter_cutoff: 15000.0,
            filter_resonance: 0.0,
            filter_drive: 1.0,
            filter_saturation: 1.0,
            hpf_cutoff: 16.0,
            fuzz: 0.0,
            noise: 0.0,
            spring: 0.0,
            echo: 0.0,
            echo_time: 0.5,
            echo_feedback: 0.35,
            glide: 0.0,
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
            lfo_rate: 1.0,
            lfo_shape: 0.5,
            lfo_pitch: 0.0,
            lfo_filter: 0.0,
            lfo_pwm: 0.0,
            detune: 7.0,
            fenv_amount: 0.0,
            fenv_attack: 0.005,
            fenv_decay: 0.3,
            fenv_sustain: 0.0,
            fenv_release: 0.3,
            active_mouse_note: None,
            patch: None,
            saved: Vec::new(),
            save_error: None,
            chorus_rate: 0.5,
            chorus_depth: 0.3,
            chorus_mode: ChorusMode::Off,
            reverb_decay: 0.5,
            reverb_wet: 0.5,
            tape_wow: 0.0,
            tape_flutter: 0.0,
            tape_drive: 0.0,
            tape_age: 0.0,
            comp_in: false,
            comp_threshold: -20.0,
            comp_ratio: 1,
            comp_attack: 4,
            comp_release: 4,
            comp_makeup: 0.0,
            comp_mix: 1.0,
            comp_sc_hpf: 20.0,
            comp_needle: 0.0,
            comp_needle_vel: 0.0,
            // 909 panel defaults, mirroring ParamValues::default()
            bd_level: 0.8,
            bd_tune: 0.35,
            bd_attack: 0.5,
            bd_decay: 0.45,
            bd_sweep: 0.5,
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
            dr_kit: 0.0,
            pressed_keys: HashMap::new(),
            pressed_drum_keys: HashSet::new(),
            mouse_pad_down: None,
            ghost_flash: 0.0,
            theme_applied: false,
            sound_missing: false,
            notes_active: false,
            display,
            textures: None,
            mood_energy: 0.0,
            mood_bright: 1.0,
            sky_phase: 0.0,
            sky_time: 0.0,
            pending_size: [0, 0],
            size_stable_frames: 0,
        }
    }

    fn select_patch(&mut self, name: &str, text: &str) {
        let mut vm = self.voice_manager.lock();
        if crate::patch::load(&mut vm, text).is_ok() {
            self.patch = Some(Chosen {
                name: name.to_string(),
                text: text.to_string(),
                set: vm.params,
            });
            self.display.params = vm.params;
        }
    }

    /// Is this the patch last chosen? The name alone does not say: an edited
    /// patches/ember.patch is not the factory's.
    fn is_chosen(&self, name: &str, text: &str) -> bool {
        self.patch
            .as_ref()
            .is_some_and(|p| p.name == name && p.text == text)
    }

    /// Is every control still where the chosen patch has it? A knob, a song
    /// or a MIDI controller may have moved one since. The octave is where the
    /// hands are, not part of the sound.
    fn patch_untouched(&self) -> bool {
        let level = |p: ParamValues| ParamValues {
            ui_octave: 0.0,
            ..p
        };
        self.patch
            .as_ref()
            .is_some_and(|p| level(p.set) == level(self.display.params))
    }

    fn apply_all_settings(&self) {
        let mut vm = self.voice_manager.lock();
        vm.set_waveform(self.waveform);
        vm.set_volume(self.volume);
        vm.set_detune(self.detune);
        vm.set_attack(self.attack);
        vm.set_decay(self.decay);
        vm.set_sustain(self.sustain);
        vm.set_release(self.release);
        vm.set_filter_env_amount(self.fenv_amount);
        vm.set_filter_attack(self.fenv_attack);
        vm.set_filter_decay(self.fenv_decay);
        vm.set_filter_sustain(self.fenv_sustain);
        vm.set_filter_release(self.fenv_release);
        vm.set_filter_cutoff(self.filter_cutoff);
        vm.set_filter_resonance(self.filter_resonance);
        vm.set_filter_drive(self.filter_drive);
        vm.set_filter_saturation(self.filter_saturation);
        vm.set_hpf_cutoff(self.hpf_cutoff);
        vm.set_fuzz(self.fuzz);
        vm.set_noise(self.noise);
        vm.set_spring(self.spring);
        vm.set_echo(self.echo);
        vm.set_echo_time(self.echo_time);
        vm.set_echo_feedback(self.echo_feedback);
        vm.set_glide(self.glide);
        vm.set_sub(self.sub);
        vm.set_osc_wave(1, self.osc2_wave);
        vm.set_osc_pitch(1, self.osc2_pitch);
        vm.set_osc_level(1, self.osc2_level);
        vm.set_osc_wave(2, self.osc3_wave);
        vm.set_osc_pitch(2, self.osc3_pitch);
        vm.set_osc_level(2, self.osc3_level);
        vm.set_circuit(self.circuit);
        vm.set_key_track(self.key_track);
        vm.set_osc_fm(self.osc_fm);
        vm.set_sync(self.sync);
        vm.set_ring(self.ring);
        vm.set_pulse_width(self.pulse_width);
        vm.set_lfo_rate(self.lfo_rate);
        vm.set_lfo_shape(self.lfo_shape);
        vm.set_lfo_pitch(self.lfo_pitch);
        vm.set_lfo_filter(self.lfo_filter);
        vm.set_lfo_pwm(self.lfo_pwm);
        vm.set_reverb_decay(self.reverb_decay);
        vm.set_reverb_wet(self.reverb_wet);
        vm.set_chorus_mode(self.chorus_mode);
        vm.set_chorus_rate(self.chorus_rate);
        vm.set_chorus_depth(self.chorus_depth);
        vm.set_tape_wow(self.tape_wow);
        vm.set_tape_flutter(self.tape_flutter);
        vm.set_tape_drive(self.tape_drive);
        vm.set_tape_age(self.tape_age);
        vm.set_comp_in(if self.comp_in { 1.0 } else { 0.0 });
        vm.set_comp_threshold(self.comp_threshold);
        vm.set_comp_ratio(Param::CompRatio.switch_value(self.comp_ratio as f32));
        vm.set_comp_attack(self.comp_attack as f32);
        vm.set_comp_release(self.comp_release as f32);
        vm.set_comp_makeup(self.comp_makeup);
        vm.set_comp_mix(self.comp_mix);
        vm.set_comp_sc_hpf(self.comp_sc_hpf);
    }

    fn apply_theme(ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.button_padding = vec2(10.0, 4.0);

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = BG0;
        v.override_text_color = Some(TXT);
        v.widgets.inactive.bg_fill = BG2;
        v.widgets.hovered.bg_fill = BG2_HOVER;
        v.widgets.active.bg_fill = INSET;
        v.widgets.inactive.corner_radius = CornerRadius::same(6);
        v.widgets.hovered.corner_radius = CornerRadius::same(6);
        v.widgets.active.corner_radius = CornerRadius::same(6);
        v.widgets.open.corner_radius = CornerRadius::same(6);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TXT_MID);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TXT);
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TOUCH);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, HAIRLINE);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, HAIRLINE_HI);
        v.selection.bg_fill = Color32::from_rgb(0x10, 0x3a, 0x46);
        v.selection.stroke = Stroke::new(1.0_f32, TOUCH);

        ctx.set_style(style);
    }

    /// Tell the player whether there is a sound output.
    pub fn set_sound_missing(&mut self, missing: bool) {
        self.sound_missing = missing;
    }

    /// The song has a vocal, and this page edits its notes.
    pub fn set_tuner(&mut self, page: crate::tune::roll::Page, open: bool) {
        self.tuner = Some(page);
        self.tuner_open = open;
    }

    /// The note editor's phrases go to this booth from now on.
    pub fn move_tuner_to(&mut self, booth: std::sync::Arc<crate::tune::booth::Booth>) {
        if let Some(page) = &mut self.tuner {
            page.move_to(booth);
        }
    }

    /// The window closes: see to it that no edit is lost.
    pub fn leave(&mut self) {
        if let Some(Err(e)) = self.tuner.as_mut().map(|page| page.leave()) {
            eprintln!("the tuner's unsaved edits: {e}");
        }
    }

    /// Announce that the WGSL sky/glass pipeline is installed; the CPU
    /// frost path then stays dormant as a fallback.
    pub fn set_gpu_available(&mut self, on: bool) {
        GPU_ON.store(on, AtomicOrdering::Relaxed);
    }

    /// Bake (or rebake) the raster layers. The backdrop renders at window
    /// size; frost panels derive from it, so they are dropped with it. A
    /// resize debounce keeps drag-resizing cheap. When the GPU pipeline is
    /// live, the backdrop bake shrinks to a placeholder — only the wood and
    /// knob sprites are needed.
    fn ensure_textures(&mut self, ctx: &egui::Context) {
        if GPU_ON.load(AtomicOrdering::Relaxed) {
            if self.textures.is_none() {
                let rgb = panel_render::render_backdrop(8, 8);
                let backdrop = ctx.load_texture(
                    "patina-backdrop",
                    panel_render::backdrop_image(8, 8, &rgb),
                    TextureOptions::LINEAR,
                );
                self.textures = Some(Textures {
                    backdrop,
                    backdrop_rgb: rgb,
                    backdrop_size: [8, 8],
                    frost: HashMap::new(),
                });
            }
            return;
        }
        let screen = ctx.screen_rect();
        let size = [
            (screen.width().max(320.0)) as usize,
            (screen.height().max(240.0)) as usize,
        ];
        let stale = match &self.textures {
            None => true,
            Some(t) => {
                (t.backdrop_size[0] as i32 - size[0] as i32).abs() > 8
                    || (t.backdrop_size[1] as i32 - size[1] as i32).abs() > 8
            }
        };
        if !stale {
            return;
        }
        if self.pending_size == size {
            self.size_stable_frames += 1;
        } else {
            self.pending_size = size;
            self.size_stable_frames = 0;
        }
        // First bake happens immediately; rebakes wait for a stable size
        if self.textures.is_some() && self.size_stable_frames < 12 {
            ctx.request_repaint();
            return;
        }

        let rgb = panel_render::render_backdrop(size[0], size[1]);
        let backdrop = ctx.load_texture(
            "patina-backdrop",
            panel_render::backdrop_image(size[0], size[1], &rgb),
            TextureOptions::LINEAR,
        );
        self.textures = Some(Textures {
            backdrop,
            backdrop_rgb: rgb,
            backdrop_size: size,
            frost: HashMap::new(),
        });
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        if !self.theme_applied {
            Self::apply_theme(ctx);
            // Claim keyboard focus at launch: apps started from a
            // terminal otherwise leave key events with the terminal
            // until the window is clicked — "the keys don't work"
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.theme_applied = true;
        }
        // A minimized window needs no textures, shader passes or panel layout.
        // Input on restore causes a new frame immediately.
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.release_window_notes();
            return;
        }
        self.ensure_textures(ctx);

        // A display refresh never waits for an audio buffer. Retain the
        // previous snapshot when audio owns the engine; controls and notes
        // still use their normal write path when the player interacts.
        if let Some(vm) = self.voice_manager.try_lock() {
            self.display.capture(&vm);
        }
        // Delayed repaints make egui's stable_dt use its 60 Hz prediction.
        // Use elapsed time so metering and fades keep their duration at 10/30 Hz.
        let since = ctx.input(|i| i.unstable_dt);
        let dt = since.clamp(0.0, 0.25);
        // The sky rests while the window sleeps: a lone frame, such as the
        // once-a-second look for MIDI keyboards, does not nudge it
        let drift = if since < 0.15 { dt } else { 0.0 };

        // Pull the engine's canonical parameter values so the controls follow
        // song automation (and any other source) live
        {
            let p = self.display.params;
            self.volume = p.volume;
            self.waveform = p.waveform;
            self.attack = p.attack;
            self.decay = p.decay;
            self.sustain = p.sustain;
            self.release = p.release;
            self.filter_cutoff = p.cutoff;
            self.filter_resonance = p.resonance;
            self.filter_drive = p.drive;
            self.filter_saturation = p.saturation;
            self.hpf_cutoff = p.hpf_cutoff;
            self.fuzz = p.fuzz;
            self.noise = p.noise;
            self.spring = p.spring;
            self.echo = p.echo;
            self.echo_time = p.echo_time;
            self.echo_feedback = p.echo_feedback;
            self.glide = p.glide;
            self.sub = p.sub;
            self.osc2_wave = p.osc2_wave;
            self.osc2_pitch = p.osc2_pitch;
            self.osc2_level = p.osc2_level;
            self.osc3_wave = p.osc3_wave;
            self.osc3_pitch = p.osc3_pitch;
            self.osc3_level = p.osc3_level;
            self.circuit = p.circuit;
            self.key_track = p.key_track;
            self.osc_fm = p.osc_fm;
            self.sync = p.sync;
            self.ring = p.ring;
            self.pulse_width = p.pulse_width;
            self.lfo_rate = p.lfo_rate;
            self.lfo_shape = p.lfo_shape;
            self.lfo_pitch = p.lfo_pitch;
            self.lfo_filter = p.lfo_filter;
            self.lfo_pwm = p.lfo_pwm;
            self.detune = p.detune;
            self.fenv_amount = p.filter_env_amount;
            self.fenv_attack = p.filter_attack;
            self.fenv_decay = p.filter_decay;
            self.fenv_sustain = p.filter_sustain;
            self.fenv_release = p.filter_release;
            self.reverb_decay = p.reverb_decay;
            self.reverb_wet = p.reverb_wet;
            self.chorus_mode = p.chorus_mode;
            self.chorus_rate = p.chorus_rate;
            self.chorus_depth = p.chorus_depth;
            self.tape_wow = p.tape_wow;
            self.tape_flutter = p.tape_flutter;
            self.tape_drive = p.tape_drive;
            self.tape_age = p.tape_age;
            self.comp_in = p.comp_in >= 1.0;
            self.comp_threshold = p.comp_threshold;
            self.comp_ratio = Param::CompRatio.switch_index(p.comp_ratio) as usize;
            self.comp_attack = p.comp_attack as usize;
            self.comp_release = p.comp_release as usize;
            self.comp_makeup = p.comp_makeup;
            self.comp_mix = p.comp_mix;
            self.comp_sc_hpf = p.comp_sc_hpf;
            self.bd_level = p.bd_level;
            self.bd_tune = p.bd_tune;
            self.bd_attack = p.bd_attack;
            self.bd_decay = p.bd_decay;
            self.bd_sweep = p.bd_sweep;
            self.bd_drive = p.bd_drive;
            self.sd_level = p.sd_level;
            self.sd_tune = p.sd_tune;
            self.sd_tone = p.sd_tone;
            self.sd_snappy = p.sd_snappy;
            self.sd_decay = p.sd_decay;
            self.rs_level = p.rs_level;
            self.rs_tune = p.rs_tune;
            self.cp_level = p.cp_level;
            self.cp_decay = p.cp_decay;
            self.hh_level = p.hh_level;
            self.hh_tune = p.hh_tune;
            self.hh_metal = p.hh_metal;
            self.ch_decay = p.ch_decay;
            self.oh_decay = p.oh_decay;
            self.dr_drive = p.dr_drive;
            self.dr_kit = p.dr_kit;
            self.current_octave = p.ui_octave.round() as i32;
            self.notes_active = self.display.notes.iter().any(|&held| held);

            // The sky listens, slowly: loudness and filter openness ease in
            // over seconds, and cloud drift accelerates as an integral so
            // speed changes never jump
            let rms = {
                let n = self.display.scope_len.max(1);
                let sum: f32 = self.display.scope[..self.display.scope_len]
                    .iter()
                    .rev()
                    .take(512)
                    .map(|s| s * s)
                    .sum();
                (sum / n.min(512) as f32).sqrt()
            };
            let target_energy = (rms * 5.0).clamp(0.0, 1.0);
            let target_bright = ((p.cutoff / 20.0).ln() / (1000.0f32).ln()).clamp(0.0, 1.0);
            self.mood_energy += (target_energy - self.mood_energy) * (1.0 - (-dt / 1.38).exp());
            self.mood_bright += (target_bright - self.mood_bright) * (1.0 - (-dt / 2.08).exp());
        }
        self.sky_phase += drift * (0.008 + self.mood_energy * 0.030);
        gr_needle_step(
            &mut self.comp_needle,
            &mut self.comp_needle_vel,
            self.display.comp_gr,
            dt,
        );

        // Audio runs independently of panel cadence. Input events repaint
        // immediately and the `Doorbell` reports the engine; only what is
        // still in motion asks for another frame here.
        let moving = self.display.sounding()
            || self.mood_energy > 0.01
            || self.display.comp_gr > 0.05
            || self.comp_needle.abs() > 0.05
            || self.ghost_flash > 0.01;
        if moving {
            let interval_ms = if ctx.input(|i| i.focused) { 33 } else { 100 };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        }

        self.sky_time += drift;
        let time = self.sky_time;

        // Backdrop on the panels' shared layer, before they run: the WGSL
        // sky when the GPU pipeline is live, the baked image otherwise.
        // Glass panes paint here too, from last frame's rects, so they are
        // always under the controls.
        if GPU_ON.load(AtomicOrdering::Relaxed) {
            let mood = [self.mood_energy, self.mood_bright, self.sky_phase];
            let painter = ctx.layer_painter(egui::LayerId::background());
            painter.add(aurora_gpu::sky_shape(ctx.screen_rect(), time, mood));
            let mut rects = GLASS_RECTS.lock();
            for (i, rect) in rects.drain(..).enumerate() {
                let slot = (i as u32 + 1) % 64;
                painter.add(aurora_gpu::glass_shape(
                    rect,
                    ctx.screen_rect(),
                    time,
                    12.0,
                    mood,
                    slot,
                ));
            }
        } else if let Some(tex) = &self.textures {
            ctx.layer_painter(egui::LayerId::background()).image(
                tex.backdrop.id(),
                ctx.screen_rect(),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        self.handle_keyboard_input(ctx);

        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 86,
                right: 20,
                top: 12,
                bottom: 10,
            }))
            .show(ctx, |ui| self.draw_header(ui));

        egui::TopBottomPanel::bottom("keyboard")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 20,
                right: 20,
                top: 9,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                // Graphite shelf under the keys, painted after layout with
                // an unclipped painter so it reaches the window edges
                let screen = ui.ctx().screen_rect();
                let painter = ui.painter().with_clip_rect(screen);
                let bg_idx = painter.add(Shape::Noop);
                self.draw_keyboard(ui);
                let core = ui.min_rect();
                let shelf = Rect::from_min_max(
                    pos2(screen.left(), core.top() - 9.5),
                    pos2(screen.right(), screen.bottom()),
                );
                painter.set(bg_idx, Shape::Vec(rail_shapes(shelf)));
            });

        let mut tex = self.textures.take();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 20,
                right: 20,
                top: 8,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                if let Some(page) = self.tuner.as_mut().filter(|_| self.tuner_open) {
                    page.show(ui);
                    return;
                }
                let room = ui.available_height();
                let page = egui::ScrollArea::both().drag_to_scroll(false);
                page.show(ui, |ui| {
                    let bottom = ui.cursor().top() + room;
                    ui.spacing_mut().item_spacing = vec2(11.0, 7.0);
                    self.draw_preset_strip(ui);
                    let top = egui::Layout::left_to_right(egui::Align::TOP);
                    let full = ui.available_width();
                    self.draw_oscillator_card(ui, tex.as_mut(), Some(full));
                    ui.with_layout(top, |ui| {
                        self.draw_envelope_card(ui, tex.as_mut(), None);
                        self.draw_filter_card(ui, tex.as_mut(), None);
                        let rest = ui.available_width();
                        self.draw_filter_env_card(ui, tex.as_mut(), Some(rest));
                    });
                    ui.with_layout(top, |ui| {
                        self.draw_lfo_card(ui, tex.as_mut(), None);
                        let rest = ui.available_width();
                        self.draw_effects_card(ui, tex.as_mut(), Some(rest));
                    });
                    self.draw_rhythm_card(ui, tex.as_mut(), Some(full));
                    // The master section: the bus compressor beside the output
                    // it feeds, as on the console's centre section
                    ui.with_layout(top, |ui| {
                        self.draw_mix_bus_card(ui, tex.as_mut(), None);
                        self.draw_scope(ui, bottom);
                    });
                });
            });
        self.textures = tex;
    }

    /// Preset strip, in the spirit of the Minitmoog's preset panel
    /// (US 3,981,218): one click retunes every functional block at once.
    /// Patches apply live, so you can morph a held chord between them.
    fn draw_preset_strip(&mut self, ui: &mut egui::Ui) {
        let height = 26.0;
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let painter = ui.painter().clone();
        painter.rect_filled(bar, CornerRadius::same(8), INSET);

        painter.text(
            pos2(bar.left() + 12.0, bar.center().y),
            Align2::LEFT_CENTER,
            tracked("patch"),
            FontId::proportional(9.0),
            TXT_LOW,
        );

        // As many factory names as fit; the others are in the menu with the
        // player's own patches, under the name of the current one if it is
        // not on the strip
        let cell_w = |name: &str| 22.0 + name.chars().count() as f32 * 7.2;
        let save_w = 54.0;
        let end = bar.right() - save_w - 11.0;
        let fitting = |menu_w: f32| {
            let mut x = bar.left() + 72.0;
            let fits = |(name, _): &&(&str, &str)| {
                x += cell_w(name) + 5.0;
                x <= end - menu_w
            };
            crate::patch::FACTORY.iter().take_while(fits).count()
        };
        let mut menu_name = "more".to_string();
        let mut shown = fitting(cell_w(&menu_name) + 14.0);
        let on_strip = |n: usize| {
            let mut names = crate::patch::FACTORY[..n].iter();
            names.any(|(name, text)| self.is_chosen(name, text))
        };
        if let Some(patch) = self.patch.as_ref().filter(|_| !on_strip(shown)) {
            menu_name = patch.name.chars().take(20).collect(); // a file name can be long
            shown = fitting(cell_w(&menu_name) + 14.0);
        }

        let mut x = bar.left() + 72.0;
        for (i, (name, text)) in crate::patch::FACTORY[..shown].iter().enumerate() {
            let w = cell_w(name);
            let cell = Rect::from_min_size(pos2(x, bar.top() + 4.0), vec2(w, height - 8.0));
            let response = ui.interact(cell, ui.id().with(("preset", i)), Sense::click());
            // Lit: what you hear is this patch. Outlined: it began as this
            // patch and something moved since; a click brings it back.
            let current = self.is_chosen(name, text);
            let selected = current && self.patch_untouched();
            let changed = current && !selected;
            if response.clicked() && !selected {
                self.select_patch(name, text);
            }
            if selected {
                gloss_fill(&painter, cell, 6.0);
            } else if changed {
                painter.rect_stroke(
                    cell,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, TOUCH),
                    egui::StrokeKind::Inside,
                );
            }
            // The strip is a dark inset: its names use the well palette,
            // like every other selector on the panel
            let color = if selected {
                TOUCH_INK
            } else if changed || response.hovered() {
                WELL_TXT_HOVER
            } else {
                WELL_TXT
            };
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                *name,
                FontId::proportional(10.5),
                color,
            );
            if changed {
                response.on_hover_text("changed since you chose it · click to go back");
            }
            x += w + 5.0;
        }

        self.draw_patch_menu(ui, bar, end, &menu_name, shown);

        // SAVE: snapshot the current knobs to user-N.patch
        let cell = Rect::from_min_size(
            pos2(bar.right() - save_w - 6.0, bar.top() + 4.0),
            vec2(save_w, height - 8.0),
        );
        let response = ui.interact(cell, ui.id().with("preset-save"), Sense::click());
        if response.clicked() {
            let params = self.voice_manager.lock().params;
            self.save_error = None;
            let dir = crate::patch::dir();
            match crate::patch::save_user_patch(&dir, &params) {
                Ok(name) => {
                    self.patch = Some(Chosen {
                        name,
                        text: crate::patch::serialize(&params),
                        set: params,
                    })
                }
                Err(e) => self.save_error = Some(format!("Not saved in {}: {e}", dir.display())),
            }
        }
        if let Some(error) = &self.save_error {
            // In sight until the next save works, or a click on it
            let seen = egui::Area::new(ui.id().with("not-saved"))
                .order(egui::Order::Foreground)
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(cell.right_bottom() + vec2(0.0, 8.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style())
                        .show(ui, |ui| ui.add(egui::Label::new(error).sense(Sense::click())))
                        .inner
                })
                .inner;
            if seen.clicked() {
                self.save_error = None;
            }
        }
        let color = if response.hovered() { TOUCH_HI } else { TOUCH };
        painter.rect_stroke(
            cell,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, color),
            egui::StrokeKind::Inside,
        );
        painter.text(
            cell.center(),
            Align2::CENTER_CENTER,
            tracked(if self.save_error.is_some() {
                "failed"
            } else {
                "save"
            }),
            FontId::proportional(9.5),
            color,
        );

        painter.rect_stroke(
            bar,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, HAIRLINE),
            egui::StrokeKind::Inside,
        );
    }

    /// The patches that are not on the strip: factory names past the first
    /// `shown`, then the player's own and whatever else is in patches/.
    fn draw_patch_menu(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        end: f32,
        name: &str,
        shown: usize,
    ) {
        let w = 36.0 + name.chars().count() as f32 * 7.2;
        let cell = Rect::from_min_max(
            pos2(end - w, bar.top() + 4.0),
            pos2(end, bar.bottom() - 4.0),
        );
        let popup = ui.id().with("patch-menu");
        let response = ui.interact(cell, popup.with("button"), Sense::click());
        let on_strip = crate::patch::FACTORY[..shown]
            .iter()
            .any(|(name, text)| self.is_chosen(name, text));
        let current = self.patch.is_some() && !on_strip;
        let selected = current && self.patch_untouched();
        let painter = ui.painter();
        if selected {
            gloss_fill(painter, cell, 6.0);
        } else {
            let edge = if current { TOUCH } else { WELL_LINE };
            painter.rect_stroke(
                cell,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, edge),
                egui::StrokeKind::Inside,
            );
        }
        let color = if selected { TOUCH_INK } else { WELL_TXT_HOVER };
        painter.text(
            pos2(cell.left() + 11.0, cell.center().y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(10.5),
            color,
        );
        let tip = pos2(cell.right() - 13.0, cell.center().y + 2.0);
        painter.add(Shape::convex_polygon(
            vec![tip + vec2(-4.0, -4.0), tip + vec2(4.0, -4.0), tip],
            color,
            Stroke::NONE,
        ));
        if response.clicked() {
            self.saved = crate::patch::saved_patches(&crate::patch::dir());
            ui.memory_mut(|m| m.toggle_popup(popup));
        }

        let mut pick = None;
        let close = egui::PopupCloseBehavior::CloseOnClick;
        egui::popup_below_widget(ui, popup, &response, close, |ui| {
            ui.set_min_width(170.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    let factory = crate::patch::FACTORY[shown..].iter().copied();
                    let saved = self.saved.iter().map(|(n, t)| (n.as_str(), t.as_str()));
                    for (name, text) in factory.chain(saved) {
                        let on = self.is_chosen(name, text);
                        let ink = if on { CYAN_BRIGHT } else { TXT };
                        if ui
                            .selectable_label(on, RichText::new(name).color(ink))
                            .clicked()
                        {
                            pick = Some((name.to_string(), text.to_string()));
                        }
                    }
                });
        });
        if let Some((name, text)) = pick {
            self.select_patch(&name, &text);
        }
    }

    /// Wordmark on the walnut top rail, octave stepper right.
    fn draw_header(&mut self, ui: &mut egui::Ui) {
        let bg_idx = ui
            .painter()
            .with_clip_rect(ui.ctx().screen_rect())
            .add(Shape::Noop);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tracked("Patina"))
                    .size(14.0)
                    .strong()
                    .color(Color32::from_rgb(0xe8, 0xf2, 0xf5)),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if step_button(ui, "+")
                    .on_hover_text("octave up · arrow-up or +")
                    .clicked()
                {
                    self.shift_octave(1);
                }
                let (chip, chip_resp) = ui.allocate_exact_size(vec2(58.0, 24.0), Sense::hover());
                chip_resp.on_hover_text("octave · arrow keys or + / -");
                let painter = ui.painter();
                painter.rect_filled(chip, CornerRadius::same(6), INSET);
                painter.rect_stroke(
                    chip,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, WELL_LINE),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    chip.center(),
                    Align2::CENTER_CENTER,
                    format!("OCT {}", self.current_octave),
                    FontId::monospace(10.5),
                    CYAN,
                );
                if step_button(ui, "-")
                    .on_hover_text("octave down · arrow-down or -")
                    .clicked()
                {
                    self.shift_octave(-1);
                }
                if self.tuner.is_some() {
                    ui.add_space(6.0);
                    if tuner_button(ui, self.tuner_open).clicked() {
                        self.tuner_open = !self.tuner_open;
                    }
                }
                if !self.offers.is_empty() {
                    if let Some(channel) = sounds::row(ui, &self.offers, self.display.keys) {
                        self.voice_manager.lock().play_keys_on(channel);
                        self.display.keys = channel;
                    }
                }
            });
        });
        ui.add_space(10.0);
        let screen = ui.ctx().screen_rect();
        let core = ui.min_rect().expand2(vec2(0.0, 12.0));
        let rail = Rect::from_min_max(
            pos2(screen.left(), screen.top()),
            pos2(screen.right(), core.bottom()),
        );
        ui.painter()
            .with_clip_rect(screen)
            .set(bg_idx, Shape::Vec(rail_shapes(rail)));
    }

    fn draw_oscillator_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Oscillator", tex, fill, |ui| {
            ui.horizontal(|ui| {
                ui.label(legend("osc 1"));
                ui.vertical(|ui| {
                    ui.add_space(10.0);
                    if waveform_selector(ui, "osc1wave", &mut self.waveform) {
                        Param::WaveformSel
                            .apply(&mut self.voice_manager.lock(), self.waveform as u8 as f32);
                    }
                });
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Level",
                    Param::Volume,
                    &mut self.volume,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Detune",
                    Param::Detune,
                    &mut self.detune,
                    |v| format!("{:.0} ct", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Sub",
                    Param::SubLevel,
                    &mut self.sub,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Noise",
                    Param::NoiseLevel,
                    &mut self.noise,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Width",
                    Param::PulseWidth,
                    &mut self.pulse_width,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Glide",
                    Param::Glide,
                    &mut self.glide,
                    |v| {
                        if v < 0.001 {
                            "off".into()
                        } else {
                            fmt_time(v)
                        }
                    },
                );
                // How many cards each note claims, how far apart they tune,
                // and how wide the cards fan across the field. These read
                // the engine snapshot directly: no copy of them to keep.
                ui.add_space(28.0);
                let p = self.display.params;
                let (mut unison, mut unison_detune, mut spread) =
                    (p.unison, p.unison_detune, p.spread);
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Unison",
                    Param::Unison,
                    &mut unison,
                    |v| {
                        if v < 1.5 {
                            "off".into()
                        } else {
                            format!("{v:.0} cards")
                        }
                    },
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Spread",
                    Param::UnisonDetune,
                    &mut unison_detune,
                    |v| format!("{v:.0} ct"),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Stereo",
                    Param::Spread,
                    &mut spread,
                    fmt_pct,
                );
            });
            // The other two oscillator sections: a voice is three
            // independent oscillators (waveform / interval / level each),
            // not three clones
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                for which in 1..=2usize {
                    ui.label(legend(if which == 1 { "osc 2" } else { "osc 3" }));
                    let (wave, pitch, level) = if which == 1 {
                        (
                            &mut self.osc2_wave,
                            &mut self.osc2_pitch,
                            &mut self.osc2_level,
                        )
                    } else {
                        (
                            &mut self.osc3_wave,
                            &mut self.osc3_pitch,
                            &mut self.osc3_level,
                        )
                    };
                    let id = if which == 1 { "osc2wave" } else { "osc3wave" };
                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        if waveform_selector(ui, id, wave) {
                            let p = if which == 1 {
                                Param::Osc2Wave
                            } else {
                                Param::Osc3Wave
                            };
                            p.apply(&mut self.voice_manager.lock(), *wave as u8 as f32);
                        }
                    });
                    let (p_level, p_pitch) = if which == 1 {
                        (Param::Osc2Level, Param::Osc2Pitch)
                    } else {
                        (Param::Osc3Level, Param::Osc3Pitch)
                    };
                    param_knob(ui, &self.voice_manager, "Level", p_level, level, fmt_pct);
                    param_knob(ui, &self.voice_manager, "Pitch", p_pitch, pitch, |v| {
                        format!("{v:+.0} st")
                    });
                    if which == 1 {
                        ui.add_space(10.0);
                    }
                }
                ui.add_space(10.0);
                ui.label(legend("circuit"));
                let circ_sel = match self.circuit {
                    CircuitModel::Moog => 0,
                    CircuitModel::Arp => 1,
                    CircuitModel::Digital => 2,
                };
                if let Some(i) = segmented(ui, "circuit", &["MOOG", "ARP", "DIGI"], circ_sel) {
                    self.circuit = CircuitModel::from_value(i as f32);
                    Param::CircuitSel.apply(&mut self.voice_manager.lock(), i as f32);
                }
                param_knob(
                    ui,
                    &self.voice_manager,
                    "FM",
                    Param::OscFm,
                    &mut self.osc_fm,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Ring",
                    Param::RingAmount,
                    &mut self.ring,
                    fmt_pct,
                );
                if let Some(i) =
                    segmented(ui, "sync", &["FREE", "SYNC"], if self.sync { 1 } else { 0 })
                {
                    self.sync = i == 1;
                    Param::SyncSel.apply(&mut self.voice_manager.lock(), i as f32);
                }
            });
        });
    }

    fn draw_envelope_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Envelope", tex, fill, |ui| {
            ui.horizontal(|ui| {
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Attack",
                    Param::Attack,
                    &mut self.attack,
                    fmt_time,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Decay",
                    Param::Decay,
                    &mut self.decay,
                    fmt_time,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Sustain",
                    Param::Sustain,
                    &mut self.sustain,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Release",
                    Param::Release,
                    &mut self.release,
                    fmt_time,
                );
            });
        });
    }

    fn draw_filter_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Filter", tex, fill, |ui| {
            ui.horizontal(|ui| {
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Cutoff",
                    Param::Cutoff,
                    &mut self.filter_cutoff,
                    fmt_hz,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Reso",
                    Param::Resonance,
                    &mut self.filter_resonance,
                    fmt_x,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Drive",
                    Param::Drive,
                    &mut self.filter_drive,
                    fmt_x,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Shape",
                    Param::Saturation,
                    &mut self.filter_saturation,
                    fmt_x,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Hi-Pass",
                    Param::HpfCutoff,
                    &mut self.hpf_cutoff,
                    fmt_hz,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Track",
                    Param::KeyTrack,
                    &mut self.key_track,
                    fmt_pct,
                );
            });
        });
    }

    fn draw_filter_env_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Filter Env", tex, fill, |ui| {
            ui.horizontal(|ui| {
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Amount",
                    Param::FilterEnvAmount,
                    &mut self.fenv_amount,
                    |v| format!("{:+.1} oct", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Attack",
                    Param::FilterAttack,
                    &mut self.fenv_attack,
                    fmt_time,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Decay",
                    Param::FilterDecay,
                    &mut self.fenv_decay,
                    fmt_time,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Sustain",
                    Param::FilterSustain,
                    &mut self.fenv_sustain,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Release",
                    Param::FilterRelease,
                    &mut self.fenv_release,
                    fmt_time,
                );
            });
        });
    }

    fn draw_lfo_card(&mut self, ui: &mut egui::Ui, tex: Option<&mut Textures>, fill: Option<f32>) {
        card(ui, "LFO", tex, fill, |ui| {
            ui.horizontal(|ui| {
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Rate",
                    Param::LfoRate,
                    &mut self.lfo_rate,
                    |v| format!("{:.2} Hz", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Shape",
                    Param::LfoShape,
                    &mut self.lfo_shape,
                    |v| {
                        if v < 0.15 {
                            "saw".into()
                        } else if v > 0.85 {
                            "ramp".into()
                        } else if (0.4..=0.6).contains(&v) {
                            "tri".into()
                        } else {
                            format!("{:.2}", v)
                        }
                    },
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Pitch",
                    Param::LfoPitch,
                    &mut self.lfo_pitch,
                    |v| format!("{:.0} ct", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Filter",
                    Param::LfoFilter,
                    &mut self.lfo_filter,
                    |v| format!("{:.2} oct", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "PWM",
                    Param::LfoPwm,
                    &mut self.lfo_pwm,
                    fmt_pct,
                );
            });
        });
    }

    fn draw_effects_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Effects", tex, fill, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(sublegend("Chorus"));
                    ui.add_space(4.0);
                    let modes = ["OFF", "I", "II", "III", "IV"];
                    let selected = match self.chorus_mode {
                        ChorusMode::Off => 0,
                        ChorusMode::I => 1,
                        ChorusMode::II => 2,
                        ChorusMode::III => 3,
                        ChorusMode::IV => 4,
                    };
                    if let Some(i) = segmented(ui, "chorus", &modes, selected) {
                        self.chorus_mode = [
                            ChorusMode::Off,
                            ChorusMode::I,
                            ChorusMode::II,
                            ChorusMode::III,
                            ChorusMode::IV,
                        ][i];
                        Param::ChorusModeSel.apply(&mut self.voice_manager.lock(), i as f32);
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Rate",
                            Param::ChorusRate,
                            &mut self.chorus_rate,
                            |v| format!("{:.1} Hz", v),
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Depth",
                            Param::ChorusDepth,
                            &mut self.chorus_depth,
                            fmt_pct,
                        );
                    });
                });
                vseparator(ui, 150.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(sublegend("Reverb"));
                    ui.horizontal(|ui| {
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Decay",
                            Param::ReverbDecay,
                            &mut self.reverb_decay,
                            fmt_pct,
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Mix",
                            Param::ReverbWet,
                            &mut self.reverb_wet,
                            fmt_pct,
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Spring",
                            Param::SpringWet,
                            &mut self.spring,
                            fmt_pct,
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Echo",
                            Param::EchoWet,
                            &mut self.echo,
                            fmt_pct,
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Time",
                            Param::EchoTime,
                            &mut self.echo_time,
                            fmt_time,
                        );
                        param_knob(
                            ui,
                            &self.voice_manager,
                            "Repeat",
                            Param::EchoFeedback,
                            &mut self.echo_feedback,
                            fmt_pct,
                        );
                    });
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.label(sublegend("Tape"));
                            ui.horizontal(|ui| {
                                param_knob(
                                    ui,
                                    &self.voice_manager,
                                    "Wow",
                                    Param::TapeWow,
                                    &mut self.tape_wow,
                                    fmt_pct,
                                );
                                param_knob(
                                    ui,
                                    &self.voice_manager,
                                    "Flutter",
                                    Param::TapeFlutter,
                                    &mut self.tape_flutter,
                                    fmt_pct,
                                );
                                param_knob(
                                    ui,
                                    &self.voice_manager,
                                    "Drive",
                                    Param::TapeDrive,
                                    &mut self.tape_drive,
                                    fmt_pct,
                                );
                                param_knob(
                                    ui,
                                    &self.voice_manager,
                                    "Age",
                                    Param::TapeAge,
                                    &mut self.tape_age,
                                    fmt_pct,
                                );
                            });
                        });
                        vseparator(ui, 90.0);
                        ui.vertical(|ui| {
                            ui.label(sublegend("Fuzz"));
                            param_knob(
                                ui,
                                &self.voice_manager,
                                "Germanium",
                                Param::FuzzAmount,
                                &mut self.fuzz,
                                fmt_pct,
                            );
                        });
                    });
                });
            });
        });
    }

    /// The mix-bus compressor (buscomp.rs): IN switch, threshold, the three
    /// stepped switches, make-up, the parallel mix, the sidechain high-pass,
    /// and the moving-coil gain-reduction meter the card is known by.
    fn draw_mix_bus_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Mix Bus", tex, fill, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.add_space(22.0);
                    if let Some(i) = segmented(ui, "comp_in", &["OUT", "IN"], self.comp_in as usize)
                    {
                        self.comp_in = i == 1;
                        Param::CompIn.apply(&mut self.voice_manager.lock(), i as f32);
                    }
                });
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Threshold",
                    Param::CompThreshold,
                    &mut self.comp_threshold,
                    |v| format!("{:.0} dB", v),
                );
                for (label, param, position, names) in [
                    (
                        "Ratio",
                        Param::CompRatio,
                        &mut self.comp_ratio,
                        &["2:1", "4:1", "10:1"][..],
                    ),
                    (
                        "Attack",
                        Param::CompAttack,
                        &mut self.comp_attack,
                        &["0.1 ms", "0.3 ms", "1 ms", "3 ms", "10 ms", "30 ms"][..],
                    ),
                    (
                        "Release",
                        Param::CompRelease,
                        &mut self.comp_release,
                        &["0.1 s", "0.3 s", "0.6 s", "1.2 s", "AUTO"][..],
                    ),
                ] {
                    if let Some(i) = rotary_switch(ui, label, *position, names, false) {
                        *position = i;
                        param.apply(&mut self.voice_manager.lock(), param.switch_value(i as f32));
                    }
                }
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Make-Up",
                    Param::CompMakeup,
                    &mut self.comp_makeup,
                    |v| format!("+{:.1} dB", v),
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "Mix",
                    Param::CompMix,
                    &mut self.comp_mix,
                    fmt_pct,
                );
                param_knob(
                    ui,
                    &self.voice_manager,
                    "S/C HPF",
                    Param::CompScHpf,
                    &mut self.comp_sc_hpf,
                    fmt_hz,
                );
                gr_meter(ui, self.comp_needle, self.comp_in);
            });
        });
    }

    /// The rhythm section: the 909 board's 21 knobs in one dense row
    /// (voice names ride the knob labels; the pads live on the keyboard
    /// shelf, under the right hand where the QWERTY cluster is).
    fn draw_rhythm_card(
        &mut self,
        ui: &mut egui::Ui,
        tex: Option<&mut Textures>,
        fill: Option<f32>,
    ) {
        card(ui, "Rhythm 909", tex, fill, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            // Full-word group headers; the pictographic glyphs live only
            // on the pads by the keyboard
            let vm = self.voice_manager.clone();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(sublegend("Kick"));
                    ui.horizontal(|ui| {
                        param_knob_sm(ui, &vm, "Level", Param::BdLevel, &mut self.bd_level);
                        param_knob_sm(ui, &vm, "Tune", Param::BdTune, &mut self.bd_tune);
                        param_knob_sm(ui, &vm, "Attack", Param::BdAttack, &mut self.bd_attack);
                        param_knob_sm(ui, &vm, "Decay", Param::BdDecay, &mut self.bd_decay);
                        param_knob_sm(ui, &vm, "Sweep", Param::BdSweep, &mut self.bd_sweep);
                        param_knob_sm(ui, &vm, "Drive", Param::BdDrive, &mut self.bd_drive);
                    });
                });
                vseparator(ui, 74.0);
                ui.vertical(|ui| {
                    ui.label(sublegend("Snare"));
                    ui.horizontal(|ui| {
                        param_knob_sm(ui, &vm, "Level", Param::SdLevel, &mut self.sd_level);
                        param_knob_sm(ui, &vm, "Tune", Param::SdTune, &mut self.sd_tune);
                        param_knob_sm(ui, &vm, "Tone", Param::SdTone, &mut self.sd_tone);
                        param_knob_sm(ui, &vm, "Snappy", Param::SdSnappy, &mut self.sd_snappy);
                        param_knob_sm(ui, &vm, "Decay", Param::SdDecay, &mut self.sd_decay);
                    });
                });
                vseparator(ui, 74.0);
                ui.vertical(|ui| {
                    ui.label(sublegend("Rim"));
                    ui.horizontal(|ui| {
                        param_knob_sm(ui, &vm, "Level", Param::RsLevel, &mut self.rs_level);
                        param_knob_sm(ui, &vm, "Tune", Param::RsTune, &mut self.rs_tune);
                    });
                });
                vseparator(ui, 74.0);
                ui.vertical(|ui| {
                    ui.label(sublegend("Clap"));
                    ui.horizontal(|ui| {
                        param_knob_sm(ui, &vm, "Level", Param::CpLevel, &mut self.cp_level);
                        param_knob_sm(ui, &vm, "Decay", Param::CpDecay, &mut self.cp_decay);
                    });
                });
                vseparator(ui, 74.0);
                ui.vertical(|ui| {
                    ui.label(sublegend("Hi-Hat"));
                    ui.horizontal(|ui| {
                        param_knob_sm(ui, &vm, "Level", Param::HhLevel, &mut self.hh_level);
                        param_knob_sm(ui, &vm, "Tune", Param::HhTune, &mut self.hh_tune);
                        param_knob_sm(ui, &vm, "Metal", Param::HhMetal, &mut self.hh_metal);
                        param_knob_sm(ui, &vm, "Closed", Param::ChDecay, &mut self.ch_decay);
                        param_knob_sm(ui, &vm, "Open", Param::OhDecay, &mut self.oh_decay);
                    });
                });
                vseparator(ui, 74.0);
                ui.vertical(|ui| {
                    ui.label(sublegend("Bus"));
                    param_knob_sm(ui, &vm, "Drive", Param::DrumDrive, &mut self.dr_drive);
                });
                if let Some(i) = rotary_switch(ui, "Kit", self.dr_kit as usize, &["909", "BREAK"], true) {
                    self.dr_kit = i as f32;
                    Param::DrumKit.apply(&mut vm.lock(), self.dr_kit);
                }
            });
        });
    }

    /// Output oscilloscope. The one place the interface goes cyan: the
    /// signal itself, trigger-stabilized on a rising zero crossing.
    fn draw_scope(&self, ui: &mut egui::Ui, bottom: f32) {
        let width = ui.available_width().max(160.0);
        let height = (bottom - ui.cursor().top()).clamp(90.0, 170.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), INSET);
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, HAIRLINE),
            egui::StrokeKind::Inside,
        );

        let inner = rect.shrink2(vec2(14.0, 10.0));
        painter.line_segment(
            [
                pos2(inner.left(), inner.center().y),
                pos2(inner.right(), inner.center().y),
            ],
            Stroke::new(1.0_f32, WELL_LINE),
        );
        painter.text(
            pos2(rect.left() + 12.0, rect.top() + 6.0),
            Align2::LEFT_TOP,
            tracked("out"),
            FontId::proportional(8.5),
            WELL_TXT,
        );
        if self.notes_active {
            painter.circle_filled(pos2(rect.left() + 40.0, rect.top() + 10.5), 2.0, CYAN);
        }

        if self.sound_missing {
            let note = "No sound output. Patina plays as soon as there is one.";
            let at = inner.center() - vec2(0.0, 14.0);
            painter.text(at, Align2::CENTER_CENTER, note, FontId::proportional(12.0), WELL_TXT);
        }

        let samples = &self.display.scope[..self.display.scope_len];
        if samples.len() < 64 {
            return;
        }

        // Trigger on the rising zero crossing with the steepest slope in
        // the first half — locks onto the fundamental instead of whichever
        // harmonic crosses first, so the trace holds still
        let window = samples.len() / 2;
        let mut start = 0;
        let mut best_slope = 0.0f32;
        for i in 1..window {
            if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
                let slope = samples[i] - samples[i - 1];
                if slope > best_slope {
                    best_slope = slope;
                    start = i;
                }
            }
        }

        // Accurate rendering: per-pixel-column min/max envelope, so no
        // peak between columns is ever lost to subsampling, plus the mean
        // as a crisp centre trace
        let cols = inner.width().floor().max(32.0) as usize;
        let y_of = |s: f32| inner.center().y - s.clamp(-1.0, 1.0) * inner.height() * 0.5;
        let mut band = Vec::with_capacity(cols * 2);
        let mut mean_pts = Vec::with_capacity(cols);
        for cx in 0..cols {
            let s0 = start + cx * window / cols;
            let s1 = (start + (cx + 1) * window / cols).max(s0 + 1);
            let (mut lo, mut hi, mut sum) = (f32::MAX, f32::MIN, 0.0f32);
            for s in &samples[s0..s1.min(samples.len())] {
                lo = lo.min(*s);
                hi = hi.max(*s);
                sum += *s;
            }
            let x = inner.left() + inner.width() * cx as f32 / (cols - 1) as f32;
            band.push((x, y_of(hi)));
            mean_pts.push(pos2(x, y_of(sum / (s1 - s0) as f32)));
            // Envelope must cover at least one pixel so silence stays visible
            let (top_y, bot_y) = (y_of(hi), y_of(lo));
            let bot_y = if bot_y - top_y < 1.0 {
                top_y + 1.0
            } else {
                bot_y
            };
            band.push((x, bot_y));
        }
        // Filled min/max envelope as a translucent band
        let mut mesh = Mesh::default();
        let band_color = Color32::from_rgba_unmultiplied(0x6f, 0xe3, 0xf2, 70);
        for (i, chunk) in band.chunks_exact(2).enumerate() {
            let ((x, ty), (_, by)) = (chunk[0], chunk[1]);
            mesh.colored_vertex(pos2(x, ty), band_color);
            mesh.colored_vertex(pos2(x, by), band_color);
            if i > 0 {
                let b = (i * 2) as u32;
                mesh.add_triangle(b - 2, b - 1, b);
                mesh.add_triangle(b, b - 1, b + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
        painter.add(Shape::line(
            mean_pts.clone(),
            Stroke::new(
                3.0_f32,
                Color32::from_rgba_unmultiplied(0x6f, 0xe3, 0xf2, 40),
            ),
        ));
        painter.add(Shape::line(mean_pts, Stroke::new(1.3_f32, CYAN)));
    }

    // -----------------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------------

    /// Computer-key hint for a note, if the note is reachable from the
    /// QWERTY mapping at the current octave. The whole keyboard is an
    /// instrument now: the Z row (with home-row sharps) is the lower
    /// manual, the Q row (with number-row sharps) runs a full octave and
    /// a fifth above it, and the right-hand cluster K L ; ' , . / is the
    /// 909 pad grid (drawn beside the piano, not on it).
    fn key_hint(&self, visual_octave: usize, key_index: usize) -> Option<&'static str> {
        const LOWER: [&str; 12] = ["Z", "S", "X", "D", "C", "V", "G", "B", "H", "N", "J", "M"];
        const UPPER1: [&str; 12] = ["Q", "2", "W", "3", "E", "R", "5", "T", "6", "Y", "7", "U"];
        const UPPER2: [Option<&str>; 12] = [
            Some("I"),
            Some("9"),
            Some("O"),
            Some("0"),
            Some("P"),
            Some("["),
            Some("="),
            Some("]"),
            None,
            None,
            None,
            None,
        ];
        match visual_octave {
            0 => Some(LOWER[key_index]),
            1 => Some(UPPER1[key_index]),
            2 => UPPER2[key_index],
            _ => None,
        }
    }

    fn draw_keyboard(&mut self, ui: &mut egui::Ui) {
        let available_width = ui.available_width();
        let white_key_height = 94.0;
        // The shelf is split: piano on the left, the 909 pad grid under
        // the right hand — exactly the way the QWERTY layer is arranged
        let pads_width = 300.0f32.min(available_width * 0.26);
        let gap = 12.0;
        let piano_width = available_width - pads_width - gap;
        let white_key_width = piano_width / (7.0 * OCTAVES as f32);
        let black_key_width = white_key_width * 0.6;
        let black_key_height = white_key_height * 0.6;

        let (full_rect, response) = ui.allocate_exact_size(
            Vec2::new(available_width, white_key_height),
            egui::Sense::click_and_drag(),
        );
        // The piano is pointer-only: surrendering focus kills egui's focus
        // ring and keeps arrow keys free for octave shifting
        response.surrender_focus();
        let rect = Rect::from_min_size(full_rect.min, Vec2::new(piano_width, white_key_height));
        let pads_rect =
            Rect::from_min_max(pos2(rect.right() + gap, full_rect.top()), full_rect.max);
        self.handle_mouse_input(ui, rect, &response);
        self.draw_drum_pads(ui, pads_rect, &response);

        // Light keys from the engine's live voice state, so song playback,
        // MIDI, QWERTY, and mouse input all show up on the keyboard
        let key_states = self.display.notes;

        // Hover preview: tint the key under the pointer and show a hand
        // cursor, so the keyboard invites playing before the first click
        let hovered_note = if response.hovered() {
            ui.input(|i| i.pointer.hover_pos())
                .and_then(|pos| self.get_note_from_pointer(pos, rect))
        } else {
            None
        };
        if hovered_note.is_some() {
            ui.output_mut(|o| o.cursor_icon = CursorIcon::PointingHand);
        }

        let painter = ui.painter();
        painter.rect_filled(rect.expand(3.0), CornerRadius::same(6), INSET);

        // White keys
        for visual_octave in 0..OCTAVES {
            for (i, &key_index) in WHITE_KEY_INDICES.iter().enumerate() {
                if let Some(note) = self.calculate_midi_note(visual_octave as i32, key_index) {
                    let x = (visual_octave * 7 + i) as f32 * white_key_width;
                    let pressed = key_states[note as usize];
                    // Pressed keys sit down into the bed
                    let sink = if pressed { 2.0 } else { 0.0 };
                    let key_rect = Rect::from_min_size(
                        rect.min + Vec2::new(x + 1.0, sink),
                        Vec2::new(white_key_width - 2.0, white_key_height - sink),
                    );
                    let rounding = CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 3,
                        se: 3,
                    };
                    if pressed {
                        painter.rect_filled(
                            key_rect.expand(2.0),
                            rounding,
                            Color32::from_rgba_unmultiplied(0x2b, 0xc6, 0xe6, 50),
                        );
                    }
                    let hovered = hovered_note == Some(note) && !pressed;
                    painter.rect_filled(key_rect, rounding, if pressed { TOUCH } else { IVORY });
                    if hovered {
                        painter.rect_filled(
                            key_rect,
                            rounding,
                            Color32::from_rgba_unmultiplied(0x2b, 0xc6, 0xe6, 34),
                        );
                    }
                    if !pressed {
                        // Ivory sheen: light falls from the top
                        painter.add(gradient_quad(
                            Rect::from_min_max(
                                key_rect.min,
                                pos2(key_rect.right(), key_rect.top() + 30.0),
                            ),
                            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 60),
                            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0),
                        ));
                    }
                    let shade = Rect::from_min_max(
                        pos2(key_rect.min.x, key_rect.max.y - 6.0),
                        key_rect.max,
                    );
                    painter.rect_filled(
                        shade,
                        rounding,
                        if pressed { TOUCH_DEEP } else { IVORY_SHADE },
                    );
                    painter.line_segment(
                        [key_rect.right_top(), key_rect.right_bottom()],
                        Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(0, 0, 0, 30)),
                    );

                    if key_index == 0 {
                        painter.text(
                            pos2(key_rect.center().x, key_rect.max.y - 28.0),
                            Align2::CENTER_CENTER,
                            format!("C{}", note as i32 / 12 - 1), // as in songs: C4 is 60
                            FontId::proportional(8.5),
                            if pressed {
                                TOUCH_INK
                            } else {
                                Color32::from_rgb(0xb8, 0xb1, 0x9e)
                            },
                        );
                    }
                    if let Some(hint) = self.key_hint(visual_octave, key_index) {
                        painter.text(
                            pos2(key_rect.center().x, key_rect.max.y - 15.0),
                            Align2::CENTER_CENTER,
                            hint,
                            FontId::proportional(10.0),
                            if pressed {
                                TOUCH_INK
                            } else {
                                Color32::from_rgb(0xa3, 0x9c, 0x88)
                            },
                        );
                    }
                }
            }
        }

        // Black keys
        for visual_octave in 0..OCTAVES {
            for (i, &key_index) in BLACK_KEY_INDICES.iter().enumerate() {
                if let Some(note) = self.calculate_midi_note(visual_octave as i32, key_index) {
                    let x = match i {
                        0 => white_key_width * 0.75,
                        1 => white_key_width * 1.75,
                        2 => white_key_width * 3.75,
                        3 => white_key_width * 4.75,
                        4 => white_key_width * 5.75,
                        _ => unreachable!(),
                    };
                    let pressed = key_states[note as usize];
                    let sink = if pressed { 2.0 } else { 0.0 };
                    let key_rect = Rect::from_min_size(
                        rect.min
                            + Vec2::new(x + visual_octave as f32 * 7.0 * white_key_width, sink),
                        Vec2::new(black_key_width, black_key_height - sink),
                    );
                    let rounding = CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 3,
                        se: 3,
                    };
                    let hovered = hovered_note == Some(note) && !pressed;
                    painter.rect_filled(
                        key_rect,
                        rounding,
                        if pressed { TOUCH_DEEP } else { EBONY },
                    );
                    if hovered {
                        painter.rect_filled(
                            key_rect,
                            rounding,
                            Color32::from_rgba_unmultiplied(0x2b, 0xc6, 0xe6, 60),
                        );
                    }
                    if !pressed {
                        // Glossy ebony: lit top face
                        painter.add(gradient_quad(
                            Rect::from_min_max(
                                key_rect.min + vec2(1.0, 0.0),
                                pos2(key_rect.right() - 1.0, key_rect.top() + 16.0),
                            ),
                            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 34),
                            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0),
                        ));
                        let edge = Rect::from_min_max(
                            pos2(key_rect.min.x, key_rect.max.y - 4.0),
                            key_rect.max,
                        );
                        painter.rect_filled(edge, rounding, EBONY_EDGE);
                    }
                    painter.rect_stroke(
                        key_rect,
                        rounding,
                        Stroke::new(1.0_f32, INSET),
                        egui::StrokeKind::Inside,
                    );

                    if let Some(hint) = self.key_hint(visual_octave, key_index) {
                        painter.text(
                            pos2(key_rect.center().x, key_rect.max.y - 12.0),
                            Align2::CENTER_CENTER,
                            hint,
                            FontId::proportional(9.5),
                            if pressed { TOUCH_INK } else { TXT_LOW },
                        );
                    }
                }
            }
        }
    }

    /// The 909 pad grid beside the piano: seven strike pads mirroring the
    /// K L ; ' / , . / QWERTY cluster, lit by the board's actual VCA
    /// envelopes. Click velocity follows strike depth, like the keys.
    fn draw_drum_pads(&mut self, ui: &egui::Ui, rect: Rect, response: &egui::Response) {
        let activity = self.display.drums;
        self.ghost_flash *= (-ui.input(|i| i.unstable_dt).clamp(0.0, 0.25) / 0.13).exp();
        let painter = ui.painter();
        painter.rect_filled(rect.expand(3.0), CornerRadius::same(6), INSET);

        let gap = 5.0;
        let row_h = (rect.height() - gap) / 2.0 - 2.0;
        let top_w = (rect.width() - 3.0 * gap) / 4.0;
        let bot_w = (rect.width() - 2.0 * gap) / 3.0;

        let pointer = ui.input(|i| i.pointer.interact_pos());
        let down = ui.input(|i| i.focused && i.pointer.primary_down())
            && response.is_pointer_button_down_on();
        let mut struck: Option<usize> = None;

        let mut draw_pad = |painter: &egui::Painter,
                            pad_rect: Rect,
                            glyph: usize,
                            ghost: bool,
                            hint: &str,
                            act: f32,
                            idx: usize| {
            let hovered = pointer.map_or(false, |p| pad_rect.contains(p));
            let lit = act.min(1.0);
            // Graphite pad, sinking as its voice speaks
            let sink = lit * 1.5;
            let r = Rect::from_min_max(pad_rect.min + vec2(0.0, sink), pad_rect.max);
            painter.rect_filled(r, CornerRadius::same(5), EBONY);
            if lit > 0.01 {
                painter.rect_filled(
                    r,
                    CornerRadius::same(5),
                    Color32::from_rgba_unmultiplied(0x2b, 0xc6, 0xe6, (lit * 110.0) as u8),
                );
            }
            if hovered {
                painter.rect_filled(
                    r,
                    CornerRadius::same(5),
                    Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 14),
                );
            }
            // Lit top face, like the ebony keys
            painter.add(gradient_quad(
                Rect::from_min_max(
                    r.min + vec2(1.0, 0.0),
                    pos2(r.right() - 1.0, r.top() + 12.0),
                ),
                Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 26),
                Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0),
            ));
            painter.rect_stroke(
                r,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, if lit > 0.3 { TOUCH } else { EBONY_EDGE }),
                egui::StrokeKind::Inside,
            );
            let glyph_rect = Rect::from_center_size(
                pos2(r.center().x, r.top() + r.height() * 0.42),
                vec2(24.0, r.height() * 0.55),
            );
            drum_glyph(
                painter,
                glyph_rect,
                glyph,
                if lit > 0.25 {
                    CYAN_BRIGHT
                } else {
                    Color32::from_rgb(0xd8, 0xdd, 0xe2)
                },
                ghost,
            );
            painter.text(
                pos2(r.center().x, r.bottom() - 8.0),
                Align2::CENTER_CENTER,
                hint,
                FontId::monospace(8.5),
                if lit > 0.25 { CYAN } else { WELL_TXT },
            );
            if hovered && down {
                struck = Some(idx);
            }
        };

        for (i, &(name, hint, _, _, ghost)) in PAD_TOP.iter().enumerate() {
            let act_idx = pad_activity_index(name);
            let pad_rect = Rect::from_min_size(
                pos2(rect.left() + i as f32 * (top_w + gap), rect.top() + 2.0),
                vec2(top_w, row_h),
            );
            let act = if ghost {
                self.ghost_flash
            } else {
                activity[act_idx]
            };
            draw_pad(painter, pad_rect, act_idx, ghost, hint, act, i);
        }
        for (i, &(name, hint, _, _, ghost)) in PAD_BOTTOM.iter().enumerate() {
            let act_idx = pad_activity_index(name);
            let pad_rect = Rect::from_min_size(
                pos2(
                    rect.left() + i as f32 * (bot_w + gap),
                    rect.top() + 2.0 + row_h + gap,
                ),
                vec2(bot_w, row_h),
            );
            draw_pad(
                painter,
                pad_rect,
                act_idx,
                ghost,
                hint,
                activity[act_idx],
                4 + i,
            );
        }

        // Strike on press edge; dragging across pads re-strikes, drummily
        match struck {
            Some(idx) if self.mouse_pad_down != Some(idx) => {
                let (name, _, _, base_vel, _) = if idx < 4 {
                    PAD_TOP[idx]
                } else {
                    PAD_BOTTOM[idx - 4]
                };
                let depth = pointer
                    .map(|p| ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0))
                    .unwrap_or(0.7);
                let vel = (base_vel * (0.6 + 0.6 * depth)).clamp(0.1, 1.0);
                if let Some(note) = crate::drums::note_from_name(name) {
                    // The pads play the live board (board 0)
                    self.voice_manager.lock().note_on_channel(
                        note,
                        vel,
                        crate::drums::DRUM_CHANNEL,
                    );
                    if idx == 3 {
                        self.ghost_flash = 1.0;
                    }
                }
                self.mouse_pad_down = Some(idx);
            }
            Some(_) => {}
            None => self.mouse_pad_down = None,
        }
    }

    fn get_note_from_pointer(&self, pos: egui::Pos2, rect: Rect) -> Option<u8> {
        // The pointer may be over the pad grid to the right of the piano
        if pos.x >= rect.right() || pos.y < rect.top() {
            return None;
        }
        let rel_pos = pos - rect.min;
        let octave_width = rect.width() / (OCTAVES as f32);
        let x_in_keyboard = rel_pos.x;
        let y = rel_pos.y;

        let white_key_width = octave_width / 7.0;
        let black_key_width = white_key_width * 0.6;
        let black_key_height = rect.height() * 0.6;

        // Calculate the visual octave and key within the keyboard
        let visual_octave = (x_in_keyboard / octave_width) as i32;
        let x_in_octave = x_in_keyboard % octave_width;

        // Check black keys first
        for (i, &key_index) in BLACK_KEY_INDICES.iter().enumerate() {
            let x = match i {
                0 => white_key_width * 0.75,
                1 => white_key_width * 1.75,
                2 => white_key_width * 3.75,
                3 => white_key_width * 4.75,
                4 => white_key_width * 5.75,
                _ => unreachable!(),
            };
            if x_in_octave >= x && x_in_octave < x + black_key_width && y < black_key_height {
                return self.calculate_midi_note(visual_octave, key_index);
            }
        }

        // If not a black key, it must be a white key
        let white_key_index = (x_in_octave / white_key_width) as usize;
        if white_key_index < WHITE_KEY_INDICES.len() {
            let key_index = WHITE_KEY_INDICES[white_key_index];
            return self.calculate_midi_note(visual_octave, key_index);
        }

        None
    }

    fn release_window_notes(&mut self) {
        if !self.pressed_keys.is_empty() || self.active_mouse_note.is_some() {
            let mut vm = self.voice_manager.lock();
            for (_, note) in self.pressed_keys.drain() {
                vm.note_off(note);
            }
            if let Some(note) = self.active_mouse_note.take() {
                vm.note_off(note);
            }
        }
        self.pressed_drum_keys.clear();
        self.mouse_pad_down = None;
    }

    fn handle_keyboard_input(&mut self, ctx: &egui::Context) {
        // A focus-lost event need not carry key-up or pointer-up events.
        // egui can retain keys_down, so checking that set alone is insufficient.
        if !ctx.input(|i| i.focused) {
            self.release_window_notes();
            return;
        }
        // The two manuals: Z row + home-row sharps (one octave), Q row +
        // number-row sharps (an octave and a fifth, one octave up)
        const KEYS: [Key; 32] = [
            Key::Z,
            Key::S,
            Key::X,
            Key::D,
            Key::C,
            Key::V,
            Key::G,
            Key::B,
            Key::H,
            Key::N,
            Key::J,
            Key::M,
            Key::Q,
            Key::Num2,
            Key::W,
            Key::Num3,
            Key::E,
            Key::R,
            Key::Num5,
            Key::T,
            Key::Num6,
            Key::Y,
            Key::Num7,
            Key::U,
            Key::I,
            Key::Num9,
            Key::O,
            Key::Num0,
            Key::P,
            Key::OpenBracket,
            Key::Equals,
            Key::CloseBracket,
        ];

        // Octave switching lives on the arrows alone now — every other
        // key is an instrument
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            self.shift_octave(1);
        }
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            self.shift_octave(-1);
        }

        // Keys pressed as part of an OS shortcut (Cmd/Alt chords) are not
        // note presses
        let chord = ctx.input(|i| i.modifiers.command || i.modifiers.alt);

        for &key in KEYS.iter() {
            if ctx.input(|i| i.key_pressed(key)) && !chord && !self.pressed_keys.contains_key(&key)
            {
                if let Some(note) = self.key_to_note(key) {
                    self.play_note(note, 0.85);
                    self.pressed_keys.insert(key, note);
                }
            }
            if ctx.input(|i| i.key_released(key)) {
                // Stop the note this key actually started, not whatever it
                // would map to now
                if let Some(note) = self.pressed_keys.remove(&key) {
                    self.stop_note(note);
                }
            }
        }

        // The right-hand 909 pads: K L ; ' over , . / — one-shots on the
        // live board's channel (board 0), Shift is the accent line
        let shift = ctx.input(|i| i.modifiers.shift);
        for &(name, _, key, base_vel, _) in PAD_TOP.iter().chain(PAD_BOTTOM.iter()) {
            if ctx.input(|i| i.key_pressed(key)) && !chord && !self.pressed_drum_keys.contains(&key)
            {
                self.pressed_drum_keys.insert(key);
                if let Some(note) = crate::drums::note_from_name(name) {
                    let vel = if shift {
                        (base_vel + 0.3).min(1.0)
                    } else {
                        base_vel
                    };
                    self.voice_manager.lock().note_on_channel(
                        note,
                        vel,
                        crate::drums::DRUM_CHANNEL,
                    );
                    if key == Key::Quote {
                        self.ghost_flash = 1.0;
                    }
                }
            }
            if ctx.input(|i| i.key_released(key)) {
                self.pressed_drum_keys.remove(&key);
            }
        }

        // Release events can be lost (focus loss, OS dialogs, shortcuts).
        // Reconcile with the live key state so no note drones on and no key
        // is left "pressed" and refusing to retrigger.
        let stale: Vec<Key> = ctx.input(|i| {
            self.pressed_keys
                .keys()
                .copied()
                .filter(|k| !i.keys_down.contains(k))
                .collect()
        });
        for key in stale {
            if let Some(note) = self.pressed_keys.remove(&key) {
                self.stop_note(note);
            }
        }
        let stale_pads: Vec<Key> = ctx.input(|i| {
            self.pressed_drum_keys
                .iter()
                .copied()
                .filter(|k| !i.keys_down.contains(k))
                .collect()
        });
        for key in stale_pads {
            self.pressed_drum_keys.remove(&key);
        }
    }

    /// Change octave like a performance switch: notes you are holding
    /// jump to the new register instead of dying (they could never
    /// re-trigger while held — egui ignores OS key repeats).
    fn shift_octave(&mut self, delta: i32) {
        let new_octave = (self.current_octave + delta).clamp(0, 8);
        if new_octave == self.current_octave {
            return;
        }
        let semis = (new_octave - self.current_octave) * 12;
        {
            let mut vm = self.voice_manager.lock();
            for note in self.pressed_keys.values_mut() {
                let moved = (*note as i32 + semis).clamp(0, 127) as u8;
                vm.note_off(*note);
                vm.note_on(moved, 0.9);
                *note = moved;
            }
        }
        // The mouse note re-triggers naturally next frame from the pointer
        if let Some(note) = self.active_mouse_note.take() {
            self.stop_note(note);
        }
        self.current_octave = new_octave;
        self.voice_manager
            .lock()
            .set_ui_octave(self.current_octave as f32);
    }

    fn handle_mouse_input(&mut self, ui: &egui::Ui, rect: Rect, response: &egui::Response) {
        // Hold the note for as long as the mouse button is down on the keyboard,
        // gliding to a new note when the pointer drags across key boundaries
        if ui.input(|i| i.focused && i.pointer.primary_down())
            && (response.is_pointer_button_down_on() || response.dragged())
        {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if let Some(note) = self.get_note_from_pointer(pos, rect) {
                    if Some(note) != self.active_mouse_note {
                        if let Some(old_note) = self.active_mouse_note.take() {
                            self.stop_note(old_note);
                        }
                        // Strike position is velocity: the base of the key
                        // plays hard, the top plays soft — like a real key
                        // has leverage
                        let depth = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                        let velocity = 0.45 + 0.55 * depth;
                        self.play_note(note, velocity);
                        self.active_mouse_note = Some(note);
                    }
                }
            }
        } else if let Some(old_note) = self.active_mouse_note.take() {
            self.stop_note(old_note);
        }
    }

    fn key_to_note(&self, key: Key) -> Option<u8> {
        let base_index = match key {
            Key::Z => 0,
            Key::S => 1,
            Key::X => 2,
            Key::D => 3,
            Key::C => 4,
            Key::V => 5,
            Key::G => 6,
            Key::B => 7,
            Key::H => 8,
            Key::N => 9,
            Key::J => 10,
            Key::M => 11,
            Key::Q => 12,
            Key::Num2 => 13,
            Key::W => 14,
            Key::Num3 => 15,
            Key::E => 16,
            Key::R => 17,
            Key::Num5 => 18,
            Key::T => 19,
            Key::Num6 => 20,
            Key::Y => 21,
            Key::Num7 => 22,
            Key::U => 23,
            Key::I => 24,
            Key::Num9 => 25,
            Key::O => 26,
            Key::Num0 => 27,
            Key::P => 28,
            Key::OpenBracket => 29,
            Key::Equals => 30,
            Key::CloseBracket => 31,
            _ => return None,
        };

        let octave_offset = base_index / 12;
        let note_index = base_index % 12;
        self.calculate_midi_note(octave_offset, note_index.try_into().unwrap())
    }

    fn calculate_midi_note(&self, visual_octave: i32, key_index: usize) -> Option<u8> {
        let base_note = (self.current_octave + visual_octave) * 12 + key_index as i32;
        if base_note >= 0 && base_note <= 127 {
            Some(base_note as u8)
        } else {
            None
        }
    }

    fn play_note(&mut self, note: u8, velocity: f32) {
        self.voice_manager.lock().note_on(note, velocity);
    }

    fn stop_note(&mut self, note: u8) {
        self.voice_manager.lock().note_off(note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At the size the window opens with, everything is in it. A low window
    /// scrolls down to the rest, and only one under 1350 points wide has to
    /// scroll sideways.
    #[test]
    fn everything_fits_in_the_window() {
        for size in [WINDOW, [1350.0, WINDOW_MIN[1]]] {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
            let mut ui = SynthUI::new(vm);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), size.into());
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            // egui only learns in the first frame how high the keyboard is
            let ctx = egui::Context::default();
            let mut frame = || ctx.run(input.clone(), |ctx| ui.update(ctx));
            frame();
            frame();
            let output = frame();
            for clipped in &output.shapes {
                let Shape::Text(text) = &clipped.shape else {
                    continue;
                };
                let at = clipped.shape.visual_bounding_rect();
                let fits = if size == WINDOW {
                    clipped.clip_rect.contains_rect(at)
                } else {
                    at.right() <= screen.right()
                };
                assert!(fits, "{size:?}: `{}` is at {at:?}", text.galley.text());
            }
        }
    }

    #[test]
    fn a_key_has_the_name_that_songs_give_it() {
        let song = crate::song::parse_song_text("track t\nC4:1\n").unwrap();
        let c4 = song.events.iter().find_map(|e| match e.kind {
            crate::song::EventKind::NoteOn { note, .. } => Some(note),
            _ => None,
        });

        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(vm);
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
                focused: true,
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| ui.update(ctx))
        };
        frame(vec![]);
        frame(vec![]);
        let shapes = frame(vec![]).shapes;
        let name = shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(text) if text.galley.text() == "C4" => Some(s.shape.visual_bounding_rect()),
            _ => None,
        });
        let pos = name.expect("a key called C4").center();
        frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(ui.active_mouse_note, c4);
    }

    /// Runs the window for `seconds` at 10 Hz, with the engine alongside, and
    /// returns how long the last frame is content to wait for the next.
    fn run_window(ui: &mut SynthUI, ctx: &egui::Context, seconds: f64) -> Duration {
        let mut wait = Duration::ZERO;
        for _ in 0..(seconds * 10.0) as usize {
            {
                let mut vm = ui.voice_manager.lock();
                for _ in 0..4800 {
                    vm.render_next();
                }
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
                time: Some(ctx.input(|i| i.time) + 0.1),
                focused: true,
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| ui.update(ctx));
            wait = frame.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        wait
    }

    #[test]
    fn the_window_sleeps_until_there_is_sound_and_sleeps_again_after_it() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        let ctx = egui::Context::default();
        let hour = Duration::from_secs(3600);
        assert!(
            run_window(&mut ui, &ctx, 1.0) > hour,
            "a silent window redraws"
        );

        vm.lock().note_on(60, 0.8);
        assert!(run_window(&mut ui, &ctx, 0.5) <= Duration::from_millis(33));

        vm.lock().note_off(60);
        assert!(
            run_window(&mut ui, &ctx, 12.0) > hour,
            "it redraws after the sound is gone"
        );
    }

    #[test]
    fn a_song_with_a_vocal_has_its_notes_behind_a_button() {
        let ctx = egui::Context::default();
        let mut ui = SynthUI::new(Arc::new(Mutex::new(VoiceManager::new(48000.0, 10))));
        let mut time = 0.0;
        let mut frame = |ui: &mut SynthUI, events: Vec<egui::Event>| -> Vec<(String, Rect)> {
            time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW_MIN.into())),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| ui.update(ctx));
            let text = |s: &egui::epaint::ClippedShape| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), s.shape.visual_bounding_rect())),
                _ => None,
            };
            output.shapes.iter().filter_map(text).collect()
        };
        let find = |texts: &[(String, Rect)], word: &str| texts.iter().find(|t| t.0 == word).map(|t| t.1);
        frame(&mut ui, vec![]);
        assert!(find(&frame(&mut ui, vec![]), "Tuner").is_none(), "a tuner without a vocal");

        let song = crate::tune::roll::tests::Song::new("window");
        ui.set_tuner(song.page(), false);
        frame(&mut ui, vec![]);
        let (oscillator, beat) = (tracked("osc 1"), "beat");
        for open in [true, false] {
            let texts = frame(&mut ui, vec![]);
            let pos = find(&texts, "Tuner").expect("no way to the tuner").center();
            assert!(find(&texts, beat).is_some() != open);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut ui, vec![egui::Event::PointerMoved(pos)]);
            frame(&mut ui, vec![button(true)]);
            frame(&mut ui, vec![button(false)]);
            let texts = frame(&mut ui, vec![]);
            assert_eq!(find(&texts, beat).is_some(), open, "the notes");
            assert_eq!(find(&texts, &oscillator).is_some(), !open, "the knobs");
        }
    }

    #[test]
    fn the_doorbell_rings_once_for_each_change() {
        let mut vm = VoiceManager::new(48000.0, 10);
        let (bell, mut seen) = (Doorbell::default(), None);
        bell.ring(&vm, &mut seen, false);
        assert_eq!(bell.rung(), (true, false), "the first look is news");
        bell.ring(&vm, &mut seen, false);
        assert_eq!(bell.rung(), (false, false), "nothing moved");

        Param::Cutoff.apply(&mut vm, 432.0); // as a song would
        bell.ring(&vm, &mut seen, false);
        assert_eq!(bell.rung(), (true, false));
        vm.note_on(60, 0.8); // as a MIDI keyboard would
        bell.ring(&vm, &mut seen, true);
        bell.ring(&vm, &mut seen, false);
        assert_eq!(bell.rung(), (true, true), "a ring waits to be answered");
    }

    #[test]
    fn a_save_that_fails_says_why_without_being_pointed_at() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(vm);
        ui.save_error = Some("Not saved in patches: Read-only file system".into());
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut frame = || ctx.run(input.clone(), |ctx| ui.update(ctx));
        // (a new area is only measured in its first frame)
        frame();
        frame();
        let shown = frame().shapes.iter().any(|s| match &s.shape {
            Shape::Text(text) => text.galley.text().contains("Read-only file system"),
            _ => false,
        });
        assert!(shown);
    }

    #[test]
    fn the_strip_lights_a_patch_only_while_it_is_what_you_hear() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        let (name, text) = crate::patch::FACTORY[1];
        let (init, init_text) = crate::patch::FACTORY[0];
        let lit = |ui: &SynthUI, name: &str, text: &str| {
            ui.is_chosen(name, text) && ui.patch_untouched()
        };
        assert!(lit(&ui, init, init_text), "the synth powers on in Init");
        ui.select_patch(name, text);
        assert!(lit(&ui, name, text) && !lit(&ui, init, init_text));

        ui.shift_octave(1);
        ui.display.capture(&vm.lock());
        assert!(lit(&ui, name, text), "another octave is the same sound");

        Param::Cutoff.apply(&mut vm.lock(), 432.0); // as a song would
        ui.display.capture(&vm.lock());
        assert!(!lit(&ui, name, text), "it is not that patch any more");

        ui.select_patch(name, text);
        assert!(lit(&ui, name, text), "choosing it again brings it back");

        // The player's own version of a factory patch, under the same name
        let mine = format!("{text}\ncutoff 432\n");
        ui.select_patch(name, &mine);
        assert!(lit(&ui, name, &mine) && !lit(&ui, name, text));
    }

    #[test]
    fn a_window_over_a_song_moves_nothing_and_shows_what_is_there() {
        let mut vm = VoiceManager::new(48000.0, 10);
        Param::Cutoff.apply(&mut vm, 432.0); // as `--keys` would
        let before = vm.params;
        let vm = Arc::new(Mutex::new(vm));
        let ui = SynthUI::over_a_song(Arc::clone(&vm));
        assert!(vm.lock().params == before, "the window turned a knob");
        assert!(ui.display.params == before, "the window shows something else");
        assert!(ui.patch.is_none(), "a patch is lit that nobody chose");
    }

    /// Over a song a double-click goes back to where the song starts, for every
    /// knob there is; without one it goes to Init. Never run.
    #[test]
    fn a_double_click_goes_back_to_where_the_song_starts() {
        use crate::song::{parse_song_text, Player, PARAM_DEFS};
        let text = "bpm 120\nset volume=0.3 waveform=1\nautomate cutoff\n900 3000:8\n\
                    track beat kit=909 comp_threshold=-30\nBD:4 BD:4\ntrack hats kit=909\nCH:4\n\
                    set beat.bd_tune=0.8 hats.hh_tune=0.9\n";
        let mut vm = VoiceManager::new(48000.0, 10);
        let mut player = Player::new(&mut vm, parse_song_text(text).unwrap());
        player.cue().store(true, AtomicOrdering::Relaxed);
        let begun = (0..48_000).any(|_| {
            player.step(&mut vm);
            vm.params.volume == 0.3
        });
        assert!(begun, "the song never began");
        let start = vm.params;
        assert!((start.volume, start.bd_tune) == (0.3, 0.8));
        let vm = Arc::new(Mutex::new(vm));
        for def in PARAM_DEFS {
            if let Some(there) = def.param.read(&start) {
                assert_eq!(home(&vm, def.param), there, "{}", def.name);
            }
        }

        let clicked = |vm: &Arc<Mutex<VoiceManager>>| {
            Param::Volume.apply(&mut vm.lock(), 0.6);
            let (ctx, pos) = (egui::Context::default(), pos2(40.0, 40.0));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let over = vec![egui::Event::PointerMoved(pos)];
            let click = || [vec![button(true)], vec![button(false)]];
            let mut value = 0.6;
            for (n, events) in [over, vec![]].into_iter().chain(click()).chain(click()).enumerate() {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 200.0))),
                    time: Some(0.05 * n as f64),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        param_knob(ui, vm, "Level", Param::Volume, &mut value, fmt_pct);
                    });
                });
            }
            let volume = vm.lock().params.volume;
            assert_eq!(value, volume);
            volume
        };
        assert_eq!(clicked(&vm), 0.3);
        let alone = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        assert_eq!(Some(clicked(&alone)), crate::patch::init_value(Param::Volume));
    }

    #[test]
    fn focus_loss_releases_window_notes_without_key_up_events() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut synth = SynthUI::new(Arc::clone(&vm));
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            focused: true,
            events: vec![egui::Event::Key {
                key: Key::Z,
                physical_key: Some(Key::Z),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        });
        synth.handle_keyboard_input(&ctx);
        let key_note = synth.pressed_keys[&Key::Z];
        vm.lock().note_on(61, 0.8);
        synth.active_mouse_note = Some(61);
        vm.lock().note_on(72, 0.8); // a separate MIDI key stays held
        let _ = ctx.end_pass();

        ctx.begin_pass(egui::RawInput {
            focused: false,
            events: vec![egui::Event::WindowFocused(false)],
            ..Default::default()
        });
        assert!(ctx.input(|i| i.keys_down.contains(&Key::Z)));
        synth.handle_keyboard_input(&ctx);
        let notes = vm.lock().held_note_states();
        assert!(!notes[key_note as usize]);
        assert!(!notes[61]);
        assert!(notes[72]);
        assert!(synth.pressed_keys.is_empty());
        assert!(synth.active_mouse_note.is_none());
        let _ = ctx.end_pass();

        // Restoring focus with stale keys_down must not re-trigger the note.
        ctx.begin_pass(egui::RawInput {
            focused: true,
            ..Default::default()
        });
        synth.handle_keyboard_input(&ctx);
        assert!(!vm.lock().held_note_states()[key_note as usize]);
        let _ = ctx.end_pass();
    }
}
