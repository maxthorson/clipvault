//! `minimap.py`: names the map from the shapes in the minimap.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use cv_core::pytext::Counter;

use crate::pillow::{Img, crop, to_l};
use crate::{npz, sift};

struct Reference {
    map: String,
    points: Vec<[f32; 2]>,
    descriptors: Vec<u8>,
}

static REFERENCES: LazyLock<Vec<Reference>> = LazyLock::new(|| {
    let file = npz::read(include_bytes!("../../../../src/clipvault/minimap_features.npz")).expect("shipped file");
    file.iter()
        .filter(|a| !a.name.ends_with("_desc"))
        .map(|a| Reference {
            map: a.name.split('_').next().unwrap().to_string(),
            points: a.floats().as_chunks().0.to_vec(),
            descriptors: npz::find(&file, &format!("{}_desc", a.name)).expect("shipped file").bytes().to_vec(),
        })
        .collect()
});

/// The map in a 1920 by 1080 frame, or "" without clear evidence.
pub fn match_map(frame: &Img) -> String {
    match_gray(&to_l(&crop(frame, 0, 28, 372, 370)))
}

/// `match_map` for the cropped, gray minimap.
pub fn match_gray(gray: &Img) -> String {
    let (keys, descriptors) = sift::detect(&gray.px, gray.w, gray.h);
    if descriptors.len() < 12 {
        return String::new();
    }
    let mut scores: Counter<&str> = Counter::new();
    for reference in REFERENCES.iter() {
        // Reject ambiguous patches and require one consistent rotation and scale.
        let pairs = sift::ratio_pairs(&reference.descriptors, &descriptors);
        if pairs.len() < 12 {
            continue;
        }
        let from: Vec<_> = pairs.iter().map(|(r, _)| reference.points[*r]).collect();
        let to: Vec<_> = pairs.iter().map(|(_, q)| [keys[*q].x, keys[*q].y]).collect();
        let Some((scale, inside)) = sift::affine_partial(&from, &to) else { continue };
        let hits: Vec<_> = to.iter().zip(&inside).filter(|(_, inside)| **inside).map(|(p, _)| *p).collect();
        if !(scale > 0.35 && scale < 2.0) || hits.len() < 12 || spread(&hits, 0).min(spread(&hits, 1)) < 14.0 {
            continue;
        }
        let cells: BTreeSet<_> = hits.iter().map(|p| ((p[0] / 7.0) as i32, (p[1] / 7.0) as i32)).collect();
        scores.set(&reference.map, scores.get(reference.map.as_str()).max(cells.len() as i64));
    }
    match scores.most_common()[..] {
        [(map, first), (_, second), ..] if first >= 12 && first >= 2 * second => map.to_string(),
        [(map, first)] if first >= 12 => map.to_string(),
        _ => String::new(),
    }
}

/// Standard deviation of one coordinate.
fn spread(points: &[[f32; 2]], axis: usize) -> f64 {
    let n = points.len() as f64;
    let mean = points.iter().map(|p| p[axis] as f64).sum::<f64>() / n;
    (points.iter().map(|p| (p[axis] as f64 - mean).powi(2)).sum::<f64>() / n).sqrt()
}
