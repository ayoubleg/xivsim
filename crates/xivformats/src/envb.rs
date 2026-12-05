//! `.envb` environment sets (`bgcommon/env/.../genv_*.envb`): one entry per weather id, each a directory of key blocks
//! by kind. Only what the post chain reads is typed here: kind 9 (tone map / adaptation) and kind 10 (colour filter).
//!
//! Layout (ref/apricot_port/constbuf/envb_active_entry_tea.md, post_chain_colour_filter_and_pixel_order.md section 1;
//! same walk as tools/re/scripts/envb_dump.py): the ENVS data starts at file + 0x14; the entry table is at
//! data + u32[data + 4], `u32[data + 8]` rows of 0x10 bytes `{dir offset, dir count, id, end offset}` (offsets from the
//! row); a directory entry is 12 bytes `{block offset (from the entry), key count, kind}`; a block is a u32 offset
//! header (4) followed by its key, whose first word is the time.

use std::collections::BTreeMap;

use crate::bytes::{f32_at, u32_at};
use crate::FormatError;

const DATA: usize = 0x14;

/// Kind 9 key: the six words after the time (rate, key, min, max, lerp, strength).
pub type ToneKey = [f32; 6];

/// Kind 10 key, the words the colour filter of the post chain reads (parser 140083580: `s` = stored floats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterKey {
    /// s2: LUT curve p1 (`F ? 2 w3 : 0`)
    pub lut_p1: f32,
    /// s5 = w2
    pub sat: f32,
    /// s6 = `F ? 0 : w3`
    pub fade: f32,
    /// s7 = `F ? 0 : w4`
    pub contrast: f32,
    /// s8..s10: the colour bytes (r, g, b) / 255 at key byte offset w5
    pub tint: [f32; 3],
    /// s11 = w6
    pub tint_strength: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbEntry {
    pub tone: Option<ToneKey>,
    pub filter: Option<FilterKey>,
}

/// The entries of the file by id (= weather id).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbFile {
    pub entries: BTreeMap<u32, EnvbEntry>,
}

impl EnvbFile {
    pub fn parse(d: &[u8]) -> Result<EnvbFile, FormatError> {
        let bad = |what: &str| FormatError::Invalid { format: "envb", message: what.to_string() };
        if d.len() < DATA + 12 {
            return Err(bad("file too short"));
        }
        let u = |o: usize| u32_at(d, o).map(|v| v as usize).ok_or_else(|| bad("read past the end"));
        let f = |o: usize| f32_at(d, o).ok_or_else(|| bad("read past the end"));
        let n = u(DATA + 8)?;
        let tab = DATA + u(DATA + 4)?;
        let mut entries = BTreeMap::new();
        for i in 0..n {
            let row = tab + i * 0x10;
            let (dir, count, id) = (u(row)?, u(row + 4)?, u(row + 8)? as u32);
            let mut e = EnvbEntry::default();
            for k in 0..count {
                let ent = row + dir + k * 12;
                let (block, kind) = (ent + u(ent)?, u(ent + 8)?);
                // the key: after the u32 offset header; word 0 = time
                let key = block + 4;
                let w = |i: usize| f(key + 4 * i);
                match kind {
                    9 => e.tone = Some([w(1)?, w(2)?, w(3)?, w(4)?, w(5)?, w(6)?]),
                    10 => {
                        let flag = d.get(key + 4 * 12).copied().ok_or_else(|| bad("read past the end"))? != 0;
                        let col = key + u(key + 4 * 5)?;
                        let c = d.get(col..col + 3).ok_or_else(|| bad("tint colour past the end"))?;
                        e.filter = Some(FilterKey {
                            lut_p1: if flag { 2.0 * w(3)? } else { 0.0 },
                            sat: w(2)?,
                            fade: if flag { 0.0 } else { w(3)? },
                            contrast: if flag { 0.0 } else { w(4)? },
                            tint: [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0],
                            tint_strength: w(6)?,
                        });
                    }
                    _ => {}
                }
            }
            entries.insert(id, e);
        }
        Ok(EnvbFile { entries })
    }
}
