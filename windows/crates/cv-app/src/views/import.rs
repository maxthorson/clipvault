//! Importing clips by hand. OWNER: the pages side.
//!
//! The button in the library's header, and when it can be used. The model
//! opens the file dialog and starts the scan (`Model::scan_selected`). Whatever
//! import grows into, such as a review step, belongs in this file.
use crate::{controls::{Button, Kind}, icons, model::Model};
use eframe::egui::{Pos2, Rect, Ui, pos2, vec2};

pub fn allowed(model: &Model) -> bool { !model.is_game_running && !model.is_indexing }

/// Draws the button with its top right corner at `end`. Returns its left edge.
pub fn button(ui: &mut Ui, model: &mut Model, end: Pos2) -> f32 {
    let button = Button::new("Import clips", Kind::Primary).icon(icons::PLUS).enabled(allowed(model)).help("Choose clips to scan (Ctrl+O)");
    let w = button.width(ui.painter());
    let left = end.x - w;
    if button.at(ui, Rect::from_min_size(pos2(left, end.y), vec2(w, 32.0))).clicked() { model.scan_selected() }
    left
}
