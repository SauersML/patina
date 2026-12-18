use eframe::egui::epaint::RectShape;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Pos2, Rect, RichText,
    Sense, Shape, Stroke, Vec2,
};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::aurora_gpu;
use crate::host_params::param_defs;
use crate::macros::Wiring;
use crate::pages::{tab, Panel, ParamHost, Sound};
use crate::patch_shelf as shelf;
use crate::settings;
use crate::song::Param;
use crate::surface;
use crate::tune::roll;
use crate::voice_manager::{ParamValues, VoiceManager, SCOPE_LEN};

// The materials and the widgets, shared with the plugin (src/editor.rs)
use crate::panel::{
    drum_glyph, gr_needle_step, gradient_quad, rail_shapes, step_button, well, Plate, EBONY,
    EBONY_EDGE, INSET, IVORY, IVORY_SHADE, LAMPLIGHT, PHOSPHOR, TOUCH, TOUCH_DEEP, TOUCH_HI,
    TOUCH_INK, TOUCH_TXT, TXT, TXT_MID, WELL_TXT,
};

mod block;
mod sounds;
pub mod space;

/// The size the window opens with, and the smallest it can be made.
pub const WINDOW: [f32; 2] = [1380.0, 900.0];
pub const WINDOW_MIN: [f32; 2] = [1000.0, 624.0];

/// What Windows puts around a window: its edges, and the title bar.
const FRAME: Vec2 = vec2(16.0, 40.0);

/// The corner of a new window and its size inside the frame, when this part of
/// the screen is free.
pub fn opening(free: Rect) -> Rect {
    let room = free.size() - FRAME;
    let size = room.min(WINDOW.into()).max(WINDOW_MIN.into());
    let spare = ((room - size) / 2.0).max(Vec2::ZERO);
    Rect::from_min_size(free.min + spare, size)
}

/// What a new window has behind its controls: the plate, or the sky.
const SKY_BY_DEFAULT: bool = false;

/// The computer keys' letters, on ivory.
const KEY_HINT: Color32 = Color32::from_rgb(0x4f, 0x47, 0x37);

/// How long the white keys are. In a window lower than 700 points they get
/// shorter first, so that the page above them keeps its size.
fn key_height(window: f32) -> f32 {
    (84.0 - (700.0 - window).max(0.0)).max(52.0)
}

/// The pedal lies under the keys, as the space bar does under the letters: how
/// high it is, and how far below them.
const PEDAL: f32 = 13.0;
const PEDAL_GAP: f32 = 4.0;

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
    sample_rate: f32,
    notes: [bool; 128],
    drums: [f32; crate::drums::DrumVoice::COUNT],
    /// The bus compressor's control voltage: what its meter reads.
    comp_gr: f32,
    /// The channel whose sound the next key plays.
    keys: u16,
    /// The player's sustain pedal is down.
    pedal: bool,
}

impl DisplaySnapshot {
    fn new() -> Self {
        Self {
            params: ParamValues::default(),
            scope: [0.0; SCOPE_LEN],
            scope_len: 0,
            sample_rate: 48_000.0,
            notes: [false; 128],
            drums: [0.0; crate::drums::DrumVoice::COUNT],
            comp_gr: 0.0,
            keys: 0,
            pedal: false,
        }
    }

    fn capture(&mut self, vm: &VoiceManager) {
        self.params = vm.as_played();
        self.sample_rate = vm.sample_rate();
        self.notes = vm.held_note_states();
        self.drums = vm.drum_activity();
        self.comp_gr = vm.comp_gain_reduction_db();
        self.keys = vm.keys_channel();
        self.pedal = vm.wheels().pedal;
        let (a, b) = vm.scope.as_slices();
        self.scope[..a.len()].copy_from_slice(a);
        self.scope[a.len()..a.len() + b.len()].copy_from_slice(b);
        self.scope_len = a.len() + b.len();
    }

    /// Without a sound output the engine stands still, and so would its last
    /// wave, its keys and its meter. None of that is heard.
    fn hush(&mut self) {
        self.scope_len = 0;
        self.notes = [false; 128];
        self.drums = [0.0; crate::drums::DrumVoice::COUNT];
        self.comp_gr = 0.0;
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
    /// It is a synth block, with knobs of its own.
    face: Option<block::Face>,
}

impl Chosen {
    /// Do the controls stand as the patch has them? The octave is where the
    /// hands are, not part of the sound.
    fn is_set(&self, knobs: ParamValues) -> bool {
        let level = |p: ParamValues| ParamValues {
            ui_octave: 0.0,
            ..p
        };
        level(self.set) == level(knobs) && self.face.as_ref().map_or(true, |face| face.is_set())
    }

    /// Its text, with the controls where they stand now.
    fn written(&self, now: &ParamValues) -> String {
        match &self.face {
            Some(face) => crate::patch::with_block(&self.text, &face.knobs, &face.hand, &self.set, now),
            None => crate::patch::serialize(now),
        }
    }
}

/// The engine as the panel's host: it shows what the last look at the engine
/// found, and what the panel sets goes straight in.
struct Engine {
    vm: Arc<Mutex<VoiceManager>>,
    shown: Mutex<ParamValues>,
    params: Vec<Param>,
    /// Where the song starts with each of `params`; None: there is no song.
    starts: Mutex<Vec<Option<f32>>>,
}

impl Engine {
    fn look_where_the_song_starts(&self, vm: &VoiceManager) {
        let start = |&param: &Param| Some(param.switch_index(vm.song_start(param)?));
        *self.starts.lock() = self.params.iter().map(start).collect();
    }
}

impl ParamHost for Engine {
    fn get(&self, index: usize) -> f32 {
        let param = self.params[index];
        let value = param.read(&self.shown.lock());
        param.switch_index(value.expect("a host parameter is in the snapshot"))
    }

    fn set(&self, index: usize, value: f32) {
        let param = self.params[index];
        let mut vm = self.vm.lock();
        let before = vm.params;
        param.apply(&mut vm, param.switch_value(value));
        if param == Param::WaveformSel {
            // In a patch `waveform` sets all three oscillators. On the panel
            // it is the first one's, and the others stay as they are.
            Param::Osc2Wave.apply(&mut vm, before.osc2_wave as u8 as f32);
            Param::Osc3Wave.apply(&mut vm, before.osc3_wave as u8 as f32);
        }
        *self.shown.lock() = vm.as_played();
    }

    fn begin_gesture(&self, _index: usize) {}
    fn end_gesture(&self, _index: usize) {}

    fn home(&self, index: usize) -> Option<f32> {
        self.starts.lock()[index]
    }

    fn wiring(&self) -> Wiring {
        self.shown.lock().wiring
    }
}

pub struct SynthUI {
    /// The tracks the keyboard can play (`--keys`).
    offers: Vec<crate::keys::Offer>,
    /// What the song sets as it begins, when the panel last asked where it starts.
    song_sets: Option<Vec<(Param, f32)>>,
    /// The notes of the song's vocal, and whether they are shown in place of
    /// the knobs.
    tuner: Option<roll::Page>,
    tuner_open: bool,
    /// Space for a song that was opened here and has neither of the two pages.
    space: Option<space::Space>,
    /// The song as one surface, in place of everything else (`--surface`), and the
    /// key that a hand holds down on it.
    surface: Option<surface::Page>,
    finger: Option<(u16, u8)>,
    /// The songs that were open here and are still being left.
    leaving: Vec<JoinHandle<()>>,
    current_octave: i32,
    engine: Arc<Engine>,
    panel: Panel,
    active_mouse_note: Option<u8>,
    /// The patch last chosen or saved.
    patch: Option<Chosen>,
    /// A synth block that was chosen and is being read, and what was wrong with
    /// the last one.
    coming: Option<block::Coming>,
    block_error: Option<String>,
    /// What the patch menu found in patches/ when it was opened.
    saved: Vec<(String, String)>,
    /// What somebody changed and left without saving it, until the window
    /// closes: the patch it began as, and its text.
    kept: Vec<(String, String)>,
    save_error: Option<String>,
    /// Why a song that somebody wanted to open here isn't open, or what was saved before
    /// it came, until a click.
    said: Option<String>,
    /// The song that is being read, and takes the window then.
    opening: Option<String>,
    /// A sound output, and the system's MIDI service.
    no_sound: Missing,
    /// It isn't there because macOS waits for an answer.
    asked: bool,
    no_midi: Missing,
    voice_manager: Arc<Mutex<VoiceManager>>,
    /// Where the gain-reduction meter's needle is, and how fast it swings.
    comp_needle: f32,
    comp_needle_vel: f32,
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
    display: DisplaySnapshot,
    plate: Option<Plate>,
    /// The animated sky behind the trays, for those who like it, and whether
    /// this window can draw it.
    sky: bool,
    can_draw_sky: bool,
    /// Where the choice of the sky is kept.
    settings: Option<PathBuf>,
    /// Slow-smoothed engine signals feeding the sky: loudness, filter
    /// openness, and an integrated cloud-drift phase.
    mood_energy: f32,
    mood_bright: f32,
    sky_phase: f32,
    /// Seconds the sky has moved for; it rests while the window sleeps.
    sky_time: f32,
    /// Resize debounce: the plate is painted again once the size holds.
    pending_size: [usize; 2],
    size_stable_frames: u32,
}

/// Something the computer lacks, and whether the window still says so: until
/// the note is clicked, or the thing is there.
#[derive(Default)]
struct Missing {
    now: bool,
    said: bool,
}

impl Missing {
    fn set(&mut self, missing: bool) {
        if missing != self.now {
            self.now = missing;
            self.said = missing;
        }
    }
}

const NO_SOUND: &str = "No sound output. Patina plays as soon as there is one.";
const ASKED: &str = "macOS is asking about the microphone. Patina can play after either answer.";
const NO_MIDI: &str = "No MIDI yet: this computer's MIDI service doesn't answer. \
     The keys in this window play.";

/// A note under the rail that stays in sight. Returns whether it was clicked.
fn note(ui: &egui::Ui, at: Pos2, words: &str) -> bool {
    egui::Area::new(ui.id().with("note"))
        .order(egui::Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            let words = RichText::new(words).size(14.0);
            let words = egui::Label::new(words).sense(Sense::click());
            egui::Frame::popup(ui.style())
                .show(ui, |ui| ui.add(words))
                .inner
        })
        .inner
        .clicked()
}

