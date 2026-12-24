//! Activity.swift: what the engine did with each clip, and how to fix the ones
//! that did not finish. Only the rows on screen are drawn.
use super::{Cx, Scroll, cards, library};
use crate::{
    controls::{Button, Kind, Pill, Size, empty_state, page_header_at, spinner}, dates, icons::{self, Icon},
    ink::{self, Side, at, line, paragraph, pressable, selectable, spoken, state, width}, motion::{PRESS, spring, travel},
    records::{EngineAction, Fact, Job, JobActivity, JobGroup, LogEntry}, theme::{self, Theme, Type, alpha, heading},
};
use eframe::egui::{Id, Pos2, Rect, Role, Sense, Shape, Ui, pos2, vec2};
use jiff::Timestamp;

const TITLES: [(JobGroup, &str); 4] = [
    (JobGroup::Running, "Working"), (JobGroup::Attention, "Needs attention"), (JobGroup::Queued, "Waiting"), (JobGroup::Done, "Finished"),
];
const CLIPS: (&str, &str) = ("clip", "clips");
const ROW: f32 = 52.0;
/// Where the text of a row starts: the padding, the picture and a gap.
const TEXT: f32 = 88.0;
const SEMIBOLD: Type = theme::CALLOUT.weight(600.0);

#[derive(Default)]
pub struct State {
    scroll: Scroll,
    filter: Option<JobGroup>,
    expanded: Option<i64>,
    /// The open job as it was when its steps were last asked for.
    asked: Option<Job>,
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let State { scroll, filter, expanded, asked } = state;
    let groups = grouped(&cx.model.jobs);
    let count = |group: JobGroup| groups.iter().find(|g| g.0 == group).map_or(0, |g| g.1.len());
    if filter.is_some_and(|f| count(f) == 0) { *filter = None }
    let open = expanded.and_then(|id| cx.model.jobs.iter().find(|j| j.id == id)).cloned();
    if let Some(job) = &open && asked.as_ref() != Some(job) { cx.model.load_activity(job.id) }
    *asked = open;

    scroll.show(ui, "activity", |ui, o, width, view| {
        let t = Theme::of(ui.ctx());
        let waiting = (count(JobGroup::Queued) > 0).then(|| format!("{} waiting", count(JobGroup::Queued)));
        page_header_at(ui, o + vec2(0.0, 28.0), width, "Activity", waiting.as_deref());
        let mut y = 28.0 + 31.0 + 20.0;
        if cx.model.is_indexing {
            library::banner(ui, cx.model, at(o, 0.0, y, width, library::BANNER));
            y += library::BANNER + 20.0;
        }
        if cx.model.jobs.is_empty() {
            if cx.model.is_indexing { return y }
            empty_state(ui, o.x + width / 2.0, o.y + y + 380.0 / 2.0 - 42.0, icons::TRAY, "Nothing here yet",
                "Scan your library and each clip will show what was read, how long it took and what was found.");
            return y + 380.0;
        }

        let mut x = 0.0;
        let all = cx.model.jobs.len();
        for (group, title, n) in std::iter::once((None, "All", all)).chain(groups.iter().map(|(g, jobs)| (Some(*g), name(*g), jobs.len()))) {
            let pill = Pill { title, count: Some(n), unit: CLIPS, selected: *filter == group, menu: false };
            let w = pill.width(ui.painter());
            if pill.at(ui, at(o, x, y, w, Pill::HEIGHT)).clicked() { *filter = group }
            x += w + 8.0;
        }
        y += Pill::HEIGHT + 8.0;

        // One more row on each side, so Tab has somewhere to go.
        let near = view.expand(ROW);
        let mut act = None;
        for (group, jobs) in groups.iter().filter(|g| filter.is_none_or(|f| f == g.0)) {
            y += 22.0;
            let r = ink::wide(ui.painter(), o.x, o.y + y + 9.0, width, name(*group), heading::TITLE3, t.text(), 1);
            spoken(ui, r, Role::Heading, name(*group));
            y += 18.0 + 8.0;
            for &i in jobs {
                let job = &cx.model.jobs[i];
                let is_open = *expanded == Some(job.id);
                if !is_open && (y + ROW < near.top() || y > near.bottom()) { y += ROW; continue }
                let activity = cx.model.job_activity.as_ref().filter(|a| is_open && a.0 == job.id).map(|a| &a.1);
                let mut row = Row { job, activity, is_open, busy: cx.model.is_indexing, now: cx.now, act: &mut act };
                y += ui.push_id(("job", job.id), |ui| row.show(ui, cx.thumbs, at(o, 0.0, y, width, ROW))).inner;
            }
        }
        match act {
            Some(Act::Toggle(id)) => *expanded = if *expanded == Some(id) { None } else { Some(id) },
            Some(Act::Do(action, clip)) => cx.model.perform(action, Some(clip)),
            Some(Act::Open(clip)) => cx.model.open_id(clip),
            Some(Act::Reveal(clip)) => cx.model.reveal(clip),
            None => {}
        }
        y
    });
}

