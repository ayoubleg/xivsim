//! Dye templates `chara/base_material/stainingtemplate.stm` (Endwalker form) and `stainingtemplate_gud.stm` (Dawntrail form):
//! for a template number and a stain number, the colours and scalars a dyed row of a material takes (docs/tech/npc-re/stm.md,
//! docs/tech/chara-import.md section 9).
//!
//! Layout, checked on the bytes of both game files (see `npc-re/stm.md`): `u16` magic `0x534D`, `u16` version, `u16` entry count,
//! `u8` colour count, `u8` scalar count (both 0 in the older file: 3 colours and 2 scalars), then `count` template numbers (`u32`),
//! then `count` offsets (`u32`, in units of 2 bytes from the end of the offset table). A template starts with one end offset per
//! column (`u16`, units of 2 bytes from the end of that list), colours first then scalars. A column is one of four shapes by its
//! size: empty (no value), a single element (the same for every stain), 254 elements (one per stain 1..=254), or `N` elements
//! followed by 254 index bytes. Elements are IEEE half floats: 3 for a colour, 1 for a scalar. The public readers of the format
//! are `ironworks` (MIT) and XIViewer (MIT); this module was written from the bytes.
//!
//! Census of the two game files (12 columns x 43 templates each, 11 in the older): empty and indexed columns only; the
//! single-element and 254-element shapes are not met (written from the public description, untested on the game).
//!
//! **The index is by stain number, position `s` for stain `s`** (position 0, "no dye", holds 255), and an index byte `b` (1 to `N`)
//! names element `b - 1`; 255 and 0 mean "no value for this stain" (the newer file holds 0 from stain 126 on). Checked against the
//! game's own `Stain` sheet by the app test `dyes_follow_the_stain_sheet`: read this way, the diffuse green of template 100 / 1100
//! follows the stain's colour (Pearson 0.89 over the 125 stains); read from position `s - 1` (what the description of the format
//! suggests) it does not (0.06). The array holds positions 0..=253: stain 254 has no entry.

use std::collections::BTreeMap;

use crate::{FormatError, Result};

const F: &str = "stm";
const MAGIC: u16 = 0x534D;
/// Stains a column can hold: 1..=254.
const STAINS: usize = 254;

/// One column of a template.
#[derive(Clone, Debug, PartialEq)]
enum Column {
    /// No value: the dye leaves this field as the material has it.
    Default,
    /// One element, for every stain.
    Repeated(Vec<u16>),
    /// One element per stain (stain `s` reads element `s - 1`).
    PerStain(Vec<u16>),
    /// Elements and an index by stain number (stain `s` reads index byte `s`; 0 or 255 = no value, else element `byte - 1`).
    Indexed { values: Vec<u16>, index: Vec<u8> },
}

impl Column {
    /// The halves of the element a stain reads, `None` when the column has no value for it.
    fn get(&self, width: usize, stain: u8) -> Option<&[u16]> {
        let at = |i: usize| -> Option<&[u16]> { i.checked_mul(width).and_then(|a| self.values().get(a..a + width)) };
        match self {
            Column::Default => None,
            Column::Repeated(_) => at(0),
            Column::PerStain(_) => at((stain as usize).checked_sub(1)?),
            Column::Indexed { index, .. } => match *index.get(stain as usize)? {
                0 | 255 => None,
                b => at(b as usize - 1),
            },
        }
    }
    fn values(&self) -> &[u16] {
        match self {
            Column::Default => &[],
            Column::Repeated(v) | Column::PerStain(v) => v,
            Column::Indexed { values, .. } => values,
        }
    }
}

/// What one template gives one stain: raw half floats, `None` where the template has no value for the stain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DyePack {
    pub diffuse: Option<[u16; 3]>,
    pub specular: Option<[u16; 3]>,
    pub emissive: Option<[u16; 3]>,
    /// The scalar columns in file order: 2 in the older file (shininess, specular mask), 9 in the newer (the order of the dye
    /// flag bits 3..=11: exposure, metalness, roughness, sheen rate, sheen tint, sheen aperture, anisotropy, sphere map index,
    /// sphere map mask).
    pub scalars: Vec<Option<u16>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Template {
    colors: Vec<Column>,
    scalars: Vec<Column>,
}

