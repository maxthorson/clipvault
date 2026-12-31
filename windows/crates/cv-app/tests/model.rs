//! The model against an invented engine: every flow of AppModel.swift.
mod common;
use common::{Library, clip, settle, start};
use cv_app::{engine::{Failure, Incoming}, model::{Destination, Effect, Model, STOPPING, UP_TO_DATE, VisionModel}, records::{EngineAction, Job}, settings::Settings};
use serde_json::json;
use std::{path::PathBuf, time::{Duration, Instant}};

fn names(m: &Model) -> Vec<&str> { m.folders.iter().map(|f| f.name.as_str()).collect() }

#[test]
fn a_ready_engine_fills_the_library() {
    let (m, fake, _) = start(Library::filled());
    assert_eq!((m.clips.len(), m.folders.len(), m.indexed_clip_count, m.status.as_str()), (30, 2, 30, "Ready"));
    assert!(m.page_loaded() && !m.setup_needs_attention());
    assert_eq!(fake.0.borrow().last("listClips"), json!({"limit": 100_000}));
}

#[test]
fn setup_opens_settings_and_steps_aside_when_done() {
    let mut library = Library::filled();
    library.settings["clipsFolder"] = "".into();
    library.models[0]["state"] = "missing".into();
    let (mut m, fake, picker) = start(library);
    assert_eq!((m.destination, m.status.as_str()), (Destination::Settings, "Choose your clips folder to finish setup"));
    picker.paths.borrow_mut().push("/new clips".into());
    m.choose_clips_folder();
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("updateSettings"), json!({"clipsFolder": "/new clips"}));
    assert_eq!(m.status, "Download the required local models to finish setup");
    fake.0.borrow_mut().models[0]["state"] = "ready".into();
    m.download_models();
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("downloadModels"), json!({"keys": ["vision"]}));
    assert_eq!((m.status.as_str(), m.setup_needs_attention()), ("Ready", false));
}

#[test]
fn a_scan_runs_through_and_reports() {
    let (mut m, fake, _) = start(Library::filled());
    m.scan();
    assert!(m.is_indexing);
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("scanLibrary"), json!({"folder": "/clips", "assumeStable": true}));
    m.scan();
    assert_eq!(fake.0.borrow().count("scanLibrary"), 1, "a second press starts nothing");
    let tell = |m: &mut Model, name: &str, p| { fake.0.borrow_mut().event(name, p); settle(m) };
    tell(&mut m, "batchChanged", json!({"state": "starting", "count": 2}));
    assert_eq!(m.indexing_detail, "Preparing 2 clips…");
    tell(&mut m, "indexProgress", json!({"phase": "visionSegment", "jobId": 1, "completed": 1, "total": 4}));
    assert_eq!((m.index_progress, m.indexing_detail.as_str()), (Some(0.25), "Analyzing video — segment 1 of 4"));
    let half_way = m.scan.fraction;
    assert!(half_way > 0.0 && half_way < 0.5);
    tell(&mut m, "indexProgress", json!({"phase": "jobStage", "jobId": 1, "state": "complete"}));
    assert_eq!((m.scan.clip(), m.scan.fraction), (2, 0.5));
    tell(&mut m, "batchChanged", json!({"state": "finished", "result": {"jobs": [
        {"id": 1, "state": "complete"}, {"id": 2, "clip_id": 5, "state": "failed_terminal", "error_code": "Decode", "error_message": "raw words"}]}}));
    assert!(!m.is_indexing && m.batch_needs_attention);
    assert_eq!(m.batch_notice, "1 clip needs attention");
}

#[test]
fn nothing_new_says_so_and_notices_are_kept() {
    let (mut m, _, _) = start(Library { new_clips: 0, ..Library::filled() });
    m.scan_library();
    settle(&mut m);
    assert_eq!((m.is_indexing, m.batch_notice.as_str()), (false, UP_TO_DATE));
    let (mut m, fake, _) = start(Library::filled());
    m.scan_library();
    settle(&mut m);
    fake.0.borrow_mut().say(Incoming::Event("batchChanged".into(), json!({"state": "finished", "result": {"jobs": []}})));
    settle(&mut m);
    assert_eq!(m.batch_notice, "", "a scan without problems is quiet");
    let mut library = Library::filled();
    library.failing.insert("scanLibrary".into(), "folder is offline".into());
    let (mut m, _, _) = start(library);
    m.scan_library();
    settle(&mut m);
    assert_eq!((m.is_indexing, m.batch_notice.as_str()), (false, "ValueError: folder is offline"));
}

