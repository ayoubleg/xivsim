//! Ground targeting for a seated player. The cursor is local; only a confirmed
//! position travels to the host, which validates range, availability and interruption.
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use xivsim_sim_core::{
    ActionEffectKind, CommandKind, EntityRef, SimEvent, Slot, Vec2 as Point, TICK_HZ,
};

use super::{targeting::fight_camera, HudHidden};
use crate::game::shapes::{flat_mesh, ring, to_game, to_world};
use crate::game::{Outbox, Shown, Static};
use crate::ui::kit::{
    input::Pointer,
    text::{self, Style},
    NavMsg, Tr,
};

#[derive(Clone, Copy, Debug)]
pub struct GroundPoint {
    pub at: Point,
    pub radius: f32,
    pub valid: bool,
    pub confirmed: bool,
}

#[derive(Clone, Copy)]
struct Selection {
    action: u32,
    seat: Slot,
    run: Option<u32>,
    epoch: u32,
    phase: u8,
    pressed: Option<u64>,
    acknowledged: bool,
}

#[derive(Resource, Default)]
pub struct GroundPreview {
    pub aim: Option<GroundPoint>,
    /// True only when the actual marker is drawn. Missing game files use a simple ring.
    pub native_ready: bool,
    selection: Option<Selection>,
    consumed: bool,
}

impl GroundPreview {
    pub(super) fn owns_pointer(&self) -> bool {
        self.consumed || self.selection.is_some_and(|s| s.pressed.is_none())
    }

    /// Shared by keyboard, pad and both HUDs. A second press cancels targeting.
    pub(super) fn press(
        &mut self,
        st: &Static,
        shown: &Shown,
        id: u32,
        target: Option<EntityRef>,
        outbox: &mut Outbox,
    ) {
        let Some(action) = st.defs.actions.iter().find(|a| a.id == id) else {
            return;
        };
        if super::hud::lb_label_key(action.effect).is_some() {
            let (Some(seat), Some(v)) = (shown.seat, shown.view.as_ref()) else {
                return;
            };
            let me = v.players.iter().find(|p| p.slot == seat);
            if super::limit_break_blocked(action, v, me)
                || !st.defs.actions_for(seat, &st.personal_jobs).is_some_and(|keys| keys.contains(&action.key))
            {
                return;
            }
        }
        if !matches!(action.effect, ActionEffectKind::GroundLimitBreak { .. }) {
            // Opening Provoke can be requested while the MT already holds the
            // boss. Respect any explicit target, even an invalid one. The usual
            // untargeted swap only looks for enemies held by someone else.
            let target = target.or_else(|| {
                if action.effect != ActionEffectKind::Provoke { return None; }
                let v = shown.view.as_ref()?;
                let seat = shown.seat?;
                v.tank_cues.iter().find_map(|cue| match cue.order {
                    xivsim_sim_core::TankOrder::Provoke(id) if cue.slot == seat && v.run_tick < cue.until => Some(EntityRef::Npc(id)),
                    _ => None,
                })
            });
            outbox
                .cmds
                .push(CommandKind::UseAction { action: id, target });
            return;
        }
        if let Some(selected) = self.selection {
            if selected.pressed.is_none() {
                *self = Self::default();
            }
            return;
        }
        let (Some(seat), Some(v)) = (shown.seat, shown.view.as_ref()) else {
            return;
        };
        self.selection = Some(Selection {
            action: id,
            seat,
            run: shown.run_id,
            epoch: shown.seek_epoch,
            phase: v.phase,
            pressed: None,
            acknowledged: false,
        });
        info!("XIVSIM_GROUND aim {id}");
    }

    pub(super) fn casting(&self, st: &Static, shown: &Shown) -> Option<(u32, f32, f32)> {
        let s = self.selection?;
        let elapsed =
            shown.view.as_ref()?.phase_tick.saturating_sub(s.pressed?) as f32 / TICK_HZ as f32;
        let duration = st.defs.actions.iter().find(|a| a.id == s.action)?.duration as f32;
        Some((
            s.action,
            (duration - elapsed).max(0.0),
            (elapsed / duration).clamp(0.0, 1.0),
        ))
    }
}

