//! ClipCard and the grid it sits in, shared by the library and search.
use super::Cx;
use crate::{
    controls::{MenuItem, context_menu, menu, menu_divider, menu_heading, strip}, icons::{self, Icon}, ink::{self, Side, at, line, outline, pressable, spoken, state},
    model::Model, records::{Clip, Folder}, theme::{self, Theme, alpha}, thumbs::{Thumbs, cover},
};
use eframe::egui::{self, Color32, Context, DragAndDrop, Id, Popup, Pos2, Rect, Response, Role, Sense, Ui, epaint::RectShape, pos2, vec2};
use std::path::Path;

/// What a click on a card asks for, done after the grid is drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Open(i64), Favorite(i64), File { clip: i64, folder: i64 }, Unfile { clip: i64, folder: i64 } }

impl Act {
    pub fn run(self, model: &mut Model) {
        match self {
            Self::Open(id) => if let Some(clip) = model.clip(id).cloned() { model.open(clip) },
            Self::Favorite(id) => model.toggle_favorite(id),
            Self::File { clip, folder } => model.assign(clip, folder),
            Self::Unfile { clip, folder } => model.unassign(clip, folder),
        }
    }
}

/// The clip being dragged to a folder in the sidebar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Dragged(pub i64);

/// Columns at least 248 wide with 20 between them, and how tall a card is.
#[derive(Clone, Copy, Debug)]
pub struct Grid { pub columns: usize, pub card: egui::Vec2 }

impl Grid {
    pub const GAP: f32 = 20.0;
    pub fn new(width: f32) -> Self {
        let columns = (((width + Self::GAP) / (248.0 + Self::GAP)) as usize).max(1);
        let w = (width - Self::GAP * (columns - 1) as f32) / columns as f32;
        // Picture, strip and three lines of text, with SwiftUI's gaps between.
        Self { columns, card: vec2(w, (w * 9.0 / 16.0 + 91.4).ceil()) }
    }
    /// A row is as tall as its tallest card. One without a third line is shorter.
    pub fn row_height<'a>(&self, clips: impl IntoIterator<Item = &'a Clip>) -> f32 {
        if clips.into_iter().any(|c| !c.match_label.is_empty() || !c.card.moments.is_empty()) { self.card.y } else { self.card.y - 18.0 }
    }
}

/// A picture that fills its frame, or a quiet symbol when there is none.
pub fn thumbnail(ui: &Ui, thumbs: &mut Thumbs, rect: Rect, path: &Path, radius: f32) {
    let t = Theme::of(ui.ctx());
    let p = ui.painter();
    p.rect_filled(rect, radius, t.primary(0.055));
    match thumbs.get(ui.ctx(), path) {
        Some(texture) => {
            let uv = cover(texture.resolution_vec2(), rect);
            p.add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv));
        }
        None => icons::Icon::PlayBox.paint(p, rect.center(), 28.0, t.tertiary()),
    }
}

/// `current` is the folder this grid shows, when clips can be taken out of it.
pub fn card(ui: &mut Ui, thumbs: &mut Thumbs, rect: Rect, clip: &Clip, folders: &[Folder], current: Option<i64>) -> Option<Act> {
    let t = Theme::of(ui.ctx());
    let mut act = None;
    let r = ui.interact(rect, Id::unique(("card", clip.id)), Sense::click_and_drag());
    let r = state(r, Role::Button, &clip.spoken(), None, true);
    r.dnd_set_drag_payload(Dragged(clip.id));
    if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(rect.expand(24.0), None) }
    let picture = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() * 9.0 / 16.0));
    // The buttons on the picture sit on top of the card, so ask about the area.
    let over = ui.rect_contains_pointer(rect) && !ui.ctx().any_popup_open() && DragAndDrop::payload::<Dragged>(ui.ctx()).is_none();

    pressable(ui, &r, 0.98, |ui, down| {
        ui.set_opacity(if r.dragged() { 0.4 } else { 1.0 - 0.15 * down });
        thumbnail(ui, thumbs, picture, &clip.thumbnail, 14.0);
        let p = ui.painter();
        outline(p, picture, 14.0, if over { t.primary(0.35) } else { t.hairline() });
        let small = theme::CAPTION.weight(500.0);
        let time = Rect::from_min_max(picture.max - vec2(20.0 + ink::width(p, &clip.card.duration, small), 24.0), picture.max - vec2(8.0, 8.0));
        p.rect_filled(time, 5.0, alpha(Color32::BLACK, 0.74));
        line(p, Side::Left, time.left() + 6.0, time.center().y, 80.0, &clip.card.duration, small, Color32::WHITE);
        let bars = at(picture.left_bottom(), 2.0, 10.0, rect.width() - 4.0, 20.0);
        strip(p, bars, 3.0, 3.0, &clip.moments, clip.duration);
        let (x, w, y) = (bars.left(), bars.width(), bars.bottom() + 10.0);
        line(p, Side::Left, x, y + 8.0, w, &clip.card.title, theme::HEADLINE, t.text());
        line(p, Side::Left, x, y + 26.2, w, &clip.card.subtitle, theme::CALLOUT, t.secondary());
        if !clip.match_label.is_empty() {
            icons::SEARCH.paint(p, pos2(x + 6.0, y + 43.6), 13.0, t.secondary());
            line(p, Side::Left, x + 18.0, y + 43.6, w - 18.0, &clip.match_label, theme::CALLOUT, t.secondary());
        } else {
            line(p, Side::Left, x, y + 43.6, w, &clip.card.moments, theme::CALLOUT, t.secondary());
        }
    });
    if r.clicked() { act = Some(Act::Open(clip.id)) }
    let r = if over && ui.rect_contains_pointer(at(picture.left_bottom(), 0.0, 30.0, rect.width(), 28.0)) { ink::help(r, &clip.filename) } else { r };

    // A favourite keeps its star when the pointer leaves.
    let star = at(picture.right_top(), -38.0, 8.0, 30.0, 30.0);
    let (icon, tint, tip) = favorite_look(clip.favorite, Color32::WHITE);
    let b = badge(ui, star, icon, tint, ("star", clip.id), &format!("Favorite {}", clip.card.title), Some(clip.favorite), over || clip.favorite);
    if ink::help(b, tip).clicked() { act = Some(Act::Favorite(clip.id)) }

    let file = star.translate(vec2(-36.0, 0.0));
    let b = badge(ui, file, icons::ADD_TO_FOLDER, Color32::WHITE, ("file", clip.id), &format!("Organize {} into a folder", clip.card.title), None, over);
    let picked = menu(&b, "Add to folder", |ui| folder_actions(ui, clip.id, folders, current));
    act = act.or(picked.and_then(|m| m.inner));
    ink::help(b, "Add to folder");

    let picked = context_menu(&r, "Clip actions", |ui| {
        let star = MenuItem::new(tip).icon(if clip.favorite { Icon::StarSlash } else { icons::STAR }).show(ui).clicked().then_some(Act::Favorite(clip.id));
        menu_divider(ui);
        star.or(folder_actions(ui, clip.id, folders, current))
    });
    act.or(picked.and_then(|m| m.inner))
}

