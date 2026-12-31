//! One clip's page with a real file and the real player, but no speaker. The
//! clip is made by the `ffmpeg` on this computer: red on the left, blue on the
//! right, twelve seconds, with two tones as its tracks.
mod common;
use common::{Library, window::{DARK, Window}};
use cv_app::{model::Destination, theme::{Accent, Theme}};
use cv_player::Player;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Rect, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};
use std::{path::{Path, PathBuf}, process::Command, sync::OnceLock, time::{Duration, Instant}};

fn video() -> PathBuf {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    MADE.get_or_init(|| {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("halves-{}.mp4", std::process::id()));
        let picture = "color=red:s=320x180:r=30:d=12,drawbox=x=160:y=0:w=160:h=180:color=blue:t=fill,format=yuv420p";
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-t", "12", "-i", "sine=440:r=48000", "-f", "lavfi", "-t", "12", "-i", "sine=1000:r=48000"]);
        c.args(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-c:v", "mpeg4", "-q:v", "2", "-g", "30", "-c:a", "aac"]).arg(&path);
        assert!(c.status().expect("these tests need ffmpeg on the PATH").success());
        path
    }).clone()
}

fn detailed() -> Value {
    let moment = |at: f64, title: &str, kind: &str, scope: &str| json!({"start": at, "end": at + 1.0, "title": title, "kind": kind, "scope": scope});
    let words = ["Hold the bridge", "They are coming over the wall on the left, and there are more of them behind the gate", "Nice", "Fall back"];
    let speech: Vec<_> = (0..40).map(|i| json!({"start": i as f64 * 0.3, "end": i as f64 * 0.3 + 0.3, "text": format!("{} {i}", words[i % 4]), "track": i / 10 % 2, "channel": if i / 10 % 2 == 0 { "Mic" } else { "Game" }})).collect();
    json!({
        "id": 1, "game": "Harrow", "title": "Bridge defended", "filename": "take-1.mp4", "filepath": video(), "recorded_at": "2026-05-03T20:15:00", "duration": 12.0,
        "map_name": "Mirefall", "hud_available": true, "favorite": false, "audio_tracks": ["Game", "Mic"],
        "moments": [moment(3.0, "Kill", "kill", "player"), moment(6.0, "Death", "death", "player"), moment(9.0, "Round won", "round won", "match")],
        "transcript": "Hold the bridge", "transcript_segments": speech,
        "areas": [{"name": "Gatehouse", "start": 4.0}], "media": {"markers": [{"name": "Marker 1", "start": 7.0}]},
        "detail_sections": [
            {"title": "Match", "fields": [{"label": "Mode", "value": "Siege"}, {"label": "Result", "value": "Won in the last round after a long defence of the northern gate"}]},
            {"title": "Recording", "fields": [{"label": "Size", "value": "320 × 180"}]},
        ],
    })
}

fn library(clip: Value) -> Library {
    let mut library = Library::filled();
    library.clips[0] = clip;
    library
}
fn window(clip: Value) -> Window { Window::with(library(clip), DARK, 1.0, vec2(1280.0, 1100.0)) }