/// Ground plane of the combat simulation. Do not retry an old valid point when
/// the pointer leaves the viewport or the ray goes above the horizon.
fn project(origin: Vec3, dir: Vec3) -> Option<Point> {
    if dir.y >= -1e-5 || origin.y <= 0.0 {
        return None;
    }
    let at = to_game(origin + dir * (-origin.y / dir.y));
    at.is_finite().then_some(at)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    mut state: ResMut<GroundPreview>,
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    pointer: Res<Pointer>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut nav: MessageReader<NavMsg>,
    mut outbox: ResMut<Outbox>,
    menu: Res<super::pause::PauseMenu>,
    choices: Res<super::choices::ChoiceUi>,
    layout: Res<super::hudlayout::LayoutUi>,
) {
    let back = nav.read().any(|m| *m == NavMsg::Back);
    state.consumed = false;
    let Some(mut s) = state.selection else { return };
    let data = st.as_ref().and_then(|st| {
        let v = shown.view.as_ref()?;
        if s.run != shown.run_id
            || s.epoch != shown.seek_epoch
            || Some(s.seat) != shown.seat
            || s.phase != v.phase
            || shown.ended()
        {
            return None;
        }
        let me = v.players.iter().find(|p| p.slot == s.seat && p.alive)?;
        let action = st.defs.actions.iter().find(|a| a.id == s.action)?;
        Some((v, me, action))
    });
    let Some((v, me, action)) = data else {
        *state = GroundPreview::default();
        return;
    };
    let ActionEffectKind::GroundLimitBreak { range, radius, .. } = action.effect
    else {
        *state = GroundPreview::default();
        return;
    };
    let spent = me.recasts.get(&action.key).is_some_and(|t| *t > v.run_tick);
    if let Some(sent) = s.pressed {
        // Keep the confirmed coordinates fixed even if the camera or mouse moves.
        // The server can reject this click or cancel the cast on displacement.
        for event in &shown.events {
            if let SimEvent::CastStarted {
                aid,
                src: EntityRef::Player(slot),
                ..
            } = event.ev
            {
                if aid == s.action {
                    if slot != s.seat {
                        *state = GroundPreview::default();
                        return;
                    }
                    s.pressed = Some(event.phase_tick);
                }
            }
        }
        s.acknowledged |= spent;
        // The server snapshots before the end of the visible casting bar.
        let cast_ticks = (action.duration * f64::from(TICK_HZ)).round() as u64;
        if (!spent && (s.acknowledged || v.phase_tick > sent + u64::from(TICK_HZ)))
            || v.phase_tick >= s.pressed.unwrap_or(sent) + cast_ticks
        {
            *state = GroundPreview::default();
        } else {
            state.selection = Some(s);
        }
        return;
    }
    state.consumed = true;
    if back
        || keys.just_pressed(KeyCode::Escape)
        || mouse.just_pressed(MouseButton::Right)
        || menu.open
        || choices.is_open()
        || layout.edit
        || super::limit_break_blocked(action, v, Some(me))
    {
        info!("XIVSIM_GROUND cancel {}", s.action);
        *state = GroundPreview {
            consumed: true,
            ..default()
        };
        return;
    }
    let hit = windows
        .single()
        .ok()
        .and_then(|w| w.cursor_position())
        .and_then(|cursor| {
            let (cam, xf) = fight_camera(&cams)?;
            let ray = cam.viewport_to_world(xf, cursor).ok()?;
            project(ray.origin, *ray.direction)
        });
    state.aim = hit.map(|at| GroundPoint {
        at,
        radius: f32::from(radius),
        valid: me.pos.distance(at) <= f64::from(range),
        confirmed: false,
    });
    let Some(mut point) = state.aim else { return };
    if !pointer.over_ui && mouse.just_pressed(MouseButton::Left) {
        if !point.valid {
            info!("XIVSIM_GROUND out of range {}", s.action);
            return;
        }
        info!(
            "XIVSIM_GROUND confirm {} ({:.2}, {:.2})",
            s.action, point.at.x, point.at.z
        );
        point.confirmed = true;
        s.pressed = Some(v.phase_tick);
        state.selection = Some(s);
        state.native_ready = false;
        state.aim = Some(point);
        outbox.cmds.push(CommandKind::UseGroundAction {
            action: s.action,
            pos: point.at,
        });
    }
}

