//! `server.py`: answers the app's messages. The contract is the same as on the Mac.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use cv_core::{Json, Object, Result};
use cv_library::Emit;

use crate::providers::ProviderFactory;

/// Where the library is: `CLIPVAULT_DATA_DIR`, or `%LOCALAPPDATA%\Clipvault`.
///
/// Off Windows there is no default, so a test build can never open the Mac app's library.
pub fn default_data_dir() -> Result<PathBuf> {
    if let Some(folder) = std::env::var_os("CLIPVAULT_DATA_DIR").filter(|folder| !folder.is_empty()) {
        return Ok(PathBuf::from(folder));
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
        // SAFETY: the call returns a string that ends in zero, and this frees it once.
        let found = unsafe {
            let text = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None);
            text.map(|text| {
                let folder = text.to_hstring();
                CoTaskMemFree(Some(text.0 as _));
                folder
            })
        };
        found
            .map(|folder| PathBuf::from(folder.to_os_string()).join("Clipvault"))
            .map_err(|error| cv_core::EngineError::new("OSError", error.message()))
    }
    #[cfg(not(windows))]
    Err(cv_core::EngineError::runtime("set CLIPVAULT_DATA_DIR to a library folder"))
}

pub struct Backend;

impl Backend {
    pub fn open(folder: &Path, providers: ProviderFactory) -> Result<Arc<Self>> {
        todo!()
    }

    /// One call of the 44 methods. An unknown one is a ValueError.
    pub fn dispatch(self: &Arc<Self>, method: &str, params: &Object) -> Result<Json> {
        todo!()
    }

    /// Where events go. Set it before `serve` or the first `dispatch`.
    pub fn on_event(&self, send: Emit) {
        todo!()
    }
}

/// Answers one message per line until `shutdown` or the end of the input.
pub fn serve(backend: Arc<Backend>, input: impl BufRead, output: impl Write + Send + 'static) -> Result<()> {
    todo!()
}

/// The engine as a program. `CLIPVAULT_FAKE_PROVIDERS=1` uses the fake models.
pub fn main() -> ExitCode {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_folder_comes_from_the_variable() {
        // SAFETY: the only test here that reads or writes the environment.
        unsafe { std::env::set_var("CLIPVAULT_DATA_DIR", "somewhere else") };
        assert_eq!(default_data_dir().unwrap(), PathBuf::from("somewhere else"));
        unsafe { std::env::set_var("CLIPVAULT_DATA_DIR", "") };
        assert!(cfg!(windows) || default_data_dir().is_err());
    }
}
