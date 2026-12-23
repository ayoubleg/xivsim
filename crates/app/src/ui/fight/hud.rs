//! HUD panels of the fight: encounter info, party list, enmity list, target and focus target bars, status strips,
//! action bar. Built once when the pack is mounted; each frame only changed texts / fractions are written, and a list
//! is rebuilt only when its rows change (signature compare).

use bevy::prelude::*;
use xivsim_sim_core::{EntityRef, GameSheet, NpcId, Slot, TextArg};

use super::super::icons::Icons;
use super::super::kit::input::{rect_of, Disabled, Draggable, Focusable, Hit, Interact, Pointer, UiBlock};
use super::super::kit::plate::{role_look, Look};
use super::super::kit::text::Style;
use super::super::kit::text::I18n;
use super::super::kit::widgets::{cut, BarFill, ControlLabel, Selected, Tooltip};
use super::super::kit::{Activate, DragMsg, DragPhase, Kit};
use super::super::settings::{Dirty, UiSettings};
use super::{cast_listed, cast_of, find_npc, game_name, npc_name, phase_label_keys, role_short, seat_job, set_text, Memo, Targeting};
use crate::game::{Outbox, Shown, Static};
use crate::ui::keys::{Act, Bindings};

/// Entities the HUD updates.
#[derive(Resource)]
pub struct HudRefs {
    pub(super) tank: super::tank::Widget,
    /// Set only after the alternative game layouts are ready. Focus, inputs and timeline remain active.
    pub game_panels: bool,
    pub info_phase: Entity,
    pub info_mech: Entity,
    /// session code line of a relay session (empty in a solo fight)
    pub info_net: Entity,
    pub info_time: Entity,
    pub info_state: Entity,
    pub party_body: Entity,
    pub enmity_body: Entity,
    pub target: Frame,
    pub focus: Frame,
    pub actions: Entity,
    pub timeline_root: Entity,
    pub timeline_body: Entity,
}

/// A target-style frame (target bar, focus target).
#[derive(Clone, Copy)]
pub struct Frame {
    pub root: Entity,
    pub icon: Entity,
    pub name: Entity,
    pub sub: Entity,
    pub aggro: Entity,
    pub cast_row: Entity,
    pub cast_name: Entity,
    pub cast_left: Entity,
    pub cast_fill: Entity,
    pub hp_row: Entity,
    pub hp_fill: Entity,
    pub hp_text: Entity,
}

/// The buttons under the session line: copy the code, copy the invitation link.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum CopyBtn {
    Code,
    Link,
}

/// Holder of the copy buttons (hidden outside a session).
#[derive(Component)]
pub struct CopyRow;

/// The nodes of the copy row and of its buttons, and only those: an unfiltered query here matched every node of the
/// interface and forced them all to `Display::Flex` each frame (the layout mode's frame included).
type CopyNodes<'w, 's> = Query<'w, 's, (Option<&'static CopyRow>, Option<&'static CopyBtn>, &'static mut Node), Or<(With<CopyRow>, With<CopyBtn>)>>;

/// Shows the copy row in a session, the link button when there is a link.
fn copy_visibility(nodes: &mut CopyNodes, in_session: bool, has_link: bool) {
    for (row, btn, mut node) in nodes {
        let show = match (row, btn) {
            (Some(_), _) => in_session,
            (None, Some(CopyBtn::Link)) => has_link,
            _ => true,
        };
        let d = if show { Display::Flex } else { Display::None };
        if node.display != d {
            node.display = d;
        }
    }
}

/// How long a copy button says "Copied".
const COPIED_S: f64 = 1.5;

/// A movable HUD panel (drag its header); `id` keys the saved layout.
#[derive(Component)]
pub struct HudPanel {
    pub id: &'static str,
}

/// Owner of a status strip.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum StripOwner {
    Player(Slot),
    Target,
    Focus,
}

#[derive(Component)]
pub struct Strip {
    pub owner: StripOwner,
    pub sig: Vec<(u32, u8, u32)>,
    pub big: bool,
}

#[derive(Component)]
pub struct StripTimer(pub usize, pub u32);

#[derive(Component)]
pub struct EnmityEntry(pub NpcId);

#[derive(Component)]
pub struct PartyRowOf(pub Slot);

/// The grip of a party row: dragging it reorders the list.
#[derive(Component)]
pub struct PartyGrip(pub Slot);

/// Apply the saved order to the live row entities and save changes from dragging a grip.
#[allow(clippy::too_many_arguments)]
pub fn party_reorder(
    mut drags: MessageReader<DragMsg>,
    mut grips: Query<(&PartyGrip, &mut Visibility)>,
    rows: Query<(&PartyRowOf, &ComputedNode, &UiGlobalTransform)>,
    children: Query<&Children>,
    refs: Option<Res<HudRefs>>,
    shown: Res<Shown>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut wait: Local<u8>,
) {
    *wait = wait.saturating_sub(1);
    let Some(r) = refs else { return };
    if r.game_panels {
        drags.clear();
        return;
    }
    let Ok(children) = children.get(r.party_body) else { return };
    let pinned = shown.seat.filter(|_| s.party_self_first);
    for (grip, mut visibility) in &mut grips {
        visibility.set_if_neq(if pinned == Some(grip.0) { Visibility::Hidden } else { Visibility::Inherited });
    }

    let mut by_slot = [None; 8];
    for row in children.iter() {
        if let Ok((seat, _, _)) = rows.get(row) {
            by_slot[seat.0.index()] = Some(row);
        }
    }
    let ordered = |settings: &UiSettings| {
        settings.party_slots(shown.seat).into_iter().filter_map(move |slot| by_slot[slot.index()])
    };
    let mut sync_order = !children.iter().eq(ordered(&s));
    for d in drags.read() {
        let Ok((grip, _)) = grips.get(d.entity) else { continue };
        if d.phase != DragPhase::Move || *wait > 0 || sync_order || pinned == Some(grip.0) {
            continue;
        }
        let dest = children.iter().find_map(|row| {
            let (seat, node, transform) = rows.get(row).ok()?;
            let (min, size) = rect_of(node, transform);
            (min.y <= d.pos.y && d.pos.y < min.y + size.y).then_some(seat.0)
        });
        if let Some(dest) = dest {
            if s.move_party_slot(grip.0, dest, shown.seat) {
                dirty.mark(time.elapsed_secs_f64());
                info!("XIVSIM_INPUT party order {:?}", s.party_order);
                sync_order = true;
            }
        }
    }
    if sync_order {
        let ents: Vec<_> = ordered(&s).collect();
        commands.entity(r.party_body).replace_children(&ents);
        // Wait for layout to update the row rectangles before using them again.
        *wait = 2;
    }
}

#[derive(Component)]
pub struct ActionSlot {
    pub key: String,
    pub aid: u32,
    pub recast: Entity,
    /// the dark clock-sweep overlay over the icon, and its last drawn step (-1: not drawn yet)
    pub clock: Entity,
    pub total: f64,
    pub q: i32,
}

/// Steps of the clock sweep (one per ~4 degrees: smooth enough, and the overlay is rebuilt only when a step changes).
const CLOCK_STEPS: f32 = 90.0;

