//! Shadow slots of the level lights: which lights carry a shadow map, and the Bevy spot lights that render them.
//!
//! The rule of the game (`docs/tech/npc-re/chara-visibility-exe.md` section 0 quater A, function `1402bcce0`):
//! - a light that can take a slot has byte `+0x5a` of its instance non-zero (bit `0x04` of the engine light);
//! - the lights of types 2 to 5 inside the camera frustum (box against the six planes) are ranked by a key, the distance
//!   from the camera to the light's box (negative inside the box: minus the smallest distance to a face, divided by the weight
//!   `+0x68`; outside: the distance times that weight), nearest first;
//! - walking that order, a light that can take a slot and whose key is under the limit gets one, until the ceiling of the
//!   quality option (`ShadowLightValidType`: 8, 14 or 20 lights) is reached; the rest of the flagged lights get none.
//!
//! Not read from the exe, hence chosen here (marked `[choisi]`): the box of a light (the engine's is in the light object, not
//! read; here the tight box of the point's sphere or of the spot's cone cut at its range) and the two constants of the inside
//! branch (taken as 1 and "weight under 1e-3 puts the light first"). The limit is 75 ([`KEY_LIMIT`]). Every model projects into
//! the maps (no class is excluded by the exe).
//!
//! Spots get one map each: a Bevy `SpotLight` (intensity 0, it lights nothing, the level shaders do the lighting) standing at the
//! light with its axis and outer angle. The level shader (`bg.wesl`, `slot_visibility`) finds the Bevy index of each by position and
//! multiplies the light's share by the map's visibility. Points get a Bevy `PointLight` (a cube map) the same way: the game gives a
//! point an omnidirectional map too (`pointlighting.shpk`: `g_OmniShadowParam` with four view-projection matrices and four atlas
//! rectangles per light, a static and a dynamic map, an index table), here Bevy's cube instead `[choisi]`. A light whose cone (or
//! sphere) holds no caster has its map switched off (`switch_empty_maps`).

use bevy::camera::primitives::{Aabb, Frustum};
use bevy::light::NotShadowCaster;
use bevy::math::Affine3A;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::lights::EngineLight;
use super::LevelLighting;
use crate::model::material::XivMaterial;

/// Distance limit of the slot admission: `min(manager + 0x34, DAT_14215ac98)` of `1402bcce0`; the manager's constructor
/// (`1402bbcd0`) sets `+0x34` to 75 (and `+0x30`), `DAT_14215ac98` is 200, so the limit is 75 as long as nothing writes `+0x34`
/// (`docs/tech/npc-re/chara-lighting-exe.md` 0 quinquies B). The key is the distance from the camera to the light's box.
pub const KEY_LIMIT: f32 = 75.0;
/// Lower bound of the weight under which the engine ranks an inside light first (`DAT_14212aecc` not read) `[choisi]`.
pub const MIN_WEIGHT: f32 = 1e-3;
/// Slots of the quality options of the game (`ShadowLightValidType` 0, 1, 2).
pub const GAME_CEILINGS: [usize; 3] = [8, 14, 20];

/// Ceiling of the shadow maps of the level lights, from the video setting (0 = none). Written by the app.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightShadowCap(pub u8);

/// A light that may take a slot, in the Bevy frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// instance id in the LGB (journal only)
    pub id: u32,
    pub light_type: i32,
    pub pos: [f32; 3],
    pub axis: [f32; 3],
    pub range: f32,
    /// cosine of the half outer angle (spot)
    pub cos_outer: f32,
    pub weight: f32,
}

