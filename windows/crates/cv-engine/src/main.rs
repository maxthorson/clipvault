//! `clipvault-engine`: one JSON message per line on standard input and output.
//! With a command such as `status` or `search` it is the command line tool.

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.is_empty() { cv_engine::server::main() } else { cv_engine::cli::main(&arguments) }
}
