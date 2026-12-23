//! Update cadence of the shadow maps of the level lights.
//!
//! The client redraws the map of a light slot only when something changed in it: a nearby object that moved or changed (the "dirty"
//! list), a new light, a changed intensity, and otherwise one slot per 15 frames in turn (`docs/tech/npc-re/chara-lighting-exe.md`
//! 0 quinquies B, function `1402bcce0`: the counter `+0x84` above 14 advances the slot `+0x88` modulo 20). Bevy 0.20.1 draws every
//! shadow view of a light with `shadow_maps_enabled` every frame, which costs the draws of all the casters of every view.
//!
//! What this module does, without a second depth pass of its own: the shadow maps of Bevy's point and spot lights live in textures
//! that its texture cache hands out again, the same object, frame after frame (`TextureCache::get` returns the first texture of the
//! descriptor not yet taken: the one of the frame before), and a map that is not drawn is not cleared either (the clear is the load
//! operation of the first pass that draws into it). The render graph runs the schedule of a shadow view only while the view carries
//! `RootNonCameraView` (`camera_driver`). So the render world takes that component off the views that need no redraw this frame and
//! puts it back on the others: a skipped map keeps the depth of the last frame it was drawn, and the shaders (which sample the map
//! as before: `bg.wesl` `slot_visibility`, the models' light) read it unchanged.
//!
//! A view is redrawn when:
//! - its light (main world, [`update_redraw`]) is flagged: a caster whose transform or whose joints changed since the last frame lies
//!   in the light's volume (the cone of a spot, the sphere of a point), the set of casters in that volume changed (one came in, one
//!   left or was hidden), or the turn of the slot of the round robin comes (one slot per 15 frames, 20 slots);
//! - or the view is new, or its texture, the cube / array textures the camera binds, or its pose / projection changed (the layers of
//!   a texture array follow the order of the lights: a change of the set moves them), which the render world checks itself
//!   ([`gate_shadow_views`]).
//!
//! `XIVSIM_LIGHT_SHADOWS_CADENCE=0` draws every map every frame (Bevy's behaviour), for measurements. `XIVSIM_LIGHT_SHADOWS_LOG=1`
//! prints the number of maps drawn and skipped every 120 frames.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use bevy::camera::primitives::Aabb;
use bevy::core_pipeline::schedule::{Core3d, RootNonCameraView};
use bevy::ecs::schedule::ScheduleLabel;
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::pbr::{prepare_lights, LightEntity, ShadowView, ViewShadowBindings};
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderSystems};

use super::shadow_lights::{sphere_touches_cone, LevelShadowSpot, ShadowFade, CASTER_MARGIN};
use crate::model::material::XivMaterial;

/// Frames between two turns of the round robin (the client's counter must pass 14).
pub const ROUND_ROBIN_FRAMES: u32 = 15;
/// Slots of the round robin (`GAME_SLOTS`: the client's 20).
pub const ROUND_ROBIN_SLOTS: usize = 20;
/// Margin around the joints (m): a joint is a point of the body, not its surface.
pub const JOINT_MARGIN: f32 = 1.0;

/// Whether a level light's maps must be drawn this frame (main world; extracted to the light's render entity). A light without it is drawn.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ShadowRedraw(pub bool);

/// `XIVSIM_LIGHT_SHADOWS_CADENCE`: 1 (default) the rule above; 0 every map every frame (Bevy's behaviour); 2 measurement only: the
/// movement of the casters is ignored, a map is drawn on a new view, a change of the set of casters or its turn of the round robin
/// (the saving to expect if the casters stood still; the shadows lag behind the characters).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowCadence(pub u8);

impl Default for ShadowCadence {
    fn default() -> Self {
        ShadowCadence(std::env::var("XIVSIM_LIGHT_SHADOWS_CADENCE").ok().and_then(|v| v.parse().ok()).unwrap_or(1))
    }
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<ShadowCadence>()
        .add_plugins(ExtractComponentPlugin::<ShadowRedraw>::default())
        .add_systems(PostUpdate, update_redraw.after(TransformSystems::Propagate));
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(Render, gate_shadow_views.in_set(RenderSystems::PrepareResources).after(prepare_lights));
    }
}

/// Per light: the set of casters in its volume and the frame counters of the round robin.
#[derive(Default)]
pub struct CadenceState {
    /// light -> hash of the casters in its volume at the last frame
    sets: HashMap<Entity, u64>,
    frame: u32,
    turn: usize,
}

/// Advances the round robin by one frame: returns the slot whose turn it is, if this frame is one of the turns.
pub fn round_robin(frame: &mut u32, turn: &mut usize) -> Option<usize> {
    *frame += 1;
    if *frame < ROUND_ROBIN_FRAMES {
        return None;
    }
    *frame = 0;
    let slot = *turn;
    *turn = (*turn + 1) % ROUND_ROBIN_SLOTS;
    Some(slot)
}

