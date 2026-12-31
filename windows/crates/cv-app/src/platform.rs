//! Everything that depends on the operating system. The Windows parts are only
//! compiled for Windows. Other systems get plain fallbacks for development.
use crate::model::{Dialogs, FILE_TYPES, Pick};
use crate::theme::Theme;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{Receiver, Sender, channel}};
use std::time::Duration;

/// Whether the system asks for less movement, and for more contrast.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Comfort { pub reduce_motion: bool, pub contrast: bool }

impl Comfort {
    pub fn read() -> Self {
        let on = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
        let system = system::comfort();
        Self {
            reduce_motion: system.reduce_motion || on("CLIPVAULT_REDUCE_MOTION"),
            contrast: system.contrast || on("CLIPVAULT_INCREASE_CONTRAST"),
        }
    }
}

/// Colours the system's own title bar like the page, so it reads as part of the
/// window. It stays a real title bar, so snapping and its menu work as usual.
pub fn color_title_bar(window: &impl HasWindowHandle, theme: Theme) { system::color_title_bar(window, theme) }

/// Shows a file in File Explorer.
pub fn reveal(path: &Path) { let _ = system::reveal(path).spawn(); }

/// Says why the app cannot start, when there is no window to say it in.
pub fn fatal(message: &str) { system::fatal(message) }

/// Watches for games, given their file names. Sends whether one is running,
/// each time that changes. macOS tells the Mac app about this. Windows has no
/// such notice for an ordinary program, so this looks every five seconds.
pub struct GameWatch { names: Arc<Mutex<Vec<String>>>, pub changes: Receiver<bool> }

impl GameWatch {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let names = Arc::new(Mutex::new(Vec::<String>::new()));
        let (send, changes) = channel();
        let watched = names.clone();
        std::thread::spawn(move || {
            let mut before = false;
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let names = watched.lock().unwrap().clone();
                let now = !names.is_empty() && system::programs().iter().any(|p| names.contains(p));
                if now != before { if send.send(now).is_err() { return } wake() }
                // The app is gone once nobody else holds the names.
                if Arc::strong_count(&watched) == 1 { return }
                before = now;
            }
        });
        Self { names, changes }
    }
    pub fn watch(&self, games: &[String]) {
        let mut names = self.names.lock().unwrap();
        if *names != games { *names = games.to_vec() }
    }
}

/// Held by the one copy of the app that may use a library. Two of them would run
/// two engines on it.
pub struct OnlyCopy(system::Claim);

impl OnlyCopy {
    /// None if another copy has this library open. That one comes to the front instead.
    pub fn claim() -> Option<Self> {
        // A copy for tests names another library, and may run beside the installed app.
        let library = std::env::var("CLIPVAULT_DATA_DIR").unwrap_or_default();
        system::claim(&claim_name(&library)).map(Self)
    }
    /// Tells each time someone starts the app again.
    pub fn called(&self, wake: impl Fn() + Send + 'static) -> Receiver<()> {
        let (send, calls) = channel();
        self.0.listen(move || { let heard = send.send(()).is_ok(); wake(); heard });
        calls
    }
}

/// Windows allows no backslash in these names and little more than 200 letters.
fn claim_name(library: &str) -> String {
    let plain: Vec<char> = library.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let plain = &plain[plain.len().saturating_sub(160)..];
    format!("Clipvault-{}", plain.iter().collect::<String>())
}

/// The system's file dialogs. Each runs beside the window, which keeps drawing.
#[derive(Default)]
pub struct SystemDialogs { parent: Option<Parent> }

#[derive(Clone, Copy)]
struct Parent(raw_window_handle::RawWindowHandle, raw_window_handle::RawDisplayHandle);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: the app's one window lives until the process ends.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.0) })
    }
}
impl HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: as above.
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(self.1) })
    }
}

impl SystemDialogs {
    pub fn new(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Self {
        let parent = window.window_handle().ok().zip(window.display_handle().ok()).map(|(w, d)| Parent(w.as_raw(), d.as_raw()));
        Self { parent }
    }
}

impl Dialogs for SystemDialogs {
    fn open(&mut self, pick: &Pick) -> Receiver<Vec<PathBuf>> {
        let mut dialog = rfd::AsyncFileDialog::new();
        if let Some(parent) = &self.parent { dialog = dialog.set_parent(parent) }
        let (send, answer) = channel();
        let one = |file: rfd::FileHandle| vec![file.path().to_path_buf()];
        let many = |files: Vec<rfd::FileHandle>| files.iter().map(|f| f.path().to_path_buf()).collect();
        match pick {
            Pick::ClipsFolder => {
                let picked = dialog.set_title("Choose the folder your clips are in. Subfolders such as one per game are included.").pick_folder();
                wait(send, async move { picked.await.map(one) });
            }
            Pick::Clips => {
                let picked = dialog.set_title("Choose clips to scan. Your original files stay in place.")
                    .add_filter("Clips from any recorder", &FILE_TYPES).pick_files();
                wait(send, async move { picked.await.map(many) });
            }
            Pick::Games => {
                let picked = dialog.set_title("Choose the games that pause indexing").add_filter("Programs", &["exe"]).pick_files();
                wait(send, async move { picked.await.map(many) });
            }
            Pick::Export(name) => {
                let kind = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or("mp4".into());
                let picked = dialog.set_title("Export clip").set_file_name(name).add_filter("Video", &[kind]).save_file();
                wait(send, async move { picked.await.map(one) });
            }
        }
        answer
    }
}

/// Runs one dialog's future to its end on a thread of its own.
fn wait(send: Sender<Vec<PathBuf>>, picked: impl Future<Output = Option<Vec<PathBuf>>> + Send + 'static) {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark { fn wake(self: Arc<Self>) { self.0.unpark() } }
    std::thread::spawn(move || {
        let waker = Arc::new(Unpark(std::thread::current())).into();
        let mut context = std::task::Context::from_waker(&waker);
        let mut picked = std::pin::pin!(picked);
        loop {
            if let std::task::Poll::Ready(paths) = picked.as_mut().poll(&mut context) { let _ = send.send(paths.unwrap_or_default()); return }
            std::thread::park();
        }
    });
}

#[cfg(not(windows))]
mod system {
    use super::*;
    pub fn comfort() -> Comfort { Comfort::default() }
    pub fn color_title_bar(_: &impl HasWindowHandle, _: Theme) {}
    pub fn programs() -> Vec<String> { vec![] }
    pub fn fatal(message: &str) { eprintln!("{message}") }
    pub struct Claim;
    impl Claim { pub fn listen(&self, _: impl Fn() -> bool + Send + 'static) {} }
    pub fn claim(_: &str) -> Option<Claim> { Some(Claim) }
    pub fn reveal(path: &Path) -> std::process::Command {
        let mut command = std::process::Command::new("/usr/bin/open");
        command.arg("-R").arg(path);
        command
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use raw_window_handle::RawWindowHandle;
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject},
        UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MB_OK, MessageBoxW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW},
    };

