//! `ocr.py`: local Tesseract calls. Starting the program costs more than reading a small crop.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cv_core::pytext::{repr, splitlines, strip};
use cv_core::{EngineError, Result};
use sha2::{Digest, Sha256};

use crate::pillow::Img;

/// Tesseract processes at a time.
pub const WORKERS: usize = 4;
/// Frames in flight. While all wait for text, their crops share processes.
pub const FRAMES: usize = 24;
/// Crops in one process.
pub const PAGES: usize = 8;

/// Anything that turns a crop into lines. `mode` is Tesseract's page mode, 6 in Python by default.
pub trait Ocr: Sync {
    fn read(&self, image: &Img, mode: u8) -> Result<Vec<String>>;
}

/// The program behind a `Reader`. Tests put recorded answers in its place.
pub trait Program: Send + Sync {
    /// `read_pages`: the lines of each crop.
    fn pages(&self, images: &[Arc<Img>], mode: u8) -> Result<Vec<Vec<String>>>;

    /// `read_rows`: one text for each label stacked on a sheet, including blank rows.
    fn rows(&self, sheet: &Img, height: usize) -> Result<Vec<String>>;
}

/// The program, or None if it is missing: `CLIPVAULT_TESSERACT`, then beside the engine, then PATH.
pub fn path() -> Option<PathBuf> {
    let name = format!("tesseract{}", std::env::consts::EXE_SUFFIX);
    let chosen = std::env::var_os("CLIPVAULT_TESSERACT").filter(|v| !v.is_empty()).map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|engine| Some(engine.parent()?.join(&name)));
    let search = std::env::var_os("PATH").unwrap_or_default();
    // An app started from the Finder doesn't see Homebrew's folders.
    let usual: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin", "/usr/local/bin"] };
    let folders = std::env::split_paths(&search).chain(usual.iter().map(PathBuf::from));
    // Only full paths: a relative one would mean another file once the program starts in its own folder.
    let found = chosen.into_iter().chain(beside).chain(folders.map(|folder| folder.join(&name)));
    found.filter(|path| path.is_absolute()).find(|path| is_program(path))
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// Runs Tesseract. Crops wait in `folder`, or in the system's temporary folder.
pub struct Tesseract {
    pub folder: Option<PathBuf>,
}

impl Tesseract {
    /// `_run`: the text of all images, from one process. Files are read faster than a pipe.
    fn run(&self, images: &[&Img], mode: u8, config: &[&str]) -> Result<String> {
        let program =
            path().ok_or_else(|| EngineError::new("FileNotFoundError", "Tesseract, which reads text, is missing"))?;
        let mut folder = tempfile::Builder::new();
        folder.prefix("ocr-");
        let folder = match &self.folder {
            Some(near) => folder.tempdir_in(near),
            None => folder.tempdir(),
        }?;
        let mut names = String::new();
        for (i, image) in images.iter().enumerate() {
            let name = format!("{i}.{}", if image.c == 1 { "pgm" } else { "ppm" });
            std::fs::write(folder.path().join(&name), pnm(image))?;
            names += &name;
            names.push('\n');
        }
        let mut command = Command::new(&program);
        // Tesseract on Windows opens files by the system's old code page. Short names in its
        // working folder keep user names with other letters out of what it has to open.
        command.current_dir(folder.path()).env("OMP_THREAD_LIMIT", "1");
        command.args(["stdin", "stdout", "--psm", &mode.to_string()]).args(config);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
        finish(command, names.as_bytes(), Duration::from_secs(30 * images.len() as u64))
    }

    /// Python's `read`, which also returns the page's end as an empty line.
    fn page(&self, image: &Img, mode: u8) -> Result<Vec<String>> {
        Ok(lines(&self.run(&[image], mode, &[])?))
    }
}

impl Program for Tesseract {
    fn pages(&self, images: &[Arc<Img>], mode: u8) -> Result<Vec<Vec<String>>> {
        let images: Vec<&Img> = images.iter().map(|image| &**image).collect();
        let text = self.run(&images, mode, &[])?;
        let mut pages: Vec<&str> = text.split('\x0c').collect();
        if pages.len() == images.len() + 1 && strip(pages[images.len()]).is_empty() {
            pages.pop(); // Some versions also end the last page with a form feed.
        }
        if pages.len() != images.len() {
            return images.iter().map(|image| self.page(image, mode)).collect();
        }
        Ok(pages.into_iter().map(lines).collect())
    }

