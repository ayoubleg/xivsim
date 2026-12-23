//! Nameplates drawn by the interface (screen-space UI anchored above each entity's head, from the client view):
//! party members get their job icon in a role-coloured frame and their role tag, hostile entities their name (in the
//! game's enemy tint), the current target a gold frame. The debug tags of `game::scene` are separate (F3) and untouched.

use bevy::prelude::*;
use xivsim_sim_core::{EntityRef, GameSheet, Pilot, Slot, TextArg};

use super::super::icons::Icons;
use super::super::settings::UiSettings;
use super::super::kit::plate::{role_look, Look};
use super::super::kit::text::Style;
use super::super::kit::widgets::cut;
use super::super::kit::input::rect_of;
use super::super::kit::{Kit, Tr};
use super::targeting::{fight_camera, screen_points};
use super::{find_npc, game_name, npc_label, npc_name_with_hints, role_short, seat_job, Targeting};
use crate::game::{Shown, Static};

/// Text beside a player's cartouche: the nickname of a human seat (session roster), else the game's name of the seat's
/// class in the interface language (`ClassJob` of the collected game locales); when the locales lack that class
/// (the collected files stop before Viper / Pictomancer), the seat's sigil.
/// First letter in capitals (the collected locales keep the game's column 0, lower case; scripts without case are
/// left as they are).
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Keep a label near its actor. Each collision moves the label just above the
/// intersecting rectangle, never through a panel or past the top of the screen.
/// Bounds are in UI units, so changing the UI scale preserves the spacing.
fn separated_y(origin: Vec2, size: Vec2, occupied: &[(Vec2, Vec2)]) -> Option<f32> {
    let mut y = origin.y;
    // Two signed players can share a spot even with different character heights.
    // Leave room for one full plate and a head-height difference in that case.
    let max_shift = if size.y > 48.0 { size.y + 36.0 } else { 48.0 };
    while y >= 0.0 && origin.y - y <= max_shift {
        let mut next = y;
        for &(lo, span) in occupied {
            if origin.x < lo.x + span.x && origin.x + size.x > lo.x && y < lo.y + span.y && y + size.y > lo.y {
                next = next.min(lo.y - size.y - 1.0);
            }
        }
        if next == y {
            return Some(y);
        }
        y = next;
    }
    None
}

/// At close zoom a height difference between two characters can cancel
/// their screen offset. Pull only the crowded labels toward their common
/// centre, keeping some of the actual head motion as the camera turns.
fn group_anchor(
    head: Vec2, neighbours: impl Iterator<Item = (Slot, f64)>, heads: &[Option<Vec2>; 8],
) -> (Vec2, f32) {
    let mut weight = 0.;
    let mut sum = Vec2::ZERO;
    for (slot, w) in neighbours {
        if let Some(other) = heads[slot.index()] {
            sum += (other - head) * w as f32;
            weight += w as f32;
        }
    }
    let spread = ((weight - 1.) / 5.).clamp(0., 1.).sqrt();
    let delta = (sum / (1. + weight)).clamp_length_max(65.);
    (head + delta * (0.76 * spread), spread)
}

