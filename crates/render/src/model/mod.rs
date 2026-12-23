//! Game models drawn in the scene: the monsters / demihumans of a fight (`.mdl` + `.mtrl` + `.tex`, read raw from the
//! pack) and the players (Meddle exports: glTF geometry, blob colour tables, PNG textures from `cache/`).
//!
//! How models sit in the frame (docs/tech/render-models.md section 2): they are ordinary Bevy meshes with one material
//! type, [`XivMaterial`], whose fragment shader (`xiv_model.wesl`) is the game's per-pixel formula of the material's
//! shader package (characterlegacy / skin / hair / iris / tattoo ... see the shader header for the sources). Bevy's
//! own mesh vertex shader is kept, so Bevy does depth, culling, batching and - for the next step - GPU skinning
//! (joint attributes + `SkinnedMesh`), on native and WebGPU alike. The shader writes LINEAR scene colour into Bevy's
//! main pass; the game post chain of `crate::GamePostPlugin` (encode to the "gamma 2" domain, effects, tone map) runs
//! after the main pass, so models are part of the scene the effects are composed over, as in the game.
//!
//! Loading: [`load`] turns raw game files into a CPU model ([`cpu::CpuModel`]) inside a task (files come through a
//! [`load::FileReader`]: the folder on native, HTTP on the web); [`cpu::CpuModel::to_assets`] then makes the Bevy
//! meshes, images and materials on the main thread.

pub mod anim;
pub mod cpu;
mod deform;
mod emission;
mod human;
pub mod load;
pub mod material;
mod meddle;
mod monster;
pub mod sanity;
pub mod shader_type;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::shader::Shader;

pub use cpu::{resolve_tweaks, BuiltModel, CpuJoint, CpuModel, HeldFrame, HeldPose, WeaponElement, JointPose, JointTweak, JointTweakKind, ResolvedTweak, ModelAssets, ModelJoint, ModelJoints, ModelPart};
pub use human::{only_colours_differ, recolor_model, HumanColors};
pub use emission::EmissionPlayer;
pub use material::{CharacterLight, ModelLighting, XivMaterial};

pub(crate) const XIV_MODEL_SHADER: Handle<Shader> = uuid_handle!("6f4f2d6a-7c1b-4b8e-9a51-1d3f0c9e2a71");

/// The shadow-map pass of the models (`xiv_prepass.wesl`): the cut-out tests only.
pub(crate) const XIV_PREPASS_SHADER: Handle<Shader> = uuid_handle!("2b9e5c14-83d0-4f6a-a7c2-5e0d1b8f43a9");

/// Registers [`XivMaterial`] and keeps every model material's light inputs equal to the [`ModelLighting`] resource.
pub struct ModelPlugin;

impl Plugin for ModelPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, XIV_MODEL_SHADER, "xiv_model.wesl", Shader::from_wesl);
        load_internal_asset!(app, XIV_PREPASS_SHADER, "xiv_prepass.wesl", Shader::from_wesl);
        app.add_plugins(MaterialPlugin::<XivMaterial>::default())
            .init_resource::<ModelLighting>()
            .init_resource::<CharacterLight>()
            .add_systems(PostUpdate, (material::sync_weather, material::push_lighting, emission::update).chain())
            .add_systems(
                PostUpdate,
                cpu::write_joints
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::camera::visibility::VisibilitySystems::CalculateBounds),
            );
    }
}
