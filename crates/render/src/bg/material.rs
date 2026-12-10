//! [`BgMaterial`]: the Bevy material of every level model, its fragment shader `bg.wesl` (a first transcription of
//! the game's deferred bg chain: `bg.shpk` G-buffer -> point / spot light accumulation -> `bg_composite.shpk`), and the
//! level light buffer shared by all of them.

use bevy::asset::Asset;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

/// Uniform block of a bg material (every field a vec4).
#[derive(Clone, Debug, ShaderType)]
pub struct BgParams {
    /// rgb diffuse multiplier (`0x2C2A34DD` squared), w unused
    pub diffuse_mul: Vec4,
    /// rgb emissive colour (`0x38A64362`), w unused
    pub emissive: Vec4,
    /// x alpha-test threshold (0 = off), y normal map present (1), z diffuse map present (1), w unused
    pub flags: Vec4,
    /// `bguvscroll` (docs/tech/decor-re/uvscroll.md): xy scroll speed (`0x9A696A17`), w the clock `T`; zero on `bg.shpk`
    pub scroll: Vec4,
    /// xy UV factor of the diffuse map, zw of the normal map; one on `bg.shpk`
    pub uv_dn: Vec4,
    /// xy UV factor of the specular map; one on `bg.shpk`
    pub uv_s: Vec4,
}

impl Default for BgParams {
    fn default() -> Self {
        BgParams { diffuse_mul: Vec4::ONE, emissive: Vec4::ZERO, flags: Vec4::ZERO, scroll: Vec4::ZERO, uv_dn: Vec4::ONE, uv_s: Vec4::ONE }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(BgMaterialKey)]
pub struct BgMaterial {
    #[uniform(0)]
    pub params: BgParams,
    #[texture(1)]
    #[sampler(2)]
    pub diffuse: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    pub normal: Option<Handle<Image>>,
    /// level lights + SH ambient header ([`super::lights::buffer_bytes`]), one buffer shared by every bg material
    #[storage(5, read_only)]
    pub lights: Handle<ShaderBuffer>,
    /// light attenuation LUT (256 x 1, R8)
    #[texture(6)]
    #[sampler(7)]
    pub attenuation: Option<Handle<Image>>,
    /// environment cube map (`bg_composite` `t0`), shared like the LUT
    #[texture(8, dimension = "cube")]
    #[sampler(9)]
    pub env: Option<Handle<Image>>,
    /// specular / mask map: its alpha multiplies the emissive (bg.shpk G-buffer PS); unbound reads white (alpha 1)
    #[texture(10)]
    #[sampler(11)]
    pub spec: Option<Handle<Image>>,
    /// distance fog block ([`super::fog`]: `g_FogParameter` of ps_138), shared by every bg material
    #[storage(12, read_only)]
    pub fog: Handle<ShaderBuffer>,
    /// mask texture of the plane lights (`planelighting` PS 181 `t9`), shared like the LUT
    #[texture(13)]
    #[sampler(14)]
    pub light_mask: Option<Handle<Image>>,
    /// mtrl shader flag 0x1 HideBackfaces
    pub cull_back: bool,
    pub alpha_test: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BgMaterialKey {
    cull_back: bool,
}

impl From<&BgMaterial> for BgMaterialKey {
    fn from(m: &BgMaterial) -> Self {
        BgMaterialKey { cull_back: m.cull_back }
    }
}

impl Material for BgMaterial {
    fn fragment_shader() -> ShaderRef {
        super::BG_SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        if self.alpha_test {
            // the shader discards below the threshold itself; Mask keeps the material in the opaque phase
            AlphaMode::Mask(self.params.flags.x)
        } else {
            AlphaMode::Opaque
        }
    }

    // The fight camera has no prepass and no shadow-casting light.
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
        Ok(())
    }
}