trait Page {
    fn open(&mut self);
    fn player(&mut self) -> &Player;
    fn until(&mut self, what: &str, done: impl Fn(&Player) -> bool);
    fn at(&mut self, seconds: f64) -> bool;
    fn tap(&mut self, modifiers: Modifiers, key: Key);
}
impl Page for Window {
    fn open(&mut self) {
        let clip = self.app().model.clip(1).unwrap().clone();
        self.app().model.open(clip);
        self.h.run_steps(3);
        self.until("the clip opens", |p| p.is_ready() && !p.is_seeking());
    }
    fn player(&mut self) -> &Player { self.app().pages.clip.player().unwrap() }
    fn until(&mut self, what: &str, done: impl Fn(&Player) -> bool) {
        let begun = Instant::now();
        while !done(self.player()) {
            assert!(begun.elapsed() < Duration::from_secs(20), "waited too long until {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.h.step();
        }
        self.h.run_steps(2);
    }
    fn at(&mut self, seconds: f64) -> bool { (self.player().time() - seconds).abs() < 0.02 }
    fn tap(&mut self, modifiers: Modifiers, key: Key) { self.h.key_press_modifiers(modifiers, key); self.h.run_steps(2) }
}

#[test]
fn the_page_shows_the_clip_and_everything_has_a_name() {
    let mut w = window(detailed());
    w.open();
    w.h.check_accessibility();
    for name in ["All clips", "Favorite", "Show in File Explorer", "Export", "Bridge defended", "Video of Bridge defended", "Harrow · Mirefall · May 3, 2026 at 8:15\u{202F}PM",
        "Timeline", "Previous moment", "Play", "Next moment", "Volume", "Full screen", "Your kill, Your death, Win", "Kill at 0:03, you", "Round won at 0:09, match",
        "Game", "Mic", "This clip has 2 audio tracks", "Transcript", "Details", "0:00, Hold the bridge 0"] {
        assert!(w.has(name), "{name} is missing");
    }
    // The picture itself, through the window's own renderer.
    let place = w.h.get_by_label("Video of Bridge defended").rect();
    assert!((place.width() / place.height() - 16.0 / 9.0).abs() < 0.01);
    let shot = w.h.render().unwrap();
    let color = |x: f32| shot.get_pixel((place.left() + place.width() * x) as u32, place.center().y as u32).0;
    let (left, right) = (color(0.25), color(0.75));
    assert!(left[0] > 220 && left[2] < 40, "the left is red, not {left:?}");
    assert!(right[2] > 220 && right[0] < 40, "the right is blue, not {right:?}");
    w.save("clip-dark");
    w.click("Details");
    for name in ["Copy details", "Jump to", "Marker 1, 0:07", "Gatehouse, 0:04", "Match", "Mode", "Siege", "320 × 180"] { assert!(w.has(name), "{name} is missing") }
    w.h.check_accessibility();
    w.save("clip-details");
    w.click("Copy details");
    let light = Theme { dark: false, accent: Accent::Mint, ..DARK };
    let mut w = Window::with(library(detailed()), light, 2.0, vec2(980.0, 640.0));
    w.open();
    let apart = |w: &Window, names: &[&str]| {
        let places: Vec<_> = names.iter().map(|n| w.h.query_all_by_label(n).map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap_or_else(|| panic!("{n} is missing"))).collect();
        for pair in places.windows(2) { assert!(pair[0].right() <= pair[1].left(), "{names:?} overlap: {places:?}") }
    };
    apart(&w, &["All clips", "Favorite", "Show in File Explorer", "Export"]);
    apart(&w, &["Previous moment", "Play", "Next moment", "Volume", "Full screen"]);
    w.save("clip-light-small");
}

#[test]
fn every_control_moves_the_same_player() {
    let mut w = window(detailed());
    w.open();
    assert!(w.at(0.0) && !w.player().is_playing());
    w.click("Kill at 0:03, you");
    w.until("it plays from just before the kill", |p| p.is_playing() && p.time() > 1.6);
    assert!(w.player().time() < 6.0 && w.has("Pause"));
    w.tap(Modifiers::NONE, Key::Space);
    assert!(!w.player().is_playing() && w.has("Play"));
    w.h.get_by_label("Details").click();
    w.h.run_steps(2);
    w.h.get_by_label("Marker 1, 0:07").click();
    w.h.run_steps(2);
    assert!(w.player().is_playing() && w.player().time() >= 7.0);
    w.tap(Modifiers::NONE, Key::Space);

    // Arrows step, and hold still at the ends.
    let now = w.player().time();
    w.tap(Modifiers::NONE, Key::ArrowLeft);
    assert!(w.at(now - 5.0) && !w.player().is_playing());
    for _ in 0..3 { w.tap(Modifiers::NONE, Key::ArrowRight) }
    assert!(w.at(12.0), "{}", w.player().time());
    // After the end it begins again.
    w.until("the last picture", |p| !p.is_seeking());
    w.tap(Modifiers::NONE, Key::Space);
    w.until("it starts over", |p| p.is_playing() && p.time() < 2.0);
    w.tap(Modifiers::NONE, Key::Space);

    // From moment to moment. Without one before it, the beginning.
    w.tap(Modifiers::COMMAND, Key::ArrowRight);
    assert!(w.player().time() >= 1.5 && w.player().time() < 3.0 && w.player().is_playing());
    w.tap(Modifiers::COMMAND, Key::ArrowRight);
    assert!(w.player().time() >= 4.5 && w.player().time() < 6.0);
    w.tap(Modifiers::COMMAND, Key::ArrowLeft);
    assert!(w.player().time() >= 1.5 && w.player().time() < 3.0);
    w.tap(Modifiers::COMMAND, Key::ArrowLeft);
    assert!(w.player().time() < 1.0);
    w.tap(Modifiers::NONE, Key::Space);
    w.h.get_by_label("Video of Bridge defended").click();
    w.h.run_steps(2);
    assert!(w.player().is_playing(), "a click on the video plays");
}

#[test]
fn the_timeline_follows_the_pointer() {
    let mut w = window(detailed());
    w.open();
    w.tap(Modifiers::NONE, Key::Space);
    let line = w.h.get_by_label("Timeline").rect();
    let place = |part: f32| pos2(line.left() + line.width() * part, line.center().y);
    w.h.drag_at(place(0.25));
    w.h.run_steps(2);
    assert!(w.at(3.0) && w.player().is_scrubbing() && w.player().is_playing(), "a press moves at once: {}", w.player().time());
    w.h.hover_at(place(0.5));
    w.h.run_steps(2);
    assert!(w.at(6.0));
    w.h.hover_at(pos2(line.right() + 90.0, line.bottom() + 90.0));
    w.h.run_steps(2);
    assert!(w.at(12.0), "outside the strip it keeps following");
    w.h.hover_at(place(0.5));
    w.h.run_steps(2);
    w.h.drop_at(place(0.5));
    w.h.run_steps(2);
    assert!(!w.player().is_scrubbing());
    w.until("it plays on", |p| p.is_playing() && p.time() > 6.1);
    assert!(w.player().time() < 9.0);
}

#[test]
fn a_quick_tap_moves_the_timeline_and_the_volume() {
    let mut w = window(detailed());
    w.open();
    let tap = |w: &mut Window, name: &str, part: f32| {
        let bar = w.h.get_by_label(name).rect();
        let pos = pos2(bar.left() + bar.width() * part, bar.center().y);
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        // All in one frame, as a touchpad or a busy computer sends it.
        w.h.input_mut().events.extend([Event::PointerMoved(pos), button(true), button(false), Event::PointerGone]);
        w.h.run_steps(2);
    };
    tap(&mut w, "Timeline", 0.5);
    assert!(w.at(6.0) && !w.player().is_scrubbing(), "{}", w.player().time());
    tap(&mut w, "Volume", 0.5);
    assert!((w.app().model.settings.player_volume - 0.5).abs() < 0.02);
}

#[test]
fn tracks_and_volume() {
    let mut clip = detailed();
    clip["audio_tracks"] = json!(["Mix", "Mic"]);
    let mut w = window(clip);
    w.open();
    assert!(w.app().pages.clip.is_muted(0) && !w.app().pages.clip.is_muted(1), "the mix repeats the microphone");
    w.click("Mic");
    assert!(w.app().pages.clip.is_muted(1));
    w.click("Mix");
    assert!(!w.app().pages.clip.is_muted(0));
    let bar = w.h.get_by_label("Volume").rect();
    w.h.drag_at(bar.center());
    w.h.run_steps(2);
    w.h.drop_at(bar.center());
    w.h.run_steps(2);
    assert!((w.app().model.settings.player_volume - 0.5).abs() < 0.02);
    // Tab reaches the volume, and then the arrow keys belong to it.
    let now = w.player().time();
    for _ in 0..60 {
        if w.h.get_by_label("Volume").accesskit_node().is_focused() { break }
        w.tap(Modifiers::NONE, Key::Tab);
    }
    assert!(w.h.get_by_label("Volume").accesskit_node().is_focused(), "Tab never reached the volume");
    w.tap(Modifiers::NONE, Key::ArrowRight);
    assert!((w.app().model.settings.player_volume - 0.55).abs() < 0.02 && w.at(now));

    let mut clip = detailed();
    clip["audio_tracks"] = json!(["Game", "Mic", "Chat"]);
    let mut w = window(clip);
    w.open();
    assert!(w.has("Playback track count differs from the recording. Recheck the source file."));
}

#[test]
fn full_screen_keeps_playing() {
    let mut w = window(detailed());
    w.open();
    w.tap(Modifiers::NONE, Key::Space);
    w.until("it plays", |p| p.time() > 0.2);
    let before = w.player().time();
    w.tap(Modifiers::NONE, Key::F);
    assert!(w.app().pages.clip.is_full_screen() && w.player().is_playing() && w.player().time() >= before);
    assert!(!w.has("Export") && w.has("Leave full screen") && w.has("Pause"));
    let all = w.h.get_by_label("Video of Bridge defended").rect();
    assert_eq!(all, Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1100.0)));
    w.h.check_accessibility();
    w.h.run_steps(3);
    w.save("clip-full-screen");
    // A few quiet seconds leave only the video. A movement brings the rest back.
    // One step here is a quarter of a second.
    w.h.run_steps(40);
    assert!(!w.has("Leave full screen"), "the controls stayed");
    w.h.hover_at(pos2(300.0, 300.0));
    w.h.run_steps(4);
    assert!(w.has("Leave full screen"));
    w.tap(Modifiers::NONE, Key::Escape);
    assert!(!w.app().pages.clip.is_full_screen() && w.app().model.selected_clip.is_some());
    w.tap(Modifiers::NONE, Key::Escape);
    w.h.run_steps(2);
    assert!(w.app().model.selected_clip.is_none() && w.app().pages.clip.player().is_none(), "leaving lets go of the file");
    assert!(w.has("Scan library"));
}

