//! Targeting, as in the game: click an entity (or Tab / Shift+Tab, pad RB / LB through the hostile entities) to target
//! it; F makes the target the focus target (Shift+F clears it); Escape clears the target first, then opens the pause menu
//! (`pause`). A client-side state of
//! the interface, a public resource holding `EntityRef`s: the action bar sends the current target with `UseAction` (R26,
//! Provoke on my target).

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use xivsim_sim_core::{EntityRef, Slot};

use super::super::kit::{input::Pointer, NavMsg};
use super::hostiles;
use crate::game::actors::ActorPoses;
use crate::game::control::{Rig, SELECT_DRAG_PX};
use crate::game::shapes::to_world;
use crate::game::Shown;
use crate::ui::keys::{Act, Bindings};

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct Targeting {
    pub target: Option<EntityRef>,
    pub focus: Option<EntityRef>,
}

impl Targeting {
    /// Both party lists target like a click in the arena. Only spectators also follow the row.
    pub(super) fn select_party_member(&mut self, slot: Slot, own: Option<Slot>, rig: &mut Rig) {
        self.target = Some(EntityRef::Player(slot));
        if own.is_none() {
            rig.follow = Some(slot);
            rig.free = false;
        }
    }
}

/// R32 14089d710 / 140909180: the default standing nameplate uses element 45.
/// The actor matrix already contains the scale from human.cmp. Keep the old
/// picking interval for clicks, Strike and figures without an attachment table.
fn player_plate(poses: Option<&ActorPoses>, who: EntityRef, fallback: Vec3) -> Vec3 {
    poses.and_then(|poses| poses.0.get(&who))
        .and_then(|pose| pose.attach_world(45))
        .map(|world| world.w_axis.truncate())
        .filter(|pos| pos.is_finite())
        .unwrap_or(fallback)
}

/// Screen point of an entity's body (for picking) and head (for nameplates), viewport logical pixels.
pub fn screen_points(
    cam: &Camera, cam_tf: &GlobalTransform, shown: &Shown, st: &crate::game::Static, plate_poses: Option<&ActorPoses>,
) -> Vec<(EntityRef, Vec2, Vec2)> {
    let Some(v) = &shown.view else { return Vec::new() };
    let mut out = Vec::new();
    for p in &v.players {
        let pos = crate::game::party::drawn_pos(v, p);
        let body = cam.world_to_viewport(cam_tf, to_world(pos, p.y + 1.0)).ok();
        let anchor = player_plate(plate_poses, EntityRef::Player(p.slot), to_world(pos, p.y + 2.35));
        let head = cam.world_to_viewport(cam_tf, anchor).ok();
        if let (Some(b), Some(h)) = (body, head) {
            out.push((EntityRef::Player(p.slot), b, h));
        }
    }
    // an untargetable NPC cannot be picked by a click either (Tab already skips it)
    for n in v.npcs.iter().filter(|n| n.visible && n.targetable && n.body_of.is_none()) {
        let height = st.defs.npc_defs.get(&n.def).map(|d| d.height).unwrap_or(2.0).max(2.0 * n.hitbox.min(1.5));
        let body = cam.world_to_viewport(cam_tf, to_world(n.pos, n.y + height * 0.5)).ok();
        let head = cam.world_to_viewport(cam_tf, to_world(n.pos, n.y + height + 0.6)).ok();
        if let (Some(b), Some(h)) = (body, head) {
            out.push((EntityRef::Npc(n.id), b, h));
        }
    }
    out
}

/// The fight's camera: the active 3D camera rendering to the window.
pub fn fight_camera<'a>(cams: &'a Query<(&Camera, &GlobalTransform), With<Camera3d>>) -> Option<(&'a Camera, &'a GlobalTransform)> {
    cams.iter().find(|(c, _)| c.is_active && c.order == 0)
}

