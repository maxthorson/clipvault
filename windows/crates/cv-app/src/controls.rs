//! Every control the app uses: Buttons.swift and DesignSystem.swift, plus the
//! menus, sheets, alerts, toggles and sliders macOS draws for the Mac app.
//!
//! `show` places a control in egui's own layout. `at` puts it in a rectangle
//! that the caller worked out. Both give a spoken name and a focus ring.
use crate::{
    icons::{self, Icon}, ink::{self, Side, galley, line, outline, pressable, state, width}, motion::{self, PRESS, spring, travel},
    records::{EventStyle, Moment}, theme::{self, Theme, Type, alpha, lighten},
};
use eframe::egui::{
    self, Color32, Context, CornerRadius, Frame, Id, InnerResponse, Key, Margin, Modal, Painter, Popup, Rect, Response, Role, Sense, Shape,
    Stroke, TextEdit, Ui, Vec2, WidgetInfo, emath::TSTransform, epaint::RectShape, pos2, vec2,
};

// ---- Buttons ---------------------------------------------------------------

/// Primary is the same solid accent as Scan, so there is one look for "do the
/// main thing" and one for everything else.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Primary, Secondary, Quiet, Danger }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size { Small, Regular, Large }

impl Size {
    pub fn height(self) -> f32 { match self { Self::Small => 26.0, Self::Regular => 32.0, Self::Large => 38.0 } }
    fn radius(self) -> f32 { match self { Self::Small => 7.0, Self::Regular => 9.0, Self::Large => 10.0 } }
    fn pad(self) -> f32 { match self { Self::Small => 10.0, Self::Regular => 13.0, Self::Large => 16.0 } }
    pub fn text(self) -> Type { match self { Self::Small => theme::CALLOUT_MEDIUM, Self::Regular => theme::BODY_MEDIUM, Self::Large => theme::HEADLINE } }
}

#[derive(Clone, Copy)]
pub struct Button<'a> { text: &'a str, name: &'a str, icon: Option<Icon>, kind: Kind, size: Size, enabled: bool, fills: bool, struck: bool, tint: Option<Color32>, help: &'a str }

