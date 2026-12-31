#![cfg_attr(windows, windows_subsystem = "windows")]
use cv_app::{app::App, engine::{Client, Launch}, mark, model::{Engine, Model}, platform::{self, SystemDialogs}, settings::Settings, theme};
use eframe::{egui, egui_wgpu::WgpuSetup, wgpu::Backends};
use std::{cell::Cell, rc::Rc, sync::Arc};

fn main() -> eframe::Result {
    let Some(copy) = platform::OnlyCopy::claim() else { return Ok(()) };
    let copy = Rc::new(Cell::new(Some(copy)));
    let mut result = Ok(());
    // A driver can offer a graphics system and still fail to open it. The usual choice comes first.
    for backends in [None, Some(Backends::VULKAN), Some(Backends::GL)] {
        let started = Rc::new(Cell::new(false));
        result = open(backends, started.clone(), copy.clone());
        if started.get() || !matches!(result, Err(eframe::Error::Wgpu(_))) { break }
    }
    if let Err(error) = &result {
        platform::fatal(&format!("Clipvault could not open its window. Updating the graphics driver may help.\n\n{error}"));
    }
    result
}

fn open(backends: Option<Backends>, started: Rc<Cell<bool>>, copy: Rc<Cell<Option<platform::OnlyCopy>>>) -> eframe::Result {
    let icon = mark::draw(256, mark::Pose::default(), false, theme::Theme::default().ink(), theme::Accent::Mint.color());
    let icon = egui::IconData { width: 256, height: 256, rgba: icon.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect() };
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Clipvault").with_app_id("clipvault").with_icon(icon)
            .with_inner_size([1220.0, 780.0 + cv_app::views::shell::BAR]).with_min_inner_size([980.0, 640.0]),
        persist_window: false,
        ..Default::default()
    };
    if let (Some(backends), WgpuSetup::CreateNew(setup)) = (backends, &mut options.wgpu_options.wgpu_setup) {
        setup.instance_descriptor.backends = backends;
    }
    eframe::run_native("Clipvault", options, Box::new(move |cc| {
        started.set(true);
        let ctx = cc.egui_ctx.clone();
        let engine = Launch::find().and_then(|launch| Client::start(launch, Arc::new(move || ctx.request_repaint())))
            .map(|client| Box::new(client) as Box<dyn Engine>);
        let model = Model::new(Settings::load(), engine, Box::new(SystemDialogs::new(cc)));
        let app = App::new(&cc.egui_ctx, model);
        // This runs once: a window that got this far is not opened again.
        Ok(Box::new(match copy.take() { Some(copy) => app.with_system(cc, copy), None => app }))
    }))
}
