//! Selector behaviour and the drop-down list of the kit (docs/tech/ui.md "Sélecteurs").
//!
//! A selector (`Kit::selector`) is "◀ value ▶". With the pointer, the left arrow steps back and the right arrow steps
//! forward (a [`StepMsg`], like Left / Right with the keyboard focus on it); the value, or Enter / Space / A on the
//! focused selector, opens the list of every choice. The list is a layer of its own above everything (a scrim that
//! closes it on a click outside, then the panel with one row per choice): Up / Down move, Enter picks, Escape / B
//! closes, the wheel scrolls a long list, and the panel stays inside the window (below the selector, above it when
//! there is no room). A pick comes back as a [`PickMsg`]; the screen owning the selector keeps its [`Choices`] up to date.

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

use super::input::{rect_of, Activate, Device, Disabled, Focus, Focusable, Hit, Interact, Pointer, StepMsg, UiBlock};
use super::plate::Look;
use super::text::Style;
use super::theme::Theme;
use super::widgets::{cut, Kit, LookSet, Selected};

/// Focus layer of the list: above every screen and modal.
pub const LAYER: u8 = 250;

/// The parts of a selector: an arrow on each side and the value between them (each a node and its text).
#[derive(Component, Clone, Copy)]
pub struct SelectorParts {
    pub left: Entity,
    pub left_text: Entity,
    pub value_text: Entity,
    pub right: Entity,
    pub right_text: Entity,
}

/// Every choice of a selector (their texts) and the current one, kept up to date by the screen.
#[derive(Component, Default, Clone, PartialEq, Debug)]
pub struct Choices {
    pub items: Vec<String>,
    pub current: usize,
}

/// Close the open list if this selector's choices are added or removed.
#[derive(Component)]
pub struct CloseOnChoiceCountChange;

impl Choices {
    /// Sets the choices, touching the component only when something changed.
    pub fn set(this: &mut Mut<Choices>, items: Vec<String>, current: usize) {
        if this.items != items || this.current != current {
            this.items = items;
            this.current = current;
        }
    }
}

/// A choice picked in the list of a selector.
#[derive(Message, Clone, Copy, Debug)]
pub struct PickMsg {
    pub entity: Entity,
    pub index: usize,
}

/// The list that is open, if any.
#[derive(Resource, Default)]
pub struct DropState {
    pub open: bool,
    /// Escape / B asked to close it (set by the keyboard layer, applied here)
    pub(super) close: bool,
    owner: Option<Entity>,
    root: Option<Entity>,
    choice_count: usize,
}

/// The scrim under the list (a click on it closes the list).
#[derive(Component)]
pub struct DropRoot;

/// The panel of the rows; `owner` = the selector it belongs to.
#[derive(Component)]
pub struct DropList {
    owner: Entity,
}

#[derive(Component)]
pub struct DropItem(usize);

/// Click on a selector: an arrow steps, the value (or the keyboard) opens the list.
#[allow(clippy::too_many_arguments)]
pub fn selector_click(
    mut acts: MessageReader<Activate>,
    sels: Query<(&SelectorParts, &Choices, &ComputedNode, &UiGlobalTransform), Without<Disabled>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    pointer: Res<Pointer>,
    mut steps: MessageWriter<StepMsg>,
    mut state: ResMut<DropState>,
    mut kit: Kit,
    mut ui_focus: ResMut<Focus>,
) {
    let _cost = super::Cost::start();
    for a in acts.read() {
        let Ok((parts, choices, node, tf)) = sels.get(a.0) else { continue };
        let at = if ui_focus.device == Device::Mouse { pointer.phys } else { None };
        let inside = |e: Entity| at.is_some_and(|p| nodes.get(e).is_ok_and(|(n, t)| n.contains_point(*t, p)));
        if inside(parts.left) {
            info!("XIVSIM_INPUT selector arrow -1");
            steps.write(StepMsg { entity: a.0, dir: -1, big: false });
        } else if inside(parts.right) {
            info!("XIVSIM_INPUT selector arrow +1");
            steps.write(StepMsg { entity: a.0, dir: 1, big: false });
        } else if !state.open && !choices.items.is_empty() {
            info!("XIVSIM_INPUT selector list opened ({} choices, current {})", choices.items.len(), choices.current);
            let (min, size) = rect_of(node, tf);
            open(&mut kit, &mut state, &mut ui_focus, a.0, choices, min, size);
        }
    }
}

