//! Pointer, keyboard and gamepad for the interface, written on plain Bevy UI data (no picking backend, no
//! `bevy_input_focus`: neither feature is enabled in the app, and the kit needs its own rules anyway):
//!
//! - **pointer**: hit test of the [`Hit`] nodes against the cursor, top-most first along `UiStack` (same test as
//!   bevy_ui's own `ui_focus_system`), hover / press / click ([`Activate`]) and drags ([`DragMsg`]). A press that
//!   lands on the interface (any [`UiBlock`] node) is taken away from the fight's camera controls (the mouse button is
//!   reset in `ButtonInput`, the wheel is zeroed), so clicking a panel never turns the camera.
//! - **focus**: one focused node ([`Focus`]), moved by Tab / arrows / D-pad (spatial navigation on the computed
//!   rectangles), activated by Enter / Space / A, left with Escape / B. F7 and the D-pad enter the combat HUD.
//!   Space stays available for jumping there. Enter activates the focused control.
//! - **reticle**: four corner brackets that slide to the focused node (Signal focus indicator), visible while the
//!   keyboard or the pad drives the focus.
//! - **device**: the last device used (keyboard, mouse, pad) picks the glyphs of the hint bar.
//!
//! The keys the interface consumes are cleared from `ButtonInput<KeyCode>` before the fight's input system reads them
//! (this runs in `PreUpdate`, after Bevy's input systems).

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, UiStack};
use bevy::window::PrimaryWindow;

/// A node that reacts to the pointer (hover, press, click).
#[derive(Component, Default)]
pub struct Hit;

/// A node the keyboard / pad focus can land on. `layer`: only the highest layer present takes focus (modals).
#[derive(Component, Default, Clone, Copy)]
pub struct Focusable {
    pub layer: u8,
}

/// Interface surface: a press on it does not reach the 3D scene.
#[derive(Component, Default)]
pub struct UiBlock;

/// Pointer presses on this node start a drag ([`DragMsg`]) instead of a click.
#[derive(Component, Default)]
pub struct Draggable;

/// With focus, Left / Right send [`StepMsg`] (selectors, timeline cursor) instead of moving the focus.
#[derive(Component, Default)]
pub struct Steps;

/// Not usable: no hover, no activation (shown dimmed by its widget).
#[derive(Component, Default)]
pub struct Disabled;

/// Interaction state of a [`Hit`] node, for its look.
#[derive(Component, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Interact {
    pub hover: bool,
    pub down: bool,
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Mouse,
    Keyboard,
    Pad,
}

#[derive(Resource, Default)]
pub struct Pointer {
    /// cursor, physical pixels
    pub phys: Option<Vec2>,
    pub hovered: Option<Entity>,
    pub pressed: Option<Entity>,
    /// the cursor is over the interface
    pub over_ui: bool,
    /// a press that started on the interface is held
    captured: bool,
    drag_last: Option<Vec2>,
    pub hover_since: f64,
}

#[derive(Resource, Default)]
pub struct Focus {
    pub entity: Option<Entity>,
    /// keyboard / pad focus (reticle shown)
    pub visible: bool,
    pub device: Device,
    /// set by a screen to put the focus somewhere (applied once the node is laid out)
    pub request: Option<Entity>,
}

/// A node was clicked or activated with Enter / Space / A.
#[derive(Message, Clone, Copy, Debug)]
pub struct Activate(pub Entity);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragPhase {
    Start,
    Move,
    End,
}

/// Drag of a [`Draggable`] node; `pos` = cursor in UI units (logical, before `UiScale`), relative to the window.
#[derive(Message, Clone, Copy, Debug)]
pub struct DragMsg {
    pub entity: Entity,
    pub phase: DragPhase,
    pub pos: Vec2,
}

/// Left (-1) / Right (+1) on a focused [`Steps`] node (Shift: big step, `big` = true).
#[derive(Message, Clone, Copy, Debug)]
pub struct StepMsg {
    pub entity: Entity,
    pub dir: i32,
    pub big: bool,
}

/// Navigation commands not tied to a node.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMsg {
    /// Escape / B with nothing focused (close the top layer, leave the fight...)
    Back,
    /// previous / next tab or section ([ ] / LB RB)
    TabPrev,
    TabNext,
}

