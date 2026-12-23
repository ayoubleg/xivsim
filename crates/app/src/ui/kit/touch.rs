//! Touch screens (docs/tech/web.md "Tactile"): a finger becomes what the interface and the fight already understand, so
//! no screen needs a second code path.
//!
//! - one finger outside the stick = the left mouse button (a tap clicks a control or targets, a drag turns the
//!   camera: the same messages `script.rs` writes, before Bevy's input systems read them);
//! - two fingers = a pinch: the change of distance is written as wheel notches (zoom);
//! - a finger that starts inside the stick zone (set by the fight's touch controls) drives the virtual stick:
//!   [`TouchMode::stick`] is what the movement keys / left pad stick would give (`game::control::TouchAxes`).
//!
//! Touch mode turns on at the first touch, with `--touch` (`?touch=1` in a browser), or when the browser reports
//! a coarse primary pointer or touch points without a mouse. [`Compact`] follows the viewport size independently.

use std::collections::VecDeque;

use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::input::{ButtonState, InputSystems};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow};
use super::input::{Device, Focus};

/// A pinch of this many screen points is one wheel notch.
const PINCH_PX_PER_NOTCH: f32 = 36.0;
/// Stick deflection (in radii) under which nothing moves.
const DEAD: f32 = 0.22;
/// The stick's direction is snapped to this many bearings (keeps the command rate of a keyboard, not of a wobbling thumb).
const STEPS: f32 = 24.0;

/// A finger that moves further than this (screen points) stops being a tap on a scrolling screen.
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
    /// The home board and pause pages scroll with a one-finger vertical drag.
    pub drag_scroll: bool,
    /// Drag of that finger in this frame (physical px, applied by the topmost scroller).
    pub drag: Vec2,
    /// Camera drag emitted as synthetic mouse motion this frame (physical pixels).
    pub orbit_delta: Vec2,
    scrolling: bool,
    travel: Vec2,
    horizontal: bool,
    /// the release of a press written this frame waits for the next one (a tap lasting one frame still clicks)
    release_pending: Option<TouchRelease>,
    clear_cursor: Option<Vec2>,
}

impl TouchMode {
    /// Simulated left clicks must never grab the desktop cursor or request pointer lock.
    pub(crate) fn emulates_mouse(&self) -> bool {
        self.mouse.is_some() || self.release_pending.is_some()
    }
}

#[derive(Clone, Copy)]
enum TouchRelease {
    At(Vec2),
    Canceled,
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
            .add_systems(Startup, (detect, update_compact))
            .add_systems(PreUpdate, (update_compact, emulate).before(InputSystems))
            .add_systems(PostUpdate, (hide_hints, touch_targets).before(bevy::ui::UiSystems::Prepare));
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
fn likely_touch(coarse: bool, touch_points: u32, mouse: bool) -> bool {
    coarse || (touch_points > 0 && !mouse)
}

#[cfg(target_arch = "wasm32")]
mod web {
    use bevy::prelude::*;
    use wasm_bindgen::{JsCast, JsValue};

    fn get(target: &JsValue, key: &str) -> Option<JsValue> {
        js_sys::Reflect::get(target, &key.into()).ok()
    }

    fn call(target: &JsValue, method: &str, arg: &str) -> Option<JsValue> {
        get(target, method)?.dyn_into::<js_sys::Function>().ok()?.call1(target, &arg.into()).ok()
    }

    fn size(target: &JsValue, width: &str, height: &str) -> Option<Vec2> {
        let w = get(target, width)?.as_f64()? as f32;
        let h = get(target, height)?.as_f64()? as f32;
        let size = Vec2::new(w, h);
        (size.is_finite() && size.min_element() > 0.0).then_some(size)
    }

    pub(super) fn touch_primary() -> bool {
        let Some(window) = web_sys::window() else { return false };
        let window: &JsValue = window.as_ref();
        let media = |query| call(window, "matchMedia", query).and_then(|v| get(&v, "matches")).and_then(|v| v.as_bool()).unwrap_or(false);
        let points = get(window, "navigator").and_then(|n| get(&n, "maxTouchPoints")).and_then(|n| n.as_f64()).unwrap_or(0.0) as u32;
        let mouse = media("(pointer: fine)") || media("(any-pointer: fine)") || media("(any-hover: hover)");
        super::likely_touch(media("(pointer: coarse)"), points, mouse)
    }

    pub(super) fn viewport_size() -> Option<Vec2> {
        let window = web_sys::window()?;
        size(window.as_ref(), "innerWidth", "innerHeight")
    }