#[test]
fn the_header_and_its_keys() {
    let mut w = window(detailed());
    w.open();
    w.tap(Modifiers::COMMAND, Key::D);
    w.h.run_steps(3);
    assert!(w.has("Favorited") && w.has("Favorites, 1 clip"));
    w.click("Favorited");
    assert!(w.has("Favorite"));
    w.picker.paths.borrow_mut().push("/somewhere/take-1.mp4".into());
    w.tap(Modifiers::COMMAND, Key::E);
    w.h.run_steps(3);
    assert_eq!(w.fake.0.borrow().last("exportClip")["clipId"], 1);
    // The sidebar's first row has the same name as the way back.
    w.h.get_all_by_label("All clips").max_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click();
    w.settle();
    assert!(w.app().model.selected_clip.is_none());
}

#[test]
fn a_search_opens_at_its_match_and_offers_the_phrase() {
    let mut clip = detailed();
    clip["match_start"] = json!(6.0);
    clip["match_title"] = json!("Death");
    let mut w = window(clip);
    w.app().model.go(Destination::Search);
    w.app().model.set_search_text("bridge".into());
    w.app().model.search();
    w.settle();
    w.app().model.set_search_text("wall on the left".into());
    w.open();
    w.until("it plays from just before the match", |p| p.is_playing() && p.time() > 4.6);
    assert!(w.player().time() < 8.0);
    w.click("Play matching phrase at 0:00");
    assert!(w.player().is_playing() && w.player().time() < 4.0);
}

