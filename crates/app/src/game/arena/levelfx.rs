//! Where the level effects (`VFX` instances of the layers) draw, for `Decor::ArenaOnly` (user ruling R19: "tu peux le retirer
//! tant qu'on a la plateforme de l'arene + la delimitation"). The rule is the one of the meshes (`decor.rs`): an effect is
//! part of the platform when some of what it draws lies inside the death wall circle, nothing of it hangs above
//! [`PLATFORM_HEIGHT`] and none of it reaches farther than the platform edge. The extent is read from the effect itself:
//! it is run for a couple of seconds on the xvfx runtime and the world vertices of everything it draws are kept (the host
//! of `b0721bolt1_o` is the platform centre, but its three models are a flat ring from 17 to 32 y around it: the host
//! says nothing). An effect whose extent cannot be read (no vertex drawn) is kept.

use std::collections::BTreeMap;

use bevy::prelude::Vec2;
use xivsim_render::bg::cpu::{GameFiles, MAX_SGB_DEPTH};
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::layer::{mat_mul, InstanceKind, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::sgb::SgbFile;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::kinds::Camera;
use xivsim_xvfx::math::{Basis, Vec3, Xform};
use xivsim_xvfx::Runtime;

use super::anim::VfxKey;
use xivsim_sim_core::ArenaShape;
use crate::game::shapes::to_world;

/// What one level effect draws, in the Bevy world.
#[derive(Clone, Debug, Default)]
pub struct LevelReach {
    pub key: VfxKey,
    /// horizontal positions (x, z) of the vertices it drew, thinned out
    pub pts: Vec<Vec2>,
    /// lowest vertex height
    pub bottom: f32,
}

impl LevelReach {
    /// The mesh rule of `decor::apply` on the extent of the effect: `Some(false)` = it lies beyond the platform.
    pub fn on_platform(&self, centre: Vec2, shape: ArenaShape, edge: f32, height: f32) -> Option<bool> {
        if self.pts.is_empty() {
            return None;
        }
        let mut inside = false;
        let half = shape.half_extent() as f32;
        for p in &self.pts {
            let d2 = super::decor::extent2(shape, p.x - centre.x, p.y - centre.y);
            if d2 > edge * edge {
                return Some(false);
            }
            inside |= d2 <= half * half;
        }
        Some(inside && self.bottom <= height)
    }
}

/// Game world matrix -> engine host (`fx::level::engine_host`, the same conversion).
fn engine_host(m: &Mat4) -> Xform {
    let flip = |v: Vec3| Vec3::new(v.x, v.y, -v.z);
    let b = Basis::from_columns(Vec3::new(m[0], m[1], m[2]), Vec3::new(m[4], m[5], m[6]), Vec3::new(m[8], m[9], m[10]));
    let basis = Basis::from_columns(flip(b.column(0)).scale(-1.0), flip(b.column(1)), flip(b.column(2)));
    let w = to_world(xivsim_sim_core::Vec2::new(f64::from(m[12]), f64::from(m[14])), f64::from(m[13]));
    Xform::new(basis, Vec3::new(w.x, w.y, -w.z))
}

/// Vertices an effect draws over its first two seconds, in the effect's own frame (engine space).
fn drawn_vertices(file: AvfxFile) -> Vec<Vec3> {
    let models = file.models.clone();
    let def = EffectDef::new(file);
    let mut rt = Runtime::new();
    let id = rt.spawn(def, SpawnParams::default());
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    let mut out = Vec::new();
    for f in 1..=60u32 {
        rt.step(1.0 / 30.0);
        if rt.effect(id).is_none() {
            break;
        }
        if f != 1 && f % 15 != 0 {
            continue;
        }
        for it in &rt.draw_list_cam(&cam).items {
            match &it.geometry {
                Geometry::Model { index, .. } => {
                    for v in models.get(*index).map(|m| m.vertices.as_slice()).unwrap_or(&[]) {
                        out.push(it.world.xform(Vec3::new(v.position[0], v.position[1], v.position[2])));
                    }
                }
                Geometry::Mesh { pos, .. } | Geometry::Lines { pos, .. } => {
                    out.extend(pos.iter().map(|p| it.world.xform(Vec3::new(p[0], p[1], p[2]))));
                }
                Geometry::DecalBox { .. } => {
                    for k in 0..8u32 {
                        let c = |b: u32| if k >> b & 1 == 1 { 0.5 } else { -0.5 };
                        out.push(it.world.xform(Vec3::new(c(0), c(1), c(2))));
                    }
                }
                Geometry::Default => {}
            }
        }
    }
    out
}

/// The extent of every level effect of `layers` (lgb path, layer name), shared groups included (same walk and keys as
/// `fx::level::collect`).
pub async fn collect(files: &dyn GameFiles, layers: &[(String, String)]) -> Vec<LevelReach> {
    let mut found: Vec<(VfxKey, String, Mat4)> = Vec::new();
    let mut lgbs: BTreeMap<String, Option<LgbFile>> = BTreeMap::new();
    let mut sgbs: BTreeMap<String, Option<SgbFile>> = BTreeMap::new();
    for (lgb_path, name) in layers {
        if !lgbs.contains_key(lgb_path) {
            let f = files.read(lgb_path).await.ok().and_then(|b| LgbFile::parse(&b).ok());
            lgbs.insert(lgb_path.clone(), f);
        }
        let Some(Some(lgb)) = lgbs.get(lgb_path) else { continue };
        let Some(root) = lgb.layer(name) else { continue };
        // (instances, group path, matrix of the parent, depth)
        let mut stack = vec![(root.instances.clone(), Vec::<u32>::new(), IDENTITY, 0usize)];
        while let Some((instances, path, parent, depth)) = stack.pop() {
            for inst in &instances {
                let m = mat_mul(&parent, &inst.transform.matrix());
                match &inst.kind {
                    InstanceKind::Vfx(v) if !v.asset_path.is_empty() => {
                        found.push(((root.name.clone(), path.clone(), inst.instance_id), v.asset_path.to_ascii_lowercase().replace('\\', "/"), m));
                    }
                    InstanceKind::SharedGroup(g) if !g.asset_path.is_empty() && depth < MAX_SGB_DEPTH => {
                        if !sgbs.contains_key(&g.asset_path) {
                            let s = files.read(&g.asset_path).await.ok().and_then(|b| SgbFile::parse(&b).ok());
                            sgbs.insert(g.asset_path.clone(), s);
                        }
                        let Some(Some(sg)) = sgbs.get(&g.asset_path) else { continue };
                        let mut p = path.clone();
                        p.push(inst.instance_id);
                        for l in sg.layers() {
                            stack.push((l.instances.clone(), p.clone(), m, depth + 1));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // one run per effect file
    let mut shapes: BTreeMap<String, Option<Vec<Vec3>>> = BTreeMap::new();
    let mut out = Vec::new();
    for (key, path, m) in found {
        if !shapes.contains_key(&path) {
            let v = files.read(&path).await.ok().and_then(|b| AvfxFile::parse(&b).ok()).map(drawn_vertices);
            shapes.insert(path.clone(), v);
        }
        let Some(Some(local)) = shapes.get(&path) else { continue };
        let host = engine_host(&m);
        let step = (local.len() / 600).max(1);
        let mut pts = Vec::new();
        let mut bottom = f32::MAX;
        for p in local.iter().step_by(step) {
            let e = host.xform(*p);
            pts.push(Vec2::new(e.x as f32, -e.z as f32));
            bottom = bottom.min(e.y as f32);
        }
        out.push(LevelReach { key, pts, bottom });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_beyond_the_edge_is_not_on_the_platform_and_a_disc_on_it_is() {
        let ring = LevelReach { key: Default::default(), pts: (0..16).map(|i| Vec2::from_angle(i as f32 * 0.4) * 27.0).chain([Vec2::new(17.0, 0.0)]).collect(), bottom: -0.25 };
        assert_eq!(ring.on_platform(Vec2::ZERO, ArenaShape::Circle { r: 20.0 }, 25.0, 1.5), Some(false));
        let border = LevelReach { key: Default::default(), pts: (0..16).map(|i| Vec2::from_angle(i as f32 * 0.4) * 19.5).collect(), bottom: 0.0 };
        assert_eq!(border.on_platform(Vec2::ZERO, ArenaShape::Circle { r: 20.0 }, 25.0, 1.5), Some(true));
        let corner = LevelReach { key: Default::default(), pts: vec![Vec2::new(19., -19.)], bottom: 0. };
        assert_eq!(corner.on_platform(Vec2::ZERO, ArenaShape::Square { half_width: 20. }, 21., 1.5), Some(true));
        assert_eq!(corner.on_platform(Vec2::ZERO, ArenaShape::Circle { r: 20. }, 21., 1.5), Some(false));
        let high = LevelReach { key: Default::default(), pts: vec![Vec2::new(5.0, 0.0)], bottom: 9.0 };
        assert_eq!(high.on_platform(Vec2::ZERO, ArenaShape::Circle { r: 20.0 }, 25.0, 1.5), Some(false));
        assert_eq!(LevelReach::default().on_platform(Vec2::ZERO, ArenaShape::Circle { r: 20.0 }, 25.0, 1.5), None);
    }
}