/// A parsed `.stm`.
#[derive(Clone, Debug, PartialEq)]
pub struct StmFile {
    pub version: u16,
    pub color_count: usize,
    pub scalar_count: usize,
    templates: BTreeMap<u32, Template>,
}

fn u16_le(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| FormatError::invalid(F, "file cut short"))
}
fn u32_le(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| FormatError::invalid(F, "file cut short"))
}

impl StmFile {
    pub fn parse(b: &[u8]) -> Result<StmFile> {
        if u16_le(b, 0)? != MAGIC {
            return Err(FormatError::invalid(F, "not a staining template file (magic)"));
        }
        let version = u16_le(b, 2)?;
        let count = u16_le(b, 4)? as usize;
        let (mut colors, mut scalars) = (*b.get(6).ok_or_else(|| FormatError::invalid(F, "file cut short"))? as usize, *b.get(7).ok_or_else(|| FormatError::invalid(F, "file cut short"))? as usize);
        if colors == 0 && scalars == 0 {
            // the older file does not say: 3 colours and 2 scalars (npc-re/stm.md)
            (colors, scalars) = (3, 2);
        }
        let keys = 8;
        let offsets = keys + 4 * count;
        let data = offsets + 4 * count;
        // Work budget of a hostile file. Each template owns its own run of 2-byte column ends and its own values in the file, so what the
        // templates read cannot exceed the file; templates that all point at the same run would otherwise decode it again and again
        // (65535 templates x 510 columns x 762 halves). `units` counts the column ends and the halves decoded.
        let mut units = count.saturating_mul(colors + scalars);
        if units > b.len() {
            return Err(FormatError::invalid(F, format!("{count} templates of {} columns in a {} byte file", colors + scalars, b.len())));
        }
        let mut templates = BTreeMap::new();
        for i in 0..count {
            let key = u32_le(b, keys + 4 * i)?;
            let start = data + 2 * u32_le(b, offsets + 4 * i)? as usize;
            let ends_at = start + 2 * (colors + scalars);
            let mut prev = 0usize;
            let mut cols = Vec::with_capacity(colors + scalars);
            for c in 0..colors + scalars {
                let end = u16_le(b, start + 2 * c)? as usize;
                if end < prev {
                    return Err(FormatError::invalid(F, format!("template {key}: column {c} ends before it starts")));
                }
                let width = if c < colors { 3 } else { 1 };
                let halves = end - prev;
                units = units.saturating_add(halves);
                if units > b.len() {
                    return Err(FormatError::invalid(F, format!("template {key}: the columns name more values than the file holds")));
                }
                let read = |n: usize, at: usize| -> Result<Vec<u16>> { (0..n).map(|k| u16_le(b, ends_at + 2 * (at + k))).collect() };
                let col = if halves == 0 {
                    Column::Default
                } else if halves == width {
                    Column::Repeated(read(halves, prev)?)
                } else if halves == STAINS * width {
                    Column::PerStain(read(halves, prev)?)
                } else {
                    // N elements, then 254 index bytes (127 units of 2 bytes)
                    let index_units = STAINS / 2;
                    let value_halves = halves
                        .checked_sub(index_units)
                        .filter(|v| v % width == 0)
                        .ok_or_else(|| FormatError::invalid(F, format!("template {key}: column {c} has {halves} units: not an element count plus 254 index bytes")))?;
                    let index: Vec<u8> = b
                        .get(ends_at + 2 * (prev + value_halves)..ends_at + 2 * (prev + value_halves) + STAINS)
                        .ok_or_else(|| FormatError::invalid(F, "file cut short"))?
                        .to_vec();
                    Column::Indexed { values: read(value_halves, prev)?, index }
                };
                cols.push(col);
                prev = end;
            }
            let scalars_cols = cols.split_off(colors);
            templates.insert(key, Template { colors: cols, scalars: scalars_cols });
        }
        Ok(StmFile { version, color_count: colors, scalar_count: scalars, templates })
    }

