//! How much of the level is drawn around the fight: only the ground platform, or the whole room (docs/tech/decor.md).
//!
//! The level layers of a phase are one flat list of model instances (`boss1` is 412 BG instances and 8 shared groups,
//! no sub-layer for "the floor"), so the platform cannot be read from a layer name. The rule is geometric and written
//! down here. `ArenaOnly` draws the platform whole, up to its own edge (user ruling R19, correction), mesh by mesh
//! ([`apply`]): a mesh is part of the platform when it has a vertex inside the death wall circle of the sim (the `arena`
//! of the phase: centre and radius), does not hang above the platform (its lowest point is not higher than
//! [`PLATFORM_HEIGHT`]) and does not reach farther from the centre than the platform itself. The platform edge is read
//! from the data: the farthest vertex of the meshes that sit at the ground plane (their top within [`PLATFORM_HEIGHT`]
//! of it) and touch the circle: floors, teeth, rims, side arms, and the gears and pits under them. A mesh of the
//! platform is drawn whole, with no cut; what sits under it and shows through its openings stays. A large outer ring
//! or a dome reaches far beyond that edge (its box covers the centre, its few vertices there do not make it platform),
//! the ceiling hangs above, the room is farther: they go. Lights are never dropped: the level lights are data of the
//! level and keep lighting the platform in both modes. Under `ArenaOnly` the platform is held still: `anim` moves no node.

use std::collections::HashMap;

use bevy::camera::primitives::Aabb;
use bevy::prelude::*;
use xivsim_render::bg::{BgMesh, BgPlace};

use super::anim::NodeHidden;

/// What the level draws around the fight. Hot-switchable (change the resource); `--decor arena|full` sets it at start.
/// The settings screen binds to this resource (`ResMut<Decor>`), it has no entry there yet.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decor {
    /// the ground platform and what the fight needs (floor, ring towers); the room around it is hidden
    ArenaOnly,
    /// the whole room as the level layers of the phase place it
    #[default]
    FullRoom,
}

impl Decor {
    pub fn from_flag(arena_only: bool) -> Decor {
        if arena_only {
            Decor::ArenaOnly
        } else {
            Decor::FullRoom
        }
    }
}

/// Platform instances sit within this many yalms of the ground plane (game y = 0): floors at 0, ring towers at 0,
/// ceiling pieces from 17 y up, pit and wall pieces at -1 y and below.
pub const PLATFORM_HEIGHT: f32 = 1.5;

/// Is a world-space box entirely beyond the horizontal disc `(centre x z, radius)`? The box is the `Aabb` of a mesh
/// moved by its `GlobalTransform` (conservative for a rotated mesh: the box of the box).
fn box_outside(aabb: &Aabb, gt: &GlobalTransform, centre: Vec2, r: f32) -> bool {
    let c = gt.affine().transform_point3a(aabb.center);
    let m = gt.affine().matrix3;
    let h = m.x_axis.abs() * aabb.half_extents.x + m.y_axis.abs() * aabb.half_extents.y + m.z_axis.abs() * aabb.half_extents.z;
    let dx = ((c.x - centre.x).abs() - h.x).max(0.0);
    let dz = ((c.z - centre.y).abs() - h.z).max(0.0);
    dx * dx + dz * dz > r * r
}

/// What the platform rule reads of a mesh, in world space.
#[derive(Clone, Copy)]
pub struct MeshStat {
    /// transform and disc the numbers were made for (a change redoes them)
    at: (bevy::math::Affine3A, Vec2, f32),
    /// some vertex lies inside the disc
    in_disc: bool,
    /// the box of the mesh encloses the disc centre: a ring around the arena (the gold outer ring of P3's platform has no
    /// vertex inside the death wall circle, it lies between it and the platform edge)
    around: bool,
    /// farthest vertex from the disc centre (horizontal)
    reach: f32,
    bottom: f32,
    top: f32,
}

