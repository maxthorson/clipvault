//! The film safe, a direct port of FilmSafe in VaultMark.swift. It is drawn on
//! the CPU at the exact pixel size, because the door needs even-odd fills,
//! a skew and erase blending. 68 x 68 pixels takes microseconds.
use crate::{motion::spring_at, theme::Theme};
use eframe::egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui};
use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Pose { pub turn: f32, pub open: f32 }

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let mut p = PathBuilder::new();
    push_rounded(&mut p, x, y, w, h, r);
    p.finish().unwrap()
}
fn push_rounded(p: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let k = r * 0.447_715; // distance from the corner to the control point
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + k, x + k, y, x + r, y);
    p.close();
}

pub fn draw(px: u32, pose: Pose, small: bool, ink: Color32, accent: Color32) -> ColorImage {
    let mut map = Pixmap::new(px, px).unwrap();
    let base = Transform::from_scale(px as f32 / 256.0, px as f32 / 256.0);
    let solid = |c: Color32| {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color_rgba8(c.r(), c.g(), c.b(), c.a());
        p
    };
    let (ink, accent) = (solid(ink), solid(accent));

    // Body, feet and the opening the door sits in.
    let (sx, sy, side) = if small { (16.0, 8.0, 224.0) } else { (24.0, 16.0, 208.0) };
    let (ox, oy, inner) = (sx + 20.0, sy + 20.0, side - 40.0);
    for x in if small { [48.0, 160.0] } else { [60.0, 156.0] } {
        let foot = if small { rounded(x, 224.0, 48.0, 30.0, 8.0) } else { rounded(x, 212.0, 40.0, 30.0, 8.0) };
        map.fill_path(&foot, &ink, FillRule::Winding, base, None);
    }
    let mut frame = PathBuilder::new();
    push_rounded(&mut frame, sx, sy, side, side, if small { 42.0 } else { 40.0 });
    push_rounded(&mut frame, ox, oy, inner, inner, 22.0);
    map.fill_path(&frame.finish().unwrap(), &ink, FillRule::EvenOdd, base, None);

    let (cx, cy) = (128.0, 120.0);
    if pose.open > 0.01 {
        let radius = 46.0 * (0.6 + 0.4 * pose.open);
        let mut play = PathBuilder::new();
        for (i, angle) in [0.0f32, 120.0, 240.0].iter().enumerate() {
            let a = angle.to_radians();
            let (x, y) = (124.0 + radius * a.cos(), cy + radius * a.sin());
            if i == 0 { play.move_to(x, y) } else { play.line_to(x, y) }
        }
        play.close();
        let play = play.finish().unwrap();
        map.fill_path(&play, &accent, FillRule::Winding, base, None);
        let round = Stroke { width: 16.0, line_join: LineJoin::Round, ..Default::default() };
        map.stroke_path(&play, &accent, &round, base, None);
    }

    // The door swings on its left edge, drawn as its own layer.
    let swing = Transform::from_translate(-ox, -cy)
        .post_concat(Transform::from_row(1.0 - 0.84 * pose.open, -0.14 * pose.open, 0.0, 1.0, 0.0, 0.0))
        .post_translate(ox, cy)
        .post_concat(base);
    let mut door = Pixmap::new(px, px).unwrap();
    let panel = rounded(ox - 0.8, oy - 0.8, inner + 1.6, inner + 1.6, 22.0);
    door.fill_path(&panel, &ink, FillRule::Winding, swing, None);
    let mut mask = Mask::new(px, px).unwrap();
    mask.fill_path(&panel, FillRule::Winding, true, swing);
    let mut erase = solid(Color32::BLACK);
    erase.blend_mode = BlendMode::DestinationOut;
    let pitch = if small { 84.0 } else { 56.0 };
    let roll = (pose.turn / 120.0 * pitch) % pitch;
    for column in -1..=4 {
        let x = if small { 64.0 } else { 56.0 } + pitch * column as f32 - roll;
        for y in if small { [34.0, 178.0] } else { [38.0, 180.0] } {
            let hole = if small { rounded(x, y, 44.0, 28.0, 7.0) } else { rounded(x, y, 32.0, 22.0, 6.0) };
            door.fill_path(&hole, &erase, FillRule::Winding, swing, Some(&mask));
        }
    }
    let hole = PathBuilder::from_circle(cx, cy, if small { 50.0 } else { 51.0 }).unwrap();
    door.fill_path(&hole, &erase, FillRule::Winding, swing, Some(&mask));

    let mut handle = PathBuilder::new();
    let reach = if small { 27.0 } else { 29.0 };
    for arm in 0..3 {
        let a = (arm as f32 * 120.0 - 90.0 + pose.turn).to_radians();
        handle.move_to(cx, 122.0);
        handle.line_to(cx + reach * a.cos(), 122.0 + reach * a.sin());
    }
    let arms = Stroke { width: if small { 28.0 } else { 21.0 }, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    door.stroke_path(&handle.finish().unwrap(), &accent, &arms, swing, Some(&mask));
    map.draw_pixmap(0, 0, door.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

    ColorImage::from_rgba_premultiplied([px as usize; 2], map.data())
}

/// `gamecontroller.fill`, for the notification area while a game runs.
pub fn controller(px: u32, color: Color32) -> ColorImage {
    let mut map = Pixmap::new(px, px).unwrap();
    let base = Transform::from_scale(px as f32 / 256.0, px as f32 / 256.0);
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color_rgba8(color.r(), color.g(), color.b(), color.a());
    map.fill_path(&rounded(12.0, 60.0, 232.0, 136.0, 62.0), &paint, FillRule::Winding, base, None);
    paint.blend_mode = BlendMode::DestinationOut;
    for hole in [rounded(48.0, 116.0, 68.0, 24.0, 6.0), rounded(70.0, 94.0, 24.0, 68.0, 6.0)] {
        map.fill_path(&hole, &paint, FillRule::Winding, base, None);
    }
    for (x, y) in [(158.0, 146.0), (194.0, 110.0)] {
        map.fill_path(&PathBuilder::from_circle(x, y, 16.0).unwrap(), &paint, FillRule::Winding, base, None);
    }
    ColorImage::from_rgba_premultiplied([px as usize; 2], map.data())
}

/// One third of a turn, then a short rest, like a lock clicking round.
pub fn clicks(time: f64) -> Pose {
    let step = ((time / 1.4).fract() / 0.6).min(1.0) as f32;
    Pose { turn: 120.0 * step * step * (3.0 - 2.0 * step), open: 0.0 }
}

pub const UNLOCK_SECONDS: f32 = 2.8;

/// Unlocks, shows play, then locks. The same keyframes as the Swift version.
pub fn unlock(t: f32) -> Pose {
    let turn = if t < 2.0 { 240.0 * spring_at(t, 0.8) } else { 240.0 * (1.0 - spring_at(t - 2.0, 0.7)) };
    let open = if t < 0.8 { 0.0 } else if t < 1.8 { spring_at(t - 0.8, 0.5) } else { 1.0 - spring_at(t - 1.8, 0.4) };
    if t >= UNLOCK_SECONDS { Pose::default() } else { Pose { turn, open } }
}

/// The logo in the sidebar. It unlocks once when it appears and after each
/// scan, and its dial clicks round while a scan runs.
#[derive(Default)]
pub struct Logo { texture: Option<(TextureHandle, (u32, Pose, Color32, Color32))>, unlocked_at: Option<f64>, working: bool }

impl Logo {
    /// Still, for rendered tests.
    pub fn at_rest() -> Self { Self { unlocked_at: Some(f64::NEG_INFINITY), ..Self::default() } }

    pub fn show(&mut self, ui: &Ui, rect: Rect, working: bool) {
        let (t, now) = (Theme::of(ui.ctx()), ui.input(|i| i.time));
        if std::mem::replace(&mut self.working, working) && !working { self.unlocked_at = Some(now) }
        let since = (now - *self.unlocked_at.get_or_insert(now)) as f32;
        let pose = if t.reduce_motion { Pose::default() }
            else if working { ui.ctx().request_repaint_after_secs(1.0 / 30.0); clicks(now) }
            else if since < UNLOCK_SECONDS { ui.ctx().request_repaint(); unlock(since) }
            else { Pose::default() };
        let px = (rect.width() * ui.ctx().pixels_per_point()).round() as u32;
        let key = (px, pose, t.ink(), t.accent());
        if self.texture.as_ref().is_none_or(|(_, drawn)| *drawn != key) {
            let image = draw(px, pose, rect.width() < 32.0, key.2, key.3);
            match &mut self.texture {
                Some((texture, drawn)) => { texture.set(image, TextureOptions::LINEAR); *drawn = key }
                None => self.texture = Some((ui.ctx().load_texture("logo", image, TextureOptions::LINEAR), key)),
            }
        }
        if let Some((texture, _)) = &self.texture { ui.painter().image(texture.id(), rect, crate::icons::unit(), Color32::WHITE); }
    }
}
