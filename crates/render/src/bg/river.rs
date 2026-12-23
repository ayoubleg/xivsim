//! Creator river surfaces, from `river.shpk` VS 1 / PS 6 (pass `0x8EF40D56`).
//! The creator camera has no scene copies. Its alpha pass keeps the measured waves
//! and whitecaps and uses the level's ambient light and reflection cube.

use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, VertexFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

pub(super) const PACKAGE: &str = "river.shpk";
pub(super) const WAVE_MAP: u32 = 0xE632_1AFC;
pub(super) const WHITECAP_MAP: u32 = 0x95E1_F64D;

pub(super) const FLOW: MeshVertexAttribute = MeshVertexAttribute::new("River_Flow", 0x52495600, VertexFormat::Float32x4);
pub(super) const UV0: MeshVertexAttribute = MeshVertexAttribute::new("River_Uv0", 0x52495601, VertexFormat::Float32x4);
pub(super) const UV1: MeshVertexAttribute = MeshVertexAttribute::new("River_Uv1", 0x52495602, VertexFormat::Float32x4);
pub(super) const UV2: MeshVertexAttribute = MeshVertexAttribute::new("River_Uv2", 0x52495603, VertexFormat::Float32x2);
pub(super) const REFLECTION_WEIGHT: MeshVertexAttribute = MeshVertexAttribute::new("River_ReflectionWeight", 0x52495604, VertexFormat::Float32);

/// The `g_MaterialParameter` defaults from the Evercold benchmark `river.shpk`.
const DEFAULTS: [[f32; 4]; 11] = [
    [1.0, 1.0, 2.0, 2.0],
    [1.0, 1.0, 2.0, 2.0],
    [1.0, 1.0, 1.0, 1.0],
    [0.3529, 0.372549, 0.3921, 0.0],
    [0.4117, 0.4313, 0.4509, 0.5],
    [0.4509, 0.4705, 0.4901, 50.0],
    [6.0, 3.0, 3.0, 15.0],
    [4.0, 4.0, 4.0, 4.0],
    [8.0, 8.0, 0.3, 0.25],
    [0.1, 1.0, 50.0, 1.0],
    [0.5, 0.75, 0.5, 0.5],
];

/// Parameter CRC, row, component, length. Offsets refer to river's own constant buffer.
const CONSTANTS: [(u32, usize, usize, usize); 24] = [
    (0x5B22_E864, 0, 0, 4), (0x3736_3FDD, 1, 0, 4), (0xE4C6_8FF3, 2, 0, 4),
    (0xD315_E728, 3, 0, 3), (0x29AC_0223, 3, 3, 1),
    (0xBA16_3700, 4, 0, 3), (0xD925_FF32, 4, 3, 1),
    (0x29FA_2AC1, 5, 0, 3), (0x1624_F841, 5, 3, 1),
    (0x408A_9CDE, 6, 0, 3), (0x8EB9_D2A6, 6, 3, 1),
    (0xB33D_B142, 7, 0, 2), (0x312B_69C1, 7, 2, 2),
    (0x113B_AFDF, 8, 0, 2), (0x2A57_C3CC, 8, 2, 1), (0x223A_3329, 8, 3, 1),
    (0xF236_0709, 9, 0, 1), (0x53E8_417B, 9, 1, 1), (0xB976_6DBB, 9, 2, 1), (0xB554_5FBB, 9, 3, 1),
    (0xA320_B199, 10, 0, 1), (0x7071_F15D, 10, 1, 1), (0x0CC0_9E67, 10, 2, 1), (0xC295_EA6C, 10, 3, 1),
];

pub(super) fn constants(get: impl Fn(u32) -> Option<Vec<f32>>) -> [[f32; 4]; 11] {
    let mut rows = DEFAULTS;
    for (id, row, start, count) in CONSTANTS {
        if let Some(values) = get(id) {
            if values.len() == count && values.iter().all(|value| value.is_finite()) {
                rows[row][start..start + count].copy_from_slice(&values);
            }
        }
    }
    rows
}

#[derive(Clone, Debug, ShaderType)]
pub(super) struct RiverParams {
    pub rows: [Vec4; 11],
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(RiverKey)]
pub struct RiverMaterial {
    #[uniform(0)]
    pub(super) params: RiverParams,
    #[texture(1)]
    #[sampler(2)]
    pub(super) wave: Handle<Image>,
    #[texture(3)]
    #[sampler(4)]
    pub(super) whitecap: Handle<Image>,
    #[texture(5, dimension = "cube")]
    #[sampler(6)]
    pub(super) env: Handle<Image>,
    #[storage(7, read_only)]
    pub(super) light: Handle<ShaderBuffer>,
    #[texture(8)]
    #[sampler(9)]
    pub(super) fresnel: Handle<Image>,
    pub(super) cull_back: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RiverKey(bool);

impl From<&RiverMaterial> for RiverKey {
    fn from(material: &RiverMaterial) -> Self {
        Self(material.cull_back)
    }
}

impl Material for RiverMaterial {
    fn vertex_shader() -> ShaderRef { super::RIVER_SHADER.into() }

    fn fragment_shader() -> ShaderRef { super::RIVER_SHADER.into() }

    fn alpha_mode(&self) -> AlphaMode { AlphaMode::Blend }

    fn enable_prepass() -> bool { false }

    fn enable_shadows() -> bool { false }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            Mesh::ATTRIBUTE_TANGENT.at_shader_location(2),
            FLOW.at_shader_location(3),
            UV0.at_shader_location(4),
            UV1.at_shader_location(5),
            UV2.at_shader_location(6),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(7),
            REFLECTION_WEIGHT.at_shader_location(8),
        ])?];
        descriptor.primitive.cull_mode = key.bind_group_data.0.then_some(Face::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_constants_use_the_river_slots_and_leave_other_defaults_in_place() {
        let rows = constants(|id| match id {
            0xD315_E728 => Some(vec![0.1, 0.2, 0.3]),
            0x8EB9_D2A6 => Some(vec![0.066]),
            0x312B_69C1 => Some(vec![3.0, 2.0]),
            0xA320_B199 => Some(vec![f32::NAN]),
            _ => None,
        });
        assert_eq!(rows[3], [0.1, 0.2, 0.3, 0.0]);
        assert_eq!(rows[6], [6.0, 3.0, 3.0, 0.066]);
        assert_eq!(rows[7], [4.0, 4.0, 3.0, 2.0]);
        assert_eq!(rows[10], DEFAULTS[10]);
    }
}
