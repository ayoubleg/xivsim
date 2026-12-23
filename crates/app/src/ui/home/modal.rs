//! Settings windows shared with the pause menu. Escape is handled by the board.
use bevy::prelude::*;

use super::{updates, Packs, Pick};
use crate::shell::Screen;
use crate::ui::keys::screen as keys;
use crate::ui::kit::{widgets::Title, Activate, Focus, Focusable, Hit, Interact, Kit, Style, Tooltip};
use crate::ui::{party, settings::UiSettings};

#[cfg(not(target_arch = "wasm32"))]
use crate::ui::{gamefiles, kit::{field::TextField, slider::Checkbox}, settings::Dirty};

const LAYER: u8 = 10;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Open {
    Keys,
    Party,
    Update,
    #[cfg(not(target_arch = "wasm32"))]
    GameFiles,
}

#[derive(Component)]
struct Back;

#[derive(Resource, Default)]
pub(super) struct WindowState {
    pub open: Option<Open>,
    pub(super) update_ready: Option<updates::Notice>,
    window: Option<(Entity, Option<Entity>)>,
    #[cfg(not(target_arch = "wasm32"))]
    game_files: Option<gamefiles::Form>,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<WindowState>().add_systems(Update, window
        .after(super::build)
        .after(super::react)
        .after(updates::poll)
        .after(crate::ui::kit::slider::checkbox_flip)
        .after(crate::ui::kit::field::edit));
    app.add_systems(Update, (modal_scroll, ignore_hover));
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct AutoSetup {
    checked: Option<Option<usize>>,
    shown: bool,
}

#[derive(Component)]
struct ModalScroll;

#[derive(Component)]
struct IgnoreLink;

#[allow(clippy::too_many_arguments)]
fn window(
    mut kit: Kit,
    mut state: ResMut<WindowState>,
    mut acts: MessageReader<Activate>,
    open: Query<(Entity, &Open)>,
    back: Query<(), With<Back>>,
    mut focus: ResMut<Focus>,
    screen: Res<Screen>,
    #[cfg(not(target_arch = "wasm32"))] mut settings: ResMut<UiSettings>,
    #[cfg(target_arch = "wasm32")] settings: Res<UiSettings>,
    packs: Res<Packs>,
    pick: Res<Pick>,
    (lobby, dropdown, check_now): (Res<crate::ui::lobby::Lobby>, Res<crate::ui::kit::DropState>, Query<Entity, With<updates::CheckNow>>),
    mut aided: Local<bool>,
    #[cfg(not(target_arch = "wasm32"))] (mut auto, mut dirty, time, fields, boxes): (
        Local<AutoSetup>, ResMut<Dirty>, Res<Time<Real>>, Query<&TextField>, Query<&Checkbox>
    ),
) {
    if *screen != Screen::Home {
        if state.window.is_some() || state.open.is_some() {
            *state = WindowState::default();
        }
        return;
    }
    // Capture aids wait until the board has populated its settings card.
    if !*aided && !open.is_empty() {
        *aided = true;
        let args = crate::game::args::raw_args();
        if args.iter().any(|a| a == "--ui-keys") {
            state.open = Some(Open::Keys);
        } else if args.iter().any(|a| a == "--ui-party") {
            state.open = Some(Open::Party);
        }
    }
    for a in acts.read() {
        if let Ok((_, page)) = open.get(a.0) {
            state.open = Some(*page);
        } else if back.contains(a.0) {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(form) = state.game_files.take() {
                if form.apply(&fields, &boxes, &mut settings) {
                    dirty.mark(time.elapsed_secs_f64());
                }
            }
            state.open = None;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let suggested = if state.open.is_none() && state.window.is_none() && !auto.shown && !lobby.open && packs.listed
        && (packs.built || packs.list.is_empty())
    {
        let picked = packs.list.get(pick.pack).map(|p| (pick.pack, p));
        let index = picked.map(|(i, _)| i);
        if auto.checked == Some(index) {
            None
        } else {
            auto.checked = Some(index);
            let incomplete = picked.is_none_or(|(_, (loc, pack, _))| !gamefiles::complete_pack(loc, pack));
            let path = incomplete.then(|| gamefiles::setup_path(&settings)).flatten();
            if path.is_some() {
                auto.shown = true;
                state.open = Some(Open::GameFiles);
            }
            path
        }
    } else {
        None
    };
    // Let the first-run folder picker, lobby, dropdowns and other settings finish first.
    if state.update_ready.is_some() && state.open.is_none() && state.window.is_none() && !lobby.open && !dropdown.open
        && (packs.built || packs.list.is_empty())
    {
        state.open = Some(Open::Update);
    }
    let Some(page) = state.open else {
        if let Some((root, opener)) = state.window {
            kit.commands.entity(root).try_despawn();
            state.window = None;
            focus.request = opener;
            #[cfg(not(target_arch = "wasm32"))]
            { state.game_files = None; }
        }
        return;
    };
    if state.window.is_some() {
        return;
    }
    if page == Open::Update {
        let notice = state.update_ready.take().unwrap_or_default();
        let (root, later) = update_dialog(&mut kit, notice);
        state.window = Some((root, check_now.iter().next()));
        focus.request = Some(later);
        return;
    }
    let opener = open.iter().find(|(_, p)| **p == page).map(|(e, _)| e);
    #[cfg(not(target_arch = "wasm32"))]
    if page == Open::GameFiles {
        let (root, body) = kit.modal_ex(Title::Key("ui-gf-title"), LAYER, Node { width: px(510), max_width: percent(94), max_height: percent(94), ..default() });
        state.window = Some((root, opener));
        let content = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(8), min_height: px(0), flex_shrink: 1.0, overflow: Overflow::scroll_y(), ..default() });
        kit.commands.entity(content).insert((ModalScroll, ScrollPosition::default()));
        kit.commands.entity(body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), row_gap: px(10), min_height: px(0), flex_shrink: 1.0, ..default() });
        let mut values = (*settings).clone();
        if let Some(path) = suggested {
            values.game_dir = path;
            let note = kit.label(content, "ui-gf-setup-note", false, Style::Body, kit.theme.ink);
            kit.commands.entity(note).insert(TextLayout::default());
        }
        let form = gamefiles::form(&mut kit, content, &values, LAYER, 200.0, true);
        focus.request = Some(form.first());
        state.game_files = Some(form);
        let done = kit.button_ex(body, Some("ui-gf-setup-done"), None, true, LAYER);
        kit.commands.entity(done).insert(Back);
        return;
    }
    if opener.is_none() { return; }
    let (title, panel, layout) = match page {
        Open::Keys => ("ui-keys-title", keys::panel_node(), keys::body_node(&kit.theme)),
        Open::Party => ("ui-party-title", party::panel_node(), party::body_node(&kit.theme)),
        Open::Update => unreachable!(),
        #[cfg(not(target_arch = "wasm32"))]
        Open::GameFiles => unreachable!(),
    };
    let (root, body) = kit.modal_ex(Title::Key(title), LAYER, panel);
    state.window = Some((root, opener));
    kit.commands.entity(body).insert(layout);
    focus.request = Some(match page {
        Open::Keys => keys::fill(&mut kit, body),
        Open::Party => party::fill(&mut kit, body, &settings, packs.list.get(pick.pack).map(|p| &p.2)),
        Open::Update => unreachable!(),
        #[cfg(not(target_arch = "wasm32"))]
        Open::GameFiles => unreachable!(),
    });
    let close = kit.button_ex(body, Some("ui-pause-back"), None, false, LAYER);
    kit.commands.entity(close).insert(Back);
}