#[test]
fn the_transcript_follows_the_clip_unless_someone_reads_it() {
    let mut w = window(detailed());
    w.open();
    assert!(!w.has("0:11, Nice 38"), "only the lines on screen are drawn");
    w.click("Round won at 0:09, match");
    w.settle();
    // Pausing keeps what is drawn still enough to compare.
    w.tap(Modifiers::NONE, Key::Space);
    w.settle();
    let drawn = |w: &Window, i: usize| w.h.query_all_by_label_contains(&format!(" {i}")).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("0:") && l.ends_with(&format!(" {i}")))).map(|n| n.rect());
    let now = (w.player().time() / 0.3 + 1e-6) as usize;
    let rect = drawn(&w, now).expect("the line being said is not on screen");
    assert!(rect.top() > 66.0 && rect.bottom() < 1100.0, "{rect:?}");
    // Someone reading keeps the list where it is.
    w.h.hover_at(pos2(rect.center().x, 700.0));
    w.h.run_steps(2);
    w.tap(Modifiers::NONE, Key::ArrowLeft);
    w.settle();
    assert_eq!(drawn(&w, now), Some(rect));
    w.h.hover_at(pos2(500.0, 20.0));
    w.h.run_steps(2);
    w.tap(Modifiers::NONE, Key::ArrowLeft);
    w.settle();
    assert_ne!(drawn(&w, now), Some(rect), "it follows again");
}

#[test]
fn clips_that_miss_something_say_so() {
    for (change, text) in [
        (json!({"hud_available": false, "moments": []}), "On-screen text couldn't be read. Check Tesseract, then import this clip again"),
        (json!({"hud_available": null, "moments": [], "summary": "Harrow clip. A bridge at night."}), "Harrow clip. A bridge at night."),
        (json!({"moments": [], "transcript_segments": [], "transcript": ""}), "No speech detected"),
        (json!({"transcript_segments": [], "transcript": "", "transcript_status": "failed"}), "Retry this clip from the Activity page."),
        (json!({"transcript_segments": [], "transcript": "Only words without times."}), "Only words without times."),
    ] {
        let mut clip = detailed();
        for (k, v) in change.as_object().unwrap() { clip[k] = v.clone() }
        let mut w = window(clip);
        w.open();
        assert!(w.has(text), "{text} is missing");
        w.h.check_accessibility();
    }
    // A file that is no video at all.
    let mut clip = detailed();
    clip["filepath"] = json!(env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml");
    let mut w = window(clip);
    let known = w.app().model.clip(1).unwrap().clone();
    w.app().model.open(known);
    w.h.run_steps(2);
    w.until("it gives up", |p| !p.failure().is_empty());
    let why = w.player().failure().to_owned();
    assert!(w.has(&why));
    w.save("clip-broken");
    w.click("Play");
    assert!(!w.player().is_playing());
}

/// The video gets less high when the page gets narrower. If a scroll bar that comes and goes
/// changed the width, the page would fit without the bar, not fit with it, and never rest.
#[test]
fn the_page_never_shakes() {
    for moments in [0, 3] {
        let mut clip = detailed();
        clip["moments"].as_array_mut().unwrap().truncate(moments);
        let mut w = window(clip);
        w.open();
        w.player();
        for height in (1340..=1440).step_by(3) {
            w.h.set_size(vec2(1220.0, height as f32));
            w.h.run_steps(4);
            let mut place = || { w.h.step(); w.h.get_by_label("Export").rect().right() };
            let (a, b, c) = (place(), place(), place());
            assert!(a == b && b == c, "{moments} moments at {height}: {a} {b} {c}");
        }
    }
}
