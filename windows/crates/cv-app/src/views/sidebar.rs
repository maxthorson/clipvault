//! VaultSidebar: the logo, the places to go, folders and the scan button.
use super::{Cx, cards::Dragged, folder_editor, scan};
use crate::{
    controls::{Answer, Button, IconButton, Kind, MenuItem, Size, confirm, context_menu, link, menu_divider, submenu}, icons::{self, Icon},
    ink::{self, Side, at, line, outline, plural, spoken, state}, mark::Logo, model::{Destination, Model}, motion::{PRESS, spring},
    records::Folder, theme::{self, FOLDER_COLORS, Theme, alpha},
};
use eframe::egui::{self, Color32, DragAndDrop, Id, Pos2, Rect, Response, Role, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};

#[derive(Default)]
pub struct State { pub logo: Logo, deleting: Option<Folder> }

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, scan: &mut scan::State, editor: &mut folder_editor::State, side: Rect) {
    let t = Theme::of(ui.ctx());
    let o = side.min;
    state.logo.show(ui, at(o, 16.0, 18.0, 34.0, 34.0), cx.model.is_indexing);
    let r = ink::wide(ui.painter(), o.x + 60.0, o.y + 35.0, side.width() - 70.0, "Clipvault", theme::heading::TITLE3, t.text(), 1);
    spoken(ui, r, Role::Label, "Clipvault");

    let foot = side.bottom() - scan::height(ui, cx.model, side.width());
    let list = Rect::from_min_max(pos2(o.x, o.y + 72.0), pos2(side.right(), foot));
    let mut inner = ui.new_child(UiBuilder::new().id_salt("places").max_rect(list));
    inner.set_clip_rect(list.intersect(ui.clip_rect()));
    ScrollArea::vertical().auto_shrink(false).show(&mut inner, |ui| places(ui, cx, state, editor, side.width()));
    scan::show(ui, cx, scan, Rect::from_min_max(pos2(o.x, foot), side.max));
}

/// The confirmation, drawn over the whole window.
pub fn sheets(ctx: &egui::Context, cx: &mut Cx, state: &mut State) {
    let Some(folder) = &state.deleting else { return };
    let answer = confirm(ctx, &format!("Delete {}?", folder.name), "Clips and source files will remain in your library.", "Delete folder");
    if answer == Some(Answer::Confirm) { cx.model.delete_folder(folder.id) }
    if answer.is_some() { state.deleting = None }
}

