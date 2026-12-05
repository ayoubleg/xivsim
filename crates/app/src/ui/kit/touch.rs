//! Touch screens (docs/tech/web.md "Tactile"): a finger becomes what the interface and the fight already understand, so
//! no screen needs a second code path.
//!
//! - one finger outside the stick = the left mouse button (a tap clicks a control or targets, a drag turns the
//!   camera: the same messages `script.rs` writes, before Bevy's input systems read them);
//! - two fingers = a pinch: the change of distance is written as wheel notches (zoom);
//! - a finger that starts inside the stick zone (set by the fight's touch controls) drives the virtual stick:
//!   [`TouchMode::stick`] is what the movement keys / left pad stick would give (`game::control::TouchAxes`).
//!
//! Touch mode turns on at the first touch, with `--touch` (`?touch=1` in a browser), or when the browser says its main
//! pointer is coarse. [`Compact`] is the narrow-window layout switch (phone sizes), independent of touch.

use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::input::{ButtonState, InputSystems};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow};

/// A pinch of this many physical pixels is one wheel notch.
const PINCH_PX_PER_NOTCH: f32 = 36.0;
/// A finger may start the stick this far (in stick radii) from its centre.
const GRAB: f32 = 1.5;
/// Stick deflection (in radii) under which nothing moves.
const DEAD: f32 = 0.22;
/// The stick's direction is snapped to this many bearings (keeps the command rate of a keyboard, not of a wobbling thumb).
const STEPS: f32 = 24.0;

/// A finger that moves further than this (physical px) stops being a tap on a scrolling screen.
const SLOP: f32 = 10.0;

/// Windows narrower than this (logical px, before the interface scale), or shorter than [`COMPACT_H`], use the compact layout.
pub const COMPACT_W: f32 = 900.0;
pub const COMPACT_H: f32 = 520.0;

#[derive(Resource, Default)]
pub struct TouchMode {
    /// a touch screen is in use: the virtual stick and the menu button are shown
    pub on: bool,
    /// stick zone, set each frame by the fight's touch controls: centre and radius in physical pixels
    pub zone: Option<(Vec2, f32)>,
    /// stick deflection as seen on screen (x right, y down, length <= 1), for drawing the knob
    pub knob: Vec2,
    /// what the stick commands (x right, y forward; zero in the dead zone, direction snapped)
    pub stick: Vec2,
    stick_id: Option<u64>,
    fingers: Vec<(u64, Vec2)>,
    /// the finger that stands for the mouse button, if any (id)
    mouse: Option<u64>,
    pinch: Option<f32>,
    /// a screen without a camera (the home board) scrolls with a one-finger drag: the drag is kept here, not clicked
    pub drag_scroll: bool,
    /// drag of that finger since the last frame (physical px, taken by the screen that scrolls)
    pub drag: Vec2,
    scrolling: bool,
    travel: f32,
    /// the release of a press written this frame waits for the next one (a tap lasting one frame still clicks)
    release_pending: bool,
    clear_cursor: bool,
}

/// Narrow window layout (phones): set from the window's logical size.
#[derive(Resource, Default, Clone, Copy, PartialEq, Debug)]
pub struct Compact {
    pub on: bool,
    pub portrait: bool,
}

/// True for a logical window size that gets the compact layout.
pub fn is_compact(win: Vec2) -> bool {
    win.x < COMPACT_W || win.y < COMPACT_H
}

pub struct TouchPlugin;

impl Plugin for TouchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TouchMode>()
            .init_resource::<Compact>()
            .add_systems(Startup, detect)
            .add_systems(PreUpdate, (update_compact, emulate).before(InputSystems))
            .add_systems(PostUpdate, (hide_hints, touch_targets).before(bevy::ui::UiSystems::Prepare));
    }
}