/// Keep all eight players represented in a stack. Give job icons and signs
/// slightly different centres, without making a list far above the actors.
/// Offsets belong to seats so changing the target won't reshuffle the party.
fn party_origin(
    slot: Slot, head: Vec2, size: Vec2, spread: f32, viewport: Vec2,
    panels: &[(Vec2, Vec2)], occupied: &[(Vec2, Vec2)],
) -> Vec2 {
    let anchor = head - Vec2::new(size.x * 0.5, size.y);
    let limit = (viewport - size).max(Vec2::ZERO);
    if spread == 0. {
        let x = anchor.x.clamp(0., limit.x);
        if let Some(y) = separated_y(Vec2::new(x, anchor.y), size, occupied) {
            return Vec2::new(x, y.min(limit.y));
        }
    }

    // Two signed partners can still separate vertically. Once more players
    // arrive, tolerate overlap instead of hiding every subsequent label.
    let (dx, dy) = [
        (-56., -13.), (13., -83.), (85., -20.), (-27., -51.),
        (-81., -65.), (36., -33.), (-8., -3.), (65., -69.),
    ][slot.index()];
    let mut origin = anchor + Vec2::new(dx, dy) * spread;
    // Move the group as a whole past the edge of transparent HUD lists. In
    // particular, Wroth often takes everyone just beside the party panel.
    let pad = Vec2::new(86., 84.) * spread;
    let half = (size.x * 0.5).max(78. * spread) + pad.x;
    let height = size.y + pad.y;
    let mut centre = Vec2::new(
        head.x.clamp(half.min(viewport.x * 0.5), (viewport.x - half).max(viewport.x * 0.5)),
        head.y.max(height).min(viewport.y),
    );
    for &(lo, span) in panels {
        let hi = lo + span;
        if centre.x + half <= lo.x || centre.x - half >= hi.x || centre.y <= lo.y || centre.y - height >= hi.y {
            continue;
        }
        let mut best = Vec2::ZERO;
        let mut distance = f32::INFINITY;
        for delta in [
            Vec2::new(hi.x + half + 2. - centre.x, 0.),
            Vec2::new(lo.x - half - 2. - centre.x, 0.),
            Vec2::new(0., lo.y - 2. - centre.y),
            Vec2::new(0., hi.y + height + 2. - centre.y),
        ] {
            let pos = centre + delta;
            if pos.x < half || pos.x + half > viewport.x || pos.y < height || pos.y > viewport.y {
                continue;
            }
            if delta.length_squared() < distance {
                best = delta;
                distance = delta.length_squared();
            }
        }
        if distance <= 175. * 175. {
            centre += best;
        }
    }
    origin += centre - head;
    origin.clamp(Vec2::ZERO, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn party_marks_only_accept_local_sign_indices() {
        for (index, id) in [(1, 61201), (17, 61208), (11, 61231), (7, 61212), (9, 61221)] {
            assert_eq!(indexed_sign(index).unwrap().icon, id);
        }
        assert_eq!(indexed_sign(0), None);
        assert_eq!(indexed_sign(18), None);
    }

    #[test]
    fn a_script_can_change_an_existing_plate_without_respawning_the_actor() {
        let mut cache = PlateCache::default();
        let fire = xivsim_sim_core::Text::key("fire");
        let ice = xivsim_sim_core::Text::key("ice");
        assert!(cache.remember_npc(0, "king", 42, None));
        assert!(!cache.remember_npc(0, "king", 42, None));
        assert!(cache.remember_npc(0, "king", 42, Some(&fire)));
        assert!(!cache.remember_npc(0, "king", 42, Some(&fire)));
        assert!(cache.remember_npc(0, "king", 42, Some(&ice)));
        assert!(cache.remember_npc(0, "king", 42, None));
        assert!(cache.remember_npc(0, "other", 43, None));
    }

    #[test]
    fn separate_only_intersecting_plates_and_check_the_new_position() {
        let base = Vec2::new(0.0, 100.0);
        let size = Vec2::new(50.0, 20.0);
        let peer = (Vec2::new(51.0, 100.0), size);
        assert_eq!(separated_y(base, size, &[peer]), Some(100.0));
        assert_eq!(separated_y(base, size, &[(base, size)]), Some(79.0));
        let hud = (Vec2::new(12.0, 72.0), size);
        assert_eq!(separated_y(base, size, &[(base, size), hud]), None);
        assert_eq!(separated_y(Vec2::ZERO, size, &[(Vec2::ZERO, size)]), None);
        let pair = Vec2::new(102., 70.);
        assert_eq!(separated_y(base, pair, &[(base, pair)]), Some(29.));
        assert_eq!(separated_y(base + Vec2::Y * 12., pair, &[(base, pair)]), Some(29.));
    }

    #[test]
    fn signed_eight_stack_stays_visible_at_party_panel_and_top_edge() {
        let viewport = Vec2::new(1600., 900.);
        let size = Vec2::new(136., 72.);
        let panel = (Vec2::new(0., 60.), Vec2::new(365., 390.));
        for head in [Vec2::new(400., 280.), Vec2::new(800., 8.), Vec2::new(1590., 460.)] {
            let mut used = vec![panel];
            for slot in Slot::ALL {
                let at = party_origin(slot, head, size, 1., viewport, &[panel], &used);
                assert!(at.cmpge(Vec2::ZERO).all() && (at + size).cmple(viewport).all());
                assert!(at.x >= panel.1.x);
                assert!(used.iter().all(|(other, _)| at.distance(*other) > 15.));
                used.push((at, size));
            }
        }
    }

    #[test]
    fn dense_signed_stack_keeps_distinct_centres_despite_height_and_camera_angle() {
        let size = Vec2::new(130., 72.);
        let viewport = Vec2::new(1440., 900.);
        let heads = Slot::ALL.map(|s| Some(Vec2::new(685. + 10. * s.index() as f32, 400. + s.index() as f32 % 3. * 18.)));
        let mut positions = Vec::new();
        for s in Slot::ALL {
            let peers = Slot::ALL.into_iter().filter(|&q| q != s).map(|q| (q, 1.));
            let (anchor, spread) = group_anchor(heads[s.index()].unwrap(), peers, &heads);
            let at = party_origin(s, anchor, size, spread, viewport, &[], &[]);
            assert!(positions.iter().all(|&p| at.distance(p) > 24.));
            positions.push(at);
        }
        let own = heads[0].unwrap();
        assert_eq!(group_anchor(own, [(Slot::T2, 1.)].into_iter(), &heads), (own, 0.));
    }
}

// Party signs use a separate namespace from boss headmarkers. Only the known party signs
// can reach the icon loader. Packs never provide arbitrary icon paths or display strings here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PartySign {
    pub icon: u32,
    label: &'static str,
    number: u8,
}

