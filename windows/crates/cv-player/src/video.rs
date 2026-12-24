//! Decodes the pictures on their own thread, a few ahead of the clock, on the
//! graphics card when it can.
use crate::{ff::{Decoder, Frame, Help, Input, Packet, Read, Res, is_waiting, stamp}, player::{HAIR, Info, Picture, Shared, lock}};
use ffmpeg_sys_next::{AVERROR_EOF, AVMediaType::*, AVRational};
use std::{path::Path, sync::{Arc, atomic::Ordering::*}, time::{Duration, Instant}};

/// Pictures decoded before they are due.
const AHEAD: usize = 6;
/// How far from the pointer a picture may be while it drags, as on the Mac.
const SLACK: f64 = 0.1;
/// A fast drag shows something this often, however far the key frames are apart.
const PREVIEW: Duration = Duration::from_millis(50);
/// This many errors in a row mean the card itself has failed.
const FAULTS: u32 = 8;

struct Reader {
    shared: Arc<Shared>, input: Input, stream: usize, base: AVRational, start: f64, turns: u32,
    decoder: Decoder,
    /// The usual time from one picture to the next. Files say so even when it is not true.
    step: f64,
    packet: Packet,
    /// The last two decoded frames and their times. A picture lasts until the
    /// next one starts, so only the next one tells whether a time belongs to it.
    frame: Frame, before: Frame, decoded: Option<f64>, earlier: Option<f64>,
    order: u64,
    draining: bool, ended: bool, faults: u32, any: bool,
    /// Pictures before this that no other picture needs are not decoded at all.
    skip_before: f64,
    /// The last one that may have been left out, and whether that was ever a mistake.
    skipped: f64, uneven: bool,
    /// Set when a new decoder had to begin again at a key frame: ignore up to here.
    seen: Option<f64>,
}

pub(crate) fn run(path: &Path, shared: Arc<Shared>, help: Help) {
    match open(path, shared.clone(), help) {
        Ok(reader) => reader.run(),
        Err(why) => shared.fail(why),
    }
}

fn open(path: &Path, shared: Arc<Shared>, help: Help) -> Res<Reader> {
    let mut input = Input::open(path, &shared.quit)?;
    let stream = *input.of(AVMEDIA_TYPE_VIDEO).first().ok_or("There is no video in this file")?;
    let tracks = input.of(AVMEDIA_TYPE_AUDIO).len();
    input.keep_only(&[stream]);
    let decoder = Decoder::open(&input, stream, help).or_else(|why| if help == Help::Off { Err(why) } else { Decoder::open(&input, stream, Help::Off) })?;
    let (s, par) = (input.stream(stream), input.codec(stream));
    let rate = |r: AVRational| if r.num > 0 && r.den > 0 { Some(r.num as f64 / r.den as f64) } else { None };
    let step = rate(s.avg_frame_rate).or(rate(s.r_frame_rate)).map_or(1.0 / 60.0, |r| 1.0 / r);
    let turns = input.turns(stream);
    let stretch = rate(par.sample_aspect_ratio).or(rate(s.sample_aspect_ratio)).unwrap_or(1.0);
    let mut size = [par.width as f32 * stretch as f32, par.height as f32];
    if turns % 2 == 1 { size.reverse() }
    let own = stamp(s.duration, s.time_base).unwrap_or(0.0);
    let duration = if input.duration() > 0.0 { input.duration() } else { own };
    let (base, start) = (s.time_base, input.start());
    *lock(&shared.opened) = Some(Info { duration, tracks, size, codec: decoder.name.replace("libdav1d", "av1") });
    shared.ring();
    shared.wake();
    Ok(Reader {
        shared, input, stream, base, start, turns, decoder, step, packet: Packet::new(), frame: Frame::new(), before: Frame::new(),
        decoded: None, earlier: None, order: 0, draining: false, ended: false, faults: 0, any: false, skip_before: 0.0, skipped: f64::MIN, uneven: false, seen: None,
    })
}

