//! "Finish setup" at the top of Settings, until there is a clips folder and the
//! required models are there. The model opens Settings by itself then.
use super::settings::{GAP, labeled, row};
use crate::{controls::{Button, Kind}, icons, ink::Side, model::Model, theme::{self, Theme}};
use eframe::egui::{Pos2, Ui, vec2};

pub const TITLE: &str = "Finish setup";
pub const SUBTITLE: &str = "Two local steps make Clipvault ready to index clips from any recorder.";

pub fn show(ui: &mut Ui, model: &mut Model, o: Pos2, width: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let (folder, ready) = (!model.clips_folder.is_empty(), model.required_models_ready());
    let step = theme::BODY.line_height();
    let first = if folder { (icons::CHECK_CIRCLE, "Clips folder selected") } else { (icons::ONE, "Choose a clips folder") };
    labeled(ui, o, width, first.0, first.1, theme::BODY, (t.text(), t.text()));
    let second = if ready { (icons::CHECK_CIRCLE, "Required local models are ready", t.text()) } else { (icons::TWO, "Download the required local models", t.secondary()) };
    labeled(ui, o + vec2(0.0, step + GAP), width, second.0, second.1, theme::BODY, (second.2, second.2));

    let y = 2.0 * (step + GAP);
    // The next step is the bright one.
    let look = |next: bool| if next { Kind::Primary } else { Kind::Secondary };
    let steps = [Button::new("Choose folder…", look(!folder)), Button::new("Download required models", look(folder)).enabled(!model.is_downloading_models && !ready)];
    match row(ui, o + vec2(0.0, y), Side::Left, 8.0, &steps) { Some(0) => model.choose_clips_folder(), Some(_) => model.download_models(), None => {} }
    let test = Button::new("Index a test clip…", Kind::Secondary).enabled(ready && !model.is_indexing);
    if row(ui, o + vec2(width, y), Side::Right, 8.0, &[test]).is_some() { model.scan_selected() }
    y + 32.0
}
