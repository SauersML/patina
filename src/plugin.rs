// CLAP / VST3 plugin front end (nice-plug). The host owns audio, MIDI, and
// parameter automation; everything else is the same VoiceManager the
// standalone app drives.
//
// SINGLE SOURCE OF TRUTH: every parameter this front end exposes comes from
// the shared table in src/host_params.rs — id, display name, range,
// default, formatting, and (via `song::Param`) the VoiceManager setter it
// drives. The host parameter list, default values, state save/restore, and
// per-block application are all derived from that table, and the Audio Unit
// front end (src/au/) derives from the very same table. A selector is a
// stepped integer whose positions read as the table's variant names, so a new
// one needs nothing here.
//
// Bundle with:
//   cargo xtask bundle patina --release --no-default-features --features plugin,editor

use nice_plug::midi::{Channel, Key, VoiceID};
use nice_plug::plugin::ParamValue;
use nice_plug::prelude::*;
use parking_lot::Mutex;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::host_params::{self, ChoiceDef, Display, FloatDef, HostClock, Knobs, ParamDef, Wheels};
use crate::voice_manager::VoiceManager;

#[cfg(all(feature = "editor", any(target_os = "macos", test)))]
mod window;

// ---------------------------------------------------------------------------
// nice-plug params derived from the shared table
// ---------------------------------------------------------------------------

fn build_float_param(def: &FloatDef) -> FloatParam {
    let range = match def.display {
        Display::Seconds | Display::Hertz => FloatRange::Skewed {
            min: def.min,
            max: def.max,
            factor: FloatRange::skew_factor(-2.0),
        },
        _ => FloatRange::Linear {
            min: def.min,
            max: def.max,
        },
    };
    let (display, min, max) = (def.display, def.min, def.max);
    let param = FloatParam::new(def.name, def.default, range)
        .with_value_to_string(Arc::new(move |v| display.text(v)))
        .with_string_to_value(Arc::new(move |s| display.parse(s, min, max)));
    // (a macro moves nothing without a preset, and this front end has none)
    if def.param.macro_slot().is_some() { param.hide() } else { param }
}

fn build_choice_param(def: &ChoiceDef) -> IntParam {
    let variants = def.variants;
    let range = IntRange::Linear {
        min: 0,
        max: variants.len() as i32 - 1,
    };
    IntParam::new(def.name, def.default as i32, range)
        .with_value_to_string(Arc::new(move |i| variants[i as usize].to_string()))
        .with_string_to_value(Arc::new(move |s| {
            variants.iter().position(|v| *v == s).map(|i| i as i32)
        }))
}

/// The nice-plug control built from one table entry.
enum Control {
    Float(FloatParam),
    Choice(IntParam),
}

struct PatinaParams {
    defs: Vec<ParamDef>,
    /// Indexed like `defs`.
    controls: Vec<Control>,
}

impl PatinaParams {
    fn value(&self, index: usize) -> f32 {
        match &self.controls[index] {
            Control::Float(p) => p.value(),
            Control::Choice(p) => p.value() as f32,
        }
    }

    fn pointer(&self, index: usize) -> ParamPtr {
        match &self.controls[index] {
            Control::Float(p) => p.as_ptr(),
            Control::Choice(p) => p.as_ptr(),
        }
    }

    /// Where the knob itself is, without a host's modulation on top.
    #[cfg(all(feature = "editor", any(target_os = "macos", test)))]
    fn reading(&self, index: usize) -> f32 {
        match &self.controls[index] {
            Control::Float(p) => p.unmodulated_plain_value(),
            Control::Choice(p) => p.unmodulated_plain_value() as f32,
        }
    }
}

impl Default for PatinaParams {
    fn default() -> Self {
        let defs = host_params::param_defs();
        let controls = defs
            .iter()
            .map(|def| match def {
                ParamDef::Float(fd) => Control::Float(build_float_param(fd)),
                ParamDef::Choice(cd) => Control::Choice(build_choice_param(cd)),
            })
            .collect();
        Self { defs, controls }
    }
}

// SAFETY (per the trait contract): the returned pointers stay valid for as
// long as this object lives, which the wrapper guarantees by holding the
// same Arc the plugin returns from `params()`.
unsafe impl Params for PatinaParams {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        let knobs = self.defs.iter().enumerate();
        knobs.map(|(i, def)| (def.id().to_string(), self.pointer(i), String::new())).collect()
    }
}

