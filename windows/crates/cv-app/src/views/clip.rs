//! ClipDetailView: one clip's page. OWNER: the clip side, with `cv-player`.
//!
//! This is a stand-in that shows what the engine knows and leads back. The
//! finished page adds the player, its keys, the moments and the transcript.
//! `cv-player` should give it a texture for each frame and take play, pause,
//! seek and volume. It must not know about [`crate::model::Model`]. Ask
//! `Model::playback` for the file, `Model::export` and `Model::reveal` for the
//! header's buttons. `Clip::match_start` is where a search result begins.
use super::{Cx, cards, note, shell, stacked_page};
use crate::{controls::{Button, Kind, page_header, strip}, icons};
use eframe::egui::{Key, Modifiers, Sense, Ui, vec2};

#[derive(Default)]
pub struct State {}

pub fn show(ui: &mut Ui, cx: &mut Cx, _state: &mut State) {
    let Some(clip) = cx.model.selected_clip.clone() else { return };
    let back = shell::title(cx.model).to_owned();
    stacked_page(ui, "clip", |ui| {
        let r = Button::new(&back, Kind::Secondary).icon(icons::BACK).help(&format!("Back to {back} (Esc)")).show(ui);
        let escape = ui.memory(|m| m.top_modal_layer()).is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if r.clicked() || escape { cx.model.selected_clip = None }
        page_header(ui, &clip.card.title, Some(&clip.card.duration));
        let width = ui.available_width().min(960.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
        cards::thumbnail(ui, cx.thumbs, rect, &clip.thumbnail, 14.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
        strip(ui.painter(), rect, 5.0, 5.0, &clip.moments, clip.duration);
        note(ui, &clip.card.subtitle);
        if !clip.card.moments.is_empty() { note(ui, &clip.card.moments) }
    });
}