impl<'a> Button<'a> {
    pub fn new(text: &'a str, kind: Kind) -> Self {
        Self { text, name: text, icon: None, kind, size: Size::Regular, enabled: true, fills: false, struck: false, tint: None, help: "" }
    }
    pub fn icon(self, icon: Icon) -> Self { Self { icon: Some(icon), ..self } }
    pub fn size(self, size: Size) -> Self { Self { size, ..self } }
    pub fn enabled(self, enabled: bool) -> Self { Self { enabled, ..self } }
    /// The icon in a colour of its own.
    pub fn tint(self, color: Color32) -> Self { Self { tint: Some(color), ..self } }
    /// A line through the text.
    pub fn struck(self, struck: bool) -> Self { Self { struck, ..self } }
    /// As wide as the space it is in.
    pub fn fills(self) -> Self { Self { fills: true, ..self } }
    pub fn help(self, help: &'a str) -> Self { Self { help, ..self } }
    /// What a screen reader says, when the text alone is not enough.
    pub fn name(self, name: &'a str) -> Self { Self { name, ..self } }

    pub fn width(&self, p: &Painter) -> f32 {
        self.size.pad() * 2.0 + width(p, self.text, self.size.text()) + if self.icon.is_some() { 21.0 } else { 0.0 }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let w = if self.fills { ui.available_width() } else { self.width(ui.painter()) };
        let (rect, r) = ui.allocate_exact_size(vec2(w, self.size.height()), if self.enabled { Sense::click() } else { Sense::hover() });
        self.draw(ui, rect, r)
    }
    pub fn at(self, ui: &mut Ui, rect: Rect) -> Response {
        let id = ui.scope_id().with(("button", self.name));
        let r = ui.interact(rect, id, if self.enabled { Sense::click() } else { Sense::hover() });
        self.draw(ui, rect, r)
    }

    fn draw(self, ui: &mut Ui, rect: Rect, r: Response) -> Response {
        let (t, on) = (Theme::of(ui.ctx()), self.enabled);
        let r = state(r, Role::Button, self.name, None, on);
        let hover = spring(ui.ctx(), r.id.with("hover"), (r.hovered() && on) as u8 as f32, PRESS);
        pressable(ui, &r, 0.97, |ui, down| {
            let radius = self.size.radius();
            let dim = |c: Color32| if on { c.gamma_multiply(1.0 - 0.1 * down) } else { c.gamma_multiply(0.45) };
            let fill = match self.kind {
                Kind::Primary if on => lighten(t.accent(), 0.05 * hover - 0.08 * down),
                Kind::Primary => dim(t.primary(0.08)),
                Kind::Secondary => dim(t.primary(0.08 + 0.05 * hover)),
                Kind::Quiet => dim(t.primary(0.08 * hover)),
                Kind::Danger => dim(alpha(t.danger(), 0.17 + 0.09 * hover)),
            };
            let color = if self.kind == Kind::Primary && on { t.on_accent() } else { dim(t.text()) };
            let p = ui.painter();
            p.rect_filled(rect, radius, fill);
            if t.contrast { outline(p, rect, radius, t.primary(0.6)) }
            let mut x = rect.center().x - (self.width(p) - 2.0 * self.size.pad()) / 2.0;
            if let Some(icon) = self.icon {
                icon.paint(p, pos2(x + 7.0, rect.center().y), self.size.text().size + 1.0, self.tint.map_or(color, dim));
                x += 21.0;
            }
            let text = line(p, Side::Left, x, rect.center().y, f32::INFINITY, self.text, self.size.text(), color);
            if self.struck { p.hline(text.x_range(), rect.center().y + 0.5, Stroke::new(1.0, color)); }
        });
        if self.help.is_empty() { r } else { ink::help(r, self.help) }
    }
}

/// A square button holding one symbol.
#[derive(Clone, Copy)]
pub struct IconButton<'a> { icon: Icon, name: &'a str, help: &'a str, size: f32, enabled: bool, color: Option<Color32> }

impl<'a> IconButton<'a> {
    pub const SIDE: f32 = 26.0;
    pub fn new(icon: Icon, name: &'a str) -> Self { Self { icon, name, help: name, size: 15.0, enabled: true, color: None } }
    pub fn size(self, size: f32) -> Self { Self { size, ..self } }
    pub fn enabled(self, enabled: bool) -> Self { Self { enabled, ..self } }
    pub fn color(self, color: Color32) -> Self { Self { color: Some(color), ..self } }
    pub fn help(self, help: &'a str) -> Self { Self { help, ..self } }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(Self::SIDE), Sense::hover());
        self.at(ui, rect)
    }
    pub fn at(self, ui: &mut Ui, rect: Rect) -> Response {
        let t = Theme::of(ui.ctx());
        let r = ui.interact(rect, ui.scope_id().with(("icon", self.name)), if self.enabled { Sense::click() } else { Sense::hover() });
        let r = state(r, Role::Button, self.name, None, self.enabled);
        let lit = r.hovered() && self.enabled;
        let down = r.is_pointer_button_down_on() && lit;
        let color = self.color.unwrap_or(t.text()).gamma_multiply(if !self.enabled { 0.4 } else if down { 0.6 } else { 1.0 });
        if lit { ui.painter().rect_filled(rect, 7.0, t.primary(0.10)); }
        self.icon.paint(ui.painter(), rect.center(), self.size, color);
        ink::help(r, self.help)
    }
}

/// Text that acts like a button, such as Undo and Show.
pub fn link(ui: &mut Ui, side: Side, x: f32, y: f32, text: &str, t: Type) -> Response {
    let w = width(ui.painter(), text, t);
    let left = match side { Side::Left => x, Side::Center => x - w / 2.0, Side::Right => x - w };
    let rect = Rect::from_min_size(pos2(left, y - t.line_height() / 2.0), vec2(w, t.line_height()));
    let r = ui.interact(rect.expand2(vec2(4.0, 5.0)), ui.scope_id().with(("link", text)), Sense::click());
    let r = state(r, Role::Button, text, None, true).on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = Theme::of(ui.ctx()).text().gamma_multiply(if r.is_pointer_button_down_on() { 0.5 } else { 1.0 });
    line(ui.painter(), Side::Left, left, y, w + 1.0, text, t, color);
    r
}

/// Two or three choices side by side, for switching what a column shows.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, width: f32, options: &[(T, &str)], chosen: &mut T) -> Response {
    let t = Theme::of(ui.ctx());
    let (rect, all) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, t.subtle());
    let each = (width - 6.0 - 2.0 * (options.len() - 1) as f32) / options.len() as f32;
    for (i, (value, title)) in options.iter().enumerate() {
        let part = ink::at(rect.min, 3.0 + i as f32 * (each + 2.0), 3.0, each, 28.0);
        let on = *chosen == *value;
        let r = state(ui.interact(part, all.id.with(i), Sense::click()), Role::Button, title, Some(on), true);
        if on { ui.painter().rect_filled(part, 7.0, t.page()); }
        let (weight, color) = if on { (600.0, t.text()) } else { (500.0, if r.hovered() { t.text() } else { t.secondary() }) };
        line(ui.painter(), Side::Center, part.center().x, part.center().y, each, title, theme::CALLOUT.weight(weight), color);
        if r.clicked() { *chosen = *value }
    }
    all
}

/// A capsule for filters. `count` follows the title in a quieter colour, and
/// `unit` says what was counted to a screen reader.
pub struct Pill<'a> { pub title: &'a str, pub count: Option<usize>, pub unit: (&'a str, &'a str), pub selected: bool, pub menu: bool }

