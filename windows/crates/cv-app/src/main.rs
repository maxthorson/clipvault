#![cfg_attr(windows, windows_subsystem = "windows")]
use cv_app::{app::App, engine::{Client, Launch}, mark, model::{Engine, Model}, platform::SystemDialogs, settings::Settings, theme};
use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result {
    let icon = mark::draw(256, mark::Pose::default(), false, theme::Theme::default().ink(), theme::Accent::Mint.color());
    let icon = egui::IconData { width: 256, height: 256, rgba: icon.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect() };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Clipvault").with_app_id("clipvault").with_icon(icon)
            .with_inner_size([1220.0, 780.0 + cv_app::views::shell::BAR]).with_min_inner_size([980.0, 640.0]),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native("Clipvault", options, Box::new(|cc| {
        let ctx = cc.egui_ctx.clone();
        let engine = Launch::find().and_then(|launch| Client::start(launch, Arc::new(move || ctx.request_repaint())))
            .map(|client| Box::new(client) as Box<dyn Engine>);
        let model = Model::new(Settings::load(), engine, Box::new(SystemDialogs::new(cc)));
        Ok(Box::new(App::new(&cc.egui_ctx, model).with_system(cc)))
    }))
}