/// Dark overlay of an action slot: a clock sweep with `left` (0..1) of the recast still to run, clockwise from the top.
fn clock_gradient(scrim: Color, left: f32) -> BackgroundGradient {
    let a = ((1.0 - left.clamp(0.0, 1.0)) * std::f32::consts::TAU).max(0.0005);
    BackgroundGradient(vec![Gradient::Conic(ConicGradient::new(
        UiPosition::CENTER,
        vec![
            AngularColorStop::new(Color::NONE, 0.0),
            AngularColorStop::new(Color::NONE, a),
            AngularColorStop::new(scrim, a),
            AngularColorStop::new(scrim, std::f32::consts::TAU),
        ],
    ))])
}

pub(super) fn lb_label(tr: &super::super::kit::Tr, effect: xivsim_sim_core::ActionEffectKind) -> Option<String> {
    lb_label_key(effect).map(|key| tr.t(key))
}

pub(super) fn lb_label_key(effect: xivsim_sim_core::ActionEffectKind) -> Option<&'static str> {
    match effect {
        xivsim_sim_core::ActionEffectKind::TankLimitBreak { .. } => Some("ui-action-short-tank-lb"),
        xivsim_sim_core::ActionEffectKind::GroundLimitBreak { .. } => Some("ui-action-short-caster-lb"),
        _ => None,
    }
}

/// Name of a player action: the game's, or the interface's own when the pack lacks the sheet row.
fn action_name(kit: &Kit, st: &Static, lang: &str, key: &str, id: u32) -> String {
    let n = game_name(st, lang, GameSheet::Action, id);
    if n.contains('#') {
        let k = format!("ui-action-{}", key.replace('_', "-"));
        let t = kit.tr.t(&k);
        if t != k {
            return t;
        }
    }
    n
}

/// Where a panel starts before the user moves it.
#[derive(Clone, Copy)]
enum Anchor {
    TopLeft(f32, f32),
    TopRight(f32, f32),
    TopCenter(f32, f32),
}

/// `grow`: the widest the panel may become (the panel's `width` is then its least width and it widens with its content;
/// a longer text wraps inside the frame).
fn panel_node(id: &str, a: Anchor, width: f32, grow: Option<f32>, s: &UiSettings) -> Node {
    let mut n = Node { position_type: PositionType::Absolute, width: px(width), ..default() };
    if let Some(max) = grow {
        n.width = Val::Auto;
        n.min_width = px(width);
        n.max_width = px(max);
    }
    if let Some((l, t)) = s.layout.get(id) {
        n.left = px(*l);
        n.top = px(*t);
        return n;
    }
    match a {
        Anchor::TopLeft(x, y) => {
            n.left = px(x);
            n.top = px(y);
        }
        Anchor::TopRight(x, y) => {
            n.right = px(x);
            n.top = px(y);
        }
        Anchor::TopCenter(dx, y) => {
            n.left = percent(50);
            n.margin = UiRect::left(px(-width * 0.5 + dx));
            n.top = px(y);
        }
    }
    n
}

/// A movable HUD panel with a title header; returns (root, body, header).
fn hud_panel(kit: &mut Kit, s: &UiSettings, id: &'static str, title: &str, a: Anchor, width: f32) -> (Entity, Entity, Entity) {
    hud_panel_ex(kit, s, id, title, a, width, None)
}

/// [`hud_panel`] that widens with its content up to `grow` units.
fn hud_panel_ex(kit: &mut Kit, s: &UiSettings, id: &'static str, title: &str, a: Anchor, width: f32, grow: Option<f32>) -> (Entity, Entity, Entity) {
    let (root, body) = kit.panel(None, Some(title), Look::Hud, panel_node(id, a, width, grow, s));
    kit.commands.entity(root).insert((HudPanel { id }, GlobalZIndex(100)));
    // the header is the first child spawned by `panel`: find it through a fresh marker on the panel head
    let head = kit.commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), height: px(24), ..default() }, Hit, Draggable, ChildOf(root))).id();
    (root, body, head)
}

fn frame(kit: &mut Kit, parent: Entity, big: bool, owner: StripOwner) -> Frame {
    let t = kit.theme.clone();
    let line = kit.node(parent, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
    let icon = kit.plate(Some(line), Look::Chip, cut::CHIP, Node { width: px(if big { 34.0 } else { 26.0 }), height: px(if big { 30.0 } else { 22.0 }), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() });
    let names = kit.node(line, Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, ..default() });
    let name = kit.text(names, "", if big { Style::H2 } else { Style::Body }, t.ink);
    let sub = kit.text(names, "", Style::Small, t.ink_2);
    let aggro = kit.node(line, Node { column_gap: px(4), align_items: AlignItems::Center, ..default() });
    // cast
    let cast_row = kit.node(parent, Node { flex_direction: FlexDirection::Column, row_gap: px(2), display: Display::None, ..default() });
    let cl = kit.node(cast_row, Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::FlexEnd, ..default() });
    let cast_name = kit.text(cl, "", if big { Style::H2 } else { Style::Small }, t.ink);
    let cast_left = kit.text(cl, "", if big { Style::NumBig } else { Style::Num }, t.time);
    let br = kit.node(cast_row, Node { ..default() });
    let (_, cast_fill) = kit.bar(br, true, if big { 10.0 } else { 6.0 });
    // expected HP (R8), only when the sim gives a bar
    let hp_row = kit.node(parent, Node { column_gap: px(8), align_items: AlignItems::Center, display: Display::None, ..default() });
    let (_, hp_fill) = kit.bar(hp_row, false, if big { 7.0 } else { 5.0 });
    kit.commands.entity(hp_fill).insert(BackgroundColor(t.ok));
    let hp_text = kit.text(hp_row, "", Style::Num, t.ink_2);
    let strip = kit.node(parent, Node { column_gap: px(3), flex_wrap: FlexWrap::Wrap, min_height: px(4), ..default() });
    kit.commands.entity(strip).insert(Strip { owner, sig: vec![(u32::MAX, 0, 0)], big });
    Frame { root: parent, icon, name, sub, aggro, cast_row, cast_name, cast_left, cast_fill, hp_row, hp_fill, hp_text }
}

