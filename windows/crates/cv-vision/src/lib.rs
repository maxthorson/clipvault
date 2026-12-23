//! Reads game screens: pictures, map recognition, the game layout vote, Tesseract and HUD collection.
//! Modules carry the names of the Python files they port. What a line of text means is in cv-rules.

// Remove once nothing here is a stub.
#![allow(unused_variables)]

pub mod games;
pub mod hud;
pub mod minimap;
pub mod npz;
pub mod ocr;
pub mod pillow;
pub mod screen;
pub mod sift;
