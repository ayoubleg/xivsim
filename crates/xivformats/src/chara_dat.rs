//! The game's saved appearance files (`FFXIV_CHARA_NN.dat`, written by the character creation screen): the physical appearance of
//! a character, no equipment. docs/tech/chara-import.md section 6.
//!
//! Layout of versions 1 to 8 (212 bytes, little endian), established on real files and checked against the public Rust
//! crate `physis` (`src/savedata/chardat.rs`, read only, nothing copied):
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0x00 | 4 | signature `14 FF 13 20` (the value `0x2013FF14`) |
//! | 0x04 | 4 | version (seen: 1, 2, 3, 4, 7, 8) |
//! | 0x08 | 4 | checksum |
//! | 0x0C | 4 | zero |
//! | 0x10 | 26 | customisation bytes, the same 26 as a `.chara` / `BNpcCustomize` row |
//! | 0x2A | 2 | voice (`u16`) |
//! | 0x2C | 4 | timestamp (`u32`, Unix seconds by its values) |
//! | 0x30 | 164 | comment, text padded with zero bytes |
//!
//! Checksum: XOR over the 196 bytes from 0x10 to the end (customisation, voice, timestamp, comment) of `byte << (index % 24)`,
//! index counted from 0x10. Proven here: it matches on every real file read. A mismatch is a warning, never an error.
//!
//! Layout of version 9 (244 bytes), taken from the migration code of the 8.0 benchmark executable (docs/tech/npc-re/chara-8.0.md
//! section 3.2). **No real version-9 file has been read**: the reader is tested on a synthetic file built from that layout only.
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0x00..0x0F | 16 | header as above (version 9); checksum over 228 bytes |
//! | 0x10 | 26 | customisation bytes 0 to 25, unchanged |
//! | 0x2A | 30 | customisation bytes 26 to 55 (new; which byte drives what is mostly open) |
//! | 0x48 | 1 | voice (`u8`) |
//! | 0x49 | 3 | zero in the migration, role open: carried as is |
//! | 0x4C | 4 | timestamp |
//! | 0x50 | 164 | comment |
//!
//! A version above 9 is refused with a clear message (the game's own reader does the same).

use crate::chara::{CharaCustomize, CharaFile};
use crate::{FormatError, Result};

const F: &str = "chara_dat";

pub const SIGNATURE: u32 = 0x2013_FF14;
/// Size of the files of versions 1 to 8.
pub const SIZE: usize = 212;
/// Size of a version-9 file.
pub const SIZE_V9: usize = 244;
/// Newest version this reader knows; a newer file is refused.
pub const LATEST_VERSION: u32 = 9;
/// Versions seen on real files (2 and 7 on the 8.0 benchmark's files, 9 only from the benchmark's executable); another
/// one below 9 is read the same way, with a warning.
pub const KNOWN_VERSIONS: [u32; 7] = [1, 2, 3, 4, 7, 8, 9];
const BODY_START: usize = 0x10;
const COMMENT_START: usize = 0x30;
const COMMENT_START_V9: usize = 0x50;
/// Customisation bytes added by version 9 (bytes 26 to 55).
pub const EXTRA_LEN: usize = 30;

/// A parsed appearance file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharaDat {
    pub version: u32,
    pub checksum: u32,
    /// The customisation; bytes 26 to 55 (version 9) are in `customize.ext`, zeros for older files, which have none.
    pub customize: CharaCustomize,
    /// The three bytes at 0x49 of a version-9 file (role open); zeros otherwise.
    pub reserved_v9: [u8; 3],
    pub voice: u16,
    pub timestamp: u32,
    pub comment: String,
    /// What is odd but readable (unknown version, bad checksum, values outside the game's ranges, extra bytes).
    pub warnings: Vec<String>,
}

/// The checksum of the bytes that follow the header (196 before version 9, 228 from it).
pub fn checksum(body: &[u8]) -> u32 {
    body.iter().enumerate().fold(0u32, |c, (i, b)| c ^ ((*b as u32) << (i % 24)))
}

