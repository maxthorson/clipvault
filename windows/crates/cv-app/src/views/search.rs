//! SearchView: one field, and the clips that match it.
use super::{Cx, EDGE, SCROLL_BAR, cards::{self, Grid, card}};
use crate::{
    controls::{self, Button, IconButton, Kind, submitted, text_edit}, icons, ink::{self, Side, line, outline, plural, spoken}, theme::{self, Theme},
};
use eframe::egui::{Id, Rect, Role, ScrollArea, Ui, pos2, vec2};

const PROMPT: &str = "Try “my kills”, “Forza” or “first place”";

/// Set `focus` to put the cursor in the field.
#[derive(Default)]
pub struct State { pub focus: bool }

pub fn field_id() -> Id { Id::unique("search-field") }

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    if std::mem::take(&mut state.focus) { ui.memory_mut(|m| m.request_focus(field_id())) }
    ScrollArea::vertical().id_salt("search").auto_shrink(false).show_viewport(ui, |ui, view| content(ui, cx, view));
}

fn content(ui: &mut Ui, cx: &mut Cx, view: Rect) {
    let t = Theme::of(ui.ctx());
    let o = ui.max_rect().min;
    let (left, width) = (o.x + EDGE, ui.max_rect().width() - 2.0 * EDGE - SCROLL_BAR);
    let middle = left + width / 2.0;
    let mut y = EDGE;
    let count = cx.model.searched.then(|| plural(cx.model.search_results.len(), "result", "results"));
    cards::title(ui, pos2(left, o.y + y), left + width, "Search", count.as_deref());
    y += 32.0 + 22.0;
    field(ui, cx, Rect::from_min_size(pos2(left, o.y + y), vec2(width, 56.0)));
    y += 56.0 + 22.0;

    let model = &mut *cx.model;
    if !model.search_notice.is_empty() {
        let r = ink::paragraph(ui.painter(), Side::Left, left, o.y + y, width, 4, &model.search_notice, theme::CALLOUT, t.secondary());
        spoken(ui, r, Role::Label, &model.search_notice);
        y += r.height() + 22.0;
    }
    // Each message sits in the middle of a space as tall as SwiftUI gives it.
    let message = |ui: &Ui, icon, title, detail| controls::empty_state(ui, middle, o.y + y + 170.0 - 43.0, icon, title, detail);
    let mut act = None;
    if model.searching {
        controls::spinner(ui, pos2(middle, o.y + y + 98.0), 32.0);
        let r = line(ui.painter(), Side::Center, middle, o.y + y + 132.0, 400.0, "Searching your library…", theme::BODY, t.secondary());
        spoken(ui, r, Role::Label, "Searching your library…");
        y += 220.0;
    } else if !model.searched {
        message(ui, icons::SEARCH_TEXT, "Search by event, game, place, date or video format",
            "Try “Split Mid Vent” or “Forza 1080p”. Use quotes for speech or try mic:\"let’s go\".");
        y += 340.0;
    } else if model.search_results.is_empty() {
        message(ui, icons::NOTHING_FOUND, "No matching clips", "Try a broader phrase, game title, or visible detail.");
        y += 340.0;
    } else {
        let grid = Grid::new(width);
        let near = view.expand(grid.card.y + 24.0);
        for clips in model.search_results.chunks(grid.columns) {
            let height = grid.row_height(clips);
            if y + height > near.top() && y < near.bottom() {
                for (column, clip) in clips.iter().enumerate() {
                    let place = Rect::from_min_size(pos2(left + column as f32 * (grid.card.x + Grid::GAP), o.y + y), vec2(grid.card.x, height));
                    act = act.or(card(ui, cx.thumbs, place, clip, &model.folders, None));
                }
            }
            y += height + 24.0;
        }
        y -= 24.0;
    }
    ui.set_min_size(vec2(ui.max_rect().width(), y + EDGE));
    if let Some(act) = act { act.run(model) }
}

fn field(ui: &mut Ui, cx: &mut Cx, rect: Rect) {
    let t = Theme::of(ui.ctx());
    let model = &mut *cx.model;
    ui.painter().rect_filled(rect, 12.0, t.control());
    let focused = ui.memory(|m| m.has_focus(field_id()));
    outline(ui.painter(), rect, 12.0, if focused { t.accent() } else { t.hairline() });
    let y = rect.center().y;
    icons::SEARCH.paint(ui.painter(), pos2(rect.left() + 23.5, y), 16.0, t.secondary());

    let button = Button::new("Search", Kind::Primary).enabled(!model.search_text.trim().is_empty());
    let w = button.width(ui.painter());
    let go = button.at(ui, Rect::from_center_size(pos2(rect.right() - 16.0 - w / 2.0, y), vec2(w, 32.0))).clicked();
    let mut end = rect.right() - 16.0 - w - 10.0;
    let mut text = model.search_text.clone();
    let mut cleared = false;
    if !text.is_empty() {
        let clear = Rect::from_center_size(pos2(end - 8.0, y), vec2(26.0, 26.0));
        cleared = IconButton::new(icons::CLEAR, "Clear search").color(t.tertiary()).at(ui, clear).clicked();
        if cleared { text.clear() }
        end = clear.left() - 6.0;
    }
    let area = Rect::from_min_max(pos2(rect.left() + 41.0, y - 11.0), pos2(end, y + 11.0));
    let r = text_edit(ui, field_id(), area, PROMPT, &mut text, theme::TITLE3.size);
    let enter = submitted(ui, &r);
    model.set_search_text(text);
    if go || enter { model.search() }
    // Enter leaves the cursor in the field, as on the Mac.
    if enter || cleared { r.request_focus() }
}
