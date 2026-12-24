//! Decodes every audio track, keeps them aligned, and mixes them in the
//! device's callback, so a mute is heard at once. The callback is also the
//! clock the pictures follow.
//!
//! One thread owns both the decoders and the device. When the device goes away
//! or another becomes the default, it opens that one and carries on from the
//! same place. Without any device a timer keeps the clip moving.
use crate::{ff::{Decoder, Frame, Help, Input, Packet, Read, Resampler, stamp}, player::{Output, Shared, TRACKS, lock}};
use cpal::{ErrorKind, traits::{DeviceTrait, HostTrait, StreamTrait}};
use ffmpeg_sys_next::{AVMediaType::AVMEDIA_TYPE_AUDIO, AVRational};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{collections::VecDeque, path::Path, sync::{Arc, atomic::{AtomicBool, Ordering::*}}, time::{Duration, Instant}};

/// 10 ms of every track, interleaved: t0L t0R t1L t1R ...
struct Chunk { serial: u64, at: f64, data: Vec<f32>, last: bool }
const CHUNKS: usize = 16;
/// How often to ask which device is the default.
const LOOK: Duration = Duration::from_secs(1);
/// A paused clip lets the device sleep after this.
const IDLE: Duration = Duration::from_secs(3);

pub(crate) fn run(path: &Path, shared: Arc<Shared>, output: Output) {
    // A file that won't open is the picture's to report.
    let Ok(mut input) = Input::open(path, &shared.quit) else { return };
    let mut streams = input.of(AVMEDIA_TYPE_AUDIO);
    streams.truncate(TRACKS);
    input.keep_only(&streams);
    let tracks: Vec<Track> = streams.iter().map(|&stream| Track {
        stream, base: input.stream(stream).time_base, decoder: Decoder::open(&input, stream, Help::Off).ok(),
        resampler: Resampler::new(48_000), waiting: VecDeque::new(), next: None,
    }).collect();
    // With nothing to hear, the timer is enough.
    let output = if tracks.iter().any(|t| t.decoder.is_some()) { output } else { Output::Nowhere };
    let mut reader = Reader { start: input.start(), input, tracks, rate: 48_000, at: 0.0, target: 0.0, ended: false };
    // The clip's length says when the sound is over, also when there is none.
    while lock(&shared.opened).is_none() {
        if shared.quit.load(Acquire) || lock(&shared.failure).is_some() { return }
        shared.wait(shared.serial.load(Acquire), Duration::from_millis(5));
    }
    let mut last = None;
    while !shared.quit.load(Acquire) {
        let line = Line::open(output, last.take());
        let (tx, ready) = RingBuffer::new(CHUNKS);
        let (spent, back) = RingBuffer::new(CHUNKS * 2 + 2);
        let mixer = Mixer {
            ready, spent, current: None, tracks: reader.tracks.len(), rate: line.rate, gains: [0.0; TRACKS], shared: shared.clone(),
            position: (0, 0.0), begun: 0,
        };
        reader.set_rate(line.rate);
        let line = line.start(mixer, &shared);
        last = reader.feed(line, tx, back, &shared);
    }
}

// ---------------------------------------------------------------- the device

struct Line { rate: u32, device: Option<(cpal::Device, cpal::SupportedStreamConfig, Option<cpal::DeviceId>)>, output: Output }
enum Sink {
    Device { stream: cpal::Stream, id: Option<cpal::DeviceId>, running: bool },
    Timer { stop: Arc<AtomicBool>, /** Whether a real device should replace it. */ standing_in: bool },
}
struct Open { sink: Sink, lost: Arc<AtomicBool>, looked: Instant, idle_since: Option<Instant> }

fn default_device() -> Option<(cpal::Device, cpal::SupportedStreamConfig, Option<cpal::DeviceId>)> {
    let device = cpal::default_host().default_output_device()?;
    let (config, id) = (device.default_output_config().ok()?, device.id().ok());
    Some((device, config, id))
}

