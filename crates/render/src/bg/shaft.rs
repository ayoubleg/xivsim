//! [`ShaftMaterial`]: light shafts (`lightshaft.shpk`: `shaf1` x8 P1, `shaf3` x4 / `shaf2` / `a6_shaf1` P2), drawn from
//! the meshes of the `.mdl` light-shaft range. Pixel formula and what is proven or open: `shaft.wesl` and
//! docs/tech/decor-re/water-shaft.md S2 (French). Blend: additive (`o.a = 0`; the shpk holds no blend state, so this
//! is the note's inference, OPEN in docs/tech/decor.md S4b), no depth write, depth test kept.

use bevy::asset::Asset;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

/// Material constants of `lightshaft.shpk` read from the `.mtrl` (CRC -> offset in CB0 by the shpk table, note S2).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ShaftConsts {
    /// `5926A043`, CB0 offset 16 (cb0[1].xyz)
    pub c1: [f32; 3],
    /// `C02FF1F9`, CB0 offset 32 (cb0[2].xyz)
    pub c2: [f32; 3],
    /// `D27C58B9`, CB0 offset 48 (cb0[3].xyz)
    pub tint: [f32; 3],
    /// `71DBDA81`, CB0 offset 60 (cb0[3].w), 0 when the material has no such constant (0 on both TEA materials)
    pub fade_floor: f32,
}

pub mod ids {
    /// `g_Sampler0` / `g_Sampler1` (CRC32 confirmed, note S2)
    pub const SAMPLER0: u32 = 0x213C_B439;
    pub const SAMPLER1: u32 = 0x563B_84AF;
    pub const CONST_C1: u32 = 0x5926_A043;
    pub const CONST_C2: u32 = 0xC02F_F1F9;
    pub const CONST_TINT: u32 = 0xD27C_58B9;
    pub const CONST_FADE_FLOOR: u32 = 0x71DB_DA81;
    pub const PACKAGE: &str = "lightshaft.shpk";
}

#[derive(Clone, Debug, ShaderType)]
pub struct ShaftParams {
    pub c1: Vec4,
    pub c2: Vec4,
    pub tint: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(ShaftKey)]
pub struct ShaftMaterial {
    #[uniform(0)]
    pub params: ShaftParams,
    #[texture(1)]
    #[sampler(2)]
    pub tex0: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    pub tex1: Option<Handle<Image>>,
    pub cull_back: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShaftKey {
    cull_back: bool,
}

impl From<&ShaftMaterial> for ShaftKey {
    fn from(m: &ShaftMaterial) -> Self {
        ShaftKey { cull_back: m.cull_back }
    }
}

impl Material for ShaftMaterial {
    fn fragment_shader() -> ShaderRef {
        super::SHAFT_SHADER.into()
    }

    /// Transparent phase, no depth write (the blend itself is set in `specialize`).
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.cull_back { Some(Face::Back) } else { None };
        if let Some(f) = descriptor.fragment.as_mut() {
            for t in f.targets.iter_mut().flatten() {
                // out = src + dst: `o.a = 0` must not scale the colour, so the factors are One / One (not Bevy's
                // SrcAlpha / One of AlphaMode::Add)
                let add = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
                t.blend = Some(BlendState { color: add, alpha: add });
            }
        }
        Ok(())
    }
}
