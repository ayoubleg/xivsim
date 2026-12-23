//! `.mdl` static models, versions 5 (0x01000005) and 6 (0x01000006, Dawntrail: variable-length bone tables).
//!
//! Origins (all read, none copied verbatim):
//! - Layout of the header and the runtime tables: Lumina `MdlFile.LoadFile` / `MdlStructs` as re-implemented for v6 in
//!   `Waju-Sims/tools/XivExport/MdlV6.cs` (that file is the trusted reader; the field names below are Lumina's).
//! - v6 bone tables: `MdlV6.cs:57-73` (offset in units of 4 bytes from the table's own header, `u16` bone indices,
//!   then the reader skips `BoneTableArrayCountTotal` (`ModelHeader` + 44) `u16` values).
//! - Vertex element types and usages: `MdlReader.cs:22` and `MdlReader.cs:85-102` (Penumbra.GameData numbering), decoded
//!   the same way ([`decode_element`]); skin weights and joints: `Anim/SkinnedMdlReader.cs:69-113`.
//! - Index buffer: `u16` at `IndexOffset[lod] + 2 * index` (`MdlReader.cs:64-65`).
//!
//! Nothing is dropped: [`MdlFile`] keeps the whole file (`raw`), every vertex declaration as stored (136 bytes,
//! terminator and padding included), every table entry with its padding/unknown fields, the padding block before the
//! bounding boxes, and any bytes between the parsed tables and the vertex data (`runtime_tail`, see its field doc).
//! Shapes (morph targets) are parsed into tables; applying them is the caller's job.

use crate::bytes::{f16_at, f32_at, i16_at, u16_at};
use crate::cursor::{c_string, Cursor};
use crate::{FormatError, Result};

const F: &str = "MDL";
pub const VERSION_5: u32 = 0x0100_0005;
pub const VERSION_6: u32 = 0x0100_0006;
/// Size of one vertex declaration: 17 elements of 8 bytes (Lumina `VertexDeclarationStruct`).
pub const DECLARATION_SIZE: usize = 17 * 8;
const FILE_HEADER_SIZE: usize = 0x44;

/// `ModelFileHeader` (0x44 bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct FileHeader {
    pub version: u32,
    /// Size of the vertex declaration block.
    pub stack_size: u32,
    /// Size of the block from the string table to the end of the bone bounding boxes.
    pub runtime_size: u32,
    pub vertex_declaration_count: u16,
    pub material_count: u16,
    pub vertex_offset: [u32; 3],
    pub index_offset: [u32; 3],
    pub vertex_buffer_size: [u32; 3],
    pub index_buffer_size: [u32; 3],
    pub lod_count: u8,
    pub enable_index_buffer_streaming: u8,
    pub enable_edge_geometry: u8,
    pub padding: u8,
}

/// Vertex element type (Penumbra.GameData `MdlFile.VertexType`, `MdlReader.cs:85-102`).
pub mod vertex_type {
    pub const SINGLE1: u8 = 0;
    pub const SINGLE2: u8 = 1;
    pub const SINGLE3: u8 = 2;
    pub const SINGLE4: u8 = 3;
    pub const UBYTE4: u8 = 5;
    pub const SHORT2: u8 = 6;
    pub const SHORT4: u8 = 7;
    pub const NBYTE4: u8 = 8;
    pub const NSHORT2: u8 = 9;
    pub const NSHORT4: u8 = 10;
    pub const HALF2: u8 = 13;
    pub const HALF4: u8 = 14;
    pub const USHORT2: u8 = 16;
    pub const USHORT4: u8 = 17;
    /// Size in bytes of one element of this type, `None` for a type no trusted reader decodes.
    pub fn size(t: u8) -> Option<usize> {
        Some(match t {
            SINGLE1 | UBYTE4 | SHORT2 | NBYTE4 | NSHORT2 | HALF2 | USHORT2 => 4,
            SINGLE2 | SHORT4 | NSHORT4 | HALF4 | USHORT4 => 8,
            SINGLE3 => 12,
            SINGLE4 => 16,
            _ => return None,
        })
    }
    pub fn name(t: u8) -> &'static str {
        match t {
            SINGLE1 => "Single1",
            SINGLE2 => "Single2",
            SINGLE3 => "Single3",
            SINGLE4 => "Single4",
            UBYTE4 => "UByte4",
            SHORT2 => "Short2",
            SHORT4 => "Short4",
            NBYTE4 => "NByte4",
            NSHORT2 => "NShort2",
            NSHORT4 => "NShort4",
            HALF2 => "Half2",
            HALF4 => "Half4",
            USHORT2 => "UShort2",
            USHORT4 => "UShort4",
            _ => "?",
        }
    }
}

/// Vertex element usage (`MdlReader.cs:22`).
pub mod usage {
    pub const POSITION: u8 = 0;
    pub const BLEND_WEIGHTS: u8 = 1;
    pub const BLEND_INDICES: u8 = 2;
    pub const NORMAL: u8 = 3;
    pub const UV: u8 = 4;
    pub const TANGENT2: u8 = 5;
    pub const TANGENT1: u8 = 6;
    pub const COLOR: u8 = 7;
    pub fn name(u: u8) -> &'static str {
        match u {
            POSITION => "Position",
            BLEND_WEIGHTS => "BlendWeights",
            BLEND_INDICES => "BlendIndices",
            NORMAL => "Normal",
            UV => "UV",
            TANGENT2 => "Tangent2",
            TANGENT1 => "Tangent1",
            COLOR => "Color",
            _ => "?",
        }
    }
}

/// One vertex element (8 bytes: stream, offset, type, usage, usage index, 3 padding bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexElement {
    pub stream: u8,
    pub offset: u8,
    pub ty: u8,
    pub usage: u8,
    pub usage_index: u8,
    pub padding: [u8; 3],
}

/// One vertex declaration: the elements before the `stream == 255` terminator, and the 136 bytes as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexDeclaration {
    pub elements: Vec<VertexElement>,
    pub raw: Vec<u8>,
}

/// `ModelHeader` (56 bytes). Bit names of the flag bytes: Lumina `ModelFlags1/2/3`.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelHeader {
    pub radius: f32,
    pub mesh_count: u16,
    pub attribute_count: u16,
    pub submesh_count: u16,
    pub material_count: u16,
    pub bone_count: u16,
    pub bone_table_count: u16,
    pub shape_count: u16,
    pub shape_mesh_count: u16,
    pub shape_value_count: u16,
    pub lod_count: u8,
    pub flags1: u8,
    pub element_id_count: u16,
    pub terrain_shadow_mesh_count: u8,
    pub flags2: u8,
    pub model_clip_out_distance: f32,
    pub shadow_clip_out_distance: f32,
    pub culling_grid_count: u16,
    pub terrain_shadow_submesh_count: u16,
    pub flags3: u8,
    pub bg_change_material_index: u8,
    pub bg_crest_change_material_index: u8,
    /// Was `unknown6`. Established on the bytes of the human face models (`tests/models.rs`): the number of 32-byte entries
    /// stored right after the submesh bone map, before the padding block (10 on every face, 0 elsewhere).
    pub neck_morph_table_size: u8,
    /// v6: number of `u16` in the bone table arrays (`MdlV6.cs:13,33-34`). v5: Lumina's `Unknown7`.
    pub bone_table_array_count_total: u16,
    pub unknown8: u16,
    /// Was `unknown9`. Established on the bytes of the human face models: the number of 16-byte records (4 f32, the last
    /// 0 in the samples) stored after the neck morph table, before the padding block. Equals the vertex count
    /// of all meshes (all LODs) when present (`c0501f0002_fac.mdl`: 14 993), 0 on the other models. Skipped, not decoded.
    pub extra_vertex_record_count: u16,
    pub padding: [u8; 6],
}

