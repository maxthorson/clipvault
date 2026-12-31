//! The finished screens, used as a person would: by name, pointer and
//! keyboard, through the real renderer and an invented engine. Pictures go to
//! the build folder.
mod common;
use common::{Library, clip, folder, log, start, window::{DARK, Window}};
use cv_app::{app::App, model::{Destination, Pick, VisionModel}, theme::{Accent, Theme}};
use eframe::egui::{Context, Event, Key, Modifiers, RawInput, ViewportCommand, ViewportEvent, ViewportId, accesskit::Role, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use std::time::Instant;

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
    assert!(w.has("1 clip") && w.has("A game with a long name 9, 1 clip"));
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

#[test]
fn activity_shows_what_happened_to_each_clip() {
    let mut w = Window::new(Library::scanned());
    w.click("Activity");
    for name in ["All, 30 clips", "Working, 1 clip", "Needs attention, 3 clips", "Waiting, 1 clip", "Finished, 25 clips", "1 waiting",
        "Beacon lit 2, Did not finish", "Bridge defended 1, Listening for speech", "Take 30, Finished in 44s · no moments · 2 hours ago"] { assert!(w.has(name), "{name} is missing") }
    w.h.check_accessibility();
    w.save("activity");
    assert!(w.h.query_all_by_label_contains("Take ").count() < 20, "only the rows on screen are drawn");

    w.click("Beacon lit 2, Did not finish");
    assert_eq!(w.fake.0.borrow().last("getJobActivity")["jobId"], 2);
    for name in ["What was found", "Models used", "Earlier tries", "Log", "An invented model", "Show in File Explorer", "Read the file, done, 59 s, 2 audio tracks, under 1s", "Transcribe speech, reused, Kept from last time · 102 words"] {
        assert!(w.has(name), "{name} is missing");
    }
    assert!(!w.has("Open clip"), "only a finished clip can be opened from here");
    assert!(w.shows("failed terminal"));
    w.h.check_accessibility();
    w.save("activity-open");
    // A change to the open clip brings its steps up to date.
    let before = w.fake.0.borrow().count("getJobActivity");
    w.fake.0.borrow_mut().jobs[1]["state"] = "queued".into();
    w.app().model.refresh();
    w.settle();
    assert_eq!(w.fake.0.borrow().count("getJobActivity"), before + 1);
    w.click("Beacon lit 2, Waiting");
    assert!(!w.has("What was found"));

    w.click("Finished, 25 clips");
    assert!(!w.has("Race won 3, Did not finish"));
    w.click("Take 30, Finished in 44s · no moments · 2 hours ago");
    w.click("Open clip");
    assert_eq!(w.app().model.selected_clip.as_ref().unwrap().id, 30);
}

#[test]
fn a_failed_clip_can_be_tried_again() {
    let mut w = Window::new(Library::scanned());
    w.click("Activity");
    // The clip that needs a tool offers the command. The others try again.
    let copy = w.h.query_all_by_role(Role::Button).filter_map(|n| n.accesskit_node().label()).filter(|l| l.starts_with("Copy")).count();
    assert_eq!(copy, 1);
    w.h.get_all_by_label("Try again").next().unwrap().click();
    w.settle();
    assert_eq!(w.fake.0.borrow().last("retryJob")["jobId"], 2);
    assert!(w.app().model.is_indexing);
    assert!(w.h.query_all_by_label("Try again").all(|n| n.accesskit_node().is_disabled()), "one scan at a time");
    w.save("activity-indexing");
}

#[test]
fn activity_starts_empty() {
    let mut w = Window::new(Library::filled());
    w.click("Activity");
    assert!(w.has("Nothing here yet") && w.has("Scan your library and each clip will show what was read, how long it took and what was found."));
    w.save("activity-empty");
    // A first scan shows its progress and the empty filter in place of the explanation.
    w.app().model.is_indexing = true;
    w.settle();
    assert!(w.has("All, 0 clips") && w.has("Indexing…") && !w.has("Nothing here yet"));
}

#[test]
fn logs_are_filtered_copied_and_cleared() {
    let mut w = Window::new(Library::scanned());
    w.click("Logs");
    for name in ["All", "Errors, 2 entries", "Warnings, 1 entry", "Info, 1 entry", "From anywhere", "Happened 3 times", "Try again", "Scan library"] { assert!(w.has(name), "{name} is missing") }
    w.h.check_accessibility();
    w.save("logs");
    let row = "“take-2.mp4” could not be read.";
    w.h.get_by_label_contains(row).click();
    w.settle();
    assert!(w.shows("moov atom not found"));
    w.save("logs-open");
    assert!(w.h.get_by_label_contains("Indexing started for 5 clips.").accesskit_node().is_disabled(), "there is nothing behind this one");

    w.click("From anywhere");
    w.click("Models");
    assert!(w.shows("ran out of memory") && !w.shows(row));
    w.h.get_by_label("Copy").click();
    w.h.run_steps(3);
    assert!(w.has("Copied"));
    w.settle();
    assert!(w.has("Copy"), "it says so for a moment only");
    w.h.run_steps(30);
    w.click("Models");
    w.click("Everything");
    w.h.get_by_label("Find in logs").click();
    w.settle();
    w.write("nothing like this");
    assert!(w.has("Nothing matches") && w.has("Try a different filter."));
    w.press(Modifiers::COMMAND, Key::A);
    w.write("TAKE-1");
    assert!(w.shows("Indexing started for 5 clips.") && !w.shows(row));

    w.click("Clear");
    assert!(w.has("Clear all logs?") && w.has("This removes the log history. Your clips and index stay as they are."));
    w.save("logs-clear");
    w.click("Cancel");
    assert!(w.shows("Indexing started for 5 clips."));
    w.click("Clear");
    w.click("Clear logs");
    assert!(w.has("No logs yet"));
    assert_eq!(w.fake.0.borrow().count("clearLogs"), 1);
}

#[test]
fn older_logs_and_raw_output() {
    let mut library = Library::filled();
    library.logs = (1..=300).rev().map(|i| log(i, "info", "engine", &format!("Line {i}"), json!({}))).collect();
    let mut w = Window::new(library);
    w.click("Logs");
    assert!(w.app().model.more_logs);
    w.app().model.diagnostic = "Traceback: an invented line".into();
    w.h.hover_at([700.0, 600.0].into());
    w.h.event(Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta: vec2(0.0, -20000.0), phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Trackpad, modifiers: Modifiers::NONE });
    w.settle();
    w.settle();
    w.click("Raw engine output");
    w.settle();
    assert!(w.shows("an invented line"));
    w.click("Show older");
    assert_eq!(w.fake.0.borrow().last("listLogs")["before"], 1);
}

