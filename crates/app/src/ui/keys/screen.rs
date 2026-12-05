//! The key bindings screen (settings): one line per action, by section; a click on a line waits for the next key
//! (Escape cancels, Backspace clears the line), a key already used by another action asks before swapping, every line and
//! the whole list can go back to the defaults. Built by [`fill`] inside a modal: the pause menu's "Keys" page in a fight, the
//! board's own window ([`HomeModal`]) on the home screen. Changes apply at once, go to `ui.json` ([`UiSettings::keys`]) and
//! stay local to the player: nothing here reaches the session.

use bevy::prelude::*;

use super::{bindable, Act, Bind, Bindings, Cat, DEFS};
use crate::ui::kit::input::{Captured, KeyCapture};
use crate::ui::kit::text::{Style, Tr};
use crate::ui::kit::widgets::{ControlLabel, Selected, Title};
use crate::ui::kit::{Activate, Focus, Kit};
use crate::ui::settings::{Dirty, UiSettings};

/// Focus layer of the screen (the pause menu's).
const LAYER: u8 = 10;

/// Width of the window, UI units.
pub const WIDTH: f32 = 620.0;

/// The button of an action's current key.
#[derive(Component, Clone, Copy)]
pub struct KeyRow(pub Act);

/// The "default" button of an action's line.
#[derive(Component, Clone, Copy)]
pub struct KeyReset(pub Act);

#[derive(Component)]
pub struct KeysResetAll;

/// The button that picks the keyboard layout of the key names.
#[derive(Component)]
pub struct KeyLayoutBtn;

#[derive(Component)]
pub struct KeysSwap;

#[derive(Component)]
pub struct KeysKeep;

/// The block of the message and its choices (hidden when there is nothing to say).
#[derive(Component)]
pub struct KeysStatus;

#[derive(Component)]
pub struct KeysStatusText;

#[derive(Component)]
pub struct KeysChoices;

/// The scrolling list of the lines.
#[derive(Component)]
pub struct KeysList;

/// What the screen has to say after a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// the key is used by `other`: swap or cancel
    Conflict { act: Act, bind: Bind, other: Act },
    /// the key is kept by the interface
    Reserved(Bind),
}

/// State of the screen.
#[derive(Resource, Default)]
pub struct Rebind {
    /// the action whose key is being asked
    pub waiting: Option<Act>,
    pub note: Option<Note>,
}

/// The board's window (the home screen has no pause menu): open or not.
#[derive(Resource, Default)]
pub struct HomeModal {
    pub open: bool,
    built: bool,
}

#[derive(Component)]
pub struct HomeModalRoot;

/// The settings card's button that opens the window.
#[derive(Component)]
pub struct OpenKeys;

#[derive(Component)]
pub struct HomeKeysBack;

pub fn install(app: &mut App) {
    app.init_resource::<Rebind>().init_resource::<HomeModal>().add_systems(Update, (react, sync_layout.after(react), sync.after(sync_layout), scroll, home_modal));
}

/// Keeps the key names' layout in step with the setting; a change redraws every label that reads the bindings.
fn sync_layout(s: Res<UiSettings>, mut binds: ResMut<Bindings>) {
    if super::set_choice(&s.kb_layout) {
        binds.set_changed();
    }
}

