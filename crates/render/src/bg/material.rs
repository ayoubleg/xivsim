//! [`BgMaterial`]: the Bevy material of every level model, its fragment shader `bg.wesl` (a first transcription of
//! the game's deferred bg chain: `bg.shpk` G-buffer -> point / spot light accumulation -> `bg_composite.shpk`), and the
//! level light buffer shared by all of them.

use bevy::asset::Asset;
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, VertexFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

pub(super) const ATTRIBUTE_WIND_MASK: MeshVertexAttribute = MeshVertexAttribute::new("Bg_WindMask", 0x8dd3_1ab0, VertexFormat::Float32x3);

/// Uniform block of a bg material (every field a vec4).
#[derive(Clone, Debug, ShaderType)]
pub struct BgParams {
    /// rgb encoded diffuse multiplier (`0x2C2A34DD`), w enables additive vertex tint
    pub diffuse_mul: Vec4,
    /// rgb emissive colour (`0x38A64362`), w emissive glare weight (`0xBFE9D12D` floored, 0 disables glare)
    pub emissive: Vec4,
    /// x alpha-test threshold, y/z base normal/diffuse presence, w layer blend (0 off, 1 vertex, 2 normal alpha).
    pub flags: Vec4,
    /// `bguvscroll` (docs/tech/decor-re/uvscroll.md): xy scroll speed (`0x9A696A17`); zero on `bg.shpk`
    pub scroll: Vec4,
    /// xy UV factor of the diffuse map, zw of the normal map; one on `bg.shpk`
    pub uv_dn: Vec4,
    /// xy UV factor of the specular map; one on `bg.shpk`
    pub uv_s: Vec4,
    pub layers: BgLayerParams,
}

#[derive(Clone, Debug, Default, ShaderType)]
pub struct BgLayerParams {
    pub uv: Vec4,
    pub color_uv: Vec4,
    pub blend: Vec4,
    /// x/y and z/w are the fade start/end view depths for diffuse layers 0 and 1.
    pub resample_depth: Vec4,
    /// Encoded-space diffuse multiplier for the second texture.
    /// rgb encoded diffuse multiplier, w selects stochastic resampling.
    pub tint1: Vec4,
    pub emissive1: Vec4,
}

impl Default for BgParams {
    fn default() -> Self {
        BgParams { diffuse_mul: Vec4::new(1.0, 1.0, 1.0, 0.0), emissive: Vec4::ZERO, flags: Vec4::ZERO, scroll: Vec4::ZERO, uv_dn: Vec4::ONE, uv_s: Vec4::ONE, layers: BgLayerParams::default() }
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
    /// weather block (distance fog, sun and glare gains, [`super::fog`]), shared by every bg material
    #[storage(12, read_only)]
    pub fog: Handle<ShaderBuffer>,
    /// mask texture of the plane lights (`planelighting` PS 181 `t9`), shared like the LUT
    #[texture(13)]
    #[sampler(14)]
    pub light_mask: Option<Handle<Image>>,
    /// UV time and optional wind parameters, shared by colour and depth-only passes.
    #[storage(15, read_only, visibility(vertex, fragment))]
    pub clock: Handle<ShaderBuffer>,
    // Both layers use the existing repeating diffuse/normal samplers.
    #[texture(16)]
    pub(super) diffuse1: Option<Handle<Image>>,
    #[texture(17)]
    pub(super) normal1: Option<Handle<Image>>,
    /// COLOR1 waving is transcribed for bg.shpk.
    pub(super) waving_package: bool,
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

    // The depth pre-pass of the game camera (`DepthPrepass`, set by the effect layer): the level's lighting is the costly part of
    // the colour pass (a loop over the level lights per pixel), so it runs once per pixel instead of once per covering surface.
    // The pre-pass shader repeats the alpha test (bg_prepass.wesl). No shadow-casting light draws the level.
    fn enable_prepass() -> bool {
        true
    }

    fn prepass_fragment_shader() -> ShaderRef {
        super::BG_PREPASS_SHADER.into()
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.cull_back { Some(Face::Back) } else { None };
        if layout.0.contains(ATTRIBUTE_WIND_MASK) {
            let mask = layout.0.get_layout(&[ATTRIBUTE_WIND_MASK.at_shader_location(8)])?;
            descriptor.vertex.buffers[0].attributes.extend(mask.attributes);
            descriptor.vertex.shader = super::BG_SHADER.clone();
            descriptor.vertex.shader_defs.push("BG_WIND_VERTEX".into());
        }
        Ok(())
    }
}