impl PartySign {
    pub fn text(self, tr: &Tr) -> String {
        if self.number == 0 { return self.label.to_owned(); }
        tr.ta(self.label, vec![("number", TextArg::Int(self.number.into()))])
    }
}

fn indexed_sign(index: u8) -> Option<PartySign> {
    let icon = super::LocalPartySigns::icon(index)?;
    let (label, number) = match index {
        1..=5 => ("ui-hud-sign-attack", index),
        6..=8 => ("ui-hud-sign-bind", index - 5),
        9..=10 => ("ui-hud-sign-ignore", index - 8),
        11..=14 => (["□", "○", "+", "△"][usize::from(index - 11)], 0),
        15..=17 => ("ui-hud-sign-attack", index - 9),
        _ => return None,
    };
    Some(PartySign { icon, label, number })
}

pub(super) fn party_sign(slot: Slot, local: Option<&super::LocalPartySigns>) -> Option<PartySign> {
    indexed_sign(local?.0?[slot.index()])
}

pub(super) fn draw_sign(kit: &mut Kit, icons: &mut Icons, parent: Entity, sign: PartySign, size: f32) {
    if let Some(img) = icons.ui_icon(sign.icon) {
        let node = Node { width: px(size), height: px(size), flex_shrink: 0.0, ..default() };
        kit.commands.spawn((ImageNode::new(img), node, ChildOf(parent)));
    } else {
        kit.text(parent, sign.text(&kit.tr), Style::Body, Color::WHITE);
    }
}

/// A bot carries the `ui-hud-bot-prefix` text ("[bot]" and a space) before its class name: the one name of a player in the whole HUD.
pub(super) fn player_label(st: &Static, shown: &Shown, tr: &Tr, p: &xivsim_sim_core::view::PlayerView) -> String {
    let lang = tr.lang.as_str();
    if p.pilot != Pilot::Bot {
        if let Some(nick) = &shown.seat_nicks[p.slot.index()] {
            return nick.clone();
        }
    }
    let base = match seat_job(st, p.slot) {
        Some(j) => {
            let n = game_name(st, lang, GameSheet::ClassJob, j);
            if n.contains('#') { role_short(st, lang, p.slot) } else { capitalized(&n) }
        }
        None => role_short(st, lang, p.slot),
    };
    if p.pilot == Pilot::Bot {
        format!("{} {base}", tr.t("ui-hud-bot-prefix"))
    } else {
        base
    }
}