pub fn build(mut kit: Kit, st: Option<Res<Static>>, s: Res<UiSettings>, refs: Option<Res<HudRefs>>) {
    if refs.is_some() || st.is_none() {
        return;
    }
    // (the enmity and timeline panels start at a first slot; `hudlayout::apply` stacks them under the real height of the
    // panels above while the user has not moved them)
    let t = kit.theme.clone();
    // encounter info
    let (_, body, _) = hud_panel_ex(&mut kit, &s, "info", "ui-hud-info", Anchor::TopRight(14.0, 12.0), 260.0, Some(t.geo.panel_max));
    let info_phase = kit.text(body, "", Style::H2, t.ink);
    let info_mech = kit.text(body, "", Style::Body, t.accent_text);
    let info_net = kit.text(body, "", Style::Num, t.time);
    // copy the session code / its invitation link (shown only in a session)
    let copy_row = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(4), display: Display::None, ..default() });
    kit.commands.entity(copy_row).insert(CopyRow);
    let b = kit.button(copy_row, "ui-hud-copy-code", false);
    kit.commands.entity(b).insert(CopyBtn::Code);
    let b = kit.button(copy_row, "ui-hud-copy-link", false);
    kit.commands.entity(b).insert(CopyBtn::Link);
    let row = kit.node(body, Node { column_gap: px(10), align_items: AlignItems::Baseline, ..default() });
    let info_time = kit.text(row, "", Style::NumBig, t.time);
    kit.commands.entity(info_time).insert((super::super::kit::gfx::StreamingText::default(), Node { flex_shrink: 0.0, ..default() }));
    let info_state = kit.text(row, "", Style::Small, t.ink_2);
    kit.commands.entity(info_state).insert((Node { min_width: px(0), flex_grow: 1.0, flex_basis: px(0), ..default() }, TextLayout::default()));
    // party
    let (_, party_body, _) = hud_panel(&mut kit, &s, "party", "ui-hud-party", Anchor::TopLeft(14.0, 12.0), 300.0);
    kit.commands.entity(party_body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(4)), row_gap: px(1), ..default() });
    // enmity
    let (_, enmity_body, _) = hud_panel(&mut kit, &s, "enmity", "ui-hud-enmity", Anchor::TopRight(14.0, 146.0), 260.0);
    // the enmity list can hold many rows (chakrams that cast): it keeps to its slot, the timeline sits below it
    kit.commands.entity(enmity_body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(8)), row_gap: px(4), max_height: px(268), overflow: Overflow::clip_y(), ..default() });
    kit.label(enmity_body, "ui-hud-no-hostile", false, Style::Small, t.ink_3);
    // target bar (top centre) and focus target (left)
    let (troot, tbody, _) = hud_panel(&mut kit, &s, "target", "ui-hud-target", Anchor::TopCenter(0.0, 10.0), 460.0);
    let target = frame(&mut kit, tbody, true, StripOwner::Target);
    kit.commands.entity(troot).insert(Visibility::Hidden);
    let target = Frame { root: troot, ..target };
    let (froot, fbody, _) = hud_panel(&mut kit, &s, "focus", "ui-hud-focus", Anchor::TopLeft(14.0, 360.0), 250.0);
    let focus = frame(&mut kit, fbody, false, StripOwner::Focus);
    kit.commands.entity(froot).insert(Visibility::Hidden);
    let focus = Frame { root: froot, ..focus };
    // action bar (bottom centre, above the timeline strip and the hint bar)
    let actions = kit
        .commands
        .spawn((
            Node { position_type: PositionType::Absolute, bottom: px(150), left: px(0), right: px(0), justify_content: JustifyContent::Center, column_gap: px(10), ..default() },
            GlobalZIndex(100),
            HudPanel { id: "actions" },
        ))
        .id();
    // cactbot-style timeline
    let (timeline_root, timeline_body, _) = hud_panel(&mut kit, &s, "timeline", "ui-hud-timeline", Anchor::TopRight(14.0, 428.0), 260.0);
    let tank = super::tank::build(&mut kit);
    kit.commands.insert_resource(HudRefs {
        tank,
        game_panels: false,
        info_phase,
        info_mech,
        info_net,
        info_time,
        info_state,
        party_body,
        enmity_body,
        target,
        focus,
        actions,
        timeline_root,
        timeline_body,
    });
}

#[allow(clippy::too_many_arguments)]
pub fn info(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    kit: Kit,
    refs: Option<Res<HudRefs>>,
    mut memo: ResMut<Memo>,
    mut texts: Query<&mut Text>,
    mut last: Local<Option<(Option<String>, Option<String>, String, Option<(bool, u16, u16)>, Option<Slot>)>>,
    skin: Option<Res<crate::game::skinshare::SkinStatus>>,
    (mut acts, copy_btns, mut copy_nodes, mut labels, time, mut flash): (
        MessageReader<Activate>,
        Query<(Entity, &CopyBtn, &ControlLabel)>,
        CopyNodes,
        Query<&mut I18n>,
        Res<Time<Real>>,
        Local<Option<(CopyBtn, f64)>>,
    ),
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let lang = kit.tr.lang.clone();
    let Some(v) = &shown.view else { return };
    // copy buttons: the code, and the invitation link when one exists (the page in the browser; natively only a
    // session on a named relay, whose site serves the page)
    let link = shown.net.as_ref().and_then(crate::game::net::invite_link);
    let now = time.elapsed_secs_f64();
    for a in acts.read() {
        let (Ok((_, kind, _)), Some(n)) = (copy_btns.get(a.0), &shown.net) else { continue };
        let text = match kind {
            CopyBtn::Code => Some(n.code.clone()),
            CopyBtn::Link => link.clone(),
        };
        if let Some(text) = text {
            if super::super::kit::field::set_clipboard_text(&text) {
                *flash = Some((*kind, now + COPIED_S));
                info!("XIVSIM_INPUT copied {}", if *kind == CopyBtn::Code { "code" } else { "link" });
            }
        }
    }
    for (e, kind, label) in &copy_btns {
        let copied = flash.is_some_and(|(k, until)| k == *kind && now < until);
        let key = match (kind, copied) {
            (CopyBtn::Code, false) => "ui-hud-copy-code",
            (CopyBtn::Link, false) => "ui-hud-copy-link",
            (_, true) => "ui-hud-copied",
        };
        if let Ok(mut l) = labels.get_mut(label.0) {
            if l.key != key {
                l.key = key.to_string();
            }
        }
        let _ = e;
    }
    let in_session = shown.net.as_ref().is_some_and(|n| n.reconnecting == 0);
    copy_visibility(&mut copy_nodes, in_session, link.is_some());
    let tsec = v.phase_tick as f64 / 60.0;
    set_text(&mut texts, r.info_time, &memo.num(&kit.tr, "ui-hud-time", "t", tsec, 1));
    // the session code stays visible for the whole session (the others join with it)
    let net = match &shown.net {
        Some(n) if n.reconnecting > 0 => kit.tr.ta("ui-hud-reconnecting", vec![("n", TextArg::Int(n.reconnecting as i64))]),
        Some(n) => kit.tr.ta("ui-hud-session", vec![("code", TextArg::Raw(n.code.clone())), ("n", TextArg::Int(shown.peers as i64))]),
        None => String::new(),
    };
    let mut net = net;
    if let Some(skin) = &skin {
        use crate::game::skinshare::LineEnd;
        for l in skin.lines.iter() {
            let mb = |b: u64| TextArg::Raw(format!("{:.1}", b as f64 / 1_048_576.0));
            let who = || ("who", TextArg::Raw(l.who.clone()));
            let (key, args) = match (l.end.clone(), l.searching) {
                // the look could not be received: the role's character is shown instead (nothing said for the local upload, the session says it)
                (LineEnd::Failed, _) if !l.upload => ("ui-skin-down-failed", vec![who()]),
                (LineEnd::Running, Some((done, total))) if !l.upload => ("ui-skin-down-search", vec![who(), ("done", TextArg::Int(done as i64)), ("total", TextArg::Int(total as i64))]),
                (LineEnd::Running, None) if !l.upload && l.waiting > 0 => ("ui-skin-down-wait", vec![who(), ("n", TextArg::Int(l.waiting as i64))]),
                (LineEnd::Running, None) if l.files_total > 0 => {
                    let mut args = vec![("done", TextArg::Int(l.files_done as i64)), ("total", TextArg::Int(l.files_total as i64)), ("mb", mb(l.bytes_done)), ("total_mb", mb(l.bytes_total))];
                    if l.upload {
                        ("ui-skin-up", args)
                    } else {
                        args.push(who());
                        args.push(("home", TextArg::Int(l.at_home as i64)));
                        ("ui-skin-down", args)
                    }
                }
                _ => continue,
            };
            net.push('\n');
            net.push_str(&kit.tr.ta(key, args));
        }
        // the type each player announced (the host sees them all: every player does)
        if !skin.kinds.is_empty() {
            use xivsim_skinshare::AppearanceKind as K;
            let one = |n: &str, k: &K| {
                let (key, v) = match k {
                    K::Game26 => ("ui-skin-kind-game", 0),
                    K::Game80 => ("ui-skin-kind-game80", 0),
                    K::ConvertedSkin { format } => ("ui-skin-kind-skin", *format as i64),
                    K::Unknown(c) => ("ui-skin-kind-unknown", *c as i64),
                };
                format!("{n} ({})", kit.tr.ta(key, vec![("v", TextArg::Int(v))]))
            };
            let list = skin.kinds.iter().map(|(n, k)| one(n, k)).collect::<Vec<_>>().join(", ");
            net.push('\n');
            net.push_str(&kit.tr.ta("ui-skin-kinds", vec![("list", TextArg::Raw(list))]));
        }
        if skin.local_only.is_some() {
            net.push('\n');
            net.push_str(&kit.tr.ta("ui-skin-local", vec![]));
        }
        for f in skin.flags.iter().rev().take(2) {
            net.push('\n');
            net.push_str(&kit.tr.ta("ui-skin-flag", vec![("who", TextArg::Raw(f.reporter.clone())), ("player", TextArg::Raw(f.player.clone())), ("reason", TextArg::Raw(format!("{:?}", f.reason)))]));
        }
    }
    set_text(&mut texts, r.info_net, &net);
    let (pk, mk) = phase_label_keys(&st, &shown);
    let key = Some((pk.clone(), mk.clone(), lang.clone(), shown.time.as_ref().map(|t| (t.paused, t.speed_num, t.speed_den)), shown.seat));
    if *last == key {
        return;
    }
    *last = key;
    let phase = pk.map(|k| memo.pack(&st, &lang, &k)).unwrap_or_default();
    let mech = mk.map(|k| memo.pack(&st, &lang, &k)).unwrap_or_default();
    set_text(&mut texts, r.info_phase, &phase);
    set_text(&mut texts, r.info_mech, &mech);
    let mut state = Vec::new();
    if let Some(ts) = &shown.time {
        if ts.paused {
            state.push(kit.tr.t("ui-hud-paused"));
        }
        if (ts.speed_num, ts.speed_den) != (1, 1) {
            state.push(kit.tr.ta("ui-hud-speed", vec![("num", TextArg::Int(ts.speed_num as i64)), ("den", TextArg::Int(ts.speed_den as i64))]));
        }
    }
    state.push(match shown.seat {
        Some(seat) => kit.tr.ta("ui-hud-seat", vec![("role", TextArg::Raw(role_short(&st, &lang, seat)))]),
        None => kit.tr.t("ui-hud-spectating"),
    });
    set_text(&mut texts, r.info_state, &state.join(" \u{00B7} "));
}

