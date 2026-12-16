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
//   cargo xtask bundle patina --release --no-default-features --features plugin

use nice_plug::prelude::*;
use parking_lot::Mutex;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::host_params::{self, ChoiceDef, Display, FloatDef, HostClock, Knobs, ParamDef, PITCH_BEND_SEMITONES};
use crate::voice_manager::VoiceManager;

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
    // (a macro moves nothing without a patch, and this front end loads none)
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
        self.defs
            .iter()
            .zip(&self.controls)
            .map(|(def, control)| {
                let ptr = match control {
                    Control::Float(p) => p.as_ptr(),
                    Control::Choice(p) => p.as_ptr(),
                };
                (def.id().to_string(), ptr, String::new())
            })
            .collect()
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
        }
    }
}

impl PatinaPlugin {
    /// Set the engine just put in `vm` to the host's values.
    fn engine_changed(&mut self) {
        self.knobs.engine_changed();
        self.clock = HostClock::default();
        self.apply_params();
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
        let tail = host_params::tail_seconds(|p| p.read(&self.vm.params).unwrap_or(0.0));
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
    fn apply_params(&mut self) {
        let params = &self.params;
        self.knobs.turn(&params.defs, &mut self.vm, |i| params.value(i));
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
    /// Rebuild the spare engine at this sample rate.
    type BackgroundTask = f32;

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let spare = Arc::clone(&self.spare);
        Box::new(move |sample_rate| {
            // Built and freed outside the lock: a reset meanwhile must not wait
            let mut next = Spare::new(sample_rate);
            let mut spare = spare.lock();
            // (an `initialize` at another rate since then has its own spare)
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

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        // Hosts may call this several times in a row at one rate while they
        // restore a project
        if self.sample_rate != buffer_config.sample_rate {
            self.sample_rate = buffer_config.sample_rate;
            self.vm = host_params::engine(self.sample_rate);
            *self.spare.lock() = Spare::new(self.sample_rate);
            self.engine_changed();
        }
        context.set_latency_samples(self.latency_samples());
        true
    }

    fn reset(&mut self) {
        // The wrapper also resets right after `initialize`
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
        self.apply_params();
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
                match event {
                    NoteEvent::NoteOn {
                        note,
                        velocity,
                        channel,
                        ..
                    } => {
                        host_params::note_on(&mut self.vm, channel, note, velocity);
                        self.quiet = 0;
                        self.rest = 0;
                        self.idle = 0;
                    }
                    NoteEvent::NoteOff { note, channel, .. }
                    | NoteEvent::Choke { note, channel, .. } => {
                        host_params::note_off(&mut self.vm, channel, note);
                    }
                    // 0.5 is center; a standard wheel spans +/-2 semitones
                    NoteEvent::MidiPitchBend { value, .. } => {
                        self.vm
                            .set_pitch_bend((value - 0.5) * 2.0 * PITCH_BEND_SEMITONES);
                    }
                    NoteEvent::MidiCC { cc, value, .. } => {
                        host_params::control_change(&mut self.vm, cc, value);
                    }
                    _ => (),
                }
                next_event = context.next_event();
            }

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
        // Most hosts restart the plugin for a new latency. (The same latency
        // again does nothing.)
        if !context.transport().playing && self.may_restart() {
            context.set_latency_samples(self.latency_samples());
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
        plugin.apply_params();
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
        Knobs::new(&params.defs).turn(&params.defs, &mut bounce, |i| params.value(i));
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

    /// A saved project comes back value by value, through the CLAP's own functions. clap-validator's tests for this
    /// stop before they compare the values (see build.yml).
    #[test]
    fn a_saved_state_loads_into_a_fresh_plugin() {
        use nice_plug::plugin::ParamValue;
        use nice_plug::wrapper::clap::{clap_host, clap_plugin, Wrapper, CLAP_VERSION};
        use std::collections::VecDeque;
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
            let file = &mut *((*stream).ctx as *mut VecDeque<u8>);
            file.extend(std::slice::from_raw_parts(bytes as *const u8, size as usize));
            size as i64
        }
        // (a host may hand out a few bytes at a time)
        unsafe extern "C" fn read(stream: *const Stream, bytes: *mut c_void, size: u64) -> i64 {
            let file = &mut *((*stream).ctx as *mut VecDeque<u8>);
            let count = file.len().min(size as usize).min(17);
            for (i, byte) in file.drain(..count).enumerate() {
                *(bytes as *mut u8).add(i) = byte;
            }
            count as i64
        }
        unsafe extern "C" fn no_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
            std::ptr::null()
        }
        unsafe extern "C" fn no_request(_: *const clap_host) {}

        let host = clap_host {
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
        let start = || unsafe {
            let plugin = Wrapper::<PatinaPlugin>::new(&host);
            let raw: *const clap_plugin = plugin.clap_plugin.as_ptr();
            assert!((*raw).init.unwrap()(raw));
            let state = (*raw).get_extension.unwrap()(raw, c"clap.state".as_ptr()) as *const State;
            assert!(!state.is_null());
            (plugin, raw, state)
        };
        let mut file: VecDeque<u8> = VecDeque::new();
        let ctx = &mut file as *mut VecDeque<u8> as *mut c_void;

        // Every knob somewhere else than where it starts
        let (saved, raw, state) = start();
        let mut turned = saved.get_state_object();
        let defaults = turned.clone();
        for def in host_params::param_defs() {
            match (&def, turned.params.get_mut(def.id())) {
                (ParamDef::Float(f), Some(ParamValue::F32(v))) => *v = f.min + 0.3719 * (f.max - f.min),
                (ParamDef::Choice(c), Some(ParamValue::I32(v))) => *v = (*v + 1) % c.variants.len() as i32,
                (_, other) => panic!("`{}` is saved as {other:?}", def.id()),
            }
        }
        saved.set_state_object_from_gui(turned);
        assert!(unsafe { ((*state).save)(raw, &Stream { ctx, run: write }) });

        let (loaded, raw, state) = start();
        assert!(unsafe { ((*state).load)(raw, &Stream { ctx, run: read }) });
        let (saved, loaded) = (saved.get_state_object().params, loaded.get_state_object().params);
        for def in host_params::param_defs() {
            let read = |values: &std::collections::BTreeMap<String, ParamValue>| format!("{:?}", values[def.id()]);
            assert_ne!(read(&saved), read(&defaults.params), "`{}` was not turned", def.id());
            assert_eq!(read(&loaded), read(&saved), "`{}` came back changed", def.id());
        }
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