    fn rows(&self, sheet: &Img, height: usize) -> Result<Vec<String>> {
        let table = self.run(&[sheet], 6, &["tsv"])?;
        Ok(labels(&table, sheet.h / height, height))
    }
}

fn lines(text: &str) -> Vec<String> {
    splitlines(text).into_iter().map(String::from).collect()
}

/// Puts the words of Tesseract's table back into the rows they stand in.
pub fn labels(table: &str, count: usize, height: usize) -> Vec<String> {
    let mut labels = vec![vec![]; count];
    for line in splitlines(table).into_iter().skip(1) {
        let cells: Vec<&str> = line.splitn(12, '\t').collect();
        if cells.len() != 12 || cells[0] != "5" {
            continue;
        }
        let (Ok(top), Ok(tall)) = (cells[7].parse::<i64>(), cells[9].parse::<i64>()) else { continue };
        let row = (top + tall.div_euclid(2)).div_euclid(height as i64);
        if let Some(words) = usize::try_from(row).ok().and_then(|row| labels.get_mut(row)) {
            words.push(cells[11]);
        }
    }
    labels.into_iter().map(|words| words.join(" ")).collect()
}

/// The simplest picture file. Unlike TIFF, every build of Tesseract reads it.
pub fn pnm(image: &Img) -> Vec<u8> {
    let mut file = format!("P{}\n{} {}\n255\n", if image.c == 1 { 5 } else { 6 }, image.w, image.h).into_bytes();
    file.extend(&image.px);
    file
}

/// `subprocess.run(..., capture_output=True, check=True)`
fn finish(mut command: Command, input: &[u8], limit: Duration) -> Result<String> {
    let started = Instant::now();
    let name = repr(&command.get_program().to_string_lossy());
    let mut child = command.spawn()?;
    let (sender, receiver) = mpsc::channel();
    let collect = |mut pipe: Box<dyn Read + Send>| {
        let sender = sender.clone();
        thread::spawn(move || {
            let mut all = vec![];
            let _ = pipe.read_to_end(&mut all);
            let _ = sender.send(());
            all
        })
    };
    let output = collect(Box::new(child.stdout.take().expect("piped")));
    let errors = collect(Box::new(child.stderr.take().expect("piped")));
    // A few short names fit into the pipe. If the program has already gone, its exit code tells.
    let _ = child.stdin.take().expect("piped").write_all(input);
    // Both pipes close when the program ends.
    let ended = (0..2).all(|_| receiver.recv_timeout(limit.saturating_sub(started.elapsed())).is_ok());
    if !ended {
        let _ = child.kill();
        let _ = child.wait();
        return Err(EngineError::new(
            "TimeoutExpired",
            format!("Command {name} timed out after {} seconds", limit.as_secs()),
        ));
    }
    let status = child.wait()?;
    let text = |thread: JoinHandle<Vec<u8>>| {
        thread.join().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
    };
    let (output, errors) = (text(output), text(errors));
    if !status.success() {
        let code = status.code().map_or("a signal".into(), |code| format!("non-zero exit status {code}"));
        return Err(
            EngineError::new("CalledProcessError", format!("Command {name} returned {code}.")).with_detail(errors)
        );
    }
    Ok(output)
}

type Answer = Result<Vec<String>>;
type Key = (u8, usize, usize, usize, [u8; 32]);

/// A picture and the place for its text.
type Crop = (Arc<Img>, Arc<Slot>);

/// One text that several threads can wait for.
#[derive(Default)]
struct Slot {
    answer: Mutex<Option<Answer>>,
    ready: Condvar,
}

impl Slot {
    fn set(&self, answer: Answer) {
        *lock(&self.answer) = Some(answer);
        self.ready.notify_all();
    }

