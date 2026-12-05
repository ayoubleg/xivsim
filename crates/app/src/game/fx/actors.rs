//! Actors as the effects see them: the root frame (feet, facing) of every player / NPC of the client's view in engine
//! space, and their bind points (EID records on the skeleton).
//!
//! Frames (docs/tech/vfx-in-fight.md section 2): Bevy world = game coordinates minus the arena centre (`shapes.rs`);
//! engine space = Bevy with z mirrored (`xivsim_render::frame::mirror`, the same conversion as the Godot sim's instance
//! root, xiv_vfx_instance.gd:81-86). An actor faces +Z of its local frame (xiv_vfx_player.gd:1502).
//!
//! Bind point of EID record `r` (unit binder/bind_point_by_id_eid, xiv_vfx_player.gd:1701 `_bind_points`):
//! `root x S(model scale) x bone(r.bone) x local(r.position, r.rotation)`. `bone()` is [`ActorModel::bone_frame`]: the
//! animated bone of this frame (`actors::actor_pose`), or the skeleton's rest pose while the actor has no pose.

use std::collections::HashMap;
use std::sync::Arc;

use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{EntityRef, Slot};
use xivsim_xivformats::anim::{model_space, Mat4};
use xivsim_xivformats::eid::EidFile;
use xivsim_xivformats::sklb::SklbFile;
use xivsim_xvfx::instance::ActorFrame;
use xivsim_xvfx::math::{Basis, Vec3, Xform};

use super::super::actors::ActorPose;
use super::super::shapes::to_world;

/// Rest pose of a skeleton: model-space frame of every bone by name.
pub struct RestSkeleton {
    pub bones: HashMap<String, Xform>,
}

impl RestSkeleton {
    pub fn parse(bytes: &[u8]) -> Result<RestSkeleton, String> {
        let f = SklbFile::parse(bytes).map_err(|e| e.to_string())?;
        let sk = f.skeleton();
        let ms = model_space(sk, &sk.reference_pose);
        let mut bones = HashMap::new();
        for (i, name) in sk.bone_names.iter().enumerate() {
            if let Some(m) = ms.get(i) {
                bones.insert(name.clone(), mat_xform(m));
            }
        }
        Ok(RestSkeleton { bones })
    }
}

/// Column-major 4x4 -> Godot-form transform (basis columns = matrix columns, p' = M p).
pub fn mat_xform(m: &Mat4) -> Xform {
    Xform::new(
        Basis::from_columns(Vec3::new(m[0], m[1], m[2]), Vec3::new(m[4], m[5], m[6]), Vec3::new(m[8], m[9], m[10])),
        Vec3::new(m[12], m[13], m[14]),
    )
}

/// One EID record ready to use: id, bone, local offset (engine.gd:4563 `bind_local`: Rz * Ry * Rx, then the position).
#[derive(Clone)]
pub struct BindRecord {
    pub id: i32,
    pub bone: String,
    pub local: Xform,
}

pub fn eid_records(bytes: &[u8]) -> Result<Vec<BindRecord>, String> {
    let f = EidFile::parse(bytes).map_err(|e| e.to_string())?;
    Ok(f
        .records
        .iter()
        .map(|r| {
            let [rx, ry, rz] = r.rotation_radians();
            let b = Basis::from_axis_angle(Vec3::BACK, f64::from(rz))
                .mul(&Basis::from_axis_angle(Vec3::UP, f64::from(ry)))
                .mul(&Basis::from_axis_angle(Vec3::RIGHT, f64::from(rx)));
            BindRecord { id: r.id, bone: r.bone.clone(), local: Xform::new(b, Vec3::from_arr(r.position)) }
        })
        .collect())
}

/// What an actor's bind points need: its EID table, its skeleton and its draw scale.
#[derive(Clone, Default)]
pub struct ActorModel {
    pub records: Option<Arc<Vec<BindRecord>>>,
    pub skeleton: Option<Arc<RestSkeleton>>,
    /// draw scale of the model (`BNpcBase.Scale`, 1 for a player): bTSc and the bone positions
    pub scale: f64,
}

impl ActorModel {
    /// THE bone function: model-space frame of `bone` in the animated pose of this frame when the animator published
    /// one (`actors::actor_pose`, docs/tech/animation.md section 4: the same model space as the rest skeleton), else
    /// the skeleton's rest pose.
    pub fn bone_frame(&self, bone: &str, pose: Option<&ActorPose>) -> Option<Xform> {
        if let Some(m) = pose.and_then(|p| p.bone(bone)) {
            return Some(mat_xform(&m.to_cols_array()));
        }
        self.skeleton.as_ref().and_then(|s| s.bones.get(bone)).copied()
    }