    /// Winit converts canvas-relative CSS offsets with the reported device pixel ratio.
    pub(super) fn event_surface_size() -> Option<Vec2> {
        let window = web_sys::window()?;
        let document = get(window.as_ref(), "document")?;
        let canvas = call(&document, "getElementById", "xivsim")?;
        let dpr = window.device_pixel_ratio() as f32;
        (dpr.is_finite() && dpr > 0.0).then_some(size(&canvas, "clientWidth", "clientHeight")? * dpr)
    }
}

fn detect(mut mode: ResMut<TouchMode>) {
    mode.on |= crate::game::args::raw_args().iter().any(|a| a == "--touch");
    #[cfg(target_arch = "wasm32")]
    { mode.on |= web::touch_primary(); }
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
    let size = viewport_size(w);
    let want = Compact { on: is_compact(size), portrait: size.y > size.x };
    if *c != want {
        *c = want;
    }
}

fn viewport_size(w: &Window) -> Vec2 {
    #[cfg(target_arch = "wasm32")]
    if let Some(size) = web::viewport_size() {
        return size;
    }
    Vec2::new(w.width(), w.height())
}

#[cfg(any(test, target_arch = "wasm32"))]
fn event_scale(physical: Vec2, reported: Vec2, logical_scale: f32) -> Vec2 {
    if physical.min_element() > 0.0 && reported.min_element() > 0.0 {
        physical / reported * logical_scale
    } else {
        Vec2::splat(logical_scale)
    }
}

fn physical_touch_scale(w: &Window) -> Vec2 {
    #[cfg(target_arch = "wasm32")]
    if let Some(reported) = web::event_surface_size() {
        return event_scale(Vec2::new(w.physical_width() as f32, w.physical_height() as f32), reported, w.scale_factor());
    }
    Vec2::splat(w.scale_factor())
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
    mut focus: ResMut<Focus>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut moved: MessageWriter<CursorMoved>,
    mut motion: MessageWriter<MouseMotion>,
    mut wheel: MessageWriter<MouseWheel>,
    mut pending: Local<VecDeque<TouchInput>>,
) {
    if mode.drag != Vec2::ZERO {
        mode.drag = Vec2::ZERO;
    }
    if mode.orbit_delta != Vec2::ZERO {
        mode.orbit_delta = Vec2::ZERO;
    }
    let Ok((win, mut w)) = windows.single_mut() else { return };
    pending.extend(touches.read().filter(|t| t.window == win).copied());
    if !mode.on && !pending.is_empty() {
        mode.on = true;
    }
    let release = |kind, w: &mut Window, mode: &mut TouchMode, buttons: &mut MessageWriter<MouseButtonInput>| {
        let pos = match kind {
            TouchRelease::At(pos) => Some(pos),
            TouchRelease::Canceled => None,
        };
        w.set_physical_cursor_position(pos.map(|p| p.as_dvec2()));
        mode.clear_cursor = pos;
        buttons.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Released, window: win });
    };
    // A real mouse may have moved since the touch let go.
    if mode.clear_cursor.take().is_some_and(|pos| w.physical_cursor_position() == Some(pos)) {
        w.set_physical_cursor_position(None);
    }
    if let Some(kind) = mode.release_pending.take() {
        release(kind, &mut w, &mut mode, &mut buttons);
        // The pointer system samples one position per frame. Give this release
        // its own frame before a second tap can move the synthetic cursor.
        return;
    }
    if pending.is_empty() {
        return;
    }
    let scale = physical_touch_scale(&w);
    let screen_scale = (Vec2::new(w.physical_width() as f32, w.physical_height() as f32) / viewport_size(&w))
        .max(Vec2::splat(f32::EPSILON));
    let mut pressed_now = false;
    while let Some(t) = pending.pop_front() {
        let pos = t.position * scale;
        if t.phase != TouchPhase::Moved {
            info!("XIVSIM_INPUT touch {:?} id {} at ({:.0},{:.0})", t.phase, t.id, pos.x, pos.y);
        }
        match t.phase {
            TouchPhase::Started => {
                // Only the visible ring captures a new finger; nearby controls get normal pointer input.
                if let (Some((c, r)), None) = (mode.zone, mode.stick_id) {
                    if pos.distance(c) <= r {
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
                        mode.travel = Vec2::ZERO;
                        mode.horizontal = false;
                        focus.device = Device::Mouse;
                        focus.visible = false;
                        w.set_physical_cursor_position(Some(pos.as_dvec2()));
                        moved.write(CursorMoved { window: win, position: pos / w.scale_factor(), delta: None });
                        buttons.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Pressed, window: win });
                        pressed_now = true;
                    }
                    2 => {
                        // a second finger: the press turns into a pinch
                        mode.pinch = Some(((mode.fingers[0].1 - mode.fingers[1].1) / screen_scale).length());
                        if mode.mouse.take().is_some() {
                            if pressed_now {
                                mode.release_pending = Some(TouchRelease::Canceled);
                            } else {
                                release(TouchRelease::Canceled, &mut w, &mut mode, &mut buttons);
                            }
                            break;
                        }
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
                    let d = ((mode.fingers[0].1 - mode.fingers[1].1) / screen_scale).length();
                    // fingers apart = closer camera (wheel up)
                    wheel.write(MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y: (d - last) / PINCH_PX_PER_NOTCH, window: win, phase: TouchPhase::Moved });
                    mode.pinch = Some(d);
                } else if mode.mouse == Some(t.id) && mode.drag_scroll {
                    mode.travel += delta / screen_scale;
                    if mode.scrolling {
                        mode.drag += delta;
                    } else if mode.horizontal || (mode.travel.x.abs() > SLOP && mode.travel.x.abs() > mode.travel.y.abs()) {
                        // Let a horizontal slider follow the finger, even inside a scrolling page.
                        mode.horizontal = true;
                        w.set_physical_cursor_position(Some(pos.as_dvec2()));
                        moved.write(CursorMoved { window: win, position: pos / w.scale_factor(), delta: Some(delta / w.scale_factor()) });
                    } else if mode.travel.y.abs() > SLOP {
                        // not a tap any more: the press is cancelled off-screen (no click), the drag scrolls
                        mode.scrolling = true;
                        mode.drag = mode.travel * screen_scale;
                        if pressed_now {
                            mode.release_pending = Some(TouchRelease::Canceled);
                        } else {
                            release(TouchRelease::Canceled, &mut w, &mut mode, &mut buttons);
                        }
                        break;
                    }
                } else if mode.mouse == Some(t.id) {
                    w.set_physical_cursor_position(Some(pos.as_dvec2()));
                    moved.write(CursorMoved { window: win, position: pos / w.scale_factor(), delta: Some(delta / w.scale_factor()) });
                    mode.orbit_delta += delta;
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
                if mode.fingers.len() < 2 {
                    mode.pinch = None;
                }
                if mode.mouse == Some(t.id) {
                    mode.mouse = None;
                    if mode.scrolling {
                        mode.scrolling = false;
                    } else {
                        let kind = if t.phase == TouchPhase::Canceled { TouchRelease::Canceled } else { TouchRelease::At(pos) };
                        if pressed_now {
                            mode.release_pending = Some(kind);
                        } else {
                            release(kind, &mut w, &mut mode, &mut buttons);
                        }
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::MessageCursor;

    fn touch_app() -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<TouchMode>()
            .init_resource::<Focus>()
            .add_message::<TouchInput>()
            .add_message::<MouseButtonInput>()
            .add_message::<CursorMoved>()
            .add_message::<MouseMotion>()
            .add_message::<MouseWheel>()
            .add_systems(PreUpdate, emulate);
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        (app, window)
    }

    fn send_touch(app: &mut App, window: Entity, id: u64, phase: TouchPhase, position: Vec2) {
        app.world_mut().resource_mut::<Messages<TouchInput>>().write(TouchInput { phase, position, window, force: None, id });
    }

    #[test]
    fn a_vertical_swipe_scrolls_one_frame_and_the_next_fight_drag_rotates() {
        let (mut app, window) = touch_app();
        app.world_mut().resource_mut::<TouchMode>().drag_scroll = true;
        let pos = Vec2::new(120.0, 350.0);
        send_touch(&mut app, window, 1, TouchPhase::Started, pos);
        app.update();
        let shift = Vec2::new(5.0, -70.0);
        send_touch(&mut app, window, 1, TouchPhase::Moved, pos + shift);
        app.update();
        let mode = app.world().resource::<TouchMode>();
        assert_eq!(mode.drag, shift);
        assert_eq!(mode.orbit_delta, Vec2::ZERO);
        send_touch(&mut app, window, 1, TouchPhase::Ended, pos + shift);
        app.update();
        assert_eq!(app.world().resource::<TouchMode>().drag, Vec2::ZERO);
        app.world_mut().resource_mut::<TouchMode>().drag_scroll = false;
        send_touch(&mut app, window, 2, TouchPhase::Started, pos);
        app.update();
        send_touch(&mut app, window, 2, TouchPhase::Moved, pos + shift);
        app.update();
        let mode = app.world().resource::<TouchMode>();
        assert_eq!(mode.drag, Vec2::ZERO);
        assert_eq!(mode.orbit_delta, shift);
    }

    #[test]
    fn a_horizontal_drag_on_a_scroll_page_stays_with_its_slider() {
        let (mut app, window) = touch_app();
        app.world_mut().resource_mut::<TouchMode>().drag_scroll = true;
        let start = Vec2::new(40.0, 250.0);
        send_touch(&mut app, window, 3, TouchPhase::Started, start);
        app.update();
        for offset in [Vec2::new(30.0, 1.0), Vec2::new(100.0, 35.0)] {
            send_touch(&mut app, window, 3, TouchPhase::Moved, start + offset);
            app.update();
            let mode = app.world().resource::<TouchMode>();
            assert_eq!(mode.drag, Vec2::ZERO);
            assert_eq!(mode.orbit_delta, Vec2::ZERO);
            assert_eq!(app.world().get::<Window>(window).unwrap().cursor_position(), Some(start + offset));
        }
    }

    #[test]
    fn a_touchscreen_with_a_mouse_does_not_switch_at_boot() {
        assert!(likely_touch(true, 0, false));
        assert!(likely_touch(false, 5, false));
        assert!(!likely_touch(false, 5, true));
        assert!(!likely_touch(false, 0, false));
    }

    #[test]
    fn touch_coordinates_follow_canvas_backing_pixels_when_reported_dpr_is_capped() {
        let actual = Vec2::new(390.0, 780.0);
        let reported = Vec2::new(260.0, 520.0);
        let logical_scale = 2.0;
        assert_eq!(Vec2::new(65.0, 130.0) * event_scale(actual, reported, logical_scale), actual * 0.5);
        assert_eq!(event_scale(actual, actual, logical_scale), Vec2::splat(logical_scale));
    }

    #[test]
    fn two_quick_taps_keep_their_own_cursor_positions() {
        let (mut app, window) = touch_app();
        let mut cursor = MessageCursor::<MouseButtonInput>::default();
        let first = Vec2::new(40.0, 50.0);
        let second = Vec2::new(120.0, 150.0);
        for (id, pos) in [(1, first), (2, second)] {
            send_touch(&mut app, window, id, TouchPhase::Started, pos);
            send_touch(&mut app, window, id, TouchPhase::Ended, pos);
        }
        for (state, pos) in [(ButtonState::Pressed, first), (ButtonState::Released, first),
                             (ButtonState::Pressed, second), (ButtonState::Released, second)] {
            app.update();
            let world = app.world();
            assert_eq!(cursor.read(world.resource::<Messages<MouseButtonInput>>()).map(|m| m.state).collect::<Vec<_>>(), [state]);
            assert!(world.resource::<TouchMode>().on);
            let window = world.get::<Window>(window).unwrap();
            assert_eq!(window.cursor_position(), Some(pos));
        }
    }

    #[test]
    fn cancellation_releases_off_the_ui() {
        let (mut app, window) = touch_app();
        let pos = Vec2::new(40.0, 50.0);
        send_touch(&mut app, window, 1, TouchPhase::Started, pos);
        send_touch(&mut app, window, 1, TouchPhase::Canceled, pos);
        app.update();
        assert_eq!(app.world().get::<Window>(window).unwrap().cursor_position(), Some(pos));
        app.update();
        assert_eq!(app.world().get::<Window>(window).unwrap().cursor_position(), None);
        let mut cursor = MessageCursor::<MouseButtonInput>::default();
        assert_eq!(cursor.read(app.world().resource::<Messages<MouseButtonInput>>()).last().unwrap().state, ButtonState::Released);
    }

    #[test]
    fn stick_only_captures_fingers_that_start_inside_its_ring() {
        let (mut app, window) = touch_app();
        let centre = Vec2::new(100.0, 100.0);
        app.world_mut().resource_mut::<TouchMode>().zone = Some((centre, 40.0));
        let outside = centre + Vec2::new(50.0, 0.0);
        send_touch(&mut app, window, 1, TouchPhase::Started, outside);
        app.update();
        let mode = app.world().resource::<TouchMode>();
        assert_eq!(mode.stick_id, None);
        assert_eq!(mode.mouse, Some(1));

        let inside = centre + Vec2::new(30.0, 0.0);
        send_touch(&mut app, window, 1, TouchPhase::Moved, inside);
        send_touch(&mut app, window, 2, TouchPhase::Started, inside);
        send_touch(&mut app, window, 2, TouchPhase::Moved, outside);
        app.update();
        let mode = app.world().resource::<TouchMode>();
        assert_eq!(mode.mouse, Some(1));
        assert_eq!(mode.stick_id, Some(2));
        assert_eq!(mode.stick, Vec2::X);
    }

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
