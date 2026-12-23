//! What the presentation layers (effects) may read of an animated actor this frame: THE public entry point is
//! [`actor_pose`]. docs/tech/animation.md section "API pour les effets".
//!
//! Frames (all column-major Bevy `Mat4`, p' = M p):
//! - model space: the game's model frame of the `.sklb` / glTF (right-handed, Y up, forward +Z, yalms, BEFORE the
//!   model's draw scale). Bone matrices are given there, the same frame as `xivformats::anim::model_space` of the
//!   skeleton's reference pose (so a rest-pose user switches to the animated pose without any other change).
//! - world: Bevy world (game coordinates minus the arena centre, `shapes::to_world`; NOT the effects' mirrored engine
//!   space). [`ActorPose::model_to_world`] = entity root (feet, facing) x half turn about Y (game +Z forward -> root
//!   -Z, `actors::spawn_instance`) x uniform draw scale.
//!
//! Written by `animate::animate` every frame (Update, before `control::place_camera`, so before `fx::sync`) for every
//! entity of the view whose model instance is spawned; an entity without a model (still loading, failed) has no entry.

// The effects layer is the reader of this API; until it binds to it, parts of it are unused in the binary.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use bevy::math::Mat4;
use bevy::prelude::Resource;
use xivsim_sim_core::EntityRef;

/// One attach point of the model's `.eid` table: record id, bone name, local offset from the bone
/// (`T(position) x Rz x Ry x Rx`, the effect layer's `bind_local` order, fx/actors.rs `eid_records`).
#[derive(Clone, Debug)]
pub struct AttachPoint {
    pub id: i32,
    pub bone: String,
    pub local: Mat4,
}

/// The looped effect of a worn piece (the `VfxId` of its `.imc` entry, docs/tech/chara-import.md section 32): the effect file, the
/// slot of the piece, and for a held weapon its model set and hand (the effect follows the weapon, `ActorPose::held`).
#[derive(Clone, Debug, PartialEq)]
pub struct GearFx {
    pub path: String,
    pub slot: String,
    /// `(weapon model set, off hand)` of a weapon; `None` for a piece of the body
    pub weapon: Option<(u32, bool)>,
}

/// Bone names of a rig (shared by every instance of a model).
#[derive(Clone, Debug, Default)]
pub struct BoneNames {
    pub names: Vec<String>,
    index: HashMap<String, usize>,
}

impl BoneNames {
    pub fn new(names: Vec<String>) -> BoneNames {
        let index = names.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
        BoneNames { names, index }
    }

    pub fn get(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
}

/// An actor's frame and animated pose this frame.
#[derive(Clone, Debug)]
pub struct ActorPose {
    /// model space -> Bevy world (root x half turn x scale)
    pub model_to_world: Mat4,
    /// uniform draw scale of the model (BNpcBase.Scale; the player's actor scale)
    pub scale: f32,
    /// rig bone names (`bones[i]` is the bone `names.names[i]`)
    pub names: Arc<BoneNames>,
    /// model-space matrix of every rig bone in the current pose
    pub bones: Vec<Mat4>,
    /// the model's `.eid` attach points (empty when the index names no `.eid` or it failed to load)
    pub attach: Arc<Vec<AttachPoint>>,
    /// the effects of the worn pieces and where the held weapons sit (empty for a model without gear effects)
    pub gear: Arc<Vec<GearFx>>,
    pub held: Arc<Vec<xivsim_render::model::HeldFrame>>,
    /// the model is drawn (not hidden by `--isolate`): what it carries (the effects of its gear) is drawn with it, hidden with it
    pub drawn: bool,
    /// clip names playing (current, and the one fading out), for logs and checks
    pub clips: (Option<String>, Option<String>),
}

impl ActorPose {
    /// Model-space matrix of a bone in the current pose (`None`: the rig has no such bone).
    pub fn bone(&self, name: &str) -> Option<Mat4> {
        self.names.get(name).and_then(|i| self.bones.get(i).copied())
    }

    /// Bevy world matrix of a bone.
    pub fn bone_world(&self, name: &str) -> Option<Mat4> {
        self.bone(name).map(|m| self.model_to_world * m)
    }

    /// Model-space matrix of attach point `id` (`bone x local`). `None` when the table has no such id or the rig
    /// lacks its bone (the effect layer then puts it at the actor root, its own rule).
    pub fn attach_point(&self, id: i32) -> Option<Mat4> {
        let r = self.attach.iter().find(|r| r.id == id)?;
        self.bone(&r.bone).map(|b| b * r.local)
    }

    /// Bevy world matrix of attach point `id`.
    pub fn attach_world(&self, id: i32) -> Option<Mat4> {
        self.attach_point(id).map(|m| self.model_to_world * m)
    }
}

/// Poses of this frame by entity.
#[derive(Resource, Default)]
pub struct ActorPoses(pub HashMap<EntityRef, ActorPose>);

/// THE function for the effects: the frame, the animated bones and the attach points of an entity of the view this
/// frame (`None` while it has no model instance). Signature kept stable (docs/tech/animation.md).
pub fn actor_pose<'a>(poses: &'a ActorPoses, who: &EntityRef) -> Option<&'a ActorPose> {
    poses.0.get(who)
}
