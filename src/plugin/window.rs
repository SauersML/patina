// The CLAP's and VST3's window: the shared panel (src/editor.rs) on the
// host's knobs. macOS only so far (src/mac_view.rs); elsewhere a host shows
// its own list of them.

use nice_plug::context::gui::GuiContext;
use parking_lot::Mutex;
use std::sync::Arc;

use super::PatinaParams;
use crate::editor::ParamHost;

/// A value the panel sent to the host.
#[derive(Clone, Copy)]
struct Sent {
    value: f32,
    /// What the knob read then.
    before: f32,
    /// It has read something else since.
    heard: bool,
    /// The gesture is still open.
    held: bool,
}

/// The panel's hands on the knobs. A host takes a new value over with its
/// next block, and until then the knob still reads as before: a drag would go
/// on from there and lose a part of its way at every step. So a value counts
/// from the moment it is sent, while the knob is held and until it reads
/// something new.
struct Hands {
    params: Arc<PatinaParams>,
    host: GuiContext,
    sent: Mutex<Vec<Option<Sent>>>,
}

impl Hands {
    fn new(params: Arc<PatinaParams>, host: GuiContext) -> Self {
        let sent = Mutex::new(vec![None; params.defs.len()]);
        Self { params, host, sent }
    }
}

// SAFETY of the raw calls: the pointers are those of `params`, which `self`
// keeps, and the host knows them from `param_map`. (No lock is held during
// them: a host may answer at once.)
impl ParamHost for Hands {
    fn get(&self, index: usize) -> f32 {
        let reads = self.params.reading(index);
        let mut slots = self.sent.lock();
        let slot = &mut slots[index];
        let Some(sent) = slot else {
            return reads;
        };
        sent.heard |= reads != sent.before;
        if sent.held || !sent.heard {
            return sent.value;
        }
        *slot = None;
        reads
    }

    fn set(&self, index: usize, value: f32) {
        let before = self.params.reading(index);
        self.sent.lock()[index] = Some(Sent { value, before, heard: false, held: true });
        let knob = self.params.pointer(index);
        unsafe { self.host.raw_set_parameter_normalized(knob, knob.preview_normalized(value)) };
    }

    fn begin_gesture(&self, index: usize) {
        unsafe { self.host.raw_begin_set_parameter(self.params.pointer(index)) };
    }

    fn end_gesture(&self, index: usize) {
        if let Some(sent) = &mut self.sent.lock()[index] {
            sent.held = false;
        }
        unsafe { self.host.raw_end_set_parameter(self.params.pointer(index)) };
    }

    fn sound(&self) -> Option<String> {
        self.params.sound.lock().clone()
    }

    fn set_sound(&self, name: Option<&str>) {
        *self.params.sound.lock() = name.map(str::to_string);
    }
}