impl Candidate {
    /// `None` unless the light is a point or a spot with byte `+0x5a` set.
    pub fn from_engine(l: &EngineLight, offset: [f32; 3]) -> Option<Candidate> {
        if !l.shadow_slot || !matches!(l.light_type, 2 | 3) {
            return None;
        }
        let p = l.position;
        Some(Candidate {
            id: l.instance_id,
            light_type: l.light_type,
            pos: [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]],
            axis: l.axis,
            range: l.range,
            cos_outer: l.cos_outer,
            weight: l.rank_weight,
        })
    }

    /// Spots and points get a map (a spot: one view; a point: a cube of six, the game's omnidirectional map is a set of four
    /// projections in an atlas, `pointlighting.shpk` `g_OmniShadowParam`, `[choisi]` as Bevy's cube).
    pub fn has_map(&self) -> bool {
        matches!(self.light_type, 2 | 3)
    }

    pub fn is_spot(&self) -> bool {
        self.light_type == 3
    }

    /// Box of the light `[choisi]`: the sphere of a point; for a spot the apex and the circle at the end of the range.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (p, r) = (self.pos, self.range);
        let half = self.cos_outer.clamp(-1.0, 1.0).acos();
        if self.light_type != 3 || half >= 1.5 {
            return (p.map(|v| v - r), p.map(|v| v + r));
        }
        let a = self.axis;
        let base = [p[0] + a[0] * r, p[1] + a[1] * r, p[2] + a[2] * r];
        let rb = r * half.tan();
        let mut lo = p;
        let mut hi = p;
        for i in 0..3 {
            let e = rb * (1.0 - a[i] * a[i]).max(0.0).sqrt();
            lo[i] = lo[i].min(base[i] - e);
            hi[i] = hi[i].max(base[i] + e);
        }
        (lo, hi)
    }
}

/// The ranking key of the engine for a box and a camera position.
pub fn rank_key(lo: [f32; 3], hi: [f32; 3], cam: [f32; 3], weight: f32) -> f32 {
    let inside = (0..3).all(|i| cam[i] >= lo[i] && cam[i] <= hi[i]);
    if inside {
        let face = (0..3).map(|i| (cam[i] - lo[i]).min(hi[i] - cam[i])).fold(f32::MAX, f32::min);
        if weight < MIN_WEIGHT {
            return f32::MIN;
        }
        return -face / weight;
    }
    let d: f32 = (0..3).map(|i| (lo[i] - cam[i]).max(0.0).max(cam[i] - hi[i]).powi(2)).sum::<f32>().sqrt();
    d * weight
}

/// The candidates (indices) that get a shadow map, in slot order (nearest first): `cands` in the frustum are ranked, the first
/// `ceiling` ranked lights whose key is under [`KEY_LIMIT`] and that can take a slot hold one; of those, the spots and the points
/// get a map. The second value is how many of the held slots went to lights with no map (none today: types 2 and 3 only).
pub fn select(cands: &[Candidate], cam: [f32; 3], ceiling: usize, in_view: impl Fn(&[f32; 3], &[f32; 3]) -> bool) -> (Vec<usize>, usize) {
    let mut ranked: Vec<(f32, usize)> = cands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let (lo, hi) = c.bounds();
            in_view(&lo, &hi).then(|| (rank_key(lo, hi, cam, c.weight), i))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut spots = Vec::new();
    let mut points = 0;
    for (key, i) in ranked.into_iter().take_while(|(k, _)| *k < KEY_LIMIT).take(ceiling) {
        let _ = key;
        if cands[i].has_map() {
            spots.push(i);
        } else {
            points += 1;
        }
    }
    (spots, points)
}

/// Does a level model cast into the shadow maps of the level lights? Byte `+0x52` of its instance (`chara-visibility-exe.md` 0 quater A,
/// loader `14073f7d0`): 1 casts, 0 does not, 2 leaves the constructor's value (`1404525a0` starts at "casts"), so casts. The `.mdl`
/// flag `LightShadowDisabled` is combined with it by the game (`140453978`) but its byte is not identified here (every TEA model
/// carries `flags1` = 0x04, so it changes nothing there): not applied.
pub fn decor_casts_light_shadow(byte_0x52: u8) -> bool {
    byte_0x52 != 0
}

/// A Bevy spot light standing for a level light that holds a shadow map.
#[derive(Component)]
pub struct LevelShadowSpot;