#[derive(Component)]
pub struct Plates;

#[derive(Component)]
pub struct Plate(pub EntityRef);

// Only resolve localized names when a cartouche needs rebuilding. In
// particular, no formatting or repeated FTL lookup for a stationary party.
#[derive(Default)]
pub struct PlateCache {
    root: Option<Entity>,
    theme: &'static str,
    lang: String,
    role: bool,
    own: Option<xivsim_sim_core::Slot>,
    target: Option<EntityRef>,
    nicks: [Option<String>; 8],
    signs: [Option<(PartySign, bool)>; 8],
    // Entity, job, pilot is a bot, icon has finished loading.
    roster: Vec<(EntityRef, Option<u32>, bool, bool)>,
    // A scripted tell may temporarily replace the name without changing the NPC id.
    names: Vec<(String, u32, Option<xivsim_sim_core::Text>)>,
    occupied: Vec<(Vec2, Vec2)>,
    order: Vec<(u8, usize, Entity)>,
}

impl PlateCache {
    fn remember_npc(&mut self, i: usize, def: &str, name_id: u32, label: Option<&xivsim_sim_core::Text>) -> bool {
        if self.names.get(i).is_some_and(|(key, id, text)| key == def && *id == name_id && text.as_ref() == label) {
            return false;
        }
        let entry = (def.to_owned(), name_id, label.cloned());
        if i == self.names.len() {
            self.names.push(entry);
        } else {
            self.names[i] = entry;
        }
        true
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    local: Option<Res<super::LocalPartySigns>>,
    poses: Res<crate::game::actors::ActorPoses>,
    mut kit: Kit,
    mut icons: ResMut<Icons>,
    t: Res<Targeting>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    root: Query<Entity, With<Plates>>,
    mut plates: Query<(Entity, &Plate, &mut UiTransform, &mut Visibility, &ComputedNode)>,
    scale: Res<UiScale>,
    settings: Res<UiSettings>,
    elems: Query<(&ComputedNode, &UiGlobalTransform), With<super::hudlayout::Elem>>,
    mut cache: Local<PlateCache>,
) {
    let _cost = super::super::kit::Cost::start();
    let Some(st) = st else { return };
    let Some(v) = &shown.view else { return };
    let root = match root.single() {
        Ok(r) => r,
        Err(_) => {
            kit.commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: percent(100), height: percent(100), ..default() }, GlobalZIndex(50), Plates));
            return;
        }
    };
    let cache = &mut *cache;
    let signs = Slot::ALL.map(|s| party_sign(s, local.as_deref()).map(|sign| (sign, icons.ui_icon(sign.icon).is_some())));
    let mut dirty = cache.signs != signs || cache.root != Some(root) || cache.theme != kit.theme.id || cache.lang != kit.tr.lang
        || cache.role != settings.plate_role || cache.own != shown.seat || cache.target != t.target
        || cache.nicks != shown.seat_nicks;
    // Clickable friendly NPCs keep their label even though Tab skips them.
    let hints = settings.telegraph_preset != super::super::settings::NATIVE_TELEGRAPHS_ONLY;
    let players = v.players.iter().map(|p| {
        let job = seat_job(&st, p.slot);
        let icon = !settings.plate_role && job.is_some_and(|j| icons.job(j).is_some());
        (EntityRef::Player(p.slot), job, p.pilot == Pilot::Bot, icon)
    });
    let npcs = v.npcs.iter().filter(|n| n.body_of.is_none() && n.visible && n.targetable);
    let mut npc_count = 0;
    for n in npcs.clone() {
        dirty |= cache.remember_npc(npc_count, &n.def, n.name_id, npc_label(n, hints));
        npc_count += 1;
    }
    cache.names.truncate(npc_count);
    let npcs = npcs.map(|n| (EntityRef::Npc(n.id), None, false, false));
    let mut count = 0;
    for row in players.chain(npcs) {
        if cache.roster.get(count) != Some(&row) {
            dirty = true;
            cache.roster.truncate(count);
            cache.roster.push(row);
        }
        count += 1;
    }
    if dirty || cache.roster.len() != count {
        cache.roster.truncate(count);
        cache.root = Some(root);
        cache.theme = kit.theme.id;
        cache.role = settings.plate_role;
        cache.lang.clone_from(&kit.tr.lang);
        cache.own = shown.seat;
        cache.target = t.target;
        cache.nicks.clone_from(&shown.seat_nicks);
        cache.signs = signs;
        let lang = &cache.lang;
        kit.commands.entity(root).despawn_children();
        let th = kit.theme.clone();
        for (e, job, _, _) in &cache.roster {
            let targeted = t.target == Some(*e);
            let sign = match e {
                EntityRef::Player(slot) => cache.signs[slot.index()].map(|(sign, _)| sign),
                _ => None,
            };
            let flex_direction = if sign.is_some() { FlexDirection::Column } else { FlexDirection::Row };
            let plate = kit
                .commands
                .spawn((
                    Node { flex_direction, position_type: PositionType::Absolute, left: px(0), top: px(0), column_gap: px(4), align_items: AlignItems::Center, padding: UiRect::axes(px(4), px(1)), border: UiRect::all(px(if targeted { 2.0 } else { 0.0 })), ..default() },
                    BorderColor::all(th.accent),
                    UiTransform::default(),
                    ZIndex(if targeted { 2 } else if matches!(e, EntityRef::Player(s) if Some(*s) == shown.seat) { 1 } else { 0 }),
                    Visibility::Hidden,
                    Plate(*e),
                    ChildOf(root),
                ))
                .id();
            match e {
                EntityRef::Player(s) => {
                    let plate = if let Some(sign) = sign {
                        draw_sign(&mut kit, &mut icons, plate, sign, 48.);
                        kit.node(plate, Node { column_gap: px(4), align_items: AlignItems::Center, ..default() })
                    } else { plate };
                    // one cartouche per player: the job icon alone, or the role sigil in white on the same plate
                    // (the kit's text carries the dark edge of the game's outlined text)
                    let icon = if settings.plate_role { None } else { job.and_then(|j| icons.job(j)) };
                    // the rim of your own seat needs a border width to show (the plate itself has none)
                    let own = shown.seat == Some(*s);
                    let rim = if own { UiRect::all(px(2)) } else { UiRect::ZERO };
                    if let Some(img) = icon {
                        // "job icon" mode: the icon over the character with no cartouche behind it (your own character
                        // keeps its gold rim, drawn around the icon); the nickname / class name follows below
                        let b = kit.commands.spawn((ImageNode::new(img), Node { width: px(if own { 22 } else { 18 }), height: px(if own { 22 } else { 18 }), border: rim, ..default() }, ChildOf(plate))).id();
                        if own {
                            kit.commands.entity(b).insert(BorderColor::all(th.accent_text));
                        }
                    } else {
                        let node = Node { min_width: px(26), height: px(20), border: rim, padding: UiRect::axes(px(4), px(0)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() };
                        let b = kit.plate(Some(plate), role_look(*s), cut::CHIP, node);
                        kit.text(b, role_short(&st, lang, *s), Style::Body, th.role_ink);
                        // your own character: a discreet gold rim on the cartouche instead of a floating "you"
                        if own {
                            kit.commands.entity(b).insert(BorderColor::all(th.accent_text));
                        }
                    }
                    // beside the icon or the cartouche: the session nickname of a human seat, else the class name (bots,
                    // and your own character when no nickname was typed) — user 04/12/2026, both label modes
                    if let Some(p) = v.players.iter().find(|p| p.slot == *s) {
                        let label = player_label(&st, &shown, &kit.tr, p);
                        let ink = if kit.theme.game.is_some() { Color::srgb(0.49, 0.78, 0.96) } else { th.role_ink };
                        kit.text(plate, label, Style::Body, ink);
                    }
                }
                EntityRef::Npc(_) => {
                    let Some(n) = find_npc(v, *e) else { continue };
                    let ally = st.pack.ids.off_enemy_list.contains(&n.def);
                    let mark = if ally { Look::RoleHeal } else { Look::RoleDps };
                    kit.plate(Some(plate), mark, cut::CHIP, Node { width: px(10), height: px(12), ..default() });
                    kit.text(plate, npc_name_with_hints(&st, lang, n, hints), Style::Body, if ally { th.heal } else { th.enemy_ink });
                }
            }
        }
        return;
    }
    // placement: centre of the plate above the head point (viewport logical px -> UI units)
    let Some((cam, tf)) = fight_camera(&cams) else { return };
    let game = kit.theme.game.is_some();
    let pts = screen_points(cam, tf, &shown, &st, game.then_some(&*poses));
    let k = 1.0 / scale.0.max(0.01);
    let Some(viewport) = cam.logical_viewport_size() else { return };
    let mut heads = [None; 8];
    for (e, _, head) in &pts {
        if let EntityRef::Player(slot) = e {
            if head.cmpge(Vec2::ZERO).all() && head.cmple(viewport).all() {
                heads[slot.index()] = Some(*head * k);
            }
        }
    }
    // FFXIV lists are transparent, so avoid painting labels through them.
    let occupied = &mut cache.occupied;
    occupied.clear();
    if game { occupied.extend(elems.iter().map(|(cn, tf)| rect_of(cn, tf)).filter(|(_, s)| s.x > 1.0 && s.y > 1.0)); }
    let panels = occupied.len();
    // Use roster order as a stable tiebreaker, even when changing target rebuilds the entities.
    let order = &mut cache.order;
    order.clear();
    order.extend(plates.iter().map(|(entity, p, _, _, _)| {
        let priority = if t.target == Some(p.0) { 0 } else if shown.seat.is_some_and(|s| p.0 == EntityRef::Player(s)) { 1 } else { 2 };
        let row = cache.roster.iter().position(|(id, ..)| *id == p.0).unwrap_or(usize::MAX);
        (priority, row, entity)
    }));
    order.sort_unstable();
    for &(_, _, entity) in order.iter() {
        let Ok((_, p, mut tr, mut vis, cn)) = plates.get_mut(entity) else { continue };
        let at = pts.iter().find(|(e, _, _)| *e == p.0).map(|(_, _, h)| *h);
        if let Some(h) = at {
            let size = cn.size() * cn.inverse_scale_factor();
            let at = match p.0 {
                EntityRef::Player(slot) => {
                    let Some(head) = heads[slot.index()] else {
                        vis.set_if_neq(Visibility::Hidden);
                        continue;
                    };
                    let Some(player) = v.players.iter().find(|q| q.slot == slot) else { continue };
                    let (anchor, spread) = group_anchor(head, crate::game::party::neighbours(v, player), &heads);
                    party_origin(slot, anchor, size, spread, viewport * k, &occupied[..panels], occupied)
                }
                EntityRef::Npc(_) => {
                    let base = h * k - Vec2::new(size.x * 0.5, size.y);
                    let y = if game { separated_y(base, size, occupied) } else { Some(base.y) };
                    let Some(y) = y else {
                        vis.set_if_neq(Visibility::Hidden);
                        continue;
                    };
                    Vec2::new(base.x, y)
                }
            };
            vis.set_if_neq(Visibility::Inherited);
            occupied.push((at, size));
            // on a whole physical pixel (a translation is not snapped by the layout: at a fractional scale a whole
            // logical unit is half a pixel, and the icon / text drawn there is filtered)
            let sc = 1.0 / cn.inverse_scale_factor().max(1e-4);
            let want = Val2::px((at.x * sc).round() / sc, (at.y * sc).round() / sc);
            if tr.translation != want {
                tr.translation = want;
            }
        } else if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
    }
}
