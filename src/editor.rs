// The plugin editor: Patina's front panel inside a host-provided window.
// The same pages as the standalone app's (src/pages.rs), without the
// keyboard: every control has its one place there, and sets one of the
// parameters in src/host_params.rs. Everything a host format needs to show
// this panel is the `ParamHost` trait: the Audio Unit (src/au/cocoa.rs)
// implements it over its parameter atomics + AUEventListener notifications,
// the CLAP and VST3 (src/plugin/window.rs) over nice-plug's GuiContext.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect};
use std::sync::Arc;

use crate::pages::Panel;
use crate::panel::{dress, rail_shapes, Plate, TOUCH_TXT};

pub use crate::pages::ParamHost;

/// Logical size of the editor window. The host cannot resize it, so it has to
/// fit on a laptop screen inside Logic's window chrome.
pub const EDITOR_WIDTH: u32 = 1300;
pub const EDITOR_HEIGHT: u32 = 720;

/// What a plugin's window shows, whichever plugin and format it is.
pub struct Window {
    /// Width and height, in points. Hosts ask before there is a window.
    pub size: (u32, u32),
    /// Build it, on the knobs of `ParamHost`.
    pub open: fn(Arc<dyn ParamHost>) -> Box<dyn Face>,
}

pub const PANEL: Window = Window {
    size: (EDITOR_WIDTH, EDITOR_HEIGHT),
    open: |host| Box::new(EditorState::new(host)),
};

/// A panel that is open.
pub trait Face {
    fn update(&mut self, ctx: &egui::Context);
    /// The window is gone: end the gesture of a knob that is still held.
    fn let_go(&mut self);
}

pub struct EditorState {
    panel: Panel,
    plate: Option<Plate>,
}

impl Face for EditorState {
    fn update(&mut self, ctx: &egui::Context) {
        EditorState::update(self, ctx);
    }

    fn let_go(&mut self) {
        self.panel.let_go();
    }
}

impl EditorState {
    pub fn new(host: Arc<dyn ParamHost>) -> Self {
        Self {
            panel: Panel::new(host),
            plate: None,
        }
    }