impl Pill<'_> {
    pub const HEIGHT: f32 = 28.0;
    pub fn width(&self, p: &Painter) -> f32 {
        24.0 + width(p, self.title, theme::CALLOUT_MEDIUM)
            + self.count.map_or(0.0, |n| 7.0 + ink::number_width(p, &n.to_string(), theme::CALLOUT)) + if self.menu { 20.0 } else { 0.0 }
    }
    pub fn at(self, ui: &mut Ui, rect: Rect) -> Response {
        let t = Theme::of(ui.ctx());
        let r = ui.interact(rect, ui.scope_id().with(("pill", self.title, self.menu)), Sense::click());
        let name = self.count.map_or(self.title.to_owned(), |n| format!("{}, {}", self.title, ink::plural(n, self.unit.0, self.unit.1)));
        let r = state(r, Role::Button, &name, Some(self.selected), true);
        let hover = spring(ui.ctx(), r.id.with("hover"), r.hovered() as u8 as f32, PRESS);
        pressable(ui, &r, 0.97, |ui, _| {
            let (p, y) = (ui.painter(), rect.center().y);
            p.rect_filled(rect, rect.height() / 2.0, if self.selected { alpha(t.accent(), 0.22 + 0.06 * hover) } else { t.primary(0.045 + 0.045 * hover) });
            if t.contrast { outline(p, rect, rect.height() / 2.0, t.primary(0.5)) }
            let text = line(p, Side::Left, rect.left() + 12.0, y, f32::INFINITY, self.title, theme::CALLOUT_MEDIUM, t.text());
            if let Some(n) = self.count { ink::number(p, Side::Left, text.right() + 7.0, y, &n.to_string(), theme::CALLOUT, t.secondary()); }
            if self.menu { icons::DOWN.paint(p, pos2(rect.right() - 18.0, y), 12.0, t.secondary()) }
        });
        r
    }
}

// ---- Fields ----------------------------------------------------------------

/// The bare text field: no frame, SF's sizes, and a prompt. `id` finds it again
/// for focus. Returns its response, so callers can ask `changed` and `lost_focus`.
pub fn text_edit(ui: &mut Ui, id: Id, rect: Rect, prompt: &str, text: &mut String, size: f32) -> Response {
    let t = Theme::of(ui.ctx());
    let kind = Type { size, weight: 400.0 };
    let mut layouter = |ui: &Ui, s: &dyn egui::TextBuffer, _: f32| {
        ui.painter().layout_job(egui::text::LayoutJob::single_section(s.as_str().to_owned(), theme::format(kind, t.text())))
    };
    let hint = egui::WidgetText::LayoutJob(egui::text::LayoutJob::single_section(prompt.to_owned(), theme::format(kind, t.secondary())).into());
    let r = ui.put(rect, TextEdit::singleline(text).id(id).frame(Frame::NONE).margin(Margin::ZERO).align(egui::Align2::LEFT_CENTER)
        .hint_text(hint).layouter(&mut layouter).desired_width(rect.width()));
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(prompt));
    r
}

