//! Activity.swift: what the engine did with each clip. OWNER: the pages side.
//!
//! This is a stand-in that lists the clips. Read `Model::jobs`, group them with
//! `Job::group`, and use `Model::load_activity`, `retry` and `perform`.
use super::{Cx, note, stacked_page};
use crate::{controls::page_header, ink::plural};
use eframe::egui::Ui;

#[derive(Default)]
pub struct State {}

pub fn show(ui: &mut Ui, cx: &mut Cx, _state: &mut State) {
    stacked_page(ui, "activity", |ui| {
        page_header(ui, "Activity", Some(&plural(cx.model.jobs.len(), "clip", "clips")));
        for job in cx.model.jobs.iter().take(50) { note(ui, &job.filename) }
    });
}
