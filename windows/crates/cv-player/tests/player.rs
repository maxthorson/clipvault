//! The Mac app's PlaybackTests, against real files and the real decoders,
//! because the bugs they guard against came from timing. The sound is mixed in
//! full and thrown away, so nothing is heard.
mod support;
use support::{AV1, Clip, FPS, HDR, SMALL, Sound, UNEVEN, X265, number, tone};
use cv_player::{Output, Picture, Player};
use std::{path::Path, sync::{Arc, Mutex}, time::{Duration, Instant}};

const LENGTH: f64 = 8.0;

struct Window { p: Player, picture: Option<Arc<Picture>> }
impl Window {
    fn new(p: Player) -> Self { Window { p: p.with_output(Output::Nowhere), picture: None } }
    fn plain() -> Self { Self::new(Player::new(|| {})) }
    fn open(path: &Path, start: f64, playing: bool) -> Self { let mut w = Self::plain(); w.load(path, start, playing); w }
    fn ready(path: &Path, start: f64, playing: bool) -> Self { let mut w = Self::open(path, start, playing); w.until("ready", |w| w.p.is_ready() && !w.p.is_seeking()); w }
    fn load(&mut self, path: &Path, start: f64, playing: bool) { self.p.prepare(LENGTH, start, playing); self.p.load(path) }
    fn frame(&mut self) { self.picture = self.p.update(Instant::now()); std::thread::sleep(Duration::from_millis(2)) }
    fn run(&mut self, seconds: f64) { let end = Instant::now() + Duration::from_secs_f64(seconds); while Instant::now() < end { self.frame() } }
    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Window) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out: {what}, at {} of {}, {:?}", self.p.time(), self.p.duration(), self.p.failure());
            self.frame();
        }
    }
    fn number(&self) -> i64 { number(self.picture.as_ref().expect("no picture")) }
    #[track_caller]
    fn lands(&mut self, on: i64) {
        self.until("landing", |w| !w.p.is_seeking());
        self.frame();
        assert_eq!(self.number(), on);
    }
}

#[test]
fn play_pressed_before_the_clip_opens_still_plays() {
    let mut w = Window::open(&SMALL.file(), 0.0, false);
    w.p.toggle();
    assert!(w.p.is_playing() && !w.p.is_ready());
    w.until("moving", |w| w.p.time() > 0.2);
    assert!(w.p.is_playing());
}

#[test]
fn play_after_the_end_starts_again() {
    let mut w = Window::ready(&SMALL.file(), 0.0, false);
    w.p.seek_and_play(LENGTH - 0.3);
    w.until("end", |w| !w.p.is_playing());
    assert!(w.p.is_at_end());
    assert_eq!(w.number(), LENGTH as i64 * 60 - 1, "the last picture stays");
    for _ in 0..2 {
        w.p.toggle();
        assert!(w.p.is_playing() && w.p.time() == 0.0);
        w.until("restarted", |w| w.p.time() > 0.15 && w.p.time() < 2.0);
        assert!(w.number() < 60);
        w.p.seek(LENGTH);
        w.p.pause();
        w.lands(LENGTH as i64 * 60 - 1);
    }
}

#[test]
fn every_press_counts_even_when_they_come_fast() {
    let mut w = Window::ready(&SMALL.file(), 0.0, false);
    for presses in [1, 2, 7, 40, 41] {
        let before = w.p.is_playing();
        for _ in 0..presses { w.p.toggle() }
        assert_eq!(w.p.is_playing(), before ^ (presses % 2 == 1));
        w.run(0.15);
        let at = w.p.time();
        w.run(0.15);
        assert_eq!(w.p.time() > at, w.p.is_playing(), "after {presses} presses");
    }
}

#[test]
fn dragging_never_jumps_back_and_lands_exactly() {
    for playing in [false, true] {
        let mut w = Window::ready(&SMALL.file(), 0.0, playing);
        if playing { w.until("moving", |w| w.p.time() > 0.1) }
        for step in 0..=180 {
            let wanted = 0.5 + step as f64 / 180.0 * 5.0;
            w.p.scrub(wanted);
            assert_eq!(w.p.time(), wanted);
            w.frame();
            w.frame();
            assert_eq!(w.p.time(), wanted, "nothing that arrives meanwhile may move the playhead");
        }
        w.p.end_scrub();
        assert_eq!(w.p.is_playing(), playing);
        if playing {
            w.until("carries on", |w| w.p.time() > 5.7);
            assert!(w.p.is_playing());
        } else {
            w.lands(330);
            assert_eq!(w.p.time(), 5.5);
        }
    }
}

#[test]
fn a_drag_shows_pictures_on_the_way() {
    let mut w = Window::ready(&SMALL.file(), 0.0, false);
    let mut seen = std::collections::BTreeSet::new();
    for step in 0..150 {
        w.p.scrub(0.5 + step as f64 * 0.045);
        w.frame();
        w.frame();
        seen.insert(w.number());
    }
    assert!(seen.len() > 8, "only {seen:?}");
}