fn name(group: JobGroup) -> &'static str { TITLES.iter().find(|t| t.0 == group).unwrap().1 }

/// The groups that have clips, as places in `jobs`. Finished clips run from the
/// newest to the oldest.
fn grouped(jobs: &[Job]) -> Vec<(JobGroup, Vec<usize>)> {
    TITLES.into_iter().filter_map(|(group, _)| {
        let mut rows: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].group() == group).collect();
        if group == JobGroup::Done { rows.sort_by_key(|&i| std::cmp::Reverse((jobs[i].finished_at, jobs[i].id))) }
        (!rows.is_empty()).then_some((group, rows))
    }).collect()
}

enum Act { Toggle(i64), Do(EngineAction, i64), Open(i64), Reveal(i64) }

struct Row<'a> { job: &'a Job, activity: Option<&'a JobActivity>, is_open: bool, busy: bool, now: Timestamp, act: &'a mut Option<Act> }

impl Row<'_> {
    /// Draws the row from the top of `rect` and returns its whole height.
    fn show(&mut self, ui: &mut Ui, thumbs: &mut crate::thumbs::Thumbs, rect: Rect) -> f32 {
        let (t, job) = (Theme::of(ui.ctx()), self.job);
        let trouble = job.group() == JobGroup::Attention && job.state != "cancelled";
        let summary = job.summary(self.now);
        let text = if trouble && !job.help.is_empty() { &job.help } else { &summary };
        let action = job.can_retry().then(|| job.action.unwrap_or(EngineAction::RetryClip));
        let button = action.map(|a| Button::new(a.title(), Kind::Secondary).size(Size::Small).enabled(!self.busy || a != EngineAction::RetryClip));

        let arrow = rect.right() - 14.0;
        let after = rect.right() - 32.5;
        let heading_right = button.map_or(after, |b| after - b.width(ui.painter()) - 14.0);
        let x = rect.left() + TEXT;
        let room = heading_right - 8.0 - x;
        let rows = if self.is_open { ink::galley(ui.painter(), text, theme::CALLOUT, t.text(), room - 22.0, 100).rows.len() } else { 1 };
        // The title, a gap and the summary, beside a picture 36 high.
        let block = 16.0 + 3.0 + 15.0 * rows as f32;
        let head = block.max(36.0) + 16.0;
        let rect = Rect::from_min_size(rect.min, vec2(rect.width(), head));
        let y = rect.center().y;

        let back = ui.painter().add(Shape::Noop);
        let hit = Rect::from_min_max(rect.min, pos2(heading_right, rect.bottom()));
        let r = ui.interact(hit, ui.scope_id().with("row"), Sense::click());
        let r = state(r, Role::Button, &format!("{}, {summary}", job.title), None, true);
        let (hint, open) = (if self.is_open { "Hides the details" } else { "Shows each step and what was found" }, self.is_open);
        ui.ctx().accesskit_node_builder(r.id, |node| { node.set_description(hint); node.set_expanded(open) });
        if r.gained_focus() && ink::keyboard(ui.ctx()) { ui.scroll_to_rect(rect.expand(24.0), None) }
        if r.clicked() { *self.act = Some(Act::Toggle(job.id)) }

        let top = y - block / 2.0;
        pressable(ui, &r, 1.0, |ui, down| {
            ui.set_opacity(1.0 - 0.3 * down);
            cards::thumbnail(ui, thumbs, Rect::from_center_size(pos2(rect.left() + 42.0, y), vec2(64.0, 36.0)), &job.thumbnail, 6.0);
            let p = ui.painter();
            line(p, Side::Left, x, top + 8.0, room, &job.title, theme::BODY_MEDIUM, t.text());
            let (icon, color) = match job.group() {
                JobGroup::Done => (icons::CHECK_CIRCLE, t.accent()),
                JobGroup::Running => (icons::WAVEFORM, t.accent()),
                JobGroup::Queued => (icons::CLOCK, t.secondary()),
                JobGroup::Attention if trouble => (icons::WARNING, t.danger()),
                JobGroup::Attention => (icons::STOPPED, t.secondary()),
            };
            icon.paint(p, pos2(x + 7.0, top + 26.5), 14.5, color);
            paragraph(p, Side::Left, x + 22.0, top + 19.0, room - 22.0, rows, text, theme::CALLOUT, t.secondary());
        });
        let title = at(pos2(x, top), 0.0, 0.0, width(ui.painter(), &job.title, theme::BODY_MEDIUM).min(room), 16.0);
        if ui.rect_contains_pointer(title) { ink::help(r, &job.filename); }

        if let (Some(button), Some(action)) = (button, action) {
            let w = button.width(ui.painter());
            if button.at(ui, Rect::from_center_size(pos2(after - w / 2.0, y), vec2(w, 26.0))).clicked() { *self.act = Some(Act::Do(action, job.clip_id)) }
        }
        let turn = travel(ui.ctx(), ui.scope_id().with("turn"), self.is_open as u8 as f32, PRESS);
        icons::FORWARD.paint_turned(ui.painter(), pos2(arrow, y), 11.0, t.secondary(), turn * std::f32::consts::FRAC_PI_2);

        let mut bottom = rect.bottom();
        if self.is_open {
            bottom = match self.activity {
                Some(activity) => self.detail(ui, activity, pos2(x, bottom + 6.0), rect.right() - 14.0 - x) + 18.0,
                None => { spinner(ui, pos2(x + 8.0, bottom + 14.0 + 8.0), 16.0); bottom + 14.0 + 16.0 + 14.0 }
            };
        }
        let whole = Rect::from_min_max(rect.min, pos2(rect.right(), bottom));
        let hover = spring(ui.ctx(), ui.scope_id().with("hover"), ui.rect_contains_pointer(whole) as u8 as f32, PRESS);
        let fill = if self.is_open { t.raised() } else { t.primary(0.05 * hover) };
        ui.painter().set(back, Shape::rect_filled(whole, 12.0, fill));
        whole.height()
    }

    /// JobDetail. Returns where it ends.
    fn detail(&mut self, ui: &mut Ui, activity: &JobActivity, o: Pos2, width: f32) -> f32 {
        let (t, job) = (Theme::of(ui.ctx()), self.job);
        let mut y = o.y;
        if !activity.stages.is_empty() { y = stages(ui, activity, pos2(o.x, y), width) + 20.0 }
        for (title, facts) in [("What was found", &activity.found), ("Models used", &activity.models)] {
            if !facts.is_empty() { y = self.facts(ui, title, facts, pos2(o.x, y), width) + 20.0 }
        }
        if activity.runs.len() > 1 {
            y = subtitle(ui, "Earlier tries", pos2(o.x, y));
            for run in &activity.runs[1..] {
                let parts = [run.started_at.map(|a| dates::day_and_time(dates::local(a))), Some(run.outcome.replace('_', " ")), run.seconds.map(dates::spoken)];
                let text = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let r = paragraph(ui.painter(), Side::Left, o.x, y, width, 10, &text, theme::CALLOUT, t.secondary());
                spoken(ui, r, Role::Label, &text);
                y += rows_high(ui, &text, theme::CALLOUT, width) + 7.0;
            }
            y += 13.0;
        }
        if !activity.logs.is_empty() {
            y = subtitle(ui, "Log", pos2(o.x, y));
            for entry in activity.logs.iter().take(8) {
                level_icon(ui, entry, pos2(o.x + 7.5, y + 7.5), 14.0);
                let r = paragraph(ui.painter(), Side::Left, o.x + 23.5, y, width - 23.5, 100, &entry.message, theme::CALLOUT, t.text());
                spoken(ui, r, Role::Label, &entry.message);
                y += rows_high(ui, &entry.message, theme::CALLOUT, width - 23.5) + 7.0;
            }
            y += 13.0;
        }

        let mut x = o.x;
        let mut place = |ui: &mut Ui, button: Button| {
            let w = button.width(ui.painter());
            let r = button.at(ui, Rect::from_min_size(pos2(x, y), vec2(w, 26.0)));
            x += w + 8.0;
            r.clicked()
        };
        if job.group() == JobGroup::Done && place(ui, Button::new("Open clip", Kind::Secondary).size(Size::Small).icon(icons::PLAY)) { *self.act = Some(Act::Open(job.clip_id)) }
        if place(ui, Button::new("Show in File Explorer", Kind::Quiet).size(Size::Small).icon(icons::FOLDER)) { *self.act = Some(Act::Reveal(job.clip_id)) }
        let name = ink::middle(ui.painter(), &job.filename, theme::CAPTION, o.x + width - x);
        let w = ink::width(ui.painter(), &name, theme::CAPTION);
        selectable(ui, pos2(o.x + width - w, y + 7.0), w + 2.0, &name, theme::CAPTION, theme::format(theme::CAPTION, t.secondary()));
        y + 26.0
    }

    fn facts(&self, ui: &mut Ui, title: &str, facts: &[Fact], o: Pos2, width: f32) -> f32 {
        let t = Theme::of(ui.ctx());
        let labels = facts.iter().map(|f| ink::width(ui.painter(), &f.label, theme::CALLOUT)).fold(0.0, f32::max);
        let mut y = subtitle(ui, title, o);
        for fact in facts {
            let r = line(ui.painter(), Side::Left, o.x, y + 7.5, labels + 1.0, &fact.label, theme::CALLOUT, t.secondary());
            spoken(ui, r, Role::Label, &fact.label);
            let r = selectable(ui, pos2(o.x + labels + 16.0, y), width - labels - 16.0, &fact.value, theme::CALLOUT, theme::format(theme::CALLOUT, t.text()));
            y += r.height().max(15.0) + 5.0;
        }
        y - 5.0
    }
}