#[allow(clippy::too_many_arguments)]
pub fn input(
    shown: Res<Shown>,
    st: Option<Res<crate::game::Static>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    pads: Query<&Gamepad>,
    pointer: Res<Pointer>,
    (windows, rig): (Query<&Window, With<PrimaryWindow>>, Res<Rig>),
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut nav: MessageReader<NavMsg>,
    mut t: ResMut<Targeting>,
    mut press: Local<Option<Vec2>>,
    mut menu: ResMut<super::pause::PauseMenu>,
    mut aided: Local<bool>,
    choices: Res<super::choices::ChoiceUi>,
    binds: Res<Bindings>,
    (mut layout, ground): (ResMut<super::hudlayout::LayoutUi>, Res<super::ground::GroundPreview>),
) {
    let _cost = super::super::kit::Cost::start();
    let Some(v) = &shown.view else { return };
    // the target must still exist, be shown and be targetable: a target that turns untargetable is dropped
    let alive = |e: EntityRef| match e {
        EntityRef::Player(s) => v.players.iter().any(|p| p.slot == s),
        EntityRef::Npc(id) => v.npcs.iter().any(|n| n.id == id && n.visible && n.targetable),
    };
    if t.target.is_some_and(|e| !alive(e)) {
        t.target = None;
    }
    if t.focus.is_some_and(|e| !alive(e)) {
        t.focus = None;
    }
    // capture aids: `--ui-target <n>` targets the n-th hostile once it shows, `--ui-focus <seat>` focuses a seat
    if !*aided {
        let args = crate::game::args::raw_args();
        let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        let n = get("--ui-target").and_then(|s| s.parse::<usize>().ok());
        let f = get("--ui-focus").and_then(|s| xivsim_sim_core::Slot::from_key(&s));
        let list = st.as_ref().map(|st| hostiles(st, v)).unwrap_or_default();
        // `--ui-target-seat <seat>` targets a party member (target bar of a player)
        if let Some(seat) = get("--ui-target-seat").and_then(|s| xivsim_sim_core::Slot::from_key(&s)) {
            t.target = Some(EntityRef::Player(seat));
        }
        match n {
            Some(n) if list.len() > n => {
                t.target = Some(EntityRef::Npc(list[n].id));
                t.focus = f.map(EntityRef::Player);
                *aided = true;
            }
            Some(_) => {}
            None => {
                t.focus = f.map(EntityRef::Player).or(t.focus);
                *aided = true;
            }
        }
    }
    // A targeting click (or its cancellation) must not also select a target or open the menu.
    if ground.owns_pointer() {
        *press = None;
        nav.clear();
        return;
    }
    let mut cycle = 0i32;
    // (Tab moves the focus inside the choices window, it does not cycle the targets)
    if !choices.is_open() {
        if binds.just_pressed(Act::TargetNext, &keys) {
            cycle = 1;
        }
        if binds.just_pressed(Act::TargetPrev, &keys) {
            cycle = -1;
        }
    }
    for pad in &pads {
        if pad.just_pressed(GamepadButton::RightTrigger) {
            cycle = 1;
        }
        if pad.just_pressed(GamepadButton::LeftTrigger) {
            cycle = -1;
        }
    }
    if cycle != 0 {
        let list: Vec<EntityRef> = st.as_ref().map(|st| hostiles(st, v)).unwrap_or_default().into_iter().filter(|n| n.targetable).map(|n| EntityRef::Npc(n.id)).collect();
        if !list.is_empty() {
            let i = t.target.and_then(|e| list.iter().position(|x| *x == e));
            let n = list.len() as i32;
            let next = match i {
                Some(i) => (i as i32 + cycle).rem_euclid(n),
                None => if cycle > 0 { 0 } else { n - 1 },
            };
            t.target = Some(list[next as usize]);
        }
    }
    if binds.just_pressed(Act::ClearFocus, &keys) {
        t.focus = None;
    } else if binds.just_pressed(Act::Focus, &keys) {
        t.focus = t.target.or(t.focus);
    }
    // click: a press and a release on the scene without moving (a drag turns the camera)
    let cursor = windows.single().ok().and_then(|w| w.cursor_position());
    let select = binds.button(Act::Select);
    if mouse.just_pressed(select) && !pointer.over_ui {
        *press = cursor;
    }
    if mouse.pressed(select) && (rig.mouse_dragged() || (*press).zip(cursor).is_some_and(|(start, now)| start.distance(now) >= SELECT_DRAG_PX)) {
        *press = None;
    }
    if mouse.just_released(select) {
        if let (Some(p0), Some(p1)) = (press.take(), cursor) {
            if p0.distance(p1) < SELECT_DRAG_PX {
                if let (Some(st), Some((cam, tf))) = (st.as_deref(), fight_camera(&cams)) {
                    let best = screen_points(cam, tf, &shown, st, None)
                        .into_iter()
                        .map(|(e, b, h)| {
                            // distance to the body segment (feet-ish to head)
                            let d = dist_segment(p1, b + (b - h), h);
                            (e, d)
                        })
                        .filter(|(_, d)| *d < 28.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    t.target = best.map(|(e, _)| e);
                }
            }
        }
    }
    for n in nav.read() {
        // the choices window closes itself on Escape (`choices::update`)
        if *n == NavMsg::Back && !choices.is_open() {
            info!("XIVSIM_INPUT back (menu {}, target {})", menu.open, t.target.is_some());
            if layout.edit {
                // the HUD layout mode ends first (the same as "Done" and the layout key)
                layout.edit = false;
            } else if menu.open {
                // the menu's own back (settings page -> main -> closed)
                menu.back();
            } else if t.target.is_some() {
                t.target = None;
            } else {
                menu.back();
            }
        }
    }
}

fn dist_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let k = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * k)
}