#[test]
fn stopping_waits_for_the_engine() {
    let (mut m, fake, _) = start(Library::filled());
    m.scan();
    settle(&mut m);
    m.stop_indexing();
    settle(&mut m);
    assert!(m.is_indexing && m.is_stopping() && m.status == STOPPING);
    fake.0.borrow_mut().event("batchChanged", json!({"state": "finished", "result": {"jobs": [], "cancelled": true}}));
    settle(&mut m);
    assert_eq!((m.is_indexing, m.batch_notice.as_str()), (false, "Indexing stopped after the last completed segment"));
}

#[test]
fn selected_clips_are_scanned_and_a_cancelled_dialog_does_nothing() {
    let (mut m, fake, picker) = start(Library::filled());
    m.scan_selected();
    settle(&mut m);
    assert!(!m.is_indexing);
    picker.paths.borrow_mut().extend([PathBuf::from("/a.mp4"), "/b.mkv".into()]);
    m.scan_selected();
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("processJobsAsync"), json!({"jobIds": [1, 2]}));
    assert!(m.is_indexing);
}

#[test]
fn a_running_game_holds_the_scan() {
    let (mut m, fake, _) = start(Library::filled());
    m.set_game_running(true);
    m.scan();
    settle(&mut m);
    assert_eq!((m.is_indexing, m.status.as_str()), (false, "Indexing waits until the game closes"));
    assert_eq!(fake.0.borrow().last("setGameActivity"), json!({"active": true}));
    m.set_game_running(false);
    m.scan();
    assert!(m.is_indexing);
}

#[test]
fn a_star_answers_at_once_and_goes_back_if_saving_fails() {
    let (mut m, fake, _) = start(Library::filled());
    m.toggle_favorite(4);
    assert!(m.clip(4).unwrap().favorite, "before the engine answers");
    settle(&mut m);
    assert_eq!(m.folders[0].clip_count, 1);
    fake.0.borrow_mut().failing.insert("setFavorite".into(), "disk is full".into());
    m.toggle_favorite(4);
    assert!(!m.clip(4).unwrap().favorite);
    settle(&mut m);
    assert!(m.clip(4).unwrap().favorite);
    assert_eq!(m.status, "Disk is full");
}

#[test]
fn removing_a_star_in_favorites_takes_the_clip_away() {
    let mut library = Library::filled();
    library.clips[3]["favorite"] = true.into();
    let (mut m, _, _) = start(library);
    m.go(Destination::Folder(1));
    assert!(!m.page_loaded(), "the old page's clips are not shown under the new title");
    settle(&mut m);
    assert_eq!(m.clips.len(), 1);
    m.toggle_favorite(4);
    settle(&mut m);
    assert!(m.clips.is_empty());
}

#[test]
fn folders_are_made_changed_filled_and_deleted() {
    let (mut m, fake, _) = start(Library::filled());
    m.create_folder("Trick shots", "target", "coral");
    settle(&mut m);
    let new = m.folders.last().unwrap().clone();
    assert_eq!((m.destination, new.name.as_str(), new.icon.as_str()), (Destination::Folder(new.id), "Trick shots", "target"));
    m.assign(7, new.id);
    settle(&mut m);
    assert_eq!(m.folder(new.id).unwrap().clip_count, 1);
    m.update_folder(&new, Some("Trick shots"), "star", "blue");
    assert_eq!(fake.0.borrow().last("updateFolder"), json!({"folderId": new.id, "icon": "star", "color": "blue"}), "an unchanged name is not sent");
    m.unassign(7, new.id);
    settle(&mut m);
    assert_eq!(m.folder(new.id).unwrap().clip_count, 0);
    m.delete_folder(new.id);
    settle(&mut m);
    assert_eq!((m.destination, m.folders.len()), (Destination::Library, 2));
    fake.0.borrow_mut().failing.insert("createFolder".into(), "a folder with that name exists".into());
    m.create_folder("Best saves", "folder", "");
    settle(&mut m);
    assert_eq!(m.folder_notice, "A folder with that name exists");
}

#[test]
fn made_folders_can_be_undone() {
    let (mut m, _, _) = start(Library::filled());
    m.generate_folders();
    settle(&mut m);
    assert_eq!((names(&m), m.folder_notice.as_str()), (vec!["Favorites", "Best saves", "Harrow", "Beacon"], "Added 2 folders."));
    m.go(Destination::Folder(50));
    m.undo_generated_folders();
    settle(&mut m);
    assert_eq!((names(&m), m.destination, m.folder_notice.as_str()), (vec!["Favorites", "Best saves"], Destination::Library, ""));
    m.generate_folders();
    settle(&mut m);
    m.generate_folders();
    settle(&mut m);
    assert_eq!(m.folder_notice, "Your folders are up to date.");
}