impl Reader {
    fn run(mut self) {
        let mut serial = 0;
        while !self.shared.quit.load(Acquire) {
            let wanted = self.shared.request().0;
            if wanted != serial {
                serial = self.find();
                continue;
            }
            if self.ended || lock(&self.shared.reel).waiting.len() >= AHEAD {
                self.shared.wait(serial, Duration::from_millis(100));
                continue;
            }
            // A minimized window takes no pictures while the sound goes on, and a
            // busy computer can fall behind. Then go to where the sound is.
            let due = self.shared.clock.read(serial, Instant::now()).filter(|c| c.1).map_or(f64::MIN, |c| c.0);
            if self.decoded.is_some_and(|d| d + 1.0 < due) { self.go(due + 0.1) }
            self.skip_before = due;
            if self.next() && self.decoded.unwrap() + self.step.max(0.1) > due && let Some(picture) = self.picture() {
                lock(&self.shared.reel).waiting.push_back((serial, picture));
            }
        }
    }

    /// Decode one frame into `self.frame`. At the end of the file the last one stays there.
    fn next(&mut self) -> bool {
        std::mem::swap(&mut self.frame, &mut self.before);
        loop {
            if self.shared.quit.load(Relaxed) { return false }
            let code = self.decoder.receive(&mut self.frame);
            if code >= 0 {
                self.faults = 0;
                let guess = self.decoded.map_or(0.0, |d| d + self.step);
                let at = self.frame.time(self.base).map_or(guess, |t| t - self.start);
                if self.seen.is_some_and(|s| at <= s + HAIR) { continue }
                self.seen = None;
                self.earlier = self.decoded.replace(at);
                self.any = true;
                self.order += 1;
                return true;
            }
            if !is_waiting(code) { self.faults += 1 }
            // The card can't decode this after all, for example AV1 on an older one, or its driver restarted.
            let refused = if self.any { self.faults >= FAULTS } else { self.faults > 0 || self.draining };
            if self.decoder.hardware && refused && self.fall_back() { continue }
            if self.draining && (code == AVERROR_EOF || !is_waiting(code)) {
                std::mem::swap(&mut self.frame, &mut self.before);
                self.ended = true;
                return false;
            }
            match self.input.read(&mut self.packet) {
                Read::Packet => {
                    let at = stamp(self.packet.raw().pts, self.base).map(|pts| pts - self.start);
                    let early = at.filter(|at| !self.uneven && at + 2.0 * self.step < self.skip_before);
                    self.decoder.skip_unreferenced(early.is_some());
                    self.skipped = self.skipped.max(early.unwrap_or(f64::MIN));
                    let code = self.decoder.send(Some(&self.packet));
                    if code < 0 && !is_waiting(code) { self.faults += 1 }
                }
                end => {
                    if let Read::Broken(why) = end { self.shared.fail(why) }
                    self.decoder.send(None);
                    self.draining = true;
                }
            }
        }
    }

    fn fall_back(&mut self) -> bool {
        let Ok(decoder) = Decoder::open(&self.input, self.stream, Help::Off) else { return false };
        self.decoder = decoder;
        (self.faults, self.draining, self.seen) = (0, false, self.decoded);
        let from = self.decoded.unwrap_or(self.shared.request().1);
        self.input.seek_before(self.stream, from + self.start).is_ok()
    }

    /// Begin again at a key frame before `at`.
    fn restart(&mut self, at: f64) {
        let _ = self.input.seek_before(self.stream, at.max(0.0) + self.start);
        self.decoder.flush();
        (self.decoded, self.earlier, self.draining, self.ended, self.seen) = (None, None, false, false, None);
        self.skipped = f64::MIN;
        self.order += 2;
    }

    /// Head for `target`. Already between it and its key frame, decoding just goes on.
    fn go(&mut self, target: f64) {
        let key = self.input.key_before(self.stream, target + self.start).map(|k| k - self.start);
        let onward = !self.ended && !self.draining && self.decoded.zip(key).is_some_and(|(d, k)| d < target && d + self.step >= k);
        if !onward { self.restart(target) }
    }