impl Line {
    /// `refused` is a device that would not open a moment ago.
    fn open(output: Output, refused: Option<()>) -> Self {
        let device = if output == Output::Speakers && refused.is_none() { default_device() } else { None };
        Line { rate: device.as_ref().map_or(48_000, |d| d.1.sample_rate()), device, output }
    }

    fn start(self, mixer: Mixer, shared: &Arc<Shared>) -> Open {
        let lost = Arc::new(AtomicBool::new(false));
        let open = |sink| Open { sink, lost: lost.clone(), looked: Instant::now(), idle_since: None };
        let Some((device, config, id)) = self.device else {
            return open(Sink::timer(mixer, self.output == Output::Speakers));
        };
        let (channels, mut mixer, mut stereo) = (config.channels() as usize, mixer, vec![0f32; 4096]);
        let (gone, bell) = (lost.clone(), shared.clone());
        let built = device.build_output_stream(config.into(), move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
            let t = info.timestamp();
            let mut heard = Instant::now() + t.playback.saturating_duration_since(t.callback);
            for part in out.chunks_mut(stereo.len() / 2 * channels) {
                let frames = part.len() / channels;
                let mix = &mut stereo[..frames * 2];
                mixer.fill(mix, heard);
                heard += Duration::from_secs_f64(frames as f64 / mixer.rate as f64);
                for (to, from) in part.chunks_exact_mut(channels).zip(mix.chunks_exact(2)) {
                    match to {
                        [one] => *one = (from[0] + from[1]) * 0.5,
                        [l, r, rest @ ..] => { (*l, *r) = (from[0], from[1]); rest.fill(0.0) }
                        [] => {}
                    }
                }
            }
        }, move |e: cpal::Error| match e.kind() {
            // Neither stops the sound.
            ErrorKind::Xrun => { bell.dropouts.fetch_add(1, Relaxed); }
            ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {}
            _ => { gone.store(true, Release); bell.ring() }
        }, None);
        match built.and_then(|stream| stream.play().map(|_| stream)) {
            Ok(stream) => open(Sink::Device { stream, id, running: true }),
            // The mixer went with the failed stream. The next round has a timer.
            Err(_) => { lost.store(true, Release); open(Sink::Timer { stop: Arc::default(), standing_in: false }) }
        }
    }
}

impl Sink {
    /// Stands in for a device, at the same pace.
    fn timer(mut mixer: Mixer, standing_in: bool) -> Sink {
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        let _ = std::thread::Builder::new().name("clip timer".into()).spawn(move || {
            let step = Duration::from_millis(10);
            let mut out = vec![0f32; mixer.rate as usize / 100 * 2];
            let mut due = Instant::now();
            while !ended.load(Acquire) {
                mixer.fill(&mut out, due + step);
                due += step;
                let now = Instant::now();
                // After the computer slept, go on from now instead of catching up.
                if now > due + Duration::from_millis(200) { due = now }
                std::thread::sleep(due.saturating_duration_since(now));
            }
        });
        Sink::Timer { stop, standing_in }
    }
}

/// What ended a line, as far as the next one needs to know.
type Refused = Option<()>;

impl Open {
    /// Whether another device should take over, and whether to stop trying this one.
    fn finished(&mut self, shared: &Shared, active: bool) -> Option<Refused> {
        let lost = self.lost.load(Acquire);
        let look = self.looked.elapsed() > LOOK;
        match &mut self.sink {
            Sink::Timer { standing_in: false, .. } => lost.then_some(Some(())),
            Sink::Timer { .. } => {
                if look { self.looked = Instant::now() }
                (look && default_device().is_some()).then_some(None)
            }
            Sink::Device { stream, id, running } => {
                if active { self.idle_since = None } else { self.idle_since.get_or_insert_with(Instant::now); }
                let rest = self.idle_since.is_some_and(|t| t.elapsed() > IDLE);
                if rest == *running && (if rest { stream.pause() } else { stream.play() }).is_ok() { *running = !rest }
                if lost {
                    shared.unplugged.store(true, Release);
                    shared.wake();
                    return Some(None);
                }
                if !look { return None }
                self.looked = Instant::now();
                let host = cpal::default_host();
                let new = host.default_output_device().and_then(|d| d.id().ok());
                if new == *id { return None }
                // Choosing another device goes on playing there. Pulling out the one in use pauses.
                if id.as_ref().is_some_and(|old| host.device_by_id(old).is_none()) { shared.unplugged.store(true, Release); shared.wake() }
                Some(None)
            }
        }
    }
}
impl Drop for Open { fn drop(&mut self) { if let Sink::Timer { stop, .. } = &self.sink { stop.store(true, Release) } } }

