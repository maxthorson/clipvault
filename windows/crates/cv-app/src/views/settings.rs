//! SettingsView. OWNER: the pages side.
//!
//! This is a stand-in with the accent and the setup steps, which is enough to
//! start a library. The sections of the finished page are in ClipVaultApp.swift
//! from `struct SettingsView`.
use super::{Cx, onboarding, stacked_page};
use crate::{controls::page_header, ink::{self, state}, theme::{self, Accent, Theme}};
use eframe::egui::{Role, Sense, Stroke, Ui, vec2};

#[derive(Default)]
pub struct State {}

pub fn show(ui: &mut Ui, cx: &mut Cx, _state: &mut State) {
    stacked_page(ui, "settings", |ui| {
        page_header(ui, "Settings", None);
        if cx.model.setup_needs_attention() { onboarding::show(ui, cx) }
        let t = Theme::of(ui.ctx());
        ink::label(ui, "Accent", theme::HEADLINE, t.text());
        ui.horizontal(|ui| for accent in Accent::ALL {
            let (rect, r) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
            let chosen = cx.model.settings.accent == accent;
            let r = state(r, Role::RadioButton, accent.name(), Some(chosen), true);
            ui.painter().circle_filled(rect.center(), 12.0, accent.color());
            if chosen { ui.painter().circle_stroke(rect.center(), 15.0, Stroke::new(2.0, t.text())); }
            if r.clicked() { cx.model.settings.accent = accent; cx.model.settings.save() }
        });
    });
}
