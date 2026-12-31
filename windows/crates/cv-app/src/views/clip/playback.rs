//! The player on the clip page: Playback.swift's keys and full screen, and
//! PlayerControls and ScrubStrip from ClipDetailView.swift. The playing itself
//! is `cv-player`, which opens the original file.
use super::{super::{Cx, Scroll, cards}, side};
use crate::{
    controls::{slider, strip}, dates, icons::{self, Icon}, ink::{self, Side, pressable, state}, model::Model, motion::spring, records::Clip,
    theme::{self, Theme, alpha}, thumbs::Thumbs,
};
use cv_player::{Output, Picture, Placement, Player, Screen, neighbor};
use eframe::{
    egui::{
        Color32, Context, CursorIcon, Event, FocusDirection, Id, Key, PaintCallbackInfo, Pos2, Rect, Role, Sense, Ui, UiBuilder,
        ViewportCommand, accesskit::Action, pos2, vec2,
    },
    egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor, wgpu},
};
use std::{path::Path, sync::Arc, time::{Duration, Instant}};

/// The height of the timeline, and of it with the buttons.
const TIMELINE: f32 = 52.0;
pub const CONTROLS: f32 = TIMELINE + 8.0 + 36.0;
/// Seconds without a movement before full screen shows only the video.
const QUIET: f64 = 2.5;

#[derive(Default)]
pub struct State {
    /// The window's pixel format. Without a window it is the usual one.
    pub format: Option<wgpu::TextureFormat>,
    /// Where the sound goes. Tests need no speaker.
    pub output: Output,
    pub(super) scroll: Scroll,
    pub(super) side: side::State,
    player: Option<Player>,
    /// The clip and file that are open.
    open: Option<(i64, String)>,
    muted: Vec<bool>,
    /// The tracks that `muted` was worked out for.
    named: Vec<String>,
    /// When something last moved in full screen.
    full: Option<f64>,
    /// The Tab key put the focus where it is.
    tabbed: bool,
    volume: Option<Id>,
    unsaved: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Press { Toggle, Back, Forward, Previous, Next, FullScreen, Leave }

/// A place to stop at, just before each moment.
fn starts(clip: &Clip) -> Vec<f64> { clip.moments.iter().map(|m| (m.start - 1.5).max(0.0)).collect() }

/// A ready-made mix repeats the separate tracks, so playing both doubles the sound.
fn initially_muted(tracks: &[String]) -> Vec<bool> {
    let separate = tracks.iter().any(|t| ["Game", "Mic", "Chat", "Desktop"].contains(&t.as_str()));
    tracks.iter().map(|t| separate && t == "Mix").collect()
}

impl State {
    /// Opens the clip when it is new, and moves the time. Call it once for every
    /// frame of the window.
    pub(super) fn frame(&mut self, ctx: &Context, clip: &Clip, volume: f32) -> Option<Arc<Picture>> {
        if self.player.is_none() {
            let wake = ctx.clone();
            self.player = Some(Player::new(move || wake.request_repaint()).with_output(self.output));
        }
        if self.open.as_ref().is_none_or(|(id, path)| *id != clip.id || *path != clip.filepath) {
            (self.scroll, self.side) = Default::default();
            self.open = Some((clip.id, clip.filepath.clone()));
            self.choose_tracks(clip);
            // A field on the page underneath may still have the cursor.
            ctx.memory_mut(|m| m.stop_text_input());
            if let Some(player) = &mut self.player {
                player.prepare(clip.duration, clip.match_start.map_or(0.0, |s| (s - 1.5).max(0.0)), clip.match_start.is_some());
                if !clip.filepath.is_empty() { player.load(Path::new(&clip.filepath)) }
            }
        }
        // The list knows less about a clip than its own answer from the engine.
        if self.named != clip.audio_tracks { self.choose_tracks(clip) }
        let next = Duration::from_secs_f32(ctx.input(|i| i.predicted_dt));
        let player = self.player.as_mut()?;
        player.set_volume(volume);
        let picture = player.update(Instant::now() + next);
        if player.is_playing() && !player.is_scrubbing() { ctx.request_repaint() }
        picture
    }

