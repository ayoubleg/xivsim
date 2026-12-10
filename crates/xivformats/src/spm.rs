//! Shading-model tables `common/graphics/{common,chara,bg}_shader_param.spm`: the rows of the `g_ShaderTypeParameter` buffer
//! (one row per shading model: lighting type, sub-surface profile / width / power, back scatter, sheen, hair shifts, fur length).
//!
//! Source of the layout: the exe function that fills the buffer (RVA `0x27be90`, `docs/tech/npc-re/chara-lighting-exe.md` and
//! `chara-7x-shaders.md`, section "Table d'ombrage"). It hashes each field name (CRC-32, polynomial `0xEDB88320`, **seed 0 and
//! no final inversion**), looks the hash up in the file, and writes the value at the field's place in a 128-byte row.
//!
//! Layout (all little endian; offsets in 32-bit words unless said otherwise):
//! `+4` `u8` field count `F`, `+5` `u8` row count `N`, `+6` `u16` offset of the field table, `+8` `u16` offset of the row table,
//! `+10` `u16` offset of the values. The field table holds `F` records `{ u32 name hash, u16 type, u16 }` (type 0: float,
//! 1 or 2: 32-bit integer). The row table holds `N` records `{ u32 group hash, u8 index, 3 bytes }`; row `k` has its `F` values
//! at word `values + F * k`. The group is `COMMON`, `CHARA` or `BG`; the row of the buffer is `group * 0x20 + index` with the
//! groups numbered 0, 1 and 4. The lighting type is stored as the hash of `DEFAULT`, `HAIR`, `LEGACY` or `HALF`. The three hair
//! "shift" fields are degrees in the file and radians in the buffer (the exe multiplies by `pi / 180`).

use crate::{FormatError, Result};

const F: &str = "spm";

/// CRC-32 with the exe's convention: seed 0, no final inversion.
pub fn name_hash(name: &str) -> u32 {
    let mut c = 0u32;
    for &b in name.as_bytes() {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    c
}

/// How the shader lights the surface (`LightingType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LightingType {
    #[default]
    Default,
    Hair,
    Legacy,
    Half,
}

impl LightingType {
    fn from_hash(h: u32) -> Self {
        if h == name_hash("HAIR") {
            Self::Hair
        } else if h == name_hash("LEGACY") {
            Self::Legacy
        } else if h == name_hash("HALF") {
            Self::Half
        } else {
            Self::Default
        }
    }
}

/// One row of `g_ShaderTypeParameter` (the 128-byte structure of the shaders; the four `Reserve` float4 are not in the file).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ShaderTypeRow {
    pub lighting_type: LightingType,
    pub sub_surface_profile_id: u32,
    pub sub_surface_width: f32,
    pub sub_surface_power: f32,
    pub use_sub_surface_rate: f32,
    pub back_scatter_power: f32,
    pub sheen_rate: f32,
    pub sheen_tint_rate: f32,
    pub sheen_aperture: f32,
    pub hair_scatter_color_shift: f32,
    /// Radians.
    pub hair_specular_primary_shift: f32,
    /// Radians.
    pub hair_specular_back_scatter_shift: f32,
    /// Radians.
    pub hair_specular_secondary_shift: f32,
    pub fur_length: f32,
    pub hair_back_scatter_roughness_offset_rate: f32,
    pub hair_secondary_roughness_offset_rate: f32,
}

/// The parsed file: rows with their group and index.
#[derive(Clone, Debug, Default)]
pub struct ShaderParam {
    rows: Vec<(u32, u8, ShaderTypeRow)>,
}

/// Row-group number of a group name (`COMMON` 0, `CHARA` 1, `BG` 4): the buffer row is `group * 0x20 + index`.
pub fn group_number(name: &str) -> Option<u32> {
    match name {
        "COMMON" => Some(0),
        "CHARA" => Some(1),
        "BG" => Some(4),
        _ => None,
    }
}

fn u16_at(d: &[u8], p: usize) -> Result<usize> {
    d.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| FormatError::invalid(F, "truncated"))
}

fn u32_at(d: &[u8], p: usize) -> Result<u32> {
    d.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| FormatError::invalid(F, "truncated"))
}