/// VaultField. Enter reports through `lost_focus` and the Enter key.
pub fn field(ui: &mut Ui, id: Id, width: f32, prompt: &str, text: &mut String, icon: Option<Icon>) -> Response {
    let t = Theme::of(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, 9.0, t.subtle());
    let focused = ui.memory(|m| m.has_focus(id));
    outline(ui.painter(), rect, 9.0, if focused { t.accent() } else { t.hairline() });
    let lead = if let Some(icon) = icon { icon.paint(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), 14.0, t.secondary()); 33.0 } else { 11.0 };
    let inner = Rect::from_min_max(pos2(rect.left() + lead, rect.top() + 8.0), pos2(rect.right() - 11.0, rect.bottom() - 8.0));
    text_edit(ui, id, inner, prompt, text, 13.0)
}
/// Enter was pressed in this field.
pub fn submitted(ui: &Ui, r: &Response) -> bool { r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) }

pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let t = Theme::of(ui.ctx());
    let (rect, mut r) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if r.clicked() { *on = !*on; r.mark_changed() }
    let r = state(r, Role::Switch, name, Some(*on), true);
    let color = spring(ui.ctx(), r.id.with("color"), *on as u8 as f32, 0.25);
    let place = travel(ui.ctx(), r.id.with("knob"), *on as u8 as f32, 0.25);
    let p = ui.painter();
    p.rect_filled(rect, 11.0, t.primary(0.18));
    p.rect_filled(rect, 11.0, alpha(t.accent(), color));
    if t.contrast { outline(p, rect, 11.0, t.primary(0.6)) }
    p.circle_filled(pos2(rect.left() + 11.0 + 16.0 * place, rect.center().y), 9.0, Color32::WHITE);
    r
}

/// A slider from 0 to 1. The arrow keys move it by a twentieth.
pub fn slider(ui: &mut Ui, width: f32, value: &mut f32, name: &str) -> Response {
    let t = Theme::of(ui.ctx());
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, 18.0), Sense::click_and_drag());
    let (from, to) = (rect.left() + 7.0, rect.right() - 7.0);
    let before = *value;
    if let Some(at) = r.interact_pointer_pos() { *value = (at.x - from) / (to - from) }
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        *value += 0.05 * ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
    }
    *value = value.clamp(0.0, 1.0);
    if *value != before { r.mark_changed() }
    let now = *value;
    r.widget_info(|| WidgetInfo::slider(true, now as f64, name));
    let (p, y) = (ui.painter(), rect.center().y);
    let knob = pos2(from + (to - from) * now, y);
    let track = |a: f32, b: f32| Rect::from_min_max(pos2(a, y - 2.0), pos2(b, y + 2.0));
    p.rect_filled(track(from, to), 2.0, t.primary(0.18));
    p.rect_filled(track(from, knob.x), 2.0, t.accent());
    p.circle(knob, if r.dragged() { 7.5 } else { 7.0 }, Color32::WHITE, Stroke::new(0.5, Color32::from_black_alpha(60)));
    r
}

// ---- Progress --------------------------------------------------------------

/// A linear bar, 6 high. Without a value a segment travels along it, or stands
/// still under reduced motion.
pub fn progress(ui: &mut Ui, rect: Rect, value: Option<f64>, name: &str) {
    let t = Theme::of(ui.ctx());
    let r = ui.interact(rect, ui.scope_id().with(("progress", name)), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, value.map_or(name.to_owned(), |v| format!("{name}, {} percent", (v * 100.0) as i32))));
    let p = ui.painter();
    p.rect_filled(rect, rect.height() / 2.0, t.primary(0.10));
    let part = match value {
        Some(v) => {
            let v = travel(ui.ctx(), r.id.with("value"), v.clamp(0.0, 1.0) as f32, 0.5);
            (0.0, v)
        }
        None if t.reduce_motion => (0.0, 0.3),
        None => {
            ui.ctx().request_repaint_after_secs(1.0 / 30.0);
            let x = ((ui.input(|i| i.time) / 1.6) % 1.0) as f32;
            let head = x * x * (3.0 - 2.0 * x) * 1.35;
            ((head - 0.35).max(0.0), head.min(1.0))
        }
    };
    let bar = Rect::from_min_max(pos2(rect.left() + rect.width() * part.0, rect.top()), pos2(rect.left() + rect.width() * part.1, rect.bottom()));
    if bar.width() > 0.5 { p.rect_filled(bar, rect.height() / 2.0, t.accent()); }
}