    fn choose_tracks(&mut self, clip: &Clip) {
        self.named = clip.audio_tracks.clone();
        self.muted = initially_muted(&self.named);
        if let Some(player) = &self.player { for i in 0..32 { player.set_muted(i, self.is_muted(i)) } }
    }

    /// For a window that nobody sees any more.
    pub fn pause(&mut self) {
        if let Some(player) = &mut self.player { player.pause() }
    }

    /// Stops and lets go of the file.
    pub fn leave(&mut self, ctx: &Context) {
        if self.open.is_none() { return }
        if self.full.is_some() { ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)) }
        *self = Self { format: self.format, output: self.output, ..Default::default() };
    }

    pub fn is_full_screen(&self) -> bool { self.full.is_some() }
    pub fn player(&self) -> Option<&Player> { self.player.as_ref() }
    pub fn time(&self) -> f64 { self.player.as_ref().map_or(0.0, Player::time) }
    pub(super) fn is_open(&self) -> bool { self.player.as_ref().is_some_and(Player::is_ready) }
    pub(super) fn track_count(&self) -> usize { self.player.as_ref().and_then(Player::info).map_or(0, |i| i.tracks) }
    pub fn is_muted(&self, track: usize) -> bool { self.muted.get(track).copied().unwrap_or(false) }
    pub(super) fn mute(&mut self, track: usize, muted: bool) {
        if self.muted.len() <= track { self.muted.resize(track + 1, false) }
        self.muted[track] = muted;
        if let Some(player) = &self.player { player.set_muted(track, muted) }
    }
    pub(super) fn seek(&mut self, to: f64) { if let Some(player) = &mut self.player { player.seek_and_play(to.max(0.0)) } }
    /// Jumps as a click on a moment does.
    pub fn jump(&mut self, to: f64) { self.seek(to) }

    fn set_full_screen(&mut self, ctx: &Context, on: bool) {
        self.full = on.then(|| ctx.input(|i| i.time));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
        ctx.request_repaint();
    }

    // ---- Keys --------------------------------------------------------------

    /// Playback keys, taken before any control sees them. True asks to leave the
    /// clip.
    pub(super) fn keys(&mut self, ctx: &Context, clip: &Clip) -> bool {
        ctx.input(|i| for e in &i.events {
            match e {
                Event::Key { key: Key::Tab, pressed: true, .. } => self.tabbed = true,
                Event::PointerButton { pressed: true, .. } => self.tabbed = false,
                _ => {}
            }
        });
        if ctx.memory(|m| m.top_modal_layer()).is_some() || ctx.any_popup_open() || ctx.text_edit_focused() { return false }
        // A control reached with Tab keeps the key that works it.
        let focused = ctx.memory(|m| m.focused()).filter(|_| self.tabbed);
        let (space, arrows) = (focused.is_none(), focused.is_none() || focused != self.volume);
        let mut presses = vec![];
        ctx.input_mut(|i| i.events.retain(|e| {
            let Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { return true };
            let press = match key {
                Key::Space if modifiers.is_none() && space => Press::Toggle,
                Key::ArrowLeft if modifiers.is_none() && arrows => Press::Back,
                Key::ArrowRight if modifiers.is_none() && arrows => Press::Forward,
                Key::ArrowLeft if modifiers.command_only() => Press::Previous,
                Key::ArrowRight if modifiers.command_only() => Press::Next,
                Key::F if modifiers.is_none() => Press::FullScreen,
                Key::Escape if modifiers.is_none() => Press::Leave,
                _ => return true,
            };
            // Holding a key repeats seeking, not play and pause.
            if !repeat || matches!(press, Press::Back | Press::Forward) { presses.push(press) }
            false
        }));
        let mut leave = false;
        for press in presses {
            if let Some(last) = &mut self.full { *last = ctx.input(|i| i.time) }
            match press {
                // The arrow keys would also move the focus.
                Press::Back | Press::Forward | Press::Previous | Press::Next => ctx.memory_mut(|m| m.move_focus(FocusDirection::None)),
                Press::FullScreen => { self.set_full_screen(ctx, self.full.is_none()); continue }
                Press::Leave => { if self.full.is_some() { self.set_full_screen(ctx, false) } else { leave = true }; continue }
                Press::Toggle => {}
            }
            let Some(player) = &mut self.player else { continue };
            match press {
                Press::Toggle => player.toggle(),
                Press::Back => player.skip(-5.0),
                Press::Forward => player.skip(5.0),
                Press::Previous => previous(player, clip),
                _ => next(player, clip),
            }
        }
        leave
    }

    // ---- Video -------------------------------------------------------------

    /// The black box with the picture in it. A click plays or pauses.
    pub(super) fn video(&mut self, ui: &mut Ui, thumbs: &mut Thumbs, clip: &Clip, rect: Rect, picture: Option<Arc<Picture>>, radius: f32) {
        let r = ui.interact(rect, ui.scope_id().with("video"), Sense::click());
        let r = state(r, Role::Image, &format!("Video of {}", clip.card.title), None, true);
        ui.painter().rect_filled(rect, radius, Color32::BLACK);
        match picture {
            Some(picture) => {
                let format = self.format.unwrap_or(wgpu::TextureFormat::Rgba8Unorm);
                ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, Video { picture, rect, radius, format }));
            }
            None if self.full.is_none() => cards::thumbnail(ui, thumbs, rect, &clip.thumbnail, radius),
            None => {}
        }
        let Some(player) = &mut self.player else { return };
        if r.clicked() { player.toggle() }
        if player.failure().is_empty() { return }
        let t = Theme::of(ui.ctx());
        let text = ink::galley(ui.painter(), player.failure(), theme::BODY, t.text(), (rect.width() - 120.0).max(80.0), 4);
        let lines = text.rows.len() as f32 * theme::BODY.line_height();
        let card = Rect::from_center_size(rect.center(), vec2(text.size().x + 54.0, lines + 32.0));
        ui.painter().rect_filled(card, 10.0, t.raised());
        icons::WARNING.paint(ui.painter(), pos2(card.left() + 24.0, card.top() + 24.0), 14.0, t.text());
        ink::paragraph(ui.painter(), Side::Left, card.left() + 38.0, card.top() + 16.0, text.size().x + 1.0, 4, player.failure(), theme::BODY, t.text());
        ink::spoken(ui, card, Role::Label, player.failure());
    }

    // ---- Controls ----------------------------------------------------------

    /// The timeline and the buttons, [`CONTROLS`] high.
    pub(super) fn controls(&mut self, ui: &mut Ui, clip: &Clip, model: &mut Model, o: Pos2, w: f32) {
        let t = Theme::of(ui.ctx());
        let full = self.full.is_some();
        let Some(player) = &mut self.player else { return };
        let length = if player.duration() > 0.0 { player.duration() } else { clip.duration };
        timeline(ui, player, clip, length, Rect::from_min_size(o, vec2(w, TIMELINE)));

        let y = o.y + TIMELINE + 8.0 + 18.0;
        let times = ink::number(ui.painter(), Side::Left, o.x, y, &format!("{} / {}", dates::clock(player.time()), dates::clock(length)), theme::CALLOUT, t.secondary());
        let place = |x: f32| Rect::from_min_size(pos2(x, y - 18.0), vec2(44.0, 36.0));
        // In a narrow window the volume gives way first, and then the three
        // buttons leave the middle.
        let right = o.x + w;
        let level = (right - times.right() - 4.0 - 140.0 - 76.0).clamp(30.0, 84.0);
        let speaker_at = right - 50.0 - level - 15.0;
        let middle = (o.x + w / 2.0 - 70.0).min(speaker_at - 11.0 - 140.0);
        if symbol(ui, place(middle), icons::PREVIOUS, "Previous moment", "Ctrl+←", true) { previous(player, clip) }
        let (icon, name) = if player.is_playing() { (icons::PAUSE, "Pause") } else { (icons::PLAY, "Play") };
        if symbol(ui, place(middle + 48.0), icon, name, "Space", true) { player.toggle() }
        let more = neighbor(player.time(), &starts(clip), true).is_some();
        if symbol(ui, place(middle + 96.0), icons::NEXT, "Next moment", "Ctrl+→", more) { next(player, clip) }

        let mut volume = model.settings.player_volume;
        let speaker = if volume == 0.0 { icons::MUTED_FILL } else { icons::SPEAKER_FILL };
        speaker.paint(ui.painter(), pos2(speaker_at, y), 13.0, t.secondary());
        let track = Rect::from_min_size(pos2(right - 50.0 - level, y - 9.0), vec2(level, 18.0));
        let r = ui.scope_builder(UiBuilder::new().id_salt("volume").max_rect(track), |ui| slider(ui, level, &mut volume, "Volume")).inner;
        self.volume = Some(r.id);
        if r.changed() { (model.settings.player_volume, self.unsaved) = (volume, true) }
        if self.unsaved && !ui.input(|i| i.pointer.any_down()) {
            self.unsaved = false;
            model.settings.save();
        }
        ink::help(r, "Volume");
        let (icon, name) = if full { (icons::LEAVE_FULL_SCREEN, "Leave full screen") } else { (icons::FULL_SCREEN, "Full screen") };
        if symbol(ui, place(right - 44.0), icon, name, "F", true) { self.set_full_screen(ui.ctx(), !full) }
    }
}