// ---------------------------------------------------------------- the mix

struct Mixer {
    ready: Consumer<Chunk>, spent: Producer<Chunk>, current: Option<(Chunk, usize)>,
    tracks: usize, rate: u32, gains: [f32; TRACKS], shared: Arc<Shared>,
    /// The serial and time of the next sample.
    position: (u64, f64),
    /// The position whose sound has started. Waiting for its first sample is not a dropout.
    begun: u64,
}

impl Mixer {
    /// Fill `out` with stereo. `heard` is when its first sample reaches the
    /// speaker. Never waits or allocates.
    fn fill(&mut self, out: &mut [f32], heard: Instant) {
        out.fill(0.0);
        let s = self.shared.clone();
        let wanted = s.serial.load(Acquire);
        if self.current.as_ref().is_some_and(|(c, _)| c.serial != wanted) { let _ = self.spent.push(self.current.take().unwrap().0); }
        self.advance(wanted);
        let run = s.playing.load(Acquire) && s.gate.load(Acquire) == wanted && s.ended.load(Acquire) != wanted;
        if let Some((chunk, offset)) = &self.current { self.position = (wanted, chunk.at + *offset as f64 / self.rate as f64) }
        else if self.position.0 != wanted || !run || self.begun != wanted {
            // Nothing has arrived for this position yet, so there is no time to tell.
            return if self.position.0 == wanted { s.clock.park(wanted, self.position.1) };
        }
        let begin = self.position.1;
        if !run { return s.clock.park(wanted, begin) }
        self.begun = wanted;
        let (n, master) = (self.tracks, f32::from_bits(s.gains.master.load(Relaxed)));
        let goals: [f32; TRACKS] = std::array::from_fn(|t| if t < n { f32::from_bits(s.gains.tracks[t].load(Relaxed)) * master } else { 0.0 });
        let (frames, mut done) = (out.len() / 2, 0);
        while done < frames {
            let Some((chunk, offset)) = &mut self.current else { break };
            let left = chunk.frames(n) - *offset;
            let take = left.min(frames - done);
            for i in 0..take {
                let from = chunk.data.get((*offset + i) * n * 2..).unwrap_or_default();
                let (mut l, mut r) = (0.0, 0.0);
                for (t, pair) in from.chunks_exact(2).take(n).enumerate() {
                    // About 5 ms to reach a new volume, which avoids a click.
                    self.gains[t] += (goals[t] - self.gains[t]) * 0.005;
                    l += pair[0] * self.gains[t];
                    r += pair[1] * self.gains[t];
                }
                out[(done + i) * 2] = l.clamp(-1.0, 1.0);
                out[(done + i) * 2 + 1] = r.clamp(-1.0, 1.0);
            }
            *offset += take;
            done += take;
            if take == left {
                let (old, _) = self.current.take().unwrap();
                if old.last { s.ended.store(wanted, Release); s.wake() }
                let _ = self.spent.push(old);
                self.advance(wanted);
            }
        }
        if done < frames && s.ended.load(Acquire) != wanted { s.dropouts.fetch_add(1, Relaxed); }
        let length = done as f64 / self.rate as f64;
        if done > 0 { s.clock.run(wanted, begin, heard, length) } else { s.clock.park(wanted, begin) }
        self.position.1 = begin + length;
        if let Some(listen) = &s.listener { listen(&out[..done * 2], self.rate, begin, heard) }
    }

