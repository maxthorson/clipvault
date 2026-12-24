//! Drawing helpers shared by every screen: text on SF's baselines, wide
//! headings, spoken names and press feedback.
use crate::{motion::{self, travel}, theme::{self, Theme, Type}};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Galley, Id, Painter, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, emath::TSTransform, epaint::TextShape, pos2, text::{LayoutJob, TextWrapping}, vec2,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum Side { Left, Center, Right }

/// Text cut with an ellipsis after `rows` rows of `max` width.
pub fn galley(p: &Painter, text: &str, t: Type, color: Color32, max: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), theme::format(t, color));
    job.wrap = TextWrapping { max_width: max, max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    p.layout_job(job)
}
pub fn width(p: &Painter, text: &str, t: Type) -> f32 { galley(p, text, t, Color32::WHITE, f32::INFINITY, 1).size().x }

fn baseline(g: &Galley) -> f32 {
    g.rows.first().and_then(|r| r.glyphs.first().map(|glyph| r.pos.y + glyph.pos.y)).unwrap_or(0.0)
}

/// One line, placed so its baseline is where SF would put it in a SwiftUI line
/// box centred on `y`. SF's ascent is .967 em and its descent .211 em.
#[allow(clippy::too_many_arguments)]
pub fn line(p: &Painter, side: Side, x: f32, y: f32, max: f32, text: &str, t: Type, color: Color32) -> Rect {
    let g = galley(p, text, t, color, max.max(0.0), 1);
    let left = match side { Side::Left => x, Side::Center => x - g.size().x / 2.0, Side::Right => x - g.size().x };
    let rect = Rect::from_min_size(pos2(left, y + 0.378 * t.size - baseline(&g)), g.size());
    p.add(TextShape::new(rect.min, g, color));
    rect
}

/// [`line`] in letters of one width, from the left.
pub fn mono_line(p: &Painter, x: f32, y: f32, text: &str, t: Type, color: Color32) {
    let g = p.layout_job(LayoutJob::single_section(text.to_owned(), theme::mono(t, color)));
    p.add(TextShape::new(pos2(x, y + 0.378 * t.size - baseline(&g)), g, color));
}

/// A number whose digits are all as wide as a zero: SwiftUI's
/// `monospacedDigit`. Inter has such digits, but egui cannot ask for them.
pub fn number(p: &Painter, side: Side, x: f32, y: f32, text: &str, kind: Type, color: Color32) -> Rect {
    let step = |c: char| if c.is_ascii_digit() { width(p, "0", kind) } else { width(p, c.encode_utf8(&mut [0; 4]), kind) };
    let total: f32 = text.chars().map(step).sum();
    let left = match side { Side::Left => x, Side::Center => x - total / 2.0, Side::Right => x - total };
    let mut at = left;
    for c in text.chars() {
        let w = step(c);
        line(p, Side::Center, at + w / 2.0, y, f32::INFINITY, c.encode_utf8(&mut [0; 4]), kind, color);
        at += w;
    }
    Rect::from_center_size(pos2(left + total / 2.0, y), vec2(total, kind.line_height()))
}
pub fn number_width(p: &Painter, text: &str, kind: Type) -> f32 { width(p, "0", kind) * text.len() as f32 }

/// Wrapped text from `top` down, on SF's line height. Returns what it covers.
#[allow(clippy::too_many_arguments)]
pub fn paragraph(p: &Painter, side: Side, x: f32, top: f32, max: f32, rows: usize, text: &str, t: Type, color: Color32) -> Rect {
    let mut format = theme::format(t, color);
    format.line_height = Some(t.line_height());
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping { max_width: max, max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    job.halign = match side { Side::Left => Align::LEFT, Side::Center => Align::Center, Side::Right => Align::RIGHT };
    let g = p.layout_job(job);
    let bounds = g.rect.translate(vec2(x, top));
    p.add(TextShape::new(pos2(x, top + t.line_height() / 2.0 + 0.378 * t.size - baseline(&g)), g, color));
    bounds
}

/// Wrapped text with `gap` more between its lines, SwiftUI's `lineSpacing`.
/// [`spaced_height`] is how tall it is and [`place`] draws it.
pub fn spaced(p: &Painter, max: f32, gap: f32, text: &str, t: Type, color: Color32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), egui::TextFormat { line_height: Some(t.line_height() + gap), ..theme::format(t, color) });
    job.wrap = TextWrapping { max_width: max.max(1.0), ..Default::default() };
    p.layout_job(job)
}
pub fn spaced_height(g: &Galley, gap: f32, t: Type) -> f32 { g.rows.len().max(1) as f32 * (t.line_height() + gap) - gap }
pub fn place(p: &Painter, at: Pos2, g: Arc<Galley>, t: Type, color: Color32) {
    p.add(TextShape::new(at + vec2(0.0, t.line_height() / 2.0 + 0.378 * t.size - baseline(&g)), g, color));
}

