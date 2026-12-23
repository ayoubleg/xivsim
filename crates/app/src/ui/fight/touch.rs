//! Touch controls of the fight (docs/tech/web.md "Tactile") and the compact layout of the HUD.
//!
//! Shown once a touch screen is in use (`kit::touch::TouchMode`): a virtual stick (bottom left, only with a seat), a jump
//! button (bottom right), a menu button and a party drawer on narrow screens. The stick's output goes to
//! `game::control::TouchAxes`, which `read_input` adds to the movement keys, so the commands sent are the keyboard's.
//! The action bar needs nothing here: its slots are `Hit` nodes and a tap is a click.
//!
//! Compact layout (narrow windows, `kit::touch::Compact`): the HUD keeps the encounter info, the target bar, the action
//! bar and the nameplates. The party list opens on demand. The enmity, focus and timeline panels are taken out of the
//! layout, and the kept panels move to fit. The bottom of the window is reserved for the timeline strip's controls.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::hud::HudPanel;
use super::pause::PauseMenu;
use super::HudHidden;
use crate::game::control::TouchAxes;
use crate::game::Shown;
use crate::ui::kit::input::{Hit, Interact};
use crate::ui::kit::plate::Look;
use crate::ui::kit::text::Style;
use crate::ui::kit::touch::{Compact, TouchMode};
use crate::ui::kit::widgets::{cut, ControlLabel, InkSet, LookSet, Selected};
use crate::ui::kit::{Activate, Kit};

#[derive(Component)]
pub struct StickRing;
#[derive(Component)]
pub struct StickKnob;

const CONTROL_INSET: f32 = 24.0;
const COMPACT_FOOTER: f32 = 52.0;
const BUTTON_WIDTH: f32 = 72.0;
const PARTY_LAYER: i32 = 150;
const TOUCH_LAYER: i32 = 160;

#[derive(Component)]
pub enum TouchButton {
    Jump,
    Menu,
    Party { open: bool },
}

fn button(kit: &mut Kit, key: &str, kind: TouchButton, width: f32, height: f32) {
    let th = kit.theme.clone();
    let fixed_width = if matches!(kind, TouchButton::Jump) { Val::Auto } else { px(width) };
    let b = kit.plate(
        None,
        Look::Button,
        cut::BUTTON,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            width: fixed_width,
            min_width: px(width),
            height: px(height),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            padding: UiRect::axes(px(4), px(0)),
            ..default()
        },
    );
    kit.commands.entity(b).insert((
        kind,
        Hit,
        Interact::default(),
        Selected(false),
        LookSet { normal: Look::Button, hover: Look::ButtonHover, down: Look::ButtonDown, on: Look::On },
        InkSet { normal: th.btn_ink, on: th.on_sel, disabled: th.ink_3 },
        GlobalZIndex(TOUCH_LAYER),
        crate::ui::kit::UiBlock,
    ));
    let l = kit.label(b, key, true, Style::Button, th.btn_ink);
    kit.commands.entity(b).insert(ControlLabel(l));
}

/// Spawns the controls the first time touch mode is on.
pub fn build(mut kit: Kit, mode: Res<TouchMode>, existing: Query<(), With<StickRing>>) {
    if !mode.on || !existing.is_empty() {
        return;
    }
    let th = kit.theme.clone();
    let d = th.stick_radius * 2.0;
    let ring = kit
        .commands
        .spawn((
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: px(CONTROL_INSET),
                bottom: px(CONTROL_INSET),
                width: px(d),
                height: px(d),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(th.stick_fill),
            BorderColor::all(th.stick_edge),
            GlobalZIndex(TOUCH_LAYER),
            StickRing,
        ))
        .id();
    let k = th.stick_radius * 0.8;
    kit.commands.spawn((
        Node { position_type: PositionType::Absolute, left: px(th.stick_radius - k * 0.5 - 2.0), top: px(th.stick_radius - k * 0.5 - 2.0), width: px(k), height: px(k), border: UiRect::all(px(2)), border_radius: BorderRadius::MAX, ..default() },
        BackgroundColor(th.knob_fill),
        BorderColor::all(th.knob_edge),
        StickKnob,
        ChildOf(ring),
    ));
    let jump = th.touch_min + 16.0;
    button(&mut kit, "ui-touch-jump", TouchButton::Jump, jump, jump);
    button(&mut kit, "ui-touch-menu", TouchButton::Menu, BUTTON_WIDTH, th.touch_min);
    button(&mut kit, "ui-hud-party", TouchButton::Party { open: false }, BUTTON_WIDTH, th.touch_min);
}