    /// The template numbers of the file.
    pub fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.templates.keys().copied()
    }

    pub fn has(&self, template: u32) -> bool {
        self.templates.contains_key(&template)
    }

    /// What template `template` gives stain `stain` (1..=254; 0 is "no dye"); `None` when the file has no such template.
    pub fn pack(&self, template: u32, stain: u8) -> Option<DyePack> {
        if stain == 0 {
            return None;
        }
        let t = self.templates.get(&template)?;
        let color = |i: usize| t.colors.get(i).and_then(|c| c.get(3, stain)).map(|h| [h[0], h[1], h[2]]);
        Some(DyePack {
            diffuse: color(0),
            specular: color(1),
            emissive: color(2),
            scalars: t.scalars.iter().map(|c| c.get(1, stain).map(|h| h[0])).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of one template: diffuse = 254 values (stain s -> half s), specular = indexed (2 values, stains 1 and 3 read
    /// them), emissive = one repeated value, one scalar = no value, another = one repeated value.
    fn synthetic() -> Vec<u8> {
        let mut body: Vec<u16> = Vec::new();
        let mut ends: Vec<u16> = Vec::new();
        // diffuse: 254 x 3 halves
        for s in 1..=254u16 {
            body.extend([s, s + 1000, s + 2000]);
        }
        ends.push(body.len() as u16);
        // specular: 2 values + 127 units of index
        body.extend([10, 11, 12, 20, 21, 22]);
        let mut index = vec![0u8; 254];
        index[0] = 255;
        index[1] = 1;
        index[3] = 2;
        for pair in index.chunks(2) {
            body.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        ends.push(body.len() as u16);
        // emissive: one value
        body.extend([7, 8, 9]);
        ends.push(body.len() as u16);
        // scalar 0: none; scalar 1: one value
        ends.push(body.len() as u16);
        body.push(0x3C00);
        ends.push(body.len() as u16);
        let mut f = Vec::new();
        f.extend(MAGIC.to_le_bytes());
        f.extend(0x0101u16.to_le_bytes());
        f.extend(1u16.to_le_bytes());
        f.extend([0, 0]);
        f.extend(500u32.to_le_bytes());
        f.extend(0u32.to_le_bytes());
        for e in ends.iter().chain(body.iter()) {
            f.extend(e.to_le_bytes());
        }
        f
    }

    #[test]
    fn the_four_column_shapes_read_by_stain() {
        let f = StmFile::parse(&synthetic()).unwrap();
        assert_eq!((f.color_count, f.scalar_count), (3, 2));
        assert!(f.has(500) && !f.has(501));
        let p = f.pack(500, 3).unwrap();
        assert_eq!(p.diffuse, Some([3, 1003, 2003]));
        assert_eq!(p.specular, Some([20, 21, 22]));
        assert_eq!(p.emissive, Some([7, 8, 9]));
        assert_eq!(p.scalars, vec![None, Some(0x3C00)]);
        // stain 2 has no index entry: no specular; stain 1 reads the first value
        assert_eq!(f.pack(500, 2).unwrap().specular, None);
        assert_eq!(f.pack(500, 1).unwrap().specular, Some([10, 11, 12]));
        assert_eq!(f.pack(500, 254).unwrap().diffuse, Some([254, 1254, 2254]));
        assert_eq!(f.pack(500, 0), None);
    }

    #[test]
    fn a_truncated_or_foreign_file_is_an_error() {
        let b = synthetic();
        assert!(StmFile::parse(&b[..b.len() - 2]).is_err());
        assert!(StmFile::parse(&[0u8; 16]).is_err());
    }
}