#[test]
fn settings_change_the_app() {
    // High enough for the whole page, so every button can be pressed without scrolling.
    let mut w = Window::with(Library::filled(), DARK, 1.0, vec2(1280.0, 1200.0));
    w.click("Settings");
    for name in ["Appearance", "Library", "Local intelligence", "Clips folder", "/clips", "0 selected", "Invented vision, Ready, example/vision", "Models are not loaded"] { assert!(w.has(name), "{name} is missing") }
    assert!(!w.has("Finish setup"));
    w.h.check_accessibility();
    w.save("settings");
    w.click("Coral accent");
    assert_eq!(w.app().model.settings.accent.name(), "Coral");
    w.click("Load models");
    assert!(w.has("3 required models loaded") && w.has("Required models are loaded."));
    assert!(w.h.get_by_label("Load models").accesskit_node().is_disabled());
    w.click("Unload models");
    assert!(w.has("Models are not loaded"));
    w.click("Choose game apps…");
    w.click("Choose folder…");
    assert_eq!(w.picker.asked.borrow().len(), 2);
}

#[test]
fn the_first_run_leads_through_setup() {
    let mut library = Library { settings: json!({"clipsFolder": "", "gameBundleIDs": []}), clips: vec![], ..Library::filled() };
    for m in library.models.as_array_mut().unwrap() { m["state"] = "missing".into() }
    let mut w = Window::new(library);
    assert_eq!(w.app().model.destination, Destination::Settings, "it opens where the work is");
    for name in ["Finish setup", "Choose a clips folder", "Download the required local models", "Not selected", "Invented vision, Required, example/vision"] { assert!(w.has(name), "{name} is missing") }
    assert!(w.h.get_by_label("Index a test clip…").accesskit_node().is_disabled());
    w.h.check_accessibility();
    w.save("first-run");

    w.picker.paths.borrow_mut().push("/clips".into());
    w.h.get_all_by_label("Choose folder…").next().unwrap().click();
    w.settle();
    assert!(w.has("Clips folder selected"));
    w.fake.0.borrow_mut().held.push("downloadModels".into());
    w.click("Download required models");
    assert!(w.has("Downloading…"));
    w.event("modelDownloadProgress", json!({"phase": "downloading", "displayName": "Invented vision", "modelIndex": 1, "modelCount": 3}));
    assert!(w.has("Downloading Invented vision (1 of 3)…"));
    w.save("downloading");
    for m in w.fake.0.borrow_mut().models.as_array_mut().unwrap() { m["state"] = "ready".into() }
    w.fake.0.borrow_mut().release("downloadModels");
    w.settle();
    assert!(!w.has("Finish setup"));
}

