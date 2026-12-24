//! The controls, a port of the Mac's Playback.swift with the same three rules.
//! `is_playing` is what the person asked for, and it changes the moment they
//! ask. The newest seek replaces any other. While a seek is pending, the shown
//! time is the requested one, so the playhead never jumps back.
use crate::{ff::{self, Frame, Help}, sound, video};
use std::{collections::VecDeque, path::Path, sync::{Arc, Condvar, Mutex, MutexGuard, atomic::{*, Ordering::*}}, time::{Duration, Instant}};

/// One decoded frame, ready to draw.
pub struct Picture {
    /// When it is shown, in seconds from the clip's beginning.
    pub at: f64,
    /// Neighbours in the file have neighbouring numbers.
    pub(crate) order: u64,
    pub(crate) image: Frame,
    /// Quarter turns to the right.
    pub(crate) turns: u32,
    /// Whether the graphics card decoded it.
    pub(crate) card: bool,
}

impl Picture {
    /// How bright the picture is at a point, 0 to 1 across and down. For tests,
    /// which read numbers drawn into their clips.
    #[doc(hidden)]
    pub fn brightness(&self, x: f32, y: f32) -> f32 {
        let f = self.image.raw();
        let c = self.image.layout().unwrap().comp[0];
        let (w, h, wide) = (f.width as usize, f.height as usize, c.depth > 8);
        let (x, y) = ((x * w as f32) as usize, (y * h as f32) as usize);
        let bytes = 1 + wide as usize;
        let (data, stride) = self.image.plane(c.plane as usize, w * bytes, h).unwrap();
        let at = &data[y * stride + x * bytes..];
        if wide { (u16::from_le_bytes([at[0], at[1]]) >> c.shift) as f32 / ((1 << c.depth) - 1) as f32 } else { at[0] as f32 / 255.0 }
    }
}

/// What the open file turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub duration: f64,
    /// Every audio stream in the file, also one that can't be decoded.
    pub tracks: usize,
    /// As it should look: pixels stretched and turned the right way up.
    pub size: [f32; 2],
    pub codec: String,
}

/// Where the sound goes.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Output {
    #[default]
    Speakers,
    /// Mixes as always, on a timer, and throws the result away. For tests.
    Nowhere,
}

/// Hears the finished mix: stereo samples, their rate, their time in the clip,
/// and when the first one reaches the speaker. It runs on the audio thread.
pub type Listener = Arc<dyn Fn(&[f32], u32, f64, Instant) + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// More tracks than a recorder makes. The rest of a stranger file stay silent.
pub(crate) const TRACKS: usize = 32;
/// A small store of pictures just shown, so a little step back needs no decoding.
const RECENT: (usize, usize) = (24, 96 << 20);
/// Half a millisecond of rounding, which is what Matroska does to its times.
pub(crate) const HAIR: f64 = 0.001;

/// Where the sound is. Written by the audio callback, read for every frame.
pub(crate) struct Clock(Mutex<Tick>);
#[derive(Clone, Copy)]
struct Tick { serial: u64, at: f64, heard: Instant, length: f64, running: bool }
impl Clock {
    fn new() -> Self { Clock(Mutex::new(Tick { serial: 0, at: 0.0, heard: Instant::now(), length: 0.0, running: false })) }
    // `try_lock` keeps the callback from ever waiting. The next one is 10 ms away.
    pub fn run(&self, serial: u64, at: f64, heard: Instant, length: f64) {
        if let Ok(mut t) = self.0.try_lock() { *t = Tick { serial, at, heard, length, running: true } }
    }
    pub fn park(&self, serial: u64, at: f64) {
        if let Ok(mut t) = self.0.try_lock() { *t = Tick { serial, at, heard: Instant::now(), length: 0.0, running: false } }
    }
    /// The time at `now`, and whether it is moving.
    pub fn read(&self, serial: u64, now: Instant) -> Option<(f64, bool)> {
        let t = *lock(&self.0);
        if t.serial != serial { return None }
        if !t.running { return Some((t.at, false)) }
        let since = if now >= t.heard { (now - t.heard).as_secs_f64() } else { -(t.heard - now).as_secs_f64() };
        // Nothing beyond what the device was given, plus one late callback.
        Some((t.at + since.min(t.length + 0.05), true))
    }
}

