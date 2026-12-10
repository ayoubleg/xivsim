//! Animation containers (`.pap`): a game header with the animation list, a Havok tagfile holding the
//! `hkaAnimationContainer` (one binding per animation), then the animations' timelines.
//!
//! Layout as read by the trusted C# port (`Waju-Sims/tools/XivExport/Anim/XivFormats/Pap.cs`): magic `pap `, i32
//! version (4), i16 animation count (8), u16 model id (10), u8 model type (12; 0 human, 1 monster, 2 demihuman,
//! 3 weapon), u8 variant (13), i32 info offset (14), i32 Havok offset (18), i32 timeline offset (22). Animation
//! entries are 40 bytes at the info offset: 32-byte NUL-padded name, u16 type, i16 Havok binding index, i32 face flag.
//! The Havok payload is `[havok offset, timeline offset)`; the timeline section (from the timeline offset to the end)
//! is kept raw.

use crate::havok::{AnimationBinding, AnimationContainer};
use crate::{FormatError, GameSource, Result};

const F: &str = "PAP";

/// One animation entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PapAnimation {
    pub name: String,
    pub kind: u16,
    /// Index of the binding in the Havok container.
    pub havok_index: i16,
    pub face: bool,
    /// The 40 bytes of the entry as stored.
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PapFile {
    pub version: i32,
    pub model_id: u16,
    pub model_type: u8,
    pub variant: u8,
    pub info_offset: usize,
    pub havok_offset: usize,
    pub timeline_offset: usize,
    pub animations: Vec<PapAnimation>,
    pub havok: Vec<u8>,
    /// Bytes from the timeline offset to the end (the animations' TMB timelines, not decoded here).
    pub timelines: Vec<u8>,
    pub container: AnimationContainer,
}

impl PapFile {
    /// Header and entries only (no Havok decoding); `container` is left empty.
    pub fn parse_header(d: &[u8]) -> Result<Self> {
        if d.len() < 26 || &d[..4] != b"pap " {
            return Err(FormatError::invalid(F, "bad magic (expected 'pap ')"));
        }
        let i32_at = |o: usize| i32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        let version = i32_at(4);
        let count = i16::from_le_bytes([d[8], d[9]]);
        let model_id = u16::from_le_bytes([d[10], d[11]]);
        let (model_type, variant) = (d[12], d[13]);
        let off = |v: i32, what: &str| usize::try_from(v).map_err(|_| FormatError::invalid(F, format!("{what} {v} is negative")));
        let info_offset = off(i32_at(14), "info offset")?;
        let havok_offset = off(i32_at(18), "havok offset")?;
        let timeline_offset = off(i32_at(22), "timeline offset")?;
        let count = usize::try_from(count).map_err(|_| FormatError::invalid(F, format!("animation count {count}")))?;
        // Untrusted count: the entries must fit in the file before anything is reserved.
        if info_offset.saturating_add(count.saturating_mul(40)) > d.len() {
            return Err(FormatError::invalid(F, format!("{count} animation entries cannot fit in {} bytes", d.len())));
        }
        let mut animations = Vec::with_capacity(count);
        for i in 0..count {
            let at = info_offset + 40 * i;
            let raw = d.get(at..at + 40).ok_or_else(|| FormatError::invalid(F, format!("animation entry {i} at {at} past the end")))?;
            let name_bytes = &raw[..32];
            let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(32);
            animations.push(PapAnimation {
                name: String::from_utf8_lossy(&name_bytes[..end]).into_owned(),
                kind: u16::from_le_bytes([raw[32], raw[33]]),
                havok_index: i16::from_le_bytes([raw[34], raw[35]]),
                face: i32::from_le_bytes(raw[36..40].try_into().unwrap()) != 0,
                raw: raw.to_vec(),
            });
        }
        if timeline_offset < havok_offset || timeline_offset > d.len() {
            return Err(FormatError::invalid(F, format!("havok section [{havok_offset}, {timeline_offset}) out of range (size {})", d.len())));
        }
        Ok(Self {
            version,
            model_id,
            model_type,
            variant,
            info_offset,
            havok_offset,
            timeline_offset,
            animations,
            havok: d[havok_offset..timeline_offset].to_vec(),
            timelines: d[timeline_offset..].to_vec(),
            container: AnimationContainer { skeletons: Vec::new(), bindings: Vec::new() },
        })
    }