    /// Open the page that stands `page`th in `Panel::pages`.
    pub fn show_page(&mut self, page: usize) {
        self.panel.open(page);
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        let plate = self.plate.get_or_insert_with(|| {
            dress(ctx);
            Plate::paint(ctx, [EDITOR_WIDTH as usize, EDITOR_HEIGHT as usize])
        });
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let painter = ui.painter();
                painter.image(plate.texture.id(), screen, whole, Color32::WHITE);
                let (rail, page) = screen.split_top_bottom_at_y(screen.top() + 58.0);
                painter.extend(rail_shapes(rail));
                let name = painter.text(
                    pos2(rail.left() + 24.0, rail.center().y),
                    Align2::LEFT_CENTER,
                    "Patina",
                    FontId::proportional(24.0),
                    TOUCH_TXT,
                );
                let tabs = pos2(name.right() + 24.0, rail.top() + 6.0);
                self.panel.tabs(ui, tabs, 116.0, &mut false);
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                let right = rail
                    .with_min_x(rail.right() - 200.0)
                    .with_max_x(rail.right() - 24.0);
                let bar = egui::UiBuilder::new().max_rect(right).layout(layout);
                self.panel.volume(&mut ui.new_child(bar));
                self.panel.show(ui, page.shrink2(vec2(24.0, 10.0)), None);
            });

        // Deliberately NO unconditional repaint request here. Redrawing this
        // panel means software-rasterising ~4M pixels; asking for it every
        // frame pinned a CPU core even when nothing moved, which the AU host
        // flags as a runaway process. The view is marked dirty only when a
        // parameter actually changes or the mouse does something (see
        // src/mac_view.rs).
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_params::{self, ParamDef};
    use egui::vec2;
    use std::sync::Mutex;

    /// Records what the panel writes, and answers every read with the
    /// table default.
    struct Recording {
        defs: Vec<ParamDef>,
        writes: Mutex<Vec<(usize, f32)>>,
    }

    impl ParamHost for Recording {
        fn get(&self, index: usize) -> f32 {
            self.defs[index].default_value()
        }
        fn set(&self, index: usize, value: f32) {
            self.writes.lock().unwrap().push((index, value));
        }
        fn begin_gesture(&self, _index: usize) {}
        fn end_gesture(&self, _index: usize) {}
    }

    /// Writes down which knob is taken (true) and let go of.
    #[derive(Default)]
    struct Gestures(Mutex<Vec<(usize, bool)>>);

    impl ParamHost for Gestures {
        fn get(&self, index: usize) -> f32 {
            host_params::param_defs()[index].default_value()
        }
        fn set(&self, _: usize, _: f32) {}
        fn begin_gesture(&self, index: usize) {
            self.0.lock().unwrap().push((index, true));
        }
        fn end_gesture(&self, index: usize) {
            self.0.lock().unwrap().push((index, false));
        }
    }

    /// A host that records automation waits for the end of a gesture, also when the window goes before the knob is let go.
    #[test]
    fn no_knob_stays_in_the_hand() {
        let host = Arc::new(Gestures::default());
        let mut face = (PANEL.open)(host.clone());
        let ctx = egui::Context::default();
        let size = vec2(PANEL.size.0 as f32, PANEL.size.1 as f32);
        let frame = |face: &mut dyn Face, events: Vec<egui::Event>| {
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), size));
            let _ = ctx.run(egui::RawInput { screen_rect, events, ..Default::default() }, |ctx| face.update(ctx));
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut *face, vec![]);
        for at in 0.. {
            let pos = pos2(30.0 + (at % 45) as f32 * 30.0, 100.0 + (at / 45) as f32 * 30.0);
            assert!(pos.y < size.y, "no knob anywhere on the panel");
            frame(&mut *face, vec![egui::Event::PointerMoved(pos), button(pos, true)]);
            frame(&mut *face, vec![egui::Event::PointerMoved(pos - vec2(0.0, 20.0))]);
            if let [.., (_, true)] = host.0.lock().unwrap()[..] {
                break;
            }
            frame(&mut *face, vec![button(pos, false)]);
            frame(&mut *face, vec![]);
        }
        face.let_go();
        face.let_go();
        let said = host.0.lock().unwrap();
        let [.., (taken, true), (left, false)] = said[..] else {
            panic!("{said:?}");
        };
        assert_eq!(taken, left);
    }

    /// No host can scroll or widen the panel, so what does not fit is lost.
    #[test]
    fn everything_fits_on_the_panel() {
        let mut editor = EditorState::new(Arc::new(Recording {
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
        let ctx = egui::Context::default();
        let mut frame = |page| {
            editor.show_page(page);
            ctx.run(input.clone(), |ctx| editor.update(ctx)).shapes
        };
        for page in 0..Panel::pages().count() {
            for clipped in &frame(page) {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let at = clipped.shape.visual_bounding_rect();
                    assert!(
                        screen.contains_rect(at),
                        "page {page}: `{}` is at {at:?}",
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
        let host = Arc::new(Recording {
            defs: host_params::param_defs(),
            writes: Mutex::new(Vec::new()),
        });
        let mut editor = EditorState::new(host.clone());
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(EDITOR_WIDTH as f32, EDITOR_HEIGHT as f32),
        );

        // Two passes for each page: the first bakes textures and allocates
        // widget ids, the second runs with everything warm and the pointer
        // inside the panel (hover/interaction paths take different branches).
        for pass in 0..2 * Panel::pages().count() {
            editor.show_page(pass / 2);
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(pass as f64 / 30.0),
                focused: true,
                ..Default::default()
            };
            if pass % 2 == 1 {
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
