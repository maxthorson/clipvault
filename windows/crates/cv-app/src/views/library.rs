//! LibraryView: all clips, or one folder's, by month. Only the rows on screen
//! are drawn, so ten thousand clips scroll like ten.
use super::{Cx, EDGE, SCROLL_BAR, cards::{self, Act, Grid, card, favorite_look}, import};
use crate::{
    controls::{self, Button, IconButton, Kind, MenuItem, Pill, Size, menu, panel, strip}, dates, icons,
    ink::{self, Side, at, line, outline, plural, pressable, spoken, state}, model::{Destination, Model}, records::Clip, theme::{self, Theme},
};
use eframe::egui::{Id, Pos2, Rect, Role, ScrollArea, Sense, Ui, pos2, vec2};
use std::collections::BTreeMap;

const CLIPS: (&str, &str) = ("clip", "clips");
const GAP: f32 = 22.0;
const ROW_GAP: f32 = 28.0;

#[derive(Default)]
pub struct State { game: Option<String>, layout: Layout, waiting: Option<f64>, page: Option<Destination> }

/// The page worked out once for each new list of clips or filter.
#[derive(Default, Debug)]
struct Layout { of: Option<(Destination, u64, Option<String>)>, games: Vec<(String, usize)>, months: Vec<Month>, shown: usize, featured: Option<usize> }
#[derive(Debug)]
struct Month { title: String, clips: Vec<usize> }

