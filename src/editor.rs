// The plugin editor: Patina's front panel inside a host-provided window.
// The same pages as the standalone app's (crate::pages), without the
// keyboard. Everything a host format needs to show this panel is the
// `ParamHost` trait; the AU front end (src/au/cocoa.rs) implements it over
// its parameter atomics + AUEventListener notifications, and a future
// CLAP/VST3 editor can implement it over nice-plug's GuiContext without
// touching this file.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect};
use std::sync::Arc;

use crate::pages::Panel;
use crate::panel::{dress, rail_shapes, Plate, TOUCH_TXT};

pub use crate::pages::ParamHost;

/// Logical size of the editor window. The host cannot resize it, so it has to
/// fit on a laptop screen inside Logic's window chrome.
pub const EDITOR_WIDTH: u32 = 1300;
pub const EDITOR_HEIGHT: u32 = 720;

pub struct EditorState {
    panel: Panel,
    plate: Option<Plate>,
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

    /// The window goes: no knob stays in the hand.
    pub fn let_go(&mut self) {
        self.panel.let_go();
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
        // src/au/cocoa.rs).
    }
}
