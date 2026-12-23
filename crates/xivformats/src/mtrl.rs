//! `.mtrl` materials (version 0x01030000, legacy and Dawntrail colour tables).
//!
//! Origins:
//! - Layout: Penumbra.GameData `MtrlFile(ReadOnlySpan<byte>)` (`ref/_penumbra/MtrlFile.cs:153-214`): 16-byte header,
//!   texture / UV set / colour set offset tables, string table, additional data (table flags), data set (colour table,
//!   then dye table), shader header (values size, key / constant / sampler counts, shader flags), keys, constants,
//!   samplers, values.
//! - Table flags (`AdditionalData` as a `u32`, Penumbra `TableFlags`): bit 2 = has table, bit 3 = has dye table, bits
//!   4..11 = dimension logs (low nibble = log2 of the row width in half4, high nibble = log2 of the row count). 0x42 (or
//!   0) = legacy 16 rows x 16 halves, 0x53 = Dawntrail 32 rows x 32 halves (`MtrlFile.cs:189-201`).
//! - Dye table sizes: Dawntrail 32 x `u32`, legacy 16 x `u16` (`XivExport/Anim/ProgramPlayers.cs:264-296`); Dawntrail
//!   row fields (`build_player.py:156-158`): template = bits 16..26, channel = bits 27..28, flag bits from bit 0.
//! - Dawntrail colour table row: 32 halves, fields named in `ref/_penumbra/ColorTableRow.cs` (see [`ColorTable`]).
//! - Sampler: `{u32 id, u32 flags, u8 texture index, 3 padding bytes}` (Penumbra `Sampler`); `XivExport/Anim/MtrlRaw.cs`
//!   reads the last 4 bytes as one `u32` texture index (same value when the padding is zero, checked by the tests).
//! - Shader flags bits: 0x1 HideBackfaces, 0x10 EnableTransparency (`ref/_penumbra/ShaderFlags.cs`).
//!
//! Nothing is dropped: offsets, texture flags, the string table, the additional data, a data set this reader cannot
//! split (`ColorTable::Opaque`), sampler padding and any bytes after the values (`tail`, empty on every TEA file).

use crate::bytes::f16_to_f32;
use crate::cursor::{c_string, Cursor};
use crate::{FormatError, Result};

const F: &str = "MTRL";

/// A texture reference: path and the flags word (bit 15 = DX11 path, Penumbra `Texture.DX11Flag`).
#[derive(Clone, Debug, PartialEq)]
pub struct MtrlTexture {
    pub offset: u16,
    pub flags: u16,
    pub path: String,
}

/// A UV set or colour set name with its index.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeSet {
    pub offset: u16,
    pub index: u16,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderKey {
    pub key: u32,
    pub value: u32,
}

/// A material constant: `byte_size` bytes at `byte_offset` of the values block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constant {
    pub id: u32,
    pub byte_offset: u16,
    pub byte_size: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub id: u32,
    pub flags: u32,
    pub texture_index: u8,
    pub padding: [u8; 3],
}

/// The colour table of the data set.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorTable {
    /// 16 rows x 16 halves (dimension logs 0 or 0x42).
    Legacy { halves: Vec<u16> },
    /// 32 rows x 32 halves (dimension logs 0x53). Row layout (Penumbra `ColorTableRow`): 0-2 diffuse rgb, 3 scalar3,
    /// 4-6 specular rgb, 7 scalar7, 8-10 emissive rgb, 11 exposure, 12 sheen rate, 13 sheen tint, 14 sheen aperture,
    /// 15 scalar15, 16 roughness, 17 scalar17, 18 metalness, 19 anisotropy, 20 scalar20, 21 sphere map mask,
    /// 22-23 scalars, 24 shader id, 25 tile index (x 64), 26 tile alpha, 27 sphere map index, 28-31 tile transform.
    Dawntrail { halves: Vec<u16> },
    /// Another size: the bytes as stored.
    Opaque { dimension_logs: u8, bytes: Vec<u8> },
}

