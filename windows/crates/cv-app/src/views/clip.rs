//! ClipDetailView: one clip's page. The video with its controls, moments and
//! tracks on the left, and the transcript or details beside them.
//!
//! `playback.rs` holds the player, its keys, the controls and full screen.
//! `side.rs` is the column on the right.
mod playback;
mod side;

pub use playback::{State, full_screen};

use super::{Cx, EDGE, cards, shell};
use crate::{
    controls::{Button, IconButton, Kind, Size, event_bar}, dates, icons, ink::{self, Side, at, line, pressable, spoken, state}, model::Model,
    records::{Clip, EventStyle, Moment}, theme::{self, Theme},
};
use eframe::egui::{Color32, Context, Key, Modifiers, Pos2, Rect, Role, Sense, Ui, UiBuilder, pos2, vec2};

const SIDE: f32 = 320.0;
/// Between the parts of the page.
const GAP: f32 = 20.0;

/// What a click or a key asks for, done once the page is drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act { Back, Favorite, Reveal, Export }

pub fn show(ui: &mut Ui, cx: &mut Cx, page: &mut State) {
    // Taken out for the frame. A long transcript is too much to copy each time.
    let Some(clip) = cx.model.selected_clip.take() else { return };
    let back = shell::title(cx.model).to_owned();
    let picture = page.frame(ui.ctx(), &clip, cx.model.settings.player_volume);
    let mut act = shortcuts(ui.ctx());
    if page.keys(ui.ctx(), &clip) { act = Some(Act::Back) }

    let all = ui.max_rect();
    let main = Rect::from_min_max(all.min, pos2(all.right() - SIDE - 1.0, all.bottom()));
    ui.painter().rect_filled(Rect::from_min_max(main.right_top(), pos2(main.right() + 1.0, all.bottom())), 0.0, Theme::of(ui.ctx()).hairline());
    let mut scroll = std::mem::take(&mut page.scroll);
    ui.scope_builder(UiBuilder::new().id_salt("clip-main").max_rect(main), |ui| {
        ui.set_clip_rect(main.intersect(ui.clip_rect()));
        scroll.show(ui, "clip", |ui, o, w, _| {
            let mut y = o.y + EDGE;
            act = act.or(header(ui, &clip, &back, pos2(o.x, y), w));
            y += 32.0 + GAP;
            y += title(ui, &clip, pos2(o.x, y), w) + GAP;
            let video = at(o, 0.0, y - o.y, w, (w * 9.0 / 16.0).round());
            page.video(ui, cx.thumbs, &clip, video, picture, 14.0);
            y = video.bottom() + GAP;
            page.controls(ui, &clip, cx.model, pos2(o.x, y), w);
            y += playback::CONTROLS + GAP;
            y += moments(ui, page, &clip, pos2(o.x, y), w) + GAP;
            y += tracks(ui, page, &clip, pos2(o.x, y), w);
            // Clips indexed by older versions only have a written description.
            if clip.hud_available.is_none() && !clip.summary.is_empty() {
                let color = Theme::of(ui.ctx()).secondary();
                y = ink::selectable(ui, pos2(o.x, y + GAP), w, &clip.summary, theme::CALLOUT, theme::format(theme::CALLOUT, color)).bottom();
            }
            y - o.y
        });
    });
    page.scroll = scroll;

    let beside = Rect::from_min_max(pos2(main.right() + 1.0, all.top()), all.max);
    ui.scope_builder(UiBuilder::new().id_salt("clip-side").max_rect(beside), |ui| {
        ui.set_clip_rect(beside.intersect(ui.clip_rect()));
        side::show(ui, cx.model, page, &clip, beside);
    });

    if act != Some(Act::Back) { cx.model.selected_clip = Some(clip) }
    run(cx.model, act);
}

fn run(model: &mut Model, act: Option<Act>) {
    let Some((id, act)) = model.selected_clip.as_ref().map(|c| c.id).zip(act) else { return };
    match act {
        Act::Back => {}
        Act::Favorite => model.toggle_favorite(id),
        Act::Reveal => model.reveal(id),
        Act::Export => if let Some(clip) = model.selected_clip.clone() { model.export(&clip) },
    }
}

fn shortcuts(ctx: &Context) -> Option<Act> {
    if ctx.memory(|m| m.top_modal_layer()).is_some() { return None }
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::COMMAND, Key::D) { Some(Act::Favorite) } else if i.consume_key(Modifiers::COMMAND, Key::E) { Some(Act::Export) } else { None }
    })
}

