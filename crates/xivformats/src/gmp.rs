//! `chara/xls/equipmentparameter/gimmickparameter.gmp`: one 64-bit entry per head piece set, which says what a toggled visor
//! does to the helmet (docs/tech/npc-re/visor.md sections 2 and 9, read from the game's executable and checked on the file).
//!
//! Layout: the first `u64` is a bitmap of the blocks stored (bit `i` = block `i`, at most 64 blocks); a block holds 160 entries of
//! 8 bytes, stored one after the other for the set bits only, so the first 8 bytes are the bitmap and also entry 0 of block 0.
//! A set that is 0 reads as set 1; an absent block reads as the null entry. The public XIViewer project (MIT) reads the same
//! file (`gmp.rs`, `gating.rs`) as columns set / visor (on, animated, off) / three rotations; the bit positions here are the ones
//! the executable decodes. Code written anew.

use crate::{FormatError, Result};

const F: &str = "gmp";
const BLOCK_ENTRIES: usize = 160;

/// The file.
pub struct GimmickFile {
    bitmap: u64,
    data: Vec<u8>,
}

/// What a toggled visor does to the helmet of one set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VisorEntry {
    /// the set has the mechanism (bit 0); without it every other field reads 0
    pub enabled: bool,
    /// the game turns the bones over a short time instead of at once (bit 1; the end pose is the same)
    pub animated: bool,
    /// rotation in degrees (0 to 1023) about the local Z axis of `j_ex_met_va`, `j_ex_met_vb`, `j_ex_met_vc` when toggled
    pub degrees: [u16; 3],
    /// colour factor x 10 of the head slot, not toggled (low nibble of byte 4) and toggled (high nibble): its use is OPEN
    pub factor: [u8; 2],
}

impl GimmickFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 8 {
            return Err(FormatError::invalid(F, format!("{} bytes", bytes.len())));
        }
        let bitmap = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let blocks = bitmap.count_ones() as usize;
        if bytes.len() != blocks * BLOCK_ENTRIES * 8 {
            return Err(FormatError::invalid(F, format!("{} bytes, {blocks} blocks of {} bytes expected", bytes.len(), BLOCK_ENTRIES * 8)));
        }
        Ok(Self { bitmap, data: bytes.to_vec() })
    }

    /// The raw entry of a head set.
    pub fn raw(&self, set: u32) -> u64 {
        let set = if set == 0 { 1 } else { set as usize };
        let block = set / BLOCK_ENTRIES;
        if block >= 64 || self.bitmap >> block & 1 == 0 {
            return 0;
        }
        let stored = (self.bitmap & ((1u64 << block) - 1)).count_ones() as usize;
        let at = (stored * BLOCK_ENTRIES + set % BLOCK_ENTRIES) * 8;
        self.data.get(at..at + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
    }

    /// The decoded entry of a head set.
    pub fn visor(&self, set: u32) -> VisorEntry {
        decode(self.raw(set))
    }
}

/// Decodes one entry (`>> 2 & 0x3ff`, `>> 12 & 0x3ff`, `>> 22` of the low word; byte 4 for the factors).
pub fn decode(e: u64) -> VisorEntry {
    if e & 1 == 0 {
        return VisorEntry::default();
    }
    VisorEntry {
        enabled: true,
        animated: e >> 1 & 1 != 0,
        degrees: [(e >> 2 & 0x3FF) as u16, (e >> 12 & 0x3FF) as u16, (e >> 22 & 0x3FF) as u16],
        factor: [(e >> 32 & 0xF) as u8, (e >> 36 & 0xF) as u8],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_decoded_by_the_documented_bits() {
        // enabled, animated, A = 90, B = 17, C = 380, factors (10, 10)
        let e = 1u64 | 2 | 90 << 2 | 17 << 12 | 380 << 22 | 0xAA << 32;
        let v = decode(e);
        assert!(v.enabled && v.animated);
        assert_eq!(v.degrees, [90, 17, 380]);
        assert_eq!(v.factor, [10, 10]);
        // no enabled bit: everything reads 0
        assert_eq!(decode(90 << 2), VisorEntry::default());
    }

    #[test]
    fn blocks_are_stored_for_the_set_bits_only_and_set_zero_reads_set_one() {
        // blocks 0 and 2 stored
        let mut v = vec![0u8; 2 * BLOCK_ENTRIES * 8];
        v[..8].copy_from_slice(&0b101u64.to_le_bytes());
        let put = |v: &mut Vec<u8>, at: usize, e: u64| v[at * 8..at * 8 + 8].copy_from_slice(&e.to_le_bytes());
        put(&mut v, 1, 1 | 90 << 2); // set 1
        put(&mut v, BLOCK_ENTRIES + 7, 1 | 180 << 2); // set 327 (block 2, entry 7)
        let f = GimmickFile::parse(&v).unwrap();
        assert_eq!(f.visor(1).degrees[0], 90);
        assert_eq!(f.visor(0).degrees[0], 90);
        assert_eq!(f.visor(327).degrees[0], 180);
        assert_eq!(f.visor(200), VisorEntry::default()); // block 1 absent
        assert_eq!(f.visor(64 * BLOCK_ENTRIES as u32), VisorEntry::default());
        assert!(GimmickFile::parse(&v[..100]).is_err());
    }
}