#[test]
fn the_newest_of_many_jumps_wins() {
    let mut w = Window::ready(&SMALL.file(), 0.0, false);
    for i in 0..60 { w.p.seek((i % 7) as f64 * 0.5) }
    w.p.seek(1.7);
    assert_eq!(w.p.time(), 1.7);
    w.lands(102);
    w.run(0.3);
    assert_eq!((w.p.time(), w.number()), (1.7, 102));
}

#[test]
fn a_jump_before_opening_is_kept() {
    let mut w = Window::open(&SMALL.file(), 2.0, true);
    assert_eq!(w.p.time(), 2.0);
    w.until("starts there", |w| w.p.time() > 2.1);
    assert!(w.p.time() < 3.0 && w.number() >= 120);
}

#[test]
fn a_paused_clip_stays_paused_after_jumps_and_drags() {
    let mut w = Window::ready(&SMALL.file(), 0.0, false);
    w.p.skip(2.0);
    w.p.scrub(1.0);
    w.p.end_scrub();
    w.lands(60);
    w.run(0.3);
    assert!(!w.p.is_playing() && w.p.time() == 1.0 && w.number() == 60);
}

#[test]
fn switching_clips_ignores_the_old_one() {
    let mut w = Window::ready(&SMALL.file(), 0.0, true);
    w.p.seek(3.0);
    w.load(&SMALL.file(), 1.0, false);
    assert!(!w.p.is_ready() && w.p.time() == 1.0);
    w.lands(60);
    assert!(!w.p.is_playing());
    w.p.unload();
    assert!(w.p.time() == 0.0 && !w.p.is_ready() && w.p.update(Instant::now()).is_none());
    // Opening and leaving at once, over and over, must not leave anything behind.
    for _ in 0..40 { w.load(&SMALL.file(), 1.0, true); w.p.unload() }
    w.load(&SMALL.file(), 2.0, false);
    w.lands(120);
}

