// The others: who did what, in whose colour, and what didn't fit.

use super::paint::{Metal, View, BLUE};
use super::Page;
use crate::live::Change;
use eframe::egui::{self, Painter};

/// What the page remembers of them.
#[derive(Default)]
pub(super) struct Others {}

impl Page {
    /// Something was done, and the page has it: every `Change.at` counts in the text that is
    /// drawn now. The hand's own changes come here too.
    pub(super) fn others_did(&mut self, _changes: &[Change]) {}

    /// Over the notes and their names, under the words beside a note.
    pub(super) fn draw_others(&mut self, _painter: &Painter, _view: &View) {}

    /// Before Space and Cmd-Z, never while a note is in the hand. True: the key was for this.
    pub(super) fn others_keys(&mut self, _ui: &egui::Ui) -> bool {
        false
    }
}

/// A note's metal after somebody's change, and the colour of its halo.
pub(super) fn colors_of(_who: &str) -> (Metal, u32) {
    (BLUE, 0x9ADBFF)
}