/// Job icon of a seat in its role frame, or the role tag when the icon is not in the pack (or `sigil`: the tag always,
/// the party list's cartouche).
fn job_badge(kit: &mut Kit, icons: &mut Icons, st: &Static, lang: &str, parent: Entity, slot: Slot, size: f32, sigil: bool) {
    let b = kit.plate(Some(parent), role_look(slot), cut::CHIP, Node { width: px(size + 8.0), height: px(size), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() });
    let icon = if sigil { None } else { seat_job(st, slot).and_then(|j| icons.job(j)) };
    match icon {
        Some(img) => {
            kit.commands.spawn((ImageNode::new(img), Node { width: px(size - 2.0), height: px(size - 2.0), ..default() }, ChildOf(b)));
        }
        None => {
            let ink = kit.theme.role_ink;
            kit.text(b, role_short(st, lang, slot), Style::Tiny, ink);
        }
    }
}

/// The roster (nickname) and the combat snapshot (bot / human) can arrive
/// on successive ticks. Both affect player_label. Store the two separately,
/// including which row belongs to this client even when it is also targeted.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PartyMember {
    human: bool,
    sign: Option<(super::nameplates::PartySign, bool)>,
    alive: bool,
    immortal: bool,
    saved: u32,
    job: Option<u32>,
    has_icon: bool,
}

#[derive(Default, PartialEq, Eq)]
struct PartyDisplay {
    by_slot: [Option<PartyMember>; 8],
    own: Option<Slot>,
    target: Option<Slot>,
    follow: Option<Slot>,
}

#[derive(Default)]
pub(super) struct PartyCache {
    display: Option<PartyDisplay>,
    names: [Option<String>; 8],
    lang: String,
}