/// Ceiling in lights for a video setting: 0 off, 1 low = the game's 8, 3 medium = its 14, anything else (2, high) = its 20
/// (`GAME_CEILINGS`, the three `ShadowLightValidType`); lowered on the web where the cost was not measured.
pub fn ceiling_of(setting: u8) -> usize {
    let n = match setting {
        0 => 0,
        1 => GAME_CEILINGS[0],
        3 => GAME_CEILINGS[1],
        _ => GAME_CEILINGS[2],
    };
    if cfg!(target_arch = "wasm32") {
        n.min(4)
    } else {
        n
    }
}

/// Duration of the linear ramp of a light's shadow at the entry into / the exit from the slots: the light manager's `+0x40`
/// (`1402bbcd0` sets 0.4), `dt' = frame time / 0.4` (`1402bcce0`, `chara-lighting-exe.md` 0 quinquies B).
pub const FADE_SECONDS: f32 = 0.4;
/// Slots of the game in all (held lights and ghosts): a leaving light stays as a ghost only while one is free.
pub const GAME_SLOTS: usize = 20;

/// One slot: a level light (index in `LevelLighting::shadow_cands`) with the fade value `fd` of the game (`L+0x118`: 1 = no shadow,
/// 0 = the whole shadow; the shader applies `1 - fd`), held by the ranking or a ghost on its way out.
#[derive(Clone, Debug, PartialEq)]
pub struct FadeEntry {
    pub cand: usize,
    pub fd: f32,
    pub held: bool,
    pub entity: Option<Entity>,
}

/// The slots in order of entry, and the generation of the level lighting they belong to.
#[derive(Resource, Default)]
pub struct ShadowFade {
    pub entries: Vec<FadeEntry>,
    pub generation: u32,
    /// the last set of held lights written to the journal
    pub logged: Vec<usize>,
    /// the slot count last written to the journal
    pub logged_n: usize,
}

/// One frame of the ramps (`1402bcce0`): `dt` is the fraction of the ramp the frame covers (`frame time / FADE_SECONDS`), `want` the
/// ranked lights that get a map. A held light's `fd` falls to 0 (a new one starts at 1: no shadow at creation); a light that leaves
/// stays as a ghost while `fd + dt < 1` and a slot is free (`max_total`), its `fd` rising to 1, then goes; with no room it goes at once.
/// Returns whether the slots (set, order or any value) changed, and the entities of the entries that went.
pub fn step_fade(entries: &mut Vec<FadeEntry>, want: &[usize], dt: f32, max_total: usize) -> (bool, Vec<Entity>) {
    let before = entries.clone();
    for e in entries.iter_mut() {
        e.held = want.contains(&e.cand);
    }
    for &w in want {
        if !entries.iter().any(|e| e.cand == w) {
            entries.push(FadeEntry { cand: w, fd: 1.0, held: true, entity: None });
        }
    }
    let mut gone = Vec::new();
    let mut kept = 0;
    let held = entries.iter().filter(|e| e.held).count();
    entries.retain_mut(|e| {
        let keep = if e.held {
            e.fd = (e.fd - dt).max(0.0);
            true
        } else if e.fd + dt < 1.0 && held + kept < max_total {
            e.fd += dt;
            kept += 1;
            true
        } else {
            false
        };
        if !keep {
            gone.extend(e.entity);
        }
        keep
    });
    (*entries != before, gone)
}

