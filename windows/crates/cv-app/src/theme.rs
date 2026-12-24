//! Colours, type and appearance settings, copied from DesignSystem.swift,
//! EventStyle.swift and Folders.swift. Views read them with [`Theme::of`].
use eframe::egui::{
    self, Align, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Id,
    TextFormat, epaint::text::VariationCoords,
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Accent { #[default] Mint, Blue, Violet, Coral, Amber }

impl Accent {
    pub const ALL: [Self; 5] = [Self::Mint, Self::Blue, Self::Violet, Self::Coral, Self::Amber];
    pub fn name(self) -> &'static str {
        match self { Self::Mint => "Mint", Self::Blue => "Blue", Self::Violet => "Violet", Self::Coral => "Coral", Self::Amber => "Amber" }
    }
    /// The word saved in settings, the same one the Mac app stores.
    pub fn id(self) -> String { self.name().to_lowercase() }
    pub fn from_id(id: &str) -> Option<Self> { Self::ALL.into_iter().find(|a| a.id() == id) }
    pub fn color(self) -> Color32 {
        let (r, g, b) = match self {
            Self::Mint => (0.20, 0.78, 0.62),
            Self::Blue => (0.25, 0.55, 0.96),
            Self::Violet => (0.55, 0.40, 0.94),
            Self::Coral => (0.94, 0.38, 0.32),
            Self::Amber => (0.94, 0.64, 0.16),
        };
        rgb(r, g, b)
    }
}

fn rgb(r: f32, g: f32, b: f32) -> Color32 {
    let c = |v: f32| (v * 255.0).round() as u8;
    Color32::from_rgb(c(r), c(g), c(b))
}
pub fn hex(v: u32) -> Color32 { Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) }
pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// SwiftUI's `.brightness`: adds the same amount to every channel.
pub fn lighten(c: Color32, by: f32) -> Color32 {
    let f = |v: u8| (v as f32 + by * 255.0).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Accent,
    /// The system asks for less movement. Colour changes stay.
    pub reduce_motion: bool,
    /// The system uses a contrast theme, so controls get an outline.
    pub contrast: bool,
}

impl Default for Theme {
    fn default() -> Self { Self { dark: true, accent: Accent::Mint, reduce_motion: false, contrast: false } }
}

impl Theme {
    /// The theme of the frame being drawn. [`apply`] sets it.
    pub fn of(ctx: &Context) -> Self { ctx.data(|d| d.get_temp(Id::unique("theme"))).unwrap_or_default() }

    pub fn pick(self, light: u32, dark: u32) -> Color32 { hex(if self.dark { dark } else { light }) }
    pub fn page(self) -> Color32 { if self.dark { rgb(0.055, 0.071, 0.067) } else { rgb(0.945, 0.957, 0.949) } }
    pub fn raised(self) -> Color32 { if self.dark { rgb(0.090, 0.114, 0.106) } else { Color32::WHITE } }
    /// Fills for text fields and panels, AppKit's `controlBackgroundColor`.
    pub fn control(self) -> Color32 { self.pick(0xFFFFFF, 0x1E1E1E) }
    pub fn menu(self) -> Color32 { self.pick(0xFFFFFF, 0x232A28) }
    /// Opaque on purpose. Overlapping shapes in the mark must not show through.
    pub fn ink(self) -> Color32 { if self.dark { rgb(0.914, 0.937, 0.925) } else { rgb(0.055, 0.071, 0.067) } }
    fn base(self) -> Color32 { if self.dark { Color32::WHITE } else { Color32::BLACK } }
    /// SwiftUI's `.primary.opacity(a)`. The label colour is itself 85% opaque.
    pub fn primary(self, a: f32) -> Color32 { alpha(self.base(), 0.85 * a) }
    pub fn text(self) -> Color32 { self.primary(1.0) }
    pub fn secondary(self) -> Color32 { alpha(self.base(), if self.contrast { 0.75 } else if self.dark { 0.55 } else { 0.5 }) }
    pub fn tertiary(self) -> Color32 { alpha(self.base(), 0.25) }
    pub fn hairline(self) -> Color32 { self.primary(if self.contrast { 0.5 } else { 0.10 }) }
    pub fn subtle(self) -> Color32 { self.primary(0.045) }
    pub fn accent(self) -> Color32 { self.accent.color() }
    pub fn on_accent(self) -> Color32 { alpha(Color32::BLACK, 0.85) }
    pub fn danger(self) -> Color32 { self.pick(0xCF3546, 0xD9505A) }
    pub fn warning(self) -> Color32 { self.pick(0xB9770A, 0xF0A329) }
    /// The star on a favourite clip.
    pub const GOLD: Color32 = Color32::from_rgb(255, 199, 61);