    fn picture(&self) -> Option<Arc<Picture>> { self.wrap(&self.frame, self.decoded?, self.order) }
    fn wrap(&self, frame: &Frame, at: f64, order: u64) -> Option<Arc<Picture>> {
        let image = frame.download().ok()?;
        if !image.is_drawable() { self.shared.fail("This kind of video can't be shown".into()); return None }
        Some(Arc::new(Picture { at, order, image, turns: self.turns, card: frame.on_gpu() }))
    }

    /// The seek is done, and these are its first pictures.
    fn land(&mut self, serial: u64, pictures: impl IntoIterator<Item = Option<Arc<Picture>>>) -> u64 {
        let mut reel = lock(&self.shared.reel);
        reel.waiting.clear();
        reel.waiting.extend(pictures.into_iter().flatten().map(|p| (serial, p)));
        self.shared.landed.store(serial, Release);
        drop(reel);
        self.shared.wake();
        serial
    }

    /// Bring up the picture the newest request asks for. Requests that arrive
    /// meanwhile are followed, not queued. Returns the last one.
    fn find(&mut self) -> u64 {
        let (mut serial, mut target, mut dragging) = (0, 0.0, false);
        let (mut shown, mut chased, mut back) = (Instant::now(), false, 0.0f64);
        loop {
            let newest = self.shared.request();
            if newest.0 != serial {
                chased |= serial != 0;
                (serial, target, dragging) = newest;
                if self.reuse(serial, target) { return serial }
                self.go(target);
                back = 0.0;
            }
            // Near the end every picture counts, because the last one may be the answer.
            self.skip_before = target.min(self.shared.length() - 0.5);
            if !self.next() {
                if self.shared.quit.load(Relaxed) { return serial }
                if !self.any { self.shared.fail("None of the video can be decoded".into()) }
                // Past the last picture, so stay on it.
                let last = self.decoded.and_then(|_| self.picture());
                return self.land(serial, [last]);
            }
            let at = self.decoded.unwrap();
            if at > target + HAIR {
                // The one before it is on screen at that moment.
                if let Some(e) = self.earlier {
                    // With uneven times, a picture left out could be the one that lasts until here.
                    if self.skipped > e + HAIR && !self.uneven {
                        self.uneven = true;
                        self.restart(target);
                        continue;
                    }
                    let found = self.wrap(&self.before, e, self.order - 1);
                    return self.land(serial, [found, self.picture()]);
                }
                // Files are indexed in decoding order, so a key frame can start
                // just after the target. Then the picture belongs to the group before it.
                if target > 0.0 && back < 16.0 {
                    back = (back * 2.0).max(0.25);
                    self.restart(target - back);
                    continue;
                }
                return self.land(serial, [self.picture()]);
            }
            if dragging && at >= target - SLACK { return self.land(serial, [self.picture()]) }
            if (chased || dragging) && shown.elapsed() > PREVIEW {
                // Replace the visible picture without claiming the seek is done.
                if let Some(p) = self.picture() {
                    let mut reel = lock(&self.shared.reel);
                    reel.waiting.clear();
                    reel.waiting.push_back((serial, p));
                    drop(reel);
                    self.shared.wake();
                }
                shown = Instant::now();
            }
        }
    }

    /// A picture shown a moment ago, or already waiting, may be the one. Then
    /// nothing is decoded again.
    fn reuse(&mut self, serial: u64, target: f64) -> bool {
        let mut reel = lock(&self.shared.reel);
        let all: Vec<_> = reel.recent.iter().chain(reel.waiting.iter().map(|w| &w.1)).cloned().collect();
        let Some(i) = all.iter().rposition(|p| p.at <= target + HAIR) else { return false };
        let run = &all[i..];
        // Nothing may be missing from it on, up to where decoding continues.
        let whole = run.windows(2).all(|w| w[1].order == w[0].order + 1) && run.last().unwrap().order == self.order && self.decoded.is_some();
        // The one after it tells how long it lasts.
        if !whole || run.len() == 1 && !self.ended { return false }
        // The rest are ahead again.
        reel.recent.truncate(i);
        reel.waiting = run.iter().map(|p| (serial, p.clone())).collect();
        self.shared.landed.store(serial, Release);
        drop(reel);
        self.shared.wake();
        true
    }
}