pub fn favorite_look(on: bool, off: Color32) -> (icons::Icon, Color32, &'static str) {
    if on { (icons::STAR_FILL, Theme::GOLD, "Remove from Favorites") } else { (icons::STAR, off, "Add to Favorites") }
}

#[allow(clippy::too_many_arguments)]
fn badge(ui: &Ui, rect: Rect, icon: icons::Icon, tint: Color32, id: (&str, i64), name: &str, on: Option<bool>, shown: bool) -> Response {
    let r = state(ui.interact(rect, Id::unique(id), Sense::click()), Role::Button, name, on, true);
    if shown || r.has_focus() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r)) {
        ui.painter().circle_filled(rect.center(), 15.0, alpha(Color32::BLACK, 0.74));
        let dim = if r.is_pointer_button_down_on() { 0.6 } else { 1.0 };
        icon.paint(ui.painter(), rect.center(), 15.0, tint.gamma_multiply(dim));
    }
    r
}

fn folder_actions(ui: &mut Ui, clip: i64, folders: &[Folder], current: Option<i64>) -> Option<Act> {
    let t = Theme::of(ui.ctx());
    let mut act = None;
    let mut choices = folders.iter().filter(|f| f.accepts_clips() && Some(f.id) != current).peekable();
    if choices.peek().is_none() {
        MenuItem::new("Create a folder first").enabled(false).show(ui);
    } else {
        menu_heading(ui, "Add to folder");
        for f in choices {
            if MenuItem::new(&f.name).icon(icons::folder(&f.icon)).tint(t.folder(&f.color)).show(ui).clicked() { act = Some(Act::File { clip, folder: f.id }) }
        }
    }
    if let Some(folder) = current {
        menu_divider(ui);
        if MenuItem::new("Remove from this folder").danger().show(ui).clicked() { act = Some(Act::Unfile { clip, folder }) }
    }
    act
}

/// The picture that follows the pointer while a clip is dragged.
pub fn drag_preview(ctx: &Context, cx: &mut Cx) {
    let (Some(clip), Some(at)) = (DragAndDrop::payload::<Dragged>(ctx), ctx.pointer_interact_pos()) else { return };
    let Some(clip) = cx.model.clip(clip.0) else { return };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    egui::Area::new(Id::unique("dragged-clip")).order(egui::Order::Tooltip).interactable(false).fixed_pos(at + vec2(12.0, 12.0)).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(160.0, 90.0), Sense::hover());
        thumbnail(ui, cx.thumbs, rect, &clip.thumbnail, 10.0);
        outline(ui.painter(), rect, 10.0, Theme::of(ctx).primary(0.35));
    });
}

/// The page title with a quiet detail before `right`. Every page starts so.
pub fn title(ui: &Ui, o: Pos2, right: f32, text: &str, detail: Option<&str>) {
    let t = Theme::of(ui.ctx());
    let quiet = detail.map_or(right, |d| {
        let r = line(ui.painter(), Side::Right, right, o.y + 21.0, 200.0, d, theme::CALLOUT, t.secondary());
        spoken(ui, r, Role::Label, d);
        r.left() - 16.0
    });
    let r = ink::wide(ui.painter(), o.x, o.y + 16.0, quiet - o.x, text, theme::heading::LARGE, t.text(), 1);
    spoken(ui, r, Role::Heading, text);
}
