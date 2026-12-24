//! Icons, named after the SF Symbols the Mac app uses. Most come from
//! Phosphor. A few have no close match there and are drawn here.
use crate::theme::{BOLD, FILL, REGULAR, Theme};
use eframe::egui::{self, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, epaint::TextShape, pos2, vec2};
use egui_phosphor::regular as ph;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Glyph(&'static str, &'static str),
    /// `scope`: a circle crossed by four ticks.
    Scope,
    /// `rectangle.3.group`: two small boxes beside a tall one.
    Group,
    /// `dpad.fill`
    Dpad,
    /// `rectangle.stack`: a box with two edges behind it.
    Stack,
    /// `xmark.octagon.fill`
    Octagon,
    /// `arrow.uturn.backward.circle`
    Reused,
    /// `play.rectangle`
    PlayBox,
    /// `target`
    Target,
    /// `star.slash`
    StarSlash,
}
use Icon::Glyph;

macro_rules! icons { ($($(#[$doc:meta])* $name:ident = $family:ident $glyph:ident;)*) => { $($(#[$doc])* pub const $name: Icon = Glyph(ph::$glyph, $family);)* } }
icons! {
    SEARCH = REGULAR MAGNIFYING_GLASS;
    ACTIVITY = REGULAR CLIPBOARD_TEXT;
    SETTINGS = REGULAR GEAR_SIX;
    LOGS = REGULAR FILE_TEXT;
    PLUS = BOLD PLUS;
    BACK = BOLD CARET_LEFT;
    FORWARD = BOLD CARET_RIGHT;
    DOWN = BOLD CARET_DOWN;
    SIDEBAR = REGULAR SIDEBAR_SIMPLE;
    REFRESH = REGULAR ARROW_CLOCKWISE;
    SCAN = BOLD ARROWS_CLOCKWISE;
    CHECK = BOLD CHECK;
    CHECK_CIRCLE = FILL CHECK_CIRCLE;
    STOP = FILL STOP;
    PLAY = FILL PLAY;
    PAUSE = FILL PAUSE;
    FILM = REGULAR FILM_STRIP;
    CLOSE = BOLD X;
    CLEAR = FILL X_CIRCLE;
    STAR = REGULAR STAR;
    STAR_FILL = FILL STAR;
    ADD_TO_FOLDER = REGULAR FOLDER_PLUS;
    FOLDER = REGULAR FOLDER;
    EDIT = REGULAR PENCIL_SIMPLE;
    PALETTE = REGULAR PALETTE;
    TRASH = REGULAR TRASH;
    COPY = REGULAR COPY;
    EXPORT = REGULAR EXPORT;
    WAVEFORM = BOLD WAVEFORM;
    SEARCH_TEXT = REGULAR LIST_MAGNIFYING_GLASS;
    NOTHING_FOUND = REGULAR SELECTION_SLASH;
    WARNING = FILL WARNING;
    ERROR = FILL X_CIRCLE;
    INFO = REGULAR INFO;
    CLOCK = REGULAR CLOCK;
    TRAY = REGULAR TRAY;
    STOPPED = REGULAR STOP_CIRCLE;
    WORKING = BOLD CIRCLE_DASHED;
    SKIPPED = REGULAR MINUS_CIRCLE;
    PENDING = REGULAR CIRCLE;
    ONE = REGULAR NUMBER_CIRCLE_ONE;
    TWO = REGULAR NUMBER_CIRCLE_TWO;
    DOWNLOAD = REGULAR ARROW_CIRCLE_DOWN;
    MEMORY = REGULAR MEMORY;
    MEMORY_FILL = FILL MEMORY;
    SPEAKER = REGULAR SPEAKER_HIGH;
    MUTED = REGULAR SPEAKER_SLASH;
    SPEAKER_FILL = FILL SPEAKER_HIGH;
    MUTED_FILL = FILL SPEAKER_SLASH;
    PREVIOUS = FILL SKIP_BACK;
    NEXT = FILL SKIP_FORWARD;
    FULL_SCREEN = BOLD ARROWS_OUT_SIMPLE;
    LEAVE_FULL_SCREEN = BOLD ARROWS_IN_SIMPLE;
    CAPTIONS = REGULAR CHAT_TEXT;
}

/// The 32 icons a folder can have, in the editor's order. The names are SF
/// Symbols, because the engine stores them and both apps read them.
pub const FOLDER_ICONS: [(&str, Icon); 32] = [
    ("folder", Glyph(ph::FOLDER, FILL)), ("star", STAR_FILL), ("heart", Glyph(ph::HEART, FILL)), ("trophy", Glyph(ph::TROPHY, FILL)),
    ("medal", Glyph(ph::MEDAL, FILL)), ("crown", Glyph(ph::CROWN, FILL)), ("flag.checkered", Glyph(ph::FLAG_CHECKERED, FILL)), ("target", Icon::Target),
    ("scope", Icon::Scope), ("bolt", Glyph(ph::LIGHTNING, FILL)), ("flame", Glyph(ph::FIRE, FILL)), ("shield", Glyph(ph::SHIELD, FILL)),
    ("figure.fall", Glyph(ph::PERSON_SIMPLE_THROW, BOLD)), ("airplane", Glyph(ph::AIRPLANE, FILL)), ("car.side", Glyph(ph::CAR_PROFILE, FILL)), ("steeringwheel", Glyph(ph::STEERING_WHEEL, FILL)),
    ("gamecontroller", Glyph(ph::GAME_CONTROLLER, FILL)), ("dpad", Icon::Dpad), ("cube", Glyph(ph::CUBE, FILL)), ("hammer", Glyph(ph::HAMMER, FILL)),
    ("map", Glyph(ph::MAP_TRIFOLD, FILL)), ("mountain.2", Glyph(ph::MOUNTAINS, FILL)), ("moon.stars", Glyph(ph::MOON_STARS, FILL)), ("sun.max", Glyph(ph::SUN, FILL)),
    ("person.2", Glyph(ph::USERS, FILL)), ("person.3", Glyph(ph::USERS_THREE, FILL)), ("face.smiling", Glyph(ph::SMILEY, FILL)), ("bubble.left", Glyph(ph::CHAT, FILL)),
    ("music.note", Glyph(ph::MUSIC_NOTE, FILL)), ("film", Glyph(ph::FILM_STRIP, FILL)), ("camera", Glyph(ph::CAMERA, FILL)), ("bookmark", Glyph(ph::BOOKMARK_SIMPLE, FILL)),
];

/// An icon from a newer engine may not exist here. It becomes a plain folder.
pub fn folder(name: &str) -> Icon {
    FOLDER_ICONS.iter().find(|(n, _)| *n == name).map_or(FOLDER_ICONS[0].1, |i| i.1)
}

impl Icon {
    /// Draws the icon centred on `center`. `size` is the type size it sits next to.
    pub fn paint(self, p: &Painter, center: Pos2, size: f32, color: Color32) { self.paint_turned(p, center, size, color, 0.0) }

    pub fn paint_turned(self, p: &Painter, center: Pos2, size: f32, color: Color32, angle: f32) {
        let u = size / 16.0;
        let stroke = Stroke::new(1.35 * u, color);
        let bar = |a: Pos2, b: Pos2| Shape::line_segment([a, b], stroke);
        let at = |x: f32, y: f32| center + vec2(x, y) * u;
        let rect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), vec2(w, h) * u);
        match self {
            Glyph(glyph, family) => {
                let g = p.layout_no_wrap(glyph.to_owned(), FontId::new(size, FontFamily::Name(family.into())), color);
                // Centre the drawn glyph, not its line box.
                let offset = g.mesh_bounds.center().to_vec2();
                let shape = TextShape::new(center - offset, g, color);
                p.add(if angle == 0.0 { shape } else { shape.with_angle_and_anchor(angle, egui::Align2::CENTER_CENTER) });
            }
            Icon::Scope => {
                p.circle_stroke(center, 5.6 * u, stroke);
                for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] { p.add(bar(at(3.0 * x, 3.0 * y), at(8.0 * x, 8.0 * y))); }
            }
            Icon::Group => {
                for r in [rect(-8.0, -5.6, 8.6, 5.0), rect(-6.6, 1.2, 7.2, 4.6), rect(2.8, -5.6, 5.4, 11.4)] {
                    p.rect_stroke(r, 1.3 * u, stroke, StrokeKind::Inside);
                }
            }
            Icon::Dpad => {
                for (x, y, w, h) in [(-2.4, -7.5, 4.8, 5.6), (-2.4, 1.9, 4.8, 5.6), (-7.5, -2.4, 5.6, 4.8), (1.9, -2.4, 5.6, 4.8)] {
                    p.rect_filled(rect(x, y, w, h), 1.4 * u, color);
                }
            }
            Icon::Octagon => {
                Glyph(ph::OCTAGON, FILL).paint(p, center, size, color);
                let cut = Stroke::new(1.6 * u, Theme::of(p.ctx()).raised());
                for (a, b) in [(-1.0, -1.0), (-1.0, 1.0)] { p.line_segment([at(2.3 * a, 2.3 * b), at(-2.3 * a, -2.3 * b)], cut); }
            }
            Icon::PlayBox => {
                p.rect_stroke(rect(-8.6, -6.6, 17.2, 13.2), 1.8 * u, Stroke::new(1.1 * u, color), StrokeKind::Inside);
                Glyph(ph::PLAY, FILL).paint(p, center, size * 0.5, color);
            }
            Icon::Target => {
                for r in [7.0, 4.3] { p.circle_stroke(center, r * u, stroke); }
                p.circle_filled(center, 1.9 * u, color);
            }
            Icon::StarSlash => {
                STAR.paint(p, center, size, color);
                p.add(bar(at(-6.2, -6.2), at(6.2, 6.2)));
            }
            Icon::Reused => {
                p.circle_stroke(center, 6.0 * u, Stroke::new(1.1 * u, color));
                Glyph(ph::ARROW_U_UP_LEFT, BOLD).paint(p, center, size * 0.52, color);
            }
            Icon::Stack => {
                p.rect_stroke(rect(-7.6, -3.2, 15.2, 11.0), 2.0 * u, stroke, StrokeKind::Inside);
                let thin = Stroke::new(1.2 * u, color);
                p.line_segment([at(-6.0, -5.4), at(6.0, -5.4)], thin);
                p.line_segment([at(-4.6, -7.8), at(4.6, -7.8)], thin);
            }
        }
    }
}

/// Keeps a 0 to 1 unit rectangle handy for painting whole textures.
pub fn unit() -> Rect { Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_folder_icons_become_a_folder() {
        assert_eq!(folder("not.a.symbol"), FOLDER_ICONS[0].1);
        assert_eq!(folder("scope"), Icon::Scope);
        let mut names: Vec<_> = FOLDER_ICONS.iter().map(|i| i.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 32);
    }
}