    /// Take up the next chunk for this position and hand back older ones.
    fn advance(&mut self, wanted: u64) {
        while self.current.is_none() && let Ok(chunk) = self.ready.pop() {
            if chunk.serial == wanted { self.current = Some((chunk, 0)) } else { let _ = self.spent.push(chunk); }
        }
    }
}

impl Chunk {
    /// A clip without sound still has chunks, for their time.
    fn frames(&self, tracks: usize) -> usize { self.data.len() / (tracks.max(1) * 2) }
}

// ---------------------------------------------------------------- the decoders

struct Track {
    stream: usize, base: AVRational,
    /// Nothing if this track can't be decoded. It keeps its place and stays silent.
    decoder: Option<Decoder>,
    resampler: Resampler, waiting: VecDeque<f32>,
    /// The time of the next sample to arrive, once one has.
    next: Option<f64>,
}

struct Reader { input: Input, start: f64, tracks: Vec<Track>, rate: u32, at: f64, target: f64, ended: bool }

impl Reader {
    fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
        for t in &mut self.tracks { t.resampler = Resampler::new(rate) }
    }

    /// Keep the ring full until the clip is closed or the device is finished.
    fn feed(&mut self, mut line: Open, mut tx: Producer<Chunk>, mut back: Consumer<Chunk>, shared: &Shared) -> Refused {
        let (mut serial, mut finished) = (0, false);
        let (mut packet, mut frame, mut pcm) = (Packet::new(), Frame::new(), Vec::new());
        // A new device goes on where the last one stopped.
        let mut resume = Some(shared.serial.load(Acquire)).and_then(|s| Some((s, shared.clock.read(s, Instant::now())?.0)));
        while !shared.quit.load(Acquire) {
            let (wanted, target, _) = shared.request();
            if wanted != serial {
                serial = wanted;
                finished = false;
                self.seek(resume.take().filter(|r| r.0 == wanted).map_or(target, |r| r.1));
            }
            if let Some(refused) = line.finished(shared, shared.playing.load(Acquire)) { return refused }
            if finished || tx.is_full() {
                shared.wait(serial, Duration::from_millis(if shared.playing.load(Acquire) { 20 } else { 200 }));
                continue;
            }
            let frames = self.rate as usize / 100;
            self.fill(frames, serial, shared, (&mut packet, &mut frame, &mut pcm));
            if shared.stale(serial) { continue }
            let n = self.tracks.len();
            let mut chunk = back.pop().unwrap_or(Chunk { serial, at: 0.0, data: Vec::new(), last: false });
            chunk.data.clear();
            chunk.data.resize(frames * n.max(1) * 2, 0.0);
            for (t, track) in self.tracks.iter_mut().enumerate() {
                let have = frames.min(track.waiting.len() / 2);
                for (f, pair) in track.waiting.drain(..have * 2).collect::<Vec<_>>().chunks_exact(2).enumerate() {
                    chunk.data[(f * n + t) * 2..][..2].copy_from_slice(pair);
                }
                // Silence was used in place of late sound, so late sound is cut rather than delayed.
                track.next = track.next.map(|at| at + (frames - have) as f64 / self.rate as f64);
            }
            // Silence fills in when the sound is shorter than the picture.
            let length = shared.length();
            (chunk.serial, chunk.at) = (serial, self.at);
            self.at += 0.01;
            chunk.last = self.ended && length > 0.0 && self.at >= length || length <= 0.0 && self.ended && self.tracks.iter().all(|t| t.waiting.is_empty());
            finished = chunk.last;
            let _ = tx.push(chunk);
        }
        None
    }

    /// Decode until every track has `frames` more.
    fn fill(&mut self, frames: usize, serial: u64, shared: &Shared, (packet, frame, pcm): (&mut Packet, &mut Frame, &mut Vec<f32>)) {
        if self.tracks.iter().all(|t| t.decoder.is_none()) { self.ended = true }
        while !self.ended && self.tracks.iter().any(|t| t.decoder.is_some() && t.waiting.len() < frames * 2) {
            if shared.stale(serial) { return }
            // A broken drive is the picture's to report.
            self.ended = !matches!(self.input.read(packet), Read::Packet);
            for t in self.tracks.iter_mut().filter(|t| self.ended || t.stream == packet.raw().stream_index as usize) {
                let Some(decoder) = &mut t.decoder else { continue };
                decoder.send(if self.ended { None } else { Some(packet) });
                while decoder.receive(frame) >= 0 {
                    if t.resampler.run(frame, pcm).is_err() { continue }
                    let at = stamp(frame.raw().best_effort_timestamp, t.base).map(|at| at - self.start);
                    place(&mut t.waiting, &mut t.next, pcm, at, self.target, self.rate);
                }
            }
            // A track with nothing to say must not hold the others back.
            if self.tracks.iter().any(|t| t.waiting.len() > self.rate as usize * 4) { return }
        }
    }

    fn seek(&mut self, target: f64) {
        (self.at, self.target, self.ended) = (target, target, false);
        // AAC and Opus need a little run-up before the first good sample.
        if let Some(first) = self.tracks.first() { let _ = self.input.seek_before(first.stream, (target - 0.1).max(0.0) + self.start); }
        for t in &mut self.tracks {
            if let Some(d) = &mut t.decoder { d.flush() }
            t.resampler.reset();
            t.waiting.clear();
            t.next = None;
        }
    }
}