#[test]
fn party_click_only_moves_the_camera_as_a_spectator() {
    let [own, other, previous, ..] = Slot::ALL;
    let mut t = Targeting { target: None, focus: Some(EntityRef::Player(own)) };
    let mut rig = Rig::default();
    for (follow, free) in [(None, false), (Some(previous), false), (None, true)] {
        rig.follow = follow;
        rig.free = free;
        t.target = None;
        t.select_party_member(other, Some(own), &mut rig);
        assert_eq!(t.target, Some(EntityRef::Player(other)));
        assert_eq!(t.focus, Some(EntityRef::Player(own)));
        assert_eq!((rig.follow, rig.free), (follow, free));
    }
    t.select_party_member(previous, None, &mut rig);
    assert_eq!(t.target, Some(EntityRef::Player(previous)));
    assert_eq!((rig.follow, rig.free), (Some(previous), false));
}

#[test]
fn game_plate_follows_element_45_once_and_picking_keeps_its_own_height() {
    use crate::game::actors::pose::{ActorPose, AttachPoint, BoneNames};
    use std::sync::Arc;
    let who = EntityRef::Player(xivsim_sim_core::Slot::H2);
    let feet = Vec3::new(8.0, 0.7, -1.0);
    let fallback = feet + 2.35 * Vec3::Y;
    let mut poses = ActorPoses::default();
    assert_eq!(player_plate(Some(&poses), who, fallback), fallback);
    for (height, scale) in [(1.865, 1.056), (1.682, 0.93), (1.035, 1.0)] {
        let point = |id, y| AttachPoint { id, bone: "n_root".into(), local: Mat4::from_translation(Vec3::Y * y) };
        poses.0.insert(who, ActorPose {
            model_to_world: Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(1.2), feet),
            scale,
            names: Arc::new(BoneNames::new(vec!["n_root".into()])),
            bones: vec![Mat4::IDENTITY],
            attach: Arc::new(vec![point(46, 1.0), point(45, height)]),
            gear: Arc::default(),
            held: Arc::default(),
            drawn: true,
            clips: (None, None),
        });
        let anchor = player_plate(Some(&poses), who, fallback);
        assert!(anchor.distance(feet + Vec3::Y * (height * scale)) < 1e-5);
        assert_eq!(player_plate(None, who, fallback), fallback);
    }
}