// ---------------------------------------------------------------------------
// The plugin
// ---------------------------------------------------------------------------

pub struct PatinaPlugin {
    params: Arc<PatinaParams>,
    vm: VoiceManager,
    sample_rate: f32,
    knobs: Knobs,
    wheels: Wheels,
    clock: HostClock,
    /// The engine the next `reset` swaps in.
    spare: Arc<Mutex<Spare>>,
    /// `vm` has rendered since it was built, so a reset has something to clear.
    played: bool,
    /// A reset used the spare up; the next `process` asks for another.
    refill: bool,
    /// Samples since the last sound or note.
    quiet: usize,
    /// Samples since the last note, or sound over -60 dB.
    rest: usize,
    /// Samples since a key was last down.
    idle: usize,
    /// The latency the host has been told, or asked to come and hear.
    told: u32,
}

/// A host may put the plugin to sleep after this many seconds without a sound:
/// longer than the longest gap between two echoes.
const AWAKE_S: f32 = 3.0;

/// A silent engine built ahead of time. Hosts reset a plugin from the audio
/// thread on every start of the transport, and building (or freeing) an
/// engine there is a long run of allocations inside one callback: a reset
/// swaps this one in instead, leaves the used one here, and the background
/// task replaces it.
struct Spare {
    vm: VoiceManager,
    sample_rate: f32,
    fresh: bool,
}

impl Spare {
    fn new(sample_rate: f32) -> Self {
        Self {
            vm: host_params::engine(sample_rate),
            sample_rate,
            fresh: true,
        }
    }
}

impl Default for PatinaPlugin {
    fn default() -> Self {
        let params = Arc::new(PatinaParams::default());
        Self {
            knobs: Knobs::new(&params.defs),
            wheels: Wheels::default(),
            clock: HostClock::default(),
            params,
            vm: host_params::engine(44100.0),
            sample_rate: 44100.0,
            spare: Arc::new(Mutex::new(Spare::new(44100.0))),
            played: false,
            refill: false,
            quiet: usize::MAX,
            rest: usize::MAX,
            idle: usize::MAX,
            told: 0,
        }
    }
}

impl PatinaPlugin {
    /// Set the engine just put in `vm` to the host's values.
    fn engine_changed(&mut self) {
        self.knobs.engine_changed();
        self.wheels.engine_changed();
        self.clock = HostClock::default();
        self.apply_params(0);
        self.played = false;
        self.quiet = usize::MAX;
        self.rest = usize::MAX;
        self.idle = usize::MAX;
    }

    fn latency_samples(&self) -> u32 {
        let params = &self.params;
        let seconds = host_params::latency_seconds(|p| {
            let at = params.defs.iter().position(|d| d.param() == p);
            at.map_or(0.0, |i| params.value(i))
        });
        (seconds * self.sample_rate).round() as u32
    }

    /// What the host is told after a block. `Normal` would let it stop calling
    /// as soon as a block is silent, with an echo still to come, and tells a
    /// VST3 host there is no tail at all.
    fn status(&self) -> ProcessStatus {
        if self.quiet as f32 >= AWAKE_S * self.sample_rate {
            return ProcessStatus::Normal;
        }
        ProcessStatus::Tail(self.tail_samples() as u32)
    }

    fn tail_samples(&self) -> usize {
        let (_, bpm) = self.vm.song_clock();
        let tail = host_params::tail_seconds(|p| p.read(&self.vm.params).unwrap_or(0.0), bpm);
        (tail * self.sample_rate) as usize
    }

    /// After a block of `frames`: how long has no key been down?
    fn count_idle(&mut self, frames: usize) {
        let held = self.vm.held_note_states().contains(&true);
        self.idle = if held { 0 } else { self.idle.saturating_add(frames) };
    }

    /// Whether a restart now would cut nothing off: no key is down, and either
    /// no echo is still to come, or the tail is over and only hiss is left (a
    /// worn tape's alone is louder than -60 dB).
    fn may_restart(&self) -> bool {
        let still = self.rest as f32 >= AWAKE_S * self.sample_rate;
        self.idle > 0 && (still || self.idle >= self.tail_samples())
    }

    /// Send the engine the host values that moved.
    fn apply_params(&mut self, frames: usize) {
        let params = &self.params;
        self.knobs.turn(&params.defs, &mut self.vm, frames, |i| params.value(i));
    }
}

