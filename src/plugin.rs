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

use crate::host_params::{
    self, ChoiceDef, Display, FloatDef, ParamDef, NUM_VOICES, PITCH_BEND_SEMITONES,
};
use crate::voice_manager::VoiceManager;

// ---------------------------------------------------------------------------
// nice-plug params derived from the shared table
// ---------------------------------------------------------------------------

/// One host-facing float parameter: the shared definition plus the
/// nice-plug control built from it.
struct FloatSlot {
    def: FloatDef,
    param: FloatParam,
}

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
    let param = FloatParam::new(def.name, def.default, range);
    match def.display {
        Display::Percent => param
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage())
            .with_unit(" %"),
        Display::Fraction => param
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage()),
        Display::Seconds => param
            .with_unit(" s")
            .with_value_to_string(formatters::v2s_f32_rounded(3)),
        Display::Hertz => param
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
        Display::Plain(unit) => param
            .with_unit(unit)
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
    }
}

/// One host-facing selector: the shared definition plus the nice-plug
/// control built from it, whose value is the position the engine takes
/// through `Param::switch_value`.
struct ChoiceSlot {
    def: ChoiceDef,
    param: IntParam,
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

struct PatinaParams {
    floats: Vec<FloatSlot>,
    choices: Vec<ChoiceSlot>,
}

impl Default for PatinaParams {
    fn default() -> Self {
        let mut floats = Vec::new();
        let mut choices = Vec::new();
        // Both vecs are filled in table-encounter order, so a per-type
        // running iterator in `param_map` re-interleaves them correctly.
        for def in host_params::param_defs() {
            match def {
                ParamDef::Float(fd) => floats.push(FloatSlot {
                    param: build_float_param(&fd),
                    def: fd,
                }),
                ParamDef::Choice(cd) => choices.push(ChoiceSlot {
                    param: build_choice_param(&cd),
                    def: cd,
                }),
            }
        }
        Self { floats, choices }
    }
}

// SAFETY (per the trait contract): the returned pointers stay valid for as
// long as this object lives, which the wrapper guarantees by holding the
// same Arc the plugin returns from `params()`.
unsafe impl Params for PatinaParams {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        // Emit in the table's canonical order so every format agrees.
        let mut floats = self.floats.iter();
        let mut choices = self.choices.iter();
        host_params::param_defs()
            .iter()
            .map(|def| {
                let ptr = match def {
                    ParamDef::Choice(_) => choices
                        .next()
                        .expect("one ChoiceSlot per choice def")
                        .param
                        .as_ptr(),
                    ParamDef::Float(_) => floats
                        .next()
                        .expect("one FloatSlot per float def")
                        .param
                        .as_ptr(),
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
    /// Last value pushed through each guarded setter (indexed like
    /// `params.floats`); NaN forces the first application.
    applied_floats: Vec<f32>,
    /// Last index applied for each selector (indexed like `params.choices`).
    applied_choices: Vec<Option<usize>>,
    /// The engine the next `reset` swaps in.
    spare: Arc<Mutex<Spare>>,
    /// `vm` has rendered since it was built, so a reset has something to clear.
    played: bool,
    /// A reset used the spare up; the next `process` asks for another.
    refill: bool,
}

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
            vm: VoiceManager::new(sample_rate, NUM_VOICES),
            sample_rate,
            fresh: true,
        }
    }
}

impl Default for PatinaPlugin {
    fn default() -> Self {
        let params = Arc::new(PatinaParams::default());
        let applied_floats = vec![f32::NAN; params.floats.len()];
        let applied_choices = vec![None; params.choices.len()];
        Self {
            params,
            vm: VoiceManager::new(44100.0, NUM_VOICES),
            sample_rate: 44100.0,
            applied_floats,
            applied_choices,
            spare: Arc::new(Mutex::new(Spare::new(44100.0))),
            played: false,
            refill: false,
        }
    }
}

impl PatinaPlugin {
    /// Point the parameter caches at the engine just put in `vm`.
    fn engine_changed(&mut self) {
        self.applied_floats.fill(f32::NAN);
        self.applied_choices.fill(None);
        self.apply_params();
        self.played = false;
    }

    /// Push host parameter values into the engine, straight from the table.
    fn apply_params(&mut self) {
        let params = Arc::clone(&self.params);

        for (slot, last) in params.floats.iter().zip(self.applied_floats.iter_mut()) {
            let value = slot.param.value();
            if !slot.def.guarded || value != *last {
                slot.def.param.apply(&mut self.vm, value);
                *last = value;
            }
        }

        // The selectors swap voice banks / circuit models — strictly
        // change-only. The index feeds Param::apply, which maps it to the
        // engine enum position.
        for (slot, last) in params.choices.iter().zip(self.applied_choices.iter_mut()) {
            let index = slot.param.value() as usize;
            if *last != Some(index) {
                slot.def.param.apply(&mut self.vm, slot.def.param.switch_value(index as f32));
                *last = Some(index);
            }
        }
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
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        // Hosts may call this several times in a row at one rate while they
        // restore a project
        if self.sample_rate != buffer_config.sample_rate {
            self.sample_rate = buffer_config.sample_rate;
            self.vm = VoiceManager::new(self.sample_rate, NUM_VOICES);
            *self.spare.lock() = Spare::new(self.sample_rate);
            self.engine_changed();
        }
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
            _ => self.vm = VoiceManager::new(self.sample_rate, NUM_VOICES),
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
            let mut channels = channel_samples.into_iter();
            if let Some(sample) = channels.next() {
                *sample = left;
            }
            if let Some(sample) = channels.next() {
                *sample = right;
            }
        }

        ProcessStatus::Normal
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

    #[test]
    fn selector_positions_read_as_the_tables_names() {
        for slot in &PatinaParams::default().choices {
            assert_eq!(slot.param.value() as usize, slot.def.default, "{}", slot.def.id);
            for (i, name) in slot.def.variants.iter().enumerate() {
                let position = slot.param.preview_normalized(i as i32);
                assert_eq!(slot.param.normalized_value_to_string(position, true), *name);
                assert_eq!(slot.param.string_to_normalized_value(name), Some(position));
            }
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