fn previous(player: &mut Player, clip: &Clip) { player.seek_and_play(neighbor(player.time(), &starts(clip), false).unwrap_or(0.0)) }
fn next(player: &mut Player, clip: &Clip) { if let Some(to) = neighbor(player.time(), &starts(clip), true) { player.seek_and_play(to) } }

/// The clip's moment strip as its timeline. Press or drag anywhere to move.
fn timeline(ui: &mut Ui, player: &mut Player, clip: &Clip, length: f64, rect: Rect) {
    let t = Theme::of(ui.ctx());
    let r = ui.interact(rect, ui.scope_id().with("timeline"), Sense::CLICK | Sense::DRAG | Sense::FOCUSABLE);
    let r = state(r, Role::Slider, "Timeline", None, true);
    strip(ui.painter(), rect, 4.0, 4.0, &clip.moments, length);
    // A quick tap can press and let go within one frame, so the button is already
    // up here. The response still has the place.
    if let Some(at) = r.interact_pointer_pos() && length > 0.0 {
        player.scrub(((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * length);
    }
    if !r.is_pointer_button_down_on() { player.end_scrub() }
    let steps = ui.input(|i| i.num_accesskit_action_requests(r.id, Action::Increment) as f64 - i.num_accesskit_action_requests(r.id, Action::Decrement) as f64);
    if steps != 0.0 { player.skip(5.0 * steps) }
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.set_value(format!("{} of {}", dates::clock(player.time()), dates::clock(length)));
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    });
    let part = if length > 0.0 { (player.time() / length).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let head = Rect::from_min_size(pos2(rect.left() + part * (rect.width() - 3.0), rect.top()), vec2(3.0, rect.height()));
    ui.painter().rect_filled(head, 1.5, t.ink());
}

/// A symbol to press, without a surface of its own.
fn symbol(ui: &mut Ui, rect: Rect, icon: Icon, name: &str, key: &str, on: bool) -> bool {
    let t = Theme::of(ui.ctx());
    // Play and Pause are one button, so it keeps the focus when it changes.
    let id = ui.scope_id().with(("symbol", rect.left() as i32));
    let r = state(ui.interact(rect, id, if on { Sense::click() } else { Sense::hover() }), Role::Button, name, None, on);
    pressable(ui, &r, 0.98, |ui, down| icon.paint(ui.painter(), rect.center(), 16.0, t.text().gamma_multiply(if on { 1.0 - 0.15 * down } else { 0.35 })));
    ink::help(r, &format!("{name} ({key})")).clicked() && on
}

/// The video over the whole screen, on the same player, so nothing restarts.
/// The controls leave with the pointer after a moment of quiet.
pub fn full_screen(ui: &mut Ui, cx: &mut Cx, page: &mut State, all: Rect) {
    let Some(clip) = cx.model.selected_clip.take() else { return };
    let picture = page.frame(ui.ctx(), &clip, cx.model.settings.player_volume);
    page.keys(ui.ctx(), &clip);
    ui.painter().rect_filled(all, 0.0, Color32::BLACK);
    page.video(ui, cx.thumbs, &clip, all, picture, 0.0);

    let (now, moved) = ui.input(|i| (i.time, i.pointer.any_down() || i.key_pressed(Key::Tab) || i.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::MouseWheel { .. }))));
    let w = (all.width() - 80.0).min(760.0);
    let panel = Rect::from_min_size(pos2(all.center().x - w / 2.0, all.bottom() - CONTROLS - 32.0 - 40.0), vec2(w, CONTROLS + 32.0));
    let playing = page.player().is_some_and(Player::is_playing);
    let mut shown = true;
    if let Some(last) = &mut page.full {
        if moved || !playing || ui.rect_contains_pointer(panel) { *last = now }
        shown = now - *last < QUIET;
        if shown { ui.ctx().request_repaint_after(Duration::from_secs_f64(QUIET - (now - *last))) }
    }
    let opacity = spring(ui.ctx(), Id::unique("full-screen-controls"), shown as u8 as f32, 0.25);
    if !shown { ui.ctx().set_cursor_icon(CursorIcon::None) }
    if opacity > 0.01 {
        ui.scope_builder(UiBuilder::new().id_salt("full-screen").max_rect(panel), |ui| {
            ui.set_opacity(opacity);
            // Presses between the buttons are not for the video behind them.
            ui.interact(panel, ui.scope_id().with("panel"), Sense::CLICK | Sense::DRAG);
            let t = Theme::of(ui.ctx());
            ui.painter().rect_filled(panel, 14.0, alpha(t.raised(), 0.94));
            ink::outline(ui.painter(), panel, 14.0, t.hairline());
            page.controls(ui, &clip, cx.model, panel.min + vec2(20.0, 16.0), w - 40.0);
        });
    }
    cx.model.selected_clip = Some(clip);
}

