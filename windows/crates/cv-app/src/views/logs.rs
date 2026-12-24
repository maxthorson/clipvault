//! Logs.swift: what went wrong in plain words, what to do about it, and the
//! raw details behind each line for a bug report.
use super::{Cx, Scroll, activity::level_icon};
use crate::{
    controls::{Answer, Button, Kind, MenuItem, Pill, Size, confirm, empty_state, field, menu, page_header_at}, dates, icons,
    ink::{self, Side, at, line, paragraph, pressable, selectable, spoken, state}, model::{Effect, Model}, motion::{PRESS, spring, travel},
    records::{EngineAction, LogEntry}, theme::{self, Theme},
};
use eframe::egui::{Context, Id, Pos2, Rect, Role, Sense, Shape, Ui, pos2, vec2};
use jiff::Timestamp;
use std::collections::BTreeMap;

const COPY_HELP: &str = "Copies the entries below. File names are included, speech and on-screen text never are.";

#[derive(Default)]
pub struct State {
    scroll: Scroll,
    level: Option<&'static str>,
    source: Option<String>,
    find: String,
    expanded: Option<i64>,
    /// When Copy was last pressed. The button says so for a moment.
    copied: Option<f64>,
    clearing: bool,
    raw: bool,
}

/// The question before the history goes away.
pub fn sheets(ctx: &Context, cx: &mut Cx, state: &mut State) {
    if !state.clearing { return }
    let answer = confirm(ctx, "Clear all logs?", "This removes the log history. Your clips and index stay as they are.", "Clear logs");
    if answer == Some(Answer::Confirm) { cx.model.clear_logs() }
    if answer.is_some() { state.clearing = false }
}

fn matches(entry: &LogEntry, state: &State) -> bool {
    let wanted = state.find.to_lowercase();
    state.level.is_none_or(|l| entry.level == l) && state.source.as_ref().is_none_or(|s| entry.source == *s)
        && (wanted.is_empty() || format!("{} {} {}", entry.message, entry.filename, entry.detail).to_lowercase().contains(&wanted))
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    if state.scroll.opening() { cx.model.load_logs(false) }
    let mut scroll = std::mem::take(&mut state.scroll);
    scroll.show(ui, "logs", |ui, o, width, view| page(ui, cx, state, o, width, view));
    state.scroll = scroll;
}

fn page(ui: &mut Ui, cx: &mut Cx, state: &mut State, o: Pos2, width: f32, view: Rect) -> f32 {
    let model = &mut *cx.model;
    page_header_at(ui, o + vec2(0.0, 28.5), width - 200.0, "Logs", None);
    let entries: Vec<usize> = (0..model.logs.len()).filter(|&i| matches(&model.logs[i], state)).collect();

    let now = ui.input(|i| i.time);
    let left = state.copied.map_or(0.0, |at| 1.5 - (now - at));
    if left > 0.0 { ui.ctx().request_repaint_after_secs(left as f32) } else { state.copied = None }
    let mut x = width;
    let mut header = |ui: &mut Ui, button: Button| {
        let w = button.width(ui.painter());
        x -= w;
        let r = button.at(ui, at(o, x, 28.0, w, 32.0));
        x -= 10.0;
        r.clicked()
    };
    if header(ui, Button::new("Clear", Kind::Secondary).icon(icons::TRASH).enabled(!model.logs.is_empty())) { state.clearing = true }
    let (text, icon) = if state.copied.is_some() { ("Copied", icons::CHECK) } else { ("Copy", icons::COPY) };
    if header(ui, Button::new(text, Kind::Secondary).icon(icon).enabled(!entries.is_empty()).help(COPY_HELP)) {
        model.effects.push(Effect::Copy(entries.iter().map(|&i| model.logs[i].copy_text()).collect::<Vec<_>>().join("\n")));
        state.copied = Some(now);
    }

    filters(ui, model, state, at(o, 0.0, 78.0, width, 34.0));
    let mut y = 78.0 + 34.0 + 16.0;
    if entries.is_empty() {
        let (title, detail) = if model.logs.is_empty() { ("No logs yet", "Scans, model problems and anything that needs your attention will be listed here.") } else { ("Nothing matches", "Try a different filter.") };
        empty_state(ui, o.x + width / 2.0, o.y + y + 320.0 / 2.0 - 42.0, icons::LOGS, title, detail);
        y += 320.0;
    } else {
        let near = view.expand(80.0);
        let mut act = None;
        for i in entries {
            let entry = &model.logs[i];
            let mut row = Row { entry, is_open: state.expanded == Some(entry.id), busy: model.is_indexing, now: cx.now, act: &mut act };
            let place = at(o, 0.0, y, width, 0.0);
            let shape = row.measure(ui, width);
            let seen = row.is_open || (y + shape.height > near.top() && y < near.bottom());
            y += if seen { ui.push_id(("log", entry.id), |ui| row.show(ui, place, &shape)).inner } else { shape.height };
        }
        match act {
            Some(Act::Toggle(id)) => state.expanded = if state.expanded == Some(id) { None } else { Some(id) },
            Some(Act::Do(action, clip)) => model.perform(action, clip),
            None => {}
        }
        if model.more_logs {
            let button = Button::new("Show older", Kind::Secondary);
            let w = button.width(ui.painter());
            if button.at(ui, at(o, (width - w) / 2.0, y + 16.0, w, 32.0)).clicked() { model.load_logs(true) }
            y += 48.0;
        }
    }
    if !model.diagnostic.is_empty() { y = raw_output(ui, &model.diagnostic, &mut state.raw, o, y + 28.0, width) }
    y
}