fn header(ui: &mut Ui, clip: &Clip, back: &str, o: Pos2, w: f32) -> Option<Act> {
    let (star, tint, tip) = cards::favorite_look(clip.favorite, Theme::of(ui.ctx()).text());
    let (tip, leave) = (format!("{tip} (Ctrl+D)"), format!("Back to {back} (Esc)"));
    let mut act = None;
    let height = Size::Regular.height();
    let (share, folder, favorite) = (
        Button::new("Export", Kind::Secondary).icon(icons::EXPORT).help("Export the original file (Ctrl+E)"),
        Button::new("Show in File Explorer", Kind::Secondary).icon(icons::FOLDER),
        Button::new(if clip.favorite { "Favorited" } else { "Favorite" }, Kind::Secondary).icon(star).tint(tint).help(&tip),
    );
    let way = |text| Button::new(text, Kind::Secondary).icon(icons::BACK).help(&leave);
    let whole = way(back).width(ui.painter());
    let fixed = share.width(ui.painter()) + favorite.width(ui.painter()) + 24.0;
    // In a narrow window the long name becomes its symbol, and the name of a
    // folder loses its middle.
    let short = whole + fixed + folder.width(ui.painter()) > w;
    let beside = if short { height } else { folder.width(ui.painter()) };
    let words = ink::width(ui.painter(), back, Size::Regular.text());
    let name = ink::middle(ui.painter(), back, Size::Regular.text(), words - (whole + fixed + beside - w).max(0.0));
    let first = way(&name);
    let rect = Rect::from_min_size(o, vec2(first.width(ui.painter()), height));
    if first.at(ui, rect).clicked() { act = Some(Act::Back) }

    let mut right = o.x + w;
    let mut place = |width: f32| { right -= width + 8.0; Rect::from_min_size(pos2(right + 8.0, o.y), vec2(width, height)) };
    let rect = place(share.width(ui.painter()));
    if share.at(ui, rect).clicked() { act = Some(Act::Export) }
    let rect = place(beside);
    let r = if short { IconButton::new(icons::FOLDER, "Show in File Explorer").at(ui, rect) } else { folder.at(ui, rect) };
    if r.clicked() { act = Some(Act::Reveal) }
    let rect = place(favorite.width(ui.painter()));
    if favorite.at(ui, rect).clicked() { act = Some(Act::Favorite) }
    act
}

fn title(ui: &mut Ui, clip: &Clip, o: Pos2, w: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let r = ink::wide_selectable(ui, o, w, &clip.card.title, theme::heading::LARGE, t.text(), 2);
    let height = r.rect.height();
    ink::help(r, &clip.filename);
    let map = clip.map_label();
    let date = clip.card.recorded.map_or("Date unknown".into(), dates::long_day_and_time);
    let under = [&clip.game, &map, &date].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · ");
    let r = line(ui.painter(), Side::Left, o.x, o.y + height + 4.0 + 7.5, w, &under, theme::CALLOUT, t.secondary());
    spoken(ui, r, Role::Label, &under);
    height + 4.0 + 15.0
}

/// What the engine could not find, or a button for each thing that happened.
fn moments(ui: &mut Ui, page: &mut State, clip: &Clip, o: Pos2, w: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    if clip.moments.is_empty() {
        let text = match clip.hud_available {
            Some(false) => "On-screen text couldn't be read. Check Tesseract, then import this clip again",
            None => "Import this clip again to find its moments",
            Some(true) => "No moments detected in this clip",
        };
        let r = ink::paragraph(ui.painter(), Side::Left, o.x, o.y, w, 3, text, theme::CALLOUT, t.secondary());
        spoken(ui, r, Role::Label, text);
        return r.height()
    }
    let mut y = o.y;
    let styles = EventStyle::used(&clip.moments);
    if styles.len() > 1 {
        let mut x = o.x;
        for style in &styles {
            event_bar(ui.painter(), *style, Rect::from_min_size(pos2(x, y), vec2(4.0, 13.0)), style.color(t));
            x = line(ui.painter(), Side::Left, x + 10.0, y + 6.5, w, style.name(), theme::CAPTION, t.secondary()).right() + 14.0;
        }
        let names = styles.iter().map(|s| s.name()).collect::<Vec<_>>().join(", ");
        spoken(ui, Rect::from_min_max(pos2(o.x, y), pos2(x, y + 13.0)), Role::Label, &names);
        y += 25.0;
    }
    let columns = (((w + 8.0) / 180.0) as usize).max(1);
    let width = (w - 8.0 * (columns - 1) as f32) / columns as f32;
    for (i, m) in clip.moments.iter().enumerate() {
        let place = at(pos2(o.x, y), (i % columns) as f32 * (width + 8.0), (i / columns) as f32 * 44.0, width, 36.0);
        if chip(ui, m, i, place, page.time()) { page.seek(m.start - 1.5) }
    }
    y - o.y + clip.moments.len().div_ceil(columns) as f32 * 44.0 - 8.0
}

