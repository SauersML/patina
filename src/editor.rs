// The plugin editor: Patina's front panel inside a host-provided window.
// Pure egui over the shared design system (crate::panel) — the same knobs,
// glass, and glyphs as the standalone app, laid out for the host
// parameters in src/host_params.rs. Everything a host format needs to show
// this panel is the `ParamHost` trait; the AU front end (src/au/cocoa.rs)
// implements it over its parameter atomics + AUEventListener notifications,
// and a future CLAP/VST3 editor can implement it over nice-plug's
// GuiContext without touching this file.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Stroke};
use std::collections::HashMap;
use std::sync::Arc;

use crate::host_params::{self, ChoiceDef, Display, FloatDef, ParamDef};
use crate::stage::{self, Family};
use crate::panel::{
    self, card, knob_sized, rail_shapes, rotary_switch, segmented, sublegend, tracked,
    waveform_selector, Textures, CYAN, TXT_LOW,
};

/// Logical size of the editor window; the backdrop is baked at this size.
/// The panel now lays out the full synth surface (oscillators 1-3, the
/// source mixer, unison, routing, and the extended reverb), so it is taller
/// than the original four-row layout.
pub const EDITOR_WIDTH: u32 = 1460;
pub const EDITOR_HEIGHT: u32 = 730;

/// What the editor needs from its host: parameter access by table index
/// (the index into `host_params::param_defs()`, which is also the AU
/// parameter ID), plus automation gesture brackets so hosts record touched
/// parameters correctly.
pub trait ParamHost: Send + Sync {
    fn get(&self, index: usize) -> f32;
    fn set(&self, index: usize, value: f32);
    fn begin_gesture(&self, index: usize);
    fn end_gesture(&self, index: usize);
}

pub struct EditorState {
    host: Arc<dyn ParamHost>,
    defs: Vec<ParamDef>,
    index_of: HashMap<&'static str, usize>,
    textures: Option<Textures>,
    /// Parameter currently inside a begin/end gesture bracket.
    active_gesture: Option<usize>,
    /// Whether the active parameter moved this frame.
    touched: bool,
}

impl EditorState {
    pub fn new(host: Arc<dyn ParamHost>) -> Self {
        let defs = host_params::param_defs();
        let index_of = defs.iter().enumerate().map(|(i, d)| (d.id(), i)).collect();
        Self {
            host,
            defs,
            index_of,
            textures: None,
            active_gesture: None,
            touched: false,
        }
    }

    fn float(&self, id: &str) -> (usize, &FloatDef) {
        let idx = self.index_of[id];
        match &self.defs[idx] {
            ParamDef::Float(fd) => (idx, fd),
            ParamDef::Choice(_) => unreachable!("{id} is a selector"),
        }
    }

    fn choice(&self, id: &str) -> (usize, &ChoiceDef) {
        let idx = self.index_of[id];
        match &self.defs[idx] {
            ParamDef::Choice(cd) => (idx, cd),
            ParamDef::Float(_) => unreachable!("{id} is a float"),
        }
    }

    /// Open (or move) the gesture bracket to this parameter.
    fn touch(&mut self, idx: usize) {
        if self.active_gesture != Some(idx) {
            if let Some(prev) = self.active_gesture.take() {
                self.host.end_gesture(prev);
            }
            self.host.begin_gesture(idx);
            self.active_gesture = Some(idx);
        }
        self.touched = true;
    }

    /// A table-bound knob. `label` overrides the def's display name (the
    /// rhythm card strips voice prefixes); `compact` selects pad density.
    fn pknob(&mut self, ui: &mut egui::Ui, id: &str, label: Option<&str>, compact: bool) {
        let (idx, fd) = self.float(id);
        // (its place as this instrument comes, for a double click)
        let default = stage::start(self.act())[idx];
        let (name, min, max, display) = (fd.name, fd.min, fd.max, fd.display);
        let label = label.unwrap_or(name);
        let logarithmic = matches!(display, Display::Seconds | Display::Hertz);
        let mut value = self.host.get(idx);
        if knob_sized(
            ui,
            label,
            &mut value,
            min,
            max,
            default,
            logarithmic,
            |v| display.text(v),
            compact,
        ) {
            self.touch(idx);
            self.host.set(idx, value);
        }
    }

