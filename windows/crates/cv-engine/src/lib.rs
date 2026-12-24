//! Runs the models, the pipeline and the server the app talks to.
//! Modules carry the names of the Python files they port.

pub mod cli;
pub mod downloads;
pub mod media;
pub mod models;
pub mod pipeline;
mod process;
pub mod providers;
pub mod server;

pub use server::{Backend, default_data_dir, serve};