impl Layout {
    fn new(clips: &[Clip], game: Option<&str>) -> Self {
        let mut games = BTreeMap::<&str, usize>::new();
        for c in clips { *games.entry(&c.game).or_default() += 1 }
        let mut games: Vec<(String, usize)> = games.into_iter().map(|(g, n)| (g.to_owned(), n)).collect();
        // Most recorded first, so the usual games never need scrolling.
        games.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut shown: Vec<usize> = (0..clips.len()).filter(|&i| game.is_none_or(|g| clips[i].game == g)).collect();
        let newest = |i: &usize| std::cmp::Reverse((clips[*i].recorded_at.as_str(), clips[*i].id));
        // The clip with the most of your own kills, when one stands out.
        let featured = (shown.len() > 6).then(|| shown.iter().copied().max_by_key(|&i| (clips[i].card.kills, clips[i].recorded_at.as_str())))
            .flatten().filter(|&i| clips[i].card.kills > 1);
        shown.sort_by_key(newest);
        let count = shown.len();
        // Newest month first. Clips without a capture time go last.
        let mut months = BTreeMap::<std::cmp::Reverse<&str>, Vec<usize>>::new();
        for i in shown {
            let month = if clips[i].card.recorded.is_some() { clips[i].recorded_at.get(..7).unwrap_or("") } else { "" };
            months.entry(std::cmp::Reverse(month)).or_default().push(i);
        }
        let months = months.into_values().map(|ids| Month { title: clips[ids[0]].card.recorded.map_or("Date unknown".into(), dates::month), clips: ids }).collect();
        Self { of: None, games, months, shown: count, featured }
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let page = cx.model.destination;
    let new = state.page.replace(page) != Some(page);
    if new { (state.game, state.waiting) = (None, None) }
    let mut area = ScrollArea::vertical().id_salt("library").auto_shrink(false);
    if new { area = area.vertical_scroll_offset(0.0) }
    area.show_viewport(ui, |ui, view| content(ui, cx, state, view));
}

fn content(ui: &mut Ui, cx: &mut Cx, state: &mut State, view: Rect) {
    let t = Theme::of(ui.ctx());
    let folder_id = if let Destination::Folder(id) = cx.model.destination { Some(id) } else { None };
    let title = folder_id.map_or("All clips", |id| cx.model.folder_name(id)).to_owned();
    // Page coordinates start at the top of the scrolled content.
    let o = ui.max_rect().min;
    let width = ui.max_rect().width() - 2.0 * EDGE - SCROLL_BAR;
    let left = o.x + EDGE;
    let loaded = cx.model.page_loaded();

    if loaded {
        // A game whose last clip is gone leaves no filter behind.
        if state.game.as_ref().is_some_and(|g| !cx.model.clips.iter().any(|c| c.game == *g)) { state.game = None }
        let key = (cx.model.destination, cx.model.clips_version, state.game.clone());
        if state.layout.of.as_ref() != Some(&key) { state.layout = Layout { of: Some(key), ..Layout::new(&cx.model.clips, state.game.as_deref()) } }
    }

    let mut y = EDGE;
    let mut right = left + width;
    if folder_id.is_none() { right = import::button(ui, cx.model, pos2(right, o.y + y)) - 16.0 }
    let count = loaded.then(|| plural(state.layout.shown, "clip", "clips"));
    cards::title(ui, pos2(left, o.y + y), right, &title, count.as_deref());
    y += 32.0 + GAP;

    if cx.model.is_indexing {
        banner(ui, cx.model, Rect::from_min_size(pos2(left, o.y + y), vec2(width, BANNER)));
        y += BANNER + GAP;
    }
    if !loaded {
        waiting(ui, cx, state, pos2(left + width / 2.0, o.y + y));
        ui.set_min_size(vec2(ui.max_rect().width(), y + 300.0));
        return;
    }
    state.waiting = None;
    let State { game, layout, .. } = state;
    if layout.games.len() > 1 {
        filters(ui, layout, cx.model.clips.len(), game, pos2(left, o.y + y), width);
        y += Pill::HEIGHT + GAP;
    }

    let mut act = None;
    if layout.shown == 0 && !cx.model.is_indexing {
        empty(ui, cx.model, folder_id, Rect::from_min_size(pos2(left, o.y + y), vec2(width, 420.0)));
        y += 420.0;
    } else {
        if let Some(i) = layout.featured {
            let heading = game.as_ref().map_or("Most kills".into(), |g| format!("Most kills in {g}"));
            let (height, chosen) = featured(ui, cx, &heading, i, pos2(left, o.y + y), width);
            act = chosen;
            y += height + GAP;
        }
        let grid = Grid::new(width);
        let current = folder_id.filter(|&id| cx.model.folder(id).is_some_and(|f| f.accepts_clips()));
        // One more row on each side, so Tab has somewhere to go.
        let near = view.expand(grid.card.y + ROW_GAP);
        for month in &layout.months {
            if y + 20.0 > view.top() && y < view.bottom() {
                let r = ink::wide(ui.painter(), left, o.y + y + 10.0, width - 80.0, &month.title, theme::heading::TITLE2, t.text(), 1);
                spoken(ui, r, Role::Heading, &format!("{}, {}", month.title, plural(month.clips.len(), "clip", "clips")));
                line(ui.painter(), Side::Left, r.right() + 8.0, o.y + y + 12.0, 70.0, &month.clips.len().to_string(), theme::CALLOUT, t.secondary());
            }
            y += 20.0 + ROW_GAP;
            for row in month.clips.chunks(grid.columns) {
                let height = grid.row_height(row.iter().map(|&i| &cx.model.clips[i]));
                if y + height > near.top() && y < near.bottom() {
                    for (column, &i) in row.iter().enumerate() {
                        let place = Rect::from_min_size(pos2(left + column as f32 * (grid.card.x + Grid::GAP), o.y + y), vec2(grid.card.x, height));
                        act = act.or(card(ui, cx.thumbs, place, &cx.model.clips[i], &cx.model.folders, current));
                    }
                }
                y += height + ROW_GAP;
            }
        }
        y -= ROW_GAP;
    }
    ui.set_min_size(vec2(ui.max_rect().width(), y + EDGE));
    if let Some(act) = act { act.run(cx.model) }
}

/// Nothing for a moment, since the engine usually answers at once. Then what
/// it is doing, or why it cannot.
fn waiting(ui: &mut Ui, cx: &mut Cx, state: &mut State, top: Pos2) {
    let model = &mut *cx.model;
    if model.engine_down || !model.page_error.is_empty() {
        let (title, detail) = if model.engine_down { ("The indexing engine is not running", model.status.clone()) }
            else { ("These clips could not be loaded", model.page_error.clone()) };
        controls::empty_state(ui, top.x, top.y + 110.0, icons::WARNING, title, &detail);
        if model.engine_down && !model.can_restart() { return }
        let button = Button::new(if model.engine_down { "Start again" } else { "Try again" }, Kind::Primary);
        let w = button.width(ui.painter());
        if button.at(ui, at(pos2(top.x, top.y), -w / 2.0, 208.0, w, 32.0)).clicked() {
            if model.engine_down { model.restart_engine() } else { model.page_error.clear(); model.refresh() }
        }
        return;
    }
    let now = ui.input(|i| i.time);
    let since = now - *state.waiting.get_or_insert(now);
    if since < 0.3 { ui.ctx().request_repaint_after_secs(0.3 - since as f32); return }
    controls::spinner(ui, pos2(top.x, top.y + 130.0), 20.0);
    let text = if model.is_starting() { "Opening your library…" } else { "Loading clips…" };
    let r = line(ui.painter(), Side::Center, top.x, top.y + 160.0, 400.0, text, theme::CALLOUT, Theme::of(ui.ctx()).secondary());
    spoken(ui, r, Role::Label, text);
}

/// GameFilterBar: as many whole games as fit. The rest stay one click away.
fn filters(ui: &mut Ui, layout: &Layout, total: usize, game: &mut Option<String>, o: Pos2, width: f32) {
    let games = &layout.games;
    let mut chosen = None;
    let pill = |i: usize| Pill { title: &games[i].0, count: Some(games[i].1), unit: CLIPS, selected: game.as_ref() == Some(&games[i].0), menu: false };
    let all = || Pill { title: "All", count: Some(total), unit: CLIPS, selected: game.is_none(), menu: false };
    let more = |limit: usize| {
        let hidden = games[limit.min(games.len())..].iter().find(|g| game.as_ref() == Some(&g.0));
        Pill { title: hidden.map_or("More games", |g| &g.0), count: hidden.map(|g| g.1), unit: CLIPS, selected: hidden.is_some(), menu: true }
    };
    let needed = |limit: usize| {
        let p = ui.painter();
        let shown = limit.min(games.len());
        all().width(p) + (0..shown).map(|i| 8.0 + pill(i).width(p)).sum::<f32>() + if shown < games.len() { 8.0 + more(limit).width(p) } else { 0.0 }
    };
    let limit = [8, 6, 5, 4, 3, 2, 1].into_iter().find(|&n| needed(n) <= width).unwrap_or(1).min(games.len());

    let mut x = o.x;
    let mut place = |ui: &mut Ui, pill: Pill| {
        let w = pill.width(ui.painter());
        let r = pill.at(ui, Rect::from_min_size(pos2(x, o.y), vec2(w, Pill::HEIGHT)));
        x += w + 8.0;
        r
    };
    if place(ui, all()).clicked() { chosen = Some(None) }
    for (i, (name, _)) in games.iter().enumerate().take(limit) { if place(ui, pill(i)).clicked() { chosen = Some(Some(name.clone())) } }
    if limit < games.len() {
        let r = place(ui, more(limit));
        menu(&r, "More games", |ui| for (name, count) in &games[limit..] {
            if MenuItem::new(&format!("{name} ({count})")).show(ui).clicked() { chosen = Some(Some(name.clone())) }
        });
    }
    if let Some(chosen) = chosen { *game = chosen }
}

/// FeaturedClip. The whole panel is one button, with the star on top of it.
fn featured(ui: &mut Ui, cx: &mut Cx, heading: &str, index: usize, o: Pos2, width: f32) -> (f32, Option<Act>) {
    let t = Theme::of(ui.ctx());
    let clip = &cx.model.clips[index];
    let thumb = vec2(1.0, 9.0 / 16.0) * ((width - 64.0) / 2.0).clamp(340.0, 520.0);
    let room = width - 40.0 - 24.0 - thumb.x;
    let (size, title_height) = ink::wide_fit(ui.painter(), room, &clip.card.title, 42.0, 0.7, 3);
    // Heading, title, subtitle, at least 12 of space, and Watch.
    let row = thumb.y.max(21.0 + title_height + 21.0 + 24.0 + 34.0);
    let height = 20.0 + row + 20.0 + 44.0 + 6.0 + 15.0 + 20.0;
    let area = Rect::from_min_size(o, vec2(width, height));
    let r = ui.interact(area, Id::unique("featured"), Sense::click());
    let r = state(r, Role::Button, &format!("{heading}: {}, {}, {}", clip.card.title, clip.card.subtitle, clip.card.moments), None, true);
    pressable(ui, &r, 0.98, |ui, down| {
        ui.set_opacity(1.0 - 0.15 * down);
        ui.painter().rect_filled(area, 20.0, t.raised());
        outline(ui.painter(), area, 20.0, t.hairline());
        let picture = Rect::from_min_size(area.min + vec2(20.0, 20.0), thumb);
        cards::thumbnail(ui, cx.thumbs, picture, &clip.thumbnail, 10.0);
        let (p, x, top) = (ui.painter(), picture.right() + 24.0, picture.top());
        line(p, Side::Left, x, top + 7.5, room - 40.0, heading, theme::CALLOUT_MEDIUM, t.secondary());
        let r = ink::wide(p, x, top + 21.0 + ink::wide_line(size) / 2.0, room, &clip.card.title, size, t.text(), 3);
        line(p, Side::Left, x, r.bottom() + 14.0, room, &clip.card.subtitle, theme::CALLOUT, t.secondary());
        let watch = at(pos2(x, top + row - 34.0), 0.0, 0.0, 53.0 + ink::width(p, "Watch", theme::HEADLINE), 34.0);
        p.rect_filled(watch, 17.0, t.accent());
        icons::PLAY.paint(p, pos2(watch.left() + 22.5, watch.center().y), 13.0, t.on_accent());
        line(p, Side::Left, watch.left() + 37.0, watch.center().y, 80.0, "Watch", theme::HEADLINE, t.on_accent());
        let bars = at(area.min, 20.0, 40.0 + row, width - 40.0, 44.0);
        strip(p, bars, 5.0, 5.0, &clip.moments, clip.duration);
        let y = bars.bottom() + 13.5;
        line(p, Side::Left, bars.left(), y, 60.0, "0:00", theme::CALLOUT, t.secondary());
        line(p, Side::Center, bars.center().x, y, width - 200.0, &clip.card.moments, theme::CALLOUT, t.secondary());
        line(p, Side::Right, bars.right(), y, 60.0, &clip.card.duration, theme::CALLOUT, t.secondary());
    });
    let (icon, tint, tip) = favorite_look(clip.favorite, t.secondary());
    let star = IconButton::new(icon, "Favorite").help(tip).size(17.0).color(tint).at(ui, at(area.right_top(), -46.0, 14.0, 32.0, 32.0));
    let act = if star.clicked() { Some(Act::Favorite(clip.id)) } else { r.clicked().then_some(Act::Open(clip.id)) };
    (height, act)
}

/// LibraryEmptyState
fn empty(ui: &mut Ui, model: &mut Model, folder: Option<i64>, rect: Rect) {
    let t = Theme::of(ui.ctx());
    let ready = !model.clips_folder.is_empty();
    let folder = folder.and_then(|id| model.folder(id));
    let (title, detail) = match folder {
        Some(f) if f.is_favorites() => ("No favorites yet".into(), "Press the star on any clip to keep it here."),
        Some(f) if f.accepts_clips() => (format!("{} is empty", f.name), "Use the folder button on any clip to add it here."),
        Some(f) => (format!("{} is empty", f.name), "Matching clips will appear here as they are indexed."),
        None if ready => ("Your library is ready".into(), "Scan the folder to build your private, searchable clip library."),
        None => ("Choose a clips folder".into(), "Add your capture folder in Settings, then Clipvault will index it locally."),
    };
    let icon = folder.map_or(icons::FILM, |f| icons::folder(&f.icon));
    let button = (folder.is_none() && ready).then(|| Button::new("Scan library", Kind::Primary).size(Size::Large).enabled(!model.is_game_running));
    let lines = ink::galley(ui.painter(), detail, theme::CALLOUT, t.text(), 390.0, 4).rows.len() as f32 * theme::CALLOUT.line_height();
    let (x, mut y) = (rect.center().x, rect.center().y - (54.0 + 14.0 + 18.0 + 14.0 + lines + if button.is_some() { 52.0 } else { 0.0 }) / 2.0);
    outline(ui.painter(), Rect::from_min_size(pos2(x - 37.0, y), vec2(74.0, 54.0)), 18.0, t.hairline());
    icon.paint(ui.painter(), pos2(x, y + 27.0), 23.0, t.accent());
    y += 68.0;
    let r = line(ui.painter(), Side::Center, x, y + 9.0, rect.width(), &title, theme::TITLE3.weight(600.0), t.text());
    spoken(ui, r, Role::Heading, &title);
    y += 32.0;
    let r = ink::paragraph(ui.painter(), Side::Center, x, y, 390.0, 4, detail, theme::CALLOUT, t.secondary());
    spoken(ui, r, Role::Label, detail);
    y += lines + 14.0;
    if let Some(button) = button {
        let w = button.width(ui.painter());
        if button.at(ui, Rect::from_min_size(pos2(x - w / 2.0, y), vec2(w, 38.0))).clicked() { model.scan_library() }
    }
}

/// IndexBanner, for the library and Activity.
pub const BANNER: f32 = 78.0;
pub fn banner(ui: &mut Ui, model: &Model, rect: Rect) {
    let t = Theme::of(ui.ctx());
    panel(ui.painter(), rect);
    let y = rect.top() + 24.0;
    let mut room = rect.width() - 32.0 - 24.0;
    if let Some(job) = model.jobs.iter().find(|j| j.processing()) {
        let r = line(ui.painter(), Side::Right, rect.right() - 16.0, y, room / 2.0, &job.filename, theme::CALLOUT, t.secondary());
        room -= r.width() + 16.0;
    }
    icons::WAVEFORM.paint(ui.painter(), pos2(rect.left() + 24.0, y), 15.0, t.text());
    let detail = if model.indexing_detail.is_empty() { "Indexing…" } else { &model.indexing_detail };
    let r = line(ui.painter(), Side::Left, rect.left() + 40.0, y, room, detail, theme::HEADLINE, t.text());
    spoken(ui, r, Role::Label, detail);
    controls::progress(ui, at(rect.min, 16.0, 49.5, rect.width() - 32.0, 6.0), model.index_progress, "Progress through this clip");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clip(id: i64, game: &str, at: &str, kills: usize) -> Clip {
        let events: Vec<_> = (0..kills).map(|i| json!({"start": i, "end": i + 1, "title": "Kill", "kind": "kill", "scope": "player"})).collect();
        Clip::read(&json!({"id": id, "game": game, "recorded_at": at, "duration": 60, "events": events})).unwrap()
    }

    #[test]
    fn months_run_from_newest_to_unknown_and_the_usual_game_comes_first() {
        let clips = vec![
            clip(1, "Harrow", "2026-03-02T10:00:00", 0), clip(2, "Beacon", "2026-05-01T10:00:00", 0), clip(3, "Beacon", "", 0),
            clip(4, "Beacon", "2026-05-09T10:00:00", 3), clip(5, "Harrow", "2026-05-01T10:00:00", 0),
        ];
        let all = Layout::new(&clips, None);
        assert_eq!(all.games, [("Beacon".to_owned(), 3), ("Harrow".to_owned(), 2)]);
        let months: Vec<_> = all.months.iter().map(|m| (m.title.as_str(), m.clips.clone())).collect();
        assert_eq!(months, [("May 2026", vec![3, 4, 1]), ("March 2026", vec![0]), ("Date unknown", vec![2])]);
        assert_eq!((all.shown, all.featured), (5, None), "six clips or fewer have no featured one");
        assert_eq!(Layout::new(&clips, Some("Harrow")).shown, 2);
    }

    #[test]
    fn the_clip_with_most_kills_is_featured_and_a_tie_goes_to_the_newest() {
        let mut clips: Vec<_> = (0..7).map(|i| clip(i, "Harrow", &format!("2026-01-0{}T10:00:00", i + 1), 1)).collect();
        assert_eq!(Layout::new(&clips, None).featured, None, "one kill does not stand out");
        clips[2] = clip(2, "Harrow", "2026-01-03T10:00:00", 4);
        clips[5] = clip(5, "Harrow", "2026-01-06T10:00:00", 4);
        assert_eq!(Layout::new(&clips, None).featured, Some(5));
    }
}