/// The interface owns the keyboard this frame (a text field, a modal, a screen without a fight).
#[derive(Resource, Default)]
pub struct KeyboardOwner {
    /// no fight underneath: arrows and Enter always drive the interface
    pub menu_screen: bool,
    /// in the fight Tab cycles the targets (as in the game): the interface is entered with F7 / the D-pad instead,
    /// and Tab moves the focus only once it is inside the interface
    pub tab_targets: bool,
}

impl KeyboardOwner {
    /// A player clicking the host's transport has not entered UI navigation.
    /// Menus, overlays, open selectors and text fields still own their input.
    fn fight_shortcuts(&self, layer: Option<u8>, typing: bool, dropdown: bool) -> bool {
        self.tab_targets && !self.menu_screen && layer.unwrap_or(0) == 0 && !typing && !dropdown
    }
}

/// What a screen waiting for "press a key" got (the key bindings screen, `ui::keys::screen`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captured {
    /// a key (canonical code) and the modifiers held with it ([`crate::ui::keys::CTRL`]...)
    Key(KeyCode, u8),
    /// Escape
    Cancel,
    /// Backspace / Delete
    Clear,
}

/// A screen asks for the next key: while `active` the keys are read here and taken away from the rest of the interface and
/// the fight (so Escape does not close the menu and the key does not also play its action).
#[derive(Resource, Default)]
pub struct KeyCapture {
    pub active: bool,
    pub got: Option<Captured>,
    /// a modifier went down alone: it becomes the binding if it comes up without another key
    modifier: Option<KeyCode>,
}

fn capture_key(mut cap: ResMut<KeyCapture>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    if !cap.active {
        cap.modifier = None;
        return;
    }
    use crate::ui::keys::{canon, is_clear_key, mods_held, modifier_of};
    let down: Vec<KeyCode> = keys.get_just_pressed().copied().collect();
    for c in &down {
        keys.clear_just_pressed(*c);
    }
    let mut got = None;
    for c in down {
        if c == KeyCode::Escape {
            got = Some(Captured::Cancel);
        } else if is_clear_key(c) {
            got = Some(Captured::Clear);
        } else if modifier_of(c).is_some() {
            if got.is_none() {
                cap.modifier = Some(canon(c));
            }
        } else if got.is_none() {
            cap.modifier = None;
            got = Some(Captured::Key(c, mods_held(&keys)));
        }
    }
    if got.is_none() {
        if let Some(m) = cap.modifier {
            if keys.any_just_released([m, match m {
                KeyCode::ShiftLeft => KeyCode::ShiftRight,
                KeyCode::ControlLeft => KeyCode::ControlRight,
                _ => KeyCode::AltRight,
            }]) {
                got = Some(Captured::Key(m, 0));
            }
        }
    }
    if got.is_some() {
        cap.got = got;
        cap.active = false;
        cap.modifier = None;
    }
}

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Pointer>()
            .init_resource::<Focus>()
            .init_resource::<KeyCapture>()
            .init_resource::<KeyboardOwner>()
            .add_message::<Activate>()
            .add_message::<DragMsg>()
            .add_message::<StepMsg>()
            .add_message::<NavMsg>()
            .add_systems(Startup, spawn_reticle)
            .add_systems(PreUpdate, (capture_key, pointer, keys_and_pad).chain().after(InputSystems).after(bevy_egui::EguiPreUpdateSet::ProcessInput)
                .after(crate::plugin_ui::consume_escape)
                .run_if(|hold: Option<Res<crate::game::LoadHold>>| !hold.is_some_and(|h| h.0)))
            .add_systems(PostUpdate, (interact_states, reticle).after(bevy::ui::UiSystems::Layout));
    }
}

/// Logical rectangle (min, size) of a node in UI units.
pub fn rect_of(node: &ComputedNode, tf: &UiGlobalTransform) -> (Vec2, Vec2) {
    let k = node.inverse_scale_factor();
    let size = node.size() * k;
    let centre = tf.affine().translation * k;
    (centre - size * 0.5, size)
}