fn filters(ui: &mut Ui, model: &Model, state: &mut State, area: Rect) {
    let mut x = area.left();
    let mut place = |ui: &mut Ui, pill: Pill| {
        let w = pill.width(ui.painter());
        let r = pill.at(ui, Rect::from_min_size(pos2(x, area.top() + 3.0), vec2(w, Pill::HEIGHT)));
        x += w + 8.0;
        r
    };
    for (title, level) in [("All", None), ("Errors", Some("error")), ("Warnings", Some("warning")), ("Info", Some("info"))] {
        let count = level.map(|l| model.log_counts.get(l).copied().unwrap_or(0));
        if place(ui, Pill { title, count, unit: ("entry", "entries"), selected: state.level == level, menu: false }).clicked() { state.level = level }
    }
    let names: BTreeMap<&str, &str> = model.logs.iter().map(|l| (l.source_name(), l.source.as_str())).collect();
    let chosen = state.source.as_ref().and_then(|s| names.iter().find(|n| n.1 == s)).map(|n| *n.0);
    let r = place(ui, Pill { title: chosen.unwrap_or("From anywhere"), count: None, unit: ("entry", "entries"), selected: state.source.is_some(), menu: true });
    menu(&r, "Where a log came from", |ui| {
        if MenuItem::new("Everything").show(ui).clicked() { state.source = None }
        for (name, source) in &names { if MenuItem::new(name).show(ui).clicked() { state.source = Some((*source).to_owned()) } }
    });
    let place = Rect::from_min_size(pos2(area.right() - 200.0, area.top()), vec2(200.0, 34.0));
    ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(place).id_salt("find"), |ui| field(ui, Id::unique("find-in-logs"), 200.0, "Find in logs", &mut state.find, Some(icons::SEARCH)));
}

/// DisclosureGroup("Raw engine output")
fn raw_output(ui: &mut Ui, text: &str, open: &mut bool, o: Pos2, y: f32, width: f32) -> f32 {
    let (t, title) = (Theme::of(ui.ctx()), "Raw engine output");
    let w = ink::width(ui.painter(), title, theme::CALLOUT);
    let r = ui.interact(at(o, 0.0, y - 4.0, 18.0 + w, 23.0), ui.scope_id().with("raw"), Sense::click());
    let r = state_of(r, title, *open);
    if r.clicked() { *open = !*open }
    let turn = travel(ui.ctx(), r.id.with("turn"), *open as u8 as f32, PRESS);
    icons::FORWARD.paint_turned(ui.painter(), at(o, 5.0, y + 7.5, 0.0, 0.0).min, 10.0, t.secondary(), turn * std::f32::consts::FRAC_PI_2);
    line(ui.painter(), Side::Left, o.x + 16.0, o.y + y + 7.5, width, title, theme::CALLOUT, t.text());
    if !*open { return y + 15.0 }
    let r = selectable(ui, at(o, 0.0, y + 15.0 + 8.0, 0.0, 0.0).min, width, text, theme::CAPTION, theme::mono(theme::CAPTION, t.secondary()));
    r.bottom() - o.y
}
fn state_of(r: eframe::egui::Response, name: &str, open: bool) -> eframe::egui::Response {
    let r = state(r, Role::Button, name, None, true);
    r.ctx.accesskit_node_builder(r.id, |node| node.set_expanded(open));
    r
}

enum Act { Toggle(i64), Do(EngineAction, Option<i64>) }

struct Row<'a> { entry: &'a LogEntry, is_open: bool, busy: bool, now: Timestamp, act: &'a mut Option<Act> }
/// How a row is laid out: where its parts end, and how high it is closed.
struct Lines { text: f32, before_button: f32, lines: usize, lead: f32, height: f32 }