/// Fills `body` (a modal's body) with the screen; returns the first thing to focus. The caller adds its own "back" button.
pub fn fill(kit: &mut Kit, body: Entity) -> Entity {
    let th = kit.theme.clone();
    let hint = kit.label(body, "ui-keys-hint", false, Style::Small, th.ink_3);
    kit.commands.entity(hint).insert(TextLayout::default());
    // the layout the key names are printed for: one button that cycles by language / QWERTY / AZERTY / QWERTZ
    let lrow = kit.node(body, Node { align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
    let l = kit.label(lrow, "ui-keys-layout", false, Style::Body, th.ink_2);
    kit.commands.entity(l).insert((TextLayout::default(), Node { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: px(0), min_width: px(0), ..default() }));
    let cell = kit.node(lrow, Node { flex_direction: FlexDirection::Column, min_width: px(190), ..default() });
    let lb = kit.button_ex(cell, None, Some(""), false, LAYER);
    kit.commands.entity(lb).insert(KeyLayoutBtn);
    let status = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap), display: Display::None, ..default() });
    kit.commands.entity(status).insert(KeysStatus);
    let msg = kit.text(status, "", Style::Small, th.fail);
    kit.commands.entity(msg).insert((TextLayout::default(), KeysStatusText));
    let choices = kit.node(status, Node { column_gap: px(th.gap), ..default() });
    kit.commands.entity(choices).insert(KeysChoices);
    let swap = kit.button_ex(choices, Some("ui-keys-swap"), None, true, LAYER);
    kit.commands.entity(swap).insert(KeysSwap);
    let keep = kit.button_ex(choices, Some("ui-keys-keep"), None, false, LAYER);
    kit.commands.entity(keep).insert(KeysKeep);
    let list = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), overflow: Overflow::scroll_y(), min_height: px(0), flex_shrink: 1.0, padding: UiRect::right(px(8)), ..default() });
    kit.commands.entity(list).insert((KeysList, ScrollPosition::default()));
    let mut first = None;
    for cat in Cat::SHOWN {
        // (a wrapper carries the margins: the game font's texts keep their own node)
        let wrap = kit.node(list, Node { margin: UiRect { top: px(th.gap * 1.5), bottom: px(th.gap), ..default() }, ..default() });
        kit.label(wrap, cat.label(), true, Style::Label, th.accent);
        for d in DEFS.iter().filter(|d| d.rebind && d.cat == cat) {
            let row = kit.node(list, Node { align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
            let l = kit.label(row, d.label, false, Style::Body, th.ink_2);
            kit.commands.entity(l).insert((TextLayout::default(), Node { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: px(0), min_width: px(0), ..default() }));
            let cell = kit.node(row, Node { flex_direction: FlexDirection::Column, min_width: px(190), ..default() });
            let b = kit.button_ex(cell, None, Some(""), false, LAYER);
            kit.commands.entity(b).insert(KeyRow(d.act));
            first.get_or_insert(b);
            let cell = kit.node(row, Node { flex_direction: FlexDirection::Column, min_width: px(96), ..default() });
            let r = kit.button_ex(cell, Some("ui-keys-reset-row"), None, false, LAYER);
            kit.commands.entity(r).insert(KeyReset(d.act));
        }
    }
    let all = kit.button_ex(body, Some("ui-keys-reset-all"), None, false, LAYER);
    kit.commands.entity(all).insert(KeysResetAll);
    let note = kit.label(body, "ui-keys-saved-note", false, Style::Small, th.ink_3);
    kit.commands.entity(note).insert(TextLayout::default());
    first.unwrap_or(all)
}

/// The node of the window's panel: wide enough for the lines, never taller than the screen (the list scrolls).
pub fn panel_node() -> Node {
    Node { width: px(WIDTH), max_width: percent(94), max_height: percent(92), ..default() }
}

/// What the body of the window needs besides [`fill`].
pub fn body_node(th: &crate::ui::kit::Theme) -> Node {
    Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(th.pad)), row_gap: px(th.gap), min_height: px(0), ..default() }
}

