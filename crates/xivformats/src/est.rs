//! `chara/xls/charadb/faceskeletontemplate.est` and `hairskeletontemplate.est`: which skeleton file a face or a hair set uses
//! (docs/tech/chara-import.md section 7).
//!
//! Layout, checked on the bytes of both game files (size = 4 + 6 x count, no byte left over): `u32` count, `count` pairs of
//! `u16` (set number, race code such as 801 for `c0801`), then `count` `u16` skeleton numbers. The file is the one the public
//! modding tools (Penumbra, xivModdingFramework) call an extra skeleton table; the layout was verified here, not copied.
//! The skeleton number names `chara/human/cRRRR/skeleton/face/fSSSS/skl_cRRRRfSSSS.sklb` (`hair`, `h` for hairs); on the game
//! files every number the two tables give for a race resolves to an existing file, except number 1 for hairs (no file: no extra skeleton).

use crate::{FormatError, Result};

const F: &str = "est";

#[derive(Clone, Debug, Default)]
pub struct EstFile {
    /// (race code, set number, skeleton number)
    entries: Vec<(u16, u16, u16)>,
}

impl EstFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let count = bytes.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| FormatError::invalid(F, "shorter than 4 bytes".to_string()))?;
        let need = count.checked_mul(6).and_then(|n| n.checked_add(4)).ok_or_else(|| FormatError::invalid(F, "count overflows".to_string()))?;
        if bytes.len() != need {
            return Err(FormatError::invalid(F, format!("{} bytes, {need} expected for {count} entries", bytes.len())));
        }
        let u = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let entries = (0..count).map(|i| (u(4 + i * 4 + 2), u(4 + i * 4), u(4 + count * 4 + i * 2))).collect();
        Ok(Self { entries })
    }

    /// Skeleton number of set `set` of race code `race` (`801`); `None` when the table has no entry.
    pub fn skeleton(&self, race: u16, set: u16) -> Option<u16> {
        self.entries.iter().find(|e| e.0 == race && e.1 == set).map(|e| e.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_pairs_then_skeletons() {
        let mut b = 2u32.to_le_bytes().to_vec();
        for (set, race) in [(1u16, 801u16), (201, 801)] {
            b.extend_from_slice(&set.to_le_bytes());
            b.extend_from_slice(&race.to_le_bytes());
        }
        for s in [2u16, 202] {
            b.extend_from_slice(&s.to_le_bytes());
        }
        let f = EstFile::parse(&b).unwrap();
        assert_eq!(f.skeleton(801, 1), Some(2));
        assert_eq!(f.skeleton(801, 201), Some(202));
        assert_eq!(f.skeleton(801, 2), None);
        assert_eq!(f.skeleton(101, 1), None);
        assert!(EstFile::parse(&b[..b.len() - 1]).is_err());
        assert!(EstFile::parse(&[1, 0]).is_err());
    }
}
