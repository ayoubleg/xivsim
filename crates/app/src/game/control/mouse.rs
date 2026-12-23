//! A camera gesture starts on the scene, after the HUD has consumed its own
//! presses. A held button without a fresh press (e.g. after Alt-Tab) cannot
//! start a gesture or recapture the cursor.
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow, WindowFocused};

use super::{Rig, SELECT_DRAG_PX};
use crate::shell::Screen;

#[derive(Default)]
pub(super) struct Orbit {
    held: [bool; 2],
    origin: Option<Vec2>,
    travel: Vec2,
    pub(super) dragged: bool,
}

impl Orbit {
    pub(super) fn sample(
        &mut self,
        buttons: &ButtonInput<MouseButton>,
        bindings: [MouseButton; 2],
        window: &Window,
        delta: Vec2,
    ) -> [bool; 2] {
        let fresh = bindings.map(|b| buttons.just_pressed(b));
        let held = std::array::from_fn(|i| {
            window.focused && buttons.pressed(bindings[i]) && (fresh[i] || self.held[i])
        });
        if !held.contains(&true) {
            *self = Self::default();
        } else if !(0..2).any(|i| held[i] && self.held[i] && !fresh[i]) {
            // Discard raw motion from before the press in this frame.
            self.origin = window.cursor_position();
            self.travel = Vec2::ZERO;
            self.dragged = false;
        } else if !self.dragged {
            // At a confined window edge only raw relative movement continues.
            self.travel += delta / window.scale_factor();
            self.dragged = self.travel.length() >= SELECT_DRAG_PX
                || self
                    .origin
                    .zip(window.cursor_position())
                    .is_some_and(|(a, b)| a.distance(b) >= SELECT_DRAG_PX);
        }
        self.held = held;
        held
    }

    fn grab(&self, lock_only: bool) -> CursorGrabMode {
        if !self.held.contains(&true) {
            CursorGrabMode::None
        } else if !lock_only {
            // Confine immediately, leaving the pointer visible for targeting clicks.
            CursorGrabMode::Confined
        } else if self.dragged {
            // Web and macOS support locking, which freezes absolute coordinates.
            // Wait for a drag so ordinary clicks still select a target.
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        }
    }
}