#[test]
fn clips_can_be_dropped_on_the_window() {
    use eframe::egui::HoveredFile;
    let hover = |w: &mut Window, names: &[&str]| {
        w.h.input_mut().hovered_files = names.iter().map(|n| HoveredFile { path: Some(n.into()), ..Default::default() }).collect();
        w.h.run_steps(20);
    };
    let mut w = Window::new(Library::filled());
    hover(&mut w, &["/new/a.MP4", "/new/b.mkv", "/new/notes.txt"]);
    assert!(w.has("Drop to scan 2 clips. The files stay where they are."));
    w.save("drop");
    hover(&mut w, &["/new/notes.txt"]);
    assert!(w.shows("No clips in this selection"));
    hover(&mut w, &[]);
    assert!(!w.shows("No clips in this selection"));
    w.app().model.set_game_running(true);
    hover(&mut w, &["/new/a.mp4"]);
    assert!(w.shows("Paused while a game runs. Drop"));
}

#[test]
fn the_new_pages_render_in_light_and_at_the_smallest_size() {
    let light = Theme { dark: false, ..DARK };
    for (name, theme, size) in [("light", light, vec2(1280.0, 930.0)), ("small", Theme { contrast: true, ..DARK }, vec2(980.0, 640.0))] {
        let mut w = Window::with(Library::scanned(), theme, 2.0, size);
        w.click("Activity");
        w.click("Beacon lit 2, Did not finish");
        w.save(&format!("activity-open-{name}"));
        w.app().model.go(Destination::Logs);
        w.settle();
        w.save(&format!("logs-{name}"));
        w.app().model.go(Destination::Settings);
        w.settle();
        w.save(&format!("settings-{name}"));
    }
}

#[test]
fn a_lighter_video_model_can_be_chosen() {
    let mut library = Library::filled();
    library.graphics_notice = "This graphics card has 8.0 GB of memory. Qwen2.5-VL 7B needs less memory and can be chosen in Settings.".into();
    let mut w = Window::new(library);
    w.click("Settings");
    assert!(w.has("Video model") && w.has("This graphics card has 8.0 GB of memory. Qwen2.5-VL 7B needs less memory."));
    w.h.check_accessibility();
    w.save("settings-video-model");
    let lighter = "Qwen2.5-VL 7B. Needs less memory. Works best with 8 GB of graphics memory or more. 5.5 GB download.";
    w.click(lighter);
    w.save("settings-switch-model");
    w.click("Cancel");
    assert_eq!(w.app().model.vision_model, VisionModel::Usual);
    w.click(lighter);
    w.click("Switch model");
    assert_eq!(w.app().model.vision_model, VisionModel::Lighter);
    assert_eq!(w.fake.0.borrow().last("updateSettings"), json!({"visionModel": "qwen2.5-vl-7b"}));
}

#[test]
fn closing_the_window_keeps_clipvault_running() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, start(Library::filled()).0);
    let mut close = RawInput::default();
    close.viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
    let mut told = |app: &mut App, input: &RawInput, act: fn(&mut App, &Context)| {
        ctx.run_logic(input, |ctx| act(app, ctx)).viewport_commands.remove(&ViewportId::ROOT).unwrap_or_default()
    };
    // Without an icon near the clock nobody could open it again.
    assert!(told(&mut app, &close, App::closing).is_empty() && !app.is_hidden());
    app.stays = true;
    assert!(told(&mut app, &RawInput::default(), App::closing).is_empty() && !app.is_hidden());
    assert_eq!(told(&mut app, &close, App::closing), [ViewportCommand::CancelClose, ViewportCommand::Visible(false)]);
    assert!(app.is_hidden());
    assert_eq!(told(&mut app, &RawInput::default(), App::open), [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus]);
    assert!(!app.is_hidden());
    assert_eq!(told(&mut app, &RawInput::default(), App::quit), [ViewportCommand::Close]);
    assert!(told(&mut app, &close, App::closing).is_empty() && !app.is_hidden(), "quitting closes it for real");
}