impl PartyCache {
    fn update(&mut self, display: PartyDisplay, names: &[Option<String>; 8], lang: &str) -> bool {
        if self.display.as_ref() == Some(&display) && &self.names == names && self.lang == lang {
            return false;
        }
        self.display = Some(display);
        self.names.clone_from(names);
        lang.clone_into(&mut self.lang);
        true
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn party(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    local: Option<Res<super::LocalPartySigns>>,
    mut kit: Kit,
    refs: Option<Res<HudRefs>>,
    mut icons: ResMut<Icons>,
    mut acts: MessageReader<Activate>,
    rows: Query<&PartyRowOf>,
    grips: Query<&PartyGrip>,
    pointer: Res<Pointer>,
    mut t: ResMut<Targeting>,
    mut rig: ResMut<crate::game::control::Rig>,
    s: Res<UiSettings>,
    mut cache: Local<PartyCache>,
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let Some(v) = &shown.view else { return };
    if r.game_panels {
        cache.display = None;
        acts.clear();
        return;
    }
    for a in acts.read() {
        if let Ok(row) = rows.get(a.0) {
            t.select_party_member(row.0, shown.seat, &mut rig);
            info!("XIVSIM_INPUT party click {}", row.0.key());
        }
    }
    if pointer.pressed.is_some_and(|entity| grips.contains(entity)) {
        // Keep the dragged grip alive even if the combat snapshot changes.
        return;
    }
    // Key by slot, not by row order. A drag reorders the rows in place,
    // and despawning the current grip would interrupt it.
    let mut display = PartyDisplay {
        own: shown.seat,
        follow: rig.follow,
        target: match t.target { Some(EntityRef::Player(slot)) => Some(slot), _ => None },
        ..default()
    };
    for p in &v.players {
        let job = seat_job(&st, p.slot);
        display.by_slot[p.slot.index()] = Some(PartyMember {
            sign: super::nameplates::party_sign(p.slot, local.as_deref()).map(|s| (s, icons.ui_icon(s.icon).is_some())),
            human: p.pilot != xivsim_sim_core::Pilot::Bot,
            alive: p.alive,
            immortal: p.immortal,
            saved: p.prevented_deaths,
            job,
            has_icon: job.is_some_and(|j| icons.job(j).is_some()),
        });
    }
    if !cache.update(display, &shown.seat_nicks, &kit.tr.lang) && !r.is_added() {
        return;
    }
    let lang = kit.tr.lang.clone();
    let th = kit.theme.clone();
    kit.commands.entity(r.party_body).despawn_children();
    for slot in s.party_slots(shown.seat) {
        let Some(p) = v.players.iter().find(|p| p.slot == slot) else { continue };
        let alive = p.alive;
        let row = kit.row(r.party_body, 0);
        kit.commands.entity(row).insert((PartyRowOf(slot), Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: px(6), padding: UiRect::axes(px(4), px(2)), min_height: px(30), ..default() }));
        if shown.seat == Some(slot) {
            kit.commands.entity(row).insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_right(vec![ColorStop::auto(th.row_me), ColorStop::auto(Color::NONE)]))]));
        }
        // the seat the camera follows: tinted row and a frame on the left (the target's frame, gold, wins)
        if rig.follow == Some(slot) {
            if shown.seat != Some(slot) {
                kit.commands.entity(row).insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_right(vec![ColorStop::auto(th.row_follow), ColorStop::auto(Color::NONE)]))]));
            }
            kit.commands.entity(row).insert((BorderColor::all(th.info), Node { border: UiRect::left(px(2)), flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: px(6), padding: UiRect::axes(px(4), px(2)), min_height: px(30), ..default() }));
        }
        if t.target == Some(EntityRef::Player(slot)) {
            kit.commands.entity(row).insert((BorderColor::all(th.accent), Node { border: UiRect::left(px(2)), flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: px(6), padding: UiRect::axes(px(4), px(2)), min_height: px(30), ..default() }));
        }
        // grip: the only draggable part of the row (a Draggable node never counts as a click), drag to reorder
        let grip = kit.node(row, Node { flex_direction: FlexDirection::Column, justify_content: JustifyContent::Center, row_gap: px(2), width: px(10), height: px(26), padding: UiRect::axes(px(2), px(0)), ..default() });
        let grip_visibility = if s.party_self_first && shown.seat == Some(slot) { Visibility::Hidden } else { Visibility::Inherited };
        kit.commands.entity(grip).insert((Hit, Draggable, PartyGrip(slot), grip_visibility, Tooltip(kit.tr.t("ui-hud-party-drag-tip"))));
        for _ in 0..3 {
            let bar = kit.node(grip, Node { height: px(2), ..default() });
            kit.commands.entity(bar).insert(BackgroundColor(th.ink_3));
        }
        if let Some((sign, _)) = cache.display.as_ref().and_then(|d| d.by_slot[slot.index()]?.sign) {
            super::nameplates::draw_sign(&mut kit, &mut icons, row, sign, 24.);
        }
        job_badge(&mut kit, &mut icons, &st, &lang, row, slot, 22.0, true);
        let names = kit.node(row, Node { flex_direction: FlexDirection::Column, row_gap: px(2), min_width: px(118), ..default() });
        let ink = if alive { th.ink } else { th.ink_3 };
        // the same label as the ffxiv list (nickname, or "[bot] class"); "you" marks this window's own seat
        let mut who = super::nameplates::player_label(&st, &shown, &kit.tr, p);
        if shown.seat == Some(slot) {
            who = format!("{who} ({})", kit.tr.t("ui-hud-you"));
        }
        let head = kit.node(names, Node { column_gap: px(6), align_items: AlignItems::Baseline, ..default() });
        kit.text(head, who, Style::Body, ink);
        if p.immortal {
            // training seat: discreet tag, with the deaths it has absorbed so far
            let tag = if p.prevented_deaths > 0 {
                kit.tr.ta("ui-hud-immortal-saved", vec![("n", TextArg::Int(p.prevented_deaths as i64))])
            } else {
                kit.tr.t("ui-hud-immortal")
            };
            kit.text(head, tag, Style::Tiny, th.info);
        }
        // HP bar: the client view carries no HP for a player (every seat is at full health until it dies), so the bar is
        // full while alive and empty on the KO mark
        let (_, hp) = kit.bar(names, false, 6.0);
        kit.commands.entity(hp).insert((BarFill(if alive { 1.0 } else { 0.0 }), BackgroundColor(th.ok)));
        if !alive {
            kit.label(row, "ui-hud-dead", true, Style::Label, th.fail);
        }
        let strip = kit.node(row, Node { column_gap: px(2), flex_grow: 1.0, flex_wrap: FlexWrap::Wrap, ..default() });
        kit.commands.entity(strip).insert(Strip { owner: StripOwner::Player(slot), sig: vec![(u32::MAX, 0, 0)], big: false });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn enmity(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    refs: Option<Res<HudRefs>>,
    mut acts: MessageReader<Activate>,
    rows: Query<&EnmityEntry>,
    mut t: ResMut<Targeting>,
    mut texts: Query<&mut Text>,
    mut fills: Query<&mut BarFill>,
    mut nodes: Query<&mut Node>,
    mut memo: ResMut<Memo>,
    mut sig: Local<Option<Vec<(NpcId, Option<Slot>, bool, bool, String)>>>,
    mut live: Local<Vec<(NpcId, Entity, Entity, Entity, Entity, Entity, Entity)>>,
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let Some(v) = &shown.view else { return };
    if r.game_panels {
        if sig.is_some() {
            *sig = None;
            live.clear();
        }
        acts.clear();
        return;
    }
    for a in acts.read() {
        if let Ok(row) = rows.get(a.0) {
            // only what can be targeted: a chakram is listed for its cast, not selectable
            if v.npcs.iter().any(|n| n.id == row.0 && n.targetable) {
                t.target = Some(EntityRef::Npc(row.0));
            }
        }
    }
    let lang = kit.tr.lang.clone();
    // the shared model (`enmity_rows`): same entities, same order as every theme
    let list = super::enmity_rows(&st, &lang, v, &mut memo, t.target);
    let want: Vec<_> = list.iter().map(|n| (n.id, n.aggro, n.hp_pct.is_some(), n.targeted, format!("{lang}|{}|{}", n.targetable, n.name))).collect();
    if r.is_added() || sig.as_ref() != Some(&want) {
        *sig = Some(want);
        live.clear();
        let th = kit.theme.clone();
        kit.commands.entity(r.enmity_body).despawn_children();
        if list.is_empty() {
            kit.label(r.enmity_body, "ui-hud-no-hostile", false, Style::Small, th.ink_3);
        }
        for n in &list {
            let row = kit.row(r.enmity_body, 0);
            kit.commands.entity(row).insert((EnmityEntry(n.id), Node { flex_direction: FlexDirection::Column, padding: UiRect::axes(px(4), px(3)), row_gap: px(2), ..default() }));
            if n.targeted {
                kit.commands.entity(row).insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_right(vec![ColorStop::auto(th.row_me), ColorStop::auto(Color::NONE)]))]));
            }
            let l1 = kit.node(row, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() });
            let name = kit.text(l1, n.name.clone(), Style::Body, if n.targetable { th.ink } else { th.ink_2 });
            kit.commands.entity(name).insert(Node { flex_grow: 1.0, ..default() });
            if !n.targetable {
                kit.label(l1, "ui-hud-untargetable", true, Style::Tiny, th.ink_3);
            }
            if let Some(holder) = n.aggro {
                let c = kit.chip(l1, &role_short(&st, &lang, holder), role_look(holder));
                kit.commands.entity(c).insert(Tooltip(kit.tr.t("ui-hud-aggro-tip")));
            }
            let cast_row = kit.node(row, Node { column_gap: px(6), align_items: AlignItems::Center, display: Display::None, ..default() });
            let bw = kit.node(cast_row, Node { width: px(90), ..default() });
            let (_, fill) = kit.bar(bw, true, 6.0);
            let cname = kit.text(cast_row, "", Style::Small, th.ink);
            kit.commands.entity(cname).insert(Node { flex_grow: 1.0, overflow: Overflow::clip(), ..default() });
            let cleft = kit.text(cast_row, "", Style::Num, th.time);
            let (hp_fill, hp_text) = if n.hp_pct.is_some() {
                let hr = kit.node(row, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() });
                let (_, f) = kit.bar(hr, false, 4.0);
                kit.commands.entity(f).insert(BackgroundColor(th.ok));
                let tx = kit.text(hr, "", Style::Num, th.ink_2);
                (f, tx)
            } else {
                (Entity::PLACEHOLDER, Entity::PLACEHOLDER)
            };
            live.push((n.id, cast_row, fill, cname, cleft, hp_fill, hp_text));
        }
    }
    // values
    for (id, cast_row, fill, cname, cleft, hp_fill, hp_text) in live.iter() {
        let Some(n) = v.npcs.iter().find(|n| n.id == *id) else { continue };
        let cast = cast_listed(v, n);
        if let Ok(mut node) = nodes.get_mut(*cast_row) {
            let d = if cast.is_some() { Display::Flex } else { Display::None };
            if node.display != d {
                node.display = d;
            }
        }
        if let Some((aid, done, total)) = cast {
            set_text(&mut texts, *cname, &memo.game(&st, &lang, GameSheet::Action, aid));
            set_text(&mut texts, *cleft, &memo.num(&kit.tr, "ui-hud-cast-left", "left", total - done, 1));
            if let Ok(mut f) = fills.get_mut(*fill) {
                let k = (done / total) as f32;
                if (f.0 - k).abs() > 0.001 {
                    f.0 = k;
                }
            }
        }
        if let Some(h) = &n.hp {
            if let Ok(mut f) = fills.get_mut(*hp_fill) {
                let k = (h.pct / 100.0) as f32;
                if (f.0 - k).abs() > 0.001 {
                    f.0 = k;
                }
            }
            set_text(&mut texts, *hp_text, &memo.num(&kit.tr, "ui-hud-hp", "pct", h.pct, 0));
        }
    }
}

