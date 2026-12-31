//! The window: one frame of it, the pages' states, shortcuts, and everything
//! that comes from the system.
use crate::{
    dates, model::{Destination, Effect, Model}, platform::{self, Comfort, GameWatch, OnlyCopy}, theme::{self, Theme}, thumbs::Thumbs,
    views::{self, Cx, activity, cards, clip, folder_editor, import, library, logs, scan, search, settings, shell, sidebar},
};
use eframe::egui::{self, Context, Event, Key, KeyboardShortcut, Modifiers, Ui, ViewportCommand};
use jiff::Timestamp;
use std::sync::mpsc::Receiver;

/// One state for each view file. Only that file reads and writes it.
#[derive(Default)]
pub struct Pages {
    pub sidebar: sidebar::State,
    pub scan: scan::State,
    pub folder_editor: folder_editor::State,
    pub library: library::State,
    pub search: search::State,
    pub activity: activity::State,
    pub logs: logs::State,
    pub settings: settings::State,
    pub clip: clip::State,
}

impl Pages {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        match cx.model.destination {
            Destination::Library | Destination::Folder(_) => library::show(ui, cx, &mut self.library),
            Destination::Search => search::show(ui, cx, &mut self.search),
            Destination::Jobs => activity::show(ui, cx, &mut self.activity),
            Destination::Settings => views::settings::show(ui, cx, &mut self.settings),
            Destination::Logs => logs::show(ui, cx, &mut self.logs),
        }
    }
}

pub struct App {
    pub model: Model,
    pub pages: Pages,
    pub thumbs: Thumbs,
    /// Used instead of the system's appearance, for tests.
    pub fixed_theme: Option<Theme>,
    /// Used instead of the clock, for tests.
    pub fixed_now: Option<Timestamp>,
    comfort: Comfort,
    applied: Option<Theme>,
    colored: Option<Theme>,
    shown: Option<Destination>,
    games: Option<GameWatch>,
    /// Closing the window leaves Clipvault in the notification area, as the Mac app
    /// stays in the menu bar. Only true while its icon is there to open it again.
    pub stays: bool,
    hidden: bool,
    quitting: bool,
    copy: Option<OnlyCopy>,
    calls: Option<Receiver<()>>,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
}

impl App {
    pub fn new(ctx: &Context, model: Model) -> Self {
        theme::install_fonts(ctx);
        Self {
            model, pages: Pages::default(), thumbs: Thumbs::new(), fixed_theme: None, fixed_now: None, comfort: Comfort::default(),
            applied: None, colored: None, shown: None, games: None,
            stays: false, hidden: false, quitting: false, copy: None, calls: None,
            #[cfg(windows)]
            tray: None,
        }
    }

    /// Joins the parts of the system that tests leave out.
    pub fn with_system(mut self, cc: &eframe::CreationContext, copy: OnlyCopy) -> Self {
        let ctx = cc.egui_ctx.clone();
        self.calls = Some(copy.called(move || ctx.request_repaint()));
        self.copy = Some(copy);
        let ctx = cc.egui_ctx.clone();
        self.comfort = Comfort::read();
        self.games = Some(GameWatch::start(move || ctx.request_repaint()));
        self.pages.clip.format = cc.wgpu_render_state.as_ref().map(|s| s.target_format);
        #[cfg(windows)]
        { self.tray = crate::tray::Tray::new(&cc.egui_ctx); self.stays = self.tray.is_some(); }
        self
    }

    pub fn is_hidden(&self) -> bool { self.hidden }

