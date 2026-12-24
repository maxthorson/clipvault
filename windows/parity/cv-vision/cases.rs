//! Asks Rust. See `parity::check`.

use std::path::PathBuf;
use std::sync::Arc;

use cv_core::pytext::Counter;
use cv_core::{NeverCancel, Object, Sample};
use cv_vision::ocr::{self, Program, Reader};
use cv_vision::pillow::{self, Filter, Img};
use cv_vision::{games, hud, minimap, npz, pixelfont, player_events, screen, sift};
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

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The folder with a real clip's frames.
fn clip(name: &Value) -> PathBuf {
    PathBuf::from(std::env::var_os("CLIPVAULT_PARITY_FRAMES").expect("CLIPVAULT_PARITY_FRAMES")).join(text(name))
}

fn frames_of(name: &Value) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(clip(name)).unwrap().map(|file| file.unwrap().path()).collect();
    files.retain(|file| file.extension().is_some_and(|kind| kind == "jpg"));
    files.sort();
    files
}

fn same_vote(found: Option<(usize, f32)>, expected: &Value) -> bool {
    match (found, expected) {
        (None, Value::Null) => true,
        (Some((top, score)), wanted) => {
            wanted[0] == top && wanted[1].as_f64().is_some_and(|wanted| (f64::from(score) - wanted).abs() < 1e-4)
        }
        _ => false,
    }
}

/// The vote, if the numbers behind it are close enough to Python's.
fn layout(files: &[PathBuf], input: &Value) -> Value {
    let rows = games::feature(files).unwrap();
    let far = rows.concat().iter().zip(floats(&unpacked(&input[1]))).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    let same = same_vote(games::decide(&rows), &input[2]);
    if far < 1e-4 && same { games::visual_vote(files).unwrap().into() } else { json!({"far": far, "same": same}) }
}