/// The tab of the vocal's notes, with the notes themselves as its map, gold
/// where a hand has moved them. A dot by its name: some of it isn't saved.
/// Returns whether it was clicked.
fn tuner_tab(ui: &egui::Ui, corner: Pos2, width: f32, notes: &roll::Page, open: bool) -> bool {
    let (response, map) = tab(ui, corner, width, "Tuner", open);
    let painter = ui.painter();
    let plain = Stroke::new(1.4_f32, TXT.gamma_multiply(0.35));
    for (moved, stroke) in [(false, plain), (true, Stroke::new(2.4_f32, TOUCH_HI))] {
        for (ends, _) in notes.map().filter(|note| note.1 == moved) {
            let ends = ends.map(|at| map.min + at.to_vec2() * map.size());
            painter.line_segment(ends, stroke);
        }
    }
    let mut hint = "the notes of the song's vocal, to be moved by hand".to_string();
    if notes.unsaved() {
        painter.circle_filled(corner + vec2(width - 14.0, 9.0), 2.4, TOUCH);
        hint += "\nedits not saved yet";
    }
    response.on_hover_text(hint).clicked()
}

impl SynthUI {
    /// The window of a synth without a song. Hardware powers on IN a state —
    /// the Polymoog test sheet notes "Preset 8 always comes on first". Patina
    /// comes on in Ember: the first key somebody strikes sounds like something.
    pub fn new(voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        Self::comes_on_in("Ember", voice_manager)
    }

    /// The window of a synth that another program plays (`--osc`). It counts on
    /// every knob being where Init has it.
    pub fn for_a_program(voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        Self::comes_on_in("Init", voice_manager)
    }

    fn comes_on_in(sound: &str, voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        let mut ui = Self::over_a_song(voice_manager);
        let mut factory = crate::patch::FACTORY.iter();
        let (name, text) = factory.find(|(name, _)| *name == sound).expect("a sound of the factory's");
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
        let defs = param_defs();
        let engine = Arc::new(Engine {
            vm: Arc::clone(&voice_manager),
            shown: Mutex::new(display.params),
            params: defs.iter().map(|def| def.param()).collect(),
            starts: Mutex::new(vec![None; defs.len()]),
        });
        Self {
            voice_manager,
            offers,
            song_sets: None,
            tuner: None,
            tuner_open: false,
            space: None,
            surface: None,
            finger: None,
            leaving: Vec::new(),
            panel: Panel::new(engine.clone()),
            engine,
            current_octave: 4,
            active_mouse_note: None,
            patch: None,
            coming: None,
            block_error: None,
            saved: Vec::new(),
            kept: Vec::new(),
            save_error: None,
            said: None,
            opening: None,
            no_sound: Missing::default(),
            asked: false,
            no_midi: Missing::default(),
            comp_needle: 0.0,
            comp_needle_vel: 0.0,
            pressed_keys: HashMap::new(),
            pressed_drum_keys: HashSet::new(),
            mouse_pad_down: None,
            ghost_flash: 0.0,
            theme_applied: false,
            display,
            plate: None,
            sky: SKY_BY_DEFAULT,
            can_draw_sky: false,
            settings: None,
            mood_energy: 0.0,
            mood_bright: 1.0,
            sky_phase: 0.0,
            sky_time: 0.0,
            pending_size: [0, 0],
            size_stable_frames: 0,
        }
    }

    fn select_patch(&mut self, name: &str, text: &str) {
        self.block_error = None;
        if self.coming.as_ref().is_some_and(|c| c.name == name && c.text == text) {
            return;
        }
        // (of two choices the later counts, also when it is read sooner)
        self.coming = None;
        if crate::synth::is_block(text) {
            self.coming = Some(block::Coming::read(name, text, self.display.sample_rate));
            return;
        }
        self.keep_changes(self.display.params);
        let mut vm = self.voice_manager.lock();
        if crate::patch::load(&mut vm, text).is_ok() {
            vm.program = None; // a program change from before the click
            self.patch = Some(Chosen {
                name: name.to_string(),
                text: text.to_string(),
                set: vm.as_played(),
                face: None,
            });
            self.display.params = vm.as_played();
            *self.engine.shown.lock() = vm.as_played();
        }
    }

    /// A block that has been read goes under the keys. If something is wrong with
    /// it, the window says so and everything stays as it was.
    fn arrive(&mut self, ctx: &egui::Context) {
        let Some(coming) = &self.coming else { return };
        let Some(read) = coming.look() else {
            return ctx.request_repaint_after(Duration::from_millis(30));
        };
        let Some(block::Coming { name, text, .. }) = self.coming.take() else { return };
        let (block, warnings) = match read {
            Ok(read) => read,
            Err(e) => {
                self.block_error = Some(format!("{name}: {e}"));
                return;
            }
        };
        self.keep_changes(self.display.params);
        let face = Some(block::Face::of(&block, &text, warnings));
        let mut vm = self.voice_manager.lock();
        // (its lines were checked when it was read)
        if let Err(e) = crate::patch::load(&mut vm, crate::patch::before_the_block(&text)) {
            self.block_error = Some(format!("{name}: {e}"));
            return;
        }
        let old = vm.play_block(block);
        vm.program = None;
        let set = vm.as_played();
        // (freed with the engine unlocked: the audio may be waiting for it)
        drop(vm);
        drop(old);
        self.patch = Some(Chosen { name, text, set, face });
        self.display.params = set;
        *self.engine.shown.lock() = set;
    }

    /// A MIDI program change has loaded the factory's patch at `place`, which
    /// put the knobs as `set` says. They stood as in `before`.
    fn follow_program(&mut self, place: usize, set: ParamValues, before: ParamValues) {
        self.coming = None;
        self.keep_changes(before);
        let (name, text) = crate::patch::FACTORY[place];
        self.patch = Some(Chosen {
            name: name.to_string(),
            text: text.to_string(),
            set,
            face: None,
        });
    }

    /// Before another patch takes its place: keep the one that played, if
    /// somebody had changed it. The engine may already have the next one, so
    /// `knobs` is how the last look at it found them. Writing them all down
    /// takes a while: not while the engine is locked.
    fn keep_changes(&mut self, knobs: ParamValues) {
        let Some(patch) = &self.patch else { return };
        if patch.is_set(knobs) {
            return;
        }
        let began = shelf::began(&patch.name).to_string();
        let text = patch.written(&knobs);
        self.kept.retain(|(other, _)| *other != began);
        self.kept.push((began, text));
    }

    /// Is this the patch last chosen? The name alone does not say: an edited
    /// patches/ember.patch is not the factory's.
    fn is_chosen(&self, name: &str, text: &str) -> bool {
        self.patch
            .as_ref()
            .is_some_and(|p| p.name == name && p.text == text)
    }

    /// Is every control still where the chosen patch has it? A knob, a song
    /// or a MIDI controller may have moved one since.
    fn patch_untouched(&self) -> bool {
        self.patch
            .as_ref()
            .is_some_and(|p| p.is_set(self.display.params))
    }

