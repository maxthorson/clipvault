//! Compares the Rust engine with answers recorded from the Python one.
//!
//! `generate.py` writes the answers. Each package has its own folder with `cases.py`,
//! which asks Python, and `cases.rs`, which asks Rust. Every line of a golden file is
//! one case: `{"kind": ..., "input": ..., "output": ...}`.

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Runs every case of a package and fails if any answer differs. Key order and the
/// difference between `1` and `1.0` count.
///
/// Golden files come from `<package>/golden`, and from `CLIPVAULT_PARITY_DIR` for private
/// data. A failure names the file, the case number and the sizes, never the content.
/// `CLIPVAULT_PARITY_SHOW=1` also prints the two answers, but only for the public files.
pub fn check(package: &str, answer: impl Fn(&str, &Value) -> Value) {
    let public = Path::new(env!("CARGO_MANIFEST_DIR")).join(package).join("golden");
    let show = std::env::var("CLIPVAULT_PARITY_SHOW").is_ok_and(|v| v == "1");
    let mut wrong = check_folder(package, &public, show, &answer);
    match std::env::var_os("CLIPVAULT_PARITY_DIR") {
        Some(folder) => {
            // A panic message can hold private text, so none is printed.
            std::panic::set_hook(Box::new(|_| {}));
            wrong += check_folder(package, &PathBuf::from(folder).join(package), false, &answer);
            let _ = std::panic::take_hook();
        }
        None => println!("{package}: CLIPVAULT_PARITY_DIR is not set, so private cases were not compared"),
    }
    assert!(wrong == 0, "{package}: {wrong} cases differ from Python");
}

fn check_folder(package: &str, folder: &Path, show: bool, answer: &impl Fn(&str, &Value) -> Value) -> usize {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .map(|found| {
            found.map(|entry| entry.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect()
        })
        .unwrap_or_default();
    files.sort();
    let place = if folder.starts_with(env!("CARGO_MANIFEST_DIR")) { "public" } else { "private" };
    if files.is_empty() {
        println!("{package}: no {place} cases yet");
    }
    let mut wrong = 0;
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let (mut count, mut differ) = (0, 0);
        for line in fs::read_to_string(&file).unwrap().lines() {
            count += 1;
            let case: Value = serde_json::from_str(line).unwrap();
            let expected = case["output"].to_string();
            let kind = case["kind"].as_str().unwrap();
            let found = catch_unwind(AssertUnwindSafe(|| answer(kind, &case["input"]).to_string()));
            if found.as_ref().is_ok_and(|found| *found == expected) {
                continue;
            }
            differ += 1;
            if differ <= 20 {
                let size = found.as_ref().map_or("a panic".to_string(), |found| format!("{} bytes", found.len()));
                println!("  {name} case {count} ({kind}): expected {} bytes, found {size}", expected.len());
                if show {
                    println!(
                        "    input    {}\n    expected {expected}\n    found    {}",
                        case["input"],
                        found.unwrap_or_default()
                    );
                }
            }
        }
        println!("{package}: {place} {name}: {count} cases, {differ} different");
        wrong += differ;
    }
    wrong
}
