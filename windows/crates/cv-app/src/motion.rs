//! SwiftUI-style springs: `duration` is the response and `bounce` is 0.
//! Values keep their velocity when the target changes, so motion can be
//! interrupted. Use [`spring`] for colour and opacity and [`travel`] for
//! anything that moves or resizes: it arrives at once under reduced motion.
use crate::theme::Theme;
use eframe::egui::{Context, Id};

/// VaultMotion.press
pub const PRESS: f32 = 0.2;

#[derive(Clone, Copy, Default)]
struct Spring { value: f32, velocity: f32 }

impl Spring {
    /// Moves one step. False once it has come to rest.
    fn step(&mut self, target: f32, duration: f32, dt: f32) -> bool {
        let omega = std::f32::consts::TAU / duration;
        let x = self.value - target;
        let c = self.velocity + omega * x;
        let decay = (-omega * dt).exp();
        self.value = target + (x + c * dt) * decay;
        self.velocity = (self.velocity - omega * c * dt) * decay;
        if (self.value - target).abs() < 0.0005 && self.velocity.abs() < 0.005 {
            *self = Self { value: target, velocity: 0.0 };
            return false;
        }
        true
    }
}

pub fn spring(ctx: &Context, id: Id, target: f32, duration: f32) -> f32 {
    let (dt, now) = ctx.input(|i| (i.stable_dt.min(0.05), i.time));
    // Remembers when it last ran, so two reads in one frame step only once.
    let (mut s, last) = ctx.data(|d| d.get_temp::<(Spring, f64)>(id))
        .unwrap_or((Spring { value: target, velocity: 0.0 }, now));
    let moving = if last != now { s.step(target, duration, dt) } else { s.value != target };
    if moving { ctx.request_repaint() }
    ctx.data_mut(|d| d.insert_temp(id, (s, now)));
    s.value
}

/// A spring for position, size and rotation.
pub fn travel(ctx: &Context, id: Id, target: f32, duration: f32) -> f32 {
    if !Theme::of(ctx).reduce_motion { return spring(ctx, id, target, duration) }
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, (Spring { value: target, velocity: 0.0 }, now)));
    target
}

/// Starts a spring somewhere other than its target, for things that appear.
pub fn start_at(ctx: &Context, id: Id, value: f32) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, (Spring { value, velocity: 0.0 }, now)));
}

/// Position of a critically damped spring from 0 to 1 after `t` seconds.
pub fn spring_at(t: f32, duration: f32) -> f32 {
    if t <= 0.0 { return 0.0 }
    let w = std::f32::consts::TAU / duration;
    1.0 - (1.0 + w * t) * (-w * t).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_settle_without_overshoot() {
        let mut s = Spring::default();
        let mut last = 0.0;
        let steps = (0..200).take_while(|_| { let moving = s.step(1.0, PRESS, 1.0 / 60.0); assert!(s.value >= last && s.value <= 1.0); last = s.value; moving }).count();
        assert_eq!(s.value, 1.0);
        assert!(steps < 30, "settled after {steps} frames");
        assert!(spring_at(PRESS, PRESS) > 0.98);
    }
}