fn open(kit: &mut Kit, state: &mut DropState, focus: &mut Focus, owner: Entity, choices: &Choices, min: Vec2, size: Vec2) {
    let inset = if kit.theme.game.is_some() { kit.theme.geo.list_inset } else { [0.0; 4] };
    let root = kit
        .commands
        .spawn((
            Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: percent(100), height: percent(100), ..default() },
            GlobalZIndex(6_000),
            Hit,
            UiBlock,
            DropRoot,
        ))
        .id();
    let list = kit.plate(
        Some(root),
        Look::List,
        cut::CHIP,
        Node {
            position_type: PositionType::Absolute,
            left: px(min.x),
            top: px(min.y + size.y),
            min_width: px(size.x),
            max_height: percent(96),
            flex_direction: FlexDirection::Column,
            padding: if inset.iter().sum::<f32>() > 0.0 { UiRect { left: px(inset[0]), top: px(inset[1]), right: px(inset[2]), bottom: px(inset[3]) } } else { UiRect::all(px(4)) },
            row_gap: px(2),
            overflow: Overflow::scroll_y(),
            ..default()
        },
    );
    // hidden until `place` has measured it
    kit.commands.entity(list).insert((DropList { owner }, ScrollPosition::default(), Visibility::Hidden));
    let ink = kit.theme.ink;
    let mut current = None;
    for (i, label) in choices.items.iter().enumerate() {
        let row = kit.plate(
            Some(list),
            Look::Cell,
            cut::CHIP,
            Node { padding: UiRect::axes(px(12), px(6)), flex_shrink: 0.0, align_items: AlignItems::Center, ..default() },
        );
        kit.commands.entity(row).insert((
            Hit,
            Focusable { layer: LAYER },
            Interact::default(),
            Selected(i == choices.current),
            LookSet { normal: Look::Cell, hover: Look::CellHover, down: Look::CellHover, on: Look::CellCurrent },
            DropItem(i),
        ));
        kit.text(row, label.clone(), Style::Body, ink);
        if i == choices.current {
            current = Some(row);
        }
    }
    focus.request = current.or(focus.request);
    state.open = true;
    state.close = false;
    state.owner = Some(owner);
    state.root = Some(root);
    state.choice_count = choices.items.len();
}

/// Picks, clicks outside, Escape, the wheel; closes the list when its selector goes away.
#[allow(clippy::too_many_arguments)]
pub fn drop_input(
    mut commands: Commands,
    mut acts: MessageReader<Activate>,
    mut wheel: MessageReader<MouseWheel>,
    touch: Res<super::touch::TouchMode>,
    mut state: ResMut<DropState>,
    mut focus: ResMut<Focus>,
    mut picks: MessageWriter<PickMsg>,
    items: Query<&DropItem>,
    roots: Query<(), With<DropRoot>>,
    owners: Query<(&Choices, Has<Disabled>, Has<CloseOnChoiceCountChange>), With<SelectorParts>>,
    mut lists: Query<(&mut ScrollPosition, &ComputedNode), With<DropList>>,
) {
    let _cost = super::Cost::start();
    if !state.open {
        // nothing is open: the messages of the frame belong to other screens
        for _ in wheel.read() {}
        return;
    }
    let Some(owner) = state.owner else { return };
    let (disabled, choices_changed) = owners.get(owner).map_or((true, false), |(choices, disabled, tracked)| {
        (disabled, tracked && choices.items.len() != state.choice_count)
    });
    let mut close = std::mem::take(&mut state.close) || choices_changed;
    for a in acts.read() {
        if choices_changed {
            continue;
        }
        if let Ok(i) = items.get(a.0) {
            info!("XIVSIM_INPUT selector pick {}", i.0);
            picks.write(PickMsg { entity: owner, index: i.0 });
            close = true;
        } else if roots.contains(a.0) {
            close = true;
        }
    }
    // the selector went away, or became unusable
    if disabled {
        close = true;
    }
    let dy: f32 = wheel.read().map(|w| match w.unit {
        MouseScrollUnit::Line => w.y * 36.0,
        MouseScrollUnit::Pixel => w.y,
    }).sum();
    if dy != 0.0 || touch.drag.y != 0.0 {
        for (mut sp, n) in &mut lists {
            let k = n.inverse_scale_factor();
            let max = ((n.content_size().y - n.size().y) * k).max(0.0);
            sp.y = (sp.y - dy - touch.drag.y * k).clamp(0.0, max);
        }
    }
    if close {
        info!("XIVSIM_INPUT selector list closed");
        if let Some(r) = state.root.take() {
            commands.entity(r).despawn();
        }
        state.open = false;
        state.owner = None;
        // the keyboard comes back to the selector
        focus.request = Some(owner);
    }
}

