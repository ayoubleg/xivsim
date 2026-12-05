//! Models embedded in an AVFX (`Modl` chunks): particle meshes and emitter vertices.
//!
//! Port of `Waju-Sims/tools/XivExport/Vfx/Avfx/AvfxMesh.cs` (from VFXEditor, MIT, 0ceal0t:
//! `VFXEditor/Formats/AvfxFormat/Model/AvfxVertexes.cs`, `AvfxIndexes.cs`, `AvfxEmitVertexes.cs`, `AvfxNumbers.cs`).
//! Unlike the C# reader, every stored component is kept (position w, tangent, uv3, uv4), and normals stay as stored;
//! [`ModelVertex::normal`] gives the same normalised vector as the C# reader.

use super::chunk::{Chunk, ChunkList};
use crate::bytes::{f16_at, f32_at, i16_at, u16_at};

/// `VDrw` record size: position 4 x f16, normal 4 x u8, tangent 4 x u8, colour 4 x u8, uv1..uv4 2 x f16 each.
pub const VERTEX_SIZE: usize = 36;
/// `VEmt` record size: position 3 x f32, normal 3 x f32, colour 4 x u8.
pub const EMIT_VERTEX_SIZE: usize = 28;

/// One drawable vertex (`VDrw`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelVertex {
    /// x, y, z, w (w is stored; the C# reader does not read it).
    pub position: [f32; 4],
    /// Stored bytes; the signed component is `byte - 128` (AvfxMesh.cs:50).
    pub normal_raw: [u8; 4],
    /// Stored bytes, same encoding as the normal.
    pub tangent_raw: [u8; 4],
    /// RGBA bytes.
    pub color: [u8; 4],
    /// uv1..uv4.
    pub uv: [[f32; 2]; 4],
}

impl ModelVertex {
    fn parse(r: &[u8]) -> ModelVertex {
        let h = |o| f16_at(r, o).unwrap_or(0.0);
        let b4 = |o: usize| [r[o], r[o + 1], r[o + 2], r[o + 3]];
        ModelVertex {
            position: [h(0), h(2), h(4), h(6)],
            normal_raw: b4(8),
            tangent_raw: b4(12),
            color: b4(16),
            uv: [[h(20), h(22)], [h(24), h(26)], [h(28), h(30)], [h(32), h(34)]],
        }
    }
    /// The normal as the C# reader computes it: (x, y, z) = stored byte - 128, normalised in f32; +Y when zero.
    pub fn normal(&self) -> [f32; 3] {
        let n = [self.normal_raw[0] as f32 - 128.0, self.normal_raw[1] as f32 - 128.0, self.normal_raw[2] as f32 - 128.0];
        let len_sq = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        if len_sq > 0.0 {
            let len = len_sq.sqrt();
            [n[0] / len, n[1] / len, n[2] / len]
        } else {
            [0.0, 1.0, 0.0]
        }
    }
    /// Colour in 0..1 (byte / 255).
    pub fn color_f32(&self) -> [f32; 4] {
        self.color.map(|c| c as f32 / 255.0)
    }
}

/// One emitter vertex (`VEmt`, used by Model emitters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [u8; 4],
}

/// A `Modl` chunk decoded. Records that do not fill their size are ignored here, as in C#; the raw chunk keeps them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Model {
    pub vertices: Vec<ModelVertex>,
    /// `VIdx`: u16 indices, 3 per triangle (the C# reader reads them as i16).
    pub indices: Vec<u16>,
    pub emit_vertices: Vec<EmitVertex>,
    /// `VNum`: generation order of the emitter vertices (i16 each).
    pub emit_order: Vec<i16>,
}

impl Model {
    pub fn from_chunk(model: &Chunk) -> Model {
        let raw = |tag: &str| model.child(tag).map(|c| c.raw()).unwrap_or(&[]);
        let vertices = raw("VDrw").chunks_exact(VERTEX_SIZE).map(ModelVertex::parse).collect();
        let emit_vertices = raw("VEmt")
            .chunks_exact(EMIT_VERTEX_SIZE)
            .map(|r| {
                let f = |o| f32_at(r, o).unwrap_or(0.0);
                EmitVertex {
                    position: [f(0), f(4), f(8)],
                    normal: [f(12), f(16), f(20)],
                    color: [r[24], r[25], r[26], r[27]],
                }
            })
            .collect();
        let emit_order = raw("VNum").chunks_exact(2).map(|r| i16_at(r, 0).unwrap_or(0)).collect();
        let indices = raw("VIdx").chunks_exact(2).map(|r| u16_at(r, 0).unwrap_or(0)).collect();
        Model { vertices, indices, emit_vertices, emit_order }
    }
}