#[allow(clippy::type_complexity)]
pub fn update_redraw(
    cadence: Res<ShadowCadence>,
    fade: Res<ShadowFade>,
    casters: Query<(Entity, Ref<GlobalTransform>, &Aabb, &InheritedVisibility, Option<&SkinnedMesh>), (With<MeshMaterial3d<XivMaterial>>, Without<NotShadowCaster>)>,
    changed_joints: Query<(), Changed<GlobalTransform>>,
    lights: Query<(Entity, &Transform, Option<&SpotLight>, Option<&PointLight>, Option<&ShadowRedraw>), With<LevelShadowSpot>>,
    mut state: Local<CadenceState>,
    mut commands: Commands,
) {
    if lights.is_empty() {
        state.sets.clear();
        return;
    }
    let state = &mut *state;
    let turn_slot = round_robin(&mut state.frame, &mut state.turn);
    // the casters that can matter: visible, as a sphere
    let boxes: Vec<(Entity, Vec3, f32, bool, Option<&SkinnedMesh>)> = casters
        .iter()
        .filter(|(_, _, _, v, _)| v.get())
        .map(|(e, gt, aabb, _, skin)| {
            let half = gt.affine().matrix3.abs() * aabb.half_extents;
            (e, Vec3::from(gt.affine().transform_point3a(aabb.center)), half.length() + CASTER_MARGIN, gt.is_changed(), skin)
        })
        .collect();
    let mut live: Vec<Entity> = Vec::with_capacity(lights.iter().len());
    for (light, t, spot, point, current) in &lights {
        live.push(light);
        let (mut set, mut moved) = (0u64, false);
        for &(e, c, r, own_changed, skin) in &boxes {
            let inside = match (spot, point) {
                (Some(s), _) => sphere_touches_cone(t.translation, t.forward().as_vec3(), s.outer_angle, s.range, c, r),
                (_, Some(p)) => c.distance(t.translation) <= p.range + r,
                _ => false,
            };
            if !inside {
                continue;
            }
            // an order-free sum of per-caster hashes: the set, not its order
            let mut h = DefaultHasher::new();
            e.hash(&mut h);
            set = set.wrapping_add(h.finish());
            if !moved {
                moved = own_changed || skin.is_some_and(|s| s.joints.iter().any(|j| changed_joints.contains(*j)));
            }
        }
        let set_changed = state.sets.insert(light, set) != Some(set);
        let slot_turn = turn_slot.is_some_and(|s| fade.entries.iter().position(|x| x.entity == Some(light)) == Some(s));
        let want = cadence.0 == 0 || set_changed || (moved && cadence.0 != 2) || slot_turn || current.is_none();
        if current.map(|c| c.0) != Some(want) {
            commands.entity(light).insert(ShadowRedraw(want));
        }
    }
    state.sets.retain(|e, _| live.contains(e));
}

/// What the render world keeps between frames: the signature of each view, and the counts of the log.
#[derive(Default)]
pub struct Gate {
    sigs: HashMap<Entity, u64>,
    binds: u64,
    frames: u32,
    drawn: u32,
    skipped: u32,
}

/// Render world, after `prepare_lights`: gives a shadow view of a point or spot light its schedule (`RootNonCameraView`) when it must
/// be drawn this frame and takes it away when its map can stay as it is.
#[allow(clippy::type_complexity)]
pub fn gate_shadow_views(
    mut commands: Commands,
    views: Query<(Entity, &LightEntity, &ExtractedView, &ShadowView, Has<RootNonCameraView>)>,
    redraws: Query<&ShadowRedraw>,
    cameras: Query<&ViewShadowBindings, With<Camera3d>>,
    mut gate: Local<Gate>,
) {
    // the textures the camera reads: a new one holds nothing, so every map must be drawn again
    let mut h = DefaultHasher::new();
    for b in &cameras {
        b.point_light_depth_texture.id().hash(&mut h);
        b.directional_light_depth_texture.id().hash(&mut h);
    }
    let binds = h.finish();
    let all = binds != gate.binds;
    gate.binds = binds;
    let mut seen: Vec<Entity> = Vec::new();
    for (view, light, extracted, shadow, has_root) in &views {
        let light_entity = match light {
            LightEntity::Point { light_entity, .. } | LightEntity::Spot { light_entity } => *light_entity,
            LightEntity::Directional { .. } => continue,
        };
        seen.push(view);
        let mut h = DefaultHasher::new();
        // Bevy makes a new texture view of the layer every frame (its id changes), the layer is in the name of the pass
        shadow.pass_name.hash(&mut h);
        for v in extracted.world_from_view.to_matrix().to_cols_array().iter().chain(extracted.clip_from_view.to_cols_array().iter()) {
            v.to_bits().hash(&mut h);
        }
        let sig = h.finish();
        let new_view = gate.sigs.insert(view, sig) != Some(sig);
        let flagged = redraws.get(light_entity).map_or(true, |r| r.0);
        let draw = all || new_view || flagged;
        if draw {
            gate.drawn += 1;
            if !has_root {
                commands.entity(view).try_insert(RootNonCameraView(Core3d.intern()));
            }
        } else {
            gate.skipped += 1;
            if has_root {
                commands.entity(view).try_remove::<RootNonCameraView>();
            }
        }
    }
    gate.sigs.retain(|e, _| seen.contains(e));
    gate.frames += 1;
    if gate.frames >= 120 {
        if std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() {
            eprintln!("light-shadow cadence: {} views drawn, {} skipped over {} frames", gate.drawn, gate.skipped, gate.frames);
        }
        gate.frames = 0;
        gate.drawn = 0;
        gate.skipped = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_round_robin_gives_one_slot_every_fifteen_frames_and_wraps_at_twenty() {
        let (mut frame, mut turn) = (0, 0);
        let mut turns = Vec::new();
        for i in 1..=(ROUND_ROBIN_FRAMES as usize * ROUND_ROBIN_SLOTS + ROUND_ROBIN_FRAMES as usize) {
            if let Some(s) = round_robin(&mut frame, &mut turn) {
                turns.push((i, s));
            }
        }
        assert_eq!(turns[0], (15, 0));
        assert_eq!(turns[1], (30, 1));
        assert_eq!(turns[19], (300, 19));
        assert_eq!(turns[20], (315, 0), "wraps");
    }
}
