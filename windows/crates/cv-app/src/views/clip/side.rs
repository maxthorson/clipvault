//! The column beside the video: what was said, or everything known about the
//! recording.
use super::{super::SCROLL_BAR, State as Page};
use crate::{
    controls::{Button, Kind, Size, segments}, dates, icons, ink::{self, Side, line, pressable, spoken, state},
    model::{Destination, Effect, Model}, records::{Clip, Speech}, theme::{self, Theme, alpha},
};
use eframe::egui::{Align, Pos2, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, pos2, style::ScrollAnimation, vec2};

#[derive(Default)]
pub struct State {
    details: bool,
    /// Where each line begins, for this many lines at this width.
    rows: Option<(usize, f32, Vec<f32>)>,
    /// The line being said, or the last one that was.
    line: Option<usize>,
    /// The words searched for, and where they were said.
    phrase: Option<(String, usize, Option<f64>)>,
    bar: bool,
}

pub fn show(ui: &mut Ui, model: &mut Model, page: &mut Page, clip: &Clip, all: Rect) {
    ui.painter().rect_filled(all, 0.0, Theme::of(ui.ctx()).raised());
    ui.scope_builder(UiBuilder::new().id_salt("choice").max_rect(all.shrink(16.0)), |ui| {
        segments(ui, all.width() - 32.0, &[(false, "Transcript"), (true, "Details")], &mut page.side.details)
    });
    let mut top = all.top() + 66.0;
    let mut to = None;
    if !page.side.details && model.destination == Destination::Search && let Some(start) = phrase(&mut page.side, clip, &model.search_text) {
        let text = format!("Play matching phrase at {}", dates::clock(start));
        let place = Rect::from_min_size(pos2(all.left() + 16.0, top), vec2(all.width() - 32.0, 32.0));
        if Button::new(&text, Kind::Primary).icon(icons::PLAY).at(ui, place).clicked() { to = Some(start) }
        top += 44.0;
    }
    let details = page.side.details;
    let time = page.time();
    let width = all.width() - if page.side.bar { SCROLL_BAR } else { 0.0 };
    let below = Rect::from_min_max(pos2(all.left(), top), all.max);
    ui.scope_builder(UiBuilder::new().id_salt(("side", details)).max_rect(below), |ui| {
        let out = ScrollArea::vertical().id_salt((clip.id, details)).auto_shrink(false).show_viewport(ui, |ui, view| {
            let o = ui.max_rect().min;
            let (height, asked) = if details { known(ui, model, clip, o, width) } else { transcript(ui, &mut page.side, clip, o, width, view, time) };
            to = to.or(asked);
            ui.set_min_size(vec2(below.width(), height));
        });
        let bar = out.content_size.y > out.inner_rect.height() + 0.5;
        if std::mem::replace(&mut page.side.bar, bar) != bar { ui.ctx().request_repaint() }
    });
    if let Some(to) = to { page.seek(to) }
}

/// Looked up once, because reading a whole transcript for every frame is slow.
fn phrase(side: &mut State, clip: &Clip, words: &str) -> Option<f64> {
    if side.phrase.as_ref().is_none_or(|(w, n, _)| w != words || *n != clip.speech.len()) {
        side.phrase = Some((words.to_owned(), clip.speech.len(), clip.matching_passage(words).map(|s| s.start)));
    }
    side.phrase.as_ref().and_then(|p| p.2)
}

// ---- Transcript ------------------------------------------------------------