/// Puts the list under its selector, or above it when it does not fit, inside the window; shows it once measured; keeps
/// the focused row in view.
#[allow(clippy::too_many_arguments)]
pub fn drop_place(
    state: Res<DropState>,
    focus: Res<Focus>,
    mut lists: Query<(&DropList, &mut Node, &ComputedNode, &UiGlobalTransform, &mut Visibility, &mut ScrollPosition)>,
    roots: Query<&ComputedNode, With<DropRoot>>,
    owners: Query<(&ComputedNode, &UiGlobalTransform), Without<DropList>>,
    rows: Query<(&ComputedNode, &UiGlobalTransform), With<DropItem>>,
    mut last: Local<Option<Entity>>,
) {
    let _cost = super::Cost::start();
    if !state.open {
        *last = None;
        return;
    }
    let Some(root) = state.root.and_then(|r| roots.get(r).ok()) else { return };
    let win = root.size() * root.inverse_scale_factor();
    for (l, mut node, n, tf, mut vis, mut sp) in &mut lists {
        let Ok((on, otf)) = owners.get(l.owner) else { continue };
        let (omin, osize) = rect_of(on, otf);
        let (_, size) = rect_of(n, tf);
        if size.x <= 0.0 {
            continue;
        }
        let m = 4.0;
        let left = omin.x.min(win.x - size.x - m).max(m);
        let below = omin.y + osize.y + 2.0;
        let top = if below + size.y <= win.y - m {
            below
        } else if omin.y - 2.0 - size.y >= m {
            omin.y - 2.0 - size.y
        } else {
            (win.y - size.y - m).max(m)
        };
        if node.left != px(left) {
            node.left = px(left);
        }
        if node.top != px(top) {
            node.top = px(top);
        }
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
        // the focused row stays in view (keyboard, pad)
        if *last != focus.entity {
            *last = focus.entity;
            if let Some((rn, rtf)) = focus.entity.and_then(|e| rows.get(e).ok()) {
                let (rmin, rsize) = rect_of(rn, rtf);
                let (lmin, lsize) = rect_of(n, tf);
                let over = (lmin.y + 6.0) - rmin.y;
                let under = (rmin.y + rsize.y) - (lmin.y + lsize.y - 6.0);
                if over > 0.0 {
                    sp.y = (sp.y - over).max(0.0);
                } else if under > 0.0 {
                    sp.y += under;
                }
            }
        }
    }
}

/// Colours of a selector's arrows and value: the arrow under the pointer lights up; a disabled selector is dimmed.
pub fn selector_inks(
    theme: Res<Theme>,
    pointer: Res<Pointer>,
    focus: Res<Focus>,
    sels: Query<(&SelectorParts, &Interact, Has<Disabled>)>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut inks: Query<&mut TextColor>,
) {
    let _cost = super::Cost::start();
    let mouse = focus.device == Device::Mouse;
    for (p, i, disabled) in &sels {
        let at = pointer.phys.filter(|_| mouse && i.hover);
        let over = |e: Entity| at.is_some_and(|pt| nodes.get(e).is_ok_and(|(n, t)| n.contains_point(*t, pt)));
        let (arrow, value) = if disabled { (theme.ink_3, theme.ink_3) } else { (theme.accent, theme.ink) };
        let lit = theme.ink;
        let want = [
            (p.left_text, if !disabled && over(p.left) { lit } else { arrow }),
            (p.value_text, value),
            (p.right_text, if !disabled && over(p.right) { lit } else { arrow }),
        ];
        for (e, c) in want {
            if let Ok(mut t) = inks.get_mut(e) {
                if t.0 != c {
                    t.0 = c;
                }
            }
        }
    }
}
