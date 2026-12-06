//! [`VfogMaterial`]: the "vertical fog" meshes (`verticalfog.shpk`, the `.mdl` vertical-fog mesh range), drawn with the
//! pixel formula of `vfog.wesl`. Reverse, constants and what is proven or open: docs/tech/decor-re/verticalfog.md (French).
//! One alpha-blended mesh pass, no depth write, depth test kept: nothing volumetric.

use bevy::asset::Asset;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

pub mod ids {
    pub const PACKAGE: &str = "verticalfog.shpk";
    /// (CRC of the `.mtrl` constant, byte offset in cb0 = `g_MaterialParameter`, size in bytes), note S1
    pub const PARAMS: [(u32, usize, usize); 10] = [
        (0xD27C_58B9, 0, 16),
        (0x35DC_0B6F, 16, 12),
        (0x7218_1E22, 32, 8),
        (0xC7D0_DB1A, 40, 8),
        (0xBCBA_70E1, 52, 4),
        (0x94B4_0EEE, 56, 4),
        (0xD04C_B491, 60, 4),
        (0xA929_5FEF, 64, 4),
        (0x0A00_B0A1, 68, 4),
        (0xBFCC_6602, 72, 4),
    ];
    /// The 80 default bytes of the `.shpk` (floats at 0x924 of `verticalfog.shpk`), used for a constant the `.mtrl` lacks.
    pub const DEFAULTS: [f32; 20] = [0.8, 0.8, 0.8, 1.0, 1.0, 1.0, 1.0, 0.0, 10.0, 0.0, 1000.0, 1500.0, 0.5, 0.01, 0.5, 0.05, 10.0, 0.5, 0.01, 0.0];
}

/// `g_MaterialParameter` (cb0, 5 x vec4) of a material: the `.shpk` defaults overridden by the `.mtrl` constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfogConsts(pub [f32; 20]);

impl VfogConsts {
    /// `get(crc)` = the values of the `.mtrl` constant, `None` when it has none.
    pub fn from_mtrl(get: impl Fn(u32) -> Option<Vec<f32>>) -> VfogConsts {
        let mut v = ids::DEFAULTS;
        for (id, off, size) in ids::PARAMS {
            if let Some(x) = get(id) {
                for (i, f) in x.iter().take(size / 4).enumerate() {
                    v[off / 4 + i] = *f;
                }
            }
        }
        VfogConsts(v)
    }
}

/// `g_Parameter` (cb4 of the pixel shader) is not a material constant: the shader reads `cb4[1].xyzw` and `cb4[2].xyz` (asm l.239,
/// 245-246), which the shared fog block carries from the weather's ENVB kind 7 (`fog.rs`, `FogBlock::a[10..12]`; source = the
/// structure of the shader + the field correspondence of a third-party viewer, writer not read in the exe). A weather without
/// kind 7 has no tint: `vfog.wesl` then draws nothing (never a white veil).
#[derive(Clone, Debug, ShaderType)]
pub struct VfogParams {
    pub c: [Vec4; 5],
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(VfogKey)]
pub struct VfogMaterial {
    #[uniform(0)]
    pub params: VfogParams,
    /// the shared distance fog block ([`super::fog`]), the same buffer `bg.wesl` reads
    #[storage(1, read_only)]
    pub fog: Handle<ShaderBuffer>,
    /// copy of the opaque level's depth ([`super::depth`]): `Ys` of the thickness formula
    #[texture(2, sample_type = "depth")]
    pub depth: Handle<Image>,
    pub cull_back: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VfogKey {
    cull_back: bool,
}

impl From<&VfogMaterial> for VfogKey {
    fn from(m: &VfogMaterial) -> Self {
        VfogKey { cull_back: m.cull_back }
    }
}

impl Material for VfogMaterial {
    fn fragment_shader() -> ShaderRef {
        super::VFOG_SHADER.into()
    }

    /// Transparent phase (straight alpha: the shader writes `a = min(h, cb0[0].w)`), no depth write.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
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
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fully opaque veil of DSR entry 1 (`h` large: `a = cb0[0].w = 1`, `F = LUT.R = 0`): stored-domain colour
    /// `cb0[0].rgb * radiance` (the tint tends to `cb4[2]` when `h` is large), 8 bits (152, 128, 90); the shader writes its square.
    /// The capture reads (171, 142, 93) after the post chain of the entry (tone map, kind 10: contrast 0.1, warm tint).
    #[test]
    fn dsr_entry_1_opaque_veil_colour() {
        let radiance = [76.0 / 255.0, 64.0 / 255.0, 45.0 / 255.0];
        let cb0 = [2.0f32, 2.0, 2.0];
        let stored: Vec<u32> = (0..3).map(|i| (cb0[i] * radiance[i] * 255.0).round() as u32).collect();
        assert_eq!(stored, vec![152, 128, 90]);
    }

    /// vfog1a (DSR): 9 constants in the `.mtrl` (`c7d0db1a` absent -> the `.shpk` default 1000 / 1500).
    #[test]
    fn defaults_fill_the_missing_constant() {
        let c = VfogConsts::from_mtrl(|id| match id {
            0xBCBA_70E1 => Some(vec![0.1]),
            0x94B4_0EEE => Some(vec![20.5]),
            0xD27C_58B9 => Some(vec![2.0, 2.0, 2.0, 1.0]),
            0x7218_1E22 => Some(vec![5.0, 3.0]),
            _ => None,
        });
        assert_eq!(&c.0[0..4], &[2.0, 2.0, 2.0, 1.0]);
        assert_eq!(&c.0[8..12], &[5.0, 3.0, 1000.0, 1500.0]);
        assert_eq!((c.0[13], c.0[14]), (0.1, 20.5));
    }
}
