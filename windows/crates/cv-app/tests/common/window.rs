//! The whole window without a system around it, used by name, pointer and
//! keyboard. Pictures go to the build folder.
use super::{Fake, Library, Picker, start};
use cv_app::{app::App, theme::{Accent, Theme}, thumbs::Thumbs};
use eframe::egui::{Event, Key, Modifiers, Vec2, vec2};
use egui_kittest::{Harness, kittest::Queryable};

pub const DARK: Theme = Theme { dark: true, accent: Accent::Mint, reduce_motion: false, contrast: false };

pub struct Window { pub h: Harness<'static, Option<App>>, pub fake: Fake, pub picker: Picker }

impl Window {
    pub fn new(library: Library) -> Self { Self::with(library, DARK, 1.0, vec2(1280.0, 930.0)) }
    pub fn with(library: Library, theme: Theme, scale: f32, size: Vec2) -> Self {
        let (model, fake, picker) = start(library);
        let mut model = Some(model);
        let h = Harness::builder().with_size(size).with_pixels_per_point(scale).with_max_steps(400).wgpu().build_ui_state(move |ui, app: &mut Option<App>| {
            app.get_or_insert_with(|| {
                let mut app = App::new(ui.ctx(), model.take().unwrap());
                app.thumbs = Thumbs::immediate();
                app.pages.clip.output = cv_player::Output::Nowhere;
                app.fixed_theme = Some(theme);
                app.fixed_now = Some("2026-05-20T12:00:00Z".parse().unwrap());
                app
            }).show(ui)
        }, None);
        let mut w = Self { h, fake, picker };
        w.settle();
        w
    }
    pub fn settle(&mut self) { self.h.run_steps(60) }
    pub fn app(&mut self) -> &mut App { self.h.state_mut().as_mut().unwrap() }
    pub fn click(&mut self, name: &str) { self.h.get_by_label(name).click(); self.settle() }
    pub fn right_click(&mut self, name: &str) { self.h.get_by_label_contains(name).click_secondary(); self.settle() }
    pub fn press(&mut self, modifiers: Modifiers, key: Key) { self.h.key_press_modifiers(modifiers, key); self.settle() }
    pub fn write(&mut self, text: &str) { self.h.event(Event::Text(text.into())); self.settle() }
    pub fn has(&self, name: &str) -> bool { self.h.query_all_by_label(name).next().is_some() }
    pub fn shows(&self, part: &str) -> bool { self.h.query_all_by_label_contains(part).next().is_some() }
    pub fn event(&mut self, name: &str, payload: serde_json::Value) { self.fake.0.borrow_mut().event(name, payload); self.settle() }
    pub fn drag(&mut self, from: &str, to: &str) {
        let (a, b) = (self.h.get_by_label_contains(from).rect().center(), self.h.get_all_by_label_contains(to).next().unwrap().rect().center());
        self.h.drag_at(a);
        self.h.step();
        for i in 1..=8 { self.h.hover_at(a.lerp(b, i as f32 / 8.0)); self.h.step() }
        self.h.drop_at(b);
        self.settle();
    }
    pub fn save(&mut self, name: &str) { self.h.render().unwrap().save(format!("{}/{name}.png", env!("CARGO_TARGET_TMPDIR"))).unwrap() }
}
