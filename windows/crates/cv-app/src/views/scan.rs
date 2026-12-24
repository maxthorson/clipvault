//! ScanButton.swift: the foot of the sidebar. OWNER: the pages side.
//!
//! The button is solid at rest. Pressing it drains the colour, which then fills
//! back up as the scan runs, so full means ready.
use super::Cx;
use crate::{
    controls::{MenuItem, menu}, icons::{self, Icon}, ink::{self, Side, at, line, plural, spoken, state},
    model::{Destination, Model, UP_TO_DATE}, motion::{PRESS, spring, travel}, theme::{self, Theme, alpha, lighten},
};
use eframe::egui::{
    self, Color32, CornerRadius, Id, Painter, Rect, Role, Sense, TextureHandle, TextureOptions, Ui, WidgetInfo, emath::TSTransform, epaint::RectShape, pos2, vec2,
};

const HEIGHT: f32 = 40.0;
const SIDE: f32 = 38.0;
const BAND: f32 = 70.0;

#[derive(Default)]
pub struct State { was_indexing: bool, done_at: Option<f64>, sheen: Option<TextureHandle>, sheen_at: Option<f32>, notice: String }

impl State {
    /// The sheen stands still at this point, from 0 to 1. For rendered tests.
    pub fn with_sheen(at: f32) -> Self { Self { sheen_at: Some(at), ..Self::default() } }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase { Ready, Scanning(f32), Stopping(f32), Done }

impl Phase {
    fn busy(self) -> bool { matches!(self, Self::Scanning(_) | Self::Stopping(_)) }
    /// A sliver from the start, so the button never looks empty or stuck.
    fn fill(self) -> f32 { if let Self::Scanning(v) | Self::Stopping(v) = self { v.clamp(0.03, 1.0) } else { 1.0 } }
}

fn notice(model: &Model) -> &str { if model.is_indexing { "" } else { &model.batch_notice } }

/// The height of the foot. It grows with the notice above the button.
pub fn height(ui: &Ui, model: &Model, width: f32) -> f32 {
    let text = notice(model);
    if text.is_empty() { return 91.0 }
    91.0 + 10.0 + ink::galley(ui.painter(), text, theme::CAPTION, Color32::WHITE, notice_width(ui, model, width), 6).rows.len() as f32 * theme::CAPTION.line_height()
}
fn notice_width(ui: &Ui, model: &Model, width: f32) -> f32 {
    width - 28.0 - if model.batch_needs_attention { ink::width(ui.painter(), "Show", theme::CAPTION.weight(600.0)) + 10.0 } else { 0.0 }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, foot: Rect) {
    let t = Theme::of(ui.ctx());
    let (now, model) = (ui.input(|i| i.time), &mut *cx.model);
    ui.painter().rect_filled(Rect::from_min_size(foot.min, vec2(foot.width(), 1.0)), 0.0, t.hairline());

    if state.was_indexing && !model.is_indexing && ["", UP_TO_DATE].contains(&model.batch_notice.as_str()) { state.done_at = Some(now) }
    if model.is_indexing || state.done_at.is_some_and(|at| now - at >= 2.5) { state.done_at = None }
    if let Some(at) = state.done_at { ui.ctx().request_repaint_after_secs((2.5 - (now - at)) as f32) }
    state.was_indexing = model.is_indexing;

    let (x, width) = (foot.left() + 14.0, foot.width() - 28.0);
    let mut y = foot.top() + 14.0;
    let text = notice(model).to_owned();
    if !text.is_empty() {
        let max = notice_width(ui, model, foot.width());
        let r = ink::paragraph(ui.painter(), Side::Left, x, y, max, 6, &text, theme::CAPTION, t.text());
        // Say it once when it changes, so a screen reader user hears the outcome.
        let spoken = ink::help(spoken(ui, r, Role::Label, &text), &text);
        if state.notice != text { ui.ctx().accesskit_node_builder(spoken.id, |node| node.set_live(egui::accesskit::Live::Polite)); }
        if model.batch_needs_attention {
            let show = crate::controls::link(ui, Side::Right, x + width, y + 6.0, "Show", theme::CAPTION.weight(600.0));
            if ink::help(show, "Show the clips that need attention in Activity").clicked() { model.go(Destination::Jobs) }
        }
        y += r.height() + 10.0;
    }
    button(ui, model, state, Rect::from_min_size(pos2(x, y), vec2(width, HEIGHT)));

    let y = foot.bottom() - 20.0;
    if model.is_indexing {
        let detail = if model.indexing_detail.is_empty() { "Updating the local index…" } else { &model.indexing_detail };
        let text = if model.scan.total > 1 { format!("Clip {} of {} · {detail}", model.scan.clip(), model.scan.total) } else { detail.to_owned() };
        line(ui.painter(), Side::Left, x, y, width, &text, theme::CAPTION, t.secondary());
        ink::help(spoken(ui, at(pos2(x, y), 0.0, -7.0, width, 14.0), Role::Label, &format!("Indexing status: {text}")), &text);
    } else {
        let count = plural(model.indexed_clip_count, "clip", "clips");
        let r = line(ui.painter(), Side::Right, x + width, y, 90.0, &count, theme::CAPTION, t.secondary());
        spoken(ui, r, Role::Label, &count);
        let label = if model.is_game_running { "Paused while a game runs".into() } else { model.last_scan_label(cx.now) };
        let r = line(ui.painter(), Side::Left, x, y, width - r.width() - 8.0, &label, theme::CAPTION, t.secondary());
        spoken(ui, r, Role::Label, &label);
    }
}

fn button(ui: &mut Ui, model: &mut Model, state_: &mut State, rect: Rect) {
    let (t, ctx, now) = (Theme::of(ui.ctx()), ui.ctx().clone(), ui.input(|i| i.time));
    let share = model.scan.fraction as f32;
    let phase = match (model.is_indexing, state_.done_at.is_some()) {
        (true, _) if model.is_stopping() => Phase::Stopping(share),
        (true, _) => Phase::Scanning(share),
        (_, true) => Phase::Done,
        _ => Phase::Ready,
    };
    let has_folder = !model.clips_folder.is_empty();
    let enabled = !model.is_game_running;
    let busy = phase.busy();
    let stoppable = matches!(phase, Phase::Scanning(_));
    let title = match phase {
        Phase::Ready if has_folder => "Scan library",
        Phase::Ready => "Choose clips…",
        Phase::Scanning(_) => "Scanning",
        Phase::Stopping(_) => "Stopping",
        Phase::Done => "Done",
    };

    let main = Rect::from_min_max(rect.min, pos2(rect.right() - SIDE, rect.bottom()));
    let end = Rect::from_min_max(main.right_top(), rect.max);
    let sense = |on: bool| if on { Sense::click() } else { Sense::hover() };
    let r = ui.interact(main, Id::unique("scan"), sense(enabled && !busy));
    let r = if busy {
        r.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, format!("{title}, {} percent", (phase.fill() * 100.0) as i32)));
        r
    } else {
        let r = state(r, Role::Button, if has_folder { "Scan library" } else { "Choose clips" }, None, enabled);
        ink::help(r, if has_folder { "Find and index new clips (Ctrl+R)" } else { "Choose clips to index" })
    };
    if r.clicked() { model.scan() }
    let (name, usable) = if busy { ("Stop after the current segment", stoppable) } else { ("More ways to scan", enabled) };
    let side = ink::help(state(ui.interact(end, Id::unique("scan-side"), sense(usable)), Role::Button, name, None, usable), name);
    if busy {
        if side.clicked() { model.stop_indexing() }
    } else {
        menu(&side, "More ways to scan", |ui| {
            if MenuItem::new("Scan library").icon(icons::SCAN).enabled(has_folder).show(ui).clicked() { model.scan_library() }
            if MenuItem::new("Selected clips…").icon(icons::FILM).show(ui).clicked() { model.scan_selected() }
        });
    }

    // Drained when it cannot be pressed, which keeps the label readable.
    let available = enabled || busy;
    let hovered = r.hovered() && enabled && !busy;
    let held = r.is_pointer_button_down_on() && r.contains_pointer();
    let fill = travel(&ctx, Id::unique("scan-fill"), if available { phase.fill() } else { 0.0 }, 0.7);
    let turn = travel(&ctx, Id::unique("scan-turn"), (hovered && phase == Phase::Ready) as u8 as f32, 0.5);
    let light = spring(&ctx, Id::unique("scan-light"), if held { -0.08 } else if hovered { 0.05 } else { 0.0 }, PRESS);
    let shrink = travel(&ctx, Id::unique("scan-shrink"), held as u8 as f32, PRESS);
    let look = Label { rect, title, turn, phase, icon: match phase { Phase::Done => icons::CHECK, Phase::Ready if !has_folder => icons::FILM, _ => icons::SCAN }, stoppable };

    let (c, scale) = (rect.center().to_vec2(), 1.0 - 0.03 * shrink);
    ui.with_visual_transform(TSTransform::new(c - c * scale, scale), |ui| {
        let p = ui.painter();
        p.rect_filled(rect, 10.0, alpha(t.accent(), 0.2));
        look.paint(p, if available { t.text() } else { t.secondary() });
        // The label is drawn twice, once for each background, and the fill
        // uncovers the dark one. It is readable on both sides of the edge.
        let filled = Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * fill, rect.bottom()));
        if filled.width() > 0.5 {
            let lead = if fill > 0.999 { 10 } else { 8 };
            let shape = CornerRadius { nw: 10, sw: 10, ne: lead, se: lead };
            p.rect_filled(filled, shape, lighten(t.accent(), light));
            if busy && !t.reduce_motion {
                let position = state_.sheen_at.unwrap_or_else(|| {
                    // Beside a game or a video, 30 frames a second is plenty.
                    ctx.request_repaint_after_secs(1.0 / 30.0);
                    let x = ((now % 2.4) / 1.5).min(1.0) as f32;
                    x * x * (3.0 - 2.0 * x)
                });
                let sheen = state_.sheen.get_or_insert_with(|| {
                    let light = (0..64).map(|i| alpha(Color32::WHITE, (1.0 - (i as f32 - 31.5).abs() / 31.5) * 0.38)).collect();
                    ctx.load_texture("sheen", egui::ColorImage::new([64, 1], light), TextureOptions::LINEAR)
                });
                // The band is a texture on the fill itself, so the edge clips it.
                let from = rect.left() - BAND + position * (rect.width() + BAND);
                let uv = |x: f32| (x - from) / BAND;
                let uv = Rect::from_min_max(pos2(uv(filled.left()), 0.0), pos2(uv(filled.right()), 1.0));
                p.add(RectShape::filled(filled, shape, Color32::WHITE).with_texture(sheen.id(), uv));
            }
            look.paint(&p.with_clip_rect(filled.intersect(p.clip_rect())), t.on_accent());
        }
        if t.contrast { ink::outline(p, rect, 10.0, t.primary(0.7)) }
    });
}

struct Label<'a> { rect: Rect, title: &'a str, icon: Icon, turn: f32, phase: Phase, stoppable: bool }

impl Label<'_> {
    fn paint(&self, p: &Painter, color: Color32) {
        let (rect, y) = (self.rect, self.rect.center().y);
        self.icon.paint_turned(p, pos2(rect.left() + 21.0, y), 18.0, color, self.turn * std::f32::consts::PI);
        line(p, Side::Left, rect.left() + 38.0, y, rect.width() - 80.0, self.title, theme::HEADLINE, color);
        if let Phase::Scanning(v) = self.phase {
            ink::number(p, Side::Right, rect.right() - 40.0, y, &format!("{}%", (v.clamp(0.0, 1.0) * 100.0) as i32), theme::CALLOUT.weight(600.0), color);
        }
        let at = pos2(rect.right() - 19.0, y);
        match self.phase {
            Phase::Done => {}
            Phase::Ready => icons::DOWN.paint(p, at, 11.0, color.gamma_multiply(0.8)),
            _ => icons::STOP.paint(p, at, 13.0, color.gamma_multiply(if self.stoppable { 0.8 } else { 0.4 })),
        }
    }
}
