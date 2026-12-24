//! Puts the app icon into the Windows program, for File Explorer, the taskbar and shortcuts.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") { return }
    let installer = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../installer");
    println!("cargo:rerun-if-changed={}", installer.join("clipvault.ico").display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let (source, object) = (out.join("icon.rc"), out.join("icon.o"));
    std::fs::write(&source, "1 ICON \"clipvault.ico\"\n").unwrap();
    let tool = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
    let done = Command::new(tool).arg("-I").arg(&installer).arg(&source).args(["-O", "coff", "-o"]).arg(&object).status()
        .unwrap_or_else(|error| panic!("{tool} is needed for the app icon: {error}"));
    assert!(done.success(), "{tool} could not add the app icon");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