#[allow(clippy::too_many_arguments)]
fn pointer(
    windows: Query<&Window, With<PrimaryWindow>>,
    stack: Res<UiStack>,
    hits: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility, Option<&CalculatedClip>, Has<Disabled>, Has<Draggable>, Has<Focusable>), With<Hit>>,
    blocks: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<UiBlock>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
    mut p: ResMut<Pointer>,
    mut focus: ResMut<Focus>,
    time: Res<Time<Real>>,
    mut activate: MessageWriter<Activate>,
    mut drags: MessageWriter<DragMsg>,
    mut last_phys: Local<Option<Vec2>>,
) {
    let _cost = super::Cost::start();
    let Ok(win) = windows.single() else { return };
    let phys = win.physical_cursor_position();
    p.phys = phys;
    if phys.is_some() && phys != *last_phys {
        if last_phys.is_some() {
            focus.device = Device::Mouse;
            focus.visible = false;
        }
        *last_phys = phys;
    }
    // top-most hit node and "over the interface"
    let mut hovered = None;
    let mut over = false;
    if let Some(pt) = phys {
        for e in stack.uinodes.iter().rev() {
            if let Ok((n, tf, vis, clip, disabled, _, _)) = hits.get(*e) {
                if vis.get() && n.contains_point(*tf, pt) && clip.is_none_or(|c| c.contains_point(pt)) {
                    if !disabled {
                        hovered = Some(*e);
                    }
                    over = true;
                    break;
                }
            }
        }
        if !over {
            over = blocks.iter().any(|(n, tf, vis)| vis.get() && n.contains_point(*tf, pt));
        }
    }
    if hovered != p.hovered {
        p.hover_since = time.elapsed_secs_f64();
    }
    p.hovered = hovered;
    p.over_ui = over;
    let scale = |v: Vec2, n: &ComputedNode| v * n.inverse_scale_factor();
    if mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Right) {
        // A click can follow F7 without any intervening cursor motion.
        focus.visible = false;
        focus.device = Device::Mouse;
        if over {
            p.captured = true;
        }
        if mouse.just_pressed(MouseButton::Left) {
            p.pressed = hovered;
            if let (Some(e), Some(pt)) = (hovered, phys) {
                if let Ok((n, _, _, _, _, draggable, focusable)) = hits.get(e) {
                    if focusable {
                        focus.entity = Some(e);
                    }
                    if draggable {
                        let pos = scale(pt, n);
                        drags.write(DragMsg { entity: e, phase: DragPhase::Start, pos });
                        p.drag_last = Some(pos);
                    }
                }
            }
        }
    }
    // a held drag
    if let (Some(e), Some(last), Some(pt)) = (p.pressed, p.drag_last, phys) {
        if let Ok((n, ..)) = hits.get(e) {
            let pos = scale(pt, n);
            if mouse.just_released(MouseButton::Left) || !mouse.pressed(MouseButton::Left) && !p.captured {
                drags.write(DragMsg { entity: e, phase: DragPhase::End, pos });
                p.drag_last = None;
            } else if pos != last {
                drags.write(DragMsg { entity: e, phase: DragPhase::Move, pos });
                p.drag_last = Some(pos);
            }
        }
    }
    if mouse.just_released(MouseButton::Left) {
        if let Some(e) = p.pressed.take() {
            if p.drag_last.take().is_none() && hovered == Some(e) && hits.get(e).is_ok_and(|h| !h.5) {
                activate.write(Activate(e));
            }
        }
    }
    // the fight's camera never sees a press that belongs to the interface, nor the wheel over it
    if p.captured {
        if mouse.pressed(MouseButton::Left) || mouse.pressed(MouseButton::Right) {
            // the drag of a Draggable keeps its own state: only the scene's view of the button is cleared
            mouse.reset(MouseButton::Left);
            mouse.reset(MouseButton::Right);
        }
        // the capture ends with the release message (`keys_and_pad`): `reset` above makes `pressed()` false from the next
        // frame on, which used to end every drag of the interface after two frames
    }
    if over {
        *scroll = AccumulatedMouseScroll::default();
    }
}

