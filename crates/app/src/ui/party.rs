//! Personal party list preferences, shared by the home board and the pause menu.
//! Edit all eight seats in their saved order. Pinning only changes the combat view.

use bevy::prelude::*;
use xivsim_pack::i18n::Localizer;
use xivsim_sim_core::{Slot, Text as Msg};

use super::kit::{self, plate::role_look, Activate, CheckMsg, Focus, Kit, Style, Theme};
use super::settings::{Dirty, UiSettings};

const LAYER: u8 = 10;

#[derive(Component)]
struct SelfFirst;

#[derive(Component)]
struct List;

#[derive(Component)]
struct Scroller;

#[derive(Component)]
struct Row {
    slot: Slot,
    number: Entity,
    up: Entity,
    down: Entity,
}

#[derive(Component, Clone, Copy)]
enum Action {
    Move(Slot, i8),
    Reset,
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (edit.after(kit::slider::checkbox_flip), scroll));
}

pub fn panel_node() -> Node {
    Node { width: px(490), max_width: percent(94), max_height: percent(92), ..default() }
}

pub fn body_node(th: &Theme) -> Node {
    Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(th.pad)), row_gap: px(th.gap), min_height: px(0), ..default() }
}

pub fn fill(kit: &mut Kit, body: Entity, settings: &UiSettings, loc: Option<&Localizer>) -> Entity {
    let th = kit.theme.clone();
    let scroll = kit.node(body, Node {
        flex_direction: FlexDirection::Column, overflow: Overflow::scroll_y(), min_height: px(0),
        padding: UiRect::right(px(8)), row_gap: px(th.gap), ..default()
    });
    kit.commands.entity(scroll).insert((Scroller, ScrollPosition::default()));
    let toggle = kit.node(scroll, Node {
        align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, flex_shrink: 0.0, ..default()
    });
    let label = kit.label(toggle, "ui-party-self-first", false, Style::Body, th.ink);
    kit.commands.entity(label).insert(TextLayout::default());
    let first = kit.checkbox(toggle, settings.party_self_first, LAYER);
    kit.commands.entity(first).insert(SelfFirst);
    let hint = kit.label(scroll, "ui-party-hint", false, Style::Small, th.ink_3);
    kit.commands.entity(hint).insert((TextLayout::default(), Node { flex_shrink: 0.0, ..default() }));
    kit.label(scroll, "ui-party-order", true, Style::Label, th.accent);
    let list = kit.node(scroll, Node {
        flex_direction: FlexDirection::Column, row_gap: px(4), flex_shrink: 0.0, ..default()
    });
    kit.commands.entity(list).insert(List);
    for (i, slot) in settings.party_slots(None).into_iter().enumerate() {
        let row = kit.node(list, Node {
            align_items: AlignItems::Center, column_gap: px(8), min_height: px(36), ..default()
        });
        let cell = kit.node(row, Node { width: px(20), justify_content: JustifyContent::Center, ..default() });
        let number = kit.text(cell, (i + 1).to_string(), Style::Num, th.ink_3);
        let name = |prefix: &str| loc.map(|loc| loc.render(&kit.tr.lang, &Msg::key(format!("{prefix}-{}", slot.key()))))
            .unwrap_or_else(|| slot.key().to_uppercase());
        let (short, full) = (name("role-short"), name("role"));
        let cell = kit.node(row, Node { width: px(46), justify_content: JustifyContent::Center, ..default() });
        kit.chip(cell, &short, role_look(slot));
        let label = kit.text(row, full, Style::Body, th.ink);
        kit.commands.entity(label).insert((TextLayout::default(), Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), ..default() }));
        let up = kit.icon_button(row, "↑", "ui-party-up", LAYER);
        let down = kit.icon_button(row, "↓", "ui-party-down", LAYER);
        for (button, step, hidden) in [(up, -1, i == 0), (down, 1, i == 7)] {
            kit.commands.entity(button).insert(Action::Move(slot, step)).entry::<Node>().and_modify(|mut n| {
                n.width = px(44);
                n.height = px(36);
            });
            if hidden {
                kit.commands.entity(button).insert(Visibility::Hidden);
            }
        }
        kit.commands.entity(row).insert(Row { slot, number, up, down });
    }
    let reset = kit.button_ex(scroll, Some("ui-party-reset"), None, false, LAYER);
    kit.commands.entity(reset).insert(Action::Reset);
    first
}

