//! Asks Rust. See `parity::check`, and `cases.py` for what each kind means.

use std::path::PathBuf;

use cv_engine::providers::{Answer, evidence};
use serde_json::{Value, json};

#[test]
fn matches_python() {
    parity::check("cv-engine", |kind, input| match kind {
        "evidence" => ask_evidence(input),
        _ => panic!("no answer for {kind}"),
    });
}

fn ask_evidence(input: &Value) -> Value {
    let mut left = input.as_array().unwrap().iter();
    let (mut asked, mut reports) = (vec![], vec![]);
    let images = [PathBuf::from("a.jpg"), PathBuf::from("b.jpg")];
    let ask = |images: &[PathBuf], prompt: &str| {
        asked.push(json!([prompt, images.len()]));
        let answer = left.next().unwrap();
        Ok(Answer { text: answer[0].as_str().unwrap().into(), finish: answer[1].clone(), tokens: answer[2].clone() })
    };
    let report = |kind: &str, facts: [(&'static str, Value); 4]| {
        let facts: Value = facts.into_iter().map(|(key, value)| (key.to_string(), value)).collect();
        reports.push(json!([kind, facts]));
    };
    let found = evidence(&images, "Describe it.", ask, report).unwrap();
    json!({"evidence": found.to_object(), "asked": asked, "reports": reports})
}