impl CharaDat {
    /// Reads a file. Errors: shorter than the size of its version (truncated), wrong signature, version above
    /// [`LATEST_VERSION`]. Never panics.
    pub fn parse(b: &[u8]) -> Result<CharaDat> {
        if b.len() < 12 {
            return Err(FormatError::invalid(F, format!("{} bytes, {SIZE} expected (truncated file)", b.len())));
        }
        let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        if u32_at(0) != SIGNATURE {
            return Err(FormatError::invalid(F, "bad signature, not an appearance file"));
        }
        let version = u32_at(4);
        if version > LATEST_VERSION {
            return Err(FormatError::invalid(
                F,
                format!("appearance file version {version} is newer than the newest this reader knows ({LATEST_VERSION}): update xivsim"),
            ));
        }
        let v9 = version >= 9;
        let size = if v9 { SIZE_V9 } else { SIZE };
        if b.len() < size {
            return Err(FormatError::invalid(F, format!("{} bytes, {size} expected for version {version} (truncated file)", b.len())));
        }
        let mut w = Vec::new();
        if b.len() > size {
            w.push(format!("{} bytes, {size} expected: the extra bytes are ignored", b.len()));
        }
        if !KNOWN_VERSIONS.contains(&version) {
            w.push(format!("version {version} is not one of the versions seen ({KNOWN_VERSIONS:?}): read as the same layout"));
        }
        let stored = u32_at(8);
        let computed = checksum(&b[BODY_START..size]);
        if stored != computed {
            w.push(format!("checksum {stored:#010x} does not match the contents ({computed:#010x}): read anyway"));
        }
        let c = &b[BODY_START..BODY_START + 26];
        let customize = CharaCustomize {
            race: c[0],
            gender: c[1],
            age: c[2],
            height: c[3],
            tribe: c[4],
            head: c[5],
            hair: c[6],
            enable_highlights: c[7] != 0,
            skintone: c[8],
            r_eye_color: c[9],
            hair_tone: c[10],
            highlights: c[11],
            facial_features: c[12],
            limbal_eyes: c[13],
            eyebrows: c[14],
            l_eye_color: c[15],
            eyes: c[16],
            nose: c[17],
            jaw: c[18],
            mouth: c[19],
            lips_tone_fur_pattern: c[20],
            ear_muscle_tail_size: c[21],
            tail_ears_type: c[22],
            bust: c[23],
            face_paint: c[24],
            face_paint_color: c[25],
            ext: [0; EXTRA_LEN],
        };
        if !(1..=8).contains(&customize.race) {
            w.push(format!("race {} is outside 1..=8", customize.race));
        }
        if customize.gender > 1 {
            w.push(format!("gender {} is not 0 or 1", customize.gender));
        }
        if !(1..=16).contains(&customize.tribe) {
            w.push(format!("clan {} is outside 1..=16", customize.tribe));
        }
        let mut customize = customize;
        let mut reserved_v9 = [0u8; 3];
        let (voice, time_at, text_at) = if v9 {
            customize.ext.copy_from_slice(&b[0x2A..0x2A + EXTRA_LEN]);
            reserved_v9.copy_from_slice(&b[0x49..0x4C]);
            (b[0x48] as u16, 0x4C, COMMENT_START_V9)
        } else {
            (u16::from_le_bytes([b[0x2A], b[0x2B]]), 0x2C, COMMENT_START)
        };
        let text = &b[text_at..size];
        let n = text.iter().position(|x| *x == 0).unwrap_or(text.len());
        Ok(CharaDat {
            version,
            checksum: stored,
            customize,
            reserved_v9,
            voice,
            timestamp: u32_at(time_at),
            comment: String::from_utf8_lossy(&text[..n]).into_owned(),
            warnings: w,
        })
    }