/// Target bar and focus target.
#[allow(clippy::too_many_arguments)]
pub fn target_bars(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    refs: Option<Res<HudRefs>>,
    t: Res<Targeting>,
    mut icons: ResMut<Icons>,
    mut texts: Query<&mut Text>,
    mut fills: Query<&mut BarFill>,
    mut nodes: Query<&mut Node>,
    mut vis: Query<&mut Visibility>,
    mut memo: ResMut<Memo>,
    mut sig: Local<[Option<(EntityRef, Option<Slot>, bool, String)>; 2]>,
    mut names: Local<[Option<EntityRef>; 2]>,
) {
    if kit.tr.is_changed() {
        *names = [None, None];
    }
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let Some(v) = &shown.view else { return };
    let lang = kit.tr.lang.clone();
    if r.is_added() {
        *names = [None, None];
        *sig = [None, None];
    }
    for (i, (f, who)) in [(r.target, t.target), (r.focus, t.focus)].into_iter().enumerate() {
        if i == 0 && r.game_panels {
            continue;
        }
        if let Ok(mut vv) = vis.get_mut(f.root) {
            let want = if who.is_some() { Visibility::Inherited } else { Visibility::Hidden };
            if *vv != want {
                *vv = want;
            }
        }
        let Some(e) = who else {
            sig[i] = None;
            names[i] = None;
            continue;
        };
        // structure: icon / aggro chip
        let aggro = find_npc(v, e).and_then(|n| n.aggro);
        let icon_ok = match e {
            EntityRef::Player(s) => seat_job(&st, s).is_some_and(|j| icons.job(j).is_some()),
            _ => false,
        };
        // the job is part of the signature: a seat that changes its weapon changes its icon
        let job = match e {
            EntityRef::Player(s) => seat_job(&st, s),
            _ => None,
        };
        let want = Some((e, aggro, icon_ok, format!("{lang}|{job:?}")));
        if sig[i] != want {
            sig[i] = want;
            kit.commands.entity(f.icon).despawn_children();
            kit.commands.entity(f.aggro).despawn_children();
            let th = kit.theme.clone();
            match e {
                EntityRef::Player(s) => {
                    job_badge(&mut kit, &mut icons, &st, &lang, f.icon, s, if i == 0 { 26.0 } else { 18.0 }, false);
                }
                EntityRef::Npc(_) => {
                    kit.text(f.icon, "\u{25C6}", Style::Body, th.fail);
                }
            }
            if let Some(h) = aggro {
                let l = kit.label(f.aggro, "ui-hud-aggro", true, Style::Label, th.ink_2);
                let _ = l;
                kit.chip(f.aggro, &role_short(&st, &lang, h), role_look(h));
            }
        }
        // values (names only when the frame's entity changed: `want` above)
        if names[i] != Some(e) {
            names[i] = Some(e);
            let (name, sub) = match e {
                EntityRef::Player(s) => (
                    v.players.iter().find(|p| p.slot == s).map(|p| super::nameplates::player_label(&st, &shown, &kit.tr, p)).unwrap_or_else(|| role_short(&st, &lang, s)),
                    role_short(&st, &lang, s),
                ),
                EntityRef::Npc(_) => (find_npc(v, e).map(|n| npc_name(&st, &lang, n)).unwrap_or_default(), String::new()),
            };
            set_text(&mut texts, f.name, &name);
            set_text(&mut texts, f.sub, &sub);
        }
        let cast = find_npc(v, e).and_then(|n| cast_of(v, n));
        if let Ok(mut node) = nodes.get_mut(f.cast_row) {
            let d = if cast.is_some() { Display::Flex } else { Display::None };
            if node.display != d {
                node.display = d;
            }
        }
        if let Some((aid, done, total)) = cast {
            set_text(&mut texts, f.cast_name, &memo.game(&st, &lang, GameSheet::Action, aid));
            set_text(&mut texts, f.cast_left, &memo.num(&kit.tr, "ui-hud-cast-left", "left", total - done, 1));
            if let Ok(mut b) = fills.get_mut(f.cast_fill) {
                let k = (done / total) as f32;
                if (b.0 - k).abs() > 0.001 {
                    b.0 = k;
                }
            }
        }
        let hp = find_npc(v, e).and_then(|n| n.hp.as_ref());
        if let Ok(mut node) = nodes.get_mut(f.hp_row) {
            let d = if hp.is_some() { Display::Flex } else { Display::None };
            if node.display != d {
                node.display = d;
            }
        }
        if let Some(h) = hp {
            if let Ok(mut b) = fills.get_mut(f.hp_fill) {
                let k = (h.pct / 100.0) as f32;
                if (b.0 - k).abs() > 0.001 {
                    b.0 = k;
                }
            }
            set_text(&mut texts, f.hp_text, &memo.num(&kit.tr, "ui-hud-hp-expected", "pct", h.pct, 0));
        }
    }
}