/// Text that can be selected and copied, wrapped from `top` down. `format` is
/// [`theme::format`] or [`theme::mono`] of the same type.
pub fn selectable(ui: &mut Ui, at: Pos2, max: f32, text: &str, t: Type, format: egui::TextFormat) -> Rect {
    let line_height = format.line_height.or(Some(t.line_height()));
    let mut job = LayoutJob::single_section(text.to_owned(), egui::TextFormat { line_height, ..format });
    // A path is one long word, so it may break anywhere.
    job.wrap = TextWrapping { max_width: max.max(1.0), ..Default::default() };
    let g = ui.painter().layout_job(job);
    let place = Rect::from_min_size(at + vec2(0.0, t.line_height() / 2.0 + 0.378 * t.size - baseline(&g)), g.size());
    ui.scope_builder(egui::UiBuilder::new().max_rect(place).id_salt((text, place.min.y as i32)), |ui| ui.add(egui::Label::new(g).selectable(true)));
    Rect::from_min_size(at, place.size())
}

/// [`selectable`] with every line ending at `right`.
pub fn selectable_right(ui: &mut Ui, right: f32, top: f32, max: f32, text: &str, t: Type, color: Color32) -> Rect {
    let mut job = LayoutJob::single_section(text.to_owned(), egui::TextFormat { line_height: Some(t.line_height()), ..theme::format(t, color) });
    job.wrap = TextWrapping { max_width: max.max(1.0), ..Default::default() };
    job.halign = Align::RIGHT;
    let g = ui.painter().layout_job(job);
    let place = Rect::from_min_size(pos2(right - g.size().x, top + t.line_height() / 2.0 + 0.378 * t.size - baseline(&g)), g.size());
    ui.scope_builder(egui::UiBuilder::new().max_rect(place).id_salt((text, top as i32)), |ui| ui.add(egui::Label::new(g).selectable(true)));
    Rect::from_min_size(pos2(place.left(), top), place.size())
}

/// `text` with its middle left out when it is wider than `max`.
pub fn middle(p: &Painter, text: &str, t: Type, max: f32) -> String {
    if width(p, text, t) <= max { return text.to_owned() }
    let letters: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        let head = keep.div_ceil(2);
        letters[..head].iter().chain(&['…']).chain(&letters[letters.len() - (keep - head)..]).collect()
    };
    let (mut low, mut high) = (0, letters.len());
    while low < high {
        let keep = (low + high).div_ceil(2);
        if width(p, &cut(keep), t) <= max { low = keep } else { high = keep - 1 }
    }
    cut(low)
}

/// The same as [`paragraph`], but inside egui's own layout. For pages that
/// stack things from top to bottom.
pub fn label(ui: &mut Ui, text: &str, t: Type, color: Color32) -> Response {
    let g = galley(ui.painter(), text, t, color, ui.available_width(), 1000);
    let rows = g.rows.len().max(1) as f32;
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x, rows * t.line_height()), Sense::hover());
    paragraph(ui.painter(), Side::Left, rect.left(), rect.top(), ui.available_width().max(rect.width() + 1.0), 1000, text, t, color);
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    r
}

/// SF Pro Expanded Bold is wider than Mona Sans at the end of its width axis,
/// and its capitals are lower. Mona Sans is laid out this much larger and
/// brought back to SF's height, and the rest is letter spacing.
const STRETCH: f32 = 1.06;
/// SF's capitals over Mona Sans's.
const CAPS: f32 = 0.7046 / 0.729;

