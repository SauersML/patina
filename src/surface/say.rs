// Say what you want of a place, in words: a flag there, for everybody to see.

use super::paint::View;
use super::Page;
use eframe::egui::{self, Painter};

/// What is being typed.
#[derive(Default)]
pub(super) struct Say {}

impl Page {
    /// Before all other keys, never while a note is in the hand. True: somebody is typing,
    /// and every key is for this.
    pub(super) fn say_keys(&mut self, _ui: &egui::Ui, _view: &View) -> bool {
        false
    }

    /// Last of all: the line that is being typed, and the wishes that stand in the song.
    pub(super) fn draw_say(&mut self, _painter: &Painter, _view: &View) {}
}
