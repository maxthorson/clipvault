use std::fmt;
use std::path::Path;

use crate::pytext;

pub type Result<T> = std::result::Result<T, EngineError>;

/// An error as the app sees it. `code` is the Python class name, which the app and
/// the stored jobs already use. `message` is Python's `str(error)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError {
    pub code: &'static str,
    pub message: String,
    /// What a tool printed when it failed. Python reads it from the error's cause.
    /// It is kept for the log and never sent to the app as it is.
    pub detail: String,
}

/// (class, the class it extends). Only the ones the engine raises or catches.
const PARENTS: &[(&str, &str)] = &[
    ("JSONDecodeError", "ValueError"),
    ("UnicodeDecodeError", "ValueError"),
    ("KeyError", "LookupError"),
    ("IndexError", "LookupError"),
    ("OverflowError", "ArithmeticError"),
    ("ZeroDivisionError", "ArithmeticError"),
    ("FileNotFoundError", "OSError"),
    ("FileExistsError", "OSError"),
    ("PermissionError", "OSError"),
    ("NotADirectoryError", "OSError"),
    ("IsADirectoryError", "OSError"),
    ("TimeoutError", "OSError"),
    ("BrokenPipeError", "OSError"),
    ("RecursionError", "RuntimeError"),
    ("MediaError", "RuntimeError"),
    ("ModelDownloadError", "RuntimeError"),
    ("OfflineModelError", "ModelDownloadError"),
    ("InsufficientDiskSpace", "ModelDownloadError"),
    ("TimeoutExpired", "SubprocessError"),
    ("CalledProcessError", "SubprocessError"),
    // sqlite3
    ("OperationalError", "DatabaseError"),
    ("IntegrityError", "DatabaseError"),
    ("ProgrammingError", "DatabaseError"),
    ("DatabaseError", "Error"),
];

impl EngineError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), detail: String::new() }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn value(message: impl Into<String>) -> Self {
        Self::new("ValueError", message)
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self::new("RuntimeError", message)
    }

    pub fn media(message: impl Into<String>) -> Self {
        Self::new("MediaError", message)
    }

    /// `str(KeyError(key))` puts the text in quotes, and the app shows it that way.
    pub fn key(key: &str) -> Self {
        Self::new("KeyError", pytext::repr(key))
    }

    pub fn cancelled() -> Self {
        Self::new("IndexingCancelled", "indexing cancelled by user")
    }

    /// `except SomeClass`: true for the class itself and everything that extends it.
    pub fn is(&self, class: &str) -> bool {
        let mut code = self.code;
        loop {
            if code == class {
                return true;
            }
            match PARENTS.iter().find(|(child, _)| *child == code) {
                Some((_, parent)) => code = parent,
                None => return class == "Exception",
            }
        }
    }

    /// The error Python raises for a failed file call: `[Errno 2] No such file or directory: 'x'`.
    /// Windows writes `[WinError 2]` with the system's own text.
    pub fn file(error: &std::io::Error, path: &Path) -> Self {
        let mut found = Self::from_io(error);
        if error.raw_os_error().is_some() {
            found.message += &format!(": {}", pytext::repr(&path.to_string_lossy()));
        }
        found
    }

    fn from_io(error: &std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        let code = match error.kind() {
            NotFound => "FileNotFoundError",
            AlreadyExists => "FileExistsError",
            PermissionDenied => "PermissionError",
            NotADirectory => "NotADirectoryError",
            IsADirectory => "IsADirectoryError",
            TimedOut => "TimeoutError",
            BrokenPipe => "BrokenPipeError",
            InvalidData => "UnicodeDecodeError",
            _ => "OSError",
        };
        let text = error.to_string();
        let Some(number) = error.raw_os_error() else { return Self::new(code, text) };
        let kind = if cfg!(windows) { "WinError" } else { "Errno" };
        let text = text.strip_suffix(&format!(" (os error {number})")).unwrap_or(&text);
        let text = if cfg!(windows) { text.trim_end_matches('.') } else { text };
        Self::new(code, format!("[{kind} {number}] {text}"))
    }
}

impl From<std::io::Error> for EngineError {
    fn from(error: std::io::Error) -> Self {
        Self::from_io(&error)
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EngineError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_match_their_parents() {
        let error = EngineError::new("InsufficientDiskSpace", "");
        assert!(
            ["InsufficientDiskSpace", "ModelDownloadError", "RuntimeError", "Exception"].iter().all(|c| error.is(c))
        );
        assert!(!error.is("OSError") && !error.is("ValueError"));
        assert!(EngineError::value("x").is("ValueError") && !EngineError::value("x").is("JSONDecodeError"));
    }

    #[test]
    fn messages_read_like_python() {
        assert_eq!(EngineError::key("unknown job 7").message, "'unknown job 7'");
        let missing = Path::new("/no such folder/clip.mp4");
        let error = EngineError::file(&std::fs::File::open(missing).unwrap_err(), missing);
        assert_eq!(error.code, "FileNotFoundError");
        if cfg!(unix) {
            assert_eq!(error.message, "[Errno 2] No such file or directory: '/no such folder/clip.mp4'");
        }
    }
}