/// A panicked thread must not take the window with it.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

#[derive(Default)]
pub(crate) struct Reel {
    /// Each with the position it was decoded for. The first is next.
    pub waiting: VecDeque<(u64, Arc<Picture>)>,
    /// The last one is on screen.
    pub recent: VecDeque<Arc<Picture>>,
}

/// One open clip, as its threads see it.
pub(crate) struct Shared {
    /// Counts positions. Anything made for an older one is thrown away.
    pub serial: AtomicU64,
    goal: Mutex<(u64, f64, bool)>, bell: Condvar,
    /// The position whose picture is ready, whose sound may start, and whose sound is over.
    pub landed: AtomicU64, pub gate: AtomicU64, pub ended: AtomicU64,
    pub playing: AtomicBool, pub quit: Arc<AtomicBool>,
    /// The device went away, which pauses, as unplugged headphones do on the Mac.
    pub unplugged: AtomicBool,
    pub gains: Arc<Gains>,
    pub reel: Mutex<Reel>, pub clock: Clock,
    pub opened: Mutex<Option<Info>>, pub failure: Mutex<Option<String>>,
    pub listener: Option<Listener>, pub dropouts: AtomicU64,
    wake: Wake,
}
impl Shared {
    /// The newest position, its number, and whether the pointer is still dragging.
    pub fn request(&self) -> (u64, f64, bool) { *lock(&self.goal) }
    pub fn stale(&self, serial: u64) -> bool { self.quit.load(Relaxed) || self.serial.load(Acquire) != serial }
    pub fn wait(&self, serial: u64, limit: Duration) {
        let goal = lock(&self.goal);
        if goal.0 == serial && !self.quit.load(Relaxed) { drop(self.bell.wait_timeout(goal, limit)) }
    }
    pub fn ring(&self) {
        // Taking the lock means nobody is between looking and waiting.
        drop(lock(&self.goal));
        self.bell.notify_all();
    }
    pub fn wake(&self) { (self.wake)() }
    pub fn fail(&self, why: String) {
        if self.quit.load(Relaxed) { return }
        lock(&self.failure).get_or_insert(why);
        self.wake();
    }
    pub fn length(&self) -> f64 { lock(&self.opened).as_ref().map_or(0.0, |i| i.duration) }
}

pub(crate) struct Gains { pub master: AtomicU32, pub tracks: [AtomicU32; TRACKS] }

pub struct Player {
    is_playing: bool, is_scrubbing: bool, time: f64, duration: f64, failure: String,
    info: Option<Info>,
    gains: Arc<Gains>,
    output: Output, help: Help, listener: Option<Listener>, wake: Wake,
    clip: Option<Arc<Shared>>,
    /// The requested position, until its picture is on screen.
    target: Option<f64>,
    shown: Option<(u64, Arc<Picture>)>,
    /// Sound takes a moment to reach the speaker. Time must not dip below the
    /// requested position meanwhile.
    floor: f64,
    smooth: Option<(u64, Instant, f64)>,
    skipped: u64,
}

