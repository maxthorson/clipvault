//! Runs the app against a real engine on a copy of a library, and saves what
//! it draws. Nothing here runs by itself. It needs a library with real clips,
//! so its pictures belong outside the repository:
//!
//! Test models are not needed, and a library that uses the real ones refuses them.
//!
//! CLIPVAULT_DATA_DIR=<copy> CLIPVAULT_ENGINE=<program> \
//! CLIPVAULT_SHOTS=<folder> cargo test --test live -- --ignored
use cv_app::{app::App, engine::{Client, Launch}, model::{Destination, Dialogs, Engine, Model, Pick}, settings::Settings, theme::{Accent, Theme}, thumbs::Thumbs, views::{scan, shell::BAR}};
use egui_kittest::{Harness, kittest::Queryable};
use std::{path::PathBuf, sync::{Arc, mpsc}, time::{Duration, Instant}};

struct NoDialogs;
impl Dialogs for NoDialogs { fn open(&mut self, _: &Pick) -> mpsc::Receiver<Vec<PathBuf>> { mpsc::channel().1 } }

type Window = Harness<'static, Option<App>>;

/// The Mac's pictures are 1280 by 892 with a bar inside. Ours is above it.
fn window(dark: bool) -> Window {
    assert!(std::env::var_os("CLIPVAULT_DATA_DIR").is_some(), "this needs a copy of a library");
    let client = Client::start(Launch::find().unwrap(), Arc::new(|| {})).unwrap();
    let mut model = Some(Model::new(Settings::default(), Ok(Box::new(client) as Box<dyn Engine>), Box::new(NoDialogs)));
    let mut h = Harness::builder().with_size([1280.0, 892.0 + BAR]).with_pixels_per_point(2.0).with_max_steps(400).wgpu().build_ui_state(move |ui, state: &mut Option<App>| {
        state.get_or_insert_with(|| {
            let mut app = App::new(ui.ctx(), model.take().unwrap());
            app.thumbs = Thumbs::immediate();
            app.fixed_theme = Some(Theme { dark, accent: Accent::Mint, reduce_motion: false, contrast: false });
            app
        }).show(ui)
    }, None);
    until(&mut h, "the library", |a| a.model.page_loaded() && !a.model.folders.is_empty() && a.model.indexed_clip_count > 0);
    h
}
fn until(h: &mut Window, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    loop {
        h.step();
        if h.state().as_ref().is_some_and(&done) { return h.run_steps(60) }
        assert!(start.elapsed() < Duration::from_secs(60), "waited too long for {what}: {}", h.state().as_ref().unwrap().model.status);
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn save(h: &mut Window, name: &str) {
    let folder = PathBuf::from(std::env::var_os("CLIPVAULT_SHOTS").expect("CLIPVAULT_SHOTS names a folder outside the repository"));
    std::fs::create_dir_all(&folder).unwrap();
    h.render().unwrap().save(folder.join(format!("{name}.png"))).unwrap();
}
fn app(h: &mut Window) -> &mut App { h.state_mut().as_mut().unwrap() }

#[test]
#[ignore = "needs an engine and a copy of a library"]
fn pictures() {
    for (dark, tone) in [(true, "dark"), (false, "light")] {
        let mut h = window(dark);
        save(&mut h, &format!("library-{tone}"));
        h.check_accessibility();
        if !app(&mut h).model.folders.iter().any(|f| f.kind == "auto") {
            h.get_by_label("Auto-create folders").click();
            until(&mut h, "folders", |a| !a.model.is_generating_folders && !a.model.folder_notice.is_empty());
        }
        save(&mut h, &format!("folders-{tone}"));

        for game in ["Fortnite", "Minecraft"] {
            let id = app(&mut h).model.clips.iter().find(|c| c.game == game).map(|c| c.id);
            if let Some(id) = id && !app(&mut h).model.clip(id).unwrap().favorite { app(&mut h).model.toggle_favorite(id) }
        }
        h.run_steps(30);
        let favorites = app(&mut h).model.folders.iter().find(|f| f.is_favorites()).unwrap().id;
        app(&mut h).model.go(Destination::Folder(favorites));
        until(&mut h, "favorites", |a| a.model.page_loaded());
        save(&mut h, &format!("favorites-{tone}"));

        h.get_by_label("New folder").click();
        h.run_steps(30);
        save(&mut h, &format!("editor-{tone}"));
        h.get_by_label("Cancel").click();
        h.run_steps(30);

        h.get_all_by_label("Search").next().unwrap().click();
        h.run_steps(30);
        save(&mut h, &format!("search-empty-{tone}"));
        h.event(eframe::egui::Event::Text("kills".into()));
        h.run_steps(3);
        h.key_press(eframe::egui::Key::Enter);
        until(&mut h, "results", |a| a.model.searched);
        save(&mut h, &format!("search-{tone}"));

        app(&mut h).model.go(Destination::Jobs);
        until(&mut h, "the jobs", |a| !a.model.jobs.is_empty());
        save(&mut h, &format!("activity-{tone}"));
        // A scan tries the clip that did not finish again, so its row comes first.
        for (name, part) in [("failed", "Try again"), ("done", ", Finished · ")] {
            app(&mut h).pages.activity = Default::default();
            h.run_steps(30);
            let Some(row) = h.query_all_by_label_contains(part).max_by_key(|n| n.rect().top() as i32 * if name == "done" { -1 } else { 1 }) else { continue };
            // The words of a row are far left of its button.
            let y = row.rect().center().y;
            let at = eframe::egui::pos2(400.0, y);
            h.hover_at(at);
            h.drag_at(at);
            h.step();
            h.drop_at(at);
            h.run_steps(10);
            until(&mut h, "the steps", |a| a.model.job_activity.is_some());
            save(&mut h, &format!("activity-{name}-{tone}"));
        }

        app(&mut h).model.go(Destination::Logs);
        h.run_steps(30);
        until(&mut h, "the logs", |_| true);
        save(&mut h, &format!("logs-{tone}"));
        app(&mut h).model.go(Destination::Settings);
        until(&mut h, "the models", |a| !a.model.model_statuses.is_empty());
        save(&mut h, &format!("settings-{tone}"));
        app(&mut h).model.go(Destination::Library);
        app(&mut h).pages.scan = scan::State::with_sheen(0.5);
        h.get_by_label("Scan library").click();
        until(&mut h, "the scan", |a| !a.model.is_indexing);
        save(&mut h, &format!("scanned-{tone}"));
        app(&mut h).model.shut_down();
    }
}
