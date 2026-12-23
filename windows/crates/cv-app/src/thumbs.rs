//! Thumbnails: JPEGs the engine saved, decoded on worker threads for the cards
//! on screen. The least recently shown ones are dropped.
use eframe::egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{Receiver, Sender, channel}};
use std::time::{Duration, Instant, SystemTime};

/// About four screens of cards, 90 MB at most.
const KEEP: usize = 96;
const WIDEST: u32 = 960;
/// How often a thumbnail on screen is checked for a newer file. Indexing a
/// clip again writes to the same path.
const CHECK: Duration = Duration::from_secs(5);

struct Slot { texture: Option<TextureHandle>, stamp: Option<SystemTime>, seen: u64, checked: Instant, pending: bool }
struct Job { path: PathBuf, have: Option<SystemTime>, ctx: Context }
enum Outcome { Loaded(ColorImage, SystemTime), Same, Missing }

pub struct Thumbs { slots: HashMap<PathBuf, Slot>, jobs: Sender<Job>, done: Receiver<(PathBuf, Outcome)>, tick: u64, immediate: bool }

impl Default for Thumbs { fn default() -> Self { Self::new() } }

impl Thumbs {
    pub fn new() -> Self {
        let (jobs, work) = channel::<Job>();
        let (send, done) = channel();
        let work = Arc::new(Mutex::new(work));
        for _ in 0..3 {
            let (work, send) = (work.clone(), send.clone());
            std::thread::spawn(move || loop {
                let Ok(job) = work.lock().unwrap().recv() else { return };
                let outcome = load(&job.path, job.have);
                if send.send((job.path, outcome)).is_err() { return }
                job.ctx.request_repaint();
            });
        }
        Self { slots: HashMap::new(), jobs, done, tick: 0, immediate: false }
    }

    /// Loads on the calling thread, so a rendered test shows every picture.
    pub fn immediate() -> Self { Self { immediate: true, ..Self::new() } }

    /// Call once a frame. At most four uploads, so a fast scroll never stalls.
    pub fn begin_frame(&mut self, ctx: &Context) {
        self.tick += 1;
        for (path, outcome) in self.done.try_iter().take(4) {
            Self::receive(&mut self.slots, ctx, path, outcome);
            ctx.request_repaint();
        }
        if self.slots.len() > KEEP {
            let mut seen: Vec<u64> = self.slots.values().map(|s| s.seen).collect();
            seen.sort_unstable();
            let oldest = seen[seen.len() - KEEP];
            let tick = self.tick;
            // Never one that was just on screen, however many there are.
            self.slots.retain(|_, s| s.pending || s.seen >= oldest || s.seen + 2 > tick);
        }
    }

    fn receive(slots: &mut HashMap<PathBuf, Slot>, ctx: &Context, path: PathBuf, outcome: Outcome) {
        let Some(slot) = slots.get_mut(&path) else { return };
        (slot.pending, slot.checked) = (false, Instant::now());
        match outcome {
            Outcome::Loaded(image, stamp) => {
                slot.stamp = Some(stamp);
                match &mut slot.texture {
                    Some(texture) => texture.set(image, TextureOptions::LINEAR),
                    None => slot.texture = Some(ctx.load_texture("thumbnail", image, TextureOptions::LINEAR)),
                }
            }
            Outcome::Missing => (slot.texture, slot.stamp) = (None, None),
            Outcome::Same => {}
        }
    }

    /// The picture, or nothing while it loads or if there is none.
    pub fn get(&mut self, ctx: &Context, path: &Path) -> Option<TextureHandle> {
        if path.as_os_str().is_empty() { return None }
        let slot = self.slots.entry(path.into()).or_insert_with(|| Slot { texture: None, stamp: None, seen: 0, checked: Instant::now() - CHECK, pending: false });
        slot.seen = self.tick;
        if !slot.pending && slot.checked.elapsed() >= CHECK {
            slot.pending = true;
            let have = slot.stamp;
            if self.immediate {
                Self::receive(&mut self.slots, ctx, path.into(), load(path, have));
            } else {
                let _ = self.jobs.send(Job { path: path.into(), have, ctx: ctx.clone() });
            }
        }
        self.slots.get(path)?.texture.clone()
    }
    pub fn held(&self) -> usize { self.slots.len() }
}

fn load(path: &Path, have: Option<SystemTime>) -> Outcome {
    let Ok(stamp) = std::fs::metadata(path).and_then(|m| m.modified()) else { return Outcome::Missing };
    if have == Some(stamp) { return Outcome::Same }
    // The content decides the format, since any engine may write the file.
    let image = std::fs::read(path).ok().and_then(|bytes| image::load_from_memory(&bytes).ok());
    let Some(mut image) = image else { return Outcome::Missing };
    if image.width() > WIDEST { image = image.thumbnail(WIDEST, u32::MAX) }
    let rgb = image.into_rgb8();
    let size = [rgb.width() as usize, rgb.height() as usize];
    let pixels = rgb.pixels().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect();
    Outcome::Loaded(ColorImage::new(size, pixels), stamp)
}

/// The part of a picture that fills `rect` without stretching it.
pub fn cover(size: Vec2, rect: Rect) -> Rect {
    let (have, want) = (size.x / size.y.max(1.0), rect.width() / rect.height().max(1.0));
    let (w, h) = if have > want { (want / have, 1.0) } else { (1.0, have / want) };
    Rect::from_min_max(pos2((1.0 - w) / 2.0, (1.0 - h) / 2.0), pos2((1.0 + w) / 2.0, (1.0 + h) / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn wide_and_tall_pictures_are_cropped_in_the_middle() {
        let card = Rect::from_min_size(pos2(5.0, 5.0), vec2(160.0, 90.0));
        assert_eq!(cover(vec2(640.0, 360.0), card), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        let wide = cover(vec2(3440.0, 1440.0), card);
        assert!((wide.center().x - 0.5).abs() < 1e-5 && wide.width() < 0.75 && wide.height() == 1.0);
        assert!(cover(vec2(360.0, 640.0), card).height() < 0.33);
    }

    #[test]
    fn a_new_file_replaces_the_old_picture_and_a_damaged_one_shows_none() {
        let folder = std::env::temp_dir().join(format!("clipvault-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("1.jpg");
        assert!(matches!(load(&path, None), Outcome::Missing));
        image::RgbImage::new(1920, 1080).save(folder.join("1.png")).unwrap();
        std::fs::rename(folder.join("1.png"), &path).unwrap();
        let Outcome::Loaded(image, stamp) = load(&path, None) else { panic!() };
        assert_eq!(image.resolution(), [960, 540]);
        assert!(matches!(load(&path, Some(stamp)), Outcome::Same));
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(matches!(load(&path, None), Outcome::Missing));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