fn transcript(ui: &mut Ui, side: &mut State, clip: &Clip, o: Pos2, w: f32, view: Rect, time: f64) -> (f32, Option<f64>) {
    let t = Theme::of(ui.ctx());
    if !clip.speech.is_empty() { return lines(ui, side, &clip.speech, o, w, view, time) }
    if clip.transcript.is_empty() {
        let (x, y) = (o.x + w / 2.0, o.y + 115.0);
        icons::CAPTIONS.paint(ui.painter(), pos2(x, y + 15.0), 28.0, t.secondary());
        for (text, kind, color, at) in [
            ("No speech detected", theme::HEADLINE, t.text(), y + 49.0),
            ("No timed speech was found in the indexed audio.", theme::CAPTION, t.secondary(), y + 73.5),
        ] {
            let r = line(ui.painter(), Side::Center, x, at, w - 16.0, text, kind, color);
            spoken(ui, r, Role::Label, text);
        }
        return (300.0, None)
    }
    let mut format = theme::format(theme::BODY, t.text());
    format.line_height = Some(theme::BODY.line_height() + 5.0);
    let r = ink::selectable(ui, o + vec2(20.0, 20.0), w - 40.0, &clip.transcript, theme::BODY, format);
    (r.bottom() - o.y + 20.0, None)
}

/// Between the lines of one passage.
const LEAD: f32 = 3.0;
/// From the row's left edge to its words.
const INSET: f32 = 10.0 + 38.0 + 11.0;

fn channel(speech: &[Speech], i: usize) -> Option<&str> {
    let now = speech[i].channel.as_str();
    (!now.is_empty() && (i == 0 || speech[i - 1].channel != now)).then_some(now)
}

fn lines(ui: &mut Ui, side: &mut State, speech: &[Speech], o: Pos2, w: f32, view: Rect, time: f64) -> (f32, Option<f64>) {
    let t = Theme::of(ui.ctx());
    let room = w - 16.0 - INSET - 10.0;
    if side.rows.as_ref().is_none_or(|(n, width, _)| *n != speech.len() || *width != w) {
        let mut top = 0.0;
        let mut tops = vec![0.0];
        for (i, s) in speech.iter().enumerate() {
            let words = ink::spaced(ui.painter(), room, LEAD, &s.text, theme::CALLOUT, t.text());
            top += 18.0 + ink::spaced_height(&words, LEAD, theme::CALLOUT) + if channel(speech, i).is_some() { 16.0 } else { 0.0 } + 2.0;
            tops.push(top);
        }
        side.rows = Some((speech.len(), w, tops));
    }
    let Some((_, _, tops)) = &side.rows else { return (0.0, None) };
    let row = |i: usize| Rect::from_min_max(pos2(o.x + 8.0, o.y + tops[i]), pos2(o.x + w - 8.0, o.y + tops[i + 1] - 2.0));
    let bottom = tops[speech.len()] - 2.0;

    // Follow playback, but never pull the page away from someone reading it.
    let now = speech.iter().rposition(|s| s.start <= time);
    let reading = ui.rect_contains_pointer(Rect::from_min_size(o, vec2(w, bottom + 16.0)));
    if std::mem::replace(&mut side.line, now) != now && !reading && let Some(i) = now {
        let motion = if t.reduce_motion { ScrollAnimation::none() } else { ScrollAnimation::duration(0.35) };
        ui.scroll_to_rect_animation(row(i), Some(Align::Center), motion);
    }

    let mut asked = None;
    // A little more than what is visible, so Tab can reach the next line.
    let first = tops.partition_point(|top| *top < view.top() - 60.0).saturating_sub(1);
    for (i, s) in speech.iter().enumerate().skip(first).take_while(|(i, _)| tops[*i] < view.bottom() + 60.0) {
        let (rect, clock) = (row(i), dates::clock(s.start));
        let r = ui.interact(rect, ui.scope_id().with(("line", i)), Sense::click());
        let r = state(r, Role::Button, &format!("{clock}, {}", s.text), None, true);
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_description("Seeks video to this passage"));
        if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(rect.expand(24.0), None) }
        let active = time >= s.start && time < s.end;
        pressable(ui, &r, 1.0, |ui, down| {
            ui.set_opacity(1.0 - 0.25 * down);
            let p = ui.painter();
            if active { p.rect_filled(rect, 8.0, alpha(t.accent(), 0.13)); }
            let mut y = rect.top() + 9.0;
            ink::number(p, Side::Left, rect.left() + 10.0, y + 8.5, &clock, theme::CAPTION.weight(500.0), if active { t.text() } else { t.secondary() });
            if let Some(name) = channel(speech, i) {
                line(p, Side::Left, rect.left() + INSET, y + 6.5, room, name, theme::CAPTION.weight(600.0), t.secondary());
                y += 16.0;
            }
            ink::place(p, pos2(rect.left() + INSET, y), ink::spaced(p, room, LEAD, &s.text, theme::CALLOUT, t.text()), theme::CALLOUT, t.text());
        });
        if r.clicked() { asked = Some(s.start) }
    }
    (bottom + 16.0, asked)
}