    fn get(&self) -> Answer {
        let mut answer = lock(&self.answer);
        loop {
            match &*answer {
                Some(answer) => return answer.clone(),
                None => answer = self.ready.wait(answer).unwrap_or_else(PoisonError::into_inner),
            }
        }
    }
}

#[derive(Default)]
struct State {
    known: HashMap<Key, Arc<Slot>>,
    /// Crops that wait for a process, by page mode, in the order the modes were first used.
    waiting: Vec<(u8, Vec<Crop>)>,
    closed: bool,
    /// How many crops were read, and how many could not be.
    done: usize,
    failed: usize,
}

struct Shared {
    program: Box<dyn Program>,
    state: Mutex<State>,
    work: Condvar,
    /// Frames that may still start their pixel work.
    turns: Mutex<usize>,
    turn: Condvar,
}

/// `Reader`: reads crops for many threads at once, and an identical crop only once.
///
/// A crop that can't be read counts as blank. One of them used to cost a clip all its
/// events. Only when most crops fail is there something wrong to report.
pub struct Reader {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

/// Whether the program itself failed, as it can for a single odd crop.
fn trouble(error: &EngineError) -> bool {
    error.is("SubprocessError") || error.is("OSError")
}

/// A thread that panicked must not stop the others, so its lock stays usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reader {
    /// Crops wait in `folder`, so they are removed with the frames.
    pub fn new(folder: Option<&Path>) -> Self {
        Self::with(Tesseract { folder: folder.map(Path::to_path_buf) })
    }

    pub fn with(program: impl Program + 'static) -> Self {
        let shared = Arc::new(Shared {
            program: Box::new(program),
            state: Mutex::default(),
            work: Condvar::new(),
            turns: Mutex::new(WORKERS),
            turn: Condvar::new(),
        });
        let workers = (0..WORKERS).map(|_| {
            let shared = shared.clone();
            thread::spawn(move || shared.work())
        });
        Self { workers: workers.collect(), shared }
    }

    /// Does the pixel work of a few frames at a time, which needs much memory.
    /// `read` belongs inside: a frame that waits for its text lets another one start.
    pub fn run<T>(&self, job: impl FnOnce() -> T) -> T {
        self.shared.acquire();
        let _turn = Turn(&self.shared);
        job()
    }

