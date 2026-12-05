//! Touch controls of the fight (docs/tech/web.md "Tactile") and the compact layout of the HUD.
//!
//! Shown once a touch screen is in use (`kit::touch::TouchMode`): a virtual stick (bottom left, only with a seat), a jump
//! button (bottom right) and a menu button (= Escape: opens the pause menu). The stick's output goes to
//! `game::control::TouchAxes`, which `read_input` adds to the movement keys, so the commands sent are the keyboard's.
//! The action bar needs nothing here: its slots are `Hit` nodes and a tap is a click.
//!
//! Compact layout (narrow windows, `kit::touch::Compact`): the HUD keeps the encounter info, the target bar, the action
//! bar and the nameplates; the party, enmity, focus, timeline panels, the strip is taken out (the key hints go in `kit::touch`) of the
//! layout (they are drawn for a 1280 x 720 screen), and the kept panels move to fit. Everything is read from the theme.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::hud::HudPanel;
use super::pause::PauseMenu;
use super::strip::StripRoot;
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
#[derive(Component)]
pub struct JumpBtn;
#[derive(Component)]
pub struct MenuBtn;

/// A round touch button (jump): ring-like, theme colours.
fn round_button(kit: &mut Kit, key: &str, size: f32) -> Entity {
    let th = kit.theme.clone();
    let b = kit.plate(
        None,
        Look::Button,
        cut::BUTTON,
        Node { position_type: PositionType::Absolute, width: px(size), height: px(size), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() },
    );
    kit.commands.entity(b).insert((
        Hit,
        Interact::default(),
        Selected(false),
        LookSet { normal: Look::Button, hover: Look::ButtonHover, down: Look::ButtonDown, on: Look::On },
        InkSet { normal: th.btn_ink, on: th.on_sel, disabled: th.ink_3 },
        GlobalZIndex(110),
        crate::ui::kit::UiBlock,
    ));
    let l = kit.label(b, key, true, Style::Button, th.btn_ink);
    kit.commands.entity(b).insert(ControlLabel(l));
    b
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
                position_type: PositionType::Absolute,
                left: px(24),
                bottom: px(24),
                width: px(d),
                height: px(d),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(th.stick_fill),
            BorderColor::all(th.stick_edge),
            GlobalZIndex(105),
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
    let jump = round_button(&mut kit, "ui-touch-jump", th.touch_min + 16.0);
    kit.commands.entity(jump).insert((JumpBtn, Node { position_type: PositionType::Absolute, right: px(24), bottom: px(24), width: px(th.touch_min + 16.0), height: px(th.touch_min + 16.0), border: UiRect::all(px(1)), border_radius: BorderRadius::all(px(cut::BUTTON)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() }));
    let menu = round_button(&mut kit, "ui-touch-menu", th.touch_min);
    kit.commands.entity(menu).insert((MenuBtn, Node { position_type: PositionType::Absolute, left: px(8), top: px(8), min_width: px(th.touch_min + 20.0), height: px(th.touch_min), border: UiRect::all(px(1)), border_radius: BorderRadius::all(px(cut::BUTTON)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, padding: UiRect::axes(px(10), px(0)), ..default() }));
}

/// Stick zone, knob, jump and menu buttons each frame.
#[allow(clippy::too_many_arguments)]
pub fn update(
    mut mode: ResMut<TouchMode>,
    mut axes: ResMut<TouchAxes>,
    shown: Res<Shown>,
    mut menu: ResMut<PauseMenu>,
    compact: Res<Compact>,
    mut acts: MessageReader<Activate>,
    mut ring: Query<(&mut Node, &ComputedNode, &UiGlobalTransform), (With<StickRing>, Without<StickKnob>, Without<JumpBtn>, Without<MenuBtn>)>,
    mut knob: Query<&mut Node, (With<StickKnob>, Without<StickRing>, Without<JumpBtn>, Without<MenuBtn>)>,
    mut jump: Query<(Entity, &mut Node), (With<JumpBtn>, Without<StickRing>, Without<StickKnob>, Without<MenuBtn>)>,
    mut menu_btn: Query<(Entity, &mut Node), (With<MenuBtn>, Without<StickRing>, Without<StickKnob>, Without<JumpBtn>)>,
    theme: Res<crate::ui::kit::Theme>,
) {
    let (Ok((mut rn, rc, rt)), Ok(mut kn), Ok((je, mut jn)), Ok((me, mut mn))) = (ring.single_mut(), knob.single_mut(), jump.single_mut(), menu_btn.single_mut()) else { return };
    let seat = shown.seat.is_some() && shown.view.is_some();
    let stick_on = seat && !menu.open;
    let set = |n: &mut Node, d: Display| {
        if n.display != d {
            n.display = d;
        }
    };
    set(&mut rn, if stick_on { Display::Flex } else { Display::None });
    set(&mut jn, if stick_on { Display::Flex } else { Display::None });
    // (not while the pack still loads: its message sits in the same corner)
    set(&mut mn, if menu.open || shown.view.is_none() { Display::None } else { Display::Flex });
    // stick zone (physical px) and what it commands
    mode.zone = (stick_on && rc.size().x > 0.0).then(|| (rt.affine().translation, rc.size().x * 0.5));
    if !stick_on {
        // no seat / menu open: nothing is held
        axes.axes = Vec2::ZERO;
    } else {
        axes.axes = mode.stick;
    }
    let r = theme.stick_radius;
    let k = r * 0.8;
    let (l, t) = (r - k * 0.5 - 2.0 + mode.knob.x * r, r - k * 0.5 - 2.0 + mode.knob.y * r);
    if kn.left != px(l) || kn.top != px(t) {
        kn.left = px(l);
        kn.top = px(t);
    }
    // portrait: the action bar sits above the stick, the stick and jump keep to the corners
    // the menu button: top left in the compact layout (the party panel is out of it), else beside the target bar
    let (ml, mm, mt) = if compact.on {
        if compact.portrait { (Val::Auto, UiRect::ZERO, px(8)) } else { (px(8), UiRect::ZERO, px(8)) }
    } else {
        (percent(50), UiRect::left(px(250)), px(10))
    };
    let right = if compact.on && compact.portrait { px(8) } else { Val::Auto };
    if mn.left != ml || mn.margin != mm || mn.top != mt || mn.right != right {
        mn.left = ml;
        mn.margin = mm;
        mn.top = mt;
        mn.right = right;
    }
    for a in acts.read() {
        if a.0 == je {
            axes.jump = true;
            info!("XIVSIM_INPUT touch jump");
        } else if a.0 == me && !menu.open {
            info!("XIVSIM_INPUT touch menu");
            menu.back();
        }
    }
}

/// Where the kept panels go in the compact layout, by `HudPanel` id: (display, node fields). `ui` = the window in UI units.
fn compact_node(id: &str, base: &Node, ui: Vec2, portrait: bool) -> Node {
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
    match id {
        "info" => {
            if portrait {
                place(&mut n, px(8), Val::Auto, px(8), (ui.x - 8.0 - 8.0 - 84.0).min(260.0), UiRect::ZERO);
            } else {
                place(&mut n, Val::Auto, px(8), px(8), 210.0, UiRect::ZERO);
            }
        }
        "target" => {
            let w = if portrait { ui.x - 16.0 } else { (ui.x - 440.0).clamp(240.0, 460.0) };
            let top = if portrait { px(140) } else { px(8) };
            place(&mut n, percent(50), Val::Auto, top, w, UiRect::left(px(-w * 0.5)));
        }
        // the action bar keeps its own place (`strip::clearance` sets its height)
        "actions" => {}
        _ => n.display = Display::None,
    }
    n
}

/// The compact layout: panels moved or taken out, the strip out. The original nodes are kept and
/// restored when the window grows again.
#[allow(clippy::too_many_arguments)]
pub fn compact_layout(
    compact: Res<Compact>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    mut panels: Query<(&HudPanel, &mut Node), Without<StripRoot>>,
    mut strip: Query<&mut Node, (With<StripRoot>, Without<HudPanel>)>,
    mut saved: Local<HashMap<&'static str, Node>>,
    mut strip_saved: Local<Option<Node>>,
) {
    let Ok(w) = windows.single() else { return };
    let ui = Vec2::new(w.width(), w.height()) / scale.0.max(0.1);
    for (p, mut n) in &mut panels {
        if compact.on {
            let base = saved.entry(p.id).or_insert_with(|| n.clone()).clone();
            let want = compact_node(p.id, &base, ui, compact.portrait);
            if *n != want {
                *n = want;
            }
        } else if let Some(base) = saved.remove(p.id) {
            *n = base;
        }
    }
    fix(strip.iter_mut(), compact.on, &mut strip_saved);
}

/// Takes the nodes out of the layout (compact) and puts them back.
fn fix<'a>(nodes: impl Iterator<Item = Mut<'a, Node>>, on: bool, saved: &mut Option<Node>) {
    for mut n in nodes {
        if on {
            if saved.is_none() {
                *saved = Some(n.clone());
            }
            if n.display != Display::None {
                n.display = Display::None;
            }
        } else if let Some(base) = saved.take() {
            n.display = base.display;
        }
    }
}
