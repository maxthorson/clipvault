//! The finished screens, used as a person would: by name, pointer and
//! keyboard, through the real renderer and an invented engine. Pictures go to
//! the build folder.
mod common;
use common::{Fake, Library, Picker, clip, folder, start};
use cv_app::{app::App, model::{Destination, Pick}, theme::{Accent, Theme}, thumbs::Thumbs};
use eframe::egui::{Event, Key, Modifiers, Vec2, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use serde_json::json;
use std::time::Instant;

const DARK: Theme = Theme { dark: true, accent: Accent::Mint, reduce_motion: false, contrast: false };

struct Window { h: Harness<'static, Option<App>>, fake: Fake, picker: Picker }

impl Window {
    fn new(library: Library) -> Self { Self::with(library, DARK, 1.0, vec2(1280.0, 930.0)) }
    fn with(library: Library, theme: Theme, scale: f32, size: Vec2) -> Self {
        let (model, fake, picker) = start(library);
        let mut model = Some(model);
        let h = Harness::builder().with_size(size).with_pixels_per_point(scale).with_max_steps(400).wgpu().build_ui_state(move |ui, app: &mut Option<App>| {
            app.get_or_insert_with(|| {
                let mut app = App::new(ui.ctx(), model.take().unwrap());
                app.thumbs = Thumbs::immediate();
                app.fixed_theme = Some(theme);
                app.fixed_now = Some("2026-05-20T12:00:00Z".parse().unwrap());
                app
            }).show(ui)
        }, None);
        let mut w = Self { h, fake, picker };
        w.settle();
        w
    }
    fn settle(&mut self) { self.h.run_steps(60) }
    fn app(&mut self) -> &mut App { self.h.state_mut().as_mut().unwrap() }
    fn click(&mut self, name: &str) { self.h.get_by_label(name).click(); self.settle() }
    fn right_click(&mut self, name: &str) { self.h.get_by_label_contains(name).click_secondary(); self.settle() }
    fn press(&mut self, modifiers: Modifiers, key: Key) { self.h.key_press_modifiers(modifiers, key); self.settle() }
    fn write(&mut self, text: &str) { self.h.event(Event::Text(text.into())); self.settle() }
    fn has(&self, name: &str) -> bool { self.h.query_all_by_label(name).next().is_some() }
    fn shows(&self, part: &str) -> bool { self.h.query_all_by_label_contains(part).next().is_some() }
    fn event(&mut self, name: &str, payload: serde_json::Value) { self.fake.0.borrow_mut().event(name, payload); self.settle() }
    fn drag(&mut self, from: &str, to: &str) {
        let (a, b) = (self.h.get_by_label_contains(from).rect().center(), self.h.get_all_by_label_contains(to).next().unwrap().rect().center());
        self.h.drag_at(a);
        self.h.step();
        for i in 1..=8 { self.h.hover_at(a.lerp(b, i as f32 / 8.0)); self.h.step() }
        self.h.drop_at(b);
        self.settle();
    }
    fn save(&mut self, name: &str) { self.h.render().unwrap().save(format!("{}/{name}.png", env!("CARGO_TARGET_TMPDIR"))).unwrap() }
}

#[test]
fn everything_on_screen_has_a_name() {
    let mut w = Window::new(Library::filled());
    w.h.check_accessibility();
    for name in ["Hide sidebar", "Refresh", "Search", "All clips", "Activity", "New folder", "Favorites, 0 clips", "Best saves, 0 clips", "Auto-create folders",
        "Settings", "Logs", "Scan library", "More ways to scan", "Import clips", "All, 30 clips", "Harrow, 10 clips", "30 clips", "Scanned 2h ago", "May 2026, 9 clips"] {
        assert!(w.has(name), "{name} is missing");
    }
    assert!(w.shows("Most kills: Bridge defended 12"));
    for (open, inside) in [("New folder", "Folder name"), ("More ways to scan", "Selected clips…")] {
        w.click(open);
        assert!(w.has(inside), "{inside} is missing");
        w.h.check_accessibility();
        w.press(Modifiers::NONE, Key::Escape);
        assert!(!w.has(inside), "Escape did not close {open}");
    }
}

#[test]
fn every_look_renders() {
    let light = Theme { dark: false, ..DARK };
    for (name, theme, scale) in [("dark", DARK, 2.0), ("light", light, 2.0), ("contrast", Theme { contrast: true, accent: Accent::ALL[1], ..light }, 1.0), ("plain", DARK, 1.0), ("scaled", DARK, 1.25)] {
        let mut w = Window::with(Library::filled(), theme, scale, vec2(1280.0, 930.0));
        w.save(&format!("library-{name}"));
        w.right_click("Beacon lit on Mirefall 25,");
        w.save(&format!("menu-{name}"));
    }
    // The smallest window still holds everything.
    let mut w = Window::with(Library::filled(), DARK, 1.0, vec2(980.0, 640.0));
    w.save("library-small");
    w.click("New folder");
    w.save("editor-small");
}

#[test]
fn clips_are_filed_by_dragging() {
    let mut library = Library::filled();
    library.folders.push(folder(3, "Harrow", "auto", "games"));
    let mut w = Window::new(library);
    w.drag("Beacon lit on Mirefall 25,", "Best saves");
    assert!(w.has("Best saves, 1 clip"));
    w.drag("Beacon lit on Mirefall 25,", "Favorites,");
    assert!(w.has("Favorites, 1 clip"));
    w.drag("Beacon lit on Mirefall 25,", "Favorites,");
    assert!(w.has("Favorites, 1 clip"), "dropping a favorite again keeps it");
    w.drag("Beacon lit on Mirefall 25,", "Harrow, 10 clips");
    assert_eq!(w.fake.0.borrow().filed, [(25, 2)], "folders that fill themselves take nothing");
    assert_eq!(w.app().model.destination, Destination::Library, "a drop does not open the folder");
}

#[test]
fn the_menus_on_a_clip_do_what_they_say() {
    let mut w = Window::new(Library::filled());
    w.right_click("Beacon lit on Mirefall 25,");
    w.click("Add to Favorites");
    assert!(w.has("Favorites, 1 clip"));
    w.right_click("Beacon lit on Mirefall 25,");
    w.click("Best saves");
    assert!(w.has("Best saves, 1 clip"));
    w.click("Best saves, 1 clip");
    assert!(w.has("1 clip"));
    w.right_click("Beacon lit on Mirefall 25,");
    w.click("Remove from this folder");
    assert!(w.has("Best saves is empty") && w.has("Use the folder button on any clip to add it here."));
    // The buttons over the picture work without opening the clip.
    w.click("All clips");
    let card = w.h.get_by_label_contains("Beacon lit on Mirefall 25,").rect().center();
    w.h.hover_at(card);
    w.settle();
    w.click("Favorite Beacon lit on Mirefall 25");
    assert!(w.has("Favorites, 0 clips"));
    w.click("Organize Beacon lit on Mirefall 25 into a folder");
    w.click("Best saves");
    assert!(w.has("Best saves, 1 clip") && w.app().model.selected_clip.is_none());
}

#[test]
fn folders_are_made_renamed_recolored_and_deleted() {
    let mut w = Window::new(Library::filled());
    w.click("New folder");
    w.write("Trick shots");
    w.click("target");
    w.press(Modifiers::NONE, Key::Enter);
    assert!(w.has("Trick shots, 0 clips") && w.has("Trick shots is empty"));
    assert_eq!(w.fake.0.borrow().last("createFolder")["icon"], "target");

    w.right_click("Trick shots, 0 clips");
    w.click("Edit folder…");
    w.press(Modifiers::COMMAND, Key::A);
    w.write("Tricks");
    w.click("Save");
    assert!(w.has("Tricks, 0 clips"));

    w.right_click("Tricks, 0 clips");
    w.h.get_by_label("Color").hover();
    w.settle();
    w.click("Coral");
    assert_eq!(w.fake.0.borrow().last("updateFolder")["color"], "coral");

    w.right_click("Tricks, 0 clips");
    w.click("Delete folder…");
    assert!(w.has("Delete Tricks?") && w.has("Clips and source files will remain in your library."));
    w.h.check_accessibility();
    w.press(Modifiers::COMMAND, Key::R);
    assert!(!w.app().model.is_indexing, "a question has the keyboard to itself");
    w.press(Modifiers::NONE, Key::Escape);
    assert!(w.has("Tricks, 0 clips"));
    w.right_click("Tricks, 0 clips");
    w.click("Delete folder…");
    w.click("Delete folder");
    assert!(!w.has("Tricks, 0 clips"));
    assert_eq!(w.app().model.destination, Destination::Library);

    w.right_click("Favorites, 0 clips");
    assert!(w.has("Edit folder…") && !w.has("Delete folder…"), "Favorites always stays");
}

#[test]
fn folders_make_themselves_and_go_away_again() {
    let mut w = Window::new(Library::filled());
    w.click("Auto-create folders");
    assert!(w.has("Added 2 folders.") && w.has("Harrow, 10 clips") && w.has("Games"));
    w.click("Games");
    assert!(!w.app().model.settings.show_games);
    w.click("Undo");
    assert!(!w.has("Games") && !w.has("Added 2 folders."));
}

#[test]
fn the_game_filter_narrows_the_page() {
    let mut w = Window::new(Library::filled());
    w.click("Harrow, 10 clips");
    assert!(w.has("10 clips") && w.shows("Most kills in Harrow: Bridge defended 12") && !w.shows("Beacon lit"));
    w.click("Best saves, 0 clips");
    w.click("All clips");
    assert!(w.has("30 clips"), "another page starts without a filter");
}

#[test]
fn games_that_do_not_fit_are_in_a_menu() {
    let mut library = Library::filled();
    for i in 0..12 { library.clips.push(clip(100 + i, &format!("A game with a long name {i}"), &format!("Clip {i}"), "2026-01-01T10:00:00", 0)) }
    let mut w = Window::new(library);
    w.click("More games");
    w.click("A game with a long name 9 (1)");
    assert!(w.has("1 clip") && w.has("A game with a long name 9, 1 clips") || w.has("A game with a long name 9, 1 clip"));
}

#[test]
fn shortcuts() {
    let mut w = Window::new(Library::filled());
    w.press(Modifiers::COMMAND, Key::O);
    assert_eq!(*w.picker.asked.borrow(), [Pick::Clips]);
    w.press(Modifiers::COMMAND, Key::F);
    w.write("gull bay");
    assert_eq!(w.app().model.search_text, "gull bay");
    w.press(Modifiers::COMMAND, Key::O);
    assert_eq!(w.picker.asked.borrow().len(), 1, "only the library imports");
    w.press(Modifiers::COMMAND, Key::R);
    assert!(w.app().model.is_indexing);
    w.press(Modifiers::COMMAND, Key::R);
    assert_eq!(w.fake.0.borrow().count("scanLibrary"), 1);
}

#[test]
fn searching() {
    let mut w = Window::new(Library::filled());
    w.app().model.go(Destination::Search);
    w.settle();
    assert!(w.has("Search by event, game, place, date or video format"));
    w.write("gull bay");
    w.fake.0.borrow_mut().held.push("searchWithStatus".into());
    w.press(Modifiers::NONE, Key::Enter);
    assert!(w.has("Searching your library…"));
    w.fake.0.borrow_mut().release("searchWithStatus");
    w.settle();
    assert!(w.has("10 results") && w.shows("Race won on Gull Bay"));
    w.write("!");
    assert!(!w.has("10 results"), "typing goes on in the field after a search");
    w.press(Modifiers::NONE, Key::Enter);
    assert!(w.has("No matching clips") && w.has("0 results"));
    w.click("Clear search");
    w.write("beacon");
    assert_eq!(w.app().model.search_text, "beacon");
}

#[test]
fn the_keyboard_reaches_every_clip() {
    let mut w = Window::new(Library::filled());
    let mut focused = Vec::new();
    for _ in 0..200 {
        w.h.key_press(Key::Tab);
        w.h.run_steps(2);
        if let Some(node) = w.h.query_all_by_role(Role::Button).find(|n| n.is_focused()) { focused.push(node.accesskit_node().label().unwrap_or_default()) }
    }
    for i in 1..=30 { assert!(focused.iter().any(|name| name.contains(&format!(" {i}, ")) && !name.starts_with("Most")), "clip {i} cannot be reached") }
    let mut w = Window::new(Library::filled());
    while !w.h.query_all_by_label_contains("Mirefall 25,").any(|n| n.is_focused()) { w.h.key_press(Key::Tab); w.h.run_steps(2) }
    w.save("focus");
    w.press(Modifiers::NONE, Key::Enter);
    assert_eq!(w.app().model.selected_clip.as_ref().unwrap().id, 25);
    w.press(Modifiers::NONE, Key::Escape);
    assert!(w.app().model.selected_clip.is_none());
}

#[test]
fn the_scan_button_tells_the_whole_story() {
    let mut w = Window::new(Library::filled());
    w.click("Scan library");
    w.event("batchChanged", json!({"state": "starting", "count": 2}));
    w.event("indexProgress", json!({"phase": "visionSegment", "jobId": 1, "completed": 2, "total": 4}));
    assert!(w.shows("Scanning, 22 percent") && w.has("Indexing status: Clip 1 of 2 · Analyzing video — segment 2 of 4"));
    assert!(!w.has("Scan library"));
    w.save("scanning");
    w.click("Stop after the current segment");
    assert!(w.shows("Stopping,"));
    w.event("batchChanged", json!({"state": "finished", "result": {"jobs": [{"id": 1, "clip_id": 1, "state": "failed_terminal"}]}}));
    assert!(w.has("Scan library") && w.has("1 clip needs attention"));
    w.save("attention");
    w.click("Show");
    assert_eq!(w.app().model.destination, Destination::Jobs);
}

#[test]
fn a_running_game_disables_the_scan() {
    let mut w = Window::new(Library::filled());
    w.app().model.set_game_running(true);
    w.settle();
    assert!(w.has("Paused while a game runs") && w.h.get_by_label("Scan library").accesskit_node().is_disabled());
    assert!(w.h.get_by_label("Import clips").accesskit_node().is_disabled());
    w.save("game-running");
}

#[test]
fn empty_loading_and_broken_libraries_explain_themselves() {
    let mut w = Window::new(Library { clips: vec![], ..Library::filled() });
    assert!(w.has("Your library is ready") && w.has("0 clips"));
    w.save("empty");
    w.click("Favorites, 0 clips");
    assert!(w.has("No favorites yet"));

    let mut library = Library::filled();
    library.held.push("listClips".into());
    let mut w = Window::new(library);
    assert!(w.has("Loading clips…") && !w.has("Your library is ready"), "loading is not the same as empty");
    w.fake.0.borrow_mut().release("listClips");
    w.settle();
    assert!(w.has("30 clips"));

    let mut library = Library::filled();
    library.failing.insert("listClips".into(), "database is locked".into());
    let mut w = Window::new(library);
    assert!(w.has("These clips could not be loaded") && w.has("Database is locked"));
    w.save("broken");
    w.fake.0.borrow_mut().failing.clear();
    w.click("Try again");
    assert!(w.has("30 clips"));

    let mut library = Library::filled();
    library.held.push("listClips".into());
    let mut w = Window::new(library);
    w.fake.0.borrow_mut().say(cv_app::engine::Incoming::Stopped { code: 1, restarting: false });
    w.settle();
    assert!(w.has("The indexing engine is not running"));
    w.click("Start again");
    assert_eq!(w.fake.0.borrow().revived, 1);
}

#[test]
fn the_sidebar_folds_and_changes_width() {
    let mut w = Window::new(Library::filled());
    let grip = |w: &Window| w.h.get_by_label("All, 30 clips").rect().left();
    let before = grip(&w);
    for (from, to, width) in [(219.0, 239.0, 239.0), (238.0, 500.0, 250.0), (249.0, 20.0, 206.0)] {
        w.h.drag_at([from, 500.0].into());
        w.h.step();
        w.h.hover_at([(from + to) / 2.0, 500.0].into());
        w.h.step();
        w.h.hover_at([to, 500.0].into());
        w.h.step();
        w.h.drop_at([to, 500.0].into());
        w.settle();
        assert_eq!(w.app().model.settings.sidebar_width, width);
    }
    assert_eq!(grip(&w), before - 14.0);
    w.click("Hide sidebar");
    assert!(!w.has("Scan library") && w.has("Show sidebar"));
    assert_eq!(grip(&w), 28.0);
    w.save("no-sidebar");
    w.click("Show sidebar");
    assert!(w.has("Scan library"));
}

#[test]
fn an_animation_ends_and_the_window_then_sleeps() {
    for reduce_motion in [false, true] {
        let mut w = Window::with(Library::filled(), Theme { reduce_motion, ..DARK }, 1.0, vec2(1280.0, 930.0));
        w.h.hover_at([600.0, 700.0].into());
        // Fails if something asks for another frame forever.
        w.h.run();
        w.click("Hide sidebar");
        w.h.run();
    }
}

/// The page draws what is on screen, however long the library is.
#[test]
fn ten_thousand_clips() {
    let mut library = Library::filled();
    library.clips = (0..10_000).map(|i| clip(i, ["Harrow", "Beacon"][(i % 2) as usize], &format!("Take {i}"), &format!("20{:02}-{:02}-11T20:15:00", 10 + i % 16, 1 + i % 12), 1)).collect();
    let mut w = Window::new(library);
    assert!(w.has("10000 clips"));
    assert!(w.h.query_all_by_label_contains("Take ").count() < 60);
    w.h.hover_at([700.0, 600.0].into());
    let started = Instant::now();
    for _ in 0..100 {
        w.h.event(Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta: vec2(0.0, -900.0), phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Trackpad, modifiers: Modifiers::NONE });
        w.h.step();
    }
    let frame = started.elapsed() / 100;
    println!("one scrolled frame of ten thousand clips: {frame:?}");
    assert!(frame.as_millis() < 100, "{frame:?}");
}