    /// The same description the `.chara` reader gives (no equipment): everything downstream is shared.
    pub fn to_chara(&self) -> CharaFile {
        let mut f = CharaFile { customize: self.customize.clone(), warnings: self.warnings.clone(), ..Default::default() };
        if self.customize.race == 0 {
            f.customize.race = 1;
        }
        if self.customize.tribe == 0 {
            f.customize.tribe = 1;
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic file built here: Elezen / Wildwood / feminine, comment "abc".
    fn sample() -> Vec<u8> {
        let mut b = vec![0u8; SIZE];
        b[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&4u32.to_le_bytes());
        let c = [2u8, 1, 1, 50, 3, 7, 9, 1, 12, 20, 30, 40, 5, 6, 7, 20, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
        b[0x10..0x10 + 26].copy_from_slice(&c);
        b[0x2A..0x2C].copy_from_slice(&321u16.to_le_bytes());
        b[0x2C..0x30].copy_from_slice(&1_700_000_000u32.to_le_bytes());
        b[0x30..0x33].copy_from_slice(b"abc");
        let ck = checksum(&b[0x10..]);
        b[8..12].copy_from_slice(&ck.to_le_bytes());
        b
    }

    #[test]
    fn reads_every_field_at_its_offset() {
        let d = CharaDat::parse(&sample()).unwrap();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let c = &d.customize;
        assert_eq!((c.race, c.gender, c.age, c.height, c.tribe, c.head, c.hair, c.enable_highlights), (2, 1, 1, 50, 3, 7, 9, true));
        assert_eq!((c.skintone, c.r_eye_color, c.hair_tone, c.highlights, c.facial_features, c.limbal_eyes), (12, 20, 30, 40, 5, 6));
        assert_eq!((c.eyebrows, c.l_eye_color, c.eyes, c.nose, c.jaw, c.mouth, c.lips_tone_fur_pattern), (7, 20, 8, 9, 10, 11, 12));
        assert_eq!((c.ear_muscle_tail_size, c.tail_ears_type, c.bust, c.face_paint, c.face_paint_color), (13, 14, 15, 16, 17));
        assert_eq!((d.version, d.voice, d.timestamp, d.comment.as_str()), (4, 321, 1_700_000_000, "abc"));
        let ch = d.to_chara();
        assert_eq!(ch.body_code(), 601, "Elezen feminine, normal age");
        assert_eq!(ch.bnpc_columns()[0], ("Race", 2));
    }

    #[test]
    fn truncated_and_foreign_files_are_errors_not_panics() {
        let s = sample();
        for n in [0, 3, 16, 100, SIZE - 1] {
            assert!(CharaDat::parse(&s[..n]).is_err(), "{n}");
        }
        let mut bad = s.clone();
        bad[0] = 0;
        assert!(CharaDat::parse(&bad).is_err());
    }

    #[test]
    fn odd_but_readable_files_warn() {
        let mut s = sample();
        s[4] = 6; // below 9 but not seen
        s[8] ^= 1;
        s.push(0);
        let d = CharaDat::parse(&s).unwrap();
        assert_eq!(d.warnings.len(), 3, "{:?}", d.warnings);
        assert_eq!(d.customize.race, 2);
    }

    /// A synthetic version-9 file (built from the proven layout; no real one exists): bytes 26 to 55 get distinct values.
    fn sample_v9() -> Vec<u8> {
        let mut b = vec![0u8; SIZE_V9];
        b[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&9u32.to_le_bytes());
        let c = [2u8, 1, 1, 50, 3, 7, 9, 1, 12, 20, 30, 40, 5, 6, 7, 20, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
        b[0x10..0x10 + 26].copy_from_slice(&c);
        for i in 0..EXTRA_LEN {
            b[0x2A + i] = 100 + i as u8;
        }
        b[0x48] = 11;
        b[0x49..0x4C].copy_from_slice(&[1, 2, 3]);
        b[0x4C..0x50].copy_from_slice(&1_800_000_000u32.to_le_bytes());
        b[0x50..0x53].copy_from_slice(b"v9!");
        let ck = checksum(&b[0x10..]);
        b[8..12].copy_from_slice(&ck.to_le_bytes());
        b
    }

    #[test]
    fn version_9_reads_the_wider_layout() {
        let d = CharaDat::parse(&sample_v9()).unwrap();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        assert_eq!((d.customize.race, d.customize.face_paint_color), (2, 17));
        assert_eq!(d.customize.ext[0], 100);
        assert_eq!(d.customize.ext[29], 129);
        assert_eq!((d.customize.byte(26), d.customize.byte(55)), (100, 129));
        assert_eq!((d.version, d.voice, d.timestamp, d.comment.as_str()), (9, 11, 1_800_000_000, "v9!"));
        assert_eq!(d.reserved_v9, [1, 2, 3]);
        // the checksum covers 228 bytes: changing the last extra byte changes it
        let mut b = sample_v9();
        b[0x47] ^= 1;
        assert!(CharaDat::parse(&b).unwrap().warnings.iter().any(|w| w.starts_with("checksum")));
        // an old file has no extra bytes
        assert_eq!(CharaDat::parse(&sample()).unwrap().customize.ext, [0u8; EXTRA_LEN]);
    }

    #[test]
    fn versions_2_and_7_are_known_and_newer_than_9_is_refused() {
        for v in [2u32, 7] {
            let mut s = sample();
            s[4..8].copy_from_slice(&v.to_le_bytes());
            let ck = checksum(&s[0x10..]);
            s[8..12].copy_from_slice(&ck.to_le_bytes());
            assert!(CharaDat::parse(&s).unwrap().warnings.is_empty(), "version {v}");
        }
        let mut s = sample_v9();
        s[4] = 10;
        let e = CharaDat::parse(&s).unwrap_err().to_string();
        assert!(e.contains("version 10") && e.contains("update"), "{e}");
        // a v9 file cut at the old size is truncated, not read as old
        assert!(CharaDat::parse(&sample_v9()[..SIZE]).is_err());
    }

    #[test]
    fn comment_without_terminator_and_invalid_text_do_not_fail() {
        let mut s = sample();
        for x in &mut s[0x30..] {
            *x = 0xFF;
        }
        let d = CharaDat::parse(&s).unwrap();
        assert!(!d.comment.is_empty());
        assert!(d.warnings.iter().any(|w| w.starts_with("checksum")));
    }
}