impl Plugin for PatinaPlugin {
    const NAME: &'static str = "Patina";
    const VENDOR: &'static str = "Sauers";
    const URL: &'static str = "https://github.com/SauersML/patina";
    const EMAIL: &'static str = "sauerslabs@gmail.com";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        aux_input_ports: &[],
        aux_output_ports: &[],
        names: PortNames::const_default(),
    }];

    // MidiCCs so pitch bend, mod wheel, and sustain pedal arrive too
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::None;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    #[cfg(all(feature = "editor", target_os = "macos"))]
    type Editor = window::Opener;
    #[cfg(not(all(feature = "editor", target_os = "macos")))]
    type Editor = ();
    /// Rebuild the spare engine at this sample rate.
    type BackgroundTask = f32;

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let spare = Arc::clone(&self.spare);
        Box::new(move |sample_rate| {
            // Built and freed outside the lock: a reset meanwhile must not wait
            let mut next = Spare::new(sample_rate);
            let mut spare = spare.lock();
            // (an `activate` at another rate since then has its own spare)
            if spare.sample_rate == sample_rate {
                std::mem::swap(&mut *spare, &mut next);
            }
            drop(spare);
            drop(next);
        })
    }

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    #[cfg(all(feature = "editor", target_os = "macos"))]
    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Self::Editor> {
        Some(window::Opener::new(self.params.clone()))
    }

    /// A saved state describes every knob: one that is newer than the file goes where it was when the file was saved
    /// (`unsaid`), and does not stay where the last preset left it.
    fn filter_state(state: &mut PluginState) {
        for def in host_params::param_defs() {
            let start = match &def {
                ParamDef::Float(_) => ParamValue::F32(def.unsaid()),
                ParamDef::Choice(_) => ParamValue::I32(def.unsaid() as i32),
            };
            state.params.entry(def.id().to_string()).or_insert(start);
        }
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        // Hosts may call this several times in a row at one rate while they
        // restore a project
        if self.sample_rate != buffer_config.sample_rate {
            self.sample_rate = buffer_config.sample_rate;
            self.vm = host_params::engine(self.sample_rate);
            *self.spare.lock() = Spare::new(self.sample_rate);
            self.engine_changed();
        }
        self.told = self.latency_samples();
        context.set_latency_samples(self.told);
        true
    }

    fn reset(&mut self) {
        // The wrapper also resets right after `activate`
        if !self.played {
            return;
        }
        match self.spare.try_lock() {
            Some(mut spare) if spare.fresh => {
                std::mem::swap(&mut self.vm, &mut spare.vm);
                spare.fresh = false;
                self.refill = true;
            }
            // Reset again before the background task got to it
            _ => self.vm = host_params::engine(self.sample_rate),
        }
        self.engine_changed();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.apply_params(buffer.samples());
        let song = context.transport();
        self.clock.follow(&mut self.vm, song.playing, song.pos_beats(), song.tempo);
        self.played = true;
        if std::mem::take(&mut self.refill) {
            context.execute_background(self.sample_rate);
        }

        let mut next_event = context.next_event();
        for (sample_id, channel_samples) in buffer.iter_samples().enumerate() {
            while let Some(event) = next_event {
                if event.timing() > sample_id as u32 {
                    break;
                }
                // (a host that names no channel means the keyboard)
                let on = |channel: Channel| channel.number().unwrap_or(0);
                match event {
                    NoteEvent::NoteOn {
                        key: Key::Number(note),
                        velocity,
                        channel,
                        ..
                    } => {
                        host_params::note_on(&mut self.vm, on(channel), note, velocity);
                        self.quiet = 0;
                        self.rest = 0;
                        self.idle = 0;
                    }
                    NoteEvent::NoteOff { key: Key::Number(note), channel, .. }
                    | NoteEvent::Choke { key: Key::Number(note), channel, .. } => {
                        host_params::note_off(&mut self.vm, on(channel), note);
                    }
                    // CLAP: every key at once
                    NoteEvent::NoteOff { key: Key::Wildcard, voice_id: VoiceID::Wildcard, .. } => {
                        self.vm.all_notes_off();
                    }
                    // ...and all sound with them
                    NoteEvent::Choke { key: Key::Wildcard, voice_id: VoiceID::Wildcard, .. } => {
                        self.vm.panic();
                    }
                    // (0.5 is center)
                    NoteEvent::MidiPitchBend { value, .. } => {
                        self.wheels.bend(&mut self.vm, (value - 0.5) * 2.0);
                    }
                    NoteEvent::MidiCC { cc, value, .. } => {
                        self.wheels.control(&mut self.vm, cc, value);
                    }
                    _ => (),
                }
                next_event = context.next_event();
            }

            self.knobs.glide(&self.params.defs, &mut self.vm);
            let (left, right) = self.vm.render_next();
            let peak = left.abs().max(right.abs());
            self.quiet = if peak > 1e-5 { 0 } else { self.quiet.saturating_add(1) };
            self.rest = if peak > 1e-3 { 0 } else { self.rest.saturating_add(1) };
            let mut channels = channel_samples.into_iter();
            if let Some(sample) = channels.next() {
                *sample = left;
            }
            if let Some(sample) = channels.next() {
                *sample = right;
            }
        }

        self.count_idle(buffer.samples());
        if !context.transport().playing && self.may_restart() {
            let latency = self.latency_samples();
            if latency != self.told {
                self.told = latency;
                match context.plugin_api() {
                    // CLAP allows a new latency only while the host activates
                    // the plugin. From here nice-plug tells it whenever the main
                    // thread has time, which can be after a deactivation. So ask
                    // for a restart, and `activate` tells it.
                    PluginApi::Clap => context.request_restart(),
                    _ => context.set_latency_samples(latency),
                }
            }
        }
        self.status()
    }
}