    /// `read_rows`: one text for each label stacked on a sheet, including blank rows.
    pub fn rows(&self, sheet: &Img, height: usize) -> Result<Vec<String>> {
        match self.shared.program.rows(sheet, height) {
            // These name the area. Events don't need them.
            Err(error) if trouble(&error) => Ok(vec![String::new(); sheet.h / height]),
            read => read,
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        lock(&self.shared.state).closed = true;
        self.shared.work.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// Gives the turn back, also after a panic.
struct Turn<'a>(&'a Shared);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl Shared {
    fn acquire(&self) {
        let free = lock(&self.turns);
        *self.turn.wait_while(free, |free| *free == 0).unwrap_or_else(PoisonError::into_inner) -= 1;
    }

    fn release(&self) {
        *lock(&self.turns) += 1;
        self.turn.notify_one();
    }

    /// The lines of each crop of a batch. If the batch fails, each crop gets its own try, so
    /// that the others keep their text.
    fn pages(&self, images: &[Arc<Img>], mode: u8) -> Result<Vec<Vec<String>>> {
        match self.program.pages(images, mode) {
            Err(error) if trouble(&error) => images.iter().map(|image| self.alone(image, mode)).collect(),
            read => {
                lock(&self.state).done += images.len();
                read
            }
        }
    }

    fn alone(&self, image: &Arc<Img>, mode: u8) -> Result<Vec<String>> {
        let read = self.program.pages(std::slice::from_ref(image), mode);
        let mut state = lock(&self.state);
        match read {
            Err(error) if trouble(&error) => {
                state.failed += 1;
                let hopeless = state.done == 0 || state.failed >= PAGES && 2 * state.failed > state.done;
                if hopeless { Err(error) } else { Ok(vec![]) }
            }
            read => {
                state.done += 1;
                Ok(read?.concat())
            }
        }
    }

    /// Reads up to `PAGES` crops at a time, of the page mode that most crops wait for.
    fn work(&self) {
        loop {
            let (mode, batch) = {
                let mut state = lock(&self.state);
                loop {
                    if state.closed {
                        return;
                    }
                    let most = crate::pixels::argmax(state.waiting.iter().map(|(_, crops)| crops.len()));
                    if let Some((at, 1..)) = most {
                        let (mode, crops) = &mut state.waiting[at];
                        break (*mode, crops.drain(..crops.len().min(PAGES)).collect::<Vec<_>>());
                    }
                    state = self.work.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let (images, slots): (Vec<_>, Vec<_>) = batch.into_iter().unzip();
            // Whatever happens, nobody may wait forever.
            let pages = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.pages(&images, mode)))
                .unwrap_or_else(|_| Err(EngineError::runtime("reading text failed")));
            match pages {
                Ok(pages) if pages.len() == slots.len() => {
                    slots.iter().zip(pages).for_each(|(slot, lines)| slot.set(Ok(lines)));
                }
                Ok(_) => slots.iter().for_each(|slot| slot.set(Err(EngineError::runtime("a page of text is missing")))),
                Err(error) => slots.iter().for_each(|slot| slot.set(Err(error.clone()))),
            }
        }
    }
}

impl Ocr for Reader {
    fn read(&self, image: &Img, mode: u8) -> Result<Vec<String>> {
        let key = (mode, image.c, image.w, image.h, Sha256::digest(&image.px).into());
        let slot = {
            let mut state = lock(&self.shared.state);
            match state.known.get(&key) {
                Some(slot) => slot.clone(),
                None => {
                    let slot = Arc::new(Slot::default());
                    state.known.insert(key, slot.clone());
                    let crop = (Arc::new(image.clone()), slot.clone());
                    match state.waiting.iter_mut().find(|(known, _)| *known == mode) {
                        Some((_, crops)) => crops.push(crop),
                        None => state.waiting.push((mode, vec![crop])),
                    }
                    self.shared.work.notify_one();
                    slot
                }
            }
        };
        self.shared.release();
        let answer = slot.get();
        self.shared.acquire();
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says how large a crop is, and keeps how many came at once.
    #[derive(Clone, Default)]
    struct Sizes(Arc<Mutex<Vec<usize>>>);

    impl Program for Sizes {
        fn pages(&self, images: &[Arc<Img>], mode: u8) -> Result<Vec<Vec<String>>> {
            lock(&self.0).push(images.len());
            thread::sleep(Duration::from_millis(5));
            if mode == 13 {
                return Err(EngineError::runtime("no text"));
            }
            Ok(images.iter().map(|image| vec![format!("{mode} {}x{}", image.w, image.h)]).collect())
        }

        fn rows(&self, _: &Img, _: usize) -> Result<Vec<String>> {
            Ok(vec![])
        }
    }

    fn gray(w: usize, h: usize, value: u8) -> Img {
        Img { w, h, c: 1, px: vec![value; w * h] }
    }

    #[test]
    fn crops_share_processes_and_equal_crops_are_read_once() {
        let sizes = Sizes::default();
        let reader = Reader::with(sizes.clone());
        thread::scope(|scope| {
            for i in 0..FRAMES {
                let reader = &reader;
                scope.spawn(move || {
                    // Two of three threads bring the same crop.
                    let w = if i % 3 == 0 { i + 1 } else { 1 };
                    let lines = reader.run(|| reader.read(&gray(w, 2, 0), 7)).unwrap();
                    assert_eq!(lines, [format!("7 {w}x2")]);
                });
            }
        });
        let batches = lock(&sizes.0);
        assert_eq!(batches.iter().sum::<usize>(), FRAMES / 3);
        assert!(batches.iter().all(|count| *count <= PAGES));
    }

    #[test]
    fn the_mode_the_size_and_the_channels_are_part_of_a_crop() {
        let reader = Reader::with(Sizes::default());
        let read = |image: &Img, mode| reader.run(|| reader.read(image, mode)).unwrap().concat();
        assert_eq!(read(&gray(2, 6, 0), 6), "6 2x6");
        assert_eq!(read(&gray(6, 2, 0), 6), "6 6x2");
        assert_eq!(read(&gray(6, 2, 0), 7), "7 6x2");
        assert_eq!(read(&Img { w: 2, h: 2, c: 3, px: vec![0; 12] }, 6), "6 2x2");
    }

    #[test]
    fn a_failed_process_reaches_every_waiting_frame() {
        let reader = Reader::with(Sizes::default());
        thread::scope(|scope| {
            for i in 1..=FRAMES {
                let reader = &reader;
                scope.spawn(move || assert!(reader.run(|| reader.read(&gray(i, 1, 0), 13)).is_err()));
            }
        });
        assert!(reader.run(|| reader.read(&gray(1, 1, 0), 7)).is_ok());
    }

    /// Fails for a batch that holds a crop of this width.
    struct Odd(usize);

    impl Program for Odd {
        fn pages(&self, images: &[Arc<Img>], _: u8) -> Result<Vec<Vec<String>>> {
            if images.iter().any(|image| image.w == self.0) {
                return Err(EngineError::new("CalledProcessError", "odd crop"));
            }
            Ok(images.iter().map(|image| vec![image.w.to_string()]).collect())
        }

        fn rows(&self, _: &Img, _: usize) -> Result<Vec<String>> {
            Err(EngineError::new("TimeoutExpired", "too slow"))
        }
    }

    #[test]
    fn a_crop_that_fails_is_blank_and_the_others_keep_their_text() {
        let reader = Reader::with(Odd(3));
        let read = |w: usize| reader.run(|| reader.read(&gray(w, 1, 0), 7)).unwrap();
        assert_eq!(read(1), ["1"]);
        thread::scope(|scope| {
            for w in 2..=FRAMES {
                scope.spawn(move || {
                    let wanted = if w == 3 { vec![] } else { vec![w.to_string()] };
                    assert_eq!(read(w), wanted);
                });
            }
        });
        assert_eq!(reader.rows(&gray(1, 20, 0), 10).unwrap(), ["", ""]);
        // Nothing was ever read, so something is wrong.
        let reader = Reader::with(Odd(3));
        assert!(reader.run(|| reader.read(&gray(3, 1, 0), 7)).is_err());
    }

    #[test]
    fn a_crop_is_a_plain_picture_file() {
        assert_eq!(pnm(&gray(2, 1, 65)), b"P5\n2 1\n255\nAA");
        assert_eq!(pnm(&Img { w: 1, h: 1, c: 3, px: b"RGB".to_vec() }), b"P6\n1 1\n255\nRGB");
    }

    /// Runs only where Tesseract is installed. The folder's name has a space and other letters.
    #[test]
    fn tesseract_reads_many_pages_like_single_ones() {
        if path().is_none() {
            eprintln!("Tesseract is missing, so nothing was read");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("fr\u{e9} \u{5f55}\u{50cf}");
        std::fs::create_dir(&folder).unwrap();
        // A capital T and an L, drawn large, and a blank page between them.
        let letter = |inked: &dyn Fn(usize, usize) -> bool| {
            let px = (0..200 * 120).map(|i| if inked(i % 200, i / 200) { 0 } else { 255 }).collect();
            Arc::new(Img { w: 200, h: 120, c: 1, px })
        };
        let t = letter(&|x, y| {
            ((60..120).contains(&x) && (30..42).contains(&y)) || ((84..96).contains(&x) && (30..90).contains(&y))
        });
        let l = letter(&|x, y| {
            ((60..72).contains(&x) && (30..90).contains(&y)) || ((60..105).contains(&x) && (78..90).contains(&y))
        });
        let program = Tesseract { folder: Some(folder.clone()) };
        let pages = [t, letter(&|_, _| false), l];
        let together = program.pages(&pages, 7).unwrap();
        for (page, lines) in pages.iter().zip(&together) {
            let single = program.page(page, 7).unwrap();
            assert_eq!(
                single.iter().filter(|line| **line != "\u{c}").collect::<Vec<_>>(),
                lines.iter().collect::<Vec<_>>()
            );
        }
        assert_eq!(together[0].concat().trim(), "T");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