    /// The instrument chosen: a position in `stage::NAMES`.
    fn act(&self) -> usize {
        (self.host.get(host_params::INSTRUMENT).round().max(0.0) as usize).min(stage::NAMES.len() - 1)
    }

    fn wave_selector(&mut self, ui: &mut egui::Ui, id: &str) {
        let (idx, _) = self.choice(id);
        let current = (self.host.get(idx).round().max(0.0) as usize).min(3);
        let mut selected = host_params::WAVEFORM_VARIANTS[current];
        if waveform_selector(ui, id, &mut selected) {
            let new_index = host_params::WAVEFORM_VARIANTS
                .iter()
                .position(|w| *w == selected)
                .unwrap_or(current);
            self.touch(idx);
            self.host.set(idx, new_index as f32);
        }
    }

    fn choice_selector(&mut self, ui: &mut egui::Ui, id: &str) {
        let (idx, cd) = self.choice(id);
        let variants = cd.variants;
        let current = (self.host.get(idx).round().max(0.0) as usize).min(variants.len() - 1);
        if let Some(new_index) = segmented(ui, id, variants, current) {
            self.touch(idx);
            self.host.set(idx, new_index as f32);
        }
    }

    /// A table-bound stepped selector drawn as the hardware's rotary switch
    /// (the bus compressor's ratio, attack and release), at pad density.
    fn pswitch(&mut self, ui: &mut egui::Ui, id: &str, label: &str) {
        let (idx, cd) = self.choice(id);
        let variants = cd.variants;
        let current = (self.host.get(idx).round().max(0.0) as usize).min(variants.len() - 1);
        if let Some(new_index) = rotary_switch(ui, label, current, variants, true) {
            self.touch(idx);
            self.host.set(idx, new_index as f32);
        }
    }

