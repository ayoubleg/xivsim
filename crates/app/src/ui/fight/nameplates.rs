//! Nameplates drawn by the interface (screen-space UI anchored above each entity's head, from the client view):
//! party members get their job icon in a role-coloured frame and their role tag, hostile entities their name (in the
//! game's enemy tint), the current target a gold frame. The debug tags of `game::scene` are separate (F3) and untouched.

use bevy::prelude::*;
use xivsim_sim_core::{EntityRef, GameSheet, Pilot};

use super::super::icons::Icons;
use super::super::settings::UiSettings;
use super::super::kit::plate::{role_look, Look};
use super::super::kit::text::Style;
use super::super::kit::widgets::cut;
use super::super::kit::input::rect_of;
use super::super::kit::{Kit, Tr};
use super::targeting::{fight_camera, screen_points};
use super::{find_npc, game_name, npc_name, role_short, seat_job, Targeting};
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

#[allow(clippy::too_many_arguments)]
pub fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    mut icons: ResMut<Icons>,
    t: Res<Targeting>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    root: Query<Entity, With<Plates>>,
    mut plates: Query<(&Plate, &mut UiTransform, &mut Visibility, &ComputedNode)>,
    scale: Res<UiScale>,
    settings: Res<UiSettings>,
    elems: Query<(&ComputedNode, &UiGlobalTransform), With<super::hudlayout::Elem>>,
    mut sig: Local<Vec<(EntityRef, bool, bool, String)>>,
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
    let lang = kit.tr.lang.clone();
    // which entities get a plate: every player, the visible named hostiles
    let mut want: Vec<(EntityRef, bool, bool, String)> = Vec::new();
    for p in &v.players {
        let icon = seat_job(&st, p.slot).is_some_and(|j| icons.job(j).is_some());
        // the last field also carries what the cartouche shows (label mode, own seat) so a change rebuilds it
        let key = format!("{lang}|{}|{}|{}", settings.plate_role, shown.seat == Some(p.slot), player_label(&st, &shown, &kit.tr, p));
        want.push((EntityRef::Player(p.slot), icon, t.target == Some(EntityRef::Player(p.slot)), key));
    }
    for n in super::hostiles(&st, v).into_iter().filter(|n| n.targetable) {
        want.push((EntityRef::Npc(n.id), false, t.target == Some(EntityRef::Npc(n.id)), lang.clone()));
    }
    if *sig != want {
        *sig = want.clone();
        kit.commands.entity(root).despawn_children();
        let th = kit.theme.clone();
        for (e, _, targeted, _) in &want {
            let plate = kit
                .commands
                .spawn((
                    Node { position_type: PositionType::Absolute, left: px(0), top: px(0), column_gap: px(4), align_items: AlignItems::Center, padding: UiRect::axes(px(4), px(1)), border: UiRect::all(px(if *targeted { 2.0 } else { 0.0 })), ..default() },
                    BorderColor::all(th.accent),
                    UiTransform::default(),
                    Visibility::Hidden,
                    Plate(*e),
                    ChildOf(root),
                ))
                .id();
            match e {
                EntityRef::Player(s) => {
                    // one cartouche per player: the job icon alone, or the role sigil in white on the same plate
                    // (the kit's text carries the dark edge of the game's outlined text)
                    let icon = if settings.plate_role { None } else { seat_job(&st, *s).and_then(|j| icons.job(j)) };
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
                        kit.text(b, role_short(&st, &lang, *s), Style::Body, th.role_ink);
                        // your own character: a discreet gold rim on the cartouche instead of a floating "you"
                        if own {
                            kit.commands.entity(b).insert(BorderColor::all(th.accent_text));
                        }
                    }
                    // beside the icon or the cartouche: the session nickname of a human seat, else the class name (bots,
                    // and your own character when no nickname was typed) — user 04/12/2026, both label modes
                    if let Some(p) = v.players.iter().find(|p| p.slot == *s) {
                        let label = player_label(&st, &shown, &kit.tr, p);
                        kit.text(plate, label, Style::Body, th.role_ink);
                    }
                }
                EntityRef::Npc(_) => {
                    let name = find_npc(v, *e).map(|n| npc_name(&st, &lang, n)).unwrap_or_default();
                    let mark = kit.plate(Some(plate), Look::RoleDps, cut::CHIP, Node { width: px(10), height: px(12), ..default() });
                    let _ = mark;
                    kit.text(plate, name, Style::Body, th.enemy_ink);
                }
            }
        }
        return;
    }
    // placement: centre of the plate above the head point (viewport logical px -> UI units)
    let Some((cam, tf)) = fight_camera(&cams) else { return };
    let pts = screen_points(cam, tf, &shown, &st);
    let k = 1.0 / scale.0.max(0.01);
    // the HUD elements (party list, enmity list, encounter, timeline...) as rects in UI units: a plate that would cross one
    // is not drawn there (the HUD is above the plates in Z, but a list without a background shows them through its text)
    // (ffxiv theme only: its lists have no background; strike's panels do)
    let hud: Vec<(Vec2, Vec2)> = elems.iter().filter(|_| kit.theme.game.is_some()).map(|(cn, tf)| rect_of(cn, tf)).filter(|(_, s)| s.x > 1.0 && s.y > 1.0).collect();
    for (p, mut tr, mut vis, cn) in &mut plates {
        let at = pts.iter().find(|(e, _, _)| *e == p.0).map(|(_, _, h)| *h);
        let covered = at.is_some_and(|h| {
            let size = cn.size() * cn.inverse_scale_factor();
            let lo = Vec2::new(h.x * k - size.x * 0.5, h.y * k - size.y);
            hud.iter().any(|(r, s)| lo.x < r.x + s.x && lo.x + size.x > r.x && lo.y < r.y + s.y && lo.y + size.y > r.y)
        });
        let want_vis = if at.is_some() && !covered { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want_vis {
            *vis = want_vis;
        }
        if let Some(h) = at {
            let size = cn.size() * cn.inverse_scale_factor();
            let x = h.x * k - size.x * 0.5;
            let y = h.y * k - size.y;
            // on a whole physical pixel (a translation is not snapped by the layout: at a fractional scale a whole
            // logical unit is half a pixel, and the icon / text drawn there is filtered)
            let sc = 1.0 / cn.inverse_scale_factor().max(1e-4);
            let want = Val2::px((x * sc).round() / sc, (y * sc).round() / sc);
            if tr.translation != want {
                tr.translation = want;
            }
        }
    }
}