impl Player {
    /// `wake` asks for another [`Player::update`]. Any thread may call it.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        ff::quiet();
        let one = || AtomicU32::new(1f32.to_bits());
        Player {
            is_playing: false, is_scrubbing: false, time: 0.0, duration: 0.0, failure: String::new(), info: None,
            gains: Arc::new(Gains { master: one(), tracks: std::array::from_fn(|_| one()) }),
            output: Output::Speakers, help: Help::Card, listener: None, wake: Arc::new(wake),
            clip: None, target: None, shown: None, floor: 0.0, smooth: None, skipped: 0,
        }
    }
    pub fn with_output(mut self, output: Output) -> Self { self.output = output; self }
    /// Decodes on the processor, as a computer without a suitable card would.
    pub fn without_card(mut self) -> Self { self.help = Help::Off; self }
    #[doc(hidden)]
    pub fn with_refusing_card(mut self) -> Self { self.help = Help::Refusing; self }
    pub fn with_listener(mut self, listener: Listener) -> Self { self.listener = Some(listener); self }

    pub fn is_playing(&self) -> bool { self.is_playing }
    pub fn is_scrubbing(&self) -> bool { self.is_scrubbing }
    pub fn is_ready(&self) -> bool { self.info.is_some() }
    /// The position to draw. [`Player::update`] moves it.
    pub fn time(&self) -> f64 { self.time }
    pub fn duration(&self) -> f64 { self.duration }
    /// Why the clip can't play, or nothing.
    pub fn failure(&self) -> &str { &self.failure }
    pub fn info(&self) -> Option<&Info> { self.info.as_ref() }
    pub fn is_seeking(&self) -> bool { self.target.is_some() }
    pub fn is_at_end(&self) -> bool { self.duration > 0.0 && self.time >= self.duration - 0.05 }
    /// How the pictures are decoded, for diagnosis.
    pub fn decoder(&self) -> Option<&str> { Some(if self.shown.as_ref()?.1.card { "card" } else { "processor" }) }
    /// Pictures that came too late to show, and gaps in the sound.
    pub fn trouble(&self) -> (u64, u64) { (self.skipped, self.clip.as_ref().map_or(0, |c| c.dropouts.load(Relaxed))) }

    // Loading

    /// `length` is a first estimate, so the timeline works before the file opens.
    pub fn prepare(&mut self, length: f64, start: f64, playing: bool) {
        self.unload();
        self.duration = length.max(0.0);
        self.time = self.clamp(start);
        self.target = Some(self.time);
        self.floor = self.time;
        self.is_playing = playing;
    }

    /// Opens the file on other threads. Controls already work.
    pub fn load(&mut self, path: &Path) {
        self.close();
        let start = self.time;
        self.target = Some(start);
        let shared = Arc::new(Shared {
            serial: AtomicU64::new(1), goal: Mutex::new((1, start, self.is_scrubbing)), bell: Condvar::new(),
            landed: AtomicU64::new(0), gate: AtomicU64::new(0), ended: AtomicU64::new(0),
            playing: AtomicBool::new(self.is_playing && !self.is_scrubbing), quit: Arc::new(AtomicBool::new(false)), unplugged: AtomicBool::new(false),
            gains: self.gains.clone(), reel: Mutex::default(), clock: Clock::new(), opened: Mutex::new(None), failure: Mutex::new(None),
            listener: self.listener.clone(), dropouts: AtomicU64::new(0), wake: self.wake.clone(),
        });
        self.clip = Some(shared.clone());
        let (help, output, path) = (self.help, self.output, path.to_path_buf());
        let (picture, sound, sound_path) = (shared.clone(), shared.clone(), path.clone());
        let threads = std::thread::Builder::new().name("clip picture".into()).spawn(move || video::run(&path, picture, help)).and_then(|_|
            std::thread::Builder::new().name("clip sound".into()).spawn(move || sound::run(&sound_path, sound, output)));
        if let Err(e) = threads { shared.fail(e.to_string()) }
    }

    /// Lets go of the file. Its threads end by themselves.
    pub fn unload(&mut self) {
        self.close();
        (self.time, self.duration, self.target, self.floor) = (0.0, 0.0, None, 0.0);
        (self.is_playing, self.is_scrubbing) = (false, false);
        self.failure.clear();
    }
    fn close(&mut self) {
        if let Some(old) = self.clip.take() {
            old.playing.store(false, Release);
            old.quit.store(true, Release);
            old.ring();
        }
        (self.info, self.shown, self.smooth, self.skipped) = (None, None, None, 0);
    }

    // Controls

    pub fn toggle(&mut self) { if self.is_playing { self.pause() } else { self.play() } }

    /// Works at any moment. Before the clip has opened it starts once it can,
    /// and after the end it starts again from the beginning.
    pub fn play(&mut self) {
        if !self.failure.is_empty() { return }
        if self.is_at_end() { self.seek(0.0) }
        self.is_playing = true;
        self.tell();
    }
    pub fn pause(&mut self) {
        self.is_playing = false;
        self.tell();
    }
    pub fn seek(&mut self, to: f64) {
        self.time = self.clamp(to);
        (self.target, self.floor, self.smooth) = (Some(self.time), self.time, None);
        if let Some(clip) = &self.clip {
            let mut goal = lock(&clip.goal);
            *goal = (goal.0 + 1, self.time, self.is_scrubbing);
            clip.serial.store(goal.0, Release);
            drop(goal);
            clip.bell.notify_all();
        }
    }
    pub fn seek_and_play(&mut self, to: f64) { self.seek(to); self.play() }
    pub fn skip(&mut self, by: f64) { self.seek(self.time + by) }

    /// Follows the pointer. Playback holds still and carries on afterwards.
    pub fn scrub(&mut self, to: f64) {
        if !self.is_scrubbing {
            self.is_scrubbing = true;
            self.tell();
        }
        // A pointer that rests sends the same place again.
        if self.clamp(to) != self.time || self.target.is_none() && self.clip.is_some() { self.seek(to) }
    }
    pub fn end_scrub(&mut self) {
        if !std::mem::take(&mut self.is_scrubbing) { return }
        // The rough picture was good enough for a moving pointer. This one is exact.
        self.seek(self.time);
        if self.is_at_end() { self.is_playing = false }
        self.tell();
    }

    pub fn set_volume(&self, volume: f32) { self.gains.master.store(volume.clamp(0.0, 1.0).to_bits(), Relaxed) }
    /// Mutes one track. It stays muted for the next clip too, until told otherwise.
    pub fn set_muted(&self, track: usize, muted: bool) {
        if let Some(gain) = self.gains.tracks.get(track) { gain.store((!muted as u8 as f32).to_bits(), Relaxed) }
    }

    fn clamp(&self, to: f64) -> f64 {
        if !to.is_finite() { return self.time }
        if self.duration > 0.0 { to.clamp(0.0, self.duration) } else { to.max(0.0) }
    }
    fn tell(&self) {
        let Some(clip) = &self.clip else { return };
        clip.playing.store(self.is_playing && !self.is_scrubbing, Release);
        clip.ring();
    }

    // Frames

    /// Call for every frame of the window, with the moment it will be visible.
    /// Moves the time and gives the picture to draw, if there is one yet.
    pub fn update(&mut self, visible: Instant) -> Option<Arc<Picture>> {
        let clip = self.clip.clone()?;
        if self.info.is_none() && let Some(info) = lock(&clip.opened).clone() {
            if info.duration > 0.0 { self.duration = info.duration }
            // The estimate may have been too long. The reader stops at the last picture by itself.
            self.time = self.clamp(self.time);
            self.floor = self.floor.min(self.time);
            self.info = Some(info);
        }
        if self.failure.is_empty() && let Some(why) = lock(&clip.failure).clone() {
            self.failure = why;
            self.pause();
        }
        if clip.unplugged.swap(false, AcqRel) && self.is_playing { self.pause() }

        let serial = clip.serial.load(Acquire);
        let mut reel = lock(&clip.reel);
        // Read under the lock, or the picture could arrive just after this and count as missing.
        if self.target.is_some() && clip.landed.load(Acquire) == serial {
            self.target = None;
            // The sound starts once its picture is ready, so they leave together.
            clip.gate.store(serial, Release);
        }
        let mut taken = 0;
        let mut take = |reel: &mut Reel, shown: &mut Option<(u64, Arc<Picture>)>, until: f64| {
            if !reel.waiting.front().is_some_and(|(s, p)| *s == serial && p.at <= until) { return false }
            let (_, picture) = reel.waiting.pop_front().unwrap();
            reel.recent.push_back(picture.clone());
            *shown = Some((serial, picture));
            taken += 1;
            true
        };
        // A new position shows its picture at once, whatever the sound is doing.
        if self.target.is_some() || self.shown.as_ref().is_none_or(|(s, _)| *s != serial) { take(&mut reel, &mut self.shown, f64::INFINITY); }
        let mut late = 0;
        if self.target.is_none() && let Some((raw, running)) = clip.clock.read(serial, visible) {
            let at = Self::steady(&mut self.smooth, serial, raw, running, visible).clamp(self.floor.min(self.duration), self.duration);
            if self.is_playing && !self.is_scrubbing {
                // A new device or a late callback can set the clock back a little.
                self.time = at.max(self.time.min(at + 0.1));
                while take(&mut reel, &mut self.shown, at + HAIR) { late += 1 }
            }
        }
        if taken > 0 {
            let mut bytes: usize = reel.recent.iter().map(|p| p.image.bytes()).sum();
            while reel.recent.len() > RECENT.0 || bytes > RECENT.1 && reel.recent.len() > 1 { bytes -= reel.recent.pop_front().unwrap().image.bytes() }
        }
        drop(reel);
        self.skipped += u64::saturating_sub(late, 1);
        if taken > 0 { clip.ring() }
        if self.is_playing && !self.is_scrubbing && self.target.is_none() && clip.ended.load(Acquire) == serial {
            self.pause();
            self.time = self.duration;
        }
        self.shown.as_ref().map(|(_, p)| p.clone())
    }

    /// Callback times wobble by a few ms. Following them slowly keeps pictures evenly spaced.
    fn steady(smooth: &mut Option<(u64, Instant, f64)>, serial: u64, raw: f64, running: bool, now: Instant) -> f64 {
        let at = match *smooth {
            Some((s, then, was)) if s == serial && running => {
                let guess = was + now.saturating_duration_since(then).as_secs_f64();
                let off = raw - guess;
                if off.abs() > 0.04 { raw } else { guess + off * 0.02 }
            }
            _ => raw,
        };
        *smooth = running.then_some((serial, now, at));
        at
    }
}
impl Drop for Player { fn drop(&mut self) { self.close() } }

/// The start to jump to. Going back returns to the current moment first, and to
/// the one before it if this one has only just begun. Moments under a second
/// away are skipped, or a press would seem to do nothing.
pub fn neighbor(time: f64, starts: &[f64], forward: bool) -> Option<f64> {
    let near = starts.iter().copied().filter(|s| if forward { *s > time + 1.0 } else { *s < time - 1.0 });
    if forward { near.min_by(f64::total_cmp) } else { near.max_by(f64::total_cmp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbors_skip_the_moment_you_are_on() {
        let starts = [22.0, 1.0, 10.0];
        assert_eq!(neighbor(0.0, &[0.0, 1.5, 10.0], true), Some(1.5));
        // Two kills half a second apart are one stop.
        assert_eq!(neighbor(40.0, &[40.0, 40.5, 42.5], true), Some(42.5));
        assert_eq!(neighbor(10.0, &starts, true), Some(22.0));
        assert_eq!(neighbor(30.0, &starts, true), None);
        assert_eq!(neighbor(10.5, &starts, false), Some(1.0));
        assert_eq!(neighbor(14.0, &starts, false), Some(10.0));
        assert_eq!(neighbor(0.5, &starts, false), None);
    }
}
