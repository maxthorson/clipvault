//! Logs.swift: what went wrong and what to do about it. OWNER: the pages side.
//!
//! This is a stand-in that lists the messages. `Model::load_logs` fetches older
//! ones, `clear_logs` empties the list, and `perform` runs an entry's action.
use super::{Cx, note, stacked_page};
use crate::controls::page_header;
use eframe::egui::Ui;

#[derive(Default)]
pub struct State {}

pub fn show(ui: &mut Ui, cx: &mut Cx, _state: &mut State) {
    stacked_page(ui, "logs", |ui| {
        page_header(ui, "Logs", None);
        for entry in cx.model.logs.iter().take(50) { note(ui, &entry.message) }
    });
}