    fn apply_theme(ctx: &egui::Context) {
        crate::panel::dress(ctx);
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = vec2(10.0, 10.0);
            style.spacing.button_padding = vec2(10.0, 4.0);
        });
    }

    /// The song has a vocal, and this page edits its notes.
    pub fn set_tuner(&mut self, page: roll::Page, open: bool) {
        self.tuner = Some(page);
        self.tuner_open = open;
    }

    /// Before a song takes the window's place: save what was changed here and not saved,
    /// the sounds in `dir` and the tuner's edits beside their song. Returns what there is
    /// to say about it, or why the song can't come.
    pub fn put_away(&mut self, dir: &Path) -> Result<Option<String>, String> {
        if let Some(page) = &mut self.tuner {
            page.leave().map_err(|e| format!("No other song can be opened: the Tuner's edits can't be kept. {e}"))?;
        }
        self.keep_changes(self.display.params);
        let mut names = Vec::new();
        while let Some((_, text)) = self.kept.first() {
            let saved = crate::patch::save_user_text(dir, text);
            let why = |e: std::io::Error| format!("No song can be opened: the sound you changed can't be saved in {}. {e}", dir.display());
            names.push(saved.map_err(why)?);
            self.kept.remove(0);
        }
        Ok(match &names[..] {
            [] => None,
            [name] => Some(format!("The sound you changed is saved as {name}.")),
            names => Some(format!("The sounds you changed are saved as {}.", names.join(", "))),
        })
    }

    /// The engine has a song now, and the window begins anew over it, with these pages.
    /// What this computer has and what the player likes stays. (`put_away` was before.)
    pub fn turn_to_a_song(
        &mut self,
        surface: Option<surface::Page>,
        tuner: Option<roll::Page>,
        space: Option<space::Space>,
    ) {
        let new = Self::over_a_song(Arc::clone(&self.voice_manager));
        let old = std::mem::replace(self, new);
        (self.no_sound, self.asked, self.no_midi) = (old.no_sound, old.asked, old.no_midi);
        (self.sky, self.can_draw_sky, self.settings) = (old.sky, old.can_draw_sky, old.settings);
        (self.theme_applied, self.plate) = (old.theme_applied, old.plate);
        (self.surface, self.tuner, self.space) = (surface, tuner, space);
        // (what somebody is saving there right now still counts, and that can take two
        // seconds. The new song doesn't wait for it, but the window does before it closes)
        self.leaving = old.leaving;
        self.leaving.retain(|song| !song.is_finished());
        if let Some(page) = old.surface {
            self.leaving.push(std::thread::spawn(move || drop(page)));
        }
    }

    /// Space plays the song that was opened here, and stops it.
    pub fn set_space(&mut self, space: space::Space) {
        self.space = Some(space);
    }

    /// This song is being read, and what is open goes on until then.
    pub fn set_opening(&mut self, path: Option<&str>) {
        let name = |path: &str| Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned());
        self.opening = path.and_then(name).map(|name| format!("Opening {name} ..."));
    }

    /// Say this in the window, until a click.
    pub fn say(&mut self, words: String) {
        self.said = Some(words);
    }

    /// The window is this song now, and nothing else.
    pub fn set_surface(&mut self, page: surface::Page) {
        self.surface = Some(page);
    }

    /// The pages of notes hear the song in this booth from now on, and the tuner's
    /// phrases go there.
    pub fn move_notes_to(&mut self, booth: std::sync::Arc<crate::tune::booth::Booth>) {
        if let Some(page) = &mut self.surface {
            page.move_to(Arc::clone(&booth));
        }
        if let Some(song) = &mut self.space {
            song.move_to(Arc::clone(&booth));
        }
        if let Some(page) = &mut self.tuner {
            page.move_to(booth);
        }
    }

    /// The window closes: see to it that no edit is lost, whichever tab is
    /// open.
    pub fn leave(&mut self) {
        // (with the page what the hand did last gets into the song and its file)
        self.surface = None;
        self.leaving.drain(..).for_each(|song| drop(song.join()));
        if let Some(Err(e)) = self.tuner.as_mut().map(|page| page.leave()) {
            eprintln!("the tuner's unsaved edits: {e}");
        }
    }

    /// The sky's shader is installed, so the player may choose it.
    pub fn set_gpu_available(&mut self, on: bool) {
        self.can_draw_sky = on;
    }

    /// Whether there is no sound output.
    pub fn set_sound_missing(&mut self, missing: bool) {
        self.no_sound.set(missing);
    }

    /// Whether that is because macOS asks for the microphone before it lets anybody play.
    pub fn set_asked(&mut self, asked: bool) {
        self.asked = asked;
    }

    fn why_no_sound(&self) -> &'static str {
        if self.asked {
            ASKED
        } else {
            NO_SOUND
        }
    }

    /// `MidiHandler::missing`.
    pub fn set_midi_missing(&mut self, missing: bool) {
        self.no_midi.set(missing);
    }

    /// Open the page that stands `page`th in `Panel::pages`.
    pub fn show_page(&mut self, page: usize) {
        self.panel.open(page);
    }

    pub fn show_sky(&mut self, on: bool) {
        self.sky = on;
    }

    /// Start as `file` says, and keep later choices in it.
    pub fn remember_in(&mut self, file: Option<PathBuf>) {
        if let Some(on) = file.as_deref().and_then(settings::sky) {
            self.sky = on;
        }
        self.settings = file;
    }

    /// Paint the plate at the window's size: at once the first time, and
    /// after a resize as soon as the size has settled.
    fn fit_plate(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect().size().max(vec2(320.0, 240.0));
        let size = [screen.x as usize, screen.y as usize];
        if let Some(plate) = &self.plate {
            if (0..2).all(|i| plate.size[i].abs_diff(size[i]) <= 8) {
                return;
            }
            self.size_stable_frames = if self.pending_size == size {
                self.size_stable_frames + 1
            } else {
                0
            };
            self.pending_size = size;
            if self.size_stable_frames < 12 {
                ctx.request_repaint();
                return;
            }
        }
        self.plate = Some(Plate::paint(ctx, size));
    }

    /// The song on the plate. (Keys on the computer play nothing here.)
    fn show_surface(&mut self, ctx: &egui::Context) {
        let plate = self.plate.as_ref().map(|plate| plate.texture.id());
        let why = self.why_no_sound();
        let Some(page) = &mut self.surface else { return };
        page.keep_up();
        let said = self.opening.as_deref().or(self.said.as_deref());
        let said = said.or(self.no_sound.said.then_some(why));
        let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
        let clicked = bare.show(ctx, |ui| {
            page.show(ui, plate);
            let corner = ui.ctx().screen_rect().right_top() + vec2(-24.0, 24.0);
            said.is_some_and(|words| note(ui, corner, words))
        });
        let finger = page.finger();
        if clicked.inner && self.opening.is_none() && self.said.take().is_none() {
            self.no_sound.said = false;
        }
        self.press(finger);
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        if !self.theme_applied {
            Self::apply_theme(ctx);
            // Claim keyboard focus at launch: apps started from a
            // terminal otherwise leave key events with the terminal
            // until the window is clicked — "the keys don't work"
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            // On Linux nobody says how much the desktop's bars take. (On
            // Windows main.rs asks before there is a window, and macOS fits it
            // in above the Dock by itself)
            let screen = ctx.input(|i| i.viewport().monitor_size);
            if let Some(screen) = screen.filter(|_| cfg!(target_os = "linux")) {
                let free = Rect::from_min_size(Pos2::ZERO, screen - vec2(0.0, 56.0));
                let size = opening(free).size();
                if size != Vec2::from(WINDOW) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                }
            }
            self.theme_applied = true;
        }
        self.arrive(ctx);
        // A minimized window needs no textures, shader passes or panel layout.
        // Input on restore causes a new frame immediately.
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.release_window_notes();
            return;
        }
        self.fit_plate(ctx);
        if self.surface.is_some() {
            return self.show_surface(ctx);
        }
        let sky = self.sky && self.can_draw_sky;

        // A display refresh never waits for an audio buffer. Retain the
        // previous snapshot when audio owns the engine; controls and notes
        // still use their normal write path when the player interacts.
        let (mut program, mut spare) = (None, None);
        if let Some(mut vm) = self.voice_manager.try_lock() {
            if let (Some(face), Some(block)) = (self.patch.as_mut().and_then(|p| p.face.as_mut()), vm.block()) {
                face.look(block);
            }
            spare = vm.spare_block();
            let before = self.display.params;
            program = vm.program.take().map(|(place, set)| (place, set, before));
            self.display.capture(&vm);
            // (`--watch` brings an engine whose tracks may have other numbers)
            if vm.keys_offers() != self.offers {
                self.offers = vm.keys_offers().to_vec();
            }
            // (and with a new text the song may start somewhere else)
            if vm.song_sets != self.song_sets {
                self.song_sets = vm.song_sets.clone();
                self.engine.look_where_the_song_starts(&vm);
            }
            *self.engine.shown.lock() = vm.as_played();
        }
        drop(spare); // (a block that has died away, with the engine unlocked)
        if let Some((place, set, before)) = program {
            self.follow_program(place, set, before);
        }
        if self.no_sound.now {
            self.display.hush();
            // (a key that is held in this window still goes down)
            for &note in self.pressed_keys.values().chain(&self.active_mouse_note) {
                self.display.notes[note as usize] = true;
            }
        }
        // Delayed repaints make egui's stable_dt use its 60 Hz prediction.
        // Use elapsed time so metering and fades keep their duration at 10/30 Hz.
        let since = ctx.input(|i| i.unstable_dt);
        let dt = since.clamp(0.0, 0.25);
        // The sky rests while the window sleeps: a lone frame, such as the
        // once-a-second look for MIDI keyboards, does not nudge it
        let drift = if since < 0.15 { dt } else { 0.0 };

        {
            let p = self.display.params;
            self.current_octave = p.ui_octave.round() as i32;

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
            || (sky && self.mood_energy > 0.01)
            || self.display.comp_gr > 0.05
            || self.comp_needle.abs() > 0.05
            || self.ghost_flash > 0.01;
        if moving {
            let interval_ms = if ctx.input(|i| i.focused) { 33 } else { 100 };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        }

        self.sky_time += drift;
        let time = self.sky_time;

        // Behind everything: the sky, or the plate
        let behind = ctx.layer_painter(egui::LayerId::background());
        if sky {
            let mood = [self.mood_energy, self.mood_bright, self.sky_phase];
            behind.add(aurora_gpu::sky_shape(ctx.screen_rect(), time, mood));
        } else if let Some(plate) = &self.plate {
            behind.image(
                plate.texture.id(),
                ctx.screen_rect(),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        self.handle_keyboard_input(ctx);
        if let Some(song) = &mut self.space {
            if let Err(e) = song.hear() {
                self.said = Some(format!("Space: {e}."));
            }
            if song.is_asked() {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }

        egui::TopBottomPanel::top("header")
            .exact_height(58.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.draw_header(ui));

        let keys = if self.offers.is_empty() {
            0.0
        } else {
            sounds::HEIGHT + 8.0
        };
        let long = key_height(ctx.screen_rect().height());
        egui::TopBottomPanel::bottom("keyboard")
            .exact_height(keys + long + PEDAL_GAP + PEDAL + 17.0) // with the margins below
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 20,
                right: 20,
                top: 9,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                // Graphite shelf under the keys, painted after layout with
                // an unclipped painter so it reaches the window edges
                let screen = ui.ctx().screen_rect();
                let painter = ui.painter().with_clip_rect(screen);
                let bg_idx = painter.add(Shape::Noop);
                if !self.offers.is_empty() {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if let Some(channel) = sounds::row(ui, &self.offers, self.display.keys) {
                        self.voice_manager.lock().play_keys_on(channel);
                        self.display.keys = channel;
                    }
                }
                self.draw_keyboard(ui);
                let core = ui.min_rect();
                let shelf = Rect::from_min_max(
                    pos2(screen.left(), core.top() - 9.5),
                    pos2(screen.right(), screen.bottom()),
                );
                painter.set(bg_idx, Shape::Vec(rail_shapes(shelf)));
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let page = ui.max_rect().shrink2(vec2(24.0, 10.0));
                if let (true, Some(plate)) = (sky, &self.plate) {
                    // The page stands on a sheet of the plate, with the sky
                    // around it
                    let sheet = page.expand2(vec2(12.0, 4.0));
                    let screen = ctx.screen_rect();
                    let on_plate = |at: Pos2| ((at - screen.min) / screen.size()).to_pos2();
                    let part = Rect::from_min_max(on_plate(sheet.min), on_plate(sheet.max));
                    let round = CornerRadius::same(12);
                    let sheet = RectShape::filled(sheet, round, Color32::WHITE);
                    ui.painter()
                        .add(sheet.with_texture(plate.texture.id(), part));
                }
                if let Some(notes) = self.tuner.as_mut().filter(|_| self.tuner_open) {
                    notes.show(&mut ui.new_child(egui::UiBuilder::new().max_rect(page)));
                    return;
                }
                let face = self.patch.as_mut().and_then(|p| p.face.as_mut());
                if let Some(face) = face.filter(|_| self.panel.shows("Synth")) {
                    if let Some((i, v)) = face.show(ui, page) {
                        self.voice_manager.lock().turn_block(i, v);
                    }
                    return;
                }
                let sound = Sound {
                    scope: &self.display.scope[..self.display.scope_len],
                    sample_rate: self.display.sample_rate,
                    drums: self.display.drums,
                    needle: self.comp_needle,
                };
                self.panel.show(ui, page, Some(&sound));
            });
    }

    /// The rail: the name, the pages, the patch, and the octave.
    fn draw_header(&mut self, ui: &mut egui::Ui) {
        let rail = ui.max_rect();
        ui.painter().extend(rail_shapes(rail));
        // macOS draws the window's three buttons in the left corner
        let left = if cfg!(target_os = "macos") {
            86.0
        } else {
            24.0
        };
        let name = ui.painter().text(
            pos2(rail.left() + left, rail.center().y),
            Align2::LEFT_CENTER,
            "Patina",
            FontId::proportional(24.0),
            TOUCH_TXT,
        );
        let mut corner = pos2(name.right() + 16.0, rail.top() + 6.0);
        // In the smallest window seven tabs take no more than five do
        let count = (self.panel.count() + self.tuner.is_some() as usize) as f32;
        let width = ((rail.width() - 750.0) / count).clamp(400.0 / count, 110.0);
        corner.x += self.panel.tabs(ui, corner, width, &mut self.tuner_open);
        if let Some(notes) = &mut self.tuner {
            notes.keep_up(); // the tab shows its notes while it is closed
            self.tuner_open |= tuner_tab(ui, corner, width, notes, self.tuner_open);
            if !self.tuner_open {
                notes.send(); // (Space plays its song on the other tabs too)
            }
            corner.x += width;
        }
        let tabs = corner.x;

        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let right = Rect::from_min_max(pos2(tabs, rail.top()), rail.max - vec2(24.0, 0.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(layout));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 6.0;
        if step_button(ui, "+")
            .on_hover_text("octave up · arrow-up or +")
            .clicked()
        {
            self.shift_octave(1);
        }
        let octave = format!("Octave {}", self.current_octave);
        ui.label(RichText::new(octave).size(13.5).color(TXT))
            .on_hover_text("octave · arrow keys or + / -");
        if step_button(ui, "-")
            .on_hover_text("octave down · arrow-down or -")
            .clicked()
        {
            self.shift_octave(-1);
        }
        ui.add_space(4.0);
        self.panel.volume(ui);
        ui.add_space(8.0);
        let word = |word: &str, on: bool| {
            let color = if on { TOUCH } else { TXT_MID };
            egui::Button::new(RichText::new(word).size(13.5).color(color)).frame(false)
        };
        if self.can_draw_sky
            && ui
                .add(word("Sky", self.sky))
                .on_hover_text("a living sky behind the panel")
                .clicked()
        {
            self.sky = !self.sky;
            if let Some(file) = &self.settings {
                // Where nothing can be written, the choice lasts as long as
                // the window
                let _ = settings::save_sky(file, self.sky);
            }
        }
        let failed = self.save_error.is_some();
        let save = ui.add(word(if failed { "Not saved" } else { "Save" }, failed));
        if save.clicked() {
            self.save_patch();
        }
        // A failed save is in sight until the next one works, or a click on it
        let at = pos2(save.rect.right(), rail.bottom() + 8.0);
        if let Some(words) = &self.opening {
            note(ui, at, words);
        } else if let Some(error) = &self.save_error {
            if note(ui, at, error) {
                self.save_error = None;
            }
        } else if let Some(error) = &self.block_error {
            if note(ui, at, error) {
                self.block_error = None;
            }
        } else if let Some(words) = &self.said {
            if note(ui, at, words) {
                self.said = None;
            }
        } else if self.no_sound.said {
            self.no_sound.said = !note(ui, at, self.why_no_sound());
        } else if let Some(song) = self.space.as_mut().filter(|song| song.waits()) {
            // (as on a song's picture)
            if note(ui, at, "Space to play") {
                song.strike();
            }
        } else if self.no_midi.said {
            self.no_midi.said = !note(ui, at, NO_MIDI);
        }
        ui.add_space(4.0);
        let end = ui.cursor().right();
        let start = (tabs + 8.0).max(end - 300.0);
        let browser = Rect::from_x_y_ranges(start..=end, rail.top() + 12.0..=rail.bottom() - 12.0);
        self.draw_patches(ui, browser);
    }

    /// Keep the knobs as they stand as patches/user-N.patch.
    fn save_patch(&mut self) {
        let params = self.voice_manager.lock().as_played();
        self.save_error = None;
        let dir = crate::patch::dir();
        let text = self.patch.as_ref().map_or_else(|| crate::patch::serialize(&params), |p| p.written(&params));
        match crate::patch::save_user_text(&dir, &text) {
            Ok(name) => {
                let mut face = self.patch.take().and_then(|p| p.face);
                if let Some(face) = &mut face {
                    face.is_now_set();
                }
                self.patch = Some(Chosen { name, text, set: params, face })
            }
            Err(e) => self.save_error = Some(format!("Not saved in {}: {e}", dir.display())),
        }
    }

    /// Every sound for the shelf, with its text. The built-in ones, the
    /// player's own, and what somebody changed and left.
    fn patches(&self) -> Vec<(shelf::Sound<'_>, &str)> {
        let sound = |name, family, about| shelf::Sound {
            name,
            family,
            about,
        };
        let built_in = crate::patches::menu().iter();
        let built_in = built_in.map(|entry| {
            let sound = sound((&entry.name).into(), entry.family, &entry.says);
            (sound, entry.text)
        });
        let saved = self.saved.iter();
        let saved = saved.map(|(name, text)| (sound(name.into(), "yours", ""), &text[..]));
        let mut all: Vec<_> = built_in.chain(saved).collect();
        for (began, text) in &self.kept {
            let at = all.iter().rposition(|(sound, _)| sound.name == *began);
            let family = at.map_or("yours", |at| all[at].0.family);
            let place = at.map_or(all.len(), |at| at + 1);
            let left = sound(shelf::yours(began).into(), family, "As you left it.");
            all.insert(place, (left, &text[..]));
        }
        all
    }

    fn draw_patches(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let (sounds, texts): (Vec<_>, Vec<_>) = self.patches().into_iter().unzip();
        let chosen = sounds
            .iter()
            .zip(&texts)
            .position(|(sound, text)| match &self.coming {
                Some(c) => c.name == sound.name && c.text == *text,
                None => self.is_chosen(&sound.name, text),
            });
        let coming = self.coming.as_ref().map(|c| &c.name[..]);
        let name = coming.or(self.patch.as_ref().map(|patch| &patch.name[..]));
        let changed = coming.is_none() && name.is_some() && !self.patch_untouched();
        let touched = shelf::row(ui, rect, &sounds, chosen, name, changed);
        let pick = touched.picked;
        let pick = pick.map(|i| (sounds[i].name.to_string(), texts[i].to_string()));
        if touched.used {
            self.saved = crate::patch::saved_patches(&crate::patch::dir());
        }
        if let Some((name, text)) = pick {
            self.select_patch(&name, &text);
        }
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
        let white_key_height = key_height(ui.ctx().screen_rect().height());
        // The shelf is split: piano on the left, the 909 pad grid under
        // the right hand — exactly the way the QWERTY layer is arranged
        let pads_width = 300.0f32.min(available_width * 0.26);
        let gap = 12.0;
        let piano_width = available_width - pads_width - gap;
        let white_key_width = piano_width / (7.0 * OCTAVES as f32);
        let black_key_width = white_key_width * 0.6;
        let black_key_height = white_key_height * 0.6;

        let (full_rect, response) = ui.allocate_exact_size(
            Vec2::new(available_width, white_key_height + PEDAL_GAP + PEDAL),
            egui::Sense::click_and_drag(),
        );
        // The piano is pointer-only: surrendering focus kills egui's focus
        // ring and keeps arrow keys free for octave shifting
        response.surrender_focus();
        let rect = Rect::from_min_size(full_rect.min, Vec2::new(piano_width, white_key_height));
        let pads_rect =
            Rect::from_min_max(pos2(rect.right() + gap, full_rect.top()), full_rect.max);
        let pedal_rect = Rect::from_min_max(
            pos2(rect.left(), full_rect.bottom() - PEDAL),
            pos2(rect.right(), full_rect.bottom()),
        );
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

        let bed = rect.union(pedal_rect).expand(3.0);
        ui.painter().rect_filled(bed, CornerRadius::same(6), INSET);
        self.draw_pedal(ui, pedal_rect);
        let painter = ui.painter();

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
                            TOUCH.gamma_multiply(0.20),
                        );
                    }
                    let hovered = hovered_note == Some(note) && !pressed;
                    painter.rect_filled(key_rect, rounding, if pressed { TOUCH } else { IVORY });
                    if hovered {
                        painter.rect_filled(key_rect, rounding, TOUCH.gamma_multiply(0.13));
                    }
                    if !pressed {
                        // Ivory sheen: light falls from the top
                        painter.add(gradient_quad(
                            Rect::from_min_max(
                                key_rect.min,
                                pos2(key_rect.right(), key_rect.top() + 30.0),
                            ),
                            LAMPLIGHT.gamma_multiply(0.35),
                            Color32::TRANSPARENT,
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
                            FontId::proportional(11.0),
                            if pressed { TOUCH_INK } else { KEY_HINT },
                        );
                    }
                    if let Some(hint) = self.key_hint(visual_octave, key_index) {
                        painter.text(
                            pos2(key_rect.center().x, key_rect.max.y - 15.0),
                            Align2::CENTER_CENTER,
                            hint,
                            FontId::proportional(12.5),
                            if pressed { TOUCH_INK } else { KEY_HINT },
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
                        painter.rect_filled(key_rect, rounding, TOUCH.gamma_multiply(0.24));
                    }
                    if !pressed {
                        // Glossy ebony: lit top face
                        painter.add(gradient_quad(
                            Rect::from_min_max(
                                key_rect.min + vec2(1.0, 0.0),
                                pos2(key_rect.right() - 1.0, key_rect.top() + 16.0),
                            ),
                            LAMPLIGHT.gamma_multiply(0.2),
                            Color32::TRANSPARENT,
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
                            FontId::proportional(12.0),
                            if pressed { TOUCH_INK } else { WELL_TXT },
                        );
                    }
                }
            }
        }
    }

    /// The player's sustain pedal, the same that a MIDI keyboard moves. Here it stays down
    /// until it is struck again: one hand is enough to strike a note and turn the knobs
    /// while it sounds.
    fn draw_pedal(&mut self, ui: &egui::Ui, rect: Rect) {
        let hand = ui.interact(rect, ui.id().with("pedal"), Sense::click_and_drag());
        hand.surrender_focus();
        // (as it goes down, like a key: a slow hand is no click)
        let struck = hand.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        // Where there is a song, Space plays it. (With the Tuner open its page hears that.)
        let tuner = self.tuner.as_mut().filter(|page| page.has_a_line());
        let space = !self.tuner_open && tuner.is_none() && self.space.is_none();
        let key = !self.tuner_open && roll::space_struck(ui, egui::Modifiers::NONE);
        match (tuner, &mut self.space) {
            (Some(page), _) if key => {
                page.strike();
                page.send();
            }
            (None, Some(song)) if key => song.strike(),
            _ => {}
        }
        if struck || space && key {
            let mut vm = self.voice_manager.lock();
            let down = !vm.wheels().pedal;
            vm.set_sustain_pedal(down);
            self.display.pedal = down;
        }
        let down = self.display.pedal;
        let color = match (down, hand.hovered()) {
            (true, _) => TOUCH,
            (false, true) => TOUCH_DEEP.gamma_multiply(0.5),
            (false, false) => EBONY,
        };
        ui.painter().rect_filled(rect, CornerRadius::same(3), color);
        let words = match (space, down) {
            (true, false) => "Space holds",
            (true, true) => "Space lets go",
            (false, false) => "Hold",
            (false, true) => "Let go",
        };
        let ink = if down { TOUCH_INK } else { WELL_TXT };
        let font = FontId::proportional(11.0);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, font, ink);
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
                    PHOSPHOR.gamma_multiply(lit * 0.43),
                );
            }
            if hovered {
                painter.rect_filled(r, CornerRadius::same(5), LAMPLIGHT.gamma_multiply(0.06));
            }
            // Lit top face, like the ebony keys
            painter.add(gradient_quad(
                Rect::from_min_max(
                    r.min + vec2(1.0, 0.0),
                    pos2(r.right() - 1.0, r.top() + 12.0),
                ),
                LAMPLIGHT.gamma_multiply(0.12),
                Color32::TRANSPARENT,
            ));
            painter.rect_stroke(
                r,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, if lit > 0.3 { PHOSPHOR } else { EBONY_EDGE }),
                egui::StrokeKind::Inside,
            );
            // On a low pad the letter stands beside the picture, not under it
            let (glyph_at, letter_at) = if r.height() < 36.0 {
                (r.center() - vec2(9.0, 0.0), r.center() + vec2(14.0, 0.0))
            } else {
                let x = r.center().x;
                (
                    pos2(x, r.top() + r.height() * 0.42),
                    pos2(x, r.bottom() - 8.0),
                )
            };
            let glyph_rect =
                Rect::from_center_size(glyph_at, vec2(24.0, (r.height() * 0.55).max(18.0)));
            drum_glyph(
                painter,
                glyph_rect,
                glyph,
                if lit > 0.25 { Color32::WHITE } else { TXT_MID },
                ghost,
            );
            painter.text(
                letter_at,
                Align2::CENTER_CENTER,
                hint,
                FontId::proportional(11.0),
                if lit > 0.25 { PHOSPHOR } else { WELL_TXT },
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
        // The pointer may be over the pad grid to the right of the piano, or
        // over the pedal under it
        if pos.x >= rect.right() || !(rect.top()..=rect.bottom()).contains(&pos.y) {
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

    /// Hold this key of a track, and let go of the one held before.
    fn press(&mut self, finger: Option<(u16, u8, f32)>) {
        let key = finger.map(|(channel, key, _)| (channel, key));
        if key == self.finger {
            return;
        }
        let mut vm = self.voice_manager.lock();
        if let Some((channel, key)) = self.finger {
            vm.note_off_channel(key, channel);
        }
        if let Some((channel, key, velocity)) = finger {
            vm.note_on_channel(key, velocity, channel);
        }
        self.finger = key;
    }

    fn release_window_notes(&mut self) {
        self.press(None);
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
    use crate::host_params::ParamDef;

    /// A new window and its frame lie in the free part of the screen: above a
    /// taskbar of 48 points, or beside one.
    #[test]
    fn a_new_window_is_in_view_as_a_whole() {
        for (width, height) in [
            (1024.0, 768.0),
            (1280.0, 720.0),
            (1366.0, 768.0),
            (1920.0, 1080.0),
        ] {
            let whole = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            for free in [
                whole.with_max_y(height - 48.0),
                whole.with_min_x((width - 1016.0).min(62.0)),
            ] {
                let place = opening(free);
                let framed = Rect::from_min_size(place.min, place.size() + FRAME);
                assert!(free.contains_rect(framed), "{free:?}: {place:?}");
            }
        }
        let large = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1032.0));
        assert_eq!(opening(large).size(), Vec2::from(WINDOW));
    }

    /// A sound with `count` macros that move 24 knobs between them, as many
    /// as there can be.
    fn macros(count: usize) -> String {
        const KNOBS: [&str; 24] = [
            "cutoff",
            "resonance",
            "drive",
            "shaper",
            "osc_fm",
            "pulse_width",
            "noise_cutoff",
            "noise_res",
            "supersaw_detune",
            "supersaw_mix",
            "filter_attack",
            "filter_decay",
            "filter_sustain",
            "filter_release",
            "reverb_wet",
            "reverb_decay",
            "echo_feedback",
            "echo_tone",
            "attack",
            "decay",
            "sustain",
            "release",
            "spring",
            "echo",
        ];
        let defs = param_defs();
        let way = |id: &&str| match defs.iter().find(|def| def.id() == *id) {
            Some(ParamDef::Float(def)) => format!(" {}={}..{}", def.param.name(), def.min, def.max),
            _ => panic!("{id} is no knob"),
        };
        let line = |i: usize| {
            let own: String = KNOBS.iter().skip(i).step_by(count).map(way).collect();
            format!("macro sixteen_letter_{i}=0.5{own}\n")
        };
        (0..count).map(line).collect()
    }

    /// Every word of every page is inside the window, also of the smallest,
    /// where no word lies on another, with the row of a song's sounds and
    /// without. The page Play is there with one macro, with eight, and some
    /// between. (The last page is the tuner's.)
    #[test]
    fn everything_fits_in_the_window() {
        let song = roll::tests::Song::new("fits");
        let mut wrong = Vec::new();
        let sounds = [("growl", 1), ("piano", 2)].map(|(name, channel)| crate::keys::Offer {
            name: name.to_string(),
            channel,
            caution: None,
        });
        let (with, without) = (&sounds[..], &sounds[..0]);
        for (size, offers) in [
            (WINDOW, without),
            (WINDOW_MIN, without),
            (WINDOW_MIN, with),
            ([1800.0, 1120.0], without),
        ] {
            let play = Panel::pages().position(|name| name == "Play").unwrap();
            let few = (0..=play + 1)
                .filter(|&page| page != play)
                .map(|page| (page, 0));
            for (page, count) in few.chain([1, 2, 3, 4, 6, 8].map(|count| (play, count))) {
                let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
                let mut ui = SynthUI::new(vm);
                ui.offers = offers.to_vec();
                if count > 0 {
                    ui.select_patch("macros", &macros(count));
                    let wired = ui.panel.count();
                    assert_eq!(wired, play + 1, "{count} macros: the patch doesn't load");
                    ui.set_tuner(song.page(), false);
                }
                if page < Panel::pages().count() {
                    ui.show_page(page);
                } else {
                    ui.set_tuner(song.page(), true);
                }
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size.into())),
                    ..Default::default()
                };
                // egui may still be finding its sizes in the first frame
                let ctx = egui::Context::default();
                let mut frame = || ctx.run(input.clone(), |ctx| ui.update(ctx));
                frame();
                frame();
                let output = frame();
                let mut words: Vec<(&str, Rect)> = Vec::new();
                for clipped in &output.shapes {
                    let Shape::Text(text) = &clipped.shape else {
                        continue;
                    };
                    let at = clipped.shape.visual_bounding_rect();
                    let word = text.galley.text();
                    if !clipped.clip_rect.contains_rect(at) {
                        let sounds = offers.len();
                        wrong.push(format!(
                            "page {page}, {size:?}, {sounds} sounds: `{word}` is at {at:?}"
                        ));
                    }
                    if size == WINDOW_MIN {
                        words.push((word, at.shrink(1.0)));
                    }
                }
                for (i, (word, at)) in words.iter().enumerate() {
                    if let Some(on) = words[..i].iter().find(|other| other.1.intersects(*at)) {
                        let sounds = offers.len();
                        wrong.push(format!(
                            "page {page}, {sounds} sounds: `{word}` lies on {on:?}"
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The smallest window, with a mouse that clicks on words.
    struct Hand {
        ui: SynthUI,
        ctx: egui::Context,
        time: f64,
    }

    impl Hand {
        fn new() -> Self {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
            Self {
                ui: SynthUI::new(vm),
                ctx: egui::Context::default(),
                time: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW_MIN.into())),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            self.ctx.run(input, |ctx| self.ui.update(ctx))
        }

        /// Where the window says `word`.
        fn find(&mut self, word: &str) -> Option<Pos2> {
            self.frame(vec![]);
            let shapes = self.frame(vec![]).shapes;
            shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text() == word => {
                    Some(s.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
        }

        fn click_on(&mut self, word: &str) {
            let pos = self.find(word).unwrap_or_else(|| panic!("no `{word}`"));
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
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
    fn a_song_with_a_vocal_has_its_notes_on_a_tab() {
        let mut hand = Hand::new();
        assert_eq!(hand.find("Tuner"), None, "a tuner without a vocal");
        let song = roll::tests::Song::new("window");
        hand.ui.set_tuner(song.page(), false);
        // "beat" stands under the notes, "Loudness" on the first page
        for (tab, notes) in [("Tuner", true), ("Synth", false), ("Tuner", true)] {
            hand.click_on(tab);
            assert_eq!(hand.find("beat").is_some(), notes, "{tab}: the notes");
            assert_eq!(hand.find("Loudness").is_some(), !notes, "{tab}: the knobs");
        }
    }

    #[test]
    fn edits_outlive_a_window_that_closes_on_another_tab() {
        let song = roll::tests::Song::new("leave");
        assert!(!song.page().unsaved());
        let mut hand = Hand::new();
        hand.ui.set_tuner(song.edited(), true);
        hand.click_on("Mix");
        assert_eq!(hand.find("beat"), None);
        hand.ui.leave();
        assert!(song.page().unsaved(), "the edit is gone");
    }

    #[test]
    fn the_tuner_takes_space_and_leaves_the_letters_to_the_keyboard() {
        let song = roll::tests::Song::new("letters");
        let mut hand = Hand::new();
        hand.ui.set_tuner(song.page(), true);
        hand.frame(vec![]);
        let down = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        hand.frame(vec![down(egui::Key::Space)]);
        assert!(hand.ui.pressed_keys.is_empty(), "Space plays a note");
        assert!(!hand.ui.voice_manager.lock().wheels().pedal, "Space holds the notes too");
        // (a page without a line to the song says why it stays as it is)
        assert!(hand.find("Space can't play the song together with --osc.").is_some());
        hand.frame(vec![down(egui::Key::Q)]);
        assert!(hand.ui.pressed_keys.contains_key(&egui::Key::Q), "Q plays none");
    }

    /// With one hand: strike a key, turn a knob while it sounds, and let it go.
    #[test]
    fn space_holds_what_is_struck_until_space_again() {
        let mut hand = Hand::new();
        let tap = |hand: &mut Hand, key| {
            for pressed in [true, false] {
                let modifiers = egui::Modifiers::NONE;
                hand.frame(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
        };
        let sounding = |hand: &Hand| {
            let notes = hand.ui.voice_manager.lock().held_note_states();
            notes.iter().filter(|on| **on).count()
        };
        tap(&mut hand, Key::Q);
        assert_eq!(sounding(&hand), 0, "a key let go goes on");
        tap(&mut hand, Key::Space);
        tap(&mut hand, Key::Q);
        tap(&mut hand, Key::E);
        assert_eq!(sounding(&hand), 2);
        // Another page, another sound and a turned knob change nothing about that
        hand.click_on("Effects");
        let (name, text) = crate::patch::FACTORY[2];
        hand.ui.select_patch(name, text);
        Param::Cutoff.apply(&mut hand.ui.voice_manager.lock(), 432.0);
        hand.frame(vec![]);
        assert_eq!(sounding(&hand), 2);
        tap(&mut hand, Key::Space);
        assert_eq!(sounding(&hand), 0);

        // The same with the mouse alone
        hand.click_on("Space holds");
        assert_eq!(sounding(&hand), 0, "the pedal strikes a key");
        hand.click_on("C3");
        assert_eq!(sounding(&hand), 1);
        hand.click_on("Space lets go");
        assert_eq!(sounding(&hand), 0);
        assert!(hand.find("Space holds").is_some());

        // Space while the mouse is still on a key: it stays as well
        let pos = hand.find("C3").unwrap();
        let button = |pressed| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            egui::Event::PointerButton { pos, button, pressed, modifiers }
        };
        hand.frame(vec![egui::Event::PointerMoved(pos)]);
        hand.frame(vec![button(true)]);
        tap(&mut hand, Key::Space);
        hand.frame(vec![button(false)]);
        assert_eq!(sounding(&hand), 1);

        // A MIDI keyboard has the same pedal
        hand.ui.voice_manager.lock().set_sustain_pedal(false);
        assert!(hand.find("Space holds").is_some());
        assert_eq!(sounding(&hand), 0);
    }

    /// Where a song was opened, Space plays it, whichever tab is open. The bar still holds.
    #[test]
    fn space_plays_the_song_that_is_on_the_panel() {
        use crate::{tune::booth, watch::Line};
        let space = |hand: &mut Hand| {
            for pressed in [true, false] {
                let (key, modifiers) = (Key::Space, egui::Modifiers::NONE);
                hand.frame(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
        };
        let pedal = |hand: &Hand| hand.ui.voice_manager.lock().wheels().pedal;
        let mut hand = Hand::new();
        let song = crate::song::parse_song_text("bpm 120\ntrack a\nC4:4\n").unwrap();
        let (booth, _speaker) = booth::open(48000.0, Arc::default());
        hand.ui.set_space(space::Space::new(Line::idle(false), Arc::clone(&booth), song, true));
        assert!(hand.find("Space to play").is_some() && hand.find("Space holds").is_none());
        space(&mut hand);
        assert!(hand.find("Space to play").is_none() && !pedal(&hand));
        assert!(hand.ui.space.as_ref().unwrap().is_asked(), "nothing plays");
        hand.click_on("Hold");
        assert!(pedal(&hand));
        hand.click_on("Let go");
        assert!(!pedal(&hand));

        // A song with a vocal, whose notes are on a tab that is closed
        let song = roll::tests::Song::new("space");
        let mut hand = Hand::new();
        hand.ui.set_tuner(song.page_of(booth, Some(Line::idle(false))), false);
        assert!(hand.find("Hold").is_some());
        space(&mut hand);
        assert!(!pedal(&hand));
        hand.click_on("Tuner");
        assert!(hand.find("Going to beat 0.").is_some(), "Space did nothing");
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
    fn each_oscillator_has_its_own_wave() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let ui = SynthUI::new(Arc::clone(&vm));
        let index = |id: &str| param_defs().iter().position(|d| d.id() == id).unwrap();
        ui.engine.set(index("osc2_wave"), 3.0);
        ui.engine.set(index("waveform"), 1.0);
        let waves = ["waveform", "osc2_wave", "osc3_wave"].map(|id| ui.engine.get(index(id)));
        assert_eq!(waves, [1.0, 3.0, 2.0]);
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
    fn without_a_sound_output_nothing_seems_to_play() {
        let mut hand = Hand::new();
        {
            let mut vm = hand.ui.voice_manager.lock();
            vm.note_on(60, 0.9);
            for _ in 0..4800 {
                vm.render_next();
            }
        }
        hand.frame(vec![]);
        assert!(hand.ui.display.sounding() && hand.ui.display.notes[60]);
        // The output is gone, in the middle of a note
        hand.ui.set_sound_missing(true);
        for _ in 0..50 {
            hand.frame(vec![]);
        }
        let wait = hand.frame(vec![]).viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(!hand.ui.display.sounding() && !hand.ui.display.notes[60]);
        assert!(wait > Duration::from_secs(1), "the next frame in {wait:?}");
    }

    /// A sound that was changed and not saved is a file before a song takes its place, one
    /// that nobody touched is not. If it can't be saved it is still there.
    #[test]
    fn a_changed_sound_is_saved_before_a_song_comes() {
        let dir = std::env::temp_dir().join(format!("patina-puts-away-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut hand = Hand::new();
        hand.frame(vec![]);
        assert_eq!(hand.ui.put_away(&dir), Ok(None));
        Param::Cutoff.apply(&mut hand.ui.voice_manager.lock(), 432.0);
        hand.frame(vec![]);
        // (a file is where the folder would be)
        let taken = dir.join("taken");
        std::fs::write(&taken, "").unwrap();
        assert!(hand.ui.put_away(&taken).is_err_and(|e| e.contains("can't be saved")));
        assert_eq!(hand.ui.kept.len(), 1);
        assert_eq!(hand.ui.put_away(&dir), Ok(Some("The sound you changed is saved as user-1.".into())));
        let saved = std::fs::read_to_string(dir.join("user-1.patch")).unwrap();
        assert!(saved.lines().any(|line| line.trim() == "cutoff 432"), "{saved}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A file that isn't a song: the window says so, and the next click puts it away.
    #[test]
    fn a_song_that_does_not_open_is_said_until_a_click() {
        const WHY: &str = "take.wav is not a song.";
        let mut hand = Hand::new();
        hand.ui.say(WHY.into());
        // (a new area is only measured in its first frame)
        hand.frame(vec![]);
        hand.click_on(WHY);
        hand.frame(vec![]);
        assert_eq!(hand.find(WHY), None);
    }

    /// While a song is read the window says so, whatever else there is to say.
    #[test]
    fn a_song_that_is_being_read_is_said() {
        let mut hand = Hand::new();
        hand.ui.say("this stays".to_string());
        hand.ui.set_opening(Some("/somewhere/long.song"));
        assert!(hand.find("Opening long.song ...").is_some() && hand.find("this stays").is_none());
        hand.click_on("Opening long.song ...");
        assert!(hand.find("Opening long.song ...").is_some());
        hand.ui.set_opening(None);
        assert!(hand.find("Opening").is_none() && hand.find("this stays").is_some());
    }

    /// What is missing is said, the sound first, until a click or until it is
    /// there.
    #[test]
    fn what_is_missing_is_said_until_a_click() {
        let mut hand = Hand::new();
        assert_eq!(hand.find(NO_SOUND), None);
        assert_eq!(hand.find(NO_MIDI), None);
        hand.ui.set_sound_missing(true);
        hand.ui.set_midi_missing(true);
        // (a new area is only measured in its first frame)
        hand.frame(vec![]);
        assert_eq!(hand.find(NO_MIDI), None, "two notes on one spot");
        hand.click_on(NO_SOUND);
        hand.ui.set_sound_missing(true); // the app says it in every frame
        hand.frame(vec![]);
        assert_eq!(hand.find(NO_SOUND), None, "a click puts it away");
        assert!(hand.find(NO_MIDI).is_some());
        hand.ui.set_midi_missing(false);
        assert_eq!(hand.find(NO_MIDI), None, "it is there now");
        // Gone again, it is said again
        hand.ui.set_sound_missing(false);
        hand.ui.set_sound_missing(true);
        hand.frame(vec![]);
        assert!(hand.find(NO_SOUND).is_some());
    }

    #[test]
    fn a_step_back_leads_to_what_you_had() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        let (name, text) = crate::patch::FACTORY[1];
        let (next, next_text) = crate::patch::FACTORY[2];
        ui.select_patch(name, text);
        Param::Cutoff.apply(&mut vm.lock(), 432.0);
        ui.display.capture(&vm.lock());
        ui.select_patch(next, next_text);

        let all = ui.patches();
        let at = all.iter().position(|(sound, _)| sound.name == next);
        let (before, its_text) = &all[at.unwrap() - 1];
        let (before, its_text) = (before.name.to_string(), its_text.to_string());
        assert_eq!(before, format!("your {name}"));
        ui.select_patch(&before, &its_text);
        assert_eq!(vm.lock().params.cutoff, 432.0);

        // Left as it is, it stays, and there is only one of it
        ui.select_patch(next, next_text);
        assert_eq!(ui.patches().len(), crate::patch::FACTORY.len() + crate::patch::blocks().count() + 1);
    }

    /// The sheet in the smallest window: the built-in sounds by family, all in
    /// view, and the sentence about each has room. With many sounds of one's own
    /// it scrolls, and the sentence stays in view.
    #[test]
    fn the_shelf_says_what_a_sound_is() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), WINDOW_MIN.into());
        // Where the sheet has these words, on how many lines, and whether they
        // can be seen. The sheet is painted over the rest of the window: the
        // last one is its own.
        let on_sheet = |shapes: &[egui::epaint::ClippedShape], words: &str| {
            shapes.iter().rev().find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text() == words => {
                    let at = s.shape.visual_bounding_rect();
                    let seen = s.clip_rect.intersect(screen).contains_rect(at);
                    Some((at.center(), text.galley.rows.len(), seen))
                }
                _ => None,
            })
        };
        let point = |hand: &mut Hand, sound: &crate::patches::Entry| {
            let (name, says) = (&sound.name, &sound.says);
            let sheet = hand.frame(vec![]).shapes;
            let place = on_sheet(&sheet, name);
            let (at, _, seen) = place.unwrap_or_else(|| panic!("`{name}` is not on the sheet"));
            assert!(seen, "`{name}` is out of sight, at {at:?}");
            hand.frame(vec![egui::Event::PointerMoved(at)]);
            let shapes = hand.frame(vec![]).shapes;
            let said = on_sheet(&shapes, says);
            let (at, lines, seen) = said.unwrap_or_else(|| {
                panic!("`{name}` can be seen at {at:?}, but the pointer doesn't reach it there")
            });
            assert!(seen, "{name}: `{says}` is out of sight, at {at:?}");
            assert!(lines <= 2, "{name}: `{says}` has {lines} lines");
        };

        let mut hand = Hand::new();
        let playing = hand.ui.patch.as_ref().map(|patch| patch.name.clone());
        hand.click_on(&playing.expect("a sound that plays"));
        // The click has read the folder the test runs in: leave that out. And
        // nothing is chosen, so that a sentence can only come from the pointer.
        hand.ui.saved.clear();
        hand.ui.patch = None;
        hand.frame(vec![]);
        hand.frame(vec![]);
        let sheet = hand.frame(vec![]).shapes;
        for family in ["Bass", "Lead", "Pad", "Drum", "Morph"] {
            let place = on_sheet(&sheet, family);
            assert!(matches!(place, Some((_, _, true))), "`{family}`: {place:?}");
        }
        for sound in crate::patches::menu() {
            let alone = sound.family.is_empty();
            assert_eq!(alone, sound.name == "Init", "{}", sound.name);
            point(&mut hand, sound);
        }

        let mine = (0..90).map(|i| (format!("Mine {i}"), String::new()));
        hand.ui.saved = mine.collect();
        hand.frame(vec![]);
        hand.frame(vec![]);
        point(&mut hand, &crate::patches::menu()[0]);
        let sheet = hand.frame(vec![]).shapes;
        let mut all = crate::patches::menu().iter();
        let below = all.find(|sound| matches!(on_sheet(&sheet, &sound.name), Some((_, _, false))));
        let below = below.expect("a sheet that is longer than the window");
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -20.0),
            modifiers: egui::Modifiers::NONE,
        };
        let mut turns = 0;
        loop {
            let sheet = hand.frame(vec![wheel.clone()]).shapes;
            if matches!(on_sheet(&sheet, &below.name), Some((_, _, true))) {
                break;
            }
            turns += 1;
            assert!(turns < 60, "`{}` doesn't come into view", below.name);
        }
        // (the wheel glides on for a while)
        for _ in 0..40 {
            hand.frame(vec![]);
        }
        point(&mut hand, below);
    }

    #[test]
    fn a_program_change_is_followed_like_a_click() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        let ctx = egui::Context::default();
        let look = |ui: &mut SynthUI| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ui.update(ctx));
        };
        // As the MIDI handler does it
        let program = |place: usize| {
            let mut vm = vm.lock();
            crate::patch::load(&mut vm, crate::patch::FACTORY[place].1).unwrap();
            vm.program = Some((place, vm.params));
        };
        let playing = |ui: &SynthUI, place: usize| {
            let (name, text) = crate::patch::FACTORY[place];
            ui.is_chosen(name, text) && ui.patch_untouched()
        };

        Param::Cutoff.apply(&mut vm.lock(), 432.0);
        look(&mut ui);
        program(2);
        look(&mut ui);
        assert!(playing(&ui, 2));
        let (began, text) = &ui.kept[0];
        assert_eq!(began, "Ember");
        assert!(text.contains("cutoff 432"), "what was changed is kept");

        // A click after it counts, not the program
        program(3);
        let (name, text) = crate::patch::FACTORY[1];
        ui.select_patch(name, text);
        look(&mut ui);
        assert!(playing(&ui, 1));
    }

    #[test]
    fn the_strip_lights_a_patch_only_while_it_is_what_you_hear() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        let (first, first_text) = crate::patch::FACTORY[1];
        let (name, text) = crate::patch::FACTORY[2];
        let lit =
            |ui: &SynthUI, name: &str, text: &str| ui.is_chosen(name, text) && ui.patch_untouched();
        assert!(lit(&ui, first, first_text), "the synth powers on in Ember");
        ui.select_patch(name, text);
        assert!(lit(&ui, name, text) && !lit(&ui, first, first_text));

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

    /// Over a song every control's home is where the song starts; without one it
    /// is Init. (`pages.rs` tests the double-click itself.)
    #[test]
    fn a_double_click_goes_back_to_where_the_song_starts() {
        use crate::song::{parse_song_text, Player};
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
        let engine = |vm: VoiceManager| {
            let mut ui = SynthUI::over_a_song(Arc::new(Mutex::new(vm)));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
                ..Default::default()
            };
            let _ = egui::Context::default().run(input, |ctx| ui.update(ctx));
            ui.engine.clone()
        };
        let over = engine(vm);
        for (i, param) in over.params.iter().enumerate() {
            let there = param.switch_index(param.read(&start).unwrap());
            assert_eq!(over.home(i), Some(there), "{param:?}");
        }
        let alone = engine(VoiceManager::new(48000.0, 10));
        assert!((0..alone.params.len()).all(|i| alone.home(i).is_none()));
    }

    /// Over a song with a chorus and no word on its rate, the window shows the rate and depth that its mode plays, and
    /// a double-click goes back to them. The engine isn't told: a rate that is set sounds different.
    #[test]
    fn the_window_shows_the_chorus_that_plays() {
        use crate::song::{parse_song_text, Player};
        let mut vm = VoiceManager::new(48000.0, 10);
        let text = "bpm 120\nset chorus_mode=2\ntrack pad patch=init\nC4:8\n";
        let mut player = Player::new(&mut vm, parse_song_text(text).unwrap());
        player.cue().store(true, AtomicOrdering::Relaxed);
        let begun = (0..48_000).any(|_| {
            player.step(&mut vm);
            vm.params.chorus_mode == crate::chorus::ChorusMode::II
        });
        assert!(begun, "the song never began");
        let vm = Arc::new(Mutex::new(vm));
        let mut ui = SynthUI::over_a_song(Arc::clone(&vm));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), WINDOW.into())),
            ..Default::default()
        };
        let _ = egui::Context::default().run(input, |ctx| ui.update(ctx));
        let engine = ui.engine.clone();
        let [rate, depth] = [Param::ChorusRate, Param::ChorusDepth].map(|p| engine.params.iter().position(|q| *q == p).unwrap());
        assert_eq!((engine.get(rate), engine.get(depth)), (0.863, 0.535));
        assert_eq!((engine.home(rate), engine.home(depth)), (Some(0.863), Some(0.535)));
        let told = vm.lock().params;
        assert_eq!((told.chorus_rate, told.chorus_depth), (0.5, 0.3));
        engine.set(rate, 1.5);
        assert_eq!((engine.get(rate), engine.get(depth)), (1.5, 0.535));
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