/// Status strips (party rows, target, focus): icons from the pack with the remaining time under them, as in the game;
/// a text tag when the icon is not in the pack.
#[allow(clippy::too_many_arguments)]
pub fn statuses(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    t: Res<Targeting>,
    mut icons: ResMut<Icons>,
    refs: Option<Res<HudRefs>>,
    mut strips: Query<(Entity, &mut Strip)>,
    timers: Query<(Entity, &StripTimer, &ChildOf)>,
    mut texts: Query<&mut Text>,
    parents: Query<&ChildOf>,
) {
    let _cost = super::super::kit::Cost::start();
    let Some(st) = st else { return };
    let Some(v) = &shown.view else { return };
    let lang = kit.tr.lang.clone();
    let focus_only = refs.is_some_and(|r| r.game_panels);
    if focus_only && t.focus.is_none() {
        return;
    }
    let list_of = |owner: StripOwner| -> Vec<xivsim_sim_core::Status> {
        let e = match owner {
            StripOwner::Player(s) => Some(EntityRef::Player(s)),
            StripOwner::Target => t.target,
            StripOwner::Focus => t.focus,
        };
        match e {
            Some(EntityRef::Player(s)) => v.players.iter().find(|p| p.slot == s).map(|p| p.statuses.clone()).unwrap_or_default(),
            Some(EntityRef::Npc(id)) => v.npcs.iter().find(|n| n.id == id).map(|n| n.statuses.clone()).unwrap_or_default(),
            None => Vec::new(),
        }
    };
    let mut lists: Vec<(Entity, Vec<xivsim_sim_core::Status>)> = Vec::new();
    for (e, mut strip) in &mut strips {
        if focus_only && !matches!(strip.owner, StripOwner::Focus) {
            continue;
        }
        // statuses the game's table gives no icon are invisible in the game: not listed (the sim keeps them)
        let mut l = list_of(strip.owner);
        l.retain(|s| s.sid == 0 || icons.lists_status(s.sid));
        let want: Vec<_> = l.iter().map(|s| {
            let level = if s.sid == 0 { 0 } else { icons.status(s.sid, s.stacks).map_or(0, |(level, _)| level) };
            (s.sid, s.variant, level)
        }).collect();
        if strip.sig != want {
            strip.sig = want;
            let big = strip.big;
            kit.commands.entity(e).despawn_children();
            let th = kit.theme.clone();
            for (i, s) in l.iter().enumerate() {
                let cell = kit.node(e, Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() });
                let name = if s.sid > 0 { game_name(&st, &lang, GameSheet::Status, s.sid) } else { s.name.clone() };
                kit.commands.entity(cell).insert((Tooltip(name.clone()), Hit, Interact::default()));
                let (w, h) = if big { (24.0, 32.0) } else { (18.0, 24.0) };
                match (s.sid > 0).then(|| icons.status(s.sid, s.stacks)).flatten() {
                    Some((_, img)) => {
                        kit.commands.spawn((ImageNode::new(img), Node { width: px(w), height: px(h), ..default() }, ChildOf(cell)));
                    }
                    None => {
                        let tag = kit.plate(Some(cell), Look::Chip, cut::CHIP, Node { height: px(16), padding: UiRect::axes(px(4), px(0)), align_items: AlignItems::Center, ..default() });
                        let short: String = name.chars().take(10).collect();
                        kit.text(tag, short, Style::Tiny, th.ink);
                    }
                }
                let tx = kit.text(cell, "", Style::Tiny, th.ink);
                kit.commands.entity(tx).insert(StripTimer(i, strip.sig[i].2));
            }
        }
        lists.push((e, l));
    }
    // timers: whole seconds as in the game
    for (te, timer, cell) in &timers {
        let Ok(strip) = parents.get(cell.parent()) else { continue };
        let Some((_, l)) = lists.iter().find(|(e, _)| *e == strip.parent()) else { continue };
        let Some(s) = l.get(timer.0) else { continue };
        let txt = if s.duration > 0.0 && s.duration < 3600.0 {
            let left = (s.duration - s.elapsed(v.run_tick) as f64 / 60.0).max(0.0);
            let seconds = left.ceil() as i64;
            if s.stacks > 1 && timer.1 != s.stacks {
                format!("{}× {seconds}", s.stacks)
            } else {
                seconds.to_string()
            }
        } else if s.stacks > 1 {
            format!("x{}", s.stacks)
        } else {
            String::new()
        };
        set_text(&mut texts, te, &txt);
    }
}