/// Draws a picture where the page left room for it.
struct Video { picture: Arc<Picture>, rect: Rect, radius: f32, format: wgpu::TextureFormat }

impl CallbackTrait for Video {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, window: &ScreenDescriptor, _: &mut wgpu::CommandEncoder, kept: &mut CallbackResources) -> Vec<wgpu::CommandBuffer> {
        let scale = window.pixels_per_point;
        let [x, y, w, h] = [self.rect.left(), self.rect.top(), self.rect.width(), self.rect.height()].map(|v| (v * scale).round());
        let to = Placement { frame: [x, y, w, h], radius: self.radius * scale, target: window.size_in_pixels.map(|v| v as f32) };
        kept.entry::<Screen>().or_insert_with(|| Screen::new(device, self.format)).prepare(device, queue, &self.picture, to);
        vec![]
    }
    fn paint(&self, info: PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, kept: &CallbackResources) {
        if let Some(screen) = kept.get::<Screen>() { screen.draw(pass, info.screen_size_px.map(|v| v as f32)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_made_mix_starts_muted_beside_its_parts() {
        let muted = |names: &[&str]| initially_muted(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(muted(&["Mix", "Game", "Mic"]), [true, false, false]);
        assert_eq!(muted(&["Mix"]), [false]);
        assert_eq!(muted(&["Mix", "Track 2"]), [false, false]);
        assert!(muted(&[]).is_empty());
    }
}