fn places(ui: &mut Ui, cx: &mut Cx, state: &mut State, editor: &mut folder_editor::State, width: f32) {
    let t = Theme::of(ui.ctx());
    let model = &mut *cx.model;
    // Counted from the top of the sidebar, so the numbers match the design.
    let o = ui.max_rect().min - vec2(0.0, 72.0);
    let row = |y: f32, h: f32| at(o, 10.0, y - h / 2.0, width - 20.0, h);
    let mut go = None;
    let mut y = 100.5;
    for (to, name, icon) in [
        (Destination::Library, "All clips", Icon::Stack), (Destination::Search, "Search", icons::SEARCH), (Destination::Jobs, "Activity", icons::ACTIVITY),
    ] {
        if place(ui, model, row(y, 36.0), to, name, icon, t.text(), None).clicked() { go = Some(to) }
        y += 38.4;
    }

    header(ui, o, 219.5, "Folders");
    let plus = at(o, width - 24.0, 208.5, 22.0, 22.0);
    if IconButton::new(icons::PLUS, "New folder").size(13.5).color(t.secondary()).at(ui, plus).clicked() { editor.new_folder() }

    y = 246.0;
    let folders = std::mem::take(&mut model.folders);
    let mut change = None;
    let mut rows = |ui: &mut Ui, model: &Model, y: &mut f32, group: &str| for f in folders.iter().filter(|f| f.group == group) {
        let r = place(ui, model, row(*y, 28.0), Destination::Folder(f.id), &f.name, icons::folder(&f.icon), t.folder(&f.color), Some(f.clip_count));
        change = change.take().or(folder_row(ui, r, f));
        *y += 32.0;
    };
    rows(ui, model, &mut y, "mine");

    let auto = Button::new("Auto-create folders", Kind::Secondary).icon(Icon::Group).size(Size::Small).enabled(!model.is_generating_folders)
        .help("Makes a folder for each game and for your best moments. They fill themselves as clips are indexed.");
    if auto.at(ui, at(o, 16.0, y - 8.5, width - 32.0, 26.0)).clicked() { model.generate_folders() }
    if !model.folder_notice.is_empty() {
        let undo = !model.created_folders.is_empty();
        let max = width - 36.0 - if undo { 34.0 } else { 0.0 };
        let r = ink::paragraph(ui.painter(), Side::Left, o.x + 18.0, o.y + y + 22.5, max, 4, &model.folder_notice, theme::CAPTION, t.secondary());
        spoken(ui, r, Role::Label, &model.folder_notice);
        if undo && link(ui, Side::Right, o.x + width - 18.0, r.top() + 6.0, "Undo", theme::CAPTION.weight(600.0)).clicked() { model.undo_generated_folders() }
        y += 5.0 + r.height();
    }
    y += 49.0;

    for (group, name) in [("games", "Games"), ("moments", "Moments")] {
        if !folders.iter().any(|f| f.group == group) { continue }
        let mut open = if group == "games" { model.settings.show_games } else { model.settings.show_moments };
        if section(ui, o, y, width, name, open).clicked() {
            open = !open;
            *(if group == "games" { &mut model.settings.show_games } else { &mut model.settings.show_moments }) = open;
            model.settings.save();
        }
        y += 26.0;
        if open { rows(ui, model, &mut y, group) }
        y += 6.4;
    }
    y += 8.2;

    for (to, name, icon) in [(Destination::Settings, "Settings", icons::SETTINGS), (Destination::Logs, "Logs", icons::LOGS)] {
        let area = row(y, 34.0);
        if place(ui, model, area, to, name, icon, t.text(), None).clicked() { go = Some(to) }
        if to == Destination::Logs && model.new_problems > 0 {
            let text = model.new_problems.to_string();
            let kind = theme::CAPTION.weight(600.0);
            let w = ink::width(ui.painter(), &text, kind) + 14.0;
            let badge = Rect::from_min_size(pos2(area.right() - 6.0 - w, area.center().y - 7.0), vec2(w, 14.0));
            ui.painter().rect_filled(badge, 7.0, alpha(t.warning(), 0.3));
            line(ui.painter(), Side::Center, badge.center().x, badge.center().y, w, &text, kind, t.text());
            spoken(ui, badge, Role::Label, &format!("{text} new problems"));
        }
        y += 37.0;
    }
    ui.set_min_size(vec2(width, y - 72.0));

    model.folders = folders;
    match change {
        Some(Change::Go(id)) => go = Some(Destination::Folder(id)),
        Some(Change::Edit(f)) => editor.edit(&f),
        Some(Change::Color(f, color)) => model.update_folder(&f, None, &f.icon, color),
        Some(Change::Delete(f)) => state.deleting = Some(f),
        Some(Change::Take(clip, f)) => if f.is_favorites() {
            if model.clip(clip).is_some_and(|c| !c.favorite) { model.toggle_favorite(clip) }
        } else { model.assign(clip, f.id) },
        None => {}
    }
    if let Some(to) = go { model.go(to) }
}