#[test]
fn a_late_answer_never_replaces_the_page() {
    let mut library = Library::filled();
    library.held.push("listClips".into());
    let (mut m, fake, _) = start(library);
    m.go(Destination::Folder(1));
    m.go(Destination::Library);
    fake.0.borrow_mut().clips.truncate(3);
    fake.0.borrow_mut().release("listClips");
    let version = m.clips_version;
    settle(&mut m);
    assert_eq!((m.clips.len(), m.clips_version), (3, version + 1), "only the newest answer counts");
}

#[test]
fn search_forgets_old_answers_and_results() {
    let mut library = Library::filled();
    library.held.push("searchWithStatus".into());
    let (mut m, fake, _) = start(library);
    m.set_search_text("harbor".into());
    m.search();
    assert!(m.searching);
    m.set_search_text("beacon".into());
    assert!(!m.searching);
    m.search();
    fake.0.borrow_mut().release("searchWithStatus");
    settle(&mut m);
    assert_eq!((m.search_results.len(), m.searched), (10, true));
    m.set_search_text("beaco".into());
    assert!(m.search_results.is_empty() && !m.searched, "results never sit under other words");
    m.set_search_text("  ".into());
    m.search();
    assert!(!m.searching);
    fake.0.borrow_mut().failing.insert("searchWithStatus".into(), "index is damaged".into());
    m.set_search_text("x".into());
    m.search();
    settle(&mut m);
    assert_eq!(m.search_notice, "ValueError: index is damaged");
}

#[test]
fn a_crash_ends_the_scan_keeps_the_page_and_is_logged() {
    let (mut m, fake, _) = start(Library::filled());
    m.scan();
    settle(&mut m);
    fake.0.borrow_mut().say(Incoming::Diagnostic("Traceback: no memory\n".into()));
    fake.0.borrow_mut().say(Incoming::Stopped { code: 9, restarting: true });
    settle(&mut m);
    assert!(!m.is_indexing && !m.engine_down && m.clips.len() == 30);
    assert!(m.batch_notice.contains("starting again"));
    assert_eq!((m.new_problems, m.logs[0].detail.as_str()), (1, "Exit code 9\nTraceback: no memory\n"));
    fake.0.borrow_mut().say(Incoming::Stopped { code: 9, restarting: false });
    settle(&mut m);
    assert!(m.engine_down);
    m.restart_engine();
    assert_eq!((m.engine_down, fake.0.borrow().revived), (false, 1));
    fake.0.borrow_mut().say(Incoming::Ready);
    settle(&mut m);
    assert_eq!(m.status, "Ready");
    m.shut_down();
    assert!(fake.0.borrow().closed);
}

#[test]
fn without_an_engine_requests_fail_instead_of_hanging() {
    let mut m = Model::new(Settings::default(), Err("Clipvault's engine is missing.".into()), Box::new(common::Picker::default()));
    m.set_search_text("beacon".into());
    m.search();
    settle(&mut m);
    assert!(m.engine_down && !m.can_restart() && !m.searching);
    assert_eq!(m.search_notice, Failure::NotRunning.to_string());
}

#[test]
fn a_page_that_fails_to_load_says_why() {
    let mut library = Library::filled();
    library.failing.insert("listClips".into(), "database is locked".into());
    let (mut m, fake, _) = start(library);
    assert_eq!((m.page_error.as_str(), m.page_loaded()), ("Database is locked", false));
    fake.0.borrow_mut().failing.clear();
    m.refresh();
    settle(&mut m);
    assert!(m.page_error.is_empty() && m.page_loaded());
}

#[test]
fn logs_count_new_problems_until_they_are_seen() {
    let (mut m, fake, _) = start(Library::filled());
    let entry = |id: i64, level: &str, count: i64| json!({"id": id, "level": level, "source": "scan", "message": "m", "count": count});
    for e in [entry(1, "error", 1), entry(1, "error", 2), entry(2, "info", 1), entry(3, "warning", 1)] { fake.0.borrow_mut().event("logAdded", e) }
    settle(&mut m);
    assert_eq!((m.new_problems, m.logs.len(), m.logs[0].id), (2, 3, 3), "a repeat is not a new problem");
    m.go(Destination::Logs);
    assert_eq!(m.new_problems, 0);
}