    /// A folder's saved colour. An empty or unknown one follows the accent.
    pub fn folder(self, id: &str) -> Color32 {
        match id {
            "pink" => self.pick(0xD13F86, 0xEF75AE),
            "sky" => self.pick(0x1583AD, 0x5CC3EA),
            "lime" => self.pick(0x5B8A12, 0xA5D143),
            "slate" => self.pick(0x5C6B78, 0x9AA9B5),
            "mint" => self.pick(0x129272, 0x33C79E),
            "amber" => self.pick(0xB9770A, 0xF0A329),
            _ => Accent::from_id(id).unwrap_or(self.accent).color(),
        }
    }
}

/// Folder colours in the order the editor and the menu show them.
pub const FOLDER_COLORS: [(&str, &str); 10] = [
    ("", "Accent"), ("mint", "Mint"), ("lime", "Lime"), ("amber", "Amber"), ("coral", "Coral"),
    ("pink", "Pink"), ("violet", "Violet"), ("blue", "Blue"), ("sky", "Sky"), ("slate", "Slate"),
];

/// Text roles. Sizes are Apple's macOS text styles.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Type { pub size: f32, pub weight: f32 }
impl Type {
    pub const fn weight(self, weight: f32) -> Self { Self { weight, ..self } }
    /// The line height the Mac's text styles have at this size.
    pub fn line_height(self) -> f32 { if self.size == 10.0 { 13.0 } else { (self.size * 1.193).ceil() } }
}
pub const CAPTION: Type = Type { size: 10.0, weight: 400.0 };
pub const SECTION: Type = Type { size: 11.0, weight: 600.0 };
pub const CALLOUT: Type = Type { size: 12.0, weight: 400.0 };
pub const CALLOUT_MEDIUM: Type = Type { size: 12.0, weight: 500.0 };
pub const BODY: Type = Type { size: 13.0, weight: 400.0 };
pub const BODY_MEDIUM: Type = Type { size: 13.0, weight: 500.0 };
pub const HEADLINE: Type = Type { size: 13.0, weight: 700.0 };
pub const TITLE3: Type = Type { size: 15.0, weight: 400.0 };

/// Sizes for [`crate::ink::wide`], the expanded headings.
pub mod heading {
    pub const LARGE: f32 = 26.0;
    pub const TITLE: f32 = 22.0;
    pub const TITLE2: f32 = 17.0;
    pub const TITLE3: f32 = 15.0;
}

pub const REGULAR: &str = "ph";
pub const BOLD: &str = "ph-bold";
pub const FILL: &str = "ph-fill";
/// Mona Sans, for headings. Its licence is in assets/OFL.txt.
pub const WIDE: &str = "mona";

/// Inter's letters are 3.2% taller than SF's at the same size.
const INTER_TO_SF: f32 = 0.968;

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8], tweak: FontTweak| {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).tweak(tweak).into());
    };
    let inter = FontTweak { scale: INTER_TO_SF, hinting: Some(cfg!(windows)), ..Default::default() };
    add("inter", damascene_fonts_inter::INTER_VARIABLE, inter);
    add(WIDE, include_bytes!("../assets/MonaSans.ttf"), FontTweak { hinting: Some(false), ..Default::default() });
    let icon = FontTweak { hinting: Some(false), ..Default::default() };
    add(REGULAR, egui_phosphor::Variant::Regular.font_bytes(), icon.clone());
    add(BOLD, egui_phosphor::Variant::Bold.font_bytes(), icon.clone());
    add(FILL, egui_phosphor::Variant::Fill.font_bytes(), icon);
    // Game chat and file names can hold any script. Windows already has the
    // fonts for them, so they are read from there instead of being shipped.
    let mut text = vec!["inter".to_owned()];
    for (name, path) in system_fallbacks() {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), FontData::from_owned(bytes).into());
            text.push(name.into());
        }
    }
    text.push(REGULAR.into());
    // SF Mono's place: the first of these that this computer has.
    let mono = MONO.iter().find_map(|path| std::fs::read(path).ok()).map(|bytes| {
        fonts.font_data.insert("mono".into(), FontData::from_owned(bytes).into());
        "mono".to_owned()
    });
    fonts.families.insert(FontFamily::Monospace, mono.into_iter().chain(text.clone()).collect());
    fonts.families.insert(FontFamily::Proportional, text.clone());
    let wide = std::iter::once(WIDE.to_owned()).chain(text).collect();
    fonts.families.insert(FontFamily::Name(WIDE.into()), wide);
    for name in [REGULAR, BOLD, FILL] {
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into(), "inter".into()]);
    }
    ctx.set_fonts(fonts);
}