    pub fn comfort() -> Comfort {
        let mut animate = 1i32;
        let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        // SAFETY: both calls get a valid pointer to the type each action asks for.
        unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0);
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, (&raw mut contrast).cast(), 0);
        }
        Comfort { reduce_motion: animate == 0, contrast: contrast.dwFlags & HCF_HIGHCONTRASTON != 0 }
    }

    pub fn color_title_bar(window: &impl HasWindowHandle, theme: Theme) {
        let Ok(handle) = window.window_handle() else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        let packed = |c: eframe::egui::Color32| u32::from_le_bytes([c.r(), c.g(), c.b(), 0]);
        // Windows 10 knows only the first of these and ignores the others.
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, theme.dark as u32), (DWMWA_CAPTION_COLOR, packed(theme.page())),
            (DWMWA_TEXT_COLOR, packed(theme.ink())), (DWMWA_BORDER_COLOR, packed(theme.page())),
        ] {
            // SAFETY: every one of these attributes is four bytes long.
            unsafe { DwmSetWindowAttribute(handle.hwnd.get() as *mut c_void, attribute as u32, (&raw const value).cast(), 4) };
        }
    }

    /// The file names of all running programs, in lower case.
    pub fn programs() -> Vec<String> {
        let mut names = vec![];
        // SAFETY: the entry has its size set, and the snapshot is closed once.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE { return names }
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                names.push(String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase());
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        names
    }

    /// The mutex only shows that a copy runs. A later copy sets the event, and then ends.
    pub struct Claim { mutex: HANDLE, event: HANDLE }

    pub fn claim(name: &str) -> Option<Claim> {
        let named = |kind: &str| wide(&format!("Local\\{name}-{kind}"));
        // SAFETY: both names end in a zero and live through the calls.
        unsafe {
            // First, so it is there for a copy that starts a moment later. It stays set until someone listens.
            let event = CreateEventW(std::ptr::null(), 0, 0, named("open").as_ptr());
            let mutex = CreateMutexW(std::ptr::null(), 0, named("running").as_ptr());
            if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                // Windows lets only the program someone just started bring a window to the front, or one it allows.
                AllowSetForegroundWindow(ASFW_ANY);
                if event.is_null() || SetEvent(event) == 0 { fatal("Clipvault is already open. Look for its icon near the clock.") }
                return None;
            }
            Some(Claim { mutex, event })
        }
    }

    impl Claim {
        /// Runs until `heard` returns false or the app ends. The event stays open for that long.
        pub fn listen(&self, heard: impl Fn() -> bool + Send + 'static) {
            if self.event.is_null() { return }
            let event = self.event as usize;
            // SAFETY: nothing closes the event.
            std::thread::spawn(move || while unsafe { WaitForSingleObject(event as HANDLE, INFINITE) } == WAIT_OBJECT_0 && heard() {});
        }
    }
    impl Drop for Claim {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and is closed once.
            if !self.mutex.is_null() { unsafe { CloseHandle(self.mutex) }; }
        }
    }

    fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

    pub fn fatal(message: &str) {
        let (message, title) = (wide(message), wide("Clipvault"));
        // SAFETY: both texts end in a zero and live until the box is closed.
        unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }

    pub fn reveal(path: &Path) -> std::process::Command {
        let mut command = std::process::Command::new("explorer.exe");
        // Explorer reads its command line itself and wants the quotes here. A
        // Windows path cannot contain one.
        command.raw_arg(format!("/select,\"{}\"", path.display()));
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_library_has_a_name_windows_accepts() {
        assert_eq!(claim_name(""), "Clipvault-");
        let (one, other) = (claim_name(r"C:\Clips\Test"), claim_name(r"C:\Clips\Other"));
        assert!(one != other && !one.contains('\\'));
        assert_eq!(one, claim_name(r"c:\clips\test"));
        assert!(claim_name(&"é".repeat(5_000)).len() < 200);
    }

    #[cfg(windows)]
    #[test]
    fn a_second_copy_calls_the_first() {
        let name = claim_name(&format!("test {}", std::process::id()));
        let first = OnlyCopy(system::claim(&name).unwrap());
        assert!(system::claim(&name).is_none());
        // The call waits until someone listens.
        assert!(first.called(|| {}).recv_timeout(Duration::from_secs(5)).is_ok());
        drop(first);
        assert!(system::claim(&name).is_some());
    }
}