/// Action bar of the local seat: its actions (pack `[actions]`), icon or name tag, key glyph, recast. Keys 1.. and
/// pad X / Y send `UseAction`.
#[allow(clippy::too_many_arguments)]
pub fn actions(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    refs: Option<Res<HudRefs>>,
    mut icons: ResMut<Icons>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<&Gamepad>,
    mut acts: MessageReader<Activate>,
    mut slots: Query<(Entity, &mut ActionSlot, Has<Disabled>)>,
    mut sel: Query<&mut Selected>,
    mut texts: Query<&mut Text>,
    mut clocks: Query<&mut BackgroundGradient>,
    mut outbox: ResMut<Outbox>,
    (targeting, mut ground): (Res<Targeting>, ResMut<super::ground::GroundPreview>),
    mut sig: Local<Option<(Option<Slot>, Vec<(u32, bool)>, String)>>,
    binds: Res<Bindings>,
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let Some(v) = &shown.view else { return };
    let seat = shown.seat;
    let list: Vec<_> = super::hotbar(&st, seat).collect();
    let me = seat.and_then(|s| v.players.iter().find(|p| p.slot == s));
    // use: click / Enter on the slot, number keys, pad X (first) / Y (second)
    let mut fire: Vec<u32> = Vec::new();
    for a in acts.read() {
        if let Ok((_, s, false)) = slots.get(a.0) {
            fire.push(s.aid);
        }
    }
    for (i, a) in list.iter().enumerate() {
        if super::limit_break_blocked(a, v, me) {
            continue;
        }
        if Act::slot(i).is_some_and(|k| binds.just_pressed(k, &keys)) {
            fire.push(a.id);
        }
        for pad in &pads {
            let b = [GamepadButton::West, GamepadButton::North].get(i).copied();
            if b.is_some_and(|b| pad.just_pressed(b)) {
                fire.push(a.id);
            }
        }
    }
    if seat.is_some() {
        for id in fire {
            info!("XIVSIM_INPUT action {id}");
            ground.press(&st, &shown, id, targeting.target, &mut outbox);
        }
    }
    // Key and gamepad bindings are shared. The game HUD draws its own slots and recasts.
    if r.game_panels {
        *sig = None;
        return;
    }
    let lang = kit.tr.lang.clone();
    // the keys written on the slots follow the bindings (the bar is rebuilt when they change)
    let slot_keys: Vec<String> = (0..6).map(|i| Act::slot(i).map(|a| binds.text(a, &kit.tr)).unwrap_or_default()).collect();
    let want = Some((seat, list.iter().map(|a| (a.id, icons.action(a.id).is_some())).collect(), format!("{lang}|{}", slot_keys.join("|"))));
    if r.is_added() || *sig != want {
        *sig = want;
        kit.commands.entity(r.actions).despawn_children();
        let th = kit.theme.clone();
        for (i, a) in list.iter().enumerate() {
            let b = kit.plate(Some(r.actions), Look::Action, 10.0, Node { width: px(58), height: px(58), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() });
            let name = action_name(&kit, &st, &lang, &a.key, a.id);
            let lb = lb_label(&kit.tr, a.effect);
            match (lb.as_deref(), icons.action(a.id)) {
                (Some(short), _) => {
                    kit.text(b, short, Style::H2, th.ink);
                }
                (None, Some(img)) => {
                    kit.commands.spawn((ImageNode::new(img), Node { width: px(44), height: px(44), ..default() }, ChildOf(b)));
                }
                (None, None) => {
                    // no game icon in the pack: the short tag of the action in the kit's own type
                    let k = format!("ui-action-short-{}", a.key.replace('_', "-"));
                    let short = kit.tr.t(&k);
                    let short = if short == k { name.chars().take(4).collect() } else { short };
                    kit.commands.spawn((super::super::kit::text::para(short, Style::H2, th.ink_2), Node { max_width: px(50), ..default() }, TextLayout::justify(Justify::Center), ChildOf(b)));
                }
            }
            let blocked = super::limit_break_blocked(a, v, me);
            let sweep = if blocked { 1.0 } else { 0.0 };
            let clock = kit.commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), ..default() }, clock_gradient(th.scrim, sweep), ChildOf(b))).id();
            let recast = kit.text(b, "", Style::NumBig, th.ink);
            kit.commands.entity(recast).insert(Node { position_type: PositionType::Absolute, ..default() });
            let key = kit.node(b, Node { position_type: PositionType::Absolute, top: px(-8), left: px(-6), ..default() });
            let key_text = slot_keys.get(i).cloned().unwrap_or_default();
            kit.glyph(key, &key_text);
            let tooltip_name = if name.contains('#') { lb.as_deref().unwrap_or(&name) } else { &name };
            kit.commands.entity(b).insert((
                Hit,
                Focusable::default(),
                Interact::default(),
                Selected(false),
                super::super::kit::widgets::LookSet { normal: Look::Action, hover: Look::ActionHover, down: Look::ActionHover, on: Look::ActionCooling },
                Tooltip(format!("{tooltip_name} [{key_text}]")),
                ActionSlot { key: a.key.clone(), aid: a.id, recast, clock, total: a.recast, q: (sweep * CLOCK_STEPS) as i32 },
                UiBlock,
            ));
            if blocked {
                kit.commands.entity(b).insert(Disabled);
            }
        }
    }
    // recasts
    let alive = me.is_some_and(|p| p.alive);
    let scrim = kit.theme.scrim;
    for (e, mut s, disabled) in &mut slots {
        let blocked = list.iter().find(|a| a.id == s.aid).is_some_and(|a| super::limit_break_blocked(a, v, me));
        if blocked != disabled {
            if blocked {
                kit.commands.entity(e).try_insert(Disabled);
            } else {
                kit.commands.entity(e).try_remove::<Disabled>();
            }
        }
        let left = me.filter(|_| !blocked).and_then(|p| p.recasts.get(&s.key)).map(|t| (*t as f64 - v.run_tick as f64) / 60.0).filter(|l| *l > 0.0);
        let txt = left.map(|l| format!("{}", l.ceil() as i64)).unwrap_or_default();
        set_text(&mut texts, s.recast, &txt);
        if let Ok(mut q) = sel.get_mut(e) {
            if q.0 != left.is_some() {
                q.0 = left.is_some();
            }
        }
        // clock sweep: the dark part is what is left of the recast; a dead player's actions are all dark
        let frac = match left {
            _ if !alive || blocked => 1.0,
            Some(l) => (l / s.total.max(0.1)).clamp(0.0, 1.0) as f32,
            None => 0.0,
        };
        let q = (frac * CLOCK_STEPS).ceil() as i32;
        if q != s.q {
            s.q = q;
            if let Ok(mut g) = clocks.get_mut(s.clock) {
                *g = clock_gradient(scrim, q as f32 / CLOCK_STEPS);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn party_follows_seat_changes_even_when_the_nickname_arrives_first() {
        let mut cache = PartyCache::default();
        let mut names = Default::default();
        let slot = Slot::ALL[0];
        let display = |human, own| {
            let mut d = PartyDisplay { target: Some(slot), own, ..default() };
            d.by_slot[slot.index()] = Some(PartyMember {
                human, sign: None, alive: true, immortal: false, saved: 0, job: Some(21), has_icon: true,
            });
            d
        };
        assert!(cache.update(display(false, None), &names, "fr"));
        names[0] = Some("Guest".into());
        assert!(cache.update(display(false, None), &names, "fr"));
        assert!(cache.update(display(true, None), &names, "fr"));
        assert!(!cache.update(display(true, None), &names, "fr"));
        assert!(cache.update(display(true, Some(slot)), &names, "fr"));
        names[0] = None;
        assert!(cache.update(display(true, None), &names, "fr"));
        assert!(cache.update(display(false, None), &names, "fr"));
        assert!(cache.update(display(false, None), &names, "de"));
    }

    #[test]
    fn custom_party_order_keeps_each_seat_once() {
        let mut s = UiSettings::default();
        let a = Slot::ALL;
        s.party_order = [a[2].key(), "absent", a[0].key(), a[2].key(), a[3].key()].map(str::to_string).to_vec();
        assert_eq!(s.party_slots(None), [a[2], a[0], a[3], a[1], a[4], a[5], a[6], a[7]]);
        s.party_self_first = true;
        assert_eq!(s.party_slots(Some(a[3])), [a[3], a[2], a[0], a[1], a[4], a[5], a[6], a[7]]);
    }

    /// The copy row's visibility must never touch another node: the layout mode's frame and overlays stay out of layout.
    #[test]
    fn copy_visibility_leaves_other_nodes_alone() {
        let mut world = World::new();
        let hidden = || Node { display: Display::None, ..default() };
        let frame = world.spawn(hidden()).id();
        let overlay = world.spawn(hidden()).id();
        let row = world.spawn((hidden(), CopyRow)).id();
        let code = world.spawn((hidden(), CopyBtn::Code)).id();
        let link = world.spawn((hidden(), CopyBtn::Link)).id();
        for _ in 0..3 {
            world.run_system_once(|mut q: CopyNodes| copy_visibility(&mut q, true, false)).unwrap();
        }
        let d = |w: &World, e: Entity| w.get::<Node>(e).unwrap().display;
        assert_eq!(d(&world, frame), Display::None);
        assert_eq!(d(&world, overlay), Display::None);
        assert_eq!(d(&world, row), Display::Flex);
        assert_eq!(d(&world, code), Display::Flex);
        assert_eq!(d(&world, link), Display::None);
        world.run_system_once(|mut q: CopyNodes| copy_visibility(&mut q, false, true)).unwrap();
        assert_eq!(d(&world, row), Display::None);
        assert_eq!(d(&world, frame), Display::None);
    }
}