fn wide_galley(p: &Painter, text: &str, size: f32, color: Color32, max: f32, rows: usize) -> Arc<Galley> {
    let mut format = theme::format(Type { size: size * STRETCH, weight: 780.0 }, color);
    format.font_id.family = egui::FontFamily::Name(theme::WIDE.into());
    format.coords = egui::epaint::text::VariationCoords::new([(*b"wght", 780.0), (*b"wdth", 125.0)]);
    // Fitted to the Mac app's own headings, from 15 to 26 points.
    format.extra_letter_spacing = (1.11 - 0.041 * size).max(-0.4);
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping { max_width: max, max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    let mut g = p.layout_job(job);
    let g_mut = Arc::make_mut(&mut g);
    for (i, placed) in g_mut.rows.iter_mut().enumerate() {
        let base = placed.row.glyphs.first().map_or(0.0, |glyph| glyph.pos.y);
        placed.pos.y = i as f32 * wide_line(size);
        let row = Arc::make_mut(&mut placed.row);
        for v in &mut row.visuals.mesh.vertices { v.pos.y = (v.pos.y - base) * CAPS / STRETCH + size * 0.967 }
    }
    g
}
/// A heading in the wide face that can be selected and copied. `at` is its
/// top left corner.
pub fn wide_selectable(ui: &mut Ui, at: Pos2, max: f32, text: &str, size: f32, color: Color32, rows: usize) -> Response {
    let g = wide_galley(ui.painter(), text, size, color, max, rows);
    let rect = Rect::from_min_size(at, vec2(g.size().x, wide_line(size) * g.rows.len() as f32));
    let r = ui.interact(rect, ui.scope_id().with(("heading", text)), Sense::CLICK | Sense::DRAG).on_hover_cursor(egui::CursorIcon::Text);
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
    egui::text_selection::LabelSelectionState::label_text_selection(ui, &r, at, g, color, Stroke::NONE);
    r
}
pub fn wide_line(size: f32) -> f32 { size * 1.178 }

/// A heading in the wide face. `y` is the middle of the first line.
#[allow(clippy::too_many_arguments)]
pub fn wide(p: &Painter, x: f32, y: f32, max: f32, text: &str, size: f32, color: Color32, rows: usize) -> Rect {
    let g = wide_galley(p, text, size, color, max, rows);
    let rect = Rect::from_min_size(pos2(x, y - wide_line(size) / 2.0), vec2(g.size().x, wide_line(size) * g.rows.len() as f32));
    p.add(TextShape::new(rect.min, g, color));
    rect
}

/// SwiftUI's `minimumScaleFactor`: the largest size, down to `least` of the full
/// one, at which the text needs no more than `rows` rows. Returns the size, and
/// the height of the text at that size.
pub fn wide_fit(p: &Painter, max: f32, text: &str, size: f32, least: f32, rows: usize) -> (f32, f32) {
    let sizes = (0..=6).map(|step| size * (1.0 - (1.0 - least) * step as f32 / 6.0));
    let mut last = (size, wide_line(size));
    for s in sizes {
        let g = wide_galley(p, text, s, Color32::WHITE, max, rows);
        last = (s, g.rows.len() as f32 * wide_line(s));
        if !g.elided && g.size().x <= max + 0.5 { break }
    }
    last
}

pub fn outline(p: &Painter, r: Rect, radius: f32, color: Color32) {
    p.rect_stroke(r, radius, Stroke::new(1.0, color), StrokeKind::Inside);
}

/// Gives a hand-drawn control its role, spoken name and keyboard focus ring.
pub fn named(r: Response, role: Role, name: &str) -> Response { state(r, role, name, None, true) }

/// [`named`] with a state: whether it is chosen, and whether it can be used.
pub fn state(r: Response, role: Role, name: &str, selected: Option<bool>, enabled: bool) -> Response {
    r.widget_info(|| match selected {
        Some(on) => WidgetInfo::selected(role, enabled, on, name),
        None => WidgetInfo::labeled(role, enabled, name),
    });
    if r.has_focus() && keyboard(&r.ctx) {
        let color = Theme::of(&r.ctx).accent();
        r.ctx.layer_painter(r.layer_id).with_clip_rect(r.interact_rect.expand(4.0))
            .rect_stroke(r.rect.expand(2.0), 10.0, Stroke::new(2.0, color), StrokeKind::Outside);
    }
    r
}

/// Focus rings show only after the keyboard moved the focus, as on the Mac
/// and in Windows' own apps. A click also focuses, but draws no ring.
pub fn keyboard(ctx: &egui::Context) -> bool {
    let id = Id::unique("keyboard-focus");
    let (key, click) = ctx.input(|i| (
        [egui::Key::Tab, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight].iter().any(|k| i.key_pressed(*k)),
        i.pointer.any_pressed(),
    ));
    let before = ctx.data(|d| d.get_temp(id)).unwrap_or(false);
    let now = if key { true } else if click { false } else { before };
    if now != before { ctx.data_mut(|d| d.insert_temp(id, now)); }
    now
}

/// Text that is painted by hand still has to be readable by a screen reader.
pub fn spoken(ui: &Ui, rect: Rect, role: Role, text: &str) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(("spoken", text, rect.min.y as i32, rect.min.x as i32)), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(role, true, text));
    r
}

/// A tooltip, SwiftUI's `.help`.
pub fn help(r: Response, text: &str) -> Response {
    r.on_hover_ui(|ui| {
        ui.set_max_width(280.0);
        label(ui, text, theme::CALLOUT, Theme::of(ui.ctx()).text());
    })
}

/// Runs `draw` scaled around the centre of `r`, with a critically damped spring
/// that starts on pointer-down and can be interrupted. `draw` gets how far down
/// the press is, from 0 to 1.
pub fn pressable(ui: &mut Ui, r: &Response, depth: f32, draw: impl FnOnce(&mut Ui, f32)) {
    let held = r.is_pointer_button_down_on() && r.contains_pointer();
    let down = motion::spring(ui.ctx(), r.id.with("press"), held as u8 as f32, motion::PRESS);
    let shrink = travel(ui.ctx(), r.id.with("shrink"), held as u8 as f32, motion::PRESS);
    let scale = if Theme::of(ui.ctx()).reduce_motion { 1.0 } else { 1.0 - (1.0 - depth) * shrink };
    let c = r.rect.center().to_vec2();
    ui.with_visual_transform(TSTransform::new(c - c * scale, scale), |ui| draw(ui, down));
}

pub fn at(origin: Pos2, x: f32, y: f32, w: f32, h: f32) -> Rect { Rect::from_min_size(origin + Vec2::new(x, y), vec2(w, h)) }

/// Rounds the corners of one side only.
pub fn trailing(radius: u8) -> CornerRadius { CornerRadius { nw: 0, sw: 0, ne: radius, se: radius } }

pub fn plural(n: usize, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }
