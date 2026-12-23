//! The icon in the notification area, with the Mac menu bar's items. Only
//! Windows has it.
use crate::{mark, model::Model, theme};
use eframe::egui::{self, Context};
use std::sync::mpsc::{Receiver, channel};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem}};

pub struct Tray {
    _icon: TrayIcon,
    status: MenuItem, refresh: MenuItem, scan: MenuItem, selected: MenuItem, stop: MenuItem, open: MenuItem, quit: MenuItem,
    chosen: Receiver<MenuId>,
    shown: String,
}

impl Tray {
    pub fn new(ctx: &Context) -> Option<Self> {
        let item = |text: &str| MenuItem::new(text, true, None);
        let status = MenuItem::new("Starting Clipvault…", false, None);
        let (open, refresh, scan, selected, stop, quit) = (
            item("Open Clipvault"), item("Refresh Library"), item("Scan Entire Library"), item("Scan Selected Clips…"),
            item("Stop After Current Segment"), item("Quit Clipvault"),
        );
        let menu = Menu::new();
        let (a, b) = (PredefinedMenuItem::separator(), PredefinedMenuItem::separator());
        menu.append_items(&[&status, &a, &open, &refresh, &scan, &selected, &stop, &b, &quit]).ok()?;
        let art = mark::draw(32, mark::Pose::default(), true, egui::Color32::WHITE, theme::Accent::Mint.color());
        let bytes = art.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
        let icon = TrayIconBuilder::new().with_tooltip("Clipvault").with_icon(Icon::from_rgba(bytes, 32, 32).ok()?).with_menu(Box::new(menu)).build().ok()?;
        let (send, chosen) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| { let _ = send.send(event.id); ctx.request_repaint() })));
        Some(Self { _icon: icon, status, refresh, scan, selected, stop, open, quit, chosen, shown: String::new() })
    }

    pub fn update(&mut self, ctx: &Context, model: &mut Model) {
        let key = format!("{}{}{}{}", model.status, model.is_indexing, model.is_game_running, model.clips_folder.is_empty());
        if key != self.shown {
            self.status.set_text(&model.status);
            self.scan.set_enabled(!model.clips_folder.is_empty() && !model.is_game_running);
            self.selected.set_enabled(!model.is_game_running && !model.is_indexing);
            self.stop.set_enabled(model.is_indexing);
            self.shown = key;
        }
        let front = || {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        };
        while let Ok(id) = self.chosen.try_recv() {
            if id == *self.refresh.id() { model.refresh() }
            else if id == *self.scan.id() { model.scan_library() }
            else if id == *self.selected.id() { front(); model.scan_selected() }
            else if id == *self.stop.id() { model.stop_indexing() }
            else if id == *self.open.id() { front() }
            else if id == *self.quit.id() { ctx.send_viewport_cmd(egui::ViewportCommand::Close) }
        }
    }
}
