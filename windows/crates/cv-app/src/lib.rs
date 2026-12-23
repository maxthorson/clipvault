//! The Clipvault window for Windows: the Mac app in `native/`, drawn with egui.
//! The Swift source is the specification for every size, colour and word.
//!
//! ```text
//! main.rs      opens the window            platform.rs  title bar, dialogs, game watch
//! app.rs       frame, pages, shortcuts     tray.rs      notification area (Windows)
//! model.rs     state and actions           engine.rs    talks to the engine process
//! records.rs   what the engine sends       settings.rs  what the app remembers
//! theme.rs     colours and type            controls.rs  buttons, menus, sheets, strips
//! ink.rs       text and drawing            icons.rs     the symbols
//! motion.rs    springs                     mark.rs      the logo
//! thumbs.rs    pictures                    views/       one file per screen
//! ```
//!
//! # Who works where
//!
//! Finished here: everything above, and `views/{shell,sidebar,library,search}.rs`.
//!
//! - **Pages:** `views/{activity,logs,settings,onboarding,folder_editor,scan,import}.rs`.
//! - **Clip and player:** `views/clip.rs` and the separate `cv-player` crate.
//!
//! Each view file owns its `State` and its `show` function, and [`app::App`]
//! already holds and calls them. A page can grow submodules beside its file.
//! Add shared things (a control, an icon, a model action) in their own commit,
//! because both sides build on those files. Keep to these rules:
//!
//! - Views change nothing but their own `State` and call methods on
//!   [`model::Model`]. They never wait for the engine.
//! - Movement goes through [`motion::travel`] so reduced motion switches it off.
//! - Every control has a spoken name. `tests/ui.rs` checks that.
pub mod app;
pub mod controls;
pub mod dates;
pub mod engine;
pub mod icons;
pub mod ink;
pub mod mark;
pub mod model;
pub mod motion;
pub mod platform;
pub mod records;
pub mod settings;
pub mod theme;
pub mod thumbs;
#[cfg(windows)]
pub mod tray;
pub mod views;
