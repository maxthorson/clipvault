//! A first use from beginning to end, with the engine program and the real
//! player: an empty library, a folder, a scan, a search, playing and an export.
//! The models are the engine's fake ones, so this says nothing about what real
//! ones find. It needs the engine, FFmpeg's programs and Tesseract:
//!
//! cargo build -p cv-engine
//! CLIPVAULT_ENGINE=$PWD/target/debug/clipvault-engine cargo test -p cv-app --test engine -- --ignored
mod common;
use common::{Picker, window::DARK};
use cv_app::{app::App, engine::{Client, Launch}, model::{Destination, Engine, Model, Pick}, settings::Settings, thumbs::Thumbs};
use eframe::egui::{Event, Key, Modifiers, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::{path::{Path, PathBuf}, process::Command, sync::Arc, time::{Duration, Instant}};

struct Window { h: Harness<'static, Option<App>>, picker: Picker }

impl Window {
    /// Each start is a new process on the same library.
    fn new(data: &Path) -> Self {
        let mut launch = Launch::find().unwrap();
        for (name, value) in [("CLIPVAULT_DATA_DIR", data.to_str().unwrap()), ("CLIPVAULT_FAKE_PROVIDERS", "1")] { launch.env.push((name.into(), value.into())) }
        let client = Client::start(launch, Arc::new(|| {})).unwrap();
        let picker = Picker::default();
        let mut model = Some(Model::new(Settings::default(), Ok(Box::new(client) as Box<dyn Engine>), Box::new(picker.clone())));
        let h = Harness::builder().with_size(vec2(1280.0, 930.0)).with_max_steps(400).wgpu().build_ui_state(move |ui, app: &mut Option<App>| {
            app.get_or_insert_with(|| {
                let mut app = App::new(ui.ctx(), model.take().unwrap());
                (app.thumbs, app.fixed_theme) = (Thumbs::immediate(), Some(DARK));
                app.pages.clip.output = cv_player::Output::Nowhere;
                app
            }).show(ui)
        }, None);
        Self { h, picker }
    }
    fn app(&mut self) -> &mut App { self.h.state_mut().as_mut().unwrap() }
    fn has(&self, name: &str) -> bool { self.h.query_all_by_label(name).next().is_some() }
    /// The first one, where a page has two.
    fn click(&mut self, name: &str) { self.h.query_all_by_label(name).next().unwrap_or_else(|| panic!("{name} is missing")).click(); self.h.run_steps(3) }
    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let begun = Instant::now();
        while !done(self) {
            assert!(begun.elapsed() < Duration::from_secs(20), "waited too long for {what}: {}", self.app().model.status);
            std::thread::sleep(Duration::from_millis(4));
            self.h.step();
        }
        self.h.run_steps(30);
    }
    fn save(&mut self, name: &str) { self.h.render().unwrap().save(format!("{}/first-use-{name}.png", env!("CARGO_TARGET_TMPDIR"))).unwrap() }
}

fn make(folder: &Path, name: &str, size: &str, codec: &str) -> PathBuf {
    let path = folder.join(name);
    let picture = format!("testsrc=size={size}:rate=30:duration=6");
    let made = |codec| {
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &picture, "-f", "lavfi", "-t", "6", "-i", "sine=440:r=48000", "-f", "lavfi", "-t", "6", "-i", "sine=900:r=48000"]);
        c.args(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-pix_fmt", "yuv420p", "-c:v", codec, "-c:a", "aac"]).arg(&path);
        c.status().expect("this needs ffmpeg on the PATH").success()
    };
    // An FFmpeg without its GPL parts may lack the first one.
    assert!(made(codec) || made("libopenh264"));
    // A file that has just changed counts as still being recorded.
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(86_400)).unwrap();
    path
}