fn coarse_pointer() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        // `window.matchMedia('(pointer: coarse)').matches`, through js_sys only (no extra web-sys feature)
        use wasm_bindgen::JsCast;
        let win = js_sys::global();
        let call = js_sys::Reflect::get(&win, &"matchMedia".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        call.and_then(|f| f.call1(&win, &"(pointer: coarse)".into()).ok())
            .and_then(|m| js_sys::Reflect::get(&m, &"matches".into()).ok())
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

fn detect(mut mode: ResMut<TouchMode>) {
    mode.on = coarse_pointer() || crate::game::args::raw_args().iter().any(|a| a == "--touch");
}

/// The key hints mean nothing on a touch screen and take a line of a small one: out of the layout.
fn hide_hints(mode: Res<TouchMode>, compact: Res<Compact>, mut bar: Query<&mut Node, With<super::widgets::HintBar>>) {
    let d = if mode.on || compact.on { Display::None } else { Display::Flex };
    for mut n in &mut bar {
        if n.display != d {
            n.display = d;
        }
    }
}

/// Controls are at least `Theme::touch_min` tall on a touch screen / in a narrow window (buttons, selectors, tabs).
fn touch_targets(
    mode: Res<TouchMode>,
    compact: Res<Compact>,
    theme: Res<super::Theme>,
    mut nodes: Query<&mut Node, (With<super::Hit>, With<super::widgets::LookSet>)>,
    sels: Query<&super::dropdown::SelectorParts>,
    mut arrows: Query<&mut Node, Without<super::Hit>>,
) {
    let touch = mode.on || compact.on;
    let want = if touch { px(theme.touch_min) } else { Val::Auto };
    for mut n in &mut nodes {
        if n.min_height != want && n.height == Val::Auto {
            n.min_height = want;
        }
    }
    // the arrows of a selector are touch targets of their own (the selector stretches them to its height)
    let w = if touch { px(theme.touch_min) } else { Val::Auto };
    for p in &sels {
        for e in [p.left, p.right] {
            if let Ok(mut n) = arrows.get_mut(e) {
                if n.min_width != w {
                    n.min_width = w;
                }
            }
        }
    }
}

fn update_compact(windows: Query<&Window, With<PrimaryWindow>>, mut c: ResMut<Compact>) {
    let Ok(w) = windows.single() else { return };
    let want = Compact { on: is_compact(Vec2::new(w.width(), w.height())), portrait: w.height() > w.width() };
    if *c != want {
        *c = want;
    }
}

/// The stick's output for a finger at `pos` (physical px) around `centre` with `radius`: (knob on screen, command).
fn stick_of(pos: Vec2, centre: Vec2, radius: f32) -> (Vec2, Vec2) {
    let v = (pos - centre) / radius.max(1.0);
    let knob = if v.length() > 1.0 { v.normalize() } else { v };
    if v.length() < DEAD {
        return (knob, Vec2::ZERO);
    }
    let step = std::f32::consts::TAU / STEPS;
    let a = (v.y.atan2(v.x) / step).round() * step;
    // screen y down = backward; rounded so a straight line is exactly (0, 1) (the facing code tests for it)
    let r = |x: f32| (x * 1000.0).round() / 1000.0;
    (knob, Vec2::new(r(a.cos()), r(-a.sin())))
}

#[allow(clippy::too_many_arguments)]
fn emulate(
    mut touches: MessageReader<TouchInput>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut mode: ResMut<TouchMode>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut moved: MessageWriter<CursorMoved>,
    mut motion: MessageWriter<MouseMotion>,
    mut wheel: MessageWriter<MouseWheel>,
) {
    let Ok((win, mut w)) = windows.single_mut() else { return };
    let scale = w.scale_factor();
    let release = |buttons: &mut MessageWriter<MouseButtonInput>| {
        buttons.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Released, window: win });
    };
    // what the last frame left open
    if mode.clear_cursor {
        mode.clear_cursor = false;
        w.set_physical_cursor_position(None);
    }
    if mode.release_pending {
        mode.release_pending = false;
        release(&mut buttons);
        mode.clear_cursor = true;
    }
    let mut pressed_now = false;
    for t in touches.read() {
        mode.on = true;
        let pos = t.position * scale;
        if t.phase != TouchPhase::Moved {
            info!("XIVSIM_INPUT touch {:?} id {} at ({:.0},{:.0})", t.phase, t.id, pos.x, pos.y);
        }
        match t.phase {
            TouchPhase::Started => {
                if let (Some((c, r)), None) = (mode.zone, mode.stick_id) {
                    if pos.distance(c) <= r * GRAB {
                        mode.stick_id = Some(t.id);
                        (mode.knob, mode.stick) = stick_of(pos, c, r);
                        continue;
                    }
                }
                mode.fingers.retain(|f| f.0 != t.id);
                mode.fingers.push((t.id, pos));
                match mode.fingers.len() {
                    1 => {
                        mode.mouse = Some(t.id);
                        mode.scrolling = false;
                        mode.travel = 0.0;
                        w.set_physical_cursor_position(Some(pos.as_dvec2()));
                        moved.write(CursorMoved { window: win, position: t.position, delta: None });
                        buttons.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Pressed, window: win });
                        pressed_now = true;
                    }
                    2 => {
                        // a second finger: the press turns into a pinch
                        if mode.mouse.take().is_some() {
                            if pressed_now {
                                mode.release_pending = true;
                            } else {
                                release(&mut buttons);
                            }
                        }
                        w.set_physical_cursor_position(None);
                        mode.pinch = Some(mode.fingers[0].1.distance(mode.fingers[1].1));
                    }
                    _ => {}
                }
            }
            TouchPhase::Moved => {
                if mode.stick_id == Some(t.id) {
                    if let Some((c, r)) = mode.zone {
                        (mode.knob, mode.stick) = stick_of(pos, c, r);
                    }
                    continue;
                }
                let Some(i) = mode.fingers.iter().position(|f| f.0 == t.id) else { continue };
                let delta = pos - mode.fingers[i].1;
                mode.fingers[i].1 = pos;
                if let (Some(last), true) = (mode.pinch, mode.fingers.len() >= 2) {
                    let d = mode.fingers[0].1.distance(mode.fingers[1].1);
                    // fingers apart = closer camera (wheel up)
                    wheel.write(MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y: (d - last) / PINCH_PX_PER_NOTCH, window: win, phase: TouchPhase::Moved });
                    mode.pinch = Some(d);
                } else if mode.mouse == Some(t.id) && mode.drag_scroll {
                    mode.travel += delta.length();
                    if mode.scrolling {
                        mode.drag += delta;
                    } else if mode.travel > SLOP {
                        // not a tap any more: the press is cancelled off-screen (no click), the drag scrolls
                        mode.scrolling = true;
                        mode.drag += delta;
                        w.set_physical_cursor_position(None);
                        release(&mut buttons);
                        mode.clear_cursor = true;
                    }
                } else if mode.mouse == Some(t.id) {
                    w.set_physical_cursor_position(Some(pos.as_dvec2()));
                    moved.write(CursorMoved { window: win, position: t.position, delta: Some(delta / scale) });
                    motion.write(MouseMotion { delta });
                }
            }
            TouchPhase::Ended | TouchPhase::Canceled => {
                if mode.stick_id == Some(t.id) {
                    mode.stick_id = None;
                    mode.stick = Vec2::ZERO;
                    mode.knob = Vec2::ZERO;
                    continue;
                }
                mode.fingers.retain(|f| f.0 != t.id);
                if mode.mouse == Some(t.id) {
                    mode.mouse = None;
                    if mode.scrolling {
                        mode.scrolling = false;
                    } else if pressed_now {
                        mode.release_pending = true;
                    } else {
                        release(&mut buttons);
                        mode.clear_cursor = true;
                    }
                }
                if mode.fingers.len() < 2 {
                    mode.pinch = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_has_a_dead_zone_and_snapped_bearings() {
        let c = Vec2::new(100.0, 100.0);
        assert_eq!(stick_of(c + Vec2::new(5.0, 0.0), c, 50.0).1, Vec2::ZERO);
        // straight up on screen = forward, exactly
        assert_eq!(stick_of(c + Vec2::new(0.0, -40.0), c, 50.0).1, Vec2::new(0.0, 1.0));
        assert_eq!(stick_of(c + Vec2::new(40.0, 0.0), c, 50.0).1, Vec2::new(1.0, 0.0));
        // the knob stays on the ring
        assert!(stick_of(c + Vec2::new(300.0, 0.0), c, 50.0).0.length() <= 1.0 + 1e-6);
        // a bearing a few degrees off a diagonal snaps onto the 15-degree grid
        let (_, s) = stick_of(c + Vec2::new(30.0, -33.0), c, 50.0);
        assert!((s.length() - 1.0).abs() < 1e-2);
    }

    #[test]
    fn compact_is_for_phone_sized_windows() {
        assert!(is_compact(Vec2::new(812.0, 375.0)));
        assert!(is_compact(Vec2::new(375.0, 812.0)));
        assert!(!is_compact(Vec2::new(1280.0, 720.0)));
        assert!(!is_compact(Vec2::new(1024.0, 576.0)));
    }
}