/// A small bold title. Returns where the lines under it start.
fn subtitle(ui: &mut Ui, title: &str, o: Pos2) -> f32 {
    let r = line(ui.painter(), Side::Left, o.x, o.y + 7.5, f32::INFINITY, title, SEMIBOLD, Theme::of(ui.ctx()).text());
    spoken(ui, r, Role::Heading, title);
    o.y + 15.0 + 7.0
}

fn rows_high(ui: &Ui, text: &str, kind: Type, max: f32) -> f32 {
    ink::galley(ui.painter(), text, kind, theme::Accent::Mint.color(), max, 1000).rows.len().max(1) as f32 * kind.line_height()
}

/// Every step with its note, how long it took, and a bar against the slowest.
fn stages(ui: &mut Ui, activity: &JobActivity, o: Pos2, width: f32) -> f32 {
    let t = Theme::of(ui.ctx());
    let slowest = activity.stages.iter().filter_map(|s| s.seconds).fold(1.0, f64::max);
    let times: Vec<String> = activity.stages.iter().map(|s| s.seconds.map(dates::spoken).unwrap_or_default()).collect();
    let widest = |ui: &Ui, texts: &mut dyn Iterator<Item = &str>, kind: Type| texts.map(|s| ink::width(ui.painter(), s, kind)).fold(0.0, f32::max);
    let labels = widest(ui, &mut activity.stages.iter().map(|s| s.label.as_str()), theme::CALLOUT_MEDIUM);
    let last = widest(ui, &mut times.iter().map(String::as_str), theme::CALLOUT);
    let note_x = o.x + 26.0 + labels + 12.0;
    let bar_x = o.x + width - last - 12.0 - 90.0;
    let room = (bar_x - 12.0 - note_x).max(60.0);
    let mut y = o.y;
    for (stage, time) in activity.stages.iter().zip(&times) {
        let note = if stage.state == "reused" { ["Kept from last time", &stage.note].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ") } else { stage.note.clone() };
        let height = rows_high(ui, &note, theme::CALLOUT, room);
        let mid = y + height / 2.0;
        let (icon, color) = match stage.state.as_str() {
            "done" => (icons::CHECK_CIRCLE, t.accent()),
            "reused" => (Icon::Reused, t.secondary()),
            "running" => (icons::WORKING, t.accent()),
            "failed" => (icons::ERROR, t.danger()),
            "skipped" => (icons::SKIPPED, t.secondary()),
            _ => (icons::PENDING, t.secondary()),
        };
        let p = ui.painter();
        icon.paint(p, pos2(o.x + 7.0, mid), 14.5, color);
        line(p, Side::Left, o.x + 26.0, mid, labels + 1.0, &stage.label, theme::CALLOUT_MEDIUM, t.text());
        paragraph(p, Side::Left, note_x, y, room, 100, &note, theme::CALLOUT, t.secondary());
        if let Some(seconds) = stage.seconds {
            let bar = Rect::from_min_size(pos2(bar_x, mid - 2.5), vec2((90.0 * (seconds / slowest) as f32).max(3.0), 5.0));
            p.rect_filled(bar, bar.width().min(5.0) / 2.0, alpha(t.accent(), 0.7));
            ink::number(p, Side::Right, o.x + width, mid, time, theme::CALLOUT, t.secondary());
        }
        let said = [&stage.label, &stage.state, &note, time].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        spoken(ui, Rect::from_min_size(pos2(o.x, y), vec2(width, height)), Role::Label, &said);
        y += height + 9.0;
    }
    y - 9.0
}

/// LogLevelIcon
pub fn level_icon(ui: &mut Ui, entry: &LogEntry, center: Pos2, size: f32) {
    let t = Theme::of(ui.ctx());
    let (icon, color, name) = match entry.level.as_str() {
        "error" => (Icon::Octagon, t.danger(), "Error"),
        "warning" => (icons::WARNING, t.warning(), "Warning"),
        _ => (icons::INFO, t.secondary(), "Information"),
    };
    icon.paint(ui.painter(), center, size, color);
    let r = ui.interact(Rect::from_center_size(center, vec2(size, size)), Id::unique(("level", entry.id, ui.scope_id())), Sense::hover());
    state(r, Role::Image, name, None, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn groups_keep_their_order_and_finished_clips_run_backwards() {
        let job = |id: i64, state: &str, at: &str| Job::read(&json!({"id": id, "state": state, "finished_at": at})).unwrap();
        let jobs = [job(1, "complete", "2026-05-01T10:00:00Z"), job(2, "queued", ""), job(3, "complete", "2026-05-02T10:00:00Z"),
            job(4, "transcribing", ""), job(5, "complete", ""), job(6, "complete", "2026-05-02T10:00:00Z"), job(7, "cancelled", "")];
        assert_eq!(grouped(&jobs), [(JobGroup::Running, vec![3]), (JobGroup::Attention, vec![6]), (JobGroup::Queued, vec![1]), (JobGroup::Done, vec![5, 2, 0, 4])]);
    }
}