impl ModelHeader {
    /// `ModelFlags2.ExtraLodEnabled` (0x10): three `ExtraLodStruct` follow the LODs.
    pub fn extra_lod_enabled(&self) -> bool {
        self.flags2 & 0x10 != 0
    }
}

/// `ElementIdStruct` (32 bytes): an attach point of the model (bone name offset, translation, rotation).
#[derive(Clone, Debug, PartialEq)]
pub struct ElementId {
    pub element_id: u32,
    pub parent_bone_name: u32,
    pub translate: [f32; 3],
    pub rotate: [f32; 3],
}

/// `LodStruct` (60 bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct Lod {
    pub mesh_index: u16,
    pub mesh_count: u16,
    pub model_lod_range: f32,
    pub texture_lod_range: f32,
    pub water_mesh_index: u16,
    pub water_mesh_count: u16,
    pub shadow_mesh_index: u16,
    pub shadow_mesh_count: u16,
    pub terrain_shadow_mesh_index: u16,
    pub terrain_shadow_mesh_count: u16,
    pub vertical_fog_mesh_index: u16,
    pub vertical_fog_mesh_count: u16,
    pub edge_geometry_size: u32,
    pub edge_geometry_data_offset: u32,
    pub polygon_count: u32,
    pub unknown1: u32,
    pub vertex_buffer_size: u32,
    pub index_buffer_size: u32,
    pub vertex_data_offset: u32,
    pub index_data_offset: u32,
}

/// `ExtraLodStruct` (40 bytes, present when [`ModelHeader::extra_lod_enabled`]): kept as 20 `u16` (light shaft,
/// glass, material change, crest change index/count pairs, then 12 unknown values, Lumina order).
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraLod {
    pub values: [u16; 20],
}

/// `MeshStruct` (36 bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub vertex_count: u16,
    pub padding: u16,
    pub index_count: u32,
    pub material_index: u16,
    pub submesh_index: u16,
    pub submesh_count: u16,
    pub bone_table_index: u16,
    /// First index of the mesh in its LOD's index buffer (in indices, not bytes).
    pub start_index: u32,
    pub vertex_buffer_offset: [u32; 3],
    pub vertex_buffer_stride: [u8; 3],
    pub vertex_stream_count: u8,
}

/// `TerrainShadowMeshStruct` (20 bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainShadowMesh {
    pub index_count: u32,
    pub start_index: u32,
    pub vertex_buffer_offset: u32,
    pub vertex_count: u16,
    pub submesh_index: u16,
    pub submesh_count: u16,
    pub vertex_buffer_stride: u8,
    pub padding: u8,
}

/// `SubmeshStruct` (16 bytes). `index_offset` is absolute in the LOD's index buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Submesh {
    pub index_offset: u32,
    pub index_count: u32,
    pub attribute_index_mask: u32,
    pub bone_start_index: u16,
    pub bone_count: u16,
}

/// `TerrainShadowSubmeshStruct` (12 bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainShadowSubmesh {
    pub index_offset: u32,
    pub index_count: u32,
    pub unknown1: u16,
    pub unknown2: u16,
}

/// A bone table: model bone indices addressed by the vertices' blend indices.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneTable {
    /// The used bone indices (`bone_count` of them).
    pub bones: Vec<u16>,
    /// v5: the 64 stored slots, the declared count and the 3 padding bytes as stored. v6: the table header
    /// (offset in 4-byte units, size).
    pub storage: BoneTableStorage,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BoneTableStorage {
    V5 { slots: [u16; 64], count: u8, padding: [u8; 3] },
    V6 { offset: u16, size: u16 },
}

/// `ShapeStruct` (16 bytes): one morph target, by LOD.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub string_offset: u32,
    pub name: String,
    pub shape_mesh_start_index: [u16; 3],
    pub shape_mesh_count: [u16; 3],
}

/// `ShapeMeshStruct` (12 bytes). `mesh_index_offset` is the `start_index` of the mesh the values apply to (Lumina name).
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeMesh {
    pub mesh_index_offset: u32,
    pub shape_value_count: u32,
    pub shape_value_offset: u32,
}

/// `ShapeValueStruct` (4 bytes): replaces the vertex an index points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeValue {
    pub base_indices_index: u16,
    pub replacing_vertex_index: u16,
}

/// `BoundingBoxStruct` (32 bytes): min and max as 4 floats each (w as stored).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: [f32; 4],
    pub max: [f32; 4],
}

/// A parsed `.mdl`.
#[derive(Clone, Debug)]
pub struct MdlFile {
    pub header: FileHeader,
    pub vertex_declarations: Vec<VertexDeclaration>,
    pub string_count: u16,
    pub string_padding: u16,
    pub strings: Vec<u8>,
    pub model_header: ModelHeader,
    pub element_ids: Vec<ElementId>,
    pub lods: [Lod; 3],
    pub extra_lods: Option<[ExtraLod; 3]>,
    pub meshes: Vec<Mesh>,
    pub attribute_name_offsets: Vec<u32>,
    pub terrain_shadow_meshes: Vec<TerrainShadowMesh>,
    pub submeshes: Vec<Submesh>,
    pub terrain_shadow_submeshes: Vec<TerrainShadowSubmesh>,
    pub material_name_offsets: Vec<u32>,
    pub bone_name_offsets: Vec<u32>,
    pub bone_tables: Vec<BoneTable>,
    /// v6: the `u16` bone arrays as stored (`bone_table_array_count_total` values). Empty for v5.
    pub bone_table_arrays: Vec<u16>,
    pub shapes: Vec<Shape>,
    pub shape_meshes: Vec<ShapeMesh>,
    pub shape_values: Vec<ShapeValue>,
    pub submesh_bone_map: Vec<u16>,
    /// Raw 32-byte entries of the neck morph table (see `ModelHeader::neck_morph_table_size`).
    pub neck_morph: Vec<[u8; 32]>,
    /// Bytes of the padding block before the bounding boxes (its length byte excluded).
    pub padding: Vec<u8>,
    pub bounding_boxes: BoundingBox,
    pub model_bounding_boxes: BoundingBox,
    pub water_bounding_boxes: BoundingBox,
    pub vertical_fog_bounding_boxes: BoundingBox,
    pub bone_bounding_boxes: Vec<BoundingBox>,
    /// Bytes between the end of the bone bounding boxes and `0x44 + stack_size + runtime_size`, kept raw. Not
    /// described by the trusted reader (Lumina stops after the bone boxes). Observed on every model of the packs
    /// (TEA, DSR, common, human faces included once the neck morph table is read): always
    /// `32 x culling_grid_count` bytes (`tests/models.rs` checks it); not interpreted.
    pub runtime_tail: Vec<u8>,
    /// The whole file: vertex and index buffers are read from it.
    pub raw: Vec<u8>,
}

fn bbox(c: &mut Cursor) -> Result<BoundingBox> {
    Ok(BoundingBox { min: c.f32s::<4>("bounding box")?, max: c.f32s::<4>("bounding box")? })
}