/// Every frame: ranks the candidates for the active camera, steps the ramps of the slots, and when they change creates / removes the
/// Bevy lights and rewrites the light buffer (the slot of each light, the table of their positions and their shadow strengths).
#[allow(clippy::too_many_arguments)]
pub fn update_shadow_spots(
    cap: Res<LightShadowCap>,
    time: Res<Time<Real>>,
    mut fade: ResMut<ShadowFade>,
    mut lighting: ResMut<LevelLighting>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    cameras: Query<(&Camera, &GlobalTransform, &Frustum), With<Camera3d>>,
    spots: Query<Entity, With<LevelShadowSpot>>,
    mut commands: Commands,
) {
    let ceiling = lighting.preview_shadow_limit.unwrap_or_else(|| ceiling_of(cap.0));
    let mut want: Vec<usize> = Vec::new();
    if ceiling > 0 && !lighting.shadow_cands.is_empty() {
        if let Some((_, t, f)) = cameras.iter().find(|(c, _, _)| c.is_active) {
            let cam = t.translation().to_array();
            let in_view = |lo: &[f32; 3], hi: &[f32; 3]| {
                let (lo, hi) = (Vec3::from(*lo), Vec3::from(*hi));
                let aabb = Aabb::from_min_max(lo, hi);
                f.intersects_obb(&aabb, &Affine3A::IDENTITY, true, true)
            };
            want = select(&lighting.shadow_cands, cam, ceiling, in_view).0;
        }
    }
    // a new level: the slots of the earlier one are gone (their Bevy lights are removed below)
    if fade.generation != lighting.shadow_generation {
        fade.generation = lighting.shadow_generation;
        fade.entries.clear();
    }
    let max_total = (if cfg!(target_arch = "wasm32") { ceiling + 2 } else { GAME_SLOTS }).min(GAME_SLOTS);
    let (changed, gone) = step_fade(&mut fade.entries, &want, time.delta_secs() / FADE_SECONDS, max_total);
    for e in gone {
        commands.entity(e).despawn();
    }
    if std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() && fade.entries.len() != fade.logged_n {
        fade.logged_n = fade.entries.len();
        let s: Vec<String> = fade.entries.iter().map(|e| format!("{}{}:{:.2}", if e.held { "" } else { "ghost " }, lighting.shadow_cands.get(e.cand).map_or(0, |c| c.id), 1.0 - e.fd)).collect();
        eprintln!("light-shadow ramps ({:.3} s): {} slots [id:strength] {}", time.elapsed_secs(), s.len(), s.join(" "));
    }
    let known: Vec<Entity> = fade.entries.iter().filter_map(|e| e.entity).collect();
    for e in &spots {
        if !known.contains(&e) {
            commands.entity(e).despawn();
        }
    }
    // no level map (ceiling 0): the directional map serves the brightest spot, as before the level maps; with maps it does not
    let sun_path = ceiling == 0 && !lighting.weather.directional_shadows;
    let path_changed = lighting.sun_path != sun_path;
    if path_changed {
        lighting.sun_path = sun_path;
    }
    if !path_changed && !changed && fade.entries.iter().all(|e| e.entity.is_some()) && lighting.shadow_slots.len() == fade.entries.len() {
        return;
    }
    if std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() && want != fade.logged {
        fade.logged = want.clone();
        let cam = cameras.iter().find(|(c, _, _)| c.is_active).map(|(_, t, _)| t.translation());
        eprintln!("light-shadow slots at camera {:?}: {} lights, limit {KEY_LIMIT}", cam, want.len());
        for &i in &want {
            let c = &lighting.shadow_cands[i];
            let (lo, hi) = c.bounds();
            let key = cam.map(|p| rank_key(lo, hi, p.to_array(), c.weight));
            eprintln!("light-shadow slot: id {} cand {i} type {} pos {:?} axis {:?} range {:.1} cos_outer {:.3} weight {:.2} key {:?}", c.id, c.light_type, c.pos, c.axis, c.range, c.cos_outer, c.weight, key);
        }
    }
    for e in fade.entries.iter_mut().filter(|e| e.entity.is_none()) {
        let c = &lighting.shadow_cands[e.cand];
        e.entity = Some(if !c.is_spot() {
            commands
                .spawn((
                    LevelShadowSpot,
                    PointLight { intensity: 0.0, range: c.range, shadow_maps_enabled: true, ..default() },
                    Transform::from_translation(Vec3::from(c.pos)),
                ))
                .id()
        } else {
            let half = c.cos_outer.clamp(-1.0, 1.0).acos().clamp(0.05, std::f32::consts::FRAC_PI_2 - 0.01);
            commands
                .spawn((
                    LevelShadowSpot,
                    SpotLight {
                        // it lights nothing: the shaders of the level and of the models do their own lighting, the map is what is read
                        intensity: 0.0,
                        range: c.range,
                        shadow_maps_enabled: true,
                        outer_angle: half,
                        inner_angle: half * 0.5,
                        ..default()
                    },
                    Transform::from_translation(Vec3::from(c.pos)).looking_to(Vec3::from(c.axis), Vec3::Y),
                ))
                .id()
        });
    }
    let detail = lighting.detail;
    lighting.shadow_slots = fade.entries.iter().map(|e| e.cand).collect();
    lighting.shadow_strength = fade.entries.iter().map(|e| 1.0 - e.fd).collect();
    lighting.refresh_lights(detail, &mut buffers);
}

