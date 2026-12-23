//! Asks Rust. See `parity::check`.

use cv_vision::pillow::{self, Filter, Img};
use cv_vision::{minimap, npz, sift};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Overlapping rectangles with some noise, as in cases.py.
fn picture(spec: &Value) -> Img {
    let [w, h, c, seed] = [0, 1, 2, 3].map(|i| spec[i].as_u64().unwrap() as usize);
    let mut state = seed;
    let mut draw = |limit: usize| {
        state = (state * 1103515245 + 12345) % (1 << 31);
        (state >> 12) % limit
    };
    let mut px = vec![0u8; w * h * c];
    for _ in 0..40 {
        let (left, top) = (draw(w), draw(h));
        let (right, bottom) = ((left + draw(w) / 3 + 1).min(w), (top + draw(h) / 3 + 1).min(h));
        for channel in 0..c {
            let value = draw(224) as u8;
            for y in top..bottom {
                for x in left..right {
                    px[(y * w + x) * c + channel] = value;
                }
            }
        }
    }
    for (i, v) in px.iter_mut().enumerate() {
        *v += ((i * i * 31 + i * 17 + seed) >> 3 & 31) as u8;
    }
    Img { w, h, c, px }
}

fn hash(bytes: &[u8]) -> Value {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>().into()
}

fn unpacked(text: &Value) -> Vec<u8> {
    let digit = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = vec![];
    for part in text.as_str().unwrap().trim_end_matches('=').as_bytes().chunks(4) {
        let bits = part.iter().enumerate().fold(0, |sum, (i, c)| sum | u32::from(digit(*c)) << (18 - 6 * i));
        out.extend(&bits.to_be_bytes()[1..part.len()]);
    }
    out
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

/// Rounding in the last place of a float can move a pixel by one.
fn near(found: &Img, expected: &Value) -> Value {
    let expected = unpacked(expected);
    (found.px.len() == expected.len() && found.px.iter().zip(&expected).all(|(a, b)| a.abs_diff(*b) <= 1)).into()
}

fn filter(name: &Value) -> Filter {
    match name.as_str().unwrap() {
        "bilinear" => Filter::Bilinear,
        "bicubic" => Filter::Bicubic,
        _ => Filter::Lanczos,
    }
}

fn data_file(name: &str) -> Vec<npz::Array> {
    let path = format!("{}/../../src/clipvault/{name}", env!("CARGO_MANIFEST_DIR"));
    npz::read(&std::fs::read(path).unwrap()).unwrap()
}

/// OpenCV and the port agree on nearly every point: at least 97 in 100 have the same
/// place, and a descriptor within 3 of 255 in every value.
fn points(gray: &Img, places: &Value, descriptors: &Value) -> Value {
    let (keys, found) = sift::detect(&gray.px, gray.w, gray.h);
    let places = floats(&unpacked(places));
    let descriptors = unpacked(descriptors);
    let same = places.as_chunks::<2>().0.iter().zip(descriptors.as_chunks::<128>().0).filter(|(place, wanted)| {
        keys.iter().zip(&found).any(|(key, descriptor)| {
            (key.x - place[0]).abs() < 0.05
                && (key.y - place[1]).abs() < 0.05
                && descriptor.iter().zip(*wanted).all(|(a, b)| a.abs_diff(*b) <= 3)
        })
    });
    let (same, all) = (same.count(), places.len() / 2);
    if same * 100 >= all * 97 && keys.len().abs_diff(all) * 100 <= all * 3 {
        true.into()
    } else {
        json!({"python": all, "rust": keys.len(), "same": same})
    }
}

fn answer(kind: &str, input: &Value) -> Value {
    let size = |v: &Value| (v[0].as_u64().unwrap() as usize, v[1].as_u64().unwrap() as usize);
    match kind {
        "layouts" => cv_rules::games::LAYOUT_TITLES.into(),
        "npz" => {
            let arrays = data_file(input.as_str().unwrap());
            let content = |data: &npz::Data| match data {
                npz::Data::Text(v) => json!(v),
                npz::Data::U8(v) => hash(v),
                npz::Data::F32(v) => hash(&v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()),
            };
            arrays.iter().map(|a| json!([a.name, a.shape, content(&a.data)])).collect()
        }
        "picture" => hash(&picture(input).px),
        "gray" => hash(&pillow::to_l(&picture(input)).px),
        "resize" => {
            let (w, h) = size(&input[1]);
            hash(&pillow::resize(&picture(&input[0]), w, h, filter(&input[2])).px)
        }
        "crop" => {
            let [x0, y0, x1, y1] = [0, 1, 2, 3].map(|i| input[1][i].as_i64().unwrap());
            hash(&pillow::crop(&picture(&input[0]), x0, y0, x1, y1).px)
        }
        "blur" => hash(&pillow::gaussian_blur_l(&picture(&input[0]), input[1].as_f64().unwrap() as f32).px),
        "rotate" => near(&pillow::rotate_bicubic(&picture(&input[0]), input[1].as_f64().unwrap()), &input[2]),
        "affine" => {
            let matrix = [0, 1, 2, 3, 4, 5].map(|i| input[1][i].as_f64().unwrap());
            let fill = input[2].as_u64().unwrap() as u8;
            near(&pillow::affine_bicubic(&picture(&input[0]), matrix, fill), &input[3])
        }
        "resize float" => {
            let image = picture(&input[0]);
            let source: Vec<f32> = image.px.iter().map(|v| f32::from(*v) / 255.0).collect();
            let (w, h) = size(&input[1]);
            let found = pillow::resize_f(&source, image.w, image.h, w, h, Filter::Bilinear);
            let expected = floats(&unpacked(&input[2]));
            (found.len() == expected.len() && found.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-6)).into()
        }
        "points" => points(&picture(&input[0]), &input[1], &input[2]),
        "map" => minimap::match_gray(&picture(input)).into(),
        "map of" => minimap::match_gray(&Img { w: 372, h: 342, c: 1, px: unpacked(input) }).into(),
        _ => panic!("no answer for {kind}"),
    }
}

#[test]
fn matches_python() {
    parity::check("cv-vision", answer);
}