    /// One drum voice: a sublegend over its compact knobs. Each entry is an
    /// (id, short label) pair — the group header carries the instrument name
    /// (spelled out in the host list), so the knob shows just the parameter.
    fn drum_group(&mut self, ui: &mut egui::Ui, title: &str, controls: &[(&str, &str)]) {
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.label(sublegend(title));
            ui.horizontal(|ui| {
                for (id, label) in controls {
                    self.pknob(ui, id, Some(label), true);
                }
            });
        });
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        if self.textures.is_none() {
            self.textures = Some(Textures::bake(
                ctx,
                EDITOR_WIDTH as usize,
                EDITOR_HEIGHT as usize,
            ));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let painter = ui.painter();

                // Baked aurora backdrop, edge to edge
                if let Some(t) = &self.textures {
                    painter.image(
                        t.backdrop.id(),
                        screen,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Graphite header rail with the wordmark
                let rail = Rect::from_min_size(screen.min, vec2(screen.width(), 40.0));
                for shape in rail_shapes(rail) {
                    painter.add(shape);
                }
                painter.text(
                    pos2(rail.left() + 16.0, rail.center().y),
                    Align2::LEFT_CENTER,
                    tracked("Patina"),
                    FontId::proportional(17.0),
                    Color32::from_rgb(0xee, 0xf4, 0xf6),
                );
                painter.circle_filled(pos2(rail.left() + 96.0, rail.center().y), 3.0, CYAN);
                painter.text(
                    pos2(rail.left() + 108.0, rail.center().y),
                    Align2::LEFT_CENTER,
                    tracked("circuit-modeled polyphonic synthesizer"),
                    FontId::proportional(9.0),
                    TXT_LOW,
                );
                painter.line_segment(
                    [
                        pos2(rail.left(), rail.bottom()),
                        pos2(rail.right(), rail.bottom()),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x35, 0xdf, 0xf5, 60)),
                );

                let content = Rect::from_min_max(
                    pos2(screen.left() + 14.0, rail.bottom() + 10.0),
                    screen.max - vec2(14.0, 10.0),
                );
                let mut panel_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(content)
                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                );
                match self.act() {
                    0 => self.panel_body(&mut panel_ui),
                    act => self.instrument_body(&mut panel_ui, act),
                }
                let choice = Rect::from_min_max(pos2(rail.left() + 420.0, rail.top()), rail.max - vec2(14.0, 0.0));
                let mut rail_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(choice)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                self.choice_selector(&mut rail_ui, "instrument");
            });

        // Close the gesture bracket once the pointer lets go and nothing
        // moved this frame (scroll/double-click settle one frame later).
        if let Some(idx) = self.active_gesture {
            let pointer_down = ctx.input(|i| i.pointer.any_down());
            if !pointer_down && !self.touched {
                self.host.end_gesture(idx);
                self.active_gesture = None;
            }
        }
        self.touched = false;

        // Deliberately NO unconditional repaint request here. Redrawing this
        // panel means software-rasterising ~4M pixels; asking for it every
        // frame pinned a CPU core even when nothing moved, which the AU host
        // flags as a runaway process. The view is marked dirty only when a
        // parameter actually changes or the mouse does something (see
        // src/au/cocoa.rs).
    }

    fn panel_body(&mut self, ui: &mut egui::Ui) {
        // Cards borrow the frost cache mutably one at a time; take the
        // textures out for the frame.
        let mut tex = self.textures.take();

        // The panel cannot be resized by the host, so it has to fit on a
        // laptop screen inside Logic's window chrome: rows are packed to fill
        // the width rather than left half-empty, which keeps it short.

        // Row 1 — the three oscillators
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                card(ui, "Oscillator", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.add_space(6.0);
                            self.choice_selector(ui, "circuit");
                            ui.add_space(6.0);
                            self.wave_selector(ui, "waveform");
                        });
                        self.pknob(ui, "volume", None, false);
                        self.pknob(ui, "detune", None, false);
                        self.pknob(ui, "pulse_width", Some("Pulse W"), false);
                        self.pknob(ui, "noise", None, false);
                        self.pknob(ui, "sub", Some("Sub"), false);
                        self.pknob(ui, "glide", Some("Glide"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Oscillator 2", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            self.wave_selector(ui, "osc2_wave");
                        });
                        self.pknob(ui, "osc2_pitch", Some("Pitch"), false);
                        self.pknob(ui, "osc2_level", Some("Level"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Oscillator 3", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            self.wave_selector(ui, "osc3_wave");
                        });
                        self.pknob(ui, "osc3_pitch", Some("Pitch"), false);
                        self.pknob(ui, "osc3_level", Some("Level"), false);
                    });
                })
            });
        });
        ui.add_space(6.0);

        // Row 2 — LFO, routing, the osc-1 source mixer, unison
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                card(ui, "LFO", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "lfo_rate", Some("Rate"), false);
                        self.pknob(ui, "lfo_shape", Some("Shape"), false);
                        self.pknob(ui, "lfo_pitch", Some("Pitch"), false);
                        self.pknob(ui, "lfo_filter", Some("Filter"), false);
                        self.pknob(ui, "lfo_pwm", Some("PWM"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Routing", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            self.choice_selector(ui, "sync");
                        });
                        self.pknob(ui, "ring", Some("Ring"), false);
                        self.pknob(ui, "osc_fm", Some("FM"), false);
                        self.pknob(ui, "key_track", Some("Key Trk"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Osc 1 Mixer", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "mix_saw", Some("Saw"), false);
                        self.pknob(ui, "mix_pulse", Some("Pulse"), false);
                        self.pknob(ui, "mix_tri", Some("Tri"), false);
                        self.pknob(ui, "mix_sine", Some("Sine"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Unison", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "unison", Some("Voices"), false);
                        self.pknob(ui, "unison_detune", Some("Detune"), false);
                    });
                })
            });
        });
        ui.add_space(6.0);

        // Row 3 — amplitude envelope + filter + filter envelope + echo
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                card(ui, "Amp Envelope", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "attack", Some("Attack"), false);
                        self.pknob(ui, "decay", Some("Decay"), false);
                        self.pknob(ui, "sustain", Some("Sustain"), false);
                        self.pknob(ui, "release", Some("Release"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Filter", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "cutoff", Some("Cutoff"), false);
                        self.pknob(ui, "resonance", Some("Reso"), false);
                        self.pknob(ui, "drive", Some("Drive"), false);
                        self.pknob(ui, "saturation", Some("Sat"), false);
                        self.pknob(ui, "hpf", Some("High-Pass"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Filter Envelope", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "filter_env", Some("Amount"), false);
                        self.pknob(ui, "filter_attack", Some("Attack"), false);
                        self.pknob(ui, "filter_decay", Some("Decay"), false);
                        self.pknob(ui, "filter_sustain", Some("Sustain"), false);
                        self.pknob(ui, "filter_release", Some("Release"), false);
                    });
                })
            });
            self.echo_card(ui, &mut tex);
        });
        ui.add_space(6.0);

        self.effects_row(ui, &mut tex);
        ui.add_space(6.0);

        self.kit_row(ui, &mut tex);

        self.textures = tex;
    }

    /// The window of every instrument but the synth: its own knobs, then the
    /// effects.
    fn instrument_body(&mut self, ui: &mut egui::Ui, act: usize) {
        let mut tex = self.textures.take();
        let knobs: &[(&str, &str)] = match stage::family(act) {
            Family::Synth | Family::Drums => &[],
            Family::Piano => &[
                ("pno_tone", "Hammers"),
                ("pno_corda", "Soft Pedal"),
                ("pno_res", "Resonance"),
                ("pno_decay", "Ring"),
                ("pno_noise", "Noises"),
                ("pno_lid", "Lid"),
                ("pno_mic", "Mic Dist"),
                ("pno_width", "Width"),
                ("pno_detune", "Detune"),
                ("pno_stretch", "Stretch"),
            ],
            Family::Guitar => &[
                ("gtr_pos", "Pluck Pos"),
                ("gtr_finger", "Finger"),
                ("gtr_edge", "Fingertip"),
                ("gtr_palm", "Palm Mute"),
                ("gtr_action", "Action"),
                ("gtr_slide", "Slide"),
                ("gtr_vib_rate", "Vibrato"),
                ("gtr_human", "Human"),
            ],
        };
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                card(ui, stage::NAMES[act], tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "volume", None, false);
                        for (id, label) in knobs {
                            self.pknob(ui, id, Some(label), false);
                        }
                    });
                })
            });
            self.echo_card(ui, &mut tex);
        });
        ui.add_space(6.0);
        if stage::family(act) == Family::Drums {
            self.kit_row(ui, &mut tex);
            ui.add_space(6.0);
        }
        self.effects_row(ui, &mut tex);
        self.textures = tex;
    }

    fn echo_card(&mut self, ui: &mut egui::Ui, tex: &mut Option<Textures>) {
        ui.vertical(|ui| {
            card(ui, "Echo", tex.as_mut(), None, |ui| {
                ui.horizontal(|ui| {
                    self.pknob(ui, "echo", Some("Mix"), false);
                    self.pknob(ui, "echo_time", Some("Time"), false);
                    self.pknob(ui, "echo_feedback", Some("Fdbk"), false);
                    self.pknob(ui, "echo_tone", Some("Tone"), false);
                    self.pknob(ui, "echo_pingpong", Some("Ping"), false);
                });
            })
        });
    }

    fn effects_row(&mut self, ui: &mut egui::Ui, tex: &mut Option<Textures>) {
        // Row 4 — space (fuzz/spring/reverb) + chorus + bus compressor + tape
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                card(ui, "Space", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "fuzz", Some("Fuzz"), false);
                        self.pknob(ui, "spring", Some("Spring"), false);
                        self.pknob(ui, "reverb_decay", Some("Rvb Decay"), false);
                        self.pknob(ui, "reverb_wet", Some("Rvb Mix"), false);
                        self.pknob(ui, "reverb_tone", Some("Rvb Tone"), false);
                        self.pknob(ui, "reverb_pre", Some("Rvb Pre"), false);
                        self.pknob(ui, "reverb_lowcut", Some("Rvb Low"), false);
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Chorus", tex.as_mut(), None, |ui| {
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        self.choice_selector(ui, "chorus_mode");
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            self.pknob(ui, "chorus_rate", Some("Rate"), false);
                            self.pknob(ui, "chorus_depth", Some("Depth"), false);
                        });
                    });
                })
            });
            // The mix-bus compressor sits where it does in the chain: after
            // the effects, printing to the tape. No meter here — the AU view
            // may run in another process and sees only parameters.
            ui.vertical(|ui| {
                card(ui, "Bus Compressor", tex.as_mut(), None, |ui| {
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        self.choice_selector(ui, "comp_in");
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            self.pknob(ui, "comp_threshold", Some("Thresh"), true);
                            self.pswitch(ui, "comp_ratio", "Ratio");
                            self.pswitch(ui, "comp_attack", "Attack");
                            self.pswitch(ui, "comp_release", "Release");
                            self.pknob(ui, "comp_makeup", Some("Make-Up"), true);
                            self.pknob(ui, "comp_mix", Some("Mix"), true);
                            self.pknob(ui, "comp_sc_hpf", Some("S/C HPF"), true);
                        });
                    });
                })
            });
            ui.vertical(|ui| {
                card(ui, "Tape", tex.as_mut(), None, |ui| {
                    ui.horizontal(|ui| {
                        self.pknob(ui, "tape_wow", Some("Wow"), false);
                        self.pknob(ui, "tape_flutter", Some("Flutter"), false);
                        self.pknob(ui, "tape_drive", Some("Drive"), false);
                        self.pknob(ui, "tape_age", Some("Age"), false);
                    });
                })
            });
        });
    }

    fn kit_row(&mut self, ui: &mut egui::Ui, tex: &mut Option<Textures>) {
        // Row 5 — the 909 board. At this width the whole kit fits one line.
        card(
            ui,
            "Rhythm Section · 909 · C-2 upward, or MIDI CH 10",
            tex.as_mut(),
            None,
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.horizontal(|ui| {
                    self.drum_group(
                        ui,
                        "Kick",
                        &[
                            ("bd_level", "Level"),
                            ("bd_tune", "Tune"),
                            ("bd_attack", "Attack"),
                            ("bd_decay", "Decay"),
                            ("bd_sweep", "Sweep"),
                            ("bd_drive", "Drive"),
                        ],
                    );
                    panel::vseparator(ui, 90.0);
                    self.drum_group(
                        ui,
                        "Snare",
                        &[
                            ("sd_level", "Level"),
                            ("sd_tune", "Tune"),
                            ("sd_tone", "Tone"),
                            ("sd_snappy", "Snappy"),
                            ("sd_decay", "Decay"),
                        ],
                    );
                    panel::vseparator(ui, 90.0);
                    self.drum_group(
                        ui,
                        "Rim · Clap",
                        &[
                            ("rs_level", "Rim Lvl"),
                            ("rs_tune", "Rim Tune"),
                            ("cp_level", "Clap Lvl"),
                            ("cp_decay", "Clap Dec"),
                        ],
                    );
                    panel::vseparator(ui, 90.0);
                    self.drum_group(
                        ui,
                        "Hats",
                        &[
                            ("hh_level", "Level"),
                            ("hh_tune", "Tune"),
                            ("hh_metal", "Metal"),
                            ("ch_decay", "Closed"),
                            ("oh_decay", "Open"),
                        ],
                    );
                    panel::vseparator(ui, 90.0);
                    self.drum_group(ui, "Bus", &[("dr_drive", "Drive"), ("dr_tone", "Tone")]);
                });
            },
        );
    }
}