fn apply(action: Action, settings: &mut UiSettings) -> bool {
    match action {
        Action::Reset => {
            if settings.party_order.is_empty() {
                return false;
            }
            settings.party_order.clear();
            true
        }
        Action::Move(slot, step) => {
            let order = settings.party_slots(None);
            let from = order.iter().position(|&s| s == slot).unwrap();
            let Some(dest) = from.checked_add_signed(step as isize).and_then(|i| order.get(i)) else { return false };
            settings.move_party_slot(slot, *dest, None)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn edit(
    mut commands: Commands,
    mut activations: MessageReader<Activate>,
    mut checks: MessageReader<CheckMsg>,
    pins: Query<(), With<SelfFirst>>,
    actions: Query<&Action>,
    lists: Query<Entity, With<List>>,
    rows: Query<(Entity, &Row)>,
    mut numbers: Query<&mut Text>,
    mut focus: ResMut<Focus>,
    mut settings: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
) {
    let Ok(list) = lists.single() else {
        activations.clear();
        checks.clear();
        return;
    };
    for check in checks.read() {
        if pins.contains(check.entity) && settings.party_self_first != check.on {
            settings.party_self_first = check.on;
            dirty.mark(time.elapsed_secs_f64());
        }
    }
    let mut moved = false;
    for activation in activations.read() {
        if let Ok(&action) = actions.get(activation.0) {
            moved |= apply(action, &mut settings);
        }
    }
    if !moved {
        return;
    }
    dirty.mark(time.elapsed_secs_f64());
    // Keep focus on the same role as it moves. At an end only the opposite
    // arrow remains available, so move focus there.
    let order = settings.party_slots(None);
    let mut entities = Vec::with_capacity(8);
    for (i, &slot) in order.iter().enumerate() {
        let Some((entity, row)) = rows.iter().find(|(_, r)| r.slot == slot) else { return };
        entities.push(entity);
        if let Ok(mut n) = numbers.get_mut(row.number) {
            n.0 = (i + 1).to_string();
        }
        for (button, other, hidden) in [(row.up, row.down, i == 0), (row.down, row.up, i == 7)] {
            commands.entity(button).insert(if hidden { Visibility::Hidden } else { Visibility::Inherited });
            if hidden && focus.entity == Some(button) {
                focus.request = Some(other);
            }
        }
    }
    commands.entity(list).replace_children(&entities);
}

fn scroll(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut area: Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<Scroller>>,
    touch: Res<kit::touch::TouchMode>,
    focus: Res<Focus>,
    controls: Query<(&ComputedNode, &UiGlobalTransform), Or<(With<Action>, With<SelfFirst>)>>,
    mut previous_focus: Local<Option<(Entity, f32, f32)>>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    let Ok((mut pos, node, tf)) = area.single_mut() else {
        wheel.clear();
        *previous_focus = None;
        return;
    };
    let max = ((node.content_size().y - node.size().y) * node.inverse_scale_factor()).max(0.0);
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    let drag = touch.drag;
    let mut y = pos.y - dy - drag.y * node.inverse_scale_factor();
    let focused = focus.entity.filter(|_| focus.visible).and_then(|entity| {
        let (control, ctf) = controls.get(entity).ok()?;
        let (top, size) = kit::input::rect_of(node, tf);
        let (p, h) = kit::input::rect_of(control, ctf);
        Some((entity, p.y - top.y, h.y, size.y))
    });
    if let Some((entity, top, height, viewport)) = focused {
        // Content coordinates stay stable when the viewport scrolls, but change when a focused row moves.
        let content_top = top + pos.y;
        let moved = previous_focus.is_none_or(|(old, old_top, old_viewport)| {
            old != entity || (old_top - content_top).abs() > 0.5 || (old_viewport - viewport).abs() > 0.5
        });
        *previous_focus = Some((entity, content_top, viewport));
        if moved && dy == 0.0 && drag.y == 0.0 {
            y += top.min(0.0) + (top + height - viewport).max(0.0);
        }
    } else {
        *previous_focus = None;
    }
    let y = y.clamp(0.0, max);
    if pos.y != y { pos.y = y; }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_stops_at_both_ends_of_the_party_list() {
        let mut settings = UiSettings::default();
        assert!(!apply(Action::Move(Slot::T1, -1), &mut settings));
        assert!(!apply(Action::Move(Slot::R2, 1), &mut settings));
        assert!(settings.party_order.is_empty());

        assert!(apply(Action::Move(Slot::T2, -1), &mut settings));
        assert!(!apply(Action::Move(Slot::T2, -1), &mut settings));
        assert!(apply(Action::Move(Slot::R1, 1), &mut settings));
        assert!(!apply(Action::Move(Slot::R1, 1), &mut settings));
        assert_eq!(settings.party_slots(None), [Slot::T2, Slot::T1, Slot::H1, Slot::H2, Slot::M1, Slot::M2, Slot::R2, Slot::R1]);
    }

    #[test]
    fn reset_restores_the_default_order_and_keeps_the_pin_toggle() {
        for party_self_first in [false, true] {
            let mut settings = UiSettings { party_self_first, ..default() };
            assert!(apply(Action::Move(Slot::T1, 1), &mut settings));
            assert!(apply(Action::Reset, &mut settings));
            assert_eq!(settings.party_slots(None), Slot::ALL);
            assert_eq!(settings.party_self_first, party_self_first);
            assert!(!apply(Action::Reset, &mut settings));
        }
    }
}