#[test]
#[ignore = "needs the engine program"]
fn a_first_use_from_an_empty_library_to_an_export() {
    assert!(std::env::var_os("CLIPVAULT_ENGINE").is_some(), "CLIPVAULT_ENGINE names the engine program");
    let work = std::path::absolute(env!("CARGO_TARGET_TMPDIR")).unwrap().join(format!("first-use-{}", std::process::id()));
    let (data, clips) = (work.join("data"), work.join("clips"));
    std::fs::create_dir_all(&clips).unwrap();
    make(&clips, "Holiday é.mkv", "640x360", "libx264");
    make(&clips, "evening.mp4", "640x360", "mpeg4");

    let mut w = Window::new(&data);
    w.until("setup", |w| w.has("Finish setup"));
    w.save("setup");
    w.picker.paths.borrow_mut().push(clips.clone());
    w.click("Choose folder…");
    w.until("the folder", |w| w.app().model.clips_folder == clips.to_string_lossy());
    assert_eq!(w.picker.asked.borrow()[..], [Pick::ClipsFolder]);

    if !w.app().model.is_indexing && w.app().model.indexed_clip_count == 0 { w.click("Scan library") }
    w.until("the scan", |w| w.app().model.indexed_clip_count == 2 && !w.app().model.is_indexing);
    w.app().model.go(Destination::Library);
    w.until("the library", |w| w.app().model.page_loaded() && w.app().model.clips.len() == 2);
    w.h.check_accessibility();
    w.save("library");
    w.app().model.go(Destination::Jobs);
    w.until("the activity", |w| w.app().model.jobs.len() == 2);
    w.save("activity");

    // Search for a word of a title, as someone would type it.
    let clip = w.app().model.clips.iter().find(|c| c.filename == "evening.mp4").unwrap().clone();
    let word = clip.card.title.split_whitespace().next().unwrap().to_owned();
    w.app().model.go(Destination::Search);
    w.h.run_steps(5);
    w.h.event(Event::Text(word.clone()));
    w.h.run_steps(3);
    w.h.key_press(Key::Enter);
    w.until("results", |w| w.app().model.searched);
    assert!(w.app().model.search_results.iter().any(|c| c.id == clip.id), "{word} does not find its clip");
    w.save("search");

    for (name, tracks) in [("Holiday é.mkv", 2), ("evening.mp4", 2)] {
        let id = w.app().model.clips.iter().find(|c| c.filename == name).unwrap().id;
        w.app().model.open_id(id);
        w.until("the clip", |w| w.app().model.selected_clip.as_ref().is_some_and(|c| c.id == id) && w.app().pages.clip.player().is_some_and(|p| p.is_ready() && !p.is_seeking()));
        let page = &w.app().pages.clip;
        let player = page.player().unwrap();
        assert_eq!((player.failure(), player.info().unwrap().tracks), ("", tracks));
        assert!((player.duration() - 6.0).abs() < 0.2);
        if !player.is_playing() { w.h.key_press(Key::Space); }
        w.until("it plays", |w| w.app().pages.clip.player().unwrap().time() > 0.3);
        w.h.check_accessibility();
    }
    w.save("clip");
    w.h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    w.until("the favorite", |w| w.has("Favorited") && w.app().model.folders.iter().any(|f| f.is_favorites() && f.clip_count == 1));
    let copy = work.join("copy.mp4");
    *w.picker.paths.borrow_mut() = vec![copy.clone()];
    w.h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    w.until("the export", |w| w.app().model.status == "Exported evening.mp4");
    assert!(std::fs::read(&copy).unwrap() == std::fs::read(clips.join("evening.mp4")).unwrap(), "an export is the original, byte for byte");
    w.app().model.shut_down();
    drop(w);

    // The next start finds everything where it was.
    let mut w = Window::new(&data);
    // Without the real models the app opens on setup.
    w.until("setup again", |w| w.has("Finish setup") && w.has("Clips folder selected"));
    w.app().model.go(Destination::Library);
    w.until("the library again", |w| w.app().model.page_loaded() && w.app().model.clips.len() == 2);
    assert_eq!(w.app().model.clips.iter().filter(|c| c.favorite).count(), 1);
    assert_eq!(w.app().model.clips_folder, clips.to_string_lossy());
    w.app().model.shut_down();
    std::fs::remove_dir_all(&work).unwrap();
}