impl ShaderParam {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if d.len() < 12 {
            return Err(FormatError::invalid(F, "shorter than the header"));
        }
        let (nf, nr) = (d[4] as usize, d[5] as usize);
        let (ft, rt, vals) = (u16_at(d, 6)? * 4, u16_at(d, 8)? * 4, u16_at(d, 10)? * 4);
        let names: [&str; 16] = [
            "LightingType",
            "SubSurfaceProfileID",
            "SubSurfaceWidth",
            "SubSurfacePower",
            "UseSubSurfaceRate",
            "BackScatterPower",
            "SheenRate",
            "SheenTintRate",
            "SheenAperture",
            "HairScatterColorShift",
            "HairSpecularPrimaryShift",
            "HairSpecularBackScatterShift",
            "HairSpecularSecondaryShift",
            "FurLength",
            "HairBackScatterRoughnessOffsetRate",
            "HairSecondaryRoughnessOffsetRate",
        ];
        let hashes: Vec<u32> = names.iter().map(|n| name_hash(n)).collect();
        // field position -> (index in `names`, type)
        let mut fields = Vec::with_capacity(nf);
        for i in 0..nf {
            let h = u32_at(d, ft + i * 8)?;
            let ty = u16_at(d, ft + i * 8 + 4)?;
            fields.push((hashes.iter().position(|&x| x == h), ty));
        }
        let deg = std::f32::consts::PI / 180.0;
        let mut rows = Vec::with_capacity(nr);
        for k in 0..nr {
            let group = u32_at(d, rt + k * 8)?;
            let index = *d.get(rt + k * 8 + 4).ok_or_else(|| FormatError::invalid(F, "truncated"))?;
            let mut r = ShaderTypeRow::default();
            for (f, &(which, ty)) in fields.iter().enumerate() {
                let Some(which) = which else { continue };
                let raw = u32_at(d, vals + (nf * k + f) * 4)?;
                let as_f = if ty == 0 { f32::from_bits(raw) } else { raw as f32 };
                let as_u = if ty == 0 { f32::from_bits(raw) as u32 } else { raw };
                match which {
                    0 => r.lighting_type = LightingType::from_hash(raw),
                    1 => r.sub_surface_profile_id = as_u,
                    2 => r.sub_surface_width = as_f,
                    3 => r.sub_surface_power = as_f,
                    4 => r.use_sub_surface_rate = as_f,
                    5 => r.back_scatter_power = as_f,
                    6 => r.sheen_rate = as_f,
                    7 => r.sheen_tint_rate = as_f,
                    8 => r.sheen_aperture = as_f,
                    9 => r.hair_scatter_color_shift = as_f,
                    10 => r.hair_specular_primary_shift = as_f * deg,
                    11 => r.hair_specular_back_scatter_shift = as_f * deg,
                    12 => r.hair_specular_secondary_shift = as_f * deg,
                    13 => r.fur_length = as_f,
                    14 => r.hair_back_scatter_roughness_offset_rate = as_f,
                    _ => r.hair_secondary_roughness_offset_rate = as_f,
                }
            }
            rows.push((group, index, r));
        }
        Ok(Self { rows })
    }

    /// Every row as `(group name, index, row)`; a group whose hash is not `COMMON`, `CHARA` or `BG` is skipped.
    pub fn rows(&self) -> impl Iterator<Item = (&'static str, u8, &ShaderTypeRow)> {
        self.rows.iter().filter_map(|(g, i, r)| {
            ["COMMON", "CHARA", "BG"].into_iter().find(|n| name_hash(n) == *g).map(|n| (n, *i, r))
        })
    }

    /// The row of `group` ("COMMON", "CHARA" or "BG") at `index`.
    pub fn row(&self, group: &str, index: u8) -> Option<&ShaderTypeRow> {
        let h = name_hash(group);
        self.rows.iter().find(|(g, i, _)| *g == h && *i == index).map(|(_, _, r)| r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a file with the layout above: 3 fields (profile, width, lighting type), 2 rows.
    fn sample() -> Vec<u8> {
        let mut d = vec![0u8; 4];
        d.extend([3, 2]);
        // field table at word 3 (byte 12), 3 * 8 bytes -> row table at word 9 (byte 36), 2 * 8 bytes -> values at word 13 (byte 52)
        for w in [3u16, 9, 13] {
            d.extend(w.to_le_bytes());
        }
        for (name, ty) in [("SubSurfaceProfileID", 1u16), ("SubSurfaceWidth", 0), ("LightingType", 2)] {
            d.extend(name_hash(name).to_le_bytes());
            d.extend(ty.to_le_bytes());
            d.extend([0, 0]);
        }
        for (g, i) in [("CHARA", 15u8), ("COMMON", 2)] {
            d.extend(name_hash(g).to_le_bytes());
            d.extend([i, 0, 0, 0]);
        }
        d.extend(0u32.to_le_bytes());
        d.extend(0.5f32.to_le_bytes());
        d.extend(name_hash("HALF").to_le_bytes());
        d.extend(5u32.to_le_bytes());
        d.extend(0.25f32.to_le_bytes());
        d.extend(name_hash("HAIR").to_le_bytes());
        d
    }

    #[test]
    fn hash_uses_seed_zero_without_inversion() {
        // the field-name hashes the exe stores in its cache (read from the file's field table, not invented)
        assert_eq!(name_hash("LightingType"), 0xE800_1A59);
    }

    #[test]
    fn rows_are_read_by_group_and_index() {
        let p = ShaderParam::parse(&sample()).unwrap();
        let iris = p.row("CHARA", 15).unwrap();
        assert_eq!(iris.lighting_type, LightingType::Half);
        assert_eq!(iris.sub_surface_width, 0.5);
        assert_eq!(iris.sub_surface_profile_id, 0);
        let c = p.row("COMMON", 2).unwrap();
        assert_eq!(c.lighting_type, LightingType::Hair);
        assert_eq!(c.sub_surface_profile_id, 5);
        assert!(p.row("BG", 0).is_none());
        assert_eq!(p.rows().count(), 2);
    }

    #[test]
    fn truncated_file_is_refused() {
        let d = sample();
        assert!(ShaderParam::parse(&d[..30]).is_err());
    }
}
