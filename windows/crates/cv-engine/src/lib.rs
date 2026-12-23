//! Runs the models, the pipeline and the server the app talks to.
//! Modules carry the names of the Python files they port.

// Remove once nothing here is a stub.
#![allow(unused_variables)]

pub mod cli;
pub mod downloads;
pub mod media;
pub mod models;
pub mod pipeline;
pub mod providers;
pub mod server;

pub use server::{Backend, default_data_dir, serve};