#[test]
fn a_broken_or_missing_file_says_so_and_play_does_not_pretend() {
    let folder = std::env::temp_dir().join(format!("cv-player-broken-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let broken = folder.join("broken.mp4");
    std::fs::write(&broken, "not a movie").unwrap();
    let sound = folder.join("sound.wav");
    std::fs::write(&sound, [b"RIFF\x24\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x01\0\0".as_slice(), &[0; 256]].concat()).unwrap();
    for path in [broken, sound, folder.join("missing.mp4")] {
        let mut w = Window::open(&path, 0.0, true);
        w.until("failure", |w| !w.p.failure().is_empty());
        w.p.toggle();
        assert!(!w.p.is_playing());
        w.p.seek(1.0);
        w.load(&SMALL.file(), 0.0, false);
        assert!(w.p.failure().is_empty(), "the next clip starts clean");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_damaged_file_plays_what_is_left() {
    let folder = std::env::temp_dir().join(format!("cv-player-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let whole = Clip { name: "damaged-source.mkv", ..SMALL }.file();
    let mut bytes = std::fs::read(whole).unwrap();
    // The recorder crashed: the end is missing.
    let cut = folder.join("cut.mkv");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    // A bad patch of disk in the middle.
    let n = bytes.len();
    for i in n * 4 / 10..n * 4 / 10 + 60_000.min(n / 10) { bytes[i] = (i * 31) as u8 }
    let patch = folder.join("patch.mkv");
    std::fs::write(&patch, bytes).unwrap();

    let mut w = Window::ready(&cut, 1.0, false);
    assert_eq!(w.number(), 60);
    w.p.seek_and_play(7.0);
    w.until("end", |w| !w.p.is_playing());
    assert!(w.p.failure().is_empty());
    let mut w = Window::ready(&patch, 2.0, true);
    w.until("past the damage", |w| w.p.time() > 5.0 || !w.p.failure().is_empty());
    assert!(w.p.failure().is_empty() && w.p.is_playing());
    w.p.pause();
    w.p.seek(7.0);
    w.lands(420);
    drop(w);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Every 17th of a second in odd order, forwards and backwards.
fn exact(w: &mut Window, frames: i64, expect: impl Fn(i64) -> i64) {
    for i in 0..45 {
        let frame = (i * 157 + 31) % frames;
        // Anywhere inside the frame's time, not only at its start.
        let into = [0.0, 0.3, 0.8][i as usize % 3];
        w.p.seek((frame as f64 + into) / FPS);
        w.lands(expect(frame));
    }
}

#[test]
fn seeks_are_exact_in_every_format() {
    for clip in [
        SMALL, Clip { name: "long-gop.mkv", gop: 250, ..SMALL }, Clip { name: "hevc.mp4", codec: X265, ..SMALL }, Clip { name: "hevc.mkv", codec: X265, ..SMALL },
        Clip { name: "av1.mp4", codec: AV1, ..SMALL }, Clip { name: "av1.mkv", codec: AV1, ..SMALL }, Clip { name: "hdr.mp4", codec: HDR, ..SMALL },
        Clip { name: "444.mp4", codec: &["-c:v", "libx264", "-pix_fmt", "yuv444p"], ..SMALL },
    ] {
        let path = clip.file();
        for (how, player) in [("card", Player::new(|| {})), ("processor", Player::new(|| {}).without_card()), ("refusing card", Player::new(|| {}).with_refusing_card())] {
            let mut w = Window::new(player);
            w.load(&path, 0.0, false);
            w.until("opens", |w| w.p.is_ready() && !w.p.is_seeking());
            println!("{} asked for the {how}, got the {}", clip.name, w.p.decoder().unwrap());
            if how != "card" { assert_eq!(w.p.decoder(), Some("processor")) }
            exact(&mut w, 480, |f| f);
        }
    }
}

#[test]
fn uneven_frame_rates_are_exact_and_keep_time() {
    let kept: Vec<i64> = (0..480).filter(|n| n % 7 == 0 || (30..=50).contains(&(n % 120)) || n % 120 == 53).collect();
    let mut w = Window::ready(&UNEVEN.file(), 0.0, false);
    let expect = |f: i64| *kept.iter().rev().find(|k| **k <= f).unwrap();
    exact(&mut w, 480, expect);
    w.p.seek_and_play(0.0);
    w.until("moving", |w| w.p.time() > 0.3);
    while w.p.time() < 5.0 {
        w.frame();
        let frame = (w.p.time() * FPS) as i64;
        let near = [expect((frame - 4).max(0)), expect(frame), expect(frame + 1)];
        assert!((near[0]..=near[2]).contains(&w.number()), "at {frame} shows {} instead of {}", w.number(), near[1]);
    }
}

#[test]
fn small_steps_back_come_from_the_store() {
    let mut w = Window::ready(&SMALL.file(), 3.9, true);
    w.until("moving", |w| w.p.time() > 4.5);
    w.p.pause();
    w.frame();
    let at = w.number();
    let start = Instant::now();
    for back in 1..=10 { w.p.seek((at - back) as f64 / FPS); w.lands(at - back) }
    println!("ten steps back in {:?}", start.elapsed());
    // And it goes on correctly from there.
    w.p.play();
    let mut last = w.number();
    while last < at + 30 { w.frame(); let n = w.number(); assert!(n == last || n > last && n < last + 6, "{last} then {n}"); last = n }
}

#[test]
fn clips_without_sound_or_with_too_little_still_play() {
    for (clip, tracks) in [(Clip { name: "silent.mp4", sound: Sound::None, ..SMALL }, 0), (Clip { name: "short-sound.mkv", sound: Sound::Short, ..SMALL }, 1)] {
        let mut w = Window::ready(&clip.file(), 2.5, true);
        assert_eq!(w.p.info().unwrap().tracks, tracks);
        w.until("moving", |w| w.p.time() > 4.0);
        assert!((w.number() - (w.p.time() * FPS) as i64).abs() < 5, "{}: shows {} at {}, {:?}", clip.name, w.number(), w.p.time(), w.p.trouble());
        w.p.seek(7.6);
        w.until("end", |w| !w.p.is_playing());
        assert!(w.p.is_at_end());
    }
}

#[test]
fn each_track_has_its_own_mute_and_all_share_the_volume() {
    let heard = Arc::new(Mutex::new((Vec::new(), 0.0)));
    let h = heard.clone();
    let mut w = Window::new(Player::new(|| {}).with_listener(Arc::new(move |mix, rate, _, _| {
        let mut h = h.lock().unwrap();
        h.0.extend(mix);
        h.1 = rate as f64;
    })));
    w.p.set_muted(2, true);
    w.load(&SMALL.file(), 0.0, true);
    let hear = |w: &mut Window| {
        w.until("moving", |w| w.p.time() > 0.1);
        w.run(0.1);
        heard.lock().unwrap().0.clear();
        w.run(0.5);
        let h = heard.lock().unwrap();
        [440.0, 1000.0].map(|hz| tone(&h.0, h.1, hz))
    };
    let full = hear(&mut w);
    assert!(full[0] > 0.1 && full[1] > 0.1, "{full:?}");
    let check = |w: &mut Window, want: [f64; 2]| {
        let got = hear(w);
        for i in 0..2 { assert!((got[i] / full[i] - want[i]).abs() < 0.03, "wanted {want:?} of {full:?}, got {got:?}") }
    };
    w.p.set_muted(0, true);
    check(&mut w, [0.0, 1.0]);
    w.p.set_volume(0.25);
    check(&mut w, [0.0, 0.25]);
    w.p.set_muted(0, false);
    w.p.set_muted(1, true);
    check(&mut w, [0.25, 0.0]);
}

#[test]
fn a_hidden_window_catches_up() {
    let mut w = Window::ready(&SMALL.file(), 0.0, true);
    w.until("moving", |w| w.p.time() > 0.1);
    std::thread::sleep(Duration::from_secs(3));
    let back = Instant::now();
    w.frame();
    w.until("the picture catches up", |w| (w.number() - (w.p.time() * FPS) as i64).abs() < 6);
    println!("caught up in {:?}", back.elapsed());
    assert!(w.p.is_playing() && w.p.time() > 3.0);
}