/// The expanded timeline has its own touch targets and a button to close it.
/// Keep movement and actions out of the way until it folds back down.
fn timeline_open(compact: &Compact, band: &Query<&ComputedNode, With<super::strip::Band>>) -> bool {
    compact.on && band.iter().any(|b| b.size().y > 0.0)
}

/// Stick zone, knob, jump and menu buttons each frame.
#[allow(clippy::too_many_arguments)]
pub fn update(
    mut mode: ResMut<TouchMode>,
    mut axes: ResMut<TouchAxes>,
    shown: Res<Shown>,
    mut menu: ResMut<PauseMenu>,
    hidden: Res<HudHidden>,
    compact: Res<Compact>,
    mut acts: MessageReader<Activate>,
    mut ring: Query<(&mut Node, &ComputedNode, &UiGlobalTransform), (With<StickRing>, Without<StickKnob>, Without<TouchButton>)>,
    mut knob: Query<&mut Node, (With<StickKnob>, Without<StickRing>, Without<TouchButton>)>,
    mut buttons: Query<(&mut TouchButton, &mut Node, &mut Selected)>,
    band: Query<&ComputedNode, With<super::strip::Band>>,
    theme: Res<crate::ui::kit::Theme>,
) {
    let (Ok((mut rn, rc, rt)), Ok(mut kn)) = (ring.single_mut(), knob.single_mut()) else { return };
    let ready = mode.on && shown.view.is_some() && !hidden.0 && !timeline_open(&compact, &band);
    let seat = shown.seat.is_some();
    let party_available = ready && compact.on;
    for a in acts.read() {
        let Ok((mut kind, node, _)) = buttons.get_mut(a.0) else { continue };
        if !ready || menu.open || node.display == Display::None { continue; }
        match *kind {
            TouchButton::Jump if seat => {
                axes.jump = true;
                info!("XIVSIM_INPUT touch jump");
            }
            TouchButton::Menu => {
                info!("XIVSIM_INPUT touch menu");
                menu.back();
            }
            TouchButton::Party { open } if party_available => {
                *kind = TouchButton::Party { open: !open };
            }
            _ => {}
        }
    }
    let controls_on = ready && !menu.open;
    let mut party_open = false;
    for (mut kind, _, mut selected) in &mut buttons {
        if let TouchButton::Party { open } = *kind {
            party_open = open && party_available && controls_on;
            if open != party_open {
                *kind = TouchButton::Party { open: party_open };
            }
            if selected.0 != party_open {
                selected.0 = party_open;
            }
        }
    }

    // Keep party rows outside the stick's extended touch area while the drawer is open.
    let stick_on = controls_on && seat && !party_open;
    let bottom = control_bottom(compact.on);
    set_display(&mut rn, stick_on);
    if rn.bottom != px(bottom) {
        rn.bottom = px(bottom);
    }
    mode.zone = (stick_on && rc.size().x > 0.0).then(|| (rt.affine().translation, rc.size().x * 0.5));
    axes.axes = if stick_on { mode.stick } else { Vec2::ZERO };
    let r = theme.stick_radius;
    let k = r * 0.8;
    let (l, t) = (r - k * 0.5 - 2.0 + mode.knob.x * r, r - k * 0.5 - 2.0 + mode.knob.y * r);
    if kn.left != px(l) || kn.top != px(t) {
        kn.left = px(l);
        kn.top = px(t);
    }
    let menu_bottom = compact_menu_bottom(seat, &theme);
    for (kind, mut n, _) in &mut buttons {
        let (visible, left, right, top, bottom, margin) = match *kind {
            TouchButton::Jump => (stick_on, Val::Auto, px(CONTROL_INSET), Val::Auto, px(bottom), UiRect::ZERO),
            TouchButton::Menu if !compact.on => (controls_on, percent(50), Val::Auto, px(10), Val::Auto, UiRect::left(px(250))),
            TouchButton::Menu => (controls_on, Val::Auto, px(CONTROL_INSET), Val::Auto, px(menu_bottom), UiRect::ZERO),
            TouchButton::Party { .. } => (
                controls_on && party_available,
                Val::Auto,
                px(CONTROL_INSET + BUTTON_WIDTH + theme.gap),
                Val::Auto,
                px(menu_bottom),
                UiRect::ZERO,
            ),
        };
        set_display(&mut n, visible);
        if (n.left, n.right, n.top, n.bottom, n.margin) != (left, right, top, bottom, margin) {
            (n.left, n.right, n.top, n.bottom, n.margin) = (left, right, top, bottom, margin);
        }
    }
}