#[allow(clippy::too_many_arguments)]
fn react(
    mut acts: MessageReader<Activate>,
    rows: Query<&KeyRow>,
    resets: Query<&KeyReset>,
    all: Query<(), With<KeysResetAll>>,
    swap: Query<(), With<KeysSwap>>,
    keep: Query<(), With<KeysKeep>>,
    layout_btn: Query<(), With<KeyLayoutBtn>>,
    live: Query<(), With<KeyRow>>,
    mut cap: ResMut<KeyCapture>,
    mut rb: ResMut<Rebind>,
    mut binds: ResMut<Bindings>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
) {
    // the screen closed while a key was asked: stop asking
    if live.is_empty() {
        if rb.waiting.is_some() || rb.note.is_some() {
            rb.waiting = None;
            rb.note = None;
        }
        if cap.active {
            cap.active = false;
        }
        for _ in acts.read() {}
        return;
    }
    let mut changed = false;
    for a in acts.read() {
        if let Ok(KeyRow(act)) = rows.get(a.0) {
            rb.note = None;
            if rb.waiting == Some(*act) {
                rb.waiting = None;
                cap.active = false;
            } else {
                rb.waiting = Some(*act);
                cap.got = None;
                cap.active = true;
            }
        } else if let Ok(KeyReset(act)) = resets.get(a.0) {
            binds.reset(*act);
            rb.note = None;
            changed = true;
        } else if all.contains(a.0) {
            binds.reset_all();
            rb.note = None;
            rb.waiting = None;
            cap.active = false;
            changed = true;
        } else if swap.contains(a.0) {
            if let Some(Note::Conflict { act, bind, other }) = rb.note.take() {
                binds.swap_in(act, bind, other);
                changed = true;
            }
        } else if keep.contains(a.0) {
            rb.note = None;
        } else if layout_btn.contains(a.0) {
            s.kb_layout = super::Layout::next_choice(&s.kb_layout).to_string();
            dirty.mark(time.elapsed_secs_f64());
        }
    }
    if let (Some(got), Some(act)) = (cap.got.take(), rb.waiting) {
        match got {
            Captured::Cancel => rb.waiting = None,
            Captured::Clear => {
                binds.set(act, None);
                rb.waiting = None;
                rb.note = None;
                changed = true;
            }
            Captured::Key(code, mods) => {
                let bind = Bind::Key { code, mods };
                if !bindable(code) {
                    // keep asking: another key
                    rb.note = Some(Note::Reserved(bind));
                    cap.active = true;
                } else if let Some(other) = binds.conflict(act, bind) {
                    rb.note = Some(Note::Conflict { act, bind, other });
                    rb.waiting = None;
                } else {
                    binds.set(act, Some(bind));
                    rb.waiting = None;
                    rb.note = None;
                    changed = true;
                }
            }
        }
    }
    if changed {
        s.keys = binds.to_saved();
        dirty.mark(time.elapsed_secs_f64());
    }
}

