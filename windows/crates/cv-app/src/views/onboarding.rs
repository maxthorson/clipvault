//! "Finish setup" at the top of Settings. OWNER: the pages side.
//!
//! `Model::setup_needs_attention` decides when it shows, and the model opens
//! Settings by itself. This is a stand-in with both steps as plain buttons.
use super::{Cx, note};
use crate::controls::{Button, Kind};
use eframe::egui::Ui;

pub fn show(ui: &mut Ui, cx: &mut Cx) {
    note(ui, "Two local steps make Clipvault ready to index clips from any recorder.");
    if Button::new("Choose folder…", Kind::Primary).show(ui).clicked() { cx.model.choose_clips_folder() }
    if !cx.model.required_models_ready() {
        if Button::new("Download models", Kind::Secondary).enabled(!cx.model.is_downloading_models).show(ui).clicked() { cx.model.download_models() }
        if !cx.model.model_download_status.is_empty() { note(ui, &cx.model.model_download_status) }
    }
}