impl Row<'_> {
    fn message(&self) -> theme::Type { if self.entry.level == "info" { theme::BODY } else { theme::BODY_MEDIUM } }
    fn button(&self) -> Option<(EngineAction, Button<'static>)> {
        let waits = [EngineAction::RetryClip, EngineAction::Rescan, EngineAction::UnloadModels];
        self.entry.action.map(|a| (a, Button::new(a.title(), Kind::Secondary).size(Size::Small).enabled(!(self.busy && waits.contains(&a)))))
    }
    fn count(&self) -> String { if self.entry.count > 1 { format!("×{}", self.entry.count) } else { String::new() } }

    fn measure(&self, ui: &Ui, width: f32) -> Lines {
        let p = ui.painter();
        let before_button = width - 10.0 - self.button().map_or(0.0, |(_, b)| b.width(p) + 12.0);
        let count = if self.entry.count > 1 { ink::width(p, &self.count(), theme::CALLOUT) + 12.0 } else { 0.0 };
        let text = before_button - count - 8.0 - 40.0;
        let lines = ink::galley(p, &self.entry.message, self.message(), theme::Accent::Mint.color(), text, 100).rows.len().max(1);
        // The button sits on the message's baseline, so it pushes the row down.
        let lead = if self.entry.action.is_some() { 5.0 } else { 0.0 };
        Lines { text, before_button, lines, lead, height: 10.0 + lead + 16.0 * lines as f32 + 3.0 + 13.0 + 10.0 }
    }

    /// Draws the row and returns its whole height.
    fn show(&mut self, ui: &mut Ui, place: Rect, shape: &Lines) -> f32 {
        let (t, entry, o) = (Theme::of(ui.ctx()), self.entry, place.min);
        let first = 10.0 + shape.lead + 8.0;
        let opens = !entry.detail.is_empty();
        let back = ui.painter().add(Shape::Noop);
        let hit = at(o, 0.0, 0.0, shape.before_button, shape.height);
        let r = ui.interact(hit, ui.scope_id().with("row"), if opens { Sense::click() } else { Sense::hover() });
        let context = context(entry, self.now);
        let r = state(r, Role::Button, &format!("{}, {context}", entry.message), None, opens);
        if opens {
            let open = self.is_open;
            ui.ctx().accesskit_node_builder(r.id, |node| node.set_expanded(open));
            if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(hit.expand(24.0), None) }
            if r.clicked() { *self.act = Some(Act::Toggle(entry.id)) }
        }
        pressable(ui, &r, 1.0, |ui, down| {
            // A line with nothing behind it is dimmed, as SwiftUI dims a button that is off.
            ui.set_opacity(if opens { 1.0 - 0.3 * down } else { 0.5 });
            level_icon(ui, entry, at(o, 19.0, first, 0.0, 0.0).min, 15.0);
            let p = ui.painter();
            paragraph(p, Side::Left, o.x + 40.0, o.y + first - 8.0, shape.text, 100, &entry.message, self.message(), t.text());
            let below = o.y + first - 8.0 + 16.0 * shape.lines as f32 + 3.0 + 6.5;
            line(p, Side::Left, o.x + 40.0, below, shape.text, &context, theme::CAPTION, t.secondary());
            if entry.count > 1 { ink::number(p, Side::Right, o.x + shape.before_button, o.y + first, &self.count(), theme::CALLOUT, t.secondary()); }
        });
        if entry.count > 1 {
            let w = ink::width(ui.painter(), &self.count(), theme::CALLOUT);
            let text = format!("Happened {} times", entry.count);
            let place = at(o, shape.before_button - w, first - 8.0, w, 16.0);
            let r = spoken(ui, place, Role::Label, &text);
            ink::help(r, &text);
        }
        if let Some((action, button)) = self.button() {
            let w = button.width(ui.painter());
            if button.at(ui, at(o, place.width() - 10.0 - w, first - 13.0, w, 26.0)).clicked() { *self.act = Some(Act::Do(action, entry.clip_id)) }
        }
        let mut height = shape.height;
        if self.is_open && opens {
            let r = selectable(ui, at(o, 40.0, height, 0.0, 0.0).min, place.width() - 54.0, &entry.detail, theme::CALLOUT, theme::mono(theme::CALLOUT, t.secondary()));
            height += r.height() + 14.0;
        }
        let whole = Rect::from_min_size(o, vec2(place.width(), height));
        let hover = spring(ui.ctx(), ui.scope_id().with("hover"), ui.rect_contains_pointer(whole) as u8 as f32, PRESS);
        let fill = if self.is_open { t.raised() } else { t.primary(0.05 * hover) };
        ui.painter().set(back, Shape::rect_filled(whole, 10.0, fill));
        height
    }
}

/// When, from which part, and about which file when the message leaves it out.
fn context(entry: &LogEntry, now: Timestamp) -> String {
    let when = entry.at.map(|at| dates::logged(dates::local(at), dates::local(now)));
    let file = (!entry.filename.is_empty() && !entry.message.contains(&entry.filename)).then(|| entry.filename.clone());
    [when, Some(entry.source_name().into()), file].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn filters_work_together_and_the_file_name_is_said_once() {
        let entry = LogEntry::read(&json!({"id": 1, "level": "error", "source": "media", "message": "“a.mp4” could not be read.", "filename": "a.mp4", "detail": "moov atom missing"})).unwrap();
        let with = |level, source: Option<&str>, find: &str| matches(&entry, &State { level, source: source.map(Into::into), find: find.into(), ..State::default() });
        assert!(with(None, None, "") && with(Some("error"), Some("media"), "MOOV") && with(None, None, "A.MP4"));
        assert!(!with(Some("info"), None, "") && !with(None, Some("models"), "") && !with(None, None, "disk"));
        let now = Timestamp::UNIX_EPOCH;
        assert_eq!(context(&entry, now), "Video and audio");
        assert_eq!(context(&LogEntry { message: "Slow".into(), ..entry }, now), "Video and audio · a.mp4");
    }
}