#[allow(clippy::too_many_arguments)]
fn sync(
    binds: Res<Bindings>,
    rb: Res<Rebind>,
    tr: Res<Tr>,
    added: Query<(), Added<KeyRow>>,
    mut rows: Query<(&KeyRow, &ControlLabel, &mut Selected)>,
    layout_btn: Query<&ControlLabel, With<KeyLayoutBtn>>,
    settings: Res<UiSettings>,
    mut texts: Query<&mut Text, Without<KeysStatusText>>,
    mut status: Query<&mut Node, With<KeysStatus>>,
    mut choices: Query<&mut Node, (With<KeysChoices>, Without<KeysStatus>)>,
    mut status_text: Query<&mut Text, With<KeysStatusText>>,
) {
    if !(binds.is_changed() || rb.is_changed() || tr.is_changed() || !added.is_empty()) {
        return;
    }
    for (row, label, mut sel) in &mut rows {
        let waiting = rb.waiting == Some(row.0);
        let t = if waiting { tr.t("ui-keys-wait") } else { binds.get(row.0).map(|b| b.label(&tr)).unwrap_or_else(|| tr.t("ui-keys-unset")) };
        if let Ok(mut text) = texts.get_mut(label.0) {
            if text.0 != t {
                text.0 = t;
            }
        }
        if sel.0 != waiting {
            sel.0 = waiting;
        }
    }
    let shown = match super::Layout::from_id(&settings.kb_layout) {
        Some(l) => l.id().to_ascii_uppercase(),
        None => tr.ta("ui-keys-layout-auto", vec![("layout", xivsim_sim_core::TextArg::Raw(super::layout(&tr).id().to_ascii_uppercase()))]),
    };
    for label in &layout_btn {
        if let Ok(mut text) = texts.get_mut(label.0) {
            if text.0 != shown {
                text.0 = shown.clone();
            }
        }
    }
    let msg = match rb.note {
        Some(Note::Conflict { bind, other, .. }) => tr.ta("ui-keys-conflict", vec![("key", xivsim_sim_core::TextArg::Raw(bind.label(&tr))), ("other", xivsim_sim_core::TextArg::Raw(tr.t(other.def().label)))]),
        Some(Note::Reserved(bind)) => tr.ta("ui-keys-reserved", vec![("key", xivsim_sim_core::TextArg::Raw(bind.label(&tr)))]),
        None => String::new(),
    };
    for mut t in &mut status_text {
        if t.0 != msg {
            t.0 = msg.clone();
        }
    }
    let (show, ask) = (rb.note.is_some(), matches!(rb.note, Some(Note::Conflict { .. })));
    for mut n in &mut status {
        let d = if show { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    for mut n in &mut choices {
        let d = if ask { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
}

/// The wheel scrolls the list.
fn scroll(mut wheel: MessageReader<bevy::input::mouse::MouseWheel>, mut list: Query<(&mut ScrollPosition, &ComputedNode), With<KeysList>>, drop: Res<crate::ui::kit::DropState>) {
    use bevy::input::mouse::MouseScrollUnit;
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if dy == 0.0 || drop.open {
        return;
    }
    for (mut sp, n) in &mut list {
        let max = ((n.content_size().y - n.size().y) * n.inverse_scale_factor()).max(0.0);
        sp.y = (sp.y - dy).clamp(0.0, max);
    }
}

/// The home board's window: opened by the settings card's button, closed by its Back button or Escape. (`--ui-keys` opens
/// it from the start, a capture aid.)
#[allow(clippy::too_many_arguments)]
fn home_modal(
    mut kit: Kit,
    mut state: ResMut<HomeModal>,
    mut acts: MessageReader<Activate>,
    open: Query<(), With<OpenKeys>>,
    back: Query<(), With<HomeKeysBack>>,
    roots: Query<Entity, With<HomeModalRoot>>,
    mut focus: ResMut<Focus>,
    screen: Res<crate::shell::Screen>,
    mut aided: Local<bool>,
) {
    if *screen != crate::shell::Screen::Home {
        if state.open || state.built {
            state.open = false;
            state.built = false;
        }
        return;
    }
    if !*aided {
        *aided = true;
        if crate::game::args::raw_args().iter().any(|a| a == "--ui-keys") && !open.is_empty() {
            state.open = true;
        } else if crate::game::args::raw_args().iter().any(|a| a == "--ui-keys") {
            // the board is not built yet: ask again next frame
            *aided = false;
        }
    }
    for a in acts.read() {
        if open.contains(a.0) {
            state.open = true;
        } else if back.contains(a.0) {
            state.open = false;
        }
    }
    // (Escape is read by the board's own system, which closes the window instead of quitting)
    if state.open && !state.built {
        state.built = true;
        let (root, body) = kit.modal_ex(Title::Key("ui-keys-title"), LAYER, panel_node());
        kit.commands.entity(root).insert(HomeModalRoot);
        let th = kit.theme.clone();
        kit.commands.entity(body).insert(body_node(&th));
        let first = fill(&mut kit, body);
        let b = kit.button_ex(body, Some("ui-pause-back"), None, false, LAYER);
        kit.commands.entity(b).insert(HomeKeysBack);
        focus.request = Some(first);
    } else if !state.open && state.built {
        state.built = false;
        for r in &roots {
            kit.commands.entity(r).despawn();
        }
    }
}