#[derive(Component)]
pub(super) struct AimLabel;

pub(super) fn label(
    mut commands: Commands,
    state: Res<GroundPreview>,
    hidden: Res<HudHidden>,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    tr: Res<Tr>,
    hud: Option<Res<super::hud::HudRefs>>,
    mut labels: Query<(Entity, &mut Text), With<AimLabel>>,
) {
    let message = state.selection.filter(|_| !hidden.0).and_then(|s| {
        if s.pressed.is_some() {
            if hud.as_ref().is_some_and(|h| h.game_panels) {
                return None;
            }
            let (_, left, _) = state.casting(st.as_deref()?, &shown)?;
            return Some(format!(
                "{}    {left:.1} s",
                tr.t("ui-action-short-caster-lb")
            ));
        }
        let key = if state.aim.is_some_and(|a| !a.valid) {
            "ui-ground-out-of-range"
        } else {
            "ui-ground-targeting"
        };
        Some(tr.t(key))
    });
    if let Ok((entity, mut text)) = labels.single_mut() {
        if let Some(msg) = message {
            if text.0 != msg {
                text.0 = msg;
            }
        } else {
            commands.entity(entity).despawn();
        }
    } else if let Some(msg) = message {
        commands.spawn((
            AimLabel,
            text::para(msg, Style::Label, Color::srgb(1.0, 0.92, 0.68)),
            TextLayout::justify(Justify::Center),
            Node {
                position_type: PositionType::Absolute,
                top: percent(14),
                width: percent(100),
                ..default()
            },
            GlobalZIndex(20),
        ));
    }
}

#[derive(Component)]
pub(super) struct FallbackRing;

pub(super) fn fallback(
    mut commands: Commands,
    state: Res<GroundPreview>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut rings: Query<
        (Entity, &mut Transform, &MeshMaterial3d<StandardMaterial>),
        With<FallbackRing>,
    >,
) {
    let Some(p) = state.aim.filter(|_| !state.native_ready) else {
        for (e, _, _) in &rings {
            commands.entity(e).despawn();
        }
        return;
    };
    let color = if !p.valid {
        Color::srgb(1.0, 0.1, 0.1)
    } else if p.confirmed {
        Color::srgb(0.2, 0.82, 1.0)
    } else {
        Color::srgb(1.0, 0.6, 0.1)
    };
    let tr = Transform::from_translation(to_world(p.at, 0.06)).with_scale(Vec3::splat(p.radius));
    if let Ok((_, mut transform, material)) = rings.single_mut() {
        transform.set_if_neq(tr);
        if mats.get(&material.0).is_some_and(|m| m.base_color != color) {
            if let Some(mut m) = mats.get_mut(&material.0) {
                m.base_color = color;
            }
        }
    } else {
        commands.spawn((
            FallbackRing,
            tr,
            NotShadowCaster,
            NotShadowReceiver,
            Mesh3d(meshes.add(flat_mesh(ring(0.985, 1.0, 128), 0.0))),
            MeshMaterial3d(mats.add(StandardMaterial {
                base_color: color,
                unlit: true,
                cull_mode: None,
                ..default()
            })),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_selects_floor_in_game_coordinates_only_below_the_horizon() {
        let eye = Vec3::new(0.0, 10.0, 6.0);
        let ray = Vec3::new(0.0, -10.0, -20.0).normalize();
        assert!(project(eye, ray).unwrap().distance(Point::new(100., 86.)) < 0.001);
        assert!(project(eye, Vec3::Z).is_none());
        assert!(project(eye, -ray).is_none());
        assert!(project(eye, Vec3::NAN).is_none());
    }
}
