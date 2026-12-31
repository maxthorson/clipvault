//! SettingsView: the accent, where the clips are, the games that pause
//! indexing, and the local models. "Finish setup" is in `onboarding`.
use super::{Cx, Scroll, onboarding};
use crate::{
    controls::{Answer, Button, Kind, confirm, page_header_at}, icons::{self, Icon},
    ink::{self, Side, at, line, middle, paragraph, pressable, selectable, spoken, state}, model::{Model, VisionModel}, records::ModelStatus,
    theme::{self, Accent, Theme, Type, alpha},
};
use eframe::egui::{Color32, Context, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

const WIDEST: f32 = 780.0;
const PAD: f32 = 18.0;
/// Between the parts of a section.
pub const GAP: f32 = 15.0;

#[derive(Default)]
pub struct State { scroll: Scroll, switching: Option<VisionModel> }

/// Asks before the video model changes, because that takes a download and a lot of time.
pub fn sheets(ctx: &Context, cx: &mut Cx, state: &mut State) {
    let Some(to) = state.switching else { return };
    let message = "Its files are downloaded only when you ask for them. The next scan then reads finished clips again, so all of them follow the same model.";
    let answer = confirm(ctx, &format!("Switch to {}?", to.name()), message, "Switch model");
    if answer == Some(Answer::Confirm) { cx.model.choose_vision_model(to) }
    if answer.is_some() { state.switching = None }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    if state.scroll.opening() { cx.model.refresh_model_runtime_status(); cx.model.refresh_graphics_notice() }
    let switching = &mut state.switching;
    state.scroll.show(ui, "settings", |ui, o, room, _| {
        let width = room.min(WIDEST);
        let o = o + vec2(((room - width) / 2.0).round(), 0.0);
        page_header_at(ui, o + vec2(0.0, 28.0), width, "Settings", None);
        let mut y = 28.0 + 31.0 + 22.0;
        let mut add = |ui: &mut Ui, title: &str, subtitle: &str, content: &mut dyn FnMut(&mut Ui, Pos2, f32) -> f32| {
            y += ui.push_id(title, |ui| section(ui, pos2(o.x, o.y + y), width, title, subtitle, content)).inner + 22.0;
        };
        let model = &mut *cx.model;
        if model.setup_needs_attention() { add(ui, onboarding::TITLE, onboarding::SUBTITLE, &mut |ui, o, w| onboarding::show(ui, model, o, w)) }
        add(ui, "Appearance", "One accent, applied throughout Clipvault.", &mut |ui, o, _| accents(ui, model, o));
        add(ui, "Library", "Your clips and generated index stay on this PC.", &mut |ui, o, w| library(ui, model, o, w));
        add(ui, "Video model", "Watches your clips for the game, the moments and the places. Pick the lighter one if your graphics card struggles.", &mut |ui, o, w| vision(ui, model, o, w, switching));
        add(ui, "Local intelligence", "Core models are required; load them into memory when needed or unload them to free memory.", &mut |ui, o, w| models(ui, model, o, w));
        y - 22.0
    });
}

/// SettingsSection. `content` draws from its corner down and returns its height.
fn section(ui: &mut Ui, o: Pos2, width: f32, title: &str, subtitle: &str, content: &mut dyn FnMut(&mut Ui, Pos2, f32) -> f32) -> f32 {
    let t = Theme::of(ui.ctx());
    // The panel goes under content whose height is not known yet.
    let back = ui.painter().add(Shape::Noop);
    let (x, inner) = (o.x + PAD, width - 2.0 * PAD);
    let r = line(ui.painter(), Side::Left, x, o.y + PAD + 8.0, inner, title, theme::HEADLINE, t.text());
    spoken(ui, r, Role::Heading, title);
    let rows = ink::galley(ui.painter(), subtitle, theme::CAPTION, t.text(), inner, 3).rows.len() as f32;
    let r = paragraph(ui.painter(), Side::Left, x, o.y + PAD + 19.0, inner, 3, subtitle, theme::CAPTION, t.secondary());
    spoken(ui, r, Role::Label, subtitle);
    let top = PAD + 19.0 + 13.0 * rows + GAP;
    let height = top + content(ui, pos2(x, o.y + top), inner) + PAD;
    let rect = Rect::from_min_size(o, vec2(width, height));
    let shape = Shape::Vec(vec![
        Shape::rect_filled(rect, 14.0, alpha(t.control(), 0.72)),
        Shape::rect_stroke(rect, 14.0, Stroke::new(1.0, t.hairline()), StrokeKind::Inside),
    ]);
    ui.painter().set(back, shape);
    height
}

fn divider(ui: &Ui, x: f32, y: f32, width: f32) { ui.painter().rect_filled(Rect::from_min_size(pos2(x, y), vec2(width, 1.0)), 0.0, Theme::of(ui.ctx()).hairline()); }

/// A symbol with words after it, 15 or 16 high. SwiftUI's `Label`.
pub fn labeled(ui: &mut Ui, o: Pos2, max: f32, icon: Icon, text: &str, kind: Type, colors: (Color32, Color32)) {
    let mid = o.y + kind.line_height() / 2.0;
    icon.paint(ui.painter(), pos2(o.x + 7.0, mid), kind.size + 2.0, colors.0);
    let r = line(ui.painter(), Side::Left, o.x + 21.0, mid, max - 21.0, text, kind, colors.1);
    spoken(ui, r, Role::Label, text);
}

/// Buttons in a row, from the left or from the right. Returns which was pressed.
pub fn row(ui: &mut Ui, edge: Pos2, side: Side, gap: f32, buttons: &[Button]) -> Option<usize> {
    let (mut x, mut pressed) = (edge.x, None);
    let mut place = |ui: &mut Ui, i: usize| {
        let w = buttons[i].width(ui.painter());
        if side == Side::Right { x -= w }
        if buttons[i].at(ui, Rect::from_min_size(pos2(x, edge.y), vec2(w, 32.0))).clicked() { pressed = Some(i) }
        x += if side == Side::Right { -gap } else { w + gap };
    };
    if side == Side::Right { for i in (0..buttons.len()).rev() { place(ui, i) } } else { for i in 0..buttons.len() { place(ui, i) } }
    pressed
}

/// AccentSwatch, five times.
fn accents(ui: &mut Ui, model: &mut Model, o: Pos2) -> f32 {
    let t = Theme::of(ui.ctx());
    for (i, accent) in Accent::ALL.into_iter().enumerate() {
        let rect = at(o, 66.0 * i as f32, 0.0, 54.0, 48.0);
        let chosen = model.settings.accent == accent;
        let r = ui.interact(rect, ui.scope_id().with(accent.name()), Sense::click());
        let r = state(r, Role::RadioButton, &format!("{} accent", accent.name()), Some(chosen), true);
        pressable(ui, &r, 1.0, |ui, down| {
            ui.set_opacity(1.0 - 0.3 * down);
            let (p, center) = (ui.painter(), pos2(rect.center().x, rect.top() + 14.0));
            p.circle_filled(center, 14.0, accent.color());
            if chosen { p.circle_stroke(center, 11.0, Stroke::new(2.0, alpha(Color32::WHITE, 0.9))); }
            p.circle_stroke(center, 14.0, Stroke::new(2.0, if chosen { accent.color() } else { t.hairline() }));
            line(p, Side::Center, center.x, rect.top() + 41.5, 54.0, accent.name(), theme::CAPTION, if chosen { t.text() } else { t.secondary() });
        });
        if r.clicked() { model.settings.accent = accent; model.settings.save() }
    }
    48.0
}

fn library(ui: &mut Ui, model: &mut Model, o: Pos2, width: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let mid = o.y + 7.5;
    icons::FOLDER.paint(ui.painter(), pos2(o.x + 9.0, mid), 15.5, t.secondary());
    let r = line(ui.painter(), Side::Left, o.x + 29.0, mid, 200.0, "Clips folder", theme::CALLOUT_MEDIUM, t.text());
    spoken(ui, r, Role::Label, "Clips folder");
    let value = if model.clips_folder.is_empty() { "Not selected" } else { &model.clips_folder };
    let short = middle(ui.painter(), value, theme::CAPTION, width - (r.right() - o.x) - 16.0);
    let r = line(ui.painter(), Side::Right, o.x + width, mid, width, &short, theme::CAPTION, t.secondary());
    let r = spoken(ui, r, Role::Label, value);
    if short != value { ink::help(r, value); }
    divider(ui, o.x, o.y + 30.0, width);

    let y = o.y + 46.0;
    let chosen = format!("{} selected", model.games.len());
    let r = line(ui.painter(), Side::Right, o.x + width, y + 16.0, 120.0, &chosen, theme::CAPTION, t.secondary());
    spoken(ui, r, Role::Label, &chosen);
    if row(ui, pos2(o.x, y), Side::Left, 8.0, &[Button::new("Choose folder…", Kind::Secondary)]).is_some() { model.choose_clips_folder() }
    let games = Button::new("Choose game apps…", Kind::Secondary).help("Indexing pauses while one of these runs");
    if row(ui, pos2(r.left() - 8.0, y), Side::Right, 8.0, &[games]).is_some() { model.choose_games() }
    78.0
}

/// The two video models. Only Windows has this choice: the Mac's memory fits the usual one.
fn vision(ui: &mut Ui, model: &Model, o: Pos2, width: f32, switching: &mut Option<VisionModel>) -> f32 {
    let t = Theme::of(ui.ctx());
    let free = model.can_change_vision_model();
    let mut y = 0.0;
    for (i, choice) in VisionModel::ALL.into_iter().enumerate() {
        if i > 0 { divider(ui, o.x + 38.0, o.y + y, width - 38.0); y += 1.0 }
        let (rect, chosen) = (at(o, 0.0, y, width, 44.0), model.vision_model == choice);
        let r = ui.interact(rect, ui.scope_id().with(choice.id()), if free { Sense::click() } else { Sense::hover() });
        let r = state(r, Role::RadioButton, &format!("{}. {}", choice.name(), choice.detail()), Some(chosen), free);
        pressable(ui, &r, 1.0, |ui, down| {
            ui.set_opacity((1.0 - 0.3 * down) * if free { 1.0 } else { 0.5 });
            let (p, center) = (ui.painter(), pos2(rect.left() + 13.0, rect.center().y));
            p.circle_stroke(center, 7.5, Stroke::new(1.5, if chosen { t.accent() } else { t.secondary() }));
            if chosen { p.circle_filled(center, 4.0, t.accent()); }
            line(p, Side::Left, rect.left() + 37.0, rect.top() + 14.5, width - 37.0, choice.name(), theme::CALLOUT_MEDIUM, t.text());
            line(p, Side::Left, rect.left() + 37.0, rect.top() + 30.5, width - 37.0, choice.detail(), theme::CAPTION, t.secondary());
        });
        if r.clicked() && !chosen { *switching = Some(choice) }
        y += 44.0;
    }
    if !model.graphics_notice.is_empty() {
        // The engine's words also go to Logs, where they have to say where the choice is.
        let text = model.graphics_notice.replace(" and can be chosen in Settings", "");
        let rows = ink::galley(ui.painter(), &text, theme::CAPTION, t.secondary(), width, 4).rows.len() as f32;
        let r = paragraph(ui.painter(), Side::Left, o.x, o.y + y + GAP, width, 4, &text, theme::CAPTION, t.secondary());
        spoken(ui, r, Role::Label, &text);
        y += GAP + 13.0 * rows;
    }
    y
}

fn models(ui: &mut Ui, model: &mut Model, o: Pos2, width: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let mut y = 0.0;
    for (i, item) in model.model_statuses.iter().enumerate() {
        if i > 0 { divider(ui, o.x + 38.0, o.y + y, width - 38.0); y += 1.0 }
        status(ui, item, at(o, 0.0, y, width, 44.0));
        y += 44.0;
    }
    if model.model_statuses.is_empty() {
        let text = "Checking model status…";
        let r = line(ui.painter(), Side::Left, o.x, o.y + 13.5, width, text, theme::CALLOUT, t.secondary());
        spoken(ui, r, Role::Label, text);
        y = 27.0;
    }

    y += GAP;
    let text = if model.is_downloading_models { "Downloading…" } else { "Download missing models" };
    let button = Button::new(text, Kind::Secondary).enabled(!model.is_downloading_models && !model.required_models_ready());
    if row(ui, pos2(o.x, o.y + y), Side::Left, 8.0, &[button]).is_some() { model.download_models() }
    let used = button.width(ui.painter()) + 8.0;
    y += download_status(ui, model, pos2(o.x + used, o.y + y), width - used).max(32.0) + GAP;
    divider(ui, o.x, o.y + y, width);
    y += 1.0 + GAP;

    let (loaded, required) = (model.models_loaded(), ModelStatus::REQUIRED.len());
    let text = if loaded { format!("{required} required models loaded") }
        else if model.any_models_loaded() { format!("{} of {required} required models loaded", model.loaded_model_count) }
        else { "Models are not loaded".into() };
    let color = if loaded { t.text() } else { t.secondary() };
    labeled(ui, pos2(o.x, o.y + y + 9.5), width / 2.0, if loaded { icons::MEMORY_FILL } else { icons::MEMORY }, &text, theme::CAPTION, (color, color));
    let free = !model.is_changing_model_runtime && !model.is_indexing;
    let buttons = [
        Button::new("Load models", Kind::Secondary).enabled(free && model.required_models_ready() && !loaded),
        Button::new("Unload models", Kind::Secondary).enabled(free && model.any_models_loaded()),
    ];
    match row(ui, pos2(o.x + width, o.y + y), Side::Right, 10.0, &buttons) { Some(0) => model.load_models(), Some(_) => model.unload_models(), None => {} }
    y += 32.0;
    if !model.model_runtime_message.is_empty() {
        let r = selectable(ui, pos2(o.x, o.y + y + GAP), width, &model.model_runtime_message, theme::CAPTION, theme::format(theme::CAPTION, t.secondary()));
        y += GAP + r.height().max(13.0);
    }
    y
}

/// What a download is doing, beside its button. It wraps, because a failure
/// explains itself in a sentence. Returns its height.
fn download_status(ui: &mut Ui, model: &Model, o: Pos2, width: f32) -> f32 {
    let text = &model.model_download_status;
    if text.is_empty() { return 0.0 }
    let color = Theme::of(ui.ctx()).secondary();
    let rows = ink::galley(ui.painter(), text, theme::CAPTION, color, width, 6).rows.len() as f32;
    let r = paragraph(ui.painter(), Side::Left, o.x, o.y + ((32.0 - 13.0 * rows) / 2.0).max(0.0), width, 6, text, theme::CAPTION, color);
    spoken(ui, r, Role::Label, text);
    13.0 * rows
}

/// ModelStatusRow. The names come from the engine.
fn status(ui: &mut Ui, item: &ModelStatus, rect: Rect) {
    let t = Theme::of(ui.ctx());
    let ready = item.state == "ready";
    let (icon, color) = if ready { (icons::CHECK_CIRCLE, t.accent()) } else { (icons::DOWNLOAD, t.secondary()) };
    let word = if ready { "Ready" } else if item.required() { "Required" } else { "Optional" };
    let p = ui.painter();
    icon.paint(p, pos2(rect.left() + 13.0, rect.center().y), 15.5, color);
    line(p, Side::Left, rect.left() + 37.0, rect.top() + 14.5, rect.width() - 110.0, &item.display_name, theme::CALLOUT_MEDIUM, t.text());
    line(p, Side::Right, rect.right(), rect.center().y, 80.0, word, theme::CAPTION.weight(500.0), color);
    let name = middle(p, &item.repository, theme::CAPTION, rect.width() - 160.0);
    ink::mono_line(p, rect.left() + 37.0, rect.top() + 30.5, &name, theme::CAPTION, t.secondary());
    spoken(ui, rect, Role::Label, &format!("{}, {word}, {}", item.display_name, item.repository));
}