fn update_dialog(kit: &mut Kit, notice: updates::Notice) -> (Entity, Entity) {
    let th = kit.theme.clone();
    let (root, body) = kit.modal_ex(Title::Key("ui-update-available"), LAYER,
        Node { width: px(398), max_width: percent(94), max_height: percent(92), ..default() });
    let single = notice.versions.len() == 1;
    for (name, version) in notice.versions {
        let row = kit.node(body, Node {
            align_items: AlignItems::Center,
            justify_content: if single { JustifyContent::Center } else { JustifyContent::SpaceBetween },
            column_gap: px(14),
            padding: UiRect::horizontal(px(10)),
            ..default()
        });
        if name == "ui-update-characters" {
            kit.label(row, name, false, Style::Body, th.ink);
        } else {
            kit.text(row, name, Style::Body, th.ink);
        }
        kit.text(row, format!("v{version}"), Style::Body, th.accent);
    }
    let buttons = kit.node(body, Node { column_gap: px(12), flex_shrink: 0.0, ..default() });
    let cell = Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, flex_basis: px(0), ..default() };
    let left = kit.node(buttons, cell.clone());
    let right = kit.node(buttons, cell);
    let yes = kit.button_ex(left, Some("ui-update-yes"), None, true, LAYER);
    kit.commands.entity(yes).insert(updates::Choice::Download);
    let later = kit.button_ex(right, Some("ui-update-no"), None, false, LAYER);
    kit.commands.entity(later).insert((updates::Choice::Later, Tooltip(kit.tr.t("ui-update-later"))));
    let ignore = kit.label(body, "ui-update-ignore", false, Style::Small, th.ink_2);
    kit.commands.entity(ignore).insert((
        Node { align_self: AlignSelf::Center, flex_shrink: 0.0, ..default() },
        Hit, Focusable { layer: LAYER }, Interact::default(), IgnoreLink,
        updates::Choice::Ignore, Tooltip(kit.tr.t("ui-update-ignore-tip")),
    ));
    (root, later)
}

fn ignore_hover(theme: Res<crate::ui::kit::Theme>, mut links: Query<(&Interact, &mut TextColor), (With<IgnoreLink>, Changed<Interact>)>) {
    for (state, mut color) in &mut links {
        color.0 = if state.hover || state.focused { theme.accent } else { theme.ink_2 };
    }
}

fn modal_scroll(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut content: Query<(&mut ScrollPosition, &ComputedNode), With<ModalScroll>>,
    touch: Res<crate::ui::kit::touch::TouchMode>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if dy != 0.0 || touch.drag.y != 0.0 {
        for (mut scroll, node) in &mut content {
            let max = ((node.content_size().y - node.size().y) * node.inverse_scale_factor()).max(0.0);
            scroll.y = (scroll.y - dy - touch.drag.y * node.inverse_scale_factor()).clamp(0.0, max);
        }
    }
}
