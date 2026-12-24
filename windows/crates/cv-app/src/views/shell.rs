//! ContentView: the bar over the page, the sidebar and whatever page is open.
use super::{Cx, sidebar};
use crate::{app::Pages, controls::IconButton, icons, ink::{Side, line, spoken}, model::{Destination, Model}, motion::travel, settings::SIDEBAR, theme::{self, Theme}};
use eframe::egui::{CursorIcon, Id, Rect, Role, Sense, Ui, UiBuilder, pos2, vec2};

/// The height of the bar. On the Mac it is the window's title bar. Here the
/// system draws that above it, which keeps snapping and the window menu.
pub const BAR: f32 = 38.0;

pub fn title(model: &Model) -> &str {
    match model.destination {
        Destination::Library => "All clips",
        Destination::Folder(id) => model.folder_name(id),
        Destination::Search => "Search",
        Destination::Jobs => "Activity",
        Destination::Settings => "Settings",
        Destination::Logs => "Logs",
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, pages: &mut Pages) {
    let t = Theme::of(ui.ctx());
    let all = ui.ctx().content_rect();
    ui.set_clip_rect(all);
    if cx.model.selected_clip.is_none() { pages.clip.leave(ui.ctx()) }
    if pages.clip.is_full_screen() { return super::clip::full_screen(ui, cx, &mut pages.clip, all) }
    ui.painter().rect_filled(all, 0.0, t.page());

    let full = cx.model.settings.sidebar_width;
    let open = travel(ui.ctx(), Id::unique("sidebar"), cx.model.settings.sidebar_open as u8 as f32, 0.35);
    let edge = (all.left() + full * open).round();
    let column = Rect::from_min_max(all.min, pos2(edge, all.bottom()));
    if open > 0.001 {
        ui.painter().rect_filled(column, 0.0, t.raised());
        // It slides out under the window's edge and keeps its width.
        let side = Rect::from_min_max(pos2(edge - full, all.top() + BAR), pos2(edge, all.bottom()));
        ui.scope_builder(UiBuilder::new().id_salt("sidebar").max_rect(side), |ui| {
            ui.set_clip_rect(side.intersect(column));
            sidebar::show(ui, cx, &mut pages.sidebar, &mut pages.scan, &mut pages.folder_editor, side)
        });
        ui.painter().rect_filled(Rect::from_min_max(pos2(edge - 1.0, all.top()), column.max), 0.0, t.hairline());
    }
    bar(ui, cx.model, Rect::from_min_size(all.min, vec2(all.width(), BAR)), edge);

    let main = Rect::from_min_max(pos2(edge, all.top() + BAR), all.max);
    ui.scope_builder(UiBuilder::new().id_salt("page").max_rect(main), |ui| {
        ui.set_clip_rect(main);
        // The page keeps its place while a clip covers it.
        if cx.model.selected_clip.is_some() { super::clip::show(ui, cx, &mut pages.clip) } else { pages.show(ui, cx) }
    });
    if open > 0.999 { resizer(ui, cx.model, edge, all) }
}

fn bar(ui: &mut Ui, model: &mut Model, rect: Rect, edge: f32) {
    let t = Theme::of(ui.ctx());
    let y = rect.center().y;
    let square = |x: f32| Rect::from_center_size(pos2(x, y), vec2(28.0, 26.0));
    let shown = model.settings.sidebar_open;
    if IconButton::new(icons::SIDEBAR, if shown { "Hide sidebar" } else { "Show sidebar" }).size(17.0).color(t.secondary()).at(ui, square(rect.left() + 26.0)).clicked() {
        model.settings.sidebar_open = !shown;
        model.settings.save();
    }
    let x = (edge + 20.0).max(rect.left() + 56.0);
    let r = line(ui.painter(), Side::Left, x, y, rect.right() - x - 100.0, title(model), theme::HEADLINE, t.text());
    spoken(ui, r, Role::Label, title(model));
    if model.selected_clip.is_none() && matches!(model.destination, Destination::Library | Destination::Folder(_)) {
        if IconButton::new(icons::SEARCH, "Search").help("Search (Ctrl+F)").size(16.0).color(t.secondary()).at(ui, square(rect.right() - 26.0)).clicked() { model.go(Destination::Search) }
        if IconButton::new(icons::REFRESH, "Refresh").size(16.0).color(t.secondary()).at(ui, square(rect.right() - 58.0)).clicked() { model.refresh() }
    }
}

/// The sidebar's edge. A double click brings back the usual width.
fn resizer(ui: &Ui, model: &mut Model, edge: f32, all: Rect) {
    let grip = Rect::from_min_max(pos2(edge - 3.0, all.top() + BAR), pos2(edge + 3.0, all.bottom()));
    let r = ui.interact(grip, Id::unique("sidebar-edge"), Sense::CLICK | Sense::DRAG).on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
    if let Some(at) = r.interact_pointer_pos() && r.dragged() { model.settings.sidebar_width = (at.x - all.left()).round().clamp(SIDEBAR[0], SIDEBAR[2]) }
    if r.double_clicked() { model.settings.sidebar_width = SIDEBAR[1] }
    if r.drag_stopped() || r.double_clicked() { model.settings.save() }
}