// ---- Details ---------------------------------------------------------------

/// Everything in the column as plain text.
fn as_text(clip: &Clip) -> String {
    clip.property_groups.iter().map(|g| {
        std::iter::once(g.title.clone()).chain(g.fields.iter().map(|f| format!("{}  {}", f.label, f.value))).collect::<Vec<_>>().join("\n")
    }).collect::<Vec<_>>().join("\n\n")
}

fn known(ui: &mut Ui, model: &mut Model, clip: &Clip, o: Pos2, width: f32) -> (f32, Option<f64>) {
    let t = Theme::of(ui.ctx());
    let (x, w) = (o.x + 16.0, width - 32.0);
    let mut y = o.y + 16.0;
    let copy = Button::new("Copy details", Kind::Secondary).size(Size::Small).icon(icons::COPY);
    let wide = copy.width(ui.painter());
    if copy.at(ui, Rect::from_min_size(pos2(x + w - wide, y), vec2(wide, Size::Small.height()))).clicked() { model.effects.push(Effect::Copy(as_text(clip))) }
    y += Size::Small.height();

    let mut asked = None;
    let heading = |ui: &Ui, y: f32, text: &str| {
        let r = line(ui.painter(), Side::Left, x, y + 8.0, w, text, theme::HEADLINE, t.text());
        spoken(ui, r, Role::Heading, text);
    };
    if !clip.landmarks.is_empty() || !clip.recorder_markers.is_empty() {
        y += 18.0;
        heading(ui, y, "Jump to");
        y += 16.0;
        for (i, mark) in clip.recorder_markers.iter().chain(&clip.landmarks).enumerate() {
            y += 7.0;
            let rect = Rect::from_min_size(pos2(x, y), vec2(w, 16.0));
            let clock = dates::clock(mark.start);
            let r = ui.interact(rect.expand2(vec2(0.0, 3.0)), ui.scope_id().with(("mark", i)), Sense::click());
            let r = state(r, Role::Button, &format!("{}, {clock}", mark.name), None, true);
            pressable(ui, &r, 1.0, |ui, down| {
                ui.set_opacity(1.0 - 0.25 * down);
                let p = ui.painter();
                icons::PLAY.paint(p, pos2(x + 5.0, y + 8.0), 10.0, t.accent());
                let end = ink::number(p, Side::Right, x + w, y + 8.0, &clock, theme::BODY, t.secondary());
                line(p, Side::Left, x + 18.0, y + 8.0, end.left() - x - 26.0, &mark.name, theme::BODY, t.text());
            });
            if r.clicked() { asked = Some(mark.start) }
            y += 16.0;
        }
    }
    for group in &clip.property_groups {
        y += 18.0;
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, 1.0)), 0.0, t.hairline());
        y += 11.0;
        heading(ui, y, &group.title);
        y += 16.0;
        for field in &group.fields {
            y += 10.0;
            let label = line(ui.painter(), Side::Left, x, y + 7.5, w * 0.6, &field.label, theme::CALLOUT, t.text());
            spoken(ui, label, Role::Label, &field.label);
            y = ink::selectable_right(ui, x + w, y, x + w - label.right() - 8.0, &field.value, theme::CALLOUT, t.secondary()).bottom().max(y + 15.0);
        }
    }
    (y + 16.0 - o.y, asked)
}