fn chip(ui: &mut Ui, m: &Moment, index: usize, rect: Rect, now: f64) -> bool {
    let t = Theme::of(ui.ctx());
    let time = dates::clock(m.start);
    let (tip, whose) = match m.scope.as_str() { "" => (m.title.as_str(), ""), "player" => ("Your moment", ", you"), _ => ("Match event", ", match") };
    let r = ui.interact(rect, ui.scope_id().with(("moment", index)), Sense::click());
    let r = state(r, Role::Button, &format!("{} at {time}{whose}", m.title), None, true);
    if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(rect.expand(24.0), None) }
    let fill = if now >= m.start && now < m.end { 0.14 } else if r.hovered() { 0.09 } else { 0.045 };
    pressable(ui, &r, 0.98, |ui, down| {
        ui.set_opacity(1.0 - 0.15 * down);
        let (p, y) = (ui.painter(), rect.center().y);
        p.rect_filled(rect, 10.0, t.primary(fill));
        if t.contrast { ink::outline(p, rect, 10.0, t.primary(0.5)) }
        event_bar(p, m.style(), Rect::from_center_size(pos2(rect.left() + 14.0, y), vec2(4.0, 20.0)), m.style().color(t));
        let end = ink::number(p, Side::Right, rect.right() - 12.0, y, &time, theme::CALLOUT, t.secondary());
        line(p, Side::Left, rect.left() + 26.0, y, end.left() - rect.left() - 40.0, &m.title, theme::CALLOUT_MEDIUM, t.text());
    });
    ink::help(r, tip).clicked()
}

/// A button for each audio track, and what is known about them.
fn tracks(ui: &mut Ui, page: &mut State, clip: &Clip, o: Pos2, w: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let count = page.track_count();
    let (mut x, mut y) = (o.x, o.y);
    for i in 0..count {
        let name = clip.audio_tracks.get(i).cloned().unwrap_or_else(|| format!("Track {}", i + 1));
        let muted = page.is_muted(i);
        let tip = format!("{} {name}", if muted { "Unmute" } else { "Mute" });
        let (icon, tint) = if muted { (icons::MUTED_FILL, t.secondary()) } else { (icons::SPEAKER_FILL, t.accent()) };
        let button = Button::new(&name, Kind::Secondary).size(Size::Small).icon(icon).tint(tint).struck(muted).help(&tip);
        let width = button.width(ui.painter());
        if x > o.x && x + width > o.x + w { (x, y) = (o.x, y + Size::Small.height() + 8.0) }
        let r = ui.push_id(("track", i), |ui| button.at(ui, Rect::from_min_size(pos2(x, y), vec2(width, Size::Small.height())))).inner;
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_value(if muted { "Muted" } else { "Playing" }));
        if r.clicked() { page.mute(i, !muted) }
        x += width + 10.0;
    }
    if count > 0 { y += Size::Small.height() }
    let known = clip.hud_available.is_some();
    let (text, color): (String, Color32) = if page.is_open() && !clip.audio_tracks.is_empty() && count != clip.audio_tracks.len() {
        ("Playback track count differs from the recording. Recheck the source file.".into(), t.pick(0xC25E00, 0xFF9F0A))
    } else if known && count == 1 {
        ("This clip has one mixed audio track".into(), t.secondary())
    } else if known && count == 2 {
        ("This clip has 2 audio tracks".into(), t.secondary())
    } else { return y - o.y };
    if count > 0 { y += 6.0 }
    let r = line(ui.painter(), Side::Left, o.x, y + 6.5, w, &text, theme::CAPTION, color);
    spoken(ui, r, Role::Label, &text);
    y + 13.0 - o.y
}