impl ColorTable {
    pub fn halves(&self) -> Option<&[u16]> {
        match self {
            ColorTable::Legacy { halves } | ColorTable::Dawntrail { halves } => Some(halves),
            ColorTable::Opaque { .. } => None,
        }
    }
    /// (rows, halves per row).
    pub fn shape(&self) -> Option<(usize, usize)> {
        match self {
            ColorTable::Legacy { .. } => Some((16, 16)),
            ColorTable::Dawntrail { .. } => Some((32, 32)),
            ColorTable::Opaque { .. } => None,
        }
    }
    /// Half `i` of `row` as f32.
    pub fn get(&self, row: usize, i: usize) -> Option<f32> {
        let (rows, w) = self.shape()?;
        if row >= rows || i >= w {
            return None;
        }
        self.halves().map(|h| f16_to_f32(h[row * w + i]))
    }
    /// Diffuse rgb of a row (halves 0..2 in both layouts, `ProgramPlayers.cs:290`).
    pub fn diffuse(&self, row: usize) -> Option<[f32; 3]> {
        Some([self.get(row, 0)?, self.get(row, 1)?, self.get(row, 2)?])
    }
    pub fn is_dawntrail(&self) -> bool {
        matches!(self, ColorTable::Dawntrail { .. })
    }
    /// The detail-tile fields of a Dawntrail row, as the G-buffer pass of `character.shpk` reads them (texel 6 of the row: half
    /// 25 = tile layer / 64, half 26 = tile alpha; texel 7: halves 28 to 31 = the 2 x 2 matrix `(uu, uv, vu, vv)` that maps the
    /// UV to the tile UV: `tile_uv = (uu u + uv v, vu u + vv v)`). `None` for the older layout, which has no such fields.
    pub fn tile(&self, row: usize) -> Option<TileRow> {
        if !self.is_dawntrail() {
            return None;
        }
        let g = |i| self.get(row, i);
        // `round_z` (truncation) in the pixel shaders of both families (characterlegacy PS 130 to 144 l.155 / 184): the converted tables of the
        // pre-7.0 monsters store `(index + 0.5) / 64` (half 25 = 1/128 for index 0), which rounding to nearest would send to layer 1
        Some(TileRow { layer: (g(25)? * 64.0).trunc(), alpha: g(26)?, matrix: [g(28)?, g(29)?, g(30)?, g(31)?] })
    }
}

/// See [`ColorTable::tile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileRow {
    /// layer of the `tile_orb_array` / `tile_norm_array` textures (0 to 63)
    pub layer: f32,
    pub alpha: f32,
    pub matrix: [f32; 4],
}

/// The dye table of the data set.
#[derive(Clone, Debug, PartialEq)]
pub enum DyeTable {
    /// 16 x `u16`.
    Legacy(Vec<u16>),
    /// 32 x `u32`.
    Dawntrail(Vec<u32>),
    Opaque(Vec<u8>),
}

impl DyeTable {
    /// Dawntrail row fields (`build_player.py:156-158`): (template, channel, flags).
    pub fn dawntrail_row(v: u32) -> (u16, u8, u16) {
        (((v >> 16) & 0x7FF) as u16, ((v >> 27) & 3) as u8, (v & 0xFFFF) as u16)
    }
}

/// A parsed `.mtrl`.
#[derive(Clone, Debug)]
pub struct MtrlFile {
    pub version: u32,
    pub file_size: u16,
    pub data_set_size: u16,
    pub string_table_size: u16,
    pub shader_package_name_offset: u16,
    pub textures: Vec<MtrlTexture>,
    pub uv_sets: Vec<AttributeSet>,
    pub color_sets: Vec<AttributeSet>,
    pub strings: Vec<u8>,
    pub shader_package_name: String,
    pub additional_data: Vec<u8>,
    pub color_table: Option<ColorTable>,
    pub dye_table: Option<DyeTable>,
    /// Data set bytes as stored (table + dye table, or anything else the flags do not describe).
    pub data_set: Vec<u8>,
    pub shader_value_list_size: u16,
    pub shader_flags: u32,
    pub shader_keys: Vec<ShaderKey>,
    pub constants: Vec<Constant>,
    pub samplers: Vec<Sampler>,
    pub shader_values: Vec<u8>,
    /// Bytes after the values (none expected).
    pub tail: Vec<u8>,
}

