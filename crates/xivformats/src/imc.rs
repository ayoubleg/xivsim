//! `.imc` image change files: per model variant, the material set, decal, attribute mask (which `atr_a`..`atr_j`
//! parts show), sound, VFX and material animation ids.
//!
//! Origin: the reads `XivExport` makes through Lumina `ImcFile` (`Program.cs:500-523` `SubmeshFilter`:
//! `GetPart(0)`, `Variants[variant - 1]` or `DefaultVariant` when out of range, `AttributeMask`; `Anim/MatFacts.cs:39-46`:
//! `MaterialId`, `VfxId`, `DecalId`, `SoundId`, `MaterialAnimationId`). Layout as Lumina reads it: `u16` variant count,
//! `u16` part mask, then one 6-byte entry per part (default variant), then `count` x parts entries; an entry is
//! `u8 material id, u8 decal id, u16 attribute (low 10 bits) + sound (high 6 bits), u8 vfx id, u8 material anim id`.
//! The parser checks the file length against that layout (`Invalid` otherwise), so a wrong layout cannot pass silently.

use crate::cursor::Cursor;
use crate::{FormatError, Result};

const F: &str = "IMC";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImcEntry {
    pub material_id: u8,
    pub decal_id: u8,
    /// Attribute mask (low 10 bits) and sound id (high 6 bits) as stored.
    pub attribute_and_sound: u16,
    pub vfx_id: u8,
    pub material_animation_id: u8,
}

impl ImcEntry {
    pub fn attribute_mask(&self) -> u16 {
        self.attribute_and_sound & 0x3FF
    }
    pub fn sound_id(&self) -> u8 {
        (self.attribute_and_sound >> 10) as u8
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImcPart {
    pub default_variant: ImcEntry,
    pub variants: Vec<ImcEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImcFile {
    pub count: u16,
    pub part_mask: u16,
    pub parts: Vec<ImcPart>,
}

impl ImcFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut c = Cursor::new(bytes, F);
        let count = c.u16("header")?;
        let part_mask = c.u16("header")?;
        let parts_n = part_mask.count_ones() as usize;
        let expected = 4 + (count as usize + 1) * parts_n * 6;
        if bytes.len() != expected {
            return Err(FormatError::invalid(F, format!("{} bytes, layout gives {expected} ({count} variants, {parts_n} parts)", bytes.len())));
        }
        let entry = |c: &mut Cursor| -> Result<ImcEntry> {
            Ok(ImcEntry {
                material_id: c.u8("entry")?,
                decal_id: c.u8("entry")?,
                attribute_and_sound: c.u16("entry")?,
                vfx_id: c.u8("entry")?,
                material_animation_id: c.u8("entry")?,
            })
        };
        let mut parts: Vec<ImcPart> = Vec::with_capacity(parts_n);
        for _ in 0..parts_n {
            parts.push(ImcPart { default_variant: entry(&mut c)?, variants: Vec::with_capacity(count as usize) });
        }
        for _ in 0..count {
            for p in parts.iter_mut() {
                p.variants.push(entry(&mut c)?);
            }
        }
        Ok(ImcFile { count, part_mask, parts })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// Entry of a 1-based variant of a part; the default entry when the variant is 0 or past the end (`Program.cs:509`).
    pub fn variant(&self, part: usize, variant: usize) -> Option<&ImcEntry> {
        let p = self.parts.get(part)?;
        Some(if variant == 0 || variant > p.variants.len() { &p.default_variant } else { &p.variants[variant - 1] })
    }
}

/// The submesh filter of `XivExport` (`Program.cs:512-522`): attributes `atr_a`..`atr_j` follow the variant's mask, the
/// names in `hidden` are hidden, every other attribute is shown. Returns, for a submesh attribute mask, whether to keep it.
pub fn submesh_filter(attribute_names: &[String], variant_mask: u16, hidden: &[&str]) -> impl Fn(u32) -> bool {
    let enabled: Vec<bool> = attribute_names
        .iter()
        .map(|a| {
            let b = a.as_bytes();
            let lettered = b.len() == 5 && a.starts_with("atr_") && (b'a'..=b'j').contains(&b[4]);
            !hidden.contains(&a.as_str()) && (!lettered || variant_mask & (1 << (b[4] - b'a')) != 0)
        })
        .collect();
    move |sub_mask: u32| enabled.iter().enumerate().all(|(i, &e)| i >= 32 || sub_mask & (1u32 << i) == 0 || e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_part_two_variants() {
        let mut d = vec![2, 0, 1, 0];
        d.extend([1, 0, 0x03, 0x04, 0, 0]); // default: mask 0x003, sound 1
        d.extend([1, 0, 0x01, 0x00, 5, 0]);
        d.extend([2, 0, 0x02, 0x00, 0, 0]);
        let f = ImcFile::parse(&d).unwrap();
        assert_eq!(f.variant(0, 1).unwrap().vfx_id, 5);
        assert_eq!(f.variant(0, 2).unwrap().attribute_mask(), 2);
        assert_eq!(f.variant(0, 9).unwrap().sound_id(), 1);
        assert!(ImcFile::parse(&d[..d.len() - 1]).is_err());
        let names = vec!["atr_a".to_string(), "atr_b".to_string(), "atr_x".to_string()];
        let keep = submesh_filter(&names, 0b01, &["atr_x"]);
        assert!(keep(0b001));
        assert!(!keep(0b010));
        assert!(!keep(0b100));
        assert!(keep(0));
    }
}