/// Put decoded sound where its time says, cutting what comes before the target
/// and filling gaps with silence.
fn place(waiting: &mut VecDeque<f32>, next: &mut Option<f64>, mut pcm: &[f32], at: Option<f64>, target: f64, rate: u32) {
    let expected = next.unwrap_or(target);
    let gap = at.unwrap_or(expected) - expected;
    let mut from = expected;
    // Stamps are rounded, so only a real gap counts once the sound has started.
    if next.is_none() || gap.abs() > 0.05 {
        let frames = (gap * rate as f64).round();
        if frames < 0.0 {
            pcm = pcm.get((-frames) as usize * 2..).unwrap_or_default();
            if pcm.is_empty() { return }
        } else {
            waiting.extend(std::iter::repeat_n(0.0, (frames as usize).min(rate as usize * 20) * 2));
            from = expected + frames / rate as f64;
        }
    }
    waiting.extend(pcm);
    *next = Some(from + (pcm.len() / 2) as f64 / rate as f64);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(parts: &[(&[f32], f64)], target: f64) -> Vec<f32> {
        let (mut waiting, mut next) = (VecDeque::new(), None);
        for (pcm, at) in parts {
            let stereo: Vec<f32> = pcm.iter().flat_map(|x| [*x, *x]).collect();
            place(&mut waiting, &mut next, &stereo, Some(*at), target, 10);
        }
        waiting.into_iter().step_by(2).collect()
    }

    #[test]
    fn sound_lands_where_its_time_says() {
        let a: &[f32] = &[1.0, 2.0, 3.0, 4.0];
        assert_eq!(placed(&[(a, 0.0)], 0.0), a);
        assert_eq!(placed(&[(a, 0.0)], 0.2), [3.0, 4.0], "what comes before the target is cut");
        assert_eq!(placed(&[(a, 0.0), (a, 0.4)], 0.5), [2.0, 3.0, 4.0], "also when it is a whole packet");
        assert_eq!(placed(&[(a, 0.3)], 0.0), [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0], "a late start is silence");
        assert_eq!(placed(&[(a, 0.0), (a, 0.6)], 0.0), [1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0], "and so is a gap");
        assert_eq!(placed(&[(a, 0.0), (a, 0.2)], 0.0), [1.0, 2.0, 3.0, 4.0, 3.0, 4.0], "sound that repeats is cut");
        assert_eq!(placed(&[(a, 0.0), (a, 0.41)], 0.0), [1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0], "rounded times change nothing");
    }
}