/// Release detection for captured presses: `ButtonInput` was reset, so the release comes as `just_released` only
/// when the button was still marked pressed. Tracked here from the raw messages instead.
fn keys_and_pad(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse_msgs: MessageReader<bevy::input::mouse::MouseButtonInput>,
    gamepads: Query<&Gamepad>,
    nodes: Query<(Entity, &ComputedNode, &UiGlobalTransform, &InheritedVisibility, &Focusable, Has<Disabled>, Has<Steps>)>,
    owner: Res<KeyboardOwner>,
    mut p: ResMut<Pointer>,
    mut focus: ResMut<Focus>,
    mut activate: MessageWriter<Activate>,
    mut steps: MessageWriter<StepMsg>,
    mut nav: MessageWriter<NavMsg>,
    mut drags: MessageWriter<DragMsg>,
    mut repeat: Local<(Option<IVec2>, f64)>,
    time: Res<Time<Real>>,
    fields: Query<(), With<super::field::TextField>>,
    mut drop: ResMut<super::dropdown::DropState>,
) {
    let _cost = super::Cost::start();
    // releases of a captured left button (reset in ButtonInput, so read from the raw messages)
    for m in mouse_msgs.read() {
        // The pointer already transferred focus to any focusable hit. A click on a
        // label or on empty space should also commit the field we just left.
        if m.state == bevy::input::ButtonState::Pressed && m.button == MouseButton::Left
            && focus.entity.is_some_and(|e| fields.contains(e) && p.hovered != Some(e))
        {
            focus.entity = None;
        }
        if m.state == bevy::input::ButtonState::Released && m.button == MouseButton::Right {
            p.captured = false;
        }
        if m.button == MouseButton::Left && m.state == bevy::input::ButtonState::Released {
            if let Some(e) = p.pressed.take() {
                if let Some(last) = p.drag_last.take() {
                    drags.write(DragMsg { entity: e, phase: DragPhase::End, pos: last });
                } else if p.hovered == Some(e) {
                    activate.write(Activate(e));
                }
            }
            p.captured = false;
        }
    }
    // the focused node must still exist and be visible
    if let Some(e) = focus.entity {
        if nodes.get(e).map(|n| !n.3.get()).unwrap_or(true) {
            focus.entity = None;
        }
    }
    if let Some(e) = focus.request {
        if nodes.get(e).is_ok_and(|n| n.3.get() && n.1.size().x > 0.0) {
            focus.entity = Some(e);
            focus.request = None;
        }
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    // Text is delivered by KeyboardInput. Keep the same keystroke out of gameplay.
    let typing = focus.entity.is_some_and(|e| fields.contains(e));
    if typing {
        keys.clear_just_pressed(KeyCode::Space);
    }
    let layer = focus.entity.and_then(|e| nodes.get(e).ok()).map(|n| n.4.layer);
    let fight_keys = owner.fight_shortcuts(layer, typing, drop.open);
    if fight_keys && !focus.visible && focus.entity.is_some() {
        // Pointer focus on an action or timeline control must not capture the
        // player's next jump, Tab targeting, arrow-key seek or Escape.
        focus.entity = None;
    }
    let active = focus.entity.is_some() || owner.menu_screen;
    let mut dir = IVec2::ZERO;
    let mut confirm = false;
    let mut back = false;
    let mut tab = 0i32;
    let mut used_keys = false;
    let mut used_pad = false;
    // keyboard
    if keys.just_pressed(KeyCode::Tab) && (!owner.tab_targets || focus.entity.is_some()) {
        keys.clear_just_pressed(KeyCode::Tab);
        tab = if shift { -1 } else { 1 };
        used_keys = true;
    }
    // F7 enters the interface (F6 hides / shows it, `fight::hud_toggle`)
    if keys.just_pressed(KeyCode::F7) {
        keys.clear_just_pressed(KeyCode::F7);
        tab = 1;
        used_keys = true;
    }
    if active {
        for (k, d) in [
            (KeyCode::ArrowLeft, IVec2::new(-1, 0)),
            (KeyCode::ArrowRight, IVec2::new(1, 0)),
            (KeyCode::ArrowUp, IVec2::new(0, -1)),
            (KeyCode::ArrowDown, IVec2::new(0, 1)),
        ] {
            if typing && d.y == 0 {
                continue;
            }
            if keys.just_pressed(k) {
                keys.clear_just_pressed(k);
                dir = d;
                used_keys = true;
            }
        }
        for k in [KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space] {
            if fight_keys && k == KeyCode::Space {
                continue;
            }
            if keys.just_pressed(k) {
                keys.clear_just_pressed(k);
                confirm = true;
                used_keys = true;
            }
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        back = true;
        used_keys = true;
    }
    if owner.menu_screen {
        if keys.just_pressed(KeyCode::BracketLeft) {
            keys.clear_just_pressed(KeyCode::BracketLeft);
            nav.write(NavMsg::TabPrev);
        }
        if keys.just_pressed(KeyCode::BracketRight) {
            keys.clear_just_pressed(KeyCode::BracketRight);
            nav.write(NavMsg::TabNext);
        }
    }
    // gamepad: D-pad always navigates (and enters the interface), the left stick only in menus; A / B
    let now = time.elapsed_secs_f64();
    let mut held = None;
    for pad in &gamepads {
        for (b, d) in [
            (GamepadButton::DPadLeft, IVec2::new(-1, 0)),
            (GamepadButton::DPadRight, IVec2::new(1, 0)),
            (GamepadButton::DPadUp, IVec2::new(0, -1)),
            (GamepadButton::DPadDown, IVec2::new(0, 1)),
        ] {
            if pad.just_pressed(b) {
                dir = d;
                used_pad = true;
            } else if pad.pressed(b) {
                held = Some(d);
            }
        }
        if owner.menu_screen {
            let lx = pad.get(GamepadAxis::LeftStickX).unwrap_or(0.0);
            let ly = pad.get(GamepadAxis::LeftStickY).unwrap_or(0.0);
            if lx.abs() > 0.6 || ly.abs() > 0.6 {
                let d = if lx.abs() > ly.abs() { IVec2::new(lx.signum() as i32, 0) } else { IVec2::new(0, -ly.signum() as i32) };
                held = Some(d);
            }
            if pad.just_pressed(GamepadButton::LeftTrigger) {
                nav.write(NavMsg::TabPrev);
                used_pad = true;
            }
            if pad.just_pressed(GamepadButton::RightTrigger) {
                nav.write(NavMsg::TabNext);
                used_pad = true;
            }
        }
        if active && pad.just_pressed(GamepadButton::South) {
            confirm = true;
            used_pad = true;
        }
        if pad.just_pressed(GamepadButton::East) && (active || focus.entity.is_some()) {
            back = true;
            used_pad = true;
        }
        if pad.just_pressed(GamepadButton::Start) {
            back = !active || back;
            used_pad = true;
        }
    }
    // hold-to-repeat (stick / D-pad held): first repeat after 0.35 s, then every 0.11 s
    if dir == IVec2::ZERO {
        if let Some(h) = held {
            if repeat.0 != Some(h) {
                *repeat = (Some(h), now + 0.35);
                dir = h;
                used_pad = true;
            } else if now >= repeat.1 {
                repeat.1 = now + 0.11;
                dir = h;
                used_pad = true;
            }
        } else {
            repeat.0 = None;
        }
    } else {
        *repeat = (Some(dir), now + 0.35);
    }
    if used_keys {
        focus.device = Device::Keyboard;
    }
    if used_pad {
        focus.device = Device::Pad;
    }
    if used_keys || used_pad {
        focus.visible = true;
    }

    // candidates: visible focusables of the highest layer present
    let top = nodes.iter().filter(|n| n.3.get() && n.1.size().x > 0.0).map(|n| n.4.layer).max();
    let cands: Vec<(Entity, Vec2, Vec2, bool)> = nodes
        .iter()
        .filter(|n| n.3.get() && n.1.size().x > 0.0 && Some(n.4.layer) == top && !n.5)
        .map(|(e, n, tf, _, _, _, s)| {
            let (min, size) = rect_of(n, tf);
            (e, min + size * 0.5, size, s)
        })
        .collect();
    if focus.entity.is_some_and(|e| !cands.iter().any(|c| c.0 == e)) {
        focus.entity = None;
    }
    // an open drop-down list takes Escape / B (closes), nothing behind it sees it
    if back && drop.open {
        drop.close = true;
        back = false;
    }
    if back {
        if typing || (focus.entity.is_some() && !owner.menu_screen) {
            // typing, or in the fight: leave the field / the interface
            focus.entity = None;
        } else {
            nav.write(NavMsg::Back);
        }
    }
    if tab != 0 {
        let mut order = cands.clone();
        order.sort_by(|a, b| (a.1.y.round(), a.1.x).partial_cmp(&(b.1.y.round(), b.1.x)).unwrap_or(std::cmp::Ordering::Equal));
        if !order.is_empty() {
            let i = focus.entity.and_then(|e| order.iter().position(|c| c.0 == e));
            let n = order.len() as i32;
            let next = match i {
                Some(i) => (i as i32 + tab).rem_euclid(n),
                None => if tab > 0 { 0 } else { n - 1 },
            };
            focus.entity = Some(order[next as usize].0);
        }
    }
    if dir != IVec2::ZERO {
        let cur = focus.entity.and_then(|e| cands.iter().find(|c| c.0 == e)).copied();
        match cur {
            Some((e, _, _, true)) if dir.y == 0 => {
                steps.write(StepMsg { entity: e, dir: dir.x, big: shift });
            }
            Some((e, c, _, _)) => {
                if let Some(n) = nearest(&cands, e, c, dir) {
                    focus.entity = Some(n);
                }
            }
            None => {
                // entering the interface: the first focusable in reading order (screens may request better)
                let first = cands.iter().min_by(|a, b| (a.1.y, a.1.x).partial_cmp(&(b.1.y, b.1.x)).unwrap_or(std::cmp::Ordering::Equal));
                focus.entity = first.map(|c| c.0);
            }
        }
    }
    if confirm {
        if let Some(e) = focus.entity {
            activate.write(Activate(e));
            // Single-line fields publish their value on blur. Keep the Activate
            // message for screens which also have an action bound to Enter.
            if fields.contains(e) {
                focus.entity = None;
            }
        }
    }
}

/// Spatial navigation: the closest candidate in the direction, weighting the cross-axis offset.
fn nearest(cands: &[(Entity, Vec2, Vec2, bool)], from: Entity, c: Vec2, dir: IVec2) -> Option<Entity> {
    let d = dir.as_vec2();
    let mut best = None;
    let mut best_score = f32::MAX;
    for (e, p, _, _) in cands {
        if *e == from {
            continue;
        }
        let v = *p - c;
        let along = v.dot(d);
        if along <= 1.0 {
            continue;
        }
        let across = (v - d * along).length();
        let score = along + across * 2.5;
        if score < best_score {
            best_score = score;
            best = Some(*e);
        }
    }
    best
}

/// The interaction state of this node is set by hand (component gallery), not by the pointer.
#[derive(Component)]
pub struct PinnedState;

fn interact_states(p: Res<Pointer>, focus: Res<Focus>, mut q: Query<(Entity, &mut Interact), Without<PinnedState>>) {
    let _cost = super::Cost::start();
    for (e, mut i) in &mut q {
        let n = Interact { hover: p.hovered == Some(e), down: p.pressed == Some(e), focused: focus.entity == Some(e) && focus.visible };
        if *i != n {
            *i = n;
        }
    }
}

#[derive(Component)]
pub struct Reticle;

/// Strike focus (mockup `:root[data-dir="strike"] #reticle`): a thick gold frame 5 px outside the node with a hard
/// shadow, and a pointer on its left that nudges toward it.
const OUTSET: f32 = 5.0;

#[derive(Component)]
pub struct ReticlePointer;

/// The frame of the focus reticle (its width and shadow follow the theme, `skin`).
#[derive(Component)]
pub struct ReticleFrame;

fn spawn_reticle(mut commands: Commands, theme: Res<super::theme::Theme>) {
    let root = commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: px(0), height: px(0), ..default() },
            GlobalZIndex(10_000),
            Visibility::Hidden,
            Reticle,
        ))
        .id();
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(-OUTSET),
            top: px(-OUTSET),
            right: px(-OUTSET),
            bottom: px(-OUTSET),
            border: UiRect::all(px(theme.geo.focus_px)),
            ..default()
        },
        BorderColor::all(theme.accent),
        BoxShadow::new(theme.shadow, px(3.0 * theme.geo.shadow_scale), px(3.0 * theme.geo.shadow_scale), super::skin::reticle_spread(&theme), px(0)),
        ReticleFrame,
        ChildOf(root),
    ));
    commands.spawn((
        Node { position_type: PositionType::Absolute, left: px(-24), top: percent(50), margin: UiRect::top(px(-11)), ..default() },
        Text::new("\u{25B6}"),
        crate::game::fonts::font(crate::game::fonts::Face::Text, 18.0),
        TextColor(theme.accent),
        TextShadow { offset: Vec2::splat(2.0 * theme.geo.shadow_scale.max(0.5)), color: theme.shadow },
        ReticlePointer,
        ChildOf(root),
    ));
}