const MONO: [&str; 4] = [r"C:\Windows\Fonts\CascadiaMono.ttf", r"C:\Windows\Fonts\consola.ttf", "/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Menlo.ttc"];

fn system_fallbacks() -> Vec<(&'static str, &'static str)> {
    if !cfg!(windows) { return vec![] }
    vec![
        ("yahei", r"C:\Windows\Fonts\msyh.ttc"), ("yugothic", r"C:\Windows\Fonts\YuGothR.ttc"),
        ("malgun", r"C:\Windows\Fonts\malgun.ttf"), ("segoe", r"C:\Windows\Fonts\segoeui.ttf"),
        ("symbols", r"C:\Windows\Fonts\seguisym.ttf"),
    ]
}

/// SF spaces small and heavy text wider than Inter does. Fitted to widths
/// measured with AppKit.
fn tracking(t: Type) -> f32 { 0.0266 - 0.0055 * (t.size - 10.0) + 0.000_053 * (t.weight - 400.0) }

pub fn format(t: Type, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(t.size, FontFamily::Proportional),
        extra_letter_spacing: t.size * tracking(t),
        color,
        coords: VariationCoords::new([(*b"wght", t.weight), (*b"opsz", 14.0)]),
        valign: Align::BOTTOM,
        ..Default::default()
    }
}

/// Letters of one width, for paths, model names and raw output.
pub fn mono(t: Type, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(t.size, FontFamily::Monospace),
        color,
        coords: VariationCoords::new([(*b"wght", t.weight)]),
        valign: Align::BOTTOM,
        ..Default::default()
    }
}

/// Makes `theme` the one every view reads, and styles egui's own widgets.
pub fn apply(ctx: &Context, theme: Theme) {
    use egui::{CornerRadius, Shadow, Stroke};
    ctx.data_mut(|d| d.insert_temp(Id::unique("theme"), theme));
    ctx.set_theme(if theme.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = theme.page();
        v.window_fill = theme.menu();
        v.window_stroke = Stroke::new(1.0, theme.hairline());
        v.menu_corner_radius = CornerRadius::same(10);
        v.popup_shadow = Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(if theme.dark { 110 } else { 50 }) };
        v.override_text_color = Some(theme.text());
        v.selection.bg_fill = alpha(theme.accent(), 0.35);
        v.selection.stroke = Stroke::new(1.5, theme.accent());
        v.text_cursor.stroke = Stroke::new(1.5, theme.accent());
        v.weak_text_color = Some(theme.secondary());
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(6);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
            w.bg_fill = theme.primary(0.25);
        }
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.hovered.weak_bg_fill = theme.primary(0.10);
        v.widgets.active.weak_bg_fill = theme.primary(0.16);
        s.animation_time = if theme.reduce_motion { 0.0 } else { 0.12 };
        s.spacing.menu_margin = egui::Margin::same(5);
        s.spacing.item_spacing = egui::vec2(8.0, 0.0);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.fade.strength = 0.0;
        s.spacing.scroll.foreground_color = false;
        s.text_styles = [
            (egui::TextStyle::Body, 13.0), (egui::TextStyle::Button, 13.0), (egui::TextStyle::Small, 10.0),
            (egui::TextStyle::Monospace, 12.0), (egui::TextStyle::Heading, 17.0),
        ].map(|(k, size)| (k, FontId::proportional(size))).into();
    });
}