enum Change { Go(i64), Edit(Folder), Color(Folder, &'static str), Delete(Folder), Take(i64, Folder) }

/// FolderRow's menu, and what happens when a clip is dropped on it.
fn folder_row(ui: &mut Ui, r: Response, f: &Folder) -> Option<Change> {
    let t = Theme::of(ui.ctx());
    // Folders that fill themselves take no clips by hand.
    let takes = f.accepts_clips() || f.is_favorites();
    if let Some(clip) = DragAndDrop::payload::<Dragged>(ui.ctx()) && r.contains_pointer() {
        if takes {
            ui.painter().rect_filled(r.rect, 8.0, alpha(t.accent(), 0.16));
            outline(ui.painter(), r.rect, 8.0, t.accent());
            if ui.input(|i| i.pointer.any_released()) { return Some(Change::Take(clip.0, f.clone())) }
        } else { ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed) }
        return None;
    }
    if r.clicked() { return Some(Change::Go(f.id)) }
    let mut change = None;
    context_menu(&r, "Folder actions", |ui| {
        if MenuItem::new("Edit folder…").icon(icons::EDIT).show(ui).clicked() { change = Some(Change::Edit(f.clone())) }
        submenu(ui, "Color", icons::PALETTE, |ui| for (id, name) in FOLDER_COLORS {
            let item = MenuItem::new(name);
            let item = if f.color == id { item.icon(icons::CHECK) } else { item };
            if item.show(ui).clicked() { change = Some(Change::Color(f.clone(), id)) }
        });
        if !f.is_favorites() {
            menu_divider(ui);
            if MenuItem::new("Delete folder…").icon(icons::TRASH).danger().show(ui).clicked() { change = Some(Change::Delete(f.clone())) }
        }
    });
    ink::help(r, &if f.kind == "auto" { format!("{} fills itself as clips are indexed", f.name) } else { f.name.clone() });
    change
}

fn header(ui: &Ui, o: Pos2, y: f32, name: &str) {
    let r = line(ui.painter(), Side::Left, o.x + 14.0, o.y + y, 150.0, name, theme::SECTION, Theme::of(ui.ctx()).secondary());
    spoken(ui, r, Role::Heading, name);
}

/// A section that folds away. macOS shows its arrow only under the pointer.
fn section(ui: &Ui, o: Pos2, y: f32, width: f32, name: &str, open: bool) -> Response {
    let t = Theme::of(ui.ctx());
    let r = ui.interact(at(o, 10.0, y - 10.0, width - 20.0, 20.0), Id::unique(("section", name)), Sense::click());
    let r = state(r, Role::Button, name, Some(open), true);
    line(ui.painter(), Side::Left, o.x + 14.0, o.y + y, 150.0, name, theme::SECTION, t.secondary());
    if r.hovered() || r.has_focus() || !open {
        let icon = if open { icons::DOWN } else { icons::FORWARD };
        icon.paint(ui.painter(), pos2(r.rect.right() - 10.0, r.rect.center().y), 10.0, t.secondary());
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn place(ui: &mut Ui, model: &Model, rect: Rect, to: Destination, name: &str, icon: Icon, tint: Color32, count: Option<usize>) -> Response {
    let t = Theme::of(ui.ctx());
    let chosen = model.destination == to;
    let spoken = count.map_or(name.to_owned(), |n| format!("{name}, {}", plural(n, "clip", "clips")));
    let r = state(ui.interact(rect, Id::unique(("place", to)), Sense::click()), Role::Button, &spoken, Some(chosen), true);
    if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(rect, None) }
    let hover = spring(ui.ctx(), r.id.with("hover"), (r.hovered() && !chosen) as u8 as f32, PRESS);
    let (p, y) = (ui.painter(), rect.center().y);
    // The selection moves at once, so it never seems to be in two places.
    p.rect_filled(rect, 8.0, t.primary(if chosen { 0.10 } else { 0.05 * hover }));
    if chosen && t.contrast { outline(p, rect, 8.0, t.primary(0.6)) }
    // Phosphor leaves more room around its shapes than SF Symbols do.
    icon.paint(p, pos2(rect.left() + 18.8, y), if matches!(icon, Icon::Glyph(..)) { 17.5 } else { 15.0 }, tint);
    let mut room = rect.width() - 42.0;
    if let Some(n) = count { room -= ink::number(p, Side::Right, rect.right() - 6.0, y, &n.to_string(), theme::CAPTION, t.secondary()).width() + 6.0 }
    line(p, Side::Left, rect.left() + 36.0, y, room, name, theme::BODY_MEDIUM, t.text());
    r
}
