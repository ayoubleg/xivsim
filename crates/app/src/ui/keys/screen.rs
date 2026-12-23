//! The key bindings screen (settings): one line per action, by section; a click on a line waits for the next key
//! (Escape cancels, Backspace clears the line), a key already used by another action swaps at once, every line and
//! the whole list can go back to the defaults. Built by [`fill`] inside a modal: the pause menu's "Keys" page in a fight, the
//! board's own window (`home::modal`) on the home screen. Changes apply at once, go to `settings.json` ([`UiSettings::keys`]) and
//! stay local to the player: nothing here reaches the session.

use bevy::prelude::*;

use super::{bindable, Act, Bind, Bindings, Cat, DEFS};
use crate::ui::kit::input::{Captured, KeyCapture};
use crate::ui::kit::text::{Style, Tr};
use crate::ui::kit::widgets::{ControlLabel, Selected};
use crate::ui::kit::{Activate, Kit};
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

/// Always reserve one line so that changing a key does not move the next row.
#[derive(Component)]
pub struct KeysStatusText;

/// The scrolling list of the lines.
#[derive(Component)]
pub struct KeysList;

/// What the screen has to say after a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The other action whose binding just changed.
    Swapped(Act),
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

pub fn install(app: &mut App) {
    app.init_resource::<Rebind>().add_systems(Update, (react, sync_layout.after(react), sync.after(sync_layout), scroll));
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
    let note = kit.text(body, "", Style::Small, th.ink_2);
    kit.commands.entity(note).insert((TextLayout::default(), KeysStatusText));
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
            rb.note = binds.reset(*act).map(Note::Swapped);
            changed = true;
        } else if all.contains(a.0) {
            binds.reset_all();
            rb.note = None;
            rb.waiting = None;
            cap.active = false;
            changed = true;
        } else if layout_btn.contains(a.0) {
            s.kb_layout = super::Layout::next_choice(&s.kb_layout).to_string();
            dirty.mark(time.elapsed_secs_f64());
        }
    }
    if let (Some(got), Some(act)) = (cap.got.take(), rb.waiting) {
        match got {
            Captured::Cancel => {
                rb.waiting = None;
                rb.note = None;
            }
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
                } else {
                    rb.note = binds.set(act, Some(bind)).map(Note::Swapped);
                    rb.waiting = None;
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
        Some(Note::Swapped(other)) => {
            let key = binds.get(other).map(|b| b.label(&tr)).unwrap_or_else(|| tr.t("ui-keys-unset"));
            tr.ta("ui-keys-swapped", vec![("other", xivsim_sim_core::TextArg::Raw(tr.t(other.def().label))), ("key", xivsim_sim_core::TextArg::Raw(key))])
        }
        Some(Note::Reserved(bind)) => tr.ta("ui-keys-reserved", vec![("key", xivsim_sim_core::TextArg::Raw(bind.label(&tr)))]),
        None => tr.t("ui-keys-saved-note"),
    };
    for mut t in &mut status_text {
        if t.0 != msg {
            t.0 = msg.clone();
        }
    }
}

/// The wheel or a vertical swipe scrolls the list.
fn scroll(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut list: Query<(&mut ScrollPosition, &ComputedNode), With<KeysList>>,
    drop: Res<crate::ui::kit::DropState>,
    touch: Res<crate::ui::kit::touch::TouchMode>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if (dy == 0.0 && touch.drag.y == 0.0) || drop.open {
        return;
    }
    for (mut sp, n) in &mut list {
        let max = ((n.content_size().y - n.size().y) * n.inverse_scale_factor()).max(0.0);
        sp.y = (sp.y - dy - touch.drag.y * n.inverse_scale_factor()).clamp(0.0, max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_capture_swaps_and_saves_both_rows() {
        let mut app = App::new();
        app.add_message::<Activate>()
            .init_resource::<Time<Real>>()
            .init_resource::<UiSettings>()
            .init_resource::<Bindings>()
            .init_resource::<Dirty>()
            .init_resource::<Rebind>()
            .init_resource::<KeyCapture>()
            .add_systems(Update, react);
        let row = app.world_mut().spawn(KeyRow(Act::CamFree)).id();
        app.world_mut().write_message(Activate(row));
        app.update();
        assert!(app.world().resource::<KeyCapture>().active);
        let mut capture = app.world_mut().resource_mut::<KeyCapture>();
        capture.active = false;
        capture.got = Some(Captured::Key(KeyCode::Digit1, 0));
        app.update();
        let rb = app.world().resource::<Rebind>();
        assert_eq!(rb.waiting, None);
        assert_eq!(rb.note, Some(Note::Swapped(Act::Slot1)));
        assert!(app.world().resource::<Dirty>().at.is_some());
        let saved = Bindings::from_saved(&app.world().resource::<UiSettings>().keys);
        assert_eq!(saved.get(Act::CamFree), Act::Slot1.def().default);
        assert_eq!(saved.get(Act::Slot1), Act::CamFree.def().default);
        assert_eq!(&saved, app.world().resource::<Bindings>());
    }
}