impl ClapPlugin for PatinaPlugin {
    const CLAP_ID: &'static str = "com.sauers.patina";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Circuit-modeled polyphonic synthesizer with tape, spring, and germanium fuzz");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> =
        Some("https://github.com/SauersML/patina/issues");
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for PatinaPlugin {
    const VST3_CLASS_ID: [u8; 16] = *b"PatinaSynth00001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nice_export_clap!(PatinaPlugin);
nice_export_vst3!(PatinaPlugin);

#[cfg(test)]
mod tests {
    use super::*;

    /// Building the plugin is the first thing a host does, and a panic there
    /// means it never loads. The selectors used to be matched by id against a
    /// hand-kept list of enums, and a table row missing from that list was
    /// exactly such a panic.
    #[test]
    fn the_plugin_builds_plays_and_resets() {
        fn peak(plugin: &mut PatinaPlugin) -> f32 {
            (0..4800).fold(0.0, |peak: f32, _| {
                let (l, r) = plugin.vm.render_next();
                peak.max(l.abs()).max(r.abs())
            })
        }
        let mut plugin = PatinaPlugin::default();
        let renew = plugin.task_executor();
        plugin.apply_params(0);
        // Twice from the spare (renewed in between), then with it used up
        for round in 0..3 {
            plugin.vm.note_on(60, 1.0);
            plugin.played = true;
            assert!(peak(&mut plugin) > 0.01, "round {round} is silent");
            plugin.reset();
            assert!(peak(&mut plugin) < 1e-3, "round {round} rings on past a reset");
            if round == 0 {
                renew(plugin.sample_rate);
                assert!(plugin.spare.lock().fresh);
            }
        }
        assert!(!plugin.spare.lock().fresh);
    }

    /// Playing from bar one sounds like a bounce of it, and like playing it
    /// again: the engine is warm from the start and after every reset.
    #[test]
    fn every_start_sounds_like_the_bounce() {
        fn play(vm: &mut VoiceManager) -> Vec<(f32, f32)> {
            vm.note_on(57, 0.8);
            (0..4800).map(|_| vm.render_next()).collect()
        }
        let mut plugin = PatinaPlugin::default();
        let mut bounce = VoiceManager::new(plugin.sample_rate, host_params::NUM_VOICES);
        bounce.warm_up();
        let params = Arc::clone(&plugin.params);
        Knobs::new(&params.defs).turn(&params.defs, &mut bounce, 0, |i| params.value(i));
        plugin.engine_changed();
        let bounce = play(&mut bounce);
        for start in ["the first start", "a reset", "a reset without a spare engine"] {
            assert!(play(&mut plugin.vm) == bounce, "{start} plays something else");
            plugin.played = true;
            plugin.reset();
        }
    }

    /// The gap before the next echo is no reason to put the plugin to sleep.
    #[test]
    fn the_host_waits_for_the_next_echo() {
        let mut plugin = PatinaPlugin::default();
        assert!(matches!(plugin.status(), ProcessStatus::Normal));
        plugin.quiet = (crate::echo::MAX_TIME_S * plugin.sample_rate) as usize;
        assert!(matches!(plugin.status(), ProcessStatus::Tail(1..)));
    }

    /// A new latency restarts the plugin. That must not cut off a key held in
    /// silence or the next echo, and a tape that never stops hissing must not
    /// put it off for good.
    #[test]
    fn a_restart_cuts_nothing_off() {
        let mut plugin = PatinaPlugin::default();
        let seconds = |s: f32| (s * 44100.0) as usize;
        assert!(plugin.may_restart(), "nothing has been played");

        plugin.vm.note_on(60, 1.0);
        plugin.count_idle(seconds(60.0));
        assert!(!plugin.may_restart(), "a key is down");

        plugin.vm.note_off(60);
        plugin.rest = seconds(crate::echo::MAX_TIME_S);
        plugin.count_idle(plugin.rest);
        assert!(!plugin.may_restart(), "an echo may still come");
        plugin.rest = seconds(AWAKE_S) + 1;
        assert!(plugin.may_restart(), "no echo is that late");

        plugin.rest = 0;
        assert!(!plugin.may_restart(), "the note rings on");
        plugin.count_idle(plugin.tail_samples());
        assert!(plugin.may_restart(), "only hiss is left");
    }

    #[test]
    fn selector_positions_read_as_the_tables_names() {
        let params = PatinaParams::default();
        for (def, control) in params.defs.iter().zip(&params.controls) {
            let (ParamDef::Choice(def), Control::Choice(param)) = (def, control) else {
                continue;
            };
            assert_eq!(param.value() as usize, def.default, "{}", def.id);
            for (i, name) in def.variants.iter().enumerate() {
                let position = param.preview_normalized(i as i32);
                assert_eq!(param.normalized_value_to_string(position, true), *name);
                assert_eq!(param.string_to_normalized_value(name), Some(position));
            }
        }
    }

    /// A host keeps a lane as a share of the knob's way, so the way can't change after a release: times and frequencies
    /// go with its fourth power, the other knobs evenly, and a switch from position to position.
    #[test]
    fn a_saved_lane_means_the_same() {
        let params = PatinaParams::default();
        for (def, control) in params.defs.iter().zip(&params.controls) {
            match (def, control) {
                (ParamDef::Float(def), Control::Float(param)) => {
                    let slow = matches!(def.display, Display::Seconds | Display::Hertz);
                    for place in [0.0f32, 0.1, 0.25, 0.5, 0.75, 1.0] {
                        let share = if slow { place.powi(4) } else { place };
                        let then = def.min + (def.max - def.min) * share;
                        let now = param.preview_plain(place);
                        let near = 1e-5 * (def.max - def.min);
                        assert!((now - then).abs() <= near, "`{}` at {place} was {then} and is {now}", def.id);
                    }
                }
                (ParamDef::Choice(def), Control::Choice(param)) => {
                    let last = def.variants.len() - 1;
                    for i in 0..=last {
                        assert_eq!(param.preview_plain(i as f32 / last as f32), i as i32, "{}", def.id);
                    }
                }
                _ => unreachable!("a knob and its row differ"),
            }
        }
    }

    /// A value typed as it reads stays as it reads. In between it goes through the host's 0..1 and the knob's curve.
    #[test]
    fn values_read_the_same_when_typed_back() {
        let params = PatinaParams::default();
        let mut wrong = Vec::new();
        for (def, control) in params.defs.iter().zip(&params.controls) {
            let Control::Float(param) = control else {
                continue;
            };
            for step in 0..=1000 {
                let text = param.normalized_value_to_string(step as f32 / 1000.0, true);
                let typed = param.string_to_normalized_value(&text).unwrap();
                let again = param.normalized_value_to_string(typed, true);
                if again != text {
                    wrong.push(format!("{}: {text} -> {again}", def.id()));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// clap-validator goes down to 1234.5678 Hz, and a panic while starting takes the host with it.
    #[test]
    fn a_very_low_sample_rate_is_no_reason_to_crash() {
        let mut plugin = PatinaPlugin::default();
        plugin.sample_rate = 1234.5678;
        plugin.vm = host_params::engine(plugin.sample_rate);
        plugin.engine_changed();
        plugin.vm.note_on(57, 0.8);
        for _ in 0..2048 {
            let (left, right) = plugin.vm.render_next();
            assert!(left.is_finite() && right.is_finite());
        }
    }

    /// The plugin as a CLAP host has it: made, saved and loaded through the CLAP's own functions.
    mod hosted {
        use super::*;
        use nice_plug::wrapper::clap::{clap_host, clap_plugin, Wrapper, CLAP_VERSION};
        use std::collections::BTreeMap;
        use std::ffi::{c_char, c_void};

        // clap/stream.h (both directions have this shape) and clap/ext/state.h
        #[repr(C)]
        struct Stream {
            ctx: *mut c_void,
            run: unsafe extern "C" fn(*const Stream, *mut c_void, u64) -> i64,
        }
        type Door = unsafe extern "C" fn(*const clap_plugin, *const Stream) -> bool;
        #[repr(C)]
        struct State {
            save: Door,
            load: Door,
        }
        unsafe extern "C" fn write(stream: *const Stream, bytes: *mut c_void, size: u64) -> i64 {
            let file = &mut *((*stream).ctx as *mut Vec<u8>);
            file.extend_from_slice(std::slice::from_raw_parts(bytes as *const u8, size as usize));
            size as i64
        }
        // (a host may hand out a few bytes at a time)
        unsafe extern "C" fn read(stream: *const Stream, bytes: *mut c_void, size: u64) -> i64 {
            let file = &mut *((*stream).ctx as *mut &[u8]);
            let (now, later) = file.split_at(file.len().min(size as usize).min(17));
            std::ptr::copy_nonoverlapping(now.as_ptr(), bytes as *mut u8, now.len());
            *file = later;
            now.len() as i64
        }
        unsafe extern "C" fn no_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
            std::ptr::null()
        }
        unsafe extern "C" fn no_request(_: *const clap_host) {}

        static HOST: clap_host = clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"test".as_ptr(),
            vendor: c"".as_ptr(),
            url: c"".as_ptr(),
            version: c"".as_ptr(),
            get_extension: Some(no_extension),
            request_restart: Some(no_request),
            request_process: Some(no_request),
            request_callback: Some(no_request),
        };

        pub struct Hosted {
            plugin: Arc<Wrapper<PatinaPlugin>>,
            state: *const State,
        }

        impl Hosted {
            pub fn new() -> Self {
                unsafe {
                    let plugin = Wrapper::<PatinaPlugin>::new(&HOST);
                    let raw: *const clap_plugin = plugin.clap_plugin.as_ptr();
                    assert!((*raw).init.unwrap()(raw));
                    let state = (*raw).get_extension.unwrap()(raw, c"clap.state".as_ptr()) as *const State;
                    assert!(!state.is_null());
                    Self { plugin, state }
                }
            }

            pub fn save(&self) -> Vec<u8> {
                let mut file: Vec<u8> = Vec::new();
                let stream = Stream { ctx: &mut file as *mut Vec<u8> as *mut c_void, run: write };
                assert!(unsafe { ((*self.state).save)(self.plugin.clap_plugin.as_ptr(), &stream) });
                file
            }

            pub fn load(&self, mut file: &[u8]) {
                let stream = Stream { ctx: &mut file as *mut &[u8] as *mut c_void, run: read };
                assert!(unsafe { ((*self.state).load)(self.plugin.clap_plugin.as_ptr(), &stream) });
            }

            pub fn load_json(&self, json: &str) {
                let mut file = (json.len() as u64).to_le_bytes().to_vec();
                file.extend_from_slice(json.as_bytes());
                self.load(&file);
            }

            pub fn values(&self) -> BTreeMap<String, f32> {
                let value = |v| match v {
                    ParamValue::F32(v) => v,
                    ParamValue::I32(v) => v as f32,
                    other => panic!("saved as {other:?}"),
                };
                self.plugin.get_state_object().params.into_iter().map(|(id, v)| (id, value(v))).collect()
            }

            /// Every knob somewhere else than where it starts
            pub fn turn_every_knob(&self) {
                let mut state = self.plugin.get_state_object();
                for def in host_params::param_defs() {
                    match (&def, state.params.get_mut(def.id())) {
                        (ParamDef::Float(f), Some(ParamValue::F32(v))) => *v = f.min + 0.3719 * (f.max - f.min),
                        (ParamDef::Choice(c), Some(ParamValue::I32(v))) => *v = (*v + 1) % c.variants.len() as i32,
                        (_, other) => panic!("`{}` is saved as {other:?}", def.id()),
                    }
                }
                self.plugin.set_state_object_from_gui(state);
            }
        }
    }

    /// A saved project comes back value by value.
    #[test]
    fn a_saved_state_loads_into_a_fresh_plugin() {
        let (saved, loaded) = (hosted::Hosted::new(), hosted::Hosted::new());
        let start = saved.values();
        saved.turn_every_knob();
        loaded.load(&saved.save());
        let (saved, loaded) = (saved.values(), loaded.values());
        for def in host_params::param_defs() {
            let id = def.id();
            assert_ne!(saved[id], start[id], "`{id}` was not turned");
            assert_eq!(loaded[id], saved[id], "`{id}` came back changed");
        }
    }

    /// So does one that Patina saved with nice-plug 0.1.10, every knob turned.
    #[test]
    fn a_state_from_the_older_nice_plug_loads() {
        let json = include_str!("../tests/data/saved_with_nice_plug_0_1_10.json");
        // `"attack":{"f32":3.72},` (a knob that is newer than the file isn't in it)
        let saved = |id: &str| {
            let (_, value) = json.split_once(&format!("\"{id}\":{{\""))?;
            let (_, value) = value.split_once(':')?;
            value.split_once('}')?.0.trim().parse::<f32>().ok()
        };
        let plugin = hosted::Hosted::new();
        plugin.load_json(json);
        let loaded = plugin.values();
        let mut found = 0;
        for def in host_params::param_defs() {
            if let Some(value) = saved(def.id()) {
                assert_eq!(loaded[def.id()], value, "`{}`", def.id());
                found += 1;
            }
        }
        assert_eq!(found, 115, "knobs in the file");
    }

    /// A file from before a knob existed says nothing about it. The knob then goes where it was then, whatever was
    /// loaded before: the same file always sounds the same. That is where a new plugin has it, but for the 909: such a
    /// file was made with the first one.
    #[test]
    fn a_knob_newer_than_the_file_goes_where_it_was() {
        let plugin = hosted::Hosted::new();
        let start = plugin.values();
        plugin.turn_every_knob();
        plugin.load_json(r#"{"version":"0.0.1","params":{"cutoff":{"f32":500.0}},"fields":{}}"#);
        assert_eq!(start["dr_909"], 0.0, "a new plugin has today's 909");
        for (id, value) in plugin.values() {
            let was = match id.as_str() {
                "cutoff" => 500.0,
                "dr_909" => crate::drums::SAVED_909,
                _ => start[&id],
            };
            assert_eq!(value, was, "`{id}`");
        }
    }

    /// What a host gives `process`: a song, and notes for the next block.
    struct Desk {
        song: Transport,
        api: PluginApi,
        latency: std::cell::Cell<u32>,
        restarts: std::cell::Cell<u32>,
        events: Vec<PluginNoteEvent<PatinaPlugin>>,
    }

    impl ProcessContext<PatinaPlugin> for Desk {
        fn plugin_api(&self) -> PluginApi {
            self.api
        }
        fn execute_background(&self, _: f32) {}
        fn execute_gui(&self, _: f32) {}
        fn transport(&self) -> &Transport {
            &self.song
        }
        fn next_event(&mut self) -> Option<PluginNoteEvent<PatinaPlugin>> {
            (!self.events.is_empty()).then(|| self.events.remove(0))
        }
        fn try_send_event(
            &mut self,
            _: PluginNoteEvent<PatinaPlugin>,
        ) -> Result<(), (PluginNoteEvent<PatinaPlugin>, nice_plug::context::process::SendEventError)> {
            Ok(())
        }
        fn set_latency_samples(&self, samples: u32) {
            self.latency.set(samples);
        }
        fn request_restart(&self) {
            self.restarts.set(self.restarts.get() + 1);
        }
        fn set_current_voice_capacity(&self, _: u32) {}
    }

    impl Desk {
        fn new(sample_rate: f32, api: PluginApi) -> Self {
            Self {
                song: Transport::new(sample_rate),
                api,
                latency: Default::default(),
                restarts: Default::default(),
                events: Vec::new(),
            }
        }

        /// The loudest sample of a block of 512
        fn block(&mut self, plugin: &mut PatinaPlugin) -> f32 {
            let (mut left, mut right) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            let mut buffer = Buffer::default();
            unsafe { buffer.set_slices(512, |channels| *channels = vec![&mut left[..], &mut right[..]]) };
            plugin.process(&mut buffer, &mut AuxiliaryBuffers { inputs: &mut [], outputs: &mut [] }, self);
            drop(buffer);
            left.iter().chain(&right).fold(0.0, |peak: f32, v| {
                assert!(v.is_finite());
                peak.max(v.abs())
            })
        }
    }

    /// A tape switched on while the song plays: the host hears of its delay once, after the stop, when nothing sounds any
    /// more. CLAP allows that only while the plugin is activated, so a CLAP host is asked for a restart and told there.
    #[test]
    fn hosts_hear_of_the_tape_at_the_next_stop() {
        for api in [PluginApi::Clap, PluginApi::Vst3] {
            let mut plugin = PatinaPlugin::default();
            let mut desk = Desk::new(plugin.sample_rate, api);
            desk.song.playing = true;
            let (_, tape, _) = plugin.params.param_map().into_iter().find(|(id, ..)| id == "tape_wow").unwrap();
            unsafe { tape._internal_set_normalized_value(0.5) };
            desk.block(&mut plugin);
            assert_eq!((desk.latency.get(), desk.restarts.get()), (0, 0), "{api:?}: in the middle of the song");

            desk.song.playing = false;
            for _ in 0..3 {
                desk.block(&mut plugin);
            }
            let late = plugin.latency_samples();
            assert!(late > 0);
            let told = if api == PluginApi::Clap { (0, 1) } else { (late, 0) };
            assert_eq!((desk.latency.get(), desk.restarts.get()), told, "{api:?}: after the stop");
        }
    }

    /// A CLAP host may end every key with one event, named by nothing but "any". It used to be thrown away.
    #[test]
    fn a_host_can_end_every_note_at_once() {
        let any = (VoiceID::Wildcard, Channel::Wildcard, Key::Wildcard);
        let (voice_id, channel, key) = any;
        for end in [
            NoteEvent::NoteOff { timing: 0, voice_id, channel, key, velocity: 0.0 },
            NoteEvent::Choke { timing: 0, voice_id, channel, key },
        ] {
            let mut plugin = PatinaPlugin::default();
            let mut desk = Desk::new(plugin.sample_rate, PluginApi::Clap);
            for note in [48, 60, 67] {
                let (key, channel) = (Key::Number(note), Channel::Number(0));
                desk.events.push(NoteEvent::NoteOn { timing: 0, voice_id, channel, key, velocity: 0.8 });
            }
            desk.block(&mut plugin);
            assert_eq!(plugin.vm.held_note_states().iter().filter(|held| **held).count(), 3);
            desk.events.push(end);
            desk.block(&mut plugin);
            assert!(!plugin.vm.held_note_states().contains(&true), "a note hangs after {end:?}");
        }
    }

    /// Loading a preset doesn't start the plugin again (since nice-plug 0.4): under a held note its values arrive like
    /// turned knobs, and the note rings on.
    #[test]
    fn a_preset_loaded_under_a_held_note() {
        let mut plugin = PatinaPlugin::default();
        let mut desk = Desk::new(plugin.sample_rate, PluginApi::Clap);
        desk.song.playing = true;
        plugin.vm.note_on(57, 0.8);
        for _ in 0..10 {
            desk.block(&mut plugin);
        }

        for (id, position) in [("tape_wow", 0.5), ("osc1_level", 0.6), ("resonance", 0.3)] {
            let (_, knob, _) = plugin.params.param_map().into_iter().find(|(own, ..)| own == id).unwrap();
            unsafe { knob._internal_set_normalized_value(position) };
        }
        for at in 0..20 {
            assert!(desk.block(&mut plugin) > 0.01, "silent {at} blocks after the load");
        }
        for (i, def) in plugin.params.defs.iter().enumerate() {
            if let ParamDef::Float(f) = def {
                let held = f.param.read(&plugin.vm.params).unwrap();
                assert!((held - plugin.params.value(i)).abs() <= 1e-4 * held.abs().max(1.0), "`{}` plays {held}", f.id);
            }
        }
        assert_eq!((desk.latency.get(), desk.restarts.get()), (0, 0), "the host starts the plugin again in mid-note");
    }

    #[test]
    fn param_map_follows_table_order() {
        let params = PatinaParams::default();
        let ids: Vec<String> = params
            .param_map()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        let table_ids: Vec<String> = host_params::param_defs()
            .iter()
            .map(|d| d.id().to_string())
            .collect();
        assert_eq!(ids, table_ids);
    }
}