#[test]
fn a_slow_drive_does_not_hold_up_the_window() {
    let (mut m, _, _) = start(Library::filled());
    m.exists = |_| { std::thread::sleep(Duration::from_millis(400)); false };
    let began = Instant::now();
    m.open_id(3);
    settle(&mut m);
    assert!(began.elapsed() < Duration::from_millis(300), "{:?}", began.elapsed());
    assert!(m.selected_clip.is_some() && m.next_check().is_some());
    std::thread::sleep(Duration::from_millis(500));
    settle(&mut m);
    assert!(m.selected_clip.is_none() && m.batch_notice.starts_with("Source unavailable"));
}

#[test]
fn opening_needs_the_file_and_navigation_closes_the_clip() {
    let mut library = Library::filled();
    let mut gone = clip(99, "Harrow", "Lost take", "", 0);
    gone["filepath"] = "/nowhere/take.mp4".into();
    library.clips.push(gone);
    let (mut m, _, _) = start(library);
    m.open_id(99);
    settle(&mut m);
    assert!(m.selected_clip.is_none() && m.batch_notice.starts_with("Source unavailable"));
    m.open_id(3);
    settle(&mut m);
    assert_eq!(m.selected_clip.as_ref().unwrap().id, 3);
    m.go(Destination::Library);
    assert!(m.selected_clip.is_none(), "also when the page is the same");
    m.reveal(3);
    settle(&mut m);
    assert!(matches!(m.effects[..], [Effect::Reveal(_)]));
}

#[test]
fn a_failed_job_is_retried_by_itself() {
    let (mut m, fake, _) = start(Library::filled());
    m.jobs = vec![Job::read(&json!({"id": 8, "clip_id": 5, "filename": "take-5.mp4", "state": "failed_retryable"})).unwrap()];
    m.perform(EngineAction::RetryClip, Some(5));
    settle(&mut m);
    assert_eq!((fake.0.borrow().last("retryJob"), fake.0.borrow().last("processJobsAsync")), (json!({"jobId": 8}), json!({"jobIds": [8]})));
    assert_eq!((m.is_indexing, m.indexing_detail.as_str()), (true, "Resuming take-5.mp4…"));
}

#[test]
fn an_export_goes_where_it_was_told() {
    let (mut m, fake, picker) = start(Library::filled());
    picker.paths.borrow_mut().push("/out/take.mp4".into());
    let clip = m.clip(2).unwrap().clone();
    m.export(&clip);
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("exportClip"), json!({"clipId": 2, "destination": "/out/take.mp4", "overwrite": true}));
    assert_eq!(m.status, "Exported take-2.mp4");
}

#[test]
fn a_game_still_holds_the_scan_after_a_crash() {
    let (mut m, fake, _) = start(Library::filled());
    assert_eq!(fake.0.borrow().last("setGameActivity"), json!({"active": false}));
    m.set_game_running(true);
    settle(&mut m);
    fake.0.borrow_mut().say(Incoming::Stopped { code: 9, restarting: true });
    fake.0.borrow_mut().say(Incoming::Ready);
    settle(&mut m);
    assert_eq!(fake.0.borrow().count("setGameActivity"), 3);
    assert_eq!(fake.0.borrow().last("setGameActivity"), json!({"active": true}));
    assert!(m.is_game_running && m.status.starts_with("Game running"));
}

#[test]
fn another_video_model_is_chosen_and_kept_only_if_the_engine_agrees() {
    let (mut m, fake, _) = start(Library::filled());
    assert_eq!(m.vision_model, VisionModel::Usual);
    fake.0.borrow_mut().models[0]["state"] = "missing".into();
    m.choose_vision_model(VisionModel::Lighter);
    settle(&mut m);
    assert_eq!(fake.0.borrow().last("updateSettings"), json!({"visionModel": "qwen2.5-vl-7b"}));
    assert!(m.vision_model == VisionModel::Lighter && !m.required_models_ready() && m.can_change_vision_model());
    fake.0.borrow_mut().failing.insert("updateSettings".into(), "models cannot be changed while indexing is active".into());
    m.choose_vision_model(VisionModel::Usual);
    settle(&mut m);
    assert_eq!((m.vision_model, m.model_runtime_message.as_str()), (VisionModel::Lighter, "Models cannot be changed while indexing is active"));
    fake.0.borrow_mut().failing.clear();
    m.scan();
    let asked = fake.0.borrow().count("updateSettings");
    m.choose_vision_model(VisionModel::Usual);
    assert_eq!(fake.0.borrow().count("updateSettings"), asked, "not during a scan");
}

#[test]
fn the_saved_video_model_is_shown() {
    let mut library = Library::filled();
    library.settings["visionModel"] = "qwen2.5-vl-7b".into();
    assert_eq!(start(library).0.vision_model, VisionModel::Lighter);
}