    /// The actor's frame with every record resolved. A record whose bone the skeleton lacks sits at the root
    /// (xiv_vfx_player.gd:1749-1751, logged once by the caller through `missing`).
    ///
    /// Model space -> engine: the drawn model is `bearing_rot(b) x half turn x S` in Bevy (actors, render-models.md
    /// section 3, no mirror); engine = Mz x Bevy. Since `Mz x Ry(-b) = Ry(b) x Mz` and `Mz x Ry(pi) = Mx`, a model-space
    /// matrix M lands at `root x S x (Mx M Mx)` in engine space (`root` = [`root_frame`]): the bind point sits on the
    /// DRAWN bone (a right-hand bone stays on the model's right hand), and its basis stays proper.
    pub fn frame(&self, root: Xform, pose: Option<&ActorPose>, missing: &mut Vec<String>) -> ActorFrame {
        let mut points = Vec::new();
        if let Some(recs) = &self.records {
            let s = self.scale as f32;
            let scaled = root.mul(&Xform::new(Basis::from_scale(Vec3::new(s, s, s)), Vec3::ZERO));
            for r in recs.iter() {
                match self.bone_frame(&r.bone, pose) {
                    Some(b) => points.push((r.id, scaled.mul(&mirror_x(&b.mul(&r.local))))),
                    None => {
                        missing.push(r.bone.clone());
                        points.push((r.id, root));
                    }
                }
            }
        }
        ActorFrame { root, points }
    }
}

/// `Mx x m x Mx` (Mx = diag(-1, 1, 1)): a model-space frame seen in the effects' engine frame of the actor root (see
/// [`ActorModel::frame`]).
pub fn mirror_x(m: &Xform) -> Xform {
    let mx = Xform::new(Basis::from_scale(Vec3::new(-1.0, 1.0, 1.0)), Vec3::ZERO);
    mx.mul(m).mul(&mx)
}

/// Bevy world point -> engine space.
pub fn engine_point(v: bevy::math::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

/// Root frame (engine space) of an actor at game position `pos`, height `y`, compass bearing `face_deg`: a turn about
/// +Y that takes the local +Z to the facing (bearing b = east of north; Bevy forward (sin b, 0, -cos b), engine
/// forward (sin b, 0, cos b): angle b).
pub fn root_frame(pos: xivsim_sim_core::Vec2, y: f64, face_deg: f64) -> Xform {
    let p = engine_point(to_world(pos, y));
    Xform::new(Basis::from_axis_angle(Vec3::UP, face_deg.to_radians()), p)
}

/// Feet and facing of an entity in the view (`None` when it is not in it).
pub fn entity_root(v: &WorldView, e: &EntityRef) -> Option<Xform> {
    match e {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == *s).map(|p| root_frame(p.pos, p.y, p.face.unwrap_or(0.0))),
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| root_frame(n.pos, n.y, n.face)),
    }
}

/// The OID of an NPC entity and its player body, if any.
pub fn npc_of(v: &WorldView, e: &EntityRef) -> Option<(u32, Option<Slot>, f64)> {
    match e {
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| (n.oid, n.body_of, n.hitbox)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::geom::CENTER;

    #[test]
    fn facing_south_points_engine_minus_z() {
        // an actor north of the centre facing south (bearing 180): its local +Z goes towards the centre
        let r = root_frame(xivsim_sim_core::Vec2::new(CENTER.x, CENTER.z - 10.0), 0.0, 180.0);
        // engine z = -(game z - centre z) = +10 for a point north of the centre
        assert!((r.origin.z - 10.0).abs() < 1e-5);
        let f = r.basis.xform(Vec3::new(0.0, 0.0, 1.0));
        assert!((f.z + 1.0).abs() < 1e-5 && f.x.abs() < 1e-5);
        // bearing 90 (east): engine +X
        let e = root_frame(CENTER, 0.0, 90.0).basis.xform(Vec3::new(0.0, 0.0, 1.0));
        assert!((e.x - 1.0).abs() < 1e-5 && e.z.abs() < 1e-5);
    }

    #[test]
    fn bind_point_sits_on_the_drawn_bone() {
        // a bone 1 y along model +X, 2 y up, 0.5 y forward; actor at the centre facing east (bearing 90)
        let mut bones = HashMap::new();
        bones.insert("b".to_string(), Xform::new(Basis::IDENTITY, Vec3::new(1.0, 2.0, 0.5)));
        let m = ActorModel {
            records: Some(Arc::new(vec![BindRecord { id: 7, bone: "b".into(), local: Xform::IDENTITY }])),
            skeleton: Some(Arc::new(RestSkeleton { bones })),
            scale: 1.0,
        };
        let f = m.frame(root_frame(CENTER, 0.0, 90.0), None, &mut Vec::new());
        let p = f.point(7).unwrap().origin;
        // the drawn model (Bevy): bearing_rot(90) x Ry(pi) x (1, 2, 0.5)
        let bevy = bevy::math::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * (bevy::math::Quat::from_rotation_y(std::f32::consts::PI) * bevy::math::Vec3::new(1.0, 2.0, 0.5));
        let want = engine_point(bevy);
        assert!((p.x - want.x).abs() < 1e-4 && (p.y - want.y).abs() < 1e-4 && (p.z - want.z).abs() < 1e-4, "{p:?} vs {want:?}");
        assert!((f.point(7).unwrap().basis.determinant() - 1.0).abs() < 1e-4);
    }
}