impl MdlFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut c = Cursor::new(bytes, F);
        let w = "file header";
        let header = FileHeader {
            version: c.u32(w)?,
            stack_size: c.u32(w)?,
            runtime_size: c.u32(w)?,
            vertex_declaration_count: c.u16(w)?,
            material_count: c.u16(w)?,
            vertex_offset: [c.u32(w)?, c.u32(w)?, c.u32(w)?],
            index_offset: [c.u32(w)?, c.u32(w)?, c.u32(w)?],
            vertex_buffer_size: [c.u32(w)?, c.u32(w)?, c.u32(w)?],
            index_buffer_size: [c.u32(w)?, c.u32(w)?, c.u32(w)?],
            lod_count: c.u8(w)?,
            enable_index_buffer_streaming: c.u8(w)?,
            enable_edge_geometry: c.u8(w)?,
            padding: c.u8(w)?,
        };
        if header.version != VERSION_5 && header.version != VERSION_6 {
            return Err(FormatError::unsupported(F, format!("version 0x{:08X} (5 and 6 are read)", header.version)));
        }
        debug_assert_eq!(c.pos, FILE_HEADER_SIZE);

        let mut vertex_declarations = Vec::with_capacity(header.vertex_declaration_count as usize);
        for _ in 0..header.vertex_declaration_count {
            let raw = c.bytes(DECLARATION_SIZE, "vertex declaration")?;
            let mut elements = Vec::new();
            for e in raw.chunks_exact(8) {
                if e[0] == 255 {
                    break;
                }
                elements.push(VertexElement { stream: e[0], offset: e[1], ty: e[2], usage: e[3], usage_index: e[4], padding: [e[5], e[6], e[7]] });
            }
            vertex_declarations.push(VertexDeclaration { elements, raw: raw.to_vec() });
        }

        let string_count = c.u16("string table")?;
        let string_padding = c.u16("string table")?;
        let string_size = c.u32("string table")? as usize;
        let strings = c.bytes(string_size, "string table")?.to_vec();

        let w = "model header";
        let model_header = ModelHeader {
            radius: c.f32(w)?,
            mesh_count: c.u16(w)?,
            attribute_count: c.u16(w)?,
            submesh_count: c.u16(w)?,
            material_count: c.u16(w)?,
            bone_count: c.u16(w)?,
            bone_table_count: c.u16(w)?,
            shape_count: c.u16(w)?,
            shape_mesh_count: c.u16(w)?,
            shape_value_count: c.u16(w)?,
            lod_count: c.u8(w)?,
            flags1: c.u8(w)?,
            element_id_count: c.u16(w)?,
            terrain_shadow_mesh_count: c.u8(w)?,
            flags2: c.u8(w)?,
            model_clip_out_distance: c.f32(w)?,
            shadow_clip_out_distance: c.f32(w)?,
            culling_grid_count: c.u16(w)?,
            terrain_shadow_submesh_count: c.u16(w)?,
            flags3: c.u8(w)?,
            bg_change_material_index: c.u8(w)?,
            bg_crest_change_material_index: c.u8(w)?,
            neck_morph_table_size: c.u8(w)?,
            bone_table_array_count_total: c.u16(w)?,
            unknown8: c.u16(w)?,
            extra_vertex_record_count: c.u16(w)?,
            padding: c.bytes(6, w)?.try_into().unwrap(),
        };
        let mh = &model_header;

        let mut element_ids = Vec::new();
        for _ in 0..mh.element_id_count {
            let w = "element id";
            element_ids.push(ElementId {
                element_id: c.u32(w)?,
                parent_bone_name: c.u32(w)?,
                translate: c.f32s::<3>(w)?,
                rotate: c.f32s::<3>(w)?,
            });
        }

        let read_lod = |c: &mut Cursor| -> Result<Lod> {
            let w = "lod";
            Ok(Lod {
                mesh_index: c.u16(w)?,
                mesh_count: c.u16(w)?,
                model_lod_range: c.f32(w)?,
                texture_lod_range: c.f32(w)?,
                water_mesh_index: c.u16(w)?,
                water_mesh_count: c.u16(w)?,
                shadow_mesh_index: c.u16(w)?,
                shadow_mesh_count: c.u16(w)?,
                terrain_shadow_mesh_index: c.u16(w)?,
                terrain_shadow_mesh_count: c.u16(w)?,
                vertical_fog_mesh_index: c.u16(w)?,
                vertical_fog_mesh_count: c.u16(w)?,
                edge_geometry_size: c.u32(w)?,
                edge_geometry_data_offset: c.u32(w)?,
                polygon_count: c.u32(w)?,
                unknown1: c.u32(w)?,
                vertex_buffer_size: c.u32(w)?,
                index_buffer_size: c.u32(w)?,
                vertex_data_offset: c.u32(w)?,
                index_data_offset: c.u32(w)?,
            })
        };
        let lods = [read_lod(&mut c)?, read_lod(&mut c)?, read_lod(&mut c)?];
        let extra_lods = if mh.extra_lod_enabled() {
            let one = |c: &mut Cursor| -> Result<ExtraLod> {
                let mut values = [0u16; 20];
                for v in &mut values {
                    *v = c.u16("extra lod")?;
                }
                Ok(ExtraLod { values })
            };
            Some([one(&mut c)?, one(&mut c)?, one(&mut c)?])
        } else {
            None
        };

        let mut meshes = Vec::with_capacity(mh.mesh_count as usize);
        for _ in 0..mh.mesh_count {
            let w = "mesh";
            meshes.push(Mesh {
                vertex_count: c.u16(w)?,
                padding: c.u16(w)?,
                index_count: c.u32(w)?,
                material_index: c.u16(w)?,
                submesh_index: c.u16(w)?,
                submesh_count: c.u16(w)?,
                bone_table_index: c.u16(w)?,
                start_index: c.u32(w)?,
                vertex_buffer_offset: [c.u32(w)?, c.u32(w)?, c.u32(w)?],
                vertex_buffer_stride: [c.u8(w)?, c.u8(w)?, c.u8(w)?],
                vertex_stream_count: c.u8(w)?,
            });
        }
        let attribute_name_offsets = c.u32s(mh.attribute_count as usize, "attribute names")?;
        let mut terrain_shadow_meshes = Vec::new();
        for _ in 0..mh.terrain_shadow_mesh_count {
            let w = "terrain shadow mesh";
            terrain_shadow_meshes.push(TerrainShadowMesh {
                index_count: c.u32(w)?,
                start_index: c.u32(w)?,
                vertex_buffer_offset: c.u32(w)?,
                vertex_count: c.u16(w)?,
                submesh_index: c.u16(w)?,
                submesh_count: c.u16(w)?,
                vertex_buffer_stride: c.u8(w)?,
                padding: c.u8(w)?,
            });
        }
        let mut submeshes = Vec::with_capacity(mh.submesh_count as usize);
        for _ in 0..mh.submesh_count {
            let w = "submesh";
            submeshes.push(Submesh {
                index_offset: c.u32(w)?,
                index_count: c.u32(w)?,
                attribute_index_mask: c.u32(w)?,
                bone_start_index: c.u16(w)?,
                bone_count: c.u16(w)?,
            });
        }
        let mut terrain_shadow_submeshes = Vec::new();
        for _ in 0..mh.terrain_shadow_submesh_count {
            let w = "terrain shadow submesh";
            terrain_shadow_submeshes.push(TerrainShadowSubmesh {
                index_offset: c.u32(w)?,
                index_count: c.u32(w)?,
                unknown1: c.u16(w)?,
                unknown2: c.u16(w)?,
            });
        }
        let material_name_offsets = c.u32s(mh.material_count as usize, "material names")?;
        let bone_name_offsets = c.u32s(mh.bone_count as usize, "bone names")?;

        let mut bone_tables = Vec::with_capacity(mh.bone_table_count as usize);
        let mut bone_table_arrays = Vec::new();
        if header.version == VERSION_6 {
            // MdlV6.cs:57-73
            let mut heads = Vec::new();
            for _ in 0..mh.bone_table_count {
                let start = c.pos;
                heads.push((start, c.u16("v6 bone table")?, c.u16("v6 bone table")?));
            }
            let arrays_start = c.pos;
            bone_table_arrays = c.u16s(mh.bone_table_array_count_total as usize, "v6 bone table arrays")?;
            for (start, offset, size) in heads {
                let at = start.saturating_add((offset as usize).saturating_mul(4));
                let mut tc = Cursor::at(bytes, at, F);
                let bones = tc.u16s(size as usize, "v6 bone table bones")?;
                if at < arrays_start || tc.pos > c.pos {
                    return Err(FormatError::invalid(F, format!("v6 bone table at {at} outside its arrays ({arrays_start}..{})", c.pos)));
                }
                bone_tables.push(BoneTable { bones, storage: BoneTableStorage::V6 { offset, size } });
            }
        } else {
            for _ in 0..mh.bone_table_count {
                let mut slots = [0u16; 64];
                for s in &mut slots {
                    *s = c.u16("bone table")?;
                }
                let count = c.u8("bone table")?;
                let padding: [u8; 3] = c.bytes(3, "bone table")?.try_into().unwrap();
                let bones = slots[..(count as usize).min(64)].to_vec();
                bone_tables.push(BoneTable { bones, storage: BoneTableStorage::V5 { slots, count, padding } });
            }
        }

        let mut shapes = Vec::with_capacity(mh.shape_count as usize);
        for _ in 0..mh.shape_count {
            let w = "shape";
            let string_offset = c.u32(w)?;
            shapes.push(Shape {
                string_offset,
                name: c_string(&strings, string_offset as usize),
                shape_mesh_start_index: [c.u16(w)?, c.u16(w)?, c.u16(w)?],
                shape_mesh_count: [c.u16(w)?, c.u16(w)?, c.u16(w)?],
            });
        }
        let mut shape_meshes = Vec::with_capacity(mh.shape_mesh_count as usize);
        for _ in 0..mh.shape_mesh_count {
            let w = "shape mesh";
            shape_meshes.push(ShapeMesh { mesh_index_offset: c.u32(w)?, shape_value_count: c.u32(w)?, shape_value_offset: c.u32(w)? });
        }
        let mut shape_values = Vec::with_capacity(mh.shape_value_count as usize);
        for _ in 0..mh.shape_value_count {
            let w = "shape value";
            shape_values.push(ShapeValue { base_indices_index: c.u16(w)?, replacing_vertex_index: c.u16(w)? });
        }
        let map_size = c.u32("submesh bone map")? as usize;
        if map_size % 2 != 0 {
            return Err(FormatError::invalid(F, format!("odd submesh bone map size {map_size}")));
        }
        let submesh_bone_map = c.u16s(map_size / 2, "submesh bone map")?;
        // Right after the bone map, in this order, before the padding block: `neck_morph_table_size` entries of 32 bytes
        // (observed layout on faces: a position of 3 f32, a u32, a unit vector of 3 f32, a u32 equal to 1; kept raw), then
        // `extra_vertex_record_count` records of 16 bytes (skipped).
        let mut neck_morph = Vec::with_capacity(mh.neck_morph_table_size as usize);
        for _ in 0..mh.neck_morph_table_size {
            neck_morph.push(<[u8; 32]>::try_from(c.bytes(32, "neck morph table")?).unwrap());
        }
        c.bytes(16 * mh.extra_vertex_record_count as usize, "extra vertex records")?;
        let pad = c.u8("padding")? as usize;
        let padding = c.bytes(pad, "padding")?.to_vec();
        let bounding_boxes = bbox(&mut c)?;
        let model_bounding_boxes = bbox(&mut c)?;
        let water_bounding_boxes = bbox(&mut c)?;
        let vertical_fog_bounding_boxes = bbox(&mut c)?;
        let mut bone_bounding_boxes = Vec::with_capacity(mh.bone_count as usize);
        for _ in 0..mh.bone_count {
            bone_bounding_boxes.push(bbox(&mut c)?);
        }

        let header_end = (FILE_HEADER_SIZE as u64 + header.stack_size as u64 + header.runtime_size as u64) as usize;
        if header_end as u64 != FILE_HEADER_SIZE as u64 + header.stack_size as u64 + header.runtime_size as u64 {
            return Err(FormatError::invalid(F, "the header sizes do not fit in memory"));
        }
        if c.pos > header_end {
            return Err(FormatError::invalid(F, format!("tables end at {} past the declared header end {header_end}", c.pos)));
        }
        let runtime_tail = c.bytes(header_end - c.pos, "runtime block")?.to_vec();

        let f = MdlFile {
            header,
            vertex_declarations,
            string_count,
            string_padding,
            strings,
            model_header,
            element_ids,
            lods,
            extra_lods,
            meshes,
            attribute_name_offsets,
            terrain_shadow_meshes,
            submeshes,
            terrain_shadow_submeshes,
            material_name_offsets,
            bone_name_offsets,
            bone_tables,
            bone_table_arrays,
            shapes,
            shape_meshes,
            shape_values,
            submesh_bone_map,
            neck_morph,
            padding,
            bounding_boxes,
            model_bounding_boxes,
            water_bounding_boxes,
            vertical_fog_bounding_boxes,
            bone_bounding_boxes,
            runtime_tail,
            raw: bytes.to_vec(),
        };
        if f.vertex_declarations.len() < f.meshes.len() {
            return Err(FormatError::invalid(F, format!("{} meshes but {} vertex declarations", f.meshes.len(), f.vertex_declarations.len())));
        }
        // Work budget of a hostile file: the vertex and index data of the meshes are distinct parts of the file, so what the meshes claim
        // cannot exceed the file. Without it a few thousand mesh records that all name the same bytes make every decode read them again (and
        // a stride of 0 reads one vertex for 65535). Measured on the 1275 models of the packs (docs/tech/skin-share.md, audit): the vertex
        // data is at most 0.94 of a file, the indices 0.51, the vertex count under a file's size.
        let size = bytes.len() as u64;
        let vertices: u64 = f.meshes.iter().map(|m| m.vertex_count as u64).sum();
        let vertex_bytes: u64 = f.meshes.iter().map(|m| m.vertex_count as u64 * m.vertex_buffer_stride.iter().map(|&s| s as u64).sum::<u64>()).sum();
        let index_bytes: u64 = f.meshes.iter().map(|m| m.index_count as u64 * 2).sum();
        if vertices > size || vertex_bytes > size || index_bytes > size {
            return Err(FormatError::invalid(F, format!("the meshes claim {vertices} vertices ({vertex_bytes} bytes) and {index_bytes} bytes of indices in a {size} byte file")));
        }
        Ok(f)
    }

    /// Reads and parses a model from a source.
    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    pub fn string(&self, offset: u32) -> String {
        c_string(&self.strings, offset as usize)
    }
    /// Material names, by material index (character models: relative `/mt_….mtrl`; bg models: absolute paths).
    pub fn material_names(&self) -> Vec<String> {
        self.material_name_offsets.iter().map(|&o| self.string(o)).collect()
    }
    /// Model bone names, by model bone index.
    pub fn bone_names(&self) -> Vec<String> {
        self.bone_name_offsets.iter().map(|&o| self.string(o)).collect()
    }
    /// The neck morph table of a face model as (position, normal) pairs, model space: the `neck_morph_table_size` ring vertices where the
    /// face meets the neck of the body of its race (entry = position `f32` x 3, `u32`, unit normal `f32` x 3, `u32`). The positions are
    /// those of the body's neck ring once `human.pbd` has moved it to the race; empty for every model that is not a face.
    pub fn neck_ring(&self) -> Vec<([f32; 3], [f32; 3])> {
        let f = |e: &[u8; 32], o: usize| f32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]);
        self.neck_morph.iter().map(|e| ([f(e, 0), f(e, 4), f(e, 8)], [f(e, 16), f(e, 20), f(e, 24)])).collect()
    }
    /// Attribute names (`atr_a`…), by bit of the submesh attribute masks (`MdlReader.cs:24-25`).
    pub fn attribute_names(&self) -> Vec<String> {
        self.attribute_name_offsets.iter().map(|&o| self.string(o)).collect()
    }
    /// Number of LODs that hold meshes (`FileHeader.lod_count`, at most 3).
    pub fn lod_count(&self) -> usize {
        (self.header.lod_count as usize).min(3)
    }
    /// Mesh indices of a LOD (`MdlReader.cs:34-35`).
    pub fn lod_meshes(&self, lod: usize) -> std::ops::Range<usize> {
        let Some(l) = self.lods.get(lod) else { return 0..0 };
        l.mesh_index as usize..l.mesh_index as usize + l.mesh_count as usize
    }

    /// Mesh indices of the "vertical fog" range of a LOD (`LodStruct.vertical_fog_mesh_index / count`, Lumina
    /// `VerticalFogMeshIndex / Count`), clamped to the meshes that exist. Meshes of this range are not in
    /// [`Self::lod_meshes`]; they use `verticalfog.shpk` materials.
    pub fn vertical_fog_meshes(&self, lod: usize) -> std::ops::Range<usize> {
        let Some(l) = self.lods.get(lod) else { return 0..0 };
        let a = (l.vertical_fog_mesh_index as usize).min(self.meshes.len());
        a..(a + l.vertical_fog_mesh_count as usize).min(self.meshes.len())
    }

    /// Every element of a mesh, decoded like `MdlReader.ReadElement` (one `[f32; 4]` per vertex).
    pub fn mesh_attributes(&self, lod: usize, mesh: usize) -> Result<Vec<VertexAttribute>> {
        let m = self.meshes.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} out of range")))?;
        let decl = self.vertex_declarations.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} has no vertex declaration")))?;
        let n = m.vertex_count as usize;
        // Untrusted count: a vertex takes at least a byte of the file, so more vertices than bytes is a lie
        // (and a zero stride would otherwise let a tiny file ask for gigabytes).
        if n > self.raw.len() {
            return Err(FormatError::invalid(F, format!("mesh {mesh}: {n} vertices in a {} byte file", self.raw.len())));
        }
        let mut out = Vec::with_capacity(decl.elements.len());
        for el in &decl.elements {
            let size = vertex_type::size(el.ty).ok_or_else(|| {
                FormatError::unsupported(F, format!("vertex element type {} (usage {}) in mesh {mesh}", el.ty, el.usage))
            })?;
            let s = el.stream as usize;
            if s >= 3 {
                return Err(FormatError::invalid(F, format!("mesh {mesh}: vertex stream {s}")));
            }
            let stride = m.vertex_buffer_stride[s] as usize;
            let base = self.header.vertex_offset.get(lod).map(|&o| o as u64).ok_or_else(|| FormatError::invalid(F, format!("lod {lod} out of range")))? + m.vertex_buffer_offset[s] as u64;
            // the first and the last vertex both lie in the file (64-bit arithmetic: nothing wraps on a 32-bit target)
            let at = |v: u64| base + v * stride as u64 + el.offset as u64;
            if n > 0 && (at(0) + size as u64 > self.raw.len() as u64 || at(n as u64 - 1) + size as u64 > self.raw.len() as u64) {
                return Err(FormatError::invalid(F, format!("mesh {mesh}: vertices of the element at {} past the file end", at(0))));
            }
            let mut data = Vec::with_capacity(n);
            for v in 0..n {
                data.push(decode_element(&self.raw, at(v as u64) as usize, el.ty));
            }
            out.push(VertexAttribute { element: *el, data });
        }
        Ok(out)
    }

    /// The `index_count` indices of a mesh, from `start_index` in its LOD's index buffer (mesh-relative vertex indices).
    pub fn mesh_indices(&self, lod: usize, mesh: usize) -> Result<Vec<u16>> {
        let m = self.meshes.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} out of range")))?;
        self.indices(lod, m.start_index, m.index_count)
    }

    /// `count` indices from absolute index `first` of a LOD's index buffer.
    pub fn indices(&self, lod: usize, first: u32, count: u32) -> Result<Vec<u16>> {
        let base = self.header.index_offset.get(lod).map(|&o| o as u64).ok_or_else(|| FormatError::invalid(F, format!("lod {lod} out of range")))?;
        // an index is 2 bytes of the file: more of them than the file holds is a lie (and the loop below would run to 4 billion)
        if count as u64 > self.raw.len() as u64 / 2 {
            return Err(FormatError::invalid(F, format!("{count} indices in a {} byte file", self.raw.len())));
        }
        (0..count as u64)
            .map(|i| {
                let at = base + (first as u64 + i) * 2;
                usize::try_from(at)
                    .ok()
                    .and_then(|at| u16_at(&self.raw, at))
                    .ok_or_else(|| FormatError::invalid(F, format!("index {} past the file end", first as u64 + i)))
            })
            .collect()
    }

    /// Indices of the submeshes of `mesh` that `keep` accepts (given their attribute mask), in submesh order;
    /// every submesh when the mesh has none or `keep` is `None` (`MdlReader.cs:66-79`).
    pub fn mesh_indices_filtered(&self, lod: usize, mesh: usize, keep: Option<&dyn Fn(u32) -> bool>) -> Result<Vec<u16>> {
        let m = self.meshes.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} out of range")))?;
        let Some(keep) = keep else { return self.mesh_indices(lod, mesh) };
        if m.submesh_count == 0 {
            return self.mesh_indices(lod, mesh);
        }
        let mut out = Vec::new();
        for s in m.submesh_index as usize..m.submesh_index as usize + m.submesh_count as usize {
            let sub = self.submeshes.get(s).ok_or_else(|| FormatError::invalid(F, format!("submesh {s} out of range")))?;
            if keep(sub.attribute_index_mask) {
                out.extend(self.indices(lod, sub.index_offset, sub.index_count)?);
                // the submeshes of a mesh are distinct runs of the index buffer: together they cannot hold more indices than the file
                // (submeshes that name the same run again and again would multiply the output by their number)
                if out.len() > self.raw.len() / 2 {
                    return Err(FormatError::invalid(F, format!("mesh {mesh}: the submeshes name more indices than the file holds")));
                }
            }
        }
        Ok(out)
    }

    /// Applies the shapes (morph targets) `active` names to the index list of a mesh, as the game does for its shape mask: each value of
    /// each active shape of the LOD replaces the index at `base_indices_index` (a position in the mesh's own index list) by
    /// `replacing_vertex_index` (a vertex of the same mesh: the model stores the moved vertices after the ones the base list uses, so the
    /// whole vertex, normal and weights included, is swapped). `full` is the mesh's complete list ([`Self::mesh_indices`]). The shapes
    /// are applied in table order (the later one wins where two touch the same index); a value that points outside the mesh is skipped
    /// (the list stays valid). Returns the number of indices replaced.
    pub fn apply_shapes(&self, lod: usize, mesh: usize, full: &mut [u16], active: &dyn Fn(&str) -> bool) -> usize {
        let Some(m) = self.meshes.get(mesh) else { return 0 };
        let mut replaced = 0;
        for s in self.shapes.iter().filter(|s| active(&s.name)) {
            let (Some(&start), Some(&count)) = (s.shape_mesh_start_index.get(lod), s.shape_mesh_count.get(lod)) else { continue };
            for sm in self.shape_meshes.iter().skip(start as usize).take(count as usize) {
                if sm.mesh_index_offset != m.start_index || m.index_count == 0 {
                    continue;
                }
                let from = sm.shape_value_offset as usize;
                let Some(values) = self.shape_values.get(from..from.saturating_add(sm.shape_value_count as usize)) else { continue };
                for v in values {
                    if v.replacing_vertex_index < m.vertex_count && (v.base_indices_index as usize) < full.len() {
                        full[v.base_indices_index as usize] = v.replacing_vertex_index;
                        replaced += 1;
                    }
                }
            }
        }
        replaced
    }

    /// [`Self::mesh_indices_filtered`] with the shapes `active` names applied first (the replacements address the mesh's whole index
    /// list, so they are made before the submeshes `keep` refuses are cut out). Without an active shape of this mesh it is exactly the
    /// unshaped list. The second value is the number of indices replaced.
    pub fn mesh_indices_shaped(&self, lod: usize, mesh: usize, keep: Option<&dyn Fn(u32) -> bool>, active: &dyn Fn(&str) -> bool) -> Result<(Vec<u16>, usize)> {
        if !self.shapes.iter().any(|s| active(&s.name)) {
            return Ok((self.mesh_indices_filtered(lod, mesh, keep)?, 0));
        }
        let m = self.meshes.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} out of range")))?;
        let mut full = self.mesh_indices(lod, mesh)?;
        let replaced = self.apply_shapes(lod, mesh, &mut full, active);
        let Some(keep) = keep.filter(|_| m.submesh_count > 0) else { return Ok((full, replaced)) };
        let mut out = Vec::new();
        for s in m.submesh_index as usize..m.submesh_index as usize + m.submesh_count as usize {
            let sub = self.submeshes.get(s).ok_or_else(|| FormatError::invalid(F, format!("submesh {s} out of range")))?;
            if !keep(sub.attribute_index_mask) {
                continue;
            }
            let from = (sub.index_offset as usize).checked_sub(m.start_index as usize);
            let run = from.and_then(|f| full.get(f..f.checked_add(sub.index_count as usize)?));
            out.extend_from_slice(run.ok_or_else(|| FormatError::invalid(F, format!("submesh {s} lies outside mesh {mesh}'s index list")))?);
        }
        Ok((out, replaced))
    }

    /// Geometry of one mesh in the shape the exporters use (`SkinnedMdlReader.Read`): positions, normals, the UV element
    /// (xy = UV0, zw = UV1), colour (default 1), weights normalised to sum 1 and model bone indices (bone table applied).
    pub fn mesh_geometry(&self, lod: usize, mesh: usize) -> Result<MeshGeometry> {
        let attrs = self.mesh_attributes(lod, mesh)?;
        let m = self.meshes.get(mesh).ok_or_else(|| FormatError::invalid(F, format!("mesh {mesh} out of range")))?;
        let n = m.vertex_count as usize;
        let names = self.material_names();
        let mut g = MeshGeometry {
            material: names.get(m.material_index as usize).cloned().unwrap_or_default(),
            positions: vec![[0.0; 3]; n],
            normals: vec![[0.0; 3]; n],
            uvs: vec![[0.0; 4]; n],
            colors: vec![[1.0; 4]; n],
            tangents: None,
            flows: None,
            weights: vec![[0.0; 4]; n],
            joints: vec![[0; 4]; n],
            skinned: false,
            warnings: Vec::new(),
            indices: Vec::new(),
        };
        let table: &[u16] = self.bone_tables.get(m.bone_table_index as usize).map(|t| t.bones.as_slice()).unwrap_or(&[]);
        let (mut has_w, mut has_j) = (false, false);
        let mut wide_w: Option<Vec<[f32; 4]>> = None;
        let mut wide_j: Option<Vec<[u16; 4]>> = None;
        // Same last-element-wins assignment as the C# switch (MdlReader.cs:45-62), except for the colour: a mesh can carry two
        // colour elements (usage indices 0 and 1: the 8.0 hair and the dressed-up garments do), and only the first is the vertex colour
        // the pixel shaders multiply (the export writes it as `COLOR_0`, the second as `COLOR_1`); the second one is near black.
        let first_color = attrs.iter().filter(|a| a.element.usage == usage::COLOR).map(|a| a.element.usage_index).min();
        for a in &attrs {
            for (v, val) in a.data.iter().enumerate() {
                match a.element.usage {
                    usage::POSITION => g.positions[v] = [val[0], val[1], val[2]],
                    usage::NORMAL => g.normals[v] = [val[0], val[1], val[2]],
                    usage::UV => g.uvs[v] = *val,
                    usage::COLOR if Some(a.element.usage_index) == first_color => g.colors[v] = *val,
                    usage::TANGENT1 => g.tangents.get_or_insert_with(|| vec![[0.0; 4]; n])[v] = *val,
                    usage::TANGENT2 => g.flows.get_or_insert_with(|| vec![[0.0; 4]; n])[v] = *val,
                    usage::BLEND_WEIGHTS => {
                        has_w = true;
                        g.weights[v] = match a.element.ty {
                            vertex_type::USHORT2 => [val[0] / 65535.0, val[1] / 65535.0, 0.0, 0.0],
                            // 8 influences: 4 lanes of `u16`, the first four weights in the low bytes, the rest in the high
                            // ones (checked on the bytes of a DSR face: the 8 bytes sum to 255)
                            vertex_type::USHORT4 => {
                                let b: Vec<f32> = val.iter().map(|x| (*x as u32 & 0xFF) as f32 / 255.0).collect();
                                wide_w.get_or_insert_with(|| vec![[0.0; 4]; n])[v] = val.map(|x| ((x as u32 >> 8) & 0xFF) as f32 / 255.0);
                                [b[0], b[1], b[2], b[3]]
                            }
                            _ => *val,
                        };
                    }
                    usage::BLEND_INDICES => {
                        has_j = true;
                        let wide = a.element.ty == vertex_type::USHORT4;
                        for k in 0..4 {
                            let raw = val[k].round() as u32;
                            // USHORT4 indices: low byte = influence k, high byte = influence 4 + k
                            let local = if wide { (raw & 0xFF) as usize } else { raw as usize };
                            if wide {
                                wide_j.get_or_insert_with(|| vec![[0; 4]; n])[v][k] = table.get(((raw >> 8) & 0xFF) as usize).copied().unwrap_or(0);
                            }
                            if let Some(&b) = table.get(local) {
                                g.joints[v][k] = b;
                            } else {
                                g.joints[v][k] = 0;
                                g.warnings.push(format!("mesh {mesh}: vertex {v} blend index {local} outside its bone table"));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // 8-influence vertices: the renderer skins with 4, so the four largest weights are kept (renormalised below)
        if let (Some(ww), Some(wj)) = (&wide_w, &wide_j) {
            let mut cut = 0usize;
            for v in 0..n {
                let mut all: Vec<(f32, u16)> = (0..4).map(|k| (g.weights[v][k], g.joints[v][k])).chain((0..4).map(|k| (ww[v][k], wj[v][k]))).filter(|x| x.0 > 0.0).collect();
                if all.len() > 4 {
                    cut += 1;
                }
                all.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                g.weights[v] = [0.0; 4];
                g.joints[v] = [0; 4];
                for (k, (w, j)) in all.into_iter().take(4).enumerate() {
                    g.weights[v][k] = w;
                    g.joints[v][k] = j;
                }
            }
            if cut > 0 {
                g.warnings.push(format!("mesh {mesh}: {cut} vertices have more than 4 influences: the 4 largest kept"));
            }
        }
        g.skinned = has_w && has_j;
        if !g.skinned {
            for w in &mut g.weights {
                *w = [1.0, 0.0, 0.0, 0.0];
            }
        }
        for v in 0..n {
            let w = g.weights[v];
            let sum = w[0] + w[1] + w[2] + w[3];
            if sum <= 1e-6 {
                g.weights[v] = [1.0, 0.0, 0.0, 0.0];
                g.joints[v] = [0; 4];
            } else {
                g.weights[v] = w.map(|x| x / sum);
            }
        }
        g.indices = self.mesh_indices(lod, mesh)?;
        Ok(g)
    }
}

/// One decoded vertex element of a mesh.
#[derive(Clone, Debug)]
pub struct VertexAttribute {
    pub element: VertexElement,
    pub data: Vec<[f32; 4]>,
}

/// Mesh geometry as the exporters build it (see [`MdlFile::mesh_geometry`]).
#[derive(Clone, Debug)]
pub struct MeshGeometry {
    pub material: String,
    pub positions: Vec<[f32; 3]>,
    /// As stored (not normalised; the exporters normalise and replace a zero normal by +Y).
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 4]>,
    pub colors: Vec<[f32; 4]>,
    /// `Tangent1` when present.
    pub tangents: Option<Vec<[f32; 4]>>,
    /// `Tangent2` when present: the strand direction ("flow") of the hair meshes (hair.shpk's `v7`), same encoding as `tangents`.
    pub flows: Option<Vec<[f32; 4]>>,
    pub weights: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    /// The mesh has both blend weights and blend indices.
    pub skinned: bool,
    pub warnings: Vec<String>,
    pub indices: Vec<u16>,
}

/// `MdlReader.ReadElement` (MdlReader.cs:85-102): component values, missing components (0, 0, 1) as in the C#.
/// The caller checks the type with [`vertex_type::size`]; an unknown type gives zeros like the C#.
pub fn decode_element(d: &[u8], o: usize, ty: u8) -> [f32; 4] {
    use vertex_type::*;
    let f = |k: usize| f32_at(d, o + 4 * k).unwrap_or(0.0);
    let s = |k: usize| i16_at(d, o + 2 * k).unwrap_or(0) as f32;
    let us = |k: usize| u16_at(d, o + 2 * k).unwrap_or(0) as f32;
    let h = |k: usize| f16_at(d, o + 2 * k).unwrap_or(0.0);
    let b = |k: usize| d.get(o + k).copied().unwrap_or(0) as f32;
    match ty {
        SINGLE1 => [f(0), 0.0, 0.0, 1.0],
        SINGLE2 => [f(0), f(1), 0.0, 1.0],
        SINGLE3 => [f(0), f(1), f(2), 1.0],
        SINGLE4 => [f(0), f(1), f(2), f(3)],
        UBYTE4 => [b(0), b(1), b(2), b(3)],
        SHORT2 => [s(0), s(1), 0.0, 1.0],
        SHORT4 => [s(0), s(1), s(2), s(3)],
        NBYTE4 => [b(0) / 255.0, b(1) / 255.0, b(2) / 255.0, b(3) / 255.0],
        NSHORT2 => [s(0) / 32767.0, s(1) / 32767.0, 0.0, 1.0],
        NSHORT4 => [s(0) / 32767.0, s(1) / 32767.0, s(2) / 32767.0, s(3) / 32767.0],
        HALF2 => [h(0), h(1), 0.0, 1.0],
        HALF4 => [h(0), h(1), h(2), h(3)],
        USHORT2 => [us(0), us(1), 0.0, 1.0],
        USHORT4 => [us(0), us(1), us(2), us(3)],
        _ => [0.0; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_decoding_matches_the_csharp_table() {
        let d = [0x00, 0x3c, 0x00, 0xc0, 0xff, 0x7f, 0x01, 0x80];
        assert_eq!(decode_element(&d, 0, vertex_type::HALF2), [1.0, -2.0, 0.0, 1.0]);
        assert_eq!(decode_element(&d, 4, vertex_type::NSHORT2), [1.0, -32767.0 / 32767.0, 0.0, 1.0]);
        assert_eq!(decode_element(&[255, 0, 51, 255], 0, vertex_type::NBYTE4), [1.0, 0.0, 0.2, 1.0]);
        assert_eq!(decode_element(&[3, 0, 1, 2], 0, vertex_type::UBYTE4), [3.0, 0.0, 1.0, 2.0]);
        assert_eq!(decode_element(&[1, 0, 2, 0], 0, vertex_type::USHORT2), [1.0, 2.0, 0.0, 1.0]);
        assert_eq!(decode_element(&[0; 4], 0, 99), [0.0; 4]);
        assert!(vertex_type::size(99).is_none());
    }

    /// A synthetic one-mesh model (3 skinned vertices, one submesh, 2 bones, one shape) laid out like `MdlV6.cs`
    /// reads it; `v6` picks the bone table layout.
    fn synthetic(v6: bool) -> Vec<u8> {
        let strings = b"atr_a\0mat.mtrl\0j_a\0j_b\0shp_x\0".to_vec();
        let mut rt = Vec::new(); // runtime block: from the string count to the end of the bone boxes
        rt.extend(5u16.to_le_bytes());
        rt.extend(0u16.to_le_bytes());
        rt.extend((strings.len() as u32).to_le_bytes());
        rt.extend(&strings);
        // model header (56 bytes)
        rt.extend(1.5f32.to_le_bytes());
        for c in [1u16, 1, 1, 1, 2, 1, 1, 1, 1] {
            rt.extend(c.to_le_bytes()); // meshes, attributes, submeshes, materials, bones, bone tables, shapes, shape meshes, shape values
        }
        rt.extend([1u8, 0]); // lod count, flags1
        rt.extend(0u16.to_le_bytes()); // element ids
        rt.extend([0u8, 0x10]); // terrain shadow meshes, flags2 (extra lods)
        rt.extend(0f32.to_le_bytes());
        rt.extend(0f32.to_le_bytes());
        rt.extend(0u16.to_le_bytes()); // culling grid
        rt.extend(0u16.to_le_bytes()); // terrain shadow submeshes
        rt.extend([0u8; 4]);
        rt.extend((if v6 { 2u16 } else { 0 }).to_le_bytes());
        rt.extend([0u8; 4 + 6]);
        // 3 lods
        let mut lod0 = vec![0u8; 60];
        lod0[2..4].copy_from_slice(&1u16.to_le_bytes());
        rt.extend(&lod0);
        rt.extend([0u8; 120]);
        rt.extend((1..=60u16).flat_map(|x| x.to_le_bytes())); // 3 extra lods = 60 u16
        // mesh
        rt.extend(3u16.to_le_bytes());
        rt.extend(0u16.to_le_bytes());
        rt.extend(3u32.to_le_bytes());
        rt.extend([0u16, 0, 1, 0].iter().flat_map(|x| x.to_le_bytes()));
        rt.extend(0u32.to_le_bytes());
        rt.extend([0u8; 12]);
        rt.extend([28u8, 0, 0, 1]);
        rt.extend(0u32.to_le_bytes()); // attribute name offset
        rt.extend([0u32, 3, 1].iter().flat_map(|x| x.to_le_bytes())); // submesh
        rt.extend([0u16, 2].iter().flat_map(|x| x.to_le_bytes()));
        rt.extend(6u32.to_le_bytes()); // material name
        rt.extend([15u32, 19].iter().flat_map(|x| x.to_le_bytes())); // bone names
        if v6 {
            rt.extend([1u16, 2].iter().flat_map(|x| x.to_le_bytes())); // table header: offset 1 (x4 bytes), size 2
            rt.extend([1u16, 0].iter().flat_map(|x| x.to_le_bytes()));
        } else {
            let mut slots = [0u16; 64];
            slots[0] = 1;
            rt.extend(slots.iter().flat_map(|x| x.to_le_bytes()));
            rt.extend([2u8, 0, 0, 0]);
        }
        rt.extend(23u32.to_le_bytes()); // shape
        rt.extend([0u16, 0, 0, 1, 0, 0].iter().flat_map(|x| x.to_le_bytes()));
        rt.extend([0u32, 1, 0].iter().flat_map(|x| x.to_le_bytes())); // shape mesh
        rt.extend([2u16, 0].iter().flat_map(|x| x.to_le_bytes())); // shape value
        rt.extend(4u32.to_le_bytes());
        rt.extend([0u16, 1].iter().flat_map(|x| x.to_le_bytes()));
        rt.extend([2u8, 0xAB, 0xCD]); // padding
        for b in 0..6 {
            rt.extend((0..8).flat_map(|k| ((b * 8 + k) as f32).to_le_bytes()));
        }
        // declaration: position Single3 @0, weights NByte4 @12, indices UByte4 @16
        let mut decl = vec![0u8; DECLARATION_SIZE];
        decl[..8].copy_from_slice(&[0, 0, vertex_type::SINGLE3, usage::POSITION, 0, 0, 0, 0]);
        decl[8..16].copy_from_slice(&[0, 12, vertex_type::NBYTE4, usage::BLEND_WEIGHTS, 0, 0, 0, 0]);
        decl[16..24].copy_from_slice(&[0, 16, vertex_type::UBYTE4, usage::BLEND_INDICES, 0, 0, 0, 0]);
        // two colour elements: usage index 0 is the vertex colour, index 1 a second set that must not replace it
        decl[24..32].copy_from_slice(&[0, 20, vertex_type::NBYTE4, usage::COLOR, 0, 0, 0, 0]);
        decl[32..40].copy_from_slice(&[0, 24, vertex_type::NBYTE4, usage::COLOR, 1, 0, 0, 0]);
        decl[40] = 255;
        let vtx_off = (FILE_HEADER_SIZE + DECLARATION_SIZE + rt.len()) as u32;
        let mut vb = Vec::new();
        for v in 0..3u8 {
            vb.extend([v as f32, 1.0, 2.0].iter().flat_map(|x| x.to_le_bytes()));
            vb.extend([255u8, 0, 0, 0]);
            vb.extend([v % 2, 0, 0, 0]);
            vb.extend([255u8, 255, 255, 255]); // colour 0: white
            vb.extend([51u8, 0, 0, 255]); // colour 1: near black
        }
        let ib: Vec<u8> = [0u16, 1, 2].iter().flat_map(|x| x.to_le_bytes()).collect();
        let mut d = Vec::new();
        d.extend((if v6 { VERSION_6 } else { VERSION_5 }).to_le_bytes());
        d.extend((DECLARATION_SIZE as u32).to_le_bytes());
        d.extend((rt.len() as u32).to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend([vtx_off, 0, 0, vtx_off + vb.len() as u32, 0, 0, vb.len() as u32, 0, 0, ib.len() as u32, 0, 0].iter().flat_map(|x| x.to_le_bytes()));
        d.extend([1u8, 0, 0, 0]);
        d.extend(&decl);
        d.extend(&rt);
        d.extend(&vb);
        d.extend(&ib);
        d
    }

    #[test]
    fn synthetic_models_v5_and_v6() {
        for v6 in [false, true] {
            let f = MdlFile::parse(&synthetic(v6)).unwrap_or_else(|e| panic!("v6={v6}: {e}"));
            assert!(f.runtime_tail.is_empty());
            assert_eq!(f.material_names(), vec!["mat.mtrl"]);
            assert_eq!(f.bone_names(), vec!["j_a", "j_b"]);
            assert_eq!(f.attribute_names(), vec!["atr_a"]);
            assert_eq!(f.bone_tables[0].bones, vec![1, 0]);
            assert_eq!(f.extra_lods.as_ref().unwrap()[2].values[19], 60);
            assert_eq!(f.shapes[0].name, "shp_x");
            assert_eq!(f.shape_meshes[0].shape_value_count, 1);
            assert_eq!(f.shape_values[0], ShapeValue { base_indices_index: 2, replacing_vertex_index: 0 });
            assert_eq!(f.submesh_bone_map, vec![0, 1]);
            assert_eq!(f.padding, vec![0xAB, 0xCD]);
            assert_eq!(f.bone_bounding_boxes[1].max[3], 47.0);
            let g = f.mesh_geometry(0, 0).unwrap();
            assert_eq!(g.positions[2], [2.0, 1.0, 2.0]);
            assert!(g.skinned);
            // local index 1 -> table[1] = model bone 0; local 0 -> table[0] = bone 1
            assert_eq!(g.joints.iter().map(|j| j[0]).collect::<Vec<_>>(), vec![1, 0, 1]);
            assert_eq!(g.weights[0], [1.0, 0.0, 0.0, 0.0]);
            assert!(g.colors.iter().all(|c| *c == [1.0; 4]), "the vertex colour is the first colour element, not the last");
            assert_eq!(g.indices, vec![0, 1, 2]);
            assert_eq!(f.mesh_indices_filtered(0, 0, Some(&|m| m & 1 == 0)).unwrap(), Vec::<u16>::new());
            // the shape swaps the index at position 2 for vertex 0; an inactive shape, an unknown name or a refused submesh change nothing
            let on = |n: &str| n == "shp_x";
            let mut idx = f.mesh_indices(0, 0).unwrap();
            assert_eq!(f.apply_shapes(0, 0, &mut idx, &on), 1);
            assert_eq!(idx, vec![0, 1, 0]);
            assert_eq!(f.mesh_indices_shaped(0, 0, None, &on).unwrap(), (vec![0, 1, 0], 1));
            assert_eq!(f.mesh_indices_shaped(0, 0, Some(&|m| m & 1 != 0), &on).unwrap(), (vec![0, 1, 0], 1));
            assert_eq!(f.mesh_indices_shaped(0, 0, Some(&|m| m & 1 == 0), &on).unwrap(), (Vec::new(), 1));
            assert_eq!(f.mesh_indices_shaped(0, 0, None, &|n| n == "shp_none").unwrap(), (vec![0, 1, 2], 0));
            let mut bad = f.clone();
            bad.shape_values[0].replacing_vertex_index = 3;
            assert_eq!(bad.mesh_indices_shaped(0, 0, None, &on).unwrap(), (vec![0, 1, 2], 0), "a vertex outside the mesh is not used");
            if v6 {
                assert_eq!(f.bone_table_arrays, vec![1, 0]);
                assert_eq!(f.bone_tables[0].storage, BoneTableStorage::V6 { offset: 1, size: 2 });
            }
        }
    }

    #[test]
    fn an_overstated_vertex_count_is_an_error() {
        let mut f = MdlFile::parse(&synthetic(true)).unwrap();
        assert!(f.raw.len() < u16::MAX as usize);
        f.meshes[0].vertex_count = u16::MAX;
        assert!(f.mesh_attributes(0, 0).is_err());
    }

    #[test]
    fn rejects_other_versions_and_short_files() {
        assert!(matches!(MdlFile::parse(&[0u8; 8]), Err(FormatError::Invalid { .. })));
        let mut d = vec![0u8; 0x44];
        d[0..4].copy_from_slice(&0x0100_0004u32.to_le_bytes());
        assert!(matches!(MdlFile::parse(&d), Err(FormatError::Unsupported { .. })));
    }
}