/// macOS's spinner: eight spokes that light up in turn.
pub fn spinner(ui: &Ui, center: egui::Pos2, size: f32) {
    let t = Theme::of(ui.ctx());
    let step = if t.reduce_motion { 0 } else {
        ui.ctx().request_repaint_after_secs(0.1);
        (ui.input(|i| i.time) / 0.1) as usize % 8
    };
    for i in 0..8 {
        let dir = Vec2::angled(std::f32::consts::TAU * i as f32 / 8.0);
        let strength = 0.15 + 0.6 * ((i + 8 - step) % 8) as f32 / 7.0;
        ui.painter().add(Shape::line_segment([center + dir * size * 0.26, center + dir * size * 0.48], Stroke::new(size * 0.09, t.primary(strength))));
    }
}

// ---- Surfaces --------------------------------------------------------------

/// VaultPanel's surface.
pub fn panel(p: &Painter, rect: Rect) {
    let t = Theme::of(p.ctx());
    p.rect_filled(rect, 14.0, alpha(t.control(), 0.72));
    outline(p, rect, 14.0, t.hairline());
}

/// VaultPanel around content laid out by egui.
pub fn panel_frame(ctx: &Context, padding: i8) -> Frame {
    let t = Theme::of(ctx);
    Frame::NONE.fill(alpha(t.control(), 0.72)).stroke(Stroke::new(1.0, t.hairline())).corner_radius(14.0).inner_margin(Margin::same(padding))
}

/// VaultSectionHeader for pages laid out by egui: the page title, and a quiet
/// detail at the far end.
pub fn page_header(ui: &mut Ui, title: &str, detail: Option<&str>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    page_header_at(ui, rect.min, rect.width(), title, detail);
}
/// The same for pages that place everything themselves. It is 31 high.
pub fn page_header_at(ui: &mut Ui, o: egui::Pos2, width: f32, title: &str, detail: Option<&str>) {
    let t = Theme::of(ui.ctx());
    let r = ink::wide(ui.painter(), o.x, o.y + 16.0, width - 160.0, title, theme::heading::LARGE, t.text(), 1);
    ink::spoken(ui, r, Role::Heading, title);
    if let Some(detail) = detail {
        let r = line(ui.painter(), Side::Right, o.x + width, o.y + 21.0, 160.0, detail, theme::CALLOUT, t.secondary());
        ink::spoken(ui, r, Role::Label, detail);
    }
}

/// An icon, a title and a line of help, centred on `top` for empty pages.
pub fn empty_state(ui: &Ui, center: f32, top: f32, icon: Icon, title: &str, detail: &str) {
    let t = Theme::of(ui.ctx());
    icon.paint(ui.painter(), pos2(center, top + 17.0), 28.0, t.secondary());
    let r = line(ui.painter(), Side::Center, center, top + 52.0, 700.0, title, theme::HEADLINE, t.text());
    ink::spoken(ui, r, Role::Heading, title);
    let r = line(ui.painter(), Side::Center, center, top + 77.5, 700.0, detail, theme::CALLOUT, t.secondary());
    ink::spoken(ui, r, Role::Label, detail);
}

// ---- Menus -----------------------------------------------------------------

/// Opens under `button` when it is clicked. Fill it with [`MenuItem`]s.
pub fn menu<R>(button: &Response, name: &str, content: impl FnOnce(&mut Ui) -> R) -> Option<InnerResponse<R>> {
    Popup::menu(button).accessible_name(name).gap(4.0).show(|ui| menu_body(ui, content))
}
/// Opens at the pointer on a right click, or with the menu key.
pub fn context_menu<R>(on: &Response, name: &str, content: impl FnOnce(&mut Ui) -> R) -> Option<InnerResponse<R>> {
    Popup::context_menu(on).accessible_name(name).show(|ui| menu_body(ui, content))
}
/// A popover that stays open while it is used, for more than a list of choices.
pub fn popover<R>(button: &Response, name: &str, content: impl FnOnce(&mut Ui) -> R) -> Option<InnerResponse<R>> {
    Popup::from_toggle_button_response(button).accessible_name(name).gap(6.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).frame(Frame::popup(&button.ctx.global_style()).inner_margin(14))
        .show(content)
}
fn menu_body<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.set_min_width(170.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    content(ui)
}