/// Runs outside the fight schedule so leaving the fight also releases the
/// grab. Bevy's window backend applies changed CursorOptions in Last.
pub(crate) fn confine(
    screen: Res<Screen>,
    mut rig: ResMut<Rig>,
    mut windows: Query<(Entity, &Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut focus: MessageReader<WindowFocused>,
    mut ours: Local<bool>,
    mut scripted: Local<Option<bool>>,
) {
    let Ok((id, window, mut cursor)) = windows.single_mut() else {
        return;
    };
    let lost = focus.read().any(|e| e.window == id && !e.focused);
    if lost || !window.focused || *screen != Screen::Fight {
        if rig.mouse.held.contains(&true) {
            rig.mouse = Orbit::default();
        }
    }
    let lock_only = cfg!(any(target_arch = "wasm32", target_os = "macos"));
    let want = if rig.top {
        CursorGrabMode::None
    } else {
        rig.mouse.grab(lock_only)
    };
    if want == CursorGrabMode::None {
        if *ours {
            cursor.grab_mode = CursorGrabMode::None;
            *ours = false;
        }
    } else if cursor.grab_mode == CursorGrabMode::None
        && !*scripted.get_or_insert_with(|| {
            crate::game::args::raw_args()
                .iter()
                .any(|s| s == "--input-script")
        })
    {
        cursor.grab_mode = want;
        *ours = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BOTH: [MouseButton; 2] = [MouseButton::Left, MouseButton::Right];

    fn window() -> Window {
        let mut window = Window {
            focused: true,
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(10.0, 20.0)));
        window
    }

    #[test]
    fn selection_click_suppresses_orbit_until_drag() {
        let mut w = window();
        let mut orbit = Orbit::default();
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Left);
        orbit.sample(&buttons, BOTH, &w, Vec2::splat(125.0));
        assert_eq!(orbit.grab(false), CursorGrabMode::Confined);
        assert_eq!(orbit.grab(true), CursorGrabMode::None);
        assert!(!orbit.dragged);
        buttons.clear();
        for (x, dragged) in [(14.0, false), (15.0, true), (10.0, true)] {
            w.set_cursor_position(Some(Vec2::new(x, 20.0)));
            orbit.sample(&buttons, BOTH, &w, Vec2::ZERO);
            assert_eq!(orbit.dragged, dragged);
        }
        assert_eq!(orbit.grab(true), CursorGrabMode::Locked);
        buttons.release(MouseButton::Left);
        orbit.sample(&buttons, BOTH, &w, Vec2::ZERO);
        assert_eq!(orbit.grab(true), CursorGrabMode::None);
        assert!(!orbit.dragged);
    }

    #[test]
    fn held_at_edge_keeps_rotating_until_the_last_bound_button_is_released() {
        for binding in [BOTH, [MouseButton::Back, MouseButton::Middle]] {
            for first in [0, 1] {
                let mut w = window();
                w.set_cursor_position(Some(Vec2::ZERO));
                let mut orbit = Orbit::default();
                let mut buttons = ButtonInput::default();
                buttons.press(binding[first]);
                orbit.sample(&buttons, binding, &w, Vec2::ZERO);
                buttons.clear();
                orbit.sample(&buttons, binding, &w, -Vec2::X * 5.0);
                assert!(orbit.dragged);
                buttons.press(binding[1 - first]);
                assert_eq!(orbit.sample(&buttons, binding, &w, Vec2::ZERO), [true; 2]);
                buttons.clear();
                buttons.release(binding[first]);
                orbit.sample(&buttons, binding, &w, Vec2::ZERO);
                assert_eq!(orbit.grab(false), CursorGrabMode::Confined);
                buttons.release(binding[1 - first]);
                orbit.sample(&buttons, binding, &w, Vec2::ZERO);
                assert_eq!(orbit.grab(false), CursorGrabMode::None);
            }
        }
    }

    #[test]
    fn the_hud_and_stale_buttons_cannot_start_a_camera_gesture() {
        let mut orbit = Orbit::default();
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Right);
        buttons.reset(MouseButton::Right);
        let mut w = window();
        assert_eq!(orbit.sample(&buttons, BOTH, &w, Vec2::X), [false; 2]);
        buttons.press(MouseButton::Left);
        assert_eq!(orbit.sample(&buttons, BOTH, &w, Vec2::ZERO), [true, false]);
        buttons.clear();
        w.focused = false;
        assert_eq!(orbit.sample(&buttons, BOTH, &w, Vec2::ZERO), [false; 2]);
        w.focused = true;
        assert_eq!(orbit.sample(&buttons, BOTH, &w, Vec2::X), [false; 2]);
    }

    #[test]
    fn window_component_releases_on_blur_or_screen_exit() {
        let mut app = App::new();
        app.insert_resource(Screen::Fight)
            .init_resource::<Rig>()
            .add_message::<WindowFocused>()
            .add_systems(PostUpdate, confine);
        let id = app
            .world_mut()
            .spawn((window(), PrimaryWindow, CursorOptions::default()))
            .id();
        let grab = |app: &App| app.world().get::<CursorOptions>(id).unwrap().grab_mode;
        for button in [0, 1] {
            let mut r = app.world_mut().resource_mut::<Rig>();
            r.mouse.held[button] = true;
            r.mouse.dragged = true;
            app.update();
            assert_ne!(grab(&app), CursorGrabMode::None);
            if button == 0 {
                app.world_mut().write_message(WindowFocused {
                    window: id,
                    focused: false,
                });
            } else {
                app.world_mut().insert_resource(Screen::Home);
            }
            app.update();
            assert_eq!(grab(&app), CursorGrabMode::None);
            app.update();
            assert_eq!(grab(&app), CursorGrabMode::None);
        }
    }
}