impl MtrlFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut c = Cursor::new(bytes, F);
        let w = "header";
        let version = c.u32(w)?;
        if version != 0x0103_0000 {
            return Err(FormatError::unsupported(F, format!("version 0x{version:08X} (0x01030000 is read)")));
        }
        let file_size = c.u16(w)?;
        let data_set_size = c.u16(w)?;
        let string_table_size = c.u16(w)?;
        let shader_package_name_offset = c.u16(w)?;
        let texture_count = c.u8(w)?;
        let uv_set_count = c.u8(w)?;
        let color_set_count = c.u8(w)?;
        let additional_data_size = c.u8(w)?;
        let mut tex = Vec::new();
        for _ in 0..texture_count {
            tex.push((c.u16("textures")?, c.u16("textures")?));
        }
        let sets = |n: u8, c: &mut Cursor| -> Result<Vec<(u16, u16)>> { (0..n).map(|_| Ok((c.u16("sets")?, c.u16("sets")?))).collect() };
        let uv = sets(uv_set_count, &mut c)?;
        let cs = sets(color_set_count, &mut c)?;
        let strings = c.bytes(string_table_size as usize, "string table")?.to_vec();
        let s = |o: u16| c_string(&strings, o as usize);
        let textures = tex.iter().map(|&(offset, flags)| MtrlTexture { offset, flags, path: s(offset) }).collect();
        let uv_sets = uv.iter().map(|&(offset, index)| AttributeSet { offset, index, name: s(offset) }).collect();
        let color_sets = cs.iter().map(|&(offset, index)| AttributeSet { offset, index, name: s(offset) }).collect();
        let shader_package_name = s(shader_package_name_offset);
        let additional_data = c.bytes(additional_data_size as usize, "additional data")?.to_vec();
        let data_set = c.bytes(data_set_size as usize, "data set")?.to_vec();

        let (color_table, dye_table) = split_data_set(&additional_data, &data_set);

        let w = "shader header";
        let shader_value_list_size = c.u16(w)?;
        let key_count = c.u16(w)?;
        let constant_count = c.u16(w)?;
        let sampler_count = c.u16(w)?;
        let shader_flags = c.u32(w)?;
        let shader_keys = (0..key_count).map(|_| Ok(ShaderKey { key: c.u32("keys")?, value: c.u32("keys")? })).collect::<Result<_>>()?;
        let constants = (0..constant_count)
            .map(|_| Ok(Constant { id: c.u32("constants")?, byte_offset: c.u16("constants")?, byte_size: c.u16("constants")? }))
            .collect::<Result<_>>()?;
        let samplers = (0..sampler_count)
            .map(|_| {
                Ok(Sampler {
                    id: c.u32("samplers")?,
                    flags: c.u32("samplers")?,
                    texture_index: c.u8("samplers")?,
                    padding: c.bytes(3, "samplers")?.try_into().unwrap(),
                })
            })
            .collect::<Result<_>>()?;
        let shader_values = c.bytes(shader_value_list_size as usize, "shader values")?.to_vec();
        let tail = bytes[c.pos..].to_vec();
        Ok(MtrlFile {
            version,
            file_size,
            data_set_size,
            string_table_size,
            shader_package_name_offset,
            textures,
            uv_sets,
            color_sets,
            strings,
            shader_package_name,
            additional_data,
            color_table,
            dye_table,
            data_set,
            shader_value_list_size,
            shader_flags,
            shader_keys,
            constants,
            samplers,
            shader_values,
            tail,
        })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// `AdditionalData` as the table flags word (Penumbra `MtrlFile.TableFlags`: missing bytes are 0).
    pub fn table_flags(&self) -> u32 {
        table_flags(&self.additional_data)
    }
    pub fn hide_backfaces(&self) -> bool {
        self.shader_flags & 0x1 != 0
    }
    pub fn enable_transparency(&self) -> bool {
        self.shader_flags & 0x10 != 0
    }
    /// The floats of a constant (its bytes in the values block), `None` when the range is outside the block.
    pub fn constant_values(&self, c: &Constant) -> Option<Vec<f32>> {
        let a = c.byte_offset as usize;
        let b = a + c.byte_size as usize;
        let s = self.shader_values.get(a..b)?;
        Some(s.chunks_exact(4).map(|x| f32::from_le_bytes(x.try_into().unwrap())).collect())
    }
    pub fn constant(&self, id: u32) -> Option<Vec<f32>> {
        self.constants.iter().find(|c| c.id == id).and_then(|c| self.constant_values(c))
    }
    pub fn key(&self, key: u32) -> Option<u32> {
        self.shader_keys.iter().find(|k| k.key == key).map(|k| k.value)
    }
    /// Texture path bound to a sampler id.
    pub fn sampler_texture(&self, sampler_id: u32) -> Option<&str> {
        let s = self.samplers.iter().find(|s| s.id == sampler_id)?;
        self.textures.get(s.texture_index as usize).map(|t| t.path.as_str())
    }
}

