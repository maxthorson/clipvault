//! How long the app takes, with the engine program and the real player. Run it
//! on a release build and on a copy of a library, because it opens and searches
//! it. Drawing on the graphics card is not counted, only the app's own work.
//!
//! cargo build --release -p cv-engine
//! CLIPVAULT_ENGINE=$PWD/target/release/clipvault-engine CLIPVAULT_SPEED_LIBRARY=<copy> CLIPVAULT_SPEED_WORD=<word> \
//!     cargo test --release -p cv-app --test speed -- --ignored --nocapture
mod common;
use common::{Picker, window::DARK};
use cv_app::{app::App, engine::{Client, Launch}, model::{Destination, Engine, Model}, settings::Settings, thumbs::Thumbs};
use eframe::egui::vec2;
use egui_kittest::Harness;
use std::{collections::BTreeMap, sync::Arc, time::{Duration, Instant}};

struct Window { h: Harness<'static, Option<App>> }
impl Window {
    fn new(data: &str) -> Self {
        let mut launch = Launch::find().unwrap();
        for (name, value) in [("CLIPVAULT_DATA_DIR", data), ("CLIPVAULT_FAKE_PROVIDERS", "1")] { launch.env.push((name.into(), value.into())) }
        let client = Client::start(launch, Arc::new(|| {})).unwrap();
        let mut model = Some(Model::new(Settings::default(), Ok(Box::new(client) as Box<dyn Engine>), Box::new(Picker::default())));
        let h = Harness::builder().with_size(vec2(1280.0, 930.0)).build_ui_state(move |ui, app: &mut Option<App>| {
            app.get_or_insert_with(|| {
                let mut app = App::new(ui.ctx(), model.take().unwrap());
                (app.thumbs, app.fixed_theme) = (Thumbs::immediate(), Some(DARK));
                app.pages.clip.output = cv_player::Output::Nowhere;
                app
            }).show(ui)
        }, None);
        Self { h }
    }
    fn app(&mut self) -> &mut App { self.h.state_mut().as_mut().unwrap() }
    fn until(&mut self, since: Instant, done: impl Fn(&mut App) -> bool) -> f64 {
        while !done(self.app()) {
            assert!(since.elapsed() < Duration::from_secs(30), "waited too long: {}", self.app().model.status);
            std::thread::sleep(Duration::from_millis(1));
            self.h.step();
        }
        // One more frame shows it.
        self.h.step();
        since.elapsed().as_secs_f64() * 1000.0
    }
}

#[test]
#[ignore = "needs the engine program and a copy of a library"]
fn how_long_things_take() {
    let data = std::env::var("CLIPVAULT_SPEED_LIBRARY").expect("CLIPVAULT_SPEED_LIBRARY names a copy of a library");
    let word = std::env::var("CLIPVAULT_SPEED_WORD").expect("CLIPVAULT_SPEED_WORD is something said in it");
    let mut times: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for round in 0..7 {
        let mut add = |name: &'static str, ms: f64| times.entry(name).or_default().push(ms);
        let begun = Instant::now();
        let mut w = Window::new(&data);
        add("1 start the engine", w.until(begun, |a| !a.model.is_starting()));
        w.until(begun, |a| !a.model.jobs.is_empty() && !a.model.model_statuses.is_empty());
        // Without the real models the app opens on setup.
        for _ in 0..20 { w.h.step(); std::thread::sleep(Duration::from_millis(5)) }

        let now = Instant::now();
        w.app().model.go(Destination::Library);
        w.app().model.clips_for = None;
        w.app().model.refresh_page();
        add("2 load and show the library", w.until(now, |a| a.model.page_loaded()));
        for page in [Destination::Jobs, Destination::Library] {
            let now = Instant::now();
            w.app().model.go(page);
            w.h.step();
            if page == Destination::Jobs { add("3 switch to Activity", now.elapsed().as_secs_f64() * 1000.0) }
        }
        w.until(Instant::now(), |a| a.model.page_loaded());

        w.app().model.go(Destination::Search);
        w.h.step();
        let now = Instant::now();
        w.app().model.set_search_text(word.clone());
        w.app().model.search();
        add("4 search", w.until(now, |a| a.model.searched));
        assert!(!w.app().model.search_results.is_empty(), "nothing found");

        let id = w.app().model.clips[round * 3].id;
        let now = Instant::now();
        w.app().model.open_id(id);
        add("5 open a clip, first picture", w.until(now, |a| a.model.selected_clip.is_some() && a.pages.clip.player().is_some_and(|p| p.is_ready() && !p.is_seeking() && p.decoder().is_some())));
        assert_eq!(w.app().pages.clip.player().unwrap().failure(), "");
        let to = w.app().pages.clip.player().unwrap().duration() * 0.61;
        // The page seeks through its own player when the text of a clip is clicked.
        let now = Instant::now();
        w.app().pages.clip.jump(to);
        add("6 jump to a moment", w.until(now, |a| a.pages.clip.player().is_some_and(|p| !p.is_seeking() && p.time() >= to - 0.1)));

        w.app().model.selected_clip = None;
        w.app().model.go(Destination::Library);
        for _ in 0..5 { w.h.step() }
        let now = Instant::now();
        for _ in 0..50 { w.h.step() }
        add("7 one frame of the library", now.elapsed().as_secs_f64() * 1000.0 / 50.0);
        let now = Instant::now();
        w.app().model.shut_down();
        add("8 close", now.elapsed().as_secs_f64() * 1000.0);
    }
    for (name, mut t) in times {
        t.sort_by(f64::total_cmp);
        println!("{name}: {:.1} ms (from {:.1} to {:.1})", t[t.len() / 2], t[0], t[t.len() - 1]);
    }
}
