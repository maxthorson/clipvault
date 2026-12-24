//! Importing clips by hand: the button in the library's header, and files
//! dropped on the window. The model opens the file dialog and starts the scan.
use crate::{
    controls::{Button, Kind}, icons, ink::{Side, line, plural, spoken}, model::{FILE_TYPES, Model}, motion::spring, theme::{self, Theme, alpha},
};
use eframe::egui::{Area, Context, Id, Order, Pos2, Rect, Role, Stroke, StrokeKind, Ui, pos2, vec2};
use std::path::PathBuf;

pub fn allowed(model: &Model) -> bool { !model.is_game_running && !model.is_indexing }

/// Draws the button with its top right corner at `end`. Returns its left edge.
pub fn button(ui: &mut Ui, model: &mut Model, end: Pos2) -> f32 {
    let button = Button::new("Import clips", Kind::Primary).icon(icons::PLUS).enabled(allowed(model)).help("Choose clips to scan (Ctrl+O)");
    let w = button.width(ui.painter());
    let left = end.x - w;
    if button.at(ui, Rect::from_min_size(pos2(left, end.y), vec2(w, 32.0))).clicked() { model.scan_selected() }
    left
}

/// Files dragged in from File Explorer. While they hang over the window it says
/// what will happen to them, and letting go scans the clips among them.
pub fn drops(ctx: &Context, model: &mut Model) {
    // A sheet has the window to itself.
    let blocked = ctx.memory(|m| m.top_modal_layer()).is_some();
    let (over, dropped) = ctx.input(|i| (
        i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
        i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>(),
    ));
    let dropped = clips(&dropped);
    if !dropped.is_empty() && !blocked && allowed(model) { model.scan_files(dropped) }

    let over = if blocked { vec![] } else { over };
    let id = Id::unique("drop");
    // The words stay while it fades.
    if !over.is_empty() { ctx.data_mut(|d| d.insert_temp(id, words(model, clips(&over).len()))); }
    let shown = spring(ctx, id, !over.is_empty() as u8 as f32, 0.25);
    if shown < 0.01 { return }
    let (title, detail, ready): (String, String, bool) = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let (t, rect) = (Theme::of(ctx), ctx.content_rect());
    Area::new(id).order(Order::Foreground).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
        ui.set_opacity(shown);
        let (p, c) = (ui.painter(), rect.center());
        p.rect_filled(rect, 0.0, alpha(t.page(), 0.92));
        let edge = if ready { t.accent() } else { t.primary(0.18) };
        p.rect_stroke(rect.shrink(12.0), 14.0, Stroke::new(2.0, edge), StrokeKind::Inside);
        icons::DOWNLOAD.paint(p, c - vec2(0.0, 40.0), 34.0, if ready { t.accent() } else { t.secondary() });
        let r = line(p, Side::Center, c.x, c.y + 2.0, rect.width() - 80.0, &title, theme::HEADLINE, t.text());
        let r = r.union(line(p, Side::Center, c.x, c.y + 24.0, rect.width() - 80.0, &detail, theme::CALLOUT, t.secondary()));
        spoken(ui, r, Role::Status, &format!("{title}. {detail}"));
    });
}

/// The files that can be scanned. A folder is chosen in Settings, not dropped.
fn clips(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths.iter().filter(|p| p.extension().is_some_and(|e| FILE_TYPES.contains(&e.to_string_lossy().to_lowercase().as_str()))).cloned().collect()
}

fn words(model: &Model, n: usize) -> (String, String, bool) {
    let say = |title: &str, detail: &str| (title.to_owned(), detail.to_owned(), false);
    if n == 0 { return say("No clips in this selection", "Clipvault reads MP4, MOV, M4V, MKV, WebM, FLV and TS files.") }
    if model.is_game_running { return say("Paused while a game runs", "Drop the clips again when the game has closed.") }
    if model.is_indexing { return say("A scan is running", "Drop the clips again when it has finished.") }
    (format!("Drop to scan {}", plural(n, "clip", "clips")), "The files stay where they are.".into(), true)
}