    pub fn parse(d: &[u8]) -> Result<Self> {
        let mut p = Self::parse_header(d)?;
        // The game ships placeholder paps with no animation and a 6-byte section where the Havok tagfile would be
        // (TEA: m0156 mon_sp001..006, d1007 resident/action.pap, 32 bytes each). They have no container (the section
        // stays in `havok`, raw); the C# reader throws on them.
        if p.animations.is_empty() && !p.havok.starts_with(&[0x1E, 0x0D, 0xB0, 0xCA, 0xCE, 0xFA, 0x11, 0xD0]) {
            return Ok(p);
        }
        p.container = AnimationContainer::from_havok(&p.havok)?;
        for a in &p.animations {
            if a.havok_index < 0 || a.havok_index as usize >= p.container.bindings.len() {
                return Err(FormatError::invalid(F, format!("animation '{}' names binding {} ({} bindings)", a.name, a.havok_index, p.container.bindings.len())));
            }
        }
        Ok(p)
    }

    pub fn read(src: &dyn GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// The binding of an animation entry.
    pub fn binding(&self, anim: &PapAnimation) -> &AnimationBinding {
        &self.container.bindings[anim.havok_index as usize]
    }

    pub fn animation(&self, name: &str) -> Option<&PapAnimation> {
        self.animations.iter().find(|a| a.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_entries() {
        let mut d = vec![0u8; 26];
        d[..4].copy_from_slice(b"pap ");
        d[4..8].copy_from_slice(&0x0002_0001i32.to_le_bytes());
        d[8..10].copy_from_slice(&2i16.to_le_bytes());
        d[10..12].copy_from_slice(&260u16.to_le_bytes());
        d[12] = 1;
        d[13] = 1;
        d[14..18].copy_from_slice(&26i32.to_le_bytes());
        let havok = 26 + 80;
        d[18..22].copy_from_slice(&(havok as i32).to_le_bytes());
        d[22..26].copy_from_slice(&(havok as i32 + 3).to_le_bytes());
        for (name, idx, face) in [("cbbm_id0", 1i16, 0i32), ("face_a", 0, 1)] {
            let mut e = [0u8; 40];
            e[..name.len()].copy_from_slice(name.as_bytes());
            e[32..34].copy_from_slice(&7u16.to_le_bytes());
            e[34..36].copy_from_slice(&idx.to_le_bytes());
            e[36..40].copy_from_slice(&face.to_le_bytes());
            d.extend(e);
        }
        d.extend([1, 2, 3, 9, 9]);
        let p = PapFile::parse_header(&d).unwrap();
        assert_eq!((p.model_id, p.model_type, p.variant), (260, 1, 1));
        assert_eq!(p.animations[0].name, "cbbm_id0");
        assert_eq!(p.animations[0].havok_index, 1);
        assert!(!p.animations[0].face && p.animations[1].face);
        assert_eq!(p.havok, vec![1, 2, 3]);
        assert_eq!(p.timelines, vec![9, 9]);
        // the Havok payload is not a tagfile: full parse fails with an error, not a panic
        assert!(PapFile::parse(&d).is_err());
        // placeholder pap: no animation, empty Havok section
        let mut e = d[..26].to_vec();
        e[8..10].copy_from_slice(&0i16.to_le_bytes());
        e[18..22].copy_from_slice(&26i32.to_le_bytes());
        e[22..26].copy_from_slice(&26i32.to_le_bytes());
        e.extend([0u8; 6]);
        let p = PapFile::parse(&e).unwrap();
        assert!(p.animations.is_empty() && p.container.bindings.is_empty() && p.timelines.len() == 6);
    }

    #[test]
    fn an_overstated_animation_count_is_an_error() {
        let mut d = vec![0u8; 26];
        d[..4].copy_from_slice(b"pap ");
        d[8..10].copy_from_slice(&i16::MAX.to_le_bytes());
        d[14..18].copy_from_slice(&26i32.to_le_bytes());
        d[18..22].copy_from_slice(&26i32.to_le_bytes());
        d[22..26].copy_from_slice(&26i32.to_le_bytes());
        assert!(PapFile::parse_header(&d).is_err());
    }
}