fn mesh_stat(aabb: &Aabb, gt: &GlobalTransform, mesh: Option<&Mesh>, centre: Vec2, r: f32) -> MeshStat {
    let c = gt.affine().transform_point3a(aabb.center);
    let m = gt.affine().matrix3;
    let h = m.x_axis.abs() * aabb.half_extents.x + m.y_axis.abs() * aabb.half_extents.y + m.z_axis.abs() * aabb.half_extents.z;
    let mut s = MeshStat { at: (gt.affine(), centre, r), in_disc: !box_outside(aabb, gt, centre, r), around: (c.x - centre.x).abs() <= h.x && (c.z - centre.y).abs() <= h.z, reach: 0.0, bottom: c.y - h.y, top: c.y + h.y };
    // the box gives the reach when the vertices are not readable; else the vertices
    s.reach = ((c.x - centre.x).abs() + h.x).hypot((c.z - centre.y).abs() + h.z);
    if !s.in_disc {
        return s;
    }
    if let Some(pos) = mesh.and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION)).and_then(|a| a.as_float3()) {
        let a = gt.affine();
        let (mut inside, mut far2) = (false, 0.0f32);
        for p in pos {
            let w = a.transform_point3(Vec3::from(*p));
            let d2 = (w.x - centre.x).powi(2) + (w.z - centre.y).powi(2);
            inside |= d2 <= r * r;
            far2 = far2.max(d2);
        }
        s.in_disc = inside;
        s.reach = far2.sqrt();
    }
    s
}

/// The platform edge [`apply`] measured (yalms from the arena centre), `None` outside `Decor::ArenaOnly`.
#[derive(Resource, Default)]
pub struct PlatformEdge(Option<f32>);

/// The instance id of the sky group the shown phase declares for itself (`[arena_only_sky]` of its `decor.toml` naming its own
/// phase): its effects are the sky, not the room. A sky taken from another phase is drawn by `fx` instead.
fn sky_group_of(arena: &super::ArenaState) -> Option<u32> {
    let p = arena.shown_phase.as_deref()?;
    arena.borrowed_sky(p).filter(|(from, _, _)| from == p).map(|(_, g, _)| g)
}

/// Under `Decor::ArenaOnly`, switches off the level effects that lie beyond the platform (the blue lightning ring of P1:
/// `levelfx.rs`, same rule as the meshes), on top of what the group timelines started or stopped. Written to
/// [`super::LevelSwitch`], which the effect sync reads; `Decor::FullRoom` leaves the timelines' state as it is.
pub fn hide_level_fx(edge: Res<PlatformEdge>, arena: Res<super::ArenaState>, mut switch: ResMut<super::LevelSwitch>) {
    let mut want: std::collections::BTreeMap<_, _> = arena.anim.as_ref().map(|r| r.vfx.clone()).unwrap_or_default();
    if let (Some(e), Some(r), Some(plan)) = (edge.0, arena.decor_radius, arena.shown_phase.as_ref().and_then(|p| arena.plans.get(p))) {
        // the sky group the phase's `decor.toml` declares (`[arena_only_sky]` of the phase itself): its effects are the sky,
        // not the room, whatever their extent (a dome of clouds reaches far beyond the platform)
        let sky_group = sky_group_of(&arena);
        for fx in plan.level_fx.iter() {
            if sky_group.is_some_and(|g| fx.key.1.last() == Some(&g)) {
                continue;
            }
            if fx.on_platform(arena.decor_center, r, e, PLATFORM_HEIGHT) == Some(false) {
                want.insert(fx.key.clone(), false);
            }
        }
    }
    if switch.on != want {
        switch.on = want;
    }
}

static EVERY_FRAME: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
/// Time spent in [`apply`] since the last [`take_cost`], in nanoseconds (read by the `XIVSIM_PERF` line).
static COST_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Cost(bevy::platform::time::Instant);

