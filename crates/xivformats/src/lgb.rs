//! `.lgb` level layout files (`bg/<zone>/level/{bg,planmap,planevent,planlive,planner,sound,vfx}.lgb`).
//!
//! Origin: ported from Lumina 7.7.2 (MIT), `Lumina.Data.Files.LgbFile.LoadFile` and `LayerCommon.LayerChunk.Read`.
//! Layout: file header `LGB1`, file size, chunk count (12 bytes); chunk `LGP1`, chunk size, then (offsets relative to
//! the chunk data at 20) layer group id, name offset, a "layers" field, the layer count; the layer offset table
//! follows directly (at 36, Lumina reads it from the current position and ignores the "layers" field); layer `i` is
//! at `36 + table[i]`. Layers and instances: [`crate::layer`].

use crate::layer::{Layer, Rd};
use crate::{FormatError, Result};

const F: &str = "LGB";

#[derive(Clone, Debug)]
pub struct LgbFile {
    /// `LGB1`
    pub file_id: [u8; 4],
    pub file_size: i32,
    pub total_chunk_count: i32,
    /// `LGP1`
    pub chunk_id: [u8; 4],
    pub chunk_size: i32,
    pub layer_group_id: i32,
    pub name: String,
    /// The chunk's "layers" field as stored (not used by Lumina to find the layers).
    pub layers_field: i32,
    pub layers: Vec<Layer>,
    /// The whole file.
    pub raw: Vec<u8>,
}

impl LgbFile {
    pub fn parse(bytes: &[u8]) -> Result<LgbFile> {
        let r = Rd { d: bytes, format: F };
        let id = |o: usize| -> Result<[u8; 4]> {
            bytes.get(o..o + 4).map(|s| [s[0], s[1], s[2], s[3]]).ok_or_else(|| crate::layer::short(F, "chunk id", o, bytes.len()))
        };
        let file_id = id(0)?;
        if &file_id != b"LGB1" {
            return Err(FormatError::invalid(F, format!("magic {:?}, expected LGB1", String::from_utf8_lossy(&file_id))));
        }
        let chunk_id = id(12)?;
        let count = r.i32(32, "layer count")?;
        if !(0..=100_000).contains(&count) {
            return Err(FormatError::invalid(F, format!("layer count {count}")));
        }
        let table = 36usize;
        let mut layers = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let o = r.i32(table + 4 * i, "layer offset")?;
            let at = r.rel(table, o, "layer")?;
            layers.push(Layer::read(&r, at)?);
        }
        Ok(LgbFile {
            file_id,
            file_size: r.i32(4, "file size")?,
            total_chunk_count: r.i32(8, "chunk count")?,
            chunk_id,
            chunk_size: r.i32(16, "chunk size")?,
            layer_group_id: r.i32(20, "layer group id")?,
            name: r.string_at(24, 20, "layer group name")?,
            layers_field: r.i32(28, "layers field")?,
            layers,
            raw: bytes.to_vec(),
        })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<LgbFile> {
        Self::parse(&src.read(game_path)?)
    }

    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }
}