/// A drawn frame, as in cases.py.
fn frame(spec: &Value) -> Img {
    let numbers = |v: &Value| -> Vec<usize> { v.as_array().unwrap().iter().map(number).collect() };
    let mut image = Img { w: 1920, h: 1080, c: 3, px: Vec::with_capacity(1920 * 1080 * 3) };
    if spec[0].is_u64() {
        let small = picture(&json!([480, 270, 3, spec[0]]));
        for i in 0..1920 * 1080 {
            let at = (i / 1920 / 4 * 480 + i % 1920 / 4) * 3;
            image.px.extend(&small.px[at..at + 3]);
        }
    } else {
        let back: Vec<u8> = numbers(&spec[0]).into_iter().map(|v| v as u8).collect();
        (0..1920 * 1080).for_each(|_| image.px.extend(&back));
    }
    let mut set = |x: usize, y: usize, color: [usize; 3]| {
        let at = (y * 1920 + x) * 3;
        image.px[at..at + 3].copy_from_slice(&color.map(|v| v as u8));
    };
    for v in spec[1].as_array().unwrap().iter().map(numbers) {
        for y in v[1]..v[3] {
            (v[0]..v[2]).for_each(|x| set(x, y, [v[4], v[5], v[6]]));
        }
    }
    for v in spec[2].as_array().unwrap() {
        let [left, top, size] = [1, 2, 3].map(|i| number(&v[i]));
        for (i, mark) in text(&v[0]).chars().enumerate() {
            let rows = pixelfont::GLYPHS.iter().find(|(glyph, _)| *glyph == mark).unwrap().1;
            for y in 0..7 * size / 4 {
                let inked = |x: &usize| rows[y * 4 / size] >> (4 - x * 4 / size) & 1 == 1;
                (0..5 * size / 4).filter(inked).for_each(|x| set(left + i * 6 * size / 4 + x, top + y, [250; 3]));
            }
        }
    }
    let digits = data_file("score_digits.npz");
    let digits = npz::find(&digits, "digits").unwrap().floats();
    for v in spec[3].as_array().unwrap().iter().map(numbers) {
        for i in (0..24 * 16).filter(|i| digits[v[0] * 24 * 16 + i] > 0.0) {
            set(v[1] + i % 16, v[2] + i / 16, [235; 3]);
        }
    }
    image
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

/// The likeness of a mark can differ in the last places of a float.
fn unsure(mut signals: Object) -> Object {
    if let Some(v) = signals.get_mut("point_taken") {
        *v = ((v.as_f64().unwrap() * 1e4).round() / 1e4).into();
    }
    signals
}

fn reader(said: &Value) -> Reader {
    Reader::with(Recorded(said.as_object().unwrap().clone()))
}

fn named(image: &Img, name: &str, said: &Value) -> Value {
    let read = &reader(said);
    read.run(|| match name {
        "valorant_feed" => json!(player_events::valorant_feed(image, read).unwrap()),
        "valorant_owner" => json!(player_events::valorant_owner(image, read).unwrap()),
        "valorant_spectated" => json!(player_events::valorant_spectated(image, read).unwrap()),
        "valorant_killer" => json!(player_events::valorant_killer(image, read).unwrap()),
        "fortnite" => json!(player_events::fortnite(image, read).unwrap()),
        "fortnite_killer" => json!(player_events::fortnite_killer(image, read).unwrap()),
        "overwatch" => json!(player_events::overwatch(image, read).unwrap()),
        "overwatch_killer" => json!(player_events::overwatch_killer(image, read).unwrap()),
        _ => json!(player_events::rivals_killer(image, read).unwrap()),
    })
}

/// Rows that lean towards one label, as in cases.py.
fn leaning(label: usize) -> [Vec<f32>; 4] {
    let file = data_file("game_layouts.npz");
    let find = |name| npz::find(&file, name).unwrap().floats();
    let weights = &find("weights")[label * games::VALUES..];
    let row: Vec<f32> = find("mean").iter().zip(weights).map(|(mean, weight)| mean + 0.3 * weight + 0.05).collect();
    std::array::from_fn(|_| row.clone())
}

/// JPEG files as they would come from a clip.
fn written(folder: &tempfile::TempDir, pictures: &Value, order: &Value) -> Vec<PathBuf> {
    let write = |(i, at): (usize, &Value)| {
        let path = folder.path().join(format!("frame-{:06}.jpg", i + 1));
        std::fs::write(&path, unpacked(&pictures[number(at)])).unwrap();
        path
    };
    order.as_array().unwrap().iter().enumerate().map(write).collect()
}

fn collected(input: &Value) -> Value {
    let folder = tempfile::tempdir().unwrap();
    let files = written(&folder, &input[0], &input[1]);
    let (samples, callouts) = hud::collect_with(&reader(&input[3]), &files, text(&input[2]), &NeverCancel).unwrap();
    let samples = samples.into_iter().map(|sample| {
        // Python keeps the text after the signals of the frame, and before what is added later.
        let mut found = Object::from_iter([("time".to_string(), json!(sample.time))]);
        found.extend(unsure(sample.signals));
        found.insert("text".into(), json!(sample.text));
        found.sort_keys();
        found
    });
    json!([samples.collect::<Vec<_>>(), callouts.iter().map(|(label, n)| json!([label, n])).collect::<Vec<_>>()])
}

/// Recorded answers of Tesseract. An unknown crop differs from Python's.
struct Recorded(serde_json::Map<String, Value>);

fn name_of(image: &Img, mode: &str) -> String {
    format!("{mode} {}x{}x{} {}", image.w, image.h, image.c, text(&hash(&image.px)))
}

impl Recorded {
    fn find(&self, image: &Img, mode: &str) -> Vec<String> {
        let name = name_of(image, mode);
        let Some(lines) = self.0.get(&name) else {
            let place = name.rsplit_once(' ').unwrap().0;
            eprintln!("    a crop differs from Python's: {place}");
            return vec!["?".into()];
        };
        lines.as_array().unwrap().iter().map(|line| text(line).to_string()).collect()
    }
}

impl Program for Recorded {
    fn pages(&self, images: &[Arc<Img>], mode: u8) -> cv_core::Result<Vec<Vec<String>>> {
        Ok(images.iter().map(|image| self.find(image, &mode.to_string())).collect())
    }

    fn rows(&self, sheet: &Img, _: usize) -> cv_core::Result<Vec<String>> {
        Ok(self.find(sheet, "rows"))
    }
}

/// Everything read from a clip. CLIPVAULT_PARITY_OCR=1 reads it a second time with Tesseract itself.
fn whole_clip(input: &Value) -> Value {
    let (files, game) = (frames_of(&input[0]), text(&input[1]));
    let recorded = Reader::with(Recorded(input[2].as_object().unwrap().clone()));
    let mut same = same_clip(hud::collect_with(&recorded, &files, game, &NeverCancel).unwrap(), input);
    if std::env::var("CLIPVAULT_PARITY_OCR").is_ok_and(|v| v == "1") {
        same &= same_clip(hud::collect(&files, game, &NeverCancel).unwrap(), input);
    }
    same.into()
}

/// Only the likeness of a mark may differ, by a rounding error. A difference is named by
/// its frame and its kind, never by its content.
fn same_clip((samples, callouts): (Vec<Sample>, Counter<String>), input: &Value) -> bool {
    let expected = input[3].as_array().unwrap();
    let mut same = samples.len() == expected.len()
        && callouts.iter().map(|(label, count)| json!([label, count])).eq(input[4].as_array().unwrap().iter().cloned());
    for (i, (sample, expected)) in samples.iter().zip(expected).enumerate() {
        let (mut found, mut expected) = (sample.signals.clone(), expected.as_object().unwrap().clone());
        let near = |a: &Value, b: &Value| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-5;
        if let (Some(a), Some(b)) = (found.get("point_taken"), expected.get("point_taken"))
            && near(a, b)
        {
            found["point_taken"] = b.clone();
        }
        let said = expected.shift_remove("text").unwrap();
        let time = expected.shift_remove("time").unwrap();
        if said != json!(sample.text) || time != json!(sample.time) {
            eprintln!("    frame {i}: text or time");
            same = false;
        }
        let (one, other) = (json!(found).to_string(), json!(expected).to_string());
        if one != other {
            let keys: Vec<&String> = expected.keys().filter(|key| found.get(*key) != expected.get(*key)).collect();
            eprintln!("    frame {i}: {keys:?}, {} and {} signals", expected.len(), found.len());
            same = false;
        }
    }
    same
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
        "frame" => hash(&frame(input).px),
        "signals" => {
            let image = &frame(input);
            let health = player_events::fortnite_health(image);
            let (lines, rows) = (player_events::fortnite_feed(image), player_events::rivals_feed(image));
            json!([player_events::valorant(image), health, lines, rows])
        }
        "numbers" => {
            let image = &frame(input);
            let strips = [
                ([168, 205, 440, 255], pixelfont::Size::Large),
                ([1640, 284, 1912, 326], pixelfont::Size::Small),
                ([250, 252, 440, 300], pixelfont::Size::Large),
            ];
            strips.map(|(rect, size)| pixelfont::read(image, rect, size)).to_vec().into()
        }
        "position" => pixelfont::position(text(input)).into(),
        "letters" => player_events::letters(text(input)).into(),
        "context" => {
            let (image, read) = (frame(&input[0]), &reader(&input[2]));
            unsure(read.run(|| screen::observe(&image, text(&input[1]), read)).unwrap()).into()
        }
        "reader" => named(&frame(&input[0]), text(&input[1]), &input[2]),
        "observe" => {
            let (image, read) = (frame(&input[0]), &reader(&input[2]));
            let (lines, signals, label) = read.run(|| hud::observe(&image, text(&input[1]), read, true)).unwrap();
            json!([lines, unsure(signals), label.map(|label| hash(&label.px))])
        }
        "decide" => same_vote(games::decide(&leaning(number(&input[0]))), &input[1]).into(),
        "feature" => {
            let folder = tempfile::tempdir().unwrap();
            let rows = games::feature(&written(&folder, &input[0], &input[1])).unwrap();
            rows.concat().iter().zip(floats(&unpacked(&input[2]))).all(|(a, b)| (a - b).abs() < 1e-3).into()
        }
        "vote" => {
            let folder = tempfile::tempdir().unwrap();
            games::visual_vote(&written(&folder, &input[0], &input[1])).unwrap().into()
        }
        "distinct" => {
            let folder = tempfile::tempdir().unwrap();
            let files = written(&folder, &input[0], &input[1]);
            let kept = games::distinct_frames(&files);
            kept.iter().map(|path| files.iter().position(|other| other == path)).collect()
        }
        "collect" => collected(input),
        "table" => ocr::labels(text(&input[0]), number(&input[1]), number(&input[2])).into(),
        "map of" => minimap::match_map(&hud::load_frame(&clip(&input[0]).join(text(&input[1]))).unwrap()).into(),
        "layout of" => layout(&frames_of(&input[0]), input),
        "clip" => whole_clip(input),
        _ => panic!("no answer for {kind}"),
    }
}

#[test]
fn matches_python() {
    parity::check("cv-vision", answer);
}