fn set_display(n: &mut Node, visible: bool) {
    let display = if visible { Display::Flex } else { Display::None };
    if n.display != display {
        n.display = display;
    }
}

pub(super) fn control_bottom(compact: bool) -> f32 {
    CONTROL_INSET + if compact { COMPACT_FOOTER } else { 0.0 }
}

fn compact_menu_bottom(seat: bool, theme: &crate::ui::kit::Theme) -> f32 {
    control_bottom(true) + if seat { theme.touch_min + 16.0 + theme.gap } else { 0.0 }
}

/// Where the kept panels go in the compact layout, by `HudPanel` id: (display, node fields). `ui` = the window in UI units.
fn compact_node(id: &str, base: &Node, ui: Vec2, portrait: bool, party_bottom: Option<f32>) -> Node {
    let mut n = base.clone();
    let place = |n: &mut Node, left: Val, right: Val, top: Val, width: f32, margin: UiRect| {
        n.display = Display::Flex;
        n.left = left;
        n.right = right;
        n.top = top;
        n.bottom = Val::Auto;
        n.width = px(width);
        n.margin = margin;
    };
    match (id, party_bottom) {
        ("info", _) => {
            if portrait {
                place(&mut n, px(8), Val::Auto, px(8), (ui.x - 16.0).min(260.0), UiRect::ZERO);
            } else {
                place(&mut n, Val::Auto, px(8), px(8), 210.0, UiRect::ZERO);
            }
        }
        ("target", _) => {
            let w = if portrait { ui.x - 16.0 } else { (ui.x - 440.0).clamp(240.0, 460.0) };
            let top = if portrait { px(140) } else { px(8) };
            place(&mut n, percent(50), Val::Auto, top, w, UiRect::left(px(-w * 0.5)));
        }
        ("party", Some(party_bottom)) => {
            let top = if portrait { Val::Auto } else { px(8) };
            place(&mut n, px(8), Val::Auto, top, (ui.x - 16.0).min(300.0), UiRect::ZERO);
            if portrait {
                n.bottom = px(party_bottom);
            }
        }
        // `strip::clearance` positions the action bar above the controls.
        ("actions", _) => n.display = Display::Flex,
        _ => n.display = Display::None,
    }
    n
}

/// The compact layout: panels moved or taken out. The original nodes are kept and
/// restored when the window grows again.
#[allow(clippy::too_many_arguments)]
pub fn compact_layout(
    compact: Res<Compact>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    shown: Res<Shown>,
    theme: Res<crate::ui::kit::Theme>,
    buttons: Query<&TouchButton>,
    band: Query<&ComputedNode, With<super::strip::Band>>,
    mut panels: Query<(Entity, &HudPanel, &mut Node, &mut GlobalZIndex)>,
    mut saved: Local<HashMap<Entity, (Node, i32)>>,
) {
    let Ok(w) = windows.single() else { return };
    let ui = Vec2::new(w.width(), w.height()) / scale.0.max(0.1);
    let party_bottom = buttons.iter().any(|b| matches!(b, TouchButton::Party { open: true })).then(|| {
        compact_menu_bottom(shown.seat.is_some(), &theme) + theme.touch_min + theme.gap
    });
    saved.retain(|entity, _| panels.contains(*entity));
    for (entity, p, mut n, mut z) in &mut panels {
        if compact.on {
            let (base, layer) = saved.entry(entity).or_insert_with(|| (n.clone(), z.0));
            let mut want = compact_node(p.id, base, ui, compact.portrait, party_bottom);
            if p.id == "actions" {
                // Only clearance knows the live height of the expanded timeline.
                want.bottom = n.bottom;
                if party_bottom.is_some() || timeline_open(&compact, &band) {
                    want.display = Display::None;
                }
            }
            if *n != want {
                *n = want;
            }
            let wanted_layer = if p.id == "party" && party_bottom.is_some() { PARTY_LAYER } else { *layer };
            if z.0 != wanted_layer {
                z.0 = wanted_layer;
            }
        } else if let Some((base, layer)) = saved.remove(&entity) {
            *n = base;
            z.0 = layer;
        }
    }
}
