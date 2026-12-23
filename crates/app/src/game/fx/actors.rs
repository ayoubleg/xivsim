//! Actors as the effects see them: the root frame (feet, facing) of every player / NPC of the client's view in engine
//! space, and their bind points (EID records on the skeleton).
//!
//! Frames (docs/tech/vfx-in-fight.md section 2): Bevy world = game coordinates minus the arena centre (`shapes.rs`);
//! engine space = Bevy with z mirrored (`xivsim_render::frame::mirror`). Actors face local +Z.
//!
//! Each attachment follows the rendered pose, including stature. See
//! `docs/tech/npc-re/gear-projection.md` for the two basis changes. The
//! indexed scale and the rest skeleton are fallbacks while the pose loads.

use std::collections::HashMap;
use std::sync::Arc;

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

/// Column-major 4x4 -> AVFX transform (basis columns = matrix columns, p' = M p).
pub fn mat_xform(m: &Mat4) -> Xform {
    Xform::new(
        Basis::from_columns(Vec3::new(m[0], m[1], m[2]), Vec3::new(m[4], m[5], m[6]), Vec3::new(m[8], m[9], m[10])),
        Vec3::new(m[12], m[13], m[14]),
    )
}

/// One EID record with its local offset (Rz * Ry * Rx, then translation).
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
    /// Scale of the indexed rest model. A live appearance can have a different stature.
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

    /// The renderer already applied stature, facing and the model half turn. Convert that
    /// exact transform to effect space once. A model-space bone B then lands at
    /// (Mz Ã— model_to_world Ã— Mx) Ã— (Mx Ã— B Ã— Mx). Keep the indexed scale only while loading.
    fn draw_frame(pose: &ActorPose) -> Xform {
        let m = pose.model_to_world;
        let col = |c: bevy::math::Vec4| engine_point(c.truncate());
        Xform::new(Basis::from_columns(col(-m.x_axis), col(m.y_axis), col(m.z_axis)), col(m.w_axis))
    }

    /// A record whose bone is missing stays at the actor root. The root itself
    /// remains unscaled, even when the bind points follow a customised player.
    pub fn frame(&self, root: Xform, pose: Option<&ActorPose>, missing: &mut Vec<String>, frame: &mut ActorFrame) {
        frame.root = root;
        let points = &mut frame.points;
        points.clear();
        if let Some(recs) = &self.records {
            points.reserve(recs.len());
            let scaled = pose.map_or_else(|| {
                let s = self.scale as f32;
                root.mul(&Xform::new(Basis::from_scale(Vec3::new(s, s, s)), Vec3::ZERO))
            }, Self::draw_frame);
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
    }

    /// The same hand, attach state and animated element frames used to skin the
    /// mesh. The held host already contains the stature and the attach scale.
    pub fn held_frame(
        &self,
        pose: &ActorPose,
        h: &xivsim_render::model::HeldFrame,
        ids: &[i32],
    ) -> Option<ActorFrame> {
        let hand = self.bone_frame(&h.bone, Some(pose))?;
        let base = hand.mul(&mat_xform(&h.local.to_cols_array()));
        let root = Self::draw_frame(pose).mul(&mirror_x(&base));
        let points = h.elements.iter().filter(|e| ids.contains(&e.id)).map(|e| {
            let bone = h.points.iter().find(|p| p.0 == e.bone).map_or(bevy::math::Mat4::IDENTITY, |p| p.1);
            let element = mat_xform(&(bone * e.local).to_cols_array());
            (e.id, root.mul(&mirror_x(&element)))
        }).collect();
        Some(ActorFrame { root, points })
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

#[cfg(test)]
mod tests_gear;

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
    fn gear_and_body_follow_the_rendered_stature_and_animated_bones() {
        use crate::game::actors::pose::BoneNames;
        use bevy::math::{Mat4 as Matrix, Quat, Vec3 as V};
        use xivsim_render::model::{HeldFrame, WeaponElement};

        let actor = ActorModel {
            records: Some(Arc::new(vec![BindRecord { id: 7, bone: "hand".into(), local: Xform::IDENTITY }])),
            skeleton: None,
            scale: 1.0, // Indexed fallback must not override the live appearance.
        };
        let hand = Matrix::from_rotation_translation(Quat::from_rotation_z(0.35), V::new(-0.2, 1.4, 0.1));
        let local = Matrix::from_scale_rotation_translation(V::splat(0.9), Quat::from_rotation_x(1.0), V::Y * 0.2);
        let tip = Matrix::from_translation(-V::Y * 0.641);
        for scale in [0.93, 1.0, 1.056] {
            let pose = ActorPose {
                model_to_world: Matrix::from_scale_rotation_translation(
                    V::splat(scale), Quat::from_rotation_y(1.2), V::new(4.0, 0.5, -2.0),
                ),
                scale,
                names: Arc::new(BoneNames::new(vec!["hand".into()])),
                bones: vec![hand],
                attach: Arc::default(),
                gear: Arc::default(),
                held: Arc::default(),
                drawn: true,
                clips: (None, None),
            };
            let mut body = ActorFrame::default();
            actor.frame(Xform::IDENTITY, Some(&pose), &mut Vec::new(), &mut body);
            let expected = engine_point((pose.model_to_world * hand).transform_point3(V::ZERO));
            assert!((body.point(7).unwrap().origin - expected).length() < 1e-5);
            for angle in [0.1, 0.7] {
                let piece = Matrix::from_rotation_translation(Quat::from_rotation_x(angle), V::new(0.4, 0.6, -0.3));
                let held = HeldFrame {
                    set: 2701, off_hand: false, bone: "hand".into(), local, hidden: false,
                    joint: "held:1".into(), states: Arc::default(), play: None, bone_joints: Arc::default(),
                    points: Arc::new(vec![("n_hara".into(), piece)]),
                    elements: Arc::new(vec![WeaponElement { id: 108, bone: "n_hara".into(), local: tip }]),
                };
                let frame = actor.held_frame(&pose, &held, &[108, 108, 999]).unwrap();
                assert_eq!(frame.points.len(), 1);
                let point = frame.point(108).unwrap();
                let mesh = pose.model_to_world * hand * local * piece * tip;
                for v in [V::ZERO, V::X * 0.1, V::Y * 0.92, V::Z * 0.2] {
                    let got = point.xform(Vec3::new(-v.x, v.y, v.z));
                    let want = engine_point(mesh.transform_point3(v));
                    assert!((got - want).length() < 1e-5, "{scale} {angle}: {got:?} vs {want:?}");
                }
            }
        }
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
        let mut f = ActorFrame::default();
        m.frame(root_frame(CENTER, 0.0, 90.0), None, &mut Vec::new(), &mut f);
        let p = f.point(7).unwrap().origin;
        // the drawn model (Bevy): bearing_rot(90) x Ry(pi) x (1, 2, 0.5)
        let bevy = bevy::math::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * (bevy::math::Quat::from_rotation_y(std::f32::consts::PI) * bevy::math::Vec3::new(1.0, 2.0, 0.5));
        let want = engine_point(bevy);
        assert!((p.x - want.x).abs() < 1e-4 && (p.y - want.y).abs() < 1e-4 && (p.z - want.z).abs() < 1e-4, "{p:?} vs {want:?}");
        assert!((f.point(7).unwrap().basis.determinant() - 1.0).abs() < 1e-4);
    }
}