#[cfg(target_os = "macos")]
pub use mac::Opener;

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::editor::PANEL;
    use crate::mac_view::{guard, View};
    use nice_plug::editor::dpi::NativeSize;
    use nice_plug::editor::{Editor, EditorHandle, HostMethods, ParentWindowHandle, SpawnedEditor};
    use std::error::Error;
    use std::io;

    /// What the host opens the window with.
    pub struct Opener(Arc<PatinaParams>);

    impl Opener {
        pub(in crate::plugin) fn new(params: Arc<PatinaParams>) -> Self {
            Self(params)
        }
    }

    impl Editor for Opener {
        type Handle = Open;

        fn spawn(
            &self,
            parent: Option<ParentWindowHandle>,
            _wait_for_parent: bool,
            _fallback_scale_factor: Option<f64>,
            host: GuiContext,
            _host_methods: Option<HostMethods>,
        ) -> Result<SpawnedEditor<Open>, Box<dyn Error>> {
            let hands = Arc::new(Hands::new(self.0.clone(), host));
            let knobs = self.0.defs.len();
            let window = guard(None, || unsafe { View::new(&PANEL, hands, knobs) }).ok_or("no window without AppKit")?;
            if let Some(parent) = parent {
                Open.set_parent(parent, &window)?;
            }
            Ok(SpawnedEditor { handle: Open, window })
        }

        fn size(&self) -> NativeSize<u32> {
            NativeSize::new(PANEL.size.0, PANEL.size.1)
        }
    }

    /// The host's calls to a window that is open. The panel looks after the
    /// knobs by itself (`draw_tick` in src/mac_view.rs).
    pub struct Open;

    impl EditorHandle for Open {
        type Window = View;
        type Error = io::Error;

        fn run_until_closed(_: View) -> io::Result<()> {
            Err(io::Error::other("the window lives in a host's"))
        }

        fn set_parent(&self, parent: ParentWindowHandle, window: &View) -> io::Result<()> {
            let ParentWindowHandle::AppKitNsView(parent) = parent else {
                return Err(io::Error::other("the host's window is no NSView"));
            };
            unsafe { window.put_in(parent.as_ptr()) };
            Ok(())
        }

        fn show(&self, window: &View) -> io::Result<()> {
            unsafe { window.hide(false) };
            Ok(())
        }

        fn hide(&self, window: &View) -> io::Result<()> {
            unsafe { window.hide(true) };
            Ok(())
        }

        fn set_size(&self, size: NativeSize<u32>, _: &View) -> io::Result<()> {
            if (size.width, size.height) == PANEL.size {
                return Ok(());
            }
            Err(io::Error::other("the panel has one size"))
        }

        fn host_main_thread_callback(&self, _: &View) {}
        fn param_value_changed(&self, _: &str, _: f32) {}
        fn param_modulation_changed(&self, _: &str, _: f32) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_params;
    use crate::patch::FACTORY;
    use crate::sounds::{place, Sounds};
    use nice_plug::context::gui::GuiContextInner;
    use nice_plug::prelude::{ParamPtr, PluginApi, PluginState};

    /// A host that takes nothing over until its next block.
    #[derive(Default)]
    struct Busy {
        values: Mutex<Vec<(ParamPtr, f32)>>,
        /// Begins and ends.
        gestures: Mutex<(usize, usize)>,
    }

    impl Busy {
        fn block(&self) {
            for (knob, value) in self.values.lock().drain(..) {
                unsafe { knob._internal_set_normalized_value(value) };
            }
        }
    }

    impl GuiContextInner for Busy {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }
        unsafe fn raw_begin_set_parameter(&self, _: ParamPtr) {
            self.gestures.lock().0 += 1;
        }
        unsafe fn raw_set_parameter_normalized(&self, knob: ParamPtr, value: f32) {
            self.values.lock().push((knob, value));
        }
        unsafe fn raw_end_set_parameter(&self, _: ParamPtr) {
            self.gestures.lock().1 += 1;
        }
        fn get_state(&self) -> PluginState {
            unimplemented!()
        }
        /// (it waits for the audio thread, for ever if nobody calls `process`)
        fn set_state(&self, _: PluginState) {
            panic!("the window must not use this")
        }
        fn request_restart(&self) {}
    }

    /// A drag asks where the knob is and turns it on from there, many times in one of the host's blocks. Then the knob is
    /// the host's again.
    #[test]
    fn a_drag_keeps_its_whole_way() {
        let params = Arc::new(PatinaParams::default());
        let host = Arc::new(Busy::default());
        let hands = Hands::new(params.clone(), GuiContext::new(host.clone()));
        let knob = params.defs.iter().position(|def| def.id() == "resonance").unwrap();
        let start = hands.get(knob);
        let near = |what: &str, value: f32, wanted: f32| {
            assert!((value - wanted).abs() < 1e-5, "{what}: at {value} and not at {wanted}");
        };

        hands.begin_gesture(knob);
        for step in 1..=6 {
            hands.set(knob, hands.get(knob) + 0.05);
            near("while it is dragged", hands.get(knob), start + step as f32 * 0.05);
            if step == 4 {
                host.block();
            }
        }
        hands.end_gesture(knob);
        near("let go", hands.get(knob), start + 0.3);
        near("the engine, before the block", params.reading(knob), start + 0.2);
        host.block();
        near("the engine", params.reading(knob), start + 0.3);
        near("after the block", hands.get(knob), start + 0.3);
        assert_eq!(*host.gestures.lock(), (1, 1));

        unsafe { params.pointer(knob)._internal_set_normalized_value(0.0) };
        assert_eq!(hands.get(knob), params.reading(knob), "automation moved it, and the panel shows something else");
    }

    /// A window on a plugin in a host that is not playing: nobody takes a value over until the test says so.
    fn at_rest() -> (Arc<PatinaParams>, Arc<Busy>, Arc<Hands>, Sounds) {
        let params = Arc::new(PatinaParams::default());
        let host = Arc::new(Busy::default());
        let hands = Arc::new(Hands::new(params.clone(), GuiContext::new(host.clone())));
        let sounds = Sounds::new(hands.clone());
        (params, host, hands, sounds)
    }

    /// Every knob that stands elsewhere than in `wanted`.
    fn astray(params: &PatinaParams, value: impl Fn(usize) -> f32, wanted: &[f32]) -> Vec<String> {
        let knobs = params.defs.iter().zip(wanted).enumerate();
        let off = knobs.filter(|(i, (def, want))| {
            let range = match def {
                host_params::ParamDef::Float(f) => f.max - f.min,
                host_params::ParamDef::Choice(_) => 1.0,
            };
            (value(*i) - **want).abs() > range * 2e-6
        });
        off.map(|(i, (def, want))| format!("{} at {} and not at {want}", def.id(), value(i))).collect()
    }

    /// Two sounds clicked within one of the host's blocks: the second one plays, and nothing of the first is in it.
    #[test]
    fn two_quick_clicks_play_the_second() {
        let (params, host, hands, mut sounds) = at_rest();
        assert_eq!((sounds.name().as_deref(), sounds.changed()), (Some("Init"), false));
        let (ember, warehouse) = (place("Ember").unwrap(), place("Warehouse").unwrap());
        let wanted = host_params::patch_values(&params.defs, FACTORY[warehouse].1).unwrap();
        assert!(astray(&params, |i| params.reading(i), &wanted).len() > 20, "too much like Init to say anything");
        sounds.choose(ember);
        sounds.choose(warehouse);
        assert_eq!(astray(&params, |i| hands.get(i), &wanted), [""; 0], "in the window, before the block");
        assert!(!sounds.changed());
        host.block();
        assert_eq!(astray(&params, |i| params.reading(i), &wanted), [""; 0], "in the engine, after it");
        assert_eq!((sounds.name().as_deref(), sounds.changed()), (Some("Warehouse"), false));
        let (begun, ended) = *host.gestures.lock();
        assert!(begun > 20 && begun == ended, "{begun} gestures begun, {ended} ended");
        assert_eq!(sounds.yours(), None, "Init and Ember are nobody's own");
    }

    /// Settings of the player's own survive a walk along the shelf, and one click brings back every knob, whether the
    /// host has taken the sounds in between over or not.
    #[test]
    fn one_click_brings_yours_back() {
        for plays in [false, true] {
            let (params, host, hands, mut sounds) = at_rest();
            let block = || if plays { host.block() };
            sounds.choose(place("Ember").unwrap());
            block();
            let cutoff = params.defs.iter().position(|def| def.id() == "cutoff").unwrap();
            hands.begin_gesture(cutoff);
            hands.set(cutoff, 1234.5);
            hands.end_gesture(cutoff);
            block();
            assert!(sounds.changed());
            let yours: Vec<f32> = (0..params.defs.len()).map(|i| hands.get(i)).collect();

            for next in ["Tears", "Kaini", "Init"] {
                sounds.choose(place(next).unwrap());
                block();
                assert_eq!((sounds.name().as_deref(), sounds.changed()), (Some(next), false));
                assert_eq!(sounds.yours(), Some("Ember"));
            }
            sounds.back();
            assert_eq!(astray(&params, |i| hands.get(i), &yours), [""; 0], "in the window");
            host.block();
            assert_eq!(astray(&params, |i| params.reading(i), &yours), [""; 0], "in the engine");
            assert_eq!((sounds.name().as_deref(), sounds.changed()), (Some("Ember"), true));
            assert_eq!(sounds.yours(), None);
        }
    }

    /// A project from before sounds had names: its knobs are the player's own.
    #[test]
    fn a_project_without_a_name_can_come_back_too() {
        let (params, host, hands, mut sounds) = at_rest();
        for (i, def) in params.defs.iter().enumerate() {
            if let host_params::ParamDef::Float(_) = def {
                unsafe { params.pointer(i)._internal_set_normalized_value(0.3719) };
            }
        }
        assert_eq!((sounds.name(), sounds.changed()), (None, false));
        let yours: Vec<f32> = (0..params.defs.len()).map(|i| hands.get(i)).collect();
        sounds.choose(place("Fathom").unwrap());
        host.block();
        assert_eq!(sounds.yours(), Some(""));
        sounds.back();
        host.block();
        assert_eq!(astray(&params, |i| params.reading(i), &yours), [""; 0]);
        assert_eq!(sounds.name(), None);
    }
}