pub struct MenuItem<'a> { text: &'a str, icon: Option<Icon>, tint: Option<Color32>, danger: bool, enabled: bool, submenu: bool }

impl<'a> MenuItem<'a> {
    pub fn new(text: &'a str) -> Self { Self { text, icon: None, tint: None, danger: false, enabled: true, submenu: false } }
    pub fn icon(self, icon: Icon) -> Self { Self { icon: Some(icon), ..self } }
    pub fn tint(self, color: Color32) -> Self { Self { tint: Some(color), ..self } }
    pub fn danger(self) -> Self { Self { danger: true, ..self } }
    pub fn enabled(self, enabled: bool) -> Self { Self { enabled, ..self } }

    pub fn show(self, ui: &mut Ui) -> Response {
        let t = Theme::of(ui.ctx());
        let wanted = 30.0 + width(ui.painter(), self.text, theme::BODY) + if self.submenu { 34.0 } else { 14.0 };
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (_, r) = ui.allocate_exact_size(vec2(wanted, 26.0), sense);
        let r = state(r, Role::MenuItem, self.text, None, self.enabled);
        let rect = r.rect;
        let lit = self.enabled && (r.hovered() || r.has_focus());
        let p = ui.painter();
        if lit { p.rect_filled(rect, 6.0, if self.danger { t.danger() } else { t.accent() }); }
        let color = match (lit, self.danger) {
            (true, true) => Color32::WHITE,
            (true, false) => t.on_accent(),
            (false, true) => t.danger(),
            _ if !self.enabled => t.tertiary(),
            _ => t.text(),
        };
        if let Some(icon) = self.icon { icon.paint(p, pos2(rect.left() + 16.0, rect.center().y), 14.0, if lit { color } else { self.tint.unwrap_or(color) }) }
        line(p, Side::Left, rect.left() + 30.0, rect.center().y, rect.width() - 40.0, self.text, theme::BODY, color);
        if self.submenu { icons::FORWARD.paint(p, pos2(rect.right() - 12.0, rect.center().y), 10.0, color) }
        r
    }
}
pub fn submenu<R>(ui: &mut Ui, text: &str, icon: Icon, content: impl FnOnce(&mut Ui) -> R) {
    let r = MenuItem { submenu: true, ..MenuItem::new(text).icon(icon) }.show(ui);
    egui::containers::menu::SubMenu::new().show(ui, &r, |ui| menu_body(ui, content));
}
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let (_, r) = ui.allocate_exact_size(vec2(30.0 + width(ui.painter(), text, theme::SECTION), 22.0), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    line(ui.painter(), Side::Left, r.rect.left() + 10.0, r.rect.center().y + 1.0, 300.0, text, theme::SECTION, Theme::of(ui.ctx()).secondary());
}
pub fn menu_divider(ui: &mut Ui) {
    let (_, r) = ui.allocate_exact_size(vec2(20.0, 9.0), Sense::hover());
    let rect = Rect::from_center_size(r.rect.center(), vec2(r.rect.width() - 16.0, 1.0));
    ui.painter().rect_filled(rect, 0.0, Theme::of(ui.ctx()).hairline());
}

// ---- Sheets and alerts -----------------------------------------------------

/// A sheet over a dimmed window. It holds the keyboard until it closes. Returns
/// the content's value, and whether Escape asked to close it.
pub fn sheet<R>(ctx: &Context, id: Id, width: f32, padding: i8, content: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let t = Theme::of(ctx);
    let seen = id.with("open");
    let frame = ctx.cumulative_frame_nr();
    // Not shown on the last frame means it is opening now.
    if ctx.data(|d| d.get_temp::<u64>(seen)).is_none_or(|last| last + 1 < frame) { motion::start_at(ctx, seen.with("spring"), 0.0) }
    ctx.data_mut(|d| d.insert_temp(seen, frame));
    let open = spring(ctx, seen.with("spring"), 1.0, 0.3);
    let surface = Frame::NONE.fill(t.raised()).stroke(Stroke::new(1.0, t.hairline())).corner_radius(14.0)
        .shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha((110.0 * open) as u8) });
    let backdrop = Color32::from_black_alpha((if t.dark { 120.0 } else { 70.0 } * open) as u8);
    let shown = Modal::new(id).backdrop_color(backdrop).frame(Frame::NONE).show(ctx, |ui| {
        ui.set_opacity(open);
        let center = ui.ctx().content_rect().center().to_vec2();
        let scale = if t.reduce_motion { 1.0 } else { 0.96 + 0.04 * open };
        ui.with_visual_transform(TSTransform::new(center - center * scale, scale), |ui| {
            surface.inner_margin(padding).show(ui, |ui| { ui.set_width(width - 2.0 * padding as f32); content(ui) }).inner
        }).inner
    });
    let escape = shown.is_top_modal && !shown.any_popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    (shown.inner, escape)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer { Confirm, Cancel }