    /// Shows the window again and puts it in front of the others.
    pub fn open(&mut self, ctx: &Context) {
        self.hidden = false;
        for command in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] { ctx.send_viewport_cmd(command) }
        ctx.request_repaint();
    }

    /// Ends the app, also when closing the window would not.
    pub fn quit(&mut self, ctx: &Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Hides a window that was closed. The engine goes on with its work.
    pub fn closing(&mut self, ctx: &Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.quitting || !self.stays { return }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.hidden = true;
        self.pages.clip.pause();
    }

    fn theme(&self, ctx: &Context) -> Theme {
        let light = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Light);
        let Comfort { reduce_motion, contrast } = self.comfort;
        let accent = self.model.settings.accent;
        self.fixed_theme.map_or(Theme { dark: !light, accent, reduce_motion, contrast }, |t| Theme { accent, ..t })
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.model.update();
        let theme = self.theme(&ctx);
        if self.applied.replace(theme) != Some(theme) { theme::apply(&ctx, theme) }
        self.thumbs.begin_frame(&ctx);
        self.keys(&ctx);

        let page = self.model.destination;
        if self.shown.replace(page) != Some(page) {
            match page {
                Destination::Search => self.pages.search.focus = true,
                // These start over each time, without a filter or an open row.
                Destination::Jobs => self.pages.activity = Default::default(),
                Destination::Logs => self.pages.logs = Default::default(),
                Destination::Settings => self.pages.settings = Default::default(),
                _ => {}
            }
        }

        let now = self.fixed_now.unwrap_or_else(Timestamp::now);
        let mut cx = Cx { model: &mut self.model, thumbs: &mut self.thumbs, now };
        shell::show(ui, &mut cx, &mut self.pages);
        folder_editor::show(&ctx, &mut cx, &mut self.pages.folder_editor);
        sidebar::sheets(&ctx, &mut cx, &mut self.pages.sidebar);
        views::settings::sheets(&ctx, &mut cx, &mut self.pages.settings);
        logs::sheets(&ctx, &mut cx, &mut self.pages.logs);
        cards::drag_preview(&ctx, &mut cx);
        import::drops(&ctx, cx.model);

        for effect in std::mem::take(&mut self.model.effects) {
            match effect { Effect::Copy(text) => ctx.copy_text(text), Effect::Reveal(path) => platform::reveal(&path) }
        }
        // A click can change the page after it was drawn. Show it right away.
        if self.model.destination != page { ctx.request_repaint() }
        if let Some(after) = self.model.next_check() { ctx.request_repaint_after(after) }
        // "Scanned 4 minutes ago" goes on counting while nothing else happens.
        if let Some(at) = dates::engine(&self.model.last_scan_at) { ctx.request_repaint_after(dates::next_change(at, now)) }
    }

    fn keys(&mut self, ctx: &Context) {
        // A sheet has the keyboard to itself.
        if ctx.memory(|m| m.top_modal_layer()).is_some() { return }
        let hit = |key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key)));
        let model = &mut self.model;
        if hit(Key::R) && !model.is_game_running && !model.is_indexing { model.scan() }
        if hit(Key::O) && model.destination == Destination::Library && model.selected_clip.is_none() && import::allowed(model) { model.scan_selected() }
        if hit(Key::F) {
            if model.destination == Destination::Search { self.pages.search.focus = true }
            model.go(Destination::Search);
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is minimized, so a scan started from the
    /// notification area goes on and a game still pauses it.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.model.update();
        if let Some(after) = self.model.next_check() { ctx.request_repaint_after(after) }
        if let Some(games) = &self.games {
            games.watch(&self.model.games);
            for active in games.changes.try_iter().collect::<Vec<_>>() { self.model.set_game_running(active) }
        }
        self.closing(ctx);
        if self.calls.as_ref().is_some_and(|calls| calls.try_iter().count() > 0) { self.open(ctx) }
        #[cfg(windows)]
        if let Some(tray) = &mut self.tray {
            let asked = tray.update(&mut self.model);
            if asked.open { self.open(ctx) }
            if asked.quit { self.quit(ctx) }
        }
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        // Nobody sees a hidden window, but Windows still asks for its picture.
        if self.hidden { return }
        // The system says nothing when these change, so look when the window
        // comes to the front.
        if ui.input(|i| i.raw.events.iter().any(|e| matches!(e, Event::WindowFocused(true)))) { self.comfort = Comfort::read() }
        self.show(ui);
        if self.colored != self.applied && let Some(theme) = self.applied {
            platform::color_title_bar(frame, theme);
            self.colored = self.applied;
        }
    }
    fn on_exit(&mut self) {
        // The engine may still finish a segment. Someone who starts the app again
        // meanwhile gets a new window, and its engine waits for this one.
        self.copy = None;
        self.model.shut_down();
    }
}