/// Slack on a caster's bounds (m): the boxes and transforms read are those of the last frame.
pub const CASTER_MARGIN: f32 = 0.5;

/// Does a sphere touch the cone (apex `p`, unit axis `a`, half angle `half`, length `range`)? Conservative: never false for a
/// sphere that touches it (the sphere is seen from the apex under the angle `asin(r / d)`, added to the half angle).
pub fn sphere_touches_cone(p: Vec3, a: Vec3, half: f32, range: f32, c: Vec3, r: f32) -> bool {
    let v = c - p;
    let d = v.length();
    if d <= r {
        return true;
    }
    if d > range / half.cos().max(0.05) + r {
        return false;
    }
    let along = v.dot(a);
    let angle = (along / d).clamp(-1.0, 1.0).acos();
    angle <= half + (r / d).clamp(0.0, 1.0).asin()
}

/// Every frame: a spot light whose cone holds no shadow caster (a model with a shadow pass) has its map switched off: its shadow view
/// is not rendered, and the level shader reads "lit" for a spot without a map (`bg.wesl`, `slot_visibility`), which is what an empty
/// map would give: the image does not change, the views and their draws are saved.
pub fn switch_empty_maps(
    casters: Query<(&GlobalTransform, &Aabb, &InheritedVisibility), (With<MeshMaterial3d<XivMaterial>>, Without<NotShadowCaster>)>,
    mut spots: Query<(&Transform, &mut SpotLight), With<LevelShadowSpot>>,
    mut points: Query<(&Transform, &mut PointLight), With<LevelShadowSpot>>,
) {
    if spots.is_empty() && points.is_empty() {
        return;
    }
    let boxes: Vec<(Vec3, f32)> = casters
        .iter()
        .filter(|(_, _, v)| v.get())
        .map(|(gt, aabb, _)| {
            let m = gt.affine().matrix3.abs();
            let half = m * aabb.half_extents;
            (gt.affine().transform_point3a(aabb.center).into(), half.length() + CASTER_MARGIN)
        })
        .collect();
    for (t, mut light) in &mut spots {
        let (p, a) = (t.translation, t.forward().as_vec3());
        let any = boxes.iter().any(|&(c, r)| sphere_touches_cone(p, a, light.outer_angle, light.range, c, r));
        if light.shadow_maps_enabled != any {
            if std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() {
                eprintln!("light-shadow map {} at {:?}: {} casters in the layer", if any { "on" } else { "off" }, p, boxes.len());
            }
            light.shadow_maps_enabled = any;
        }
    }
    // a point: its sphere (the range) against the casters' spheres
    for (t, mut light) in &mut points {
        let any = boxes.iter().any(|&(c, r)| c.distance(t.translation) <= light.range + r);
        if light.shadow_maps_enabled != any {
            light.shadow_maps_enabled = any;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sphere_touches_a_cone_only_inside_its_angle_and_length() {
        let (p, a) = (Vec3::new(0.0, 10.0, 0.0), Vec3::NEG_Y);
        let half = 20f32.to_radians();
        assert!(sphere_touches_cone(p, a, half, 12.0, Vec3::new(0.0, 2.0, 0.0), 0.5), "on the axis");
        assert!(sphere_touches_cone(p, a, half, 12.0, Vec3::new(2.0, 2.0, 0.0), 0.2), "inside (angle 14 degrees)");
        assert!(!sphere_touches_cone(p, a, half, 12.0, Vec3::new(6.0, 2.0, 0.0), 0.2), "beside (angle 37 degrees)");
        assert!(sphere_touches_cone(p, a, half, 12.0, Vec3::new(6.0, 2.0, 0.0), 3.0), "a large sphere reaches it");
        assert!(!sphere_touches_cone(p, a, half, 12.0, Vec3::new(0.0, 30.0, 0.0), 0.5), "behind the apex");
        assert!(!sphere_touches_cone(p, a, half, 12.0, Vec3::new(0.0, -30.0, 0.0), 0.5), "beyond the range");
    }

    fn spot(pos: [f32; 3], range: f32, deg: f32) -> Candidate {
        Candidate { id: 0, light_type: 3, pos, axis: [0.0, -1.0, 0.0], range, cos_outer: (deg.to_radians() * 0.5).cos(), weight: 1.0 }
    }

    fn point(pos: [f32; 3], range: f32) -> Candidate {
        Candidate { id: 0, light_type: 2, pos, axis: [0.0, 0.0, 1.0], range, cos_outer: -2.0, weight: 1.0 }
    }

    #[test]
    fn keys_are_distances_outside_and_minus_the_nearest_face_inside() {
        assert_eq!(rank_key([0.0; 3], [2.0; 3], [5.0, 1.0, 1.0], 1.0), 3.0);
        assert_eq!(rank_key([0.0; 3], [2.0; 3], [5.0, 1.0, 1.0], 2.0), 6.0);
        assert_eq!(rank_key([0.0; 3], [4.0; 3], [1.0, 2.0, 3.0], 1.0), -1.0);
        assert_eq!(rank_key([0.0; 3], [4.0; 3], [1.0, 2.0, 3.0], 2.0), -0.5);
        assert_eq!(rank_key([0.0; 3], [4.0; 3], [1.0, 2.0, 3.0], 0.0), f32::MIN);
    }

    #[test]
    fn a_spot_box_holds_the_apex_and_the_cone_end() {
        let (lo, hi) = spot([0.0, 10.0, 0.0], 10.0, 90.0).bounds();
        assert!((lo[1] - 0.0).abs() < 1e-3 && (hi[1] - 10.0).abs() < 1e-3);
        assert!((lo[0] + 10.0).abs() < 1e-2 && (hi[0] - 10.0).abs() < 1e-2, "{lo:?} {hi:?}");
    }

    #[test]
    fn the_nearest_lights_take_the_slots_up_to_the_ceiling_points_and_spots_alike() {
        let cands = [spot([0.0, 5.0, 40.0], 4.0, 40.0), point([0.0, 1.0, 10.0], 2.0), spot([0.0, 5.0, 20.0], 4.0, 40.0), spot([0.0, 5.0, 30.0], 4.0, 40.0)];
        let (maps, none) = select(&cands, [0.0, 2.0, 0.0], 3, |_, _| true);
        // ranked: point (10), spot 20, spot 30, spot 40: three slots are the point and the two nearest spots
        assert_eq!((maps, none), (vec![1, 2, 3], 0));
        let (maps, _) = select(&cands, [0.0, 2.0, 0.0], 8, |_, _| true);
        assert_eq!(maps, vec![1, 2, 3, 0]);
        let (maps, _) = select(&cands, [0.0, 2.0, 0.0], 8, |lo, _| lo[2] < 25.0);
        assert_eq!(maps, vec![1, 2]);
        let far = [spot([0.0, 5.0, 400.0], 4.0, 40.0)];
        assert!(select(&far, [0.0, 2.0, 0.0], 8, |_, _| true).0.is_empty(), "beyond the limit");
    }

    fn run(entries: &mut Vec<FadeEntry>, want: &[usize], frames: usize, dt: f32, max_total: usize) {
        for _ in 0..frames {
            step_fade(entries, want, dt, max_total);
        }
    }

    #[test]
    fn a_light_enters_with_a_linear_ramp_of_four_tenths_of_a_second() {
        // 10 frames of 0.04 s = 0.4 s: the shadow goes from nothing (fd 1) to whole (fd 0) in 10 steps
        let dt = 0.04 / FADE_SECONDS;
        let mut e = Vec::new();
        step_fade(&mut e, &[3], dt, GAME_SLOTS);
        assert!((e[0].fd - 0.9).abs() < 1e-5, "first frame: the shadow starts at 0.1");
        run(&mut e, &[3], 4, dt, GAME_SLOTS);
        assert!((e[0].fd - 0.5).abs() < 1e-5, "half way after 0.2 s");
        run(&mut e, &[3], 6, dt, GAME_SLOTS);
        assert_eq!(e[0].fd, 0.0);
        let (changed, _) = step_fade(&mut e, &[3], dt, GAME_SLOTS);
        assert!(!changed, "settled: nothing to rewrite");
    }

    #[test]
    fn a_light_that_leaves_stays_as_a_ghost_and_fades_out_without_a_jump() {
        let dt = 0.04 / FADE_SECONDS;
        let mut e = Vec::new();
        run(&mut e, &[3], 12, dt, GAME_SLOTS);
        let mut last = 1.0 - e[0].fd;
        assert_eq!(last, 1.0);
        let mut frames = 0;
        while !e.is_empty() {
            let (_, gone) = step_fade(&mut e, &[], dt, GAME_SLOTS);
            frames += 1;
            if let Some(f) = e.first() {
                let s = 1.0 - f.fd;
                assert!(s < last && last - s < dt + 1e-5, "strength falls by one step at a time: {last} -> {s}");
                last = s;
            }
            let _ = gone;
            assert!(frames < 20);
        }
        assert!((9..=11).contains(&frames), "gone after about 0.4 s: {frames}");
    }

    #[test]
    fn a_leaving_light_goes_at_once_without_a_free_slot_or_before_it_has_any_shadow() {
        let dt = 0.04 / FADE_SECONDS;
        let mut e = Vec::new();
        run(&mut e, &[1, 2], 12, dt, 2);
        step_fade(&mut e, &[1], dt, 2);
        assert_eq!(e.iter().map(|x| x.cand).collect::<Vec<_>>(), vec![1, 2], "a ghost while a slot is free (2 of 2)");
        step_fade(&mut e, &[1, 3], dt, 2);
        assert_eq!(e.iter().map(|x| x.cand).collect::<Vec<_>>(), vec![1, 3], "no room: the ghost goes at once");
        // a light that has just entered has fd near 1: nothing to fade out
        let mut f = Vec::new();
        step_fade(&mut f, &[5], dt, GAME_SLOTS);
        step_fade(&mut f, &[], 0.5, GAME_SLOTS);
        assert!(f.is_empty());
    }

    #[test]
    fn a_ghost_that_comes_back_resumes_from_where_it_was() {
        let dt = 0.04 / FADE_SECONDS;
        let mut e = Vec::new();
        run(&mut e, &[3], 12, dt, GAME_SLOTS);
        run(&mut e, &[], 4, dt, GAME_SLOTS);
        let fd = e[0].fd;
        assert!((fd - 0.4).abs() < 1e-4);
        step_fade(&mut e, &[3], dt, GAME_SLOTS);
        assert!((e[0].fd - 0.3).abs() < 1e-4 && e[0].held, "back in, falling again from 0.4");
    }

    #[test]
    fn the_limit_is_the_managers_75_not_the_global_200() {
        assert_eq!(KEY_LIMIT, 75.0);
        let near = [spot([0.0, 5.0, 60.0], 4.0, 40.0)];
        assert_eq!(select(&near, [0.0, 2.0, 0.0], 8, |_, _| true).0, vec![0], "key 55 holds a slot");
        let far = [spot([0.0, 5.0, 120.0], 4.0, 40.0)];
        assert!(select(&far, [0.0, 2.0, 0.0], 8, |_, _| true).0.is_empty(), "key 115 does not");
    }

    #[test]
    fn the_decor_byte_0x52_is_one_casts_zero_does_not_two_keeps_the_default() {
        assert!(decor_casts_light_shadow(1) && decor_casts_light_shadow(2));
        assert!(!decor_casts_light_shadow(0));
    }

    #[test]
    fn the_ceilings_follow_the_setting() {
        assert_eq!(ceiling_of(0), 0);
        if !cfg!(target_arch = "wasm32") {
            assert_eq!((ceiling_of(1), ceiling_of(3), ceiling_of(2)), (8, 14, 20));
        }
    }
}