/// Slides the reticle toward the focused node (110 ms feel: exponential approach).
fn reticle(
    focus: Res<Focus>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut q: Query<(&mut Node, &mut Visibility), (With<Reticle>, Without<ReticlePointer>)>,
    mut pointer: Query<&mut Node, (With<ReticlePointer>, Without<Reticle>)>,
    time: Res<Time<Real>>,
    mut cur: Local<Option<(Vec2, Vec2)>>,
) {
    let _cost = super::Cost::start();
    let Ok((mut node, mut vis)) = q.single_mut() else { return };
    let target = focus.entity.filter(|_| focus.visible).and_then(|e| nodes.get(e).ok()).map(|(n, tf)| rect_of(n, tf));
    // nudge (mockup `@keyframes nudge`: 4 px every 0.6 s), only while the reticle is shown: moving a hidden pointer every
    // frame would have the layout run again for nothing
    if target.is_some() {
        if let Ok(mut pn) = pointer.single_mut() {
            let k = (time.elapsed_secs() * std::f32::consts::TAU / 0.6).sin() * 0.5 + 0.5;
            let want = px(-24.0 - 4.0 * k);
            if pn.left != want {
                pn.left = want;
            }
        }
    }
    let Some((min, size)) = target else {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        *cur = None;
        return;
    };
    let k = 1.0 - (-time.delta_secs() * 28.0).exp();
    let (m, s) = match *cur {
        Some((m, s)) => (m + (min - m) * k, s + (size - s) * k),
        None => (min, size),
    };
    *cur = Some((m, s));
    let (l, t, w, h) = (px(m.x), px(m.y), px(s.x), px(s.y));
    if [node.left, node.top, node.width, node.height] != [l, t, w, h] {
        node.left = l;
        node.top = t;
        node.width = w;
        node.height = h;
    }
    if *vis != Visibility::Inherited {
        *vis = Visibility::Inherited;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{dropdown::DropState, field};

    fn focused_app(menu: bool, layer: u8, visible: bool) -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Pointer>()
            .init_resource::<Time<Real>>()
            .init_resource::<DropState>()
            .insert_resource(KeyboardOwner { menu_screen: menu, tab_targets: !menu })
            .add_message::<bevy::input::mouse::MouseButtonInput>()
            .add_message::<Activate>()
            .add_message::<StepMsg>()
            .add_message::<NavMsg>()
            .add_message::<DragMsg>()
            .add_systems(Update, keys_and_pad);
        let e = app.world_mut().spawn((
            ComputedNode { size: Vec2::splat(32.), ..default() },
            UiGlobalTransform::default(), InheritedVisibility::VISIBLE, Focusable { layer },
        )).id();
        app.insert_resource(Focus { entity: Some(e), visible, ..default() });
        (app, e)
    }

    fn press(app: &mut App, key: KeyCode) -> (bool, usize) {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(key);
        app.update();
        let gameplay = app.world().resource::<ButtonInput<KeyCode>>().just_pressed(key);
        let activations = app.world().resource::<Messages<Activate>>().len();
        (gameplay, activations)
    }

    #[test]
    fn host_transport_does_not_consume_jump_or_reactivate_the_last_clicked_button() {
        for visible in [false, true] {
            let (mut app, e) = focused_app(false, 0, visible);
            assert_eq!(press(&mut app, KeyCode::Space), (true, 0));
            assert_eq!(app.world().resource::<Focus>().entity, visible.then_some(e));
        }
        let (mut app, _) = focused_app(false, 0, true);
        assert_eq!(press(&mut app, KeyCode::Enter), (false, 1));
    }

    #[test]
    fn space_stays_in_menus_dialogs_dropdowns_and_text_fields() {
        for (menu, layer, open) in [(true, 0, false), (false, 1, false), (false, 0, true)] {
            let (mut app, _) = focused_app(menu, layer, false);
            app.world_mut().resource_mut::<DropState>().open = open;
            assert_eq!(press(&mut app, KeyCode::Space), (false, 1));
        }
        let (mut app, e) = focused_app(false, 0, false);
        app.world_mut().entity_mut(e).insert(field::TextField {
            value: String::new(), select_all: false, max: 20, hint: String::new(),
            accept: field::accept_nick, upper: false, text: Entity::PLACEHOLDER, paste: field::first_line,
        });
        assert_eq!(press(&mut app, KeyCode::Space), (false, 0));
        assert_eq!(app.world().resource::<Focus>().entity, Some(e));
    }
}