/// The waveform selector widget draws exactly four cells; pin the table's
/// variant count to that expectation.
const _: () = assert!(host_params::WAVEFORM_VARIANTS.len() == 4);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Records what the panel writes, and answers every read with the
    /// table default, except for the instrument.
    struct Recording {
        act: usize,
        defs: Vec<ParamDef>,
        writes: Mutex<Vec<(usize, f32)>>,
    }

    impl ParamHost for Recording {
        fn get(&self, index: usize) -> f32 {
            if index == host_params::INSTRUMENT { self.act as f32 } else { self.defs[index].default_value() }
        }
        fn set(&self, index: usize, value: f32) {
            self.writes.lock().unwrap().push((index, value));
        }
        fn begin_gesture(&self, _index: usize) {}
        fn end_gesture(&self, _index: usize) {}
    }

    /// No host can scroll or widen the panel, so what does not fit is lost.
    #[test]
    fn everything_fits_on_the_panel() {
        for act in 0..stage::NAMES.len() {
            let mut editor = EditorState::new(Arc::new(Recording {
                act,
                defs: host_params::param_defs(),
                writes: Mutex::new(Vec::new()),
            }));
            let screen = Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(EDITOR_WIDTH as f32, EDITOR_HEIGHT as f32),
            );
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let output = egui::Context::default().run(input, |ctx| editor.update(ctx));
            for clipped in &output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let at = clipped.shape.visual_bounding_rect();
                    assert!(
                        screen.contains_rect(at),
                        "{}: `{}` is at {at:?}",
                        stage::NAMES[act],
                        text.galley.text()
                    );
                }
            }
        }
    }

    /// Every widget in the panel looks its parameter up by string id and
    /// PANICS on a miss (`index_of[id]`, plus `unreachable!` if a float/
    /// selector is confused for the other). Those panics are reachable
    /// straight from `drawRect:` inside the host's view process, where they
    /// abort the process rather than unwind.
    ///
    /// Laying out a whole frame touches every lookup, so renaming or
    /// retyping a table entry fails here instead of in Logic.
    #[test]
    fn a_full_panel_frame_resolves_every_parameter_id() {
        for act in 0..stage::NAMES.len() {
            let host = Arc::new(Recording {
                act,
                defs: host_params::param_defs(),
                writes: Mutex::new(Vec::new()),
            });
            let mut editor = EditorState::new(host.clone());
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(EDITOR_WIDTH as f32, EDITOR_HEIGHT as f32),
            );

            // Two passes: the first bakes textures and allocates widget ids, the
            // second runs with everything warm and the pointer inside the panel
            // (hover/interaction paths take different branches).
            for pass in 0..2 {
                let mut input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(pass as f64 / 30.0),
                    focused: true,
                    ..Default::default()
                };
                if pass == 1 {
                    let p = screen.center();
                    input.events.push(egui::Event::PointerMoved(p));
                    input.events.push(egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::default(),
                    });
                }
                let output = ctx.run(input, |ctx| editor.update(ctx));
                assert!(!output.shapes.is_empty(), "pass {pass} drew nothing");
            }

            // Whatever the click landed on, it must be a real, in-range value —
            // never a NaN out of a logarithmic mapping with a zero minimum.
            for (index, value) in host.writes.lock().unwrap().iter() {
                let def = &host.defs[*index];
                assert!(value.is_finite(), "`{}` written as {value}", def.id());
            }
        }
    }
}
