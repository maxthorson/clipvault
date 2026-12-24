//! FolderEditor: one sheet for making and changing a folder. OWNER: the pages
//! side. The sidebar opens it with [`State::new_folder`] and [`State::edit`].
use super::Cx;
use crate::{
    controls::{Button, Kind, field, sheet, submitted}, icons, ink::{self, Side, at, line, outline, state}, records::Folder,
    theme::{self, FOLDER_COLORS, Theme, alpha},
};
use eframe::egui::{Color32, Context, Id, Key, Role, Sense, Stroke, Ui, vec2};

#[derive(Default)]
pub struct State { open: Option<Draft> }
struct Draft { folder: Option<Folder>, name: String, icon: String, color: String, fresh: bool }

impl State {
    pub fn new_folder(&mut self) {
        self.open = Some(Draft { folder: None, name: String::new(), icon: "folder".into(), color: String::new(), fresh: true })
    }
    pub fn edit(&mut self, folder: &Folder) {
        let (name, icon, color) = (folder.name.clone(), folder.icon.clone(), folder.color.clone());
        self.open = Some(Draft { folder: Some(folder.clone()), name, icon, color, fresh: true })
    }
    pub fn is_open(&self) -> bool { self.open.is_some() }
}

pub fn show(ctx: &Context, cx: &mut Cx, state: &mut State) {
    let Some(draft) = &mut state.open else { return };
    let (end, escape) = sheet(ctx, Id::unique("folder-editor"), 420.0, 24, |ui| content(ui, draft));
    match end {
        Some(true) => {
            let name = draft.name.trim();
            match &draft.folder {
                Some(folder) => cx.model.update_folder(folder, Some(name), &draft.icon, &draft.color),
                None => cx.model.create_folder(name, &draft.icon, &draft.color),
            }
            state.open = None;
        }
        Some(false) => state.open = None,
        None if escape => state.open = None,
        None => {}
    }
}

/// `Some(true)` to save, `Some(false)` to cancel.
fn content(ui: &mut Ui, draft: &mut Draft) -> Option<bool> {
    let t = Theme::of(ui.ctx());
    let tint = t.folder(&draft.color);
    let new = draft.folder.is_none();
    let id = Id::unique("folder-name");
    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
    let width = ui.available_width();

    let (head, _) = ui.allocate_exact_size(vec2(width, 57.0), Sense::hover());
    let tile = at(head.min, 0.0, 0.5, 56.0, 56.0);
    ui.painter().rect_filled(tile, 14.0, alpha(tint, 0.16));
    icons::folder(&draft.icon).paint(ui.painter(), tile.center(), 38.0, tint);
    let title = if new { "New folder" } else { "Edit folder" };
    let r = line(ui.painter(), Side::Left, head.left() + 70.0, head.top() + 8.0, 200.0, title, theme::HEADLINE, t.text());
    ink::spoken(ui, r, Role::Heading, title);
    let mut place = ui.new_child(eframe::egui::UiBuilder::new().id_salt("name").max_rect(at(head.min, 70.0, 23.0, width - 70.0, 34.0)));
    let name = field(&mut place, id, width - 70.0, "Folder name", &mut draft.name, None);
    if std::mem::take(&mut draft.fresh) { name.request_focus() }
    let entered = submitted(ui, &name) || (ui.memory(|m| m.focused()).is_none() && ui.input(|i| i.key_pressed(Key::Enter)));

    ui.add_space(20.0);
    ink::label(ui, "Color", theme::CALLOUT_MEDIUM, t.text());
    ui.add_space(9.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let each = width / FOLDER_COLORS.len() as f32;
    for (i, (value, name)) in FOLDER_COLORS.iter().enumerate() {
        let cell = at(row.min, i as f32 * each, 0.0, each, 30.0);
        let chosen = draft.color == *value;
        let r = state(ui.interact(cell, id.with(("color", i)), Sense::click()), Role::RadioButton, name, Some(chosen), true);
        let p = ui.painter();
        p.circle_filled(cell.center(), 11.0, t.folder(value));
        if value.is_empty() { line(p, Side::Center, cell.center().x, cell.center().y, 20.0, "A", theme::CAPTION.weight(700.0), alpha(Color32::BLACK, 0.7)); }
        if chosen { p.circle_stroke(cell.center(), 14.0, Stroke::new(2.0, t.text())); }
        if r.clicked() { draft.color = (*value).into() }
        ink::help(r, if value.is_empty() { "Follows the app's accent" } else { name });
    }

    ui.add_space(20.0);
    ink::label(ui, "Icon", theme::CALLOUT_MEDIUM, t.text());
    ui.add_space(9.0);
    let (grid, _) = ui.allocate_exact_size(vec2(width, 4.0 * 36.0 + 3.0 * 6.0), Sense::hover());
    let w = (width - 7.0 * 6.0) / 8.0;
    for (i, (value, icon)) in icons::FOLDER_ICONS.iter().enumerate() {
        let cell = at(grid.min, (i % 8) as f32 * (w + 6.0), (i / 8) as f32 * 42.0, w, 36.0);
        let chosen = draft.icon == *value;
        let r = state(ui.interact(cell, id.with(("icon", i)), Sense::click()), Role::RadioButton, &value.replace('.', " "), Some(chosen), true);
        ui.painter().rect_filled(cell, 8.0, if chosen { alpha(tint, 0.2) } else if r.hovered() { t.primary(0.09) } else { t.subtle() });
        if chosen && t.contrast { outline(ui.painter(), cell, 8.0, t.text()) }
        icon.paint(ui.painter(), cell.center(), if matches!(icon, icons::Icon::Glyph(..)) { 21.0 } else { 18.0 }, if chosen { tint } else { t.secondary() });
        if r.clicked() { draft.icon = (*value).into() }
    }

    ui.add_space(20.0);
    let ready = !draft.name.trim().is_empty();
    let save = Button::new(if new { "Create folder" } else { "Save" }, Kind::Primary).enabled(ready);
    let cancel = Button::new("Cancel", Kind::Secondary);
    let (foot, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let (a, b) = (save.width(ui.painter()), cancel.width(ui.painter()));
    let cancelled = cancel.at(ui, at(foot.right_top(), -a - 10.0 - b, 0.0, b, 32.0)).clicked();
    let saved = save.at(ui, at(foot.right_top(), -a, 0.0, a, 32.0)).clicked();
    if ready && (saved || entered) { Some(true) } else if cancelled { Some(false) } else { None }
}