fn table_flags(add: &[u8]) -> u32 {
    let mut b = [0u8; 4];
    for (i, x) in add.iter().take(4).enumerate() {
        b[i] = *x;
    }
    u32::from_le_bytes(b)
}

/// Splits the data set with the table flags (`MtrlFile.cs:185-202`). A part whose declared size does not fit the data
/// set is left in the raw data set only.
fn split_data_set(add: &[u8], ds: &[u8]) -> (Option<ColorTable>, Option<DyeTable>) {
    let flags = table_flags(add);
    let has_table = flags & 0x4 != 0;
    let has_dye = flags & 0x8 != 0;
    if !has_table || ds.is_empty() {
        return (None, None);
    }
    let logs = ((flags >> 4) & 0xFF) as u8;
    let halves = |n: usize| -> Option<Vec<u16>> {
        ds.get(..n * 2).map(|s| s.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect())
    };
    let (table, table_len) = match logs {
        0 | 0x42 => match halves(256) {
            Some(h) => (ColorTable::Legacy { halves: h }, 512),
            None => return (None, None),
        },
        0x53 => match halves(1024) {
            Some(h) => (ColorTable::Dawntrail { halves: h }, 2048),
            None => return (None, None),
        },
        l => {
            // width = 4 halves << low nibble, height = 1 << high nibble
            let len = (8usize << (l & 0xF)) * (1usize << (l >> 4));
            match ds.get(..len) {
                Some(b) => (ColorTable::Opaque { dimension_logs: l, bytes: b.to_vec() }, len),
                None => return (None, None),
            }
        }
    };
    let rest = &ds[table_len..];
    let dye = if has_dye {
        match logs {
            0 if rest.len() >= 32 => Some(DyeTable::Legacy(rest[..32].chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect())),
            0x50..=0x5F if rest.len() >= 128 => {
                Some(DyeTable::Dawntrail(rest[..128].chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).collect()))
            }
            0x42 if rest.len() >= 32 => Some(DyeTable::Legacy(rest[..32].chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect())),
            _ if !rest.is_empty() => Some(DyeTable::Opaque(rest.to_vec())),
            _ => None,
        }
    } else {
        None
    };
    (Some(table), dye)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic Dawntrail material: 1 texture, table + dye table, 1 key, 1 constant, 1 sampler.
    fn synthetic() -> Vec<u8> {
        let strings = b"tex/a.tex\0character.shpk\0".to_vec();
        let mut ds = vec![0u8; 2048 + 128];
        ds[0..2].copy_from_slice(&0x3c00u16.to_le_bytes()); // row 0 diffuse r = 1.0
        ds[2048..2052].copy_from_slice(&((5u32 << 16) | (1 << 27) | 1).to_le_bytes());
        let mut d = Vec::new();
        d.extend(0x0103_0000u32.to_le_bytes());
        d.extend(0u16.to_le_bytes()); // file size (not checked)
        d.extend((ds.len() as u16).to_le_bytes());
        d.extend((strings.len() as u16).to_le_bytes());
        d.extend(10u16.to_le_bytes()); // shpk name offset
        d.extend([1, 0, 0, 4]);
        d.extend(0u16.to_le_bytes());
        d.extend(0x8000u16.to_le_bytes());
        d.extend(&strings);
        d.extend((0x0Cu32 | (0x53 << 4)).to_le_bytes());
        d.extend(&ds);
        d.extend(8u16.to_le_bytes()); // values size
        d.extend([1u16, 1, 1].iter().flat_map(|x| x.to_le_bytes()));
        d.extend(0x11u32.to_le_bytes());
        d.extend(0xAAu32.to_le_bytes());
        d.extend(0xBBu32.to_le_bytes());
        d.extend(0xCCu32.to_le_bytes());
        d.extend(0u16.to_le_bytes());
        d.extend(8u16.to_le_bytes());
        d.extend(0xDDu32.to_le_bytes());
        d.extend(0x5u32.to_le_bytes());
        d.extend([0u8, 0, 0, 0]);
        d.extend(1.5f32.to_le_bytes());
        d.extend(2.5f32.to_le_bytes());
        d
    }

    /// The tile layer is the truncation (`round_z`) of half 25 x 64: `(index + 0.5) / 64` is index, an exact `index / 64` is index.
    #[test]
    fn the_tile_layer_truncates_like_the_shaders() {
        let mut halves = vec![0u16; 1024];
        // binary16 of 1/128, 21.5 / 64, 21 / 64, 60 / 64, then 1.0 as the alpha
        for (r, v) in [(0, 0x2000u16), (1, 0x3560), (2, 0x3540), (3, 0x3B80)] {
            halves[r * 32 + 25] = v;
            halves[r * 32 + 26] = 0x3C00;
        }
        let t = ColorTable::Dawntrail { halves };
        let layers: Vec<f32> = (0..4).map(|r| t.tile(r).unwrap().layer).collect();
        assert_eq!(layers, [0.0, 21.0, 21.0, 60.0]);
    }

    /// Every colour table of the TEA monsters of the pack (skipped without the game files): the tile layers are whole numbers once truncated,
    /// and the converted tables keep their half-index marker (`(index + 0.5) / 64`), so none may land on layer 1 by rounding up.
    #[test]
    fn the_tea_monster_tables_read_their_stored_layers() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/chara/monster");
        if !dir.is_dir() {
            return;
        }
        let mut files = Vec::new();
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "mtrl") {
                    files.push(p);
                }
            }
        }
        let mut seen = 0;
        for p in files {
            let Ok(m) = MtrlFile::parse(&std::fs::read(&p).unwrap()) else { continue };
            let Some(t) = m.color_table.as_ref().filter(|t| t.is_dawntrail()) else { continue };
            for r in 0..32 {
                let raw = t.get(r, 25).unwrap() * 64.0;
                let layer = t.tile(r).unwrap().layer;
                assert_eq!(layer, raw.floor(), "{} row {r}", p.display());
                assert_eq!(raw.fract(), if raw.fract() == 0.0 { 0.0 } else { 0.5 }, "{} row {r}: a whole index or a half-index marker", p.display());
                seen += 1;
            }
        }
        assert!(seen > 0, "no Dawntrail table read");
    }

    #[test]
    fn parses_a_synthetic_dawntrail_material() {
        let m = MtrlFile::parse(&synthetic()).unwrap();
        assert_eq!(m.shader_package_name, "character.shpk");
        assert_eq!(m.textures[0].path, "tex/a.tex");
        assert_eq!(m.textures[0].flags, 0x8000);
        assert!(m.color_table.as_ref().unwrap().is_dawntrail());
        assert_eq!(m.color_table.as_ref().unwrap().diffuse(0), Some([1.0, 0.0, 0.0]));
        let Some(DyeTable::Dawntrail(rows)) = &m.dye_table else { panic!() };
        assert_eq!(DyeTable::dawntrail_row(rows[0]), (5, 1, 1));
        assert_eq!(m.key(0xAA), Some(0xBB));
        assert_eq!(m.constant(0xCC), Some(vec![1.5, 2.5]));
        assert_eq!(m.sampler_texture(0xDD), Some("tex/a.tex"));
        assert!(m.hide_backfaces() && m.enable_transparency());
        assert!(m.tail.is_empty());
    }

    /// The tile fields sit at halves 25, 26 and 28 to 31 of a Dawntrail row (`character.shpk` G-buffer pass, texels 6 and 7).
    #[test]
    fn a_dawntrail_row_gives_its_tile() {
        let mut halves = vec![0u16; 32 * 32];
        let row = 3 * 32;
        halves[row + 25] = 0x3540; // 21 / 64 = 0.328125
        halves[row + 26] = 0x3c00; // 1.0
        halves[row + 28] = 0x4c00; // 16
        halves[row + 31] = 0x5000; // 32
        let t = ColorTable::Dawntrail { halves };
        let r = t.tile(3).unwrap();
        assert_eq!((r.layer, r.alpha, r.matrix), (21.0, 1.0, [16.0, 0.0, 0.0, 32.0]));
        assert!(ColorTable::Legacy { halves: vec![0; 256] }.tile(0).is_none());
    }

    #[test]
    fn truncated_material_is_an_error() {
        let d = synthetic();
        assert!(MtrlFile::parse(&d[..d.len() - 3]).is_err());
    }
}
