//! `subprocess.run(command, check=True, capture_output=True, timeout=...)`

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cv_core::pytext::{self, repr};
use cv_core::{EngineError, Result};

/// No console window, and nothing the program could read from the engine's own input.
pub fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command
}

/// `['ffmpeg', '-i', ...]`, as Python names a command in its errors.
fn named(command: &Command) -> String {
    let words = std::iter::once(command.get_program()).chain(command.get_args());
    format!("[{}]", words.map(|word| repr(&word.to_string_lossy())).collect::<Vec<_>>().join(", "))
}

/// What the program wrote to standard output. A failure keeps its standard error in `detail`.
pub fn run(command: &mut Command, limit: Duration) -> Result<Vec<u8>> {
    run_both(command, limit).map(|(output, _)| output)
}

/// What the program wrote to standard output, and to standard error.
pub fn run_both(command: &mut Command, limit: Duration) -> Result<(Vec<u8>, String)> {
    let started = Instant::now();
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| EngineError::file(&error, Path::new(command.get_program())))?;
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
    // Both pipes close when the program ends.
    if !(0..2).all(|_| receiver.recv_timeout(limit.saturating_sub(started.elapsed())).is_ok()) {
        let _ = child.kill();
        let _ = child.wait();
        let said = format!("Command '{}' timed out after {} seconds", named(command), limit.as_secs());
        return Err(EngineError::new("TimeoutExpired", said));
    }
    let status = child.wait()?;
    let bytes = |thread: JoinHandle<Vec<u8>>| thread.join().unwrap_or_default();
    let (output, errors) = (bytes(output), bytes(errors));
    let detail = pytext::strip(&String::from_utf8_lossy(&errors)).to_string();
    if status.success() {
        return Ok((output, detail));
    }
    let ending =
        status.code().map_or("was stopped by a signal".into(), |code| format!("returned non-zero exit status {code}"));
    Err(EngineError::new("CalledProcessError", format!("Command '{}' {ending}.", named(command))).with_detail(detail))
}
