//! Skeleton files (`.sklb`): a small game header in front of a Havok tagfile holding an `hkaAnimationContainer`
//! with the skeleton.
//!
//! Header as read by the trusted C# port (`Waju-Sims/tools/XivExport/Anim/XivFormats/Sklb.cs`): u32 magic
//! `0x736B6C62` (little-endian; the bytes spell `blks`), u32 version; version `"1200"` (`0x31323030`) has the Havok
//! offset as a u16 at byte 10, versions `"1300"` / `"1301"` as a u32 at byte 12. The Havok payload runs from that
//! offset to the end of the file. The header bytes before it are kept as they are (`header`).

use crate::havok::{AnimationContainer, Skeleton};
use crate::{FormatError, GameSource, Result};

const F: &str = "SKLB";
pub const MAGIC: u32 = 0x736B_6C62;

#[derive(Clone, Debug, PartialEq)]
pub struct SklbFile {
    pub version: u32,
    /// Bytes before the Havok payload (magic, version, offsets, the game's own skeleton data).
    pub header: Vec<u8>,
    pub havok_offset: usize,
    pub havok: Vec<u8>,
    pub container: AnimationContainer,
}

impl SklbFile {
    /// Splits the container only (no Havok decoding): `(version, havok offset)`.
    pub fn header_of(d: &[u8]) -> Result<(u32, usize)> {
        let u32_at = |o: usize| d.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
        if d.len() < 12 {
            return Err(FormatError::invalid(F, "file too short"));
        }
        let magic = u32_at(0).unwrap();
        if magic != MAGIC {
            return Err(FormatError::invalid(F, format!("bad magic {magic:08X} (expected {MAGIC:08X})")));
        }
        let version = u32_at(4).unwrap();
        let off = match version {
            0x3132_3030 => u16::from_le_bytes([d[10], d[11]]) as usize,
            0x3133_3030 | 0x3133_3031 => u32_at(12).ok_or_else(|| FormatError::invalid(F, "file too short"))? as usize,
            v => return Err(FormatError::unsupported(F, format!("version {v:08X}"))),
        };
        if off == 0 || off > d.len() {
            return Err(FormatError::invalid(F, format!("havok offset {off} out of range (size {})", d.len())));
        }
        Ok((version, off))
    }

    pub fn parse(d: &[u8]) -> Result<Self> {
        let (version, off) = Self::header_of(d)?;
        let container = AnimationContainer::from_havok(&d[off..])?;
        if container.skeletons.is_empty() {
            return Err(FormatError::invalid(F, "the Havok container has no skeleton"));
        }
        Ok(Self { version, header: d[..off].to_vec(), havok_offset: off, havok: d[off..].to_vec(), container })
    }

    pub fn read(src: &dyn GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// The first skeleton of the container (the one the game and the C# exporter use).
    pub fn skeleton(&self) -> &Skeleton {
        &self.container.skeletons[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_versions() {
        let mut d = vec![0u8; 32];
        d[..4].copy_from_slice(&MAGIC.to_le_bytes());
        d[4..8].copy_from_slice(&0x3132_3030u32.to_le_bytes());
        d[10..12].copy_from_slice(&20u16.to_le_bytes());
        assert_eq!(SklbFile::header_of(&d).unwrap(), (0x3132_3030, 20));
        d[4..8].copy_from_slice(&0x3133_3031u32.to_le_bytes());
        d[12..16].copy_from_slice(&24u32.to_le_bytes());
        assert_eq!(SklbFile::header_of(&d).unwrap(), (0x3133_3031, 24));
        d[4..8].copy_from_slice(&0x3939_3939u32.to_le_bytes());
        assert!(matches!(SklbFile::header_of(&d), Err(FormatError::Unsupported { .. })));
        d[0] = 0;
        assert!(SklbFile::header_of(&d).is_err());
    }
}