/// macOS's confirmation: what will happen, the action, and a way out. Escape
/// cancels. The destructive button never has the first focus.
pub fn confirm(ctx: &Context, title: &str, message: &str, action: &str) -> Option<Answer> {
    let id = Id::unique(("confirm", title));
    let (mut answer, escape) = sheet(ctx, id, 280.0, 20, |ui| {
        let t = Theme::of(ui.ctx());
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        for (text, kind, color, after) in [(title, theme::HEADLINE, t.text(), 6.0), (message, theme::CALLOUT, t.secondary(), 18.0)] {
            let rows = galley(ui.painter(), text, kind, color, w, 6).rows.len() as f32;
            let (rect, r) = ui.allocate_exact_size(vec2(w, rows * kind.line_height()), Sense::hover());
            r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
            ink::paragraph(ui.painter(), Side::Center, rect.center().x, rect.top(), w, 6, text, kind, color);
            ui.add_space(after);
        }
        let confirm = Button::new(action, Kind::Danger).fills().show(ui);
        ui.add_space(8.0);
        let cancel = Button::new("Cancel", Kind::Secondary).fills().show(ui);
        if ui.memory(|m| m.focused()).is_none() { cancel.request_focus() }
        if confirm.clicked() { Some(Answer::Confirm) } else if cancel.clicked() { Some(Answer::Cancel) } else { None }
    });
    if escape { answer = Some(Answer::Cancel) }
    answer
}

// ---- Clips -----------------------------------------------------------------

/// One bar, drawn the same way everywhere it appears.
pub fn event_bar(p: &Painter, style: EventStyle, rect: Rect, color: Color32) {
    let add = |r: Rect| { p.add(Shape::Rect(RectShape::filled(r, r.width() / 2.0, color).with_round_to_pixels(false))); };
    if style != EventStyle::Death { return add(rect) }
    // Cut in two, so a death reads as one without its colour.
    let half = (rect.height() - (rect.height() * 0.16).max(2.0)) / 2.0;
    for top in [rect.top(), rect.bottom() - half] { add(Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), half))) }
}

/// A clip at a glance. Each bar is a slice of the recording and tall bars are
/// detected moments. A flat strip means nothing was detected.
pub fn strip(p: &Painter, rect: Rect, bar: f32, gap: f32, moments: &[Moment], duration: f64) {
    let t = Theme::of(p.ctx());
    let count = (((rect.width() + gap) / (bar + gap)) as usize).max(1);
    let mut slots: Vec<Option<EventStyle>> = vec![None; count];
    for m in moments.iter().filter(|m| duration > 0.0 && m.shown()) {
        let i = ((m.start / duration * count as f64).max(0.0) as usize).min(count - 1);
        if slots[i].is_none_or(|s| s.height() < m.style().height()) { slots[i] = Some(m.style()) }
    }
    for (i, slot) in slots.into_iter().enumerate() {
        let h = (rect.height() * slot.map_or(0.18, EventStyle::height)).max(bar);
        let r = Rect::from_min_size(pos2(rect.left() + i as f32 * (bar + gap), rect.center().y - h / 2.0), vec2(bar, h));
        event_bar(p, slot.unwrap_or(EventStyle::Other), r, slot.map_or(t.primary(0.16), |s| s.color(t)));
    }
}

/// Rounds every corner the same.
pub fn round(radius: u8) -> CornerRadius { CornerRadius::same(radius) }
