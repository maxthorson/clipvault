//! Plays one clip at a time, with every audio track at once.
//!
//! ```text
//! player.rs  what the person asked for, and what is on screen
//! video.rs   decodes pictures a little ahead, and finds the one a seek asks for
//! sound.rs   decodes and mixes the tracks, and follows the output device
//! screen.rs  draws a picture with wgpu
//! ff.rs      the FFmpeg calls, and all the unsafe code but one line
//! ```
//!
//! [`Player`] belongs to the window's thread and never waits. The file, the
//! decoders and the sound device each belong to a thread that ends when the
//! clip is closed. The sound that has reached the speaker is the clock, and the
//! pictures follow it. A clip without sound, or a computer without a speaker,
//! has a timer in its place.
//!
//! The rules come from the Mac app's Playback.swift. This crate must not know
//! about clips, moments or the engine: the app passes a path and gets pictures.
mod ff;
mod player;
mod screen;
mod sound;
mod video;

pub use player::{Info, Listener, Output, Picture, Player, neighbor};
pub use screen::{Placement, Screen};