impl Drop for Cost {
    fn drop(&mut self) {
        COST_NS.fetch_add(self.0.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Milliseconds spent in [`apply`] since the last call.
pub fn take_cost() -> f64 {
    COST_NS.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / 1e6
}

/// Applies [`Decor`] to the model instances of the level (also to the ones just spawned); a model a timeline hid
/// ([`NodeHidden`], `C019`, `ObSetEnable` 0) stays hidden in both modes. Under `ArenaOnly` the test is made per mesh,
/// because one model can hold the platform and its room together (the floor model of P1 carries the room shell): a mesh
/// is drawn whole when it has a vertex inside the death wall circle of the sim ([`ArenaState`] `decor_radius` /
/// `decor_center`), its lowest point is not higher than [`PLATFORM_HEIGHT`], and it does not reach farther than the
/// platform edge (module doc). Vertex scans are cached per mesh entity.
///
/// Nothing is done on a frame where nothing it reads changed (docs/tech/perf-decor.md): it runs through every instance
/// when the mode, the arena (radius, centre), the set of instances, a mesh box or a timeline's hiding changed, and under
/// `ArenaOnly` it redoes only the meshes whose transform moved (the level animates), going through every instance again
/// only when that moves the platform edge.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn apply(
    decor: Res<Decor>,
    arena: Res<super::ArenaState>,
    mut platform_edge: ResMut<PlatformEdge>,
    mut places: Query<(&mut Visibility, Has<NodeHidden>, Option<&Children>), (With<BgPlace>, Without<BgMesh>)>,
    mut meshes: Query<(Entity, Option<&Aabb>, &GlobalTransform, &Mesh3d, &mut Visibility), (With<BgMesh>, Without<BgPlace>)>,
    (new_places, new_boxes, moved, hid, mut shown): (
        Query<(), Added<BgPlace>>,
        Query<(), (With<BgMesh>, Added<Aabb>)>,
        Query<Entity, (With<BgMesh>, Changed<GlobalTransform>)>,
        Query<(), Added<NodeHidden>>,
        RemovedComponents<NodeHidden>,
    ),
    assets: Res<Assets<Mesh>>,
    kinds: Query<(Has<MeshMaterial3d<xivsim_render::bg::ShaftMaterial>>, Has<MeshMaterial3d<xivsim_render::bg::VfogMaterial>>, Has<MeshMaterial3d<xivsim_render::bg::WaterMaterial>>), With<BgMesh>>,
    gfx: Option<Res<xivsim_render::bg::gfx::DecorGfx>>,
    mut cache: Local<HashMap<Entity, MeshStat>>,
    mut last: Local<Option<(Decor, f32, Vec2, f32)>>,
    mut last_gfx: Local<Option<xivsim_render::bg::gfx::DecorGfx>>,
) {
    let Some(r) = arena.decor_radius else { return };
    let _cost = Cost(bevy::platform::time::Instant::now());
    let arena_only = *decor == Decor::ArenaOnly;
    let centre = arena.decor_center;
    // the video settings "light shafts", "fog" and "water" switch the shaft, the volumetric fog and the water meshes of the level
    let gfx = gfx.as_deref().copied().unwrap_or_default();
    let gfx_changed = *last_gfx != Some(gfx);
    *last_gfx = Some(gfx);
    let all = gfx_changed || last.is_none_or(|l| (l.0, l.1, l.2) != (*decor, r, centre)) || !new_places.is_empty() || !new_boxes.is_empty() || !hid.is_empty() || shown.read().count() > 0;
    // measurement switch (perf.rs): every frame goes through every instance, which is what this did before
    let all = all || *EVERY_FRAME.get_or_init(|| std::env::var("XIVSIM_PERF_DECOR_EACH_FRAME").is_ok_and(|v| v == "1"));
    let moved: Vec<Entity> = if arena_only && !all { moved.iter().collect() } else { Vec::new() };
    if !all && moved.is_empty() {
        return;
    }
    // stats of the meshes, then the platform edge: the farthest vertex among the meshes that sit at the ground plane
    // (top within PLATFORM_HEIGHT of it) and touch the circle
    let mut edge = r;
    if arena_only {
        let stat = |e: Entity, aabb: Option<&Aabb>, gt: &GlobalTransform, m: &Mesh3d, cache: &mut HashMap<Entity, MeshStat>| {
            let Some(aabb) = aabb else { return };
            if !cache.get(&e).is_some_and(|s| s.at == (gt.affine(), centre, r)) {
                cache.insert(e, mesh_stat(aabb, gt, assets.get(&m.0), centre, r));
            }
        };
        if all {
            // the meshes of a level that is gone leave the cache
            let mut seen = HashMap::with_capacity(cache.len());
            for (e, aabb, gt, m, _) in meshes.iter() {
                stat(e, aabb, gt, m, &mut cache);
                if let Some(s) = cache.get(&e) {
                    seen.insert(e, *s);
                }
            }
            *cache = seen;
        } else {
            for &e in &moved {
                if let Ok((e, aabb, gt, m, _)) = meshes.get(e) {
                    stat(e, aabb, gt, m, &mut cache);
                }
            }
        }
        for s in cache.values() {
            if s.in_disc && s.top.abs() <= PLATFORM_HEIGHT {
                edge = edge.max(s.reach);
            }
        }
    }
    let measured = arena_only.then_some(edge);
    if platform_edge.0 != measured {
        platform_edge.0 = measured;
    }
    let keep = |e: Entity, aabb: Option<&Aabb>, cache: &HashMap<Entity, MeshStat>| {
        let (shaft, vfog, water) = kinds.get(e).unwrap_or((false, false, false));
        // the water is the room's, not the platform's: gone under `ArenaOnly` (its video setting, `gfx.water`, is also
        // cleared there by `ui::video::apply_gfx`, which stops the copies of the scene it reads)
        if (shaft && !gfx.shafts) || (vfog && !gfx.fog.depth_passes()) || (water && (!gfx.water || arena_only)) {
            return false;
        }
        match (arena_only, aabb.and(cache.get(&e))) {
            (false, _) | (_, None) => true, // box not computed yet: shown until it is
            (true, Some(s)) => (s.in_disc || s.around) && s.bottom <= PLATFORM_HEIGHT && s.reach <= edge,
        }
    };
    let set = |vis: &mut Mut<Visibility>, keep: bool| {
        let want = if keep { Visibility::Inherited } else { Visibility::Hidden };
        if **vis != want {
            **vis = want;
        }
    };
    let whole = all || last.is_none_or(|l| l.3 != edge);
    *last = Some((*decor, r, centre, edge));
    if !whole {
        // only some meshes moved and the edge did not: their own test is all that can have changed
        for e in moved {
            if let Ok((e, aabb, _, _, mut mvis)) = meshes.get_mut(e) {
                set(&mut mvis, keep(e, aabb, &cache));
            }
        }
        return;
    }
    for (mut vis, hidden, children) in &mut places {
        set(&mut vis, !hidden);
        for e in children.into_iter().flat_map(|c| c.iter()) {
            let Ok((_, aabb, _, _, mut mvis)) = meshes.get_mut(e) else { continue };
            set(&mut mvis, keep(e, aabb, &cache));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The switch is hot: changing the resource hides / shows the instances on the next frame, and instances spawned
    /// later (a phase change) follow the current value.
    #[test]
    fn switching_hides_the_room_and_keeps_the_platform() {
        let mut app = App::new();
        app.insert_resource(Decor::FullRoom).insert_resource(super::super::ArenaState { decor_radius: Some(20.0), ..Default::default() }).init_resource::<PlatformEdge>().add_systems(Update, apply);
        let floor = app.world_mut().spawn((BgPlace { radius: 0.0, y: 0.0 }, Visibility::Inherited)).id();
        app.init_resource::<Assets<Mesh>>();
        let wall = app.world_mut().spawn((BgPlace { radius: 42.0, y: -1.0 }, Visibility::Inherited)).id();
        // the test is per mesh: the visibility read is the one of the mesh entity
        let boxed = |app: &mut App, parent: Entity, x: f32, y: f32| {
            app.world_mut().spawn((Mesh3d(Handle::default()), BgMesh, Visibility::Inherited, Aabb::from_min_max(Vec3::new(-2.0, -0.1, -2.0), Vec3::new(2.0, 0.1, 2.0)), GlobalTransform::from_xyz(x, y, 0.0), ChildOf(parent))).id()
        };
        let wall_m = boxed(&mut app, wall, 42.0, 0.0); // entirely beyond the circle
        let rim = app.world_mut().spawn((BgPlace { radius: 21.0, y: 0.0 }, Visibility::Inherited)).id();
        let rim_m = boxed(&mut app, rim, 21.0, 0.0); // straddles the circle (19..23): kept whole
        app.update();
        let vis = |app: &App, e: Entity| *app.world().get::<Visibility>(e).unwrap();
        assert_eq!(vis(&app, rim_m), Visibility::Inherited);
        assert_eq!(vis(&app, wall_m), Visibility::Inherited);
        *app.world_mut().resource_mut::<Decor>() = Decor::ArenaOnly;
        app.update();
        assert_eq!(vis(&app, floor), Visibility::Inherited);
        assert_eq!(vis(&app, wall_m), Visibility::Hidden);
        assert_eq!(vis(&app, rim_m), Visibility::Inherited);
        // a model hidden by a timeline stays hidden whatever the mode
        let hid = app.world_mut().spawn((BgPlace { radius: 0.0, y: 0.0 }, Visibility::Inherited, NodeHidden)).id();
        let later = app.world_mut().spawn((BgPlace { radius: 30.0, y: 10.0 }, Visibility::Inherited)).id();
        let later_m = boxed(&mut app, later, 0.0, 18.0); // above the platform and inside the circle: the ceiling
        app.update();
        assert_eq!(vis(&app, later_m), Visibility::Hidden);
        assert_eq!(vis(&app, hid), Visibility::Hidden);
        *app.world_mut().resource_mut::<Decor>() = Decor::FullRoom;
        app.update();
        assert_eq!(vis(&app, wall_m), Visibility::Inherited);
        assert_eq!(vis(&app, later_m), Visibility::Inherited);
    }

    #[test]
    fn toggle_and_flag() {
        assert_eq!(Decor::from_flag(true), Decor::ArenaOnly);
        assert_eq!(Decor::default(), Decor::FullRoom);
    }
}
