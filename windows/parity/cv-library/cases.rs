//! Asks Rust. See `parity::check`.

use serde_json::Value;

#[test]
fn matches_python() {
    parity::check("cv-library", |kind, _input| -> Value { panic!("no answer for {kind}") });
}
