//! One file per screen. [`Cx`] is what every one of them gets.
pub mod activity;
pub mod cards;
pub mod clip;
pub mod folder_editor;
pub mod import;
pub mod library;
pub mod logs;
pub mod onboarding;
pub mod scan;
pub mod search;
pub mod settings;
pub mod shell;
pub mod sidebar;

use crate::{ink, model::Model, theme::{self, Theme}, thumbs::Thumbs};
use eframe::egui::{self, Frame, Margin, Pos2, Rect, ScrollArea, Ui, vec2};
use jiff::Timestamp;

pub struct Cx<'a> { pub model: &'a mut Model, pub thumbs: &'a mut Thumbs, pub now: Timestamp }

/// The space around every page. The right side adds room for a scroll bar, as
/// the Mac app has with a mouse.
pub const EDGE: f32 = 28.0;
pub const SCROLL_BAR: f32 = 17.0;

/// A page that stacks its parts from top to bottom, 22 apart and scrolling.
/// For pages that need no grid of cards.
pub fn stacked_page(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, |ui| {
        let edge = EDGE as i8;
        Frame::NONE.inner_margin(Margin { left: edge, right: edge + SCROLL_BAR as i8, top: edge, bottom: edge }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 22.0);
            ui.set_width(ui.available_width());
            content(ui)
        });
    });
}

/// A quiet paragraph, the way pages explain themselves.
pub fn note(ui: &mut Ui, text: &str) { ink::label(ui, text, theme::CALLOUT, Theme::of(ui.ctx()).secondary()); }

/// A scrolling page whose view places everything itself. `content` gets the top
/// left corner of the page's text, its width and the part that is on screen,
/// and returns how far down it went. Pages open at the top.
#[derive(Default)]
pub struct Scroll { opened: bool, bar: bool }

impl Scroll {
    /// True only on the first frame, SwiftUI's `onAppear`.
    pub fn opening(&self) -> bool { !self.opened }

    pub fn show(&mut self, ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui, Pos2, f32, Rect) -> f32) {
        let mut area = ScrollArea::vertical().id_salt(name).auto_shrink(false);
        if !std::mem::replace(&mut self.opened, true) { area = area.vertical_scroll_offset(0.0) }
        let bar = self.bar;
        let out = area.show_viewport(ui, |ui, view| {
            let page = ui.max_rect();
            let width = page.width() - 2.0 * EDGE - if bar { SCROLL_BAR } else { 0.0 };
            let bottom = content(ui, page.min + vec2(EDGE, 0.0), width, view);
            ui.set_min_size(vec2(page.width(), bottom + EDGE));
        });
        self.bar = out.content_size.y > out.inner_rect.height() + 0.5;
        if self.bar != bar { ui.ctx().request_repaint() }
    }
}
