//! `chara/xls/charamake/human.cmp`: the colour palettes of the character creator (skin, hair, eyes, lips, face paint...), by the
//! 8-bit indices the `BNpcCustomize` sheet stores (docs/tech/npc-re/cmp.md, docs/tech/render-models.md "Humains").
//!
//! Layout, checked on the bytes of the game file (size = 2 x 9216 + 32 x 5120 + 4480 = 186 752, no byte left over):
//! - `0x0000`, 9216 bytes: the shared palettes used for rendering, 256 RGBA entries each: eyes `0x000`, hair highlights `0x400`,
//!   lips `0x800`, facial features `0xC00`, face paint `0x1000` (four more, unused, follow);
//! - `0x2400`, 9216 bytes: the same nine palettes as shown by the creator's interface (not read here);
//! - `0x4800`, 32 clan blocks of 5120 bytes (clan = (Tribe - 1) x 2 + gender): skin `0x000` (256 RGBA), hair `0x400` (256 x
//!   main RGBA + sheen RGBA), then the interface copies;
//! - `0x2C800`: the proportions (not read here).
//!
//! The layout was read in the public `ironworks` fork and the XIViewer project (both MIT; code written anew). The colour a shader
//! gets is `(byte / 255)^2`, not the byte: established by the players' export blobs (`tests/models.rs`,
//! `cmp_reproduces_the_player_blobs`), whose customise colours are exactly those squares of palette entries.

use crate::{FormatError, Result};

const F: &str = "cmp";
const SHARED: usize = 0x2400;
const CLANS: usize = 0x4800;
const CLAN_SIZE: usize = 0x1400;
const CLAN_COUNT: usize = 32;
const PROPORTIONS: usize = 4480;
const PROPORTIONS_AT: usize = 2 * SHARED + CLAN_COUNT * CLAN_SIZE;
/// Exact size of the file.
pub const SIZE: usize = 2 * SHARED + CLAN_COUNT * CLAN_SIZE + PROPORTIONS;

/// One entry, as stored: sRGB-looking bytes and a weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    /// The colour the players' shaders take: `(byte / 255)^2` on each channel, the alpha untouched (`byte / 255`).
    pub fn shaded(self) -> [f32; 4] {
        let c = |b: u8| {
            let f = b as f32 / 255.0;
            f * f
        };
        [c(self.0[0]), c(self.0[1]), c(self.0[2]), self.0[3] as f32 / 255.0]
    }
}

/// The shared palettes (same for every clan).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    Eyes,
    HairHighlights,
    Lips,
    FacialFeatures,
    FacePaint,
    /// The four palettes that follow the face paint in the rendering block, which the 8.0 executable reads for the eyebrows, the
    /// eyelashes, the eyeshadow and the eyeliner (docs/tech/npc-re/chara-8.0-shaders.md section 5). The game before 8.0 never reads them.
    Eyebrows,
    Eyelashes,
    EyeShadow,
    EyeLine,
}

impl Shared {
    fn offset(self) -> usize {
        match self {
            Shared::Eyes => 0x000,
            Shared::HairHighlights => 0x400,
            Shared::Lips => 0x800,
            Shared::FacialFeatures => 0xC00,
            Shared::FacePaint => 0x1000,
            Shared::Eyebrows => 0x1400,
            Shared::Eyelashes => 0x1800,
            Shared::EyeShadow => 0x1C00,
            Shared::EyeLine => 0x2000,
        }
    }
}

#[derive(Clone)]
pub struct CmpFile {
    data: Vec<u8>,
}

impl CmpFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != SIZE {
            return Err(FormatError::invalid(F, format!("{} bytes, {SIZE} expected", bytes.len())));
        }
        Ok(Self { data: bytes.to_vec() })
    }

    /// The clan block of a tribe (`BNpcCustomize.Tribe`, base 1) and gender (0 male, 1 female); `None` outside 1..=16 / 0..=1.
    pub fn clan(tribe: u8, gender: u8) -> Option<usize> {
        ((1..=16).contains(&tribe) && gender <= 1).then(|| (tribe as usize - 1) * 2 + gender as usize)
    }

    fn rgba(&self, at: usize) -> Rgba {
        Rgba(self.data[at..at + 4].try_into().unwrap())
    }

    /// An entry of a shared palette.
    pub fn shared(&self, palette: Shared, index: u8) -> Rgba {
        self.rgba(palette.offset() + index as usize * 4)
    }

    /// Skin colour `index` of a clan block (see [`CmpFile::clan`]); `None` for a block past the 32 stored.
    pub fn skin(&self, clan: usize, index: u8) -> Option<Rgba> {
        (clan < CLAN_COUNT).then(|| self.rgba(CLANS + clan * CLAN_SIZE + index as usize * 4))
    }

    /// Hair colour `index` of a clan block: `(main, sheen)`.
    pub fn hair(&self, clan: usize, index: u8) -> Option<(Rgba, Rgba)> {
        (clan < CLAN_COUNT).then(|| {
            let at = CLANS + clan * CLAN_SIZE + 0x400 + index as usize * 8;
            (self.rgba(at), self.rgba(at + 4))
        })
    }

    /// The 14 floats of a tribe's proportions slot (group `(tribe - 1) / 2`, slot `(tribe - 1) % 2`; layout of the `Scale`
    /// struct of the public `ironworks` fork: male height min / max, male tail min / max, female height min / max, female tail
    /// min / max, bust min (3), bust max (3)).
    fn proportions(&self, tribe: u8) -> Option<[f32; 14]> {
        if !(1..=16).contains(&tribe) {
            return None;
        }
        let t = tribe as usize - 1;
        let at = PROPORTIONS_AT + (t / 2) * 560 + (t % 2) * 56;
        let mut v = [0f32; 14];
        for (i, x) in v.iter_mut().enumerate() {
            *x = f32::from_le_bytes(self.data[at + i * 4..at + i * 4 + 4].try_into().unwrap());
        }
        Some(v)
    }

    /// Height range `(short, tall)` of a tribe and gender: the stature factor of the model is the lerp of the two by `Height / 100`
    /// (rule of XIViewer, docs/tech/chara-import.md section 7).
    pub fn stature_range(&self, tribe: u8, gender: u8) -> Option<(f32, f32)> {
        let p = self.proportions(tribe)?;
        let at = if gender == 0 { 0 } else { 4 };
        Some((p[at], p[at + 1]))
    }

    /// Range `(min, max)` the byte 21 (`v / 100`, 0 above 100) interpolates for a tribe and gender: floats 2 and 3 for men, 6 and 7
    /// for women (customize-8.0-exe.md 10.5: `s = min + v / 100 x (max - min)`).
    pub fn tail_range(&self, tribe: u8, gender: u8) -> Option<(f32, f32)> {
        let p = self.proportions(tribe)?;
        let at = if gender == 0 { 2 } else { 6 };
        Some((p[at], p[at + 1]))
    }

    /// Chest scale range `(small, full)` of a tribe, one scale per axis (floats 8 to 10 and 11 to 13 of the slot; one pair per tribe,
    /// whatever the gender, as in XIViewer's palette module, docs/tech/npc-re/bust-glasses.md section 1).
    pub fn bust_range(&self, tribe: u8) -> Option<([f32; 3], [f32; 3])> {
        let p = self.proportions(tribe)?;
        Some(([p[8], p[9], p[10]], [p[11], p[12], p[13]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_clan_rule() {
        assert_eq!(SIZE, 186_752);
        assert!(CmpFile::parse(&[0; 10]).is_err());
        assert!(CmpFile::parse(&vec![0; SIZE]).is_ok());
        assert_eq!(CmpFile::clan(3, 0), Some(4));
        assert_eq!(CmpFile::clan(4, 1), Some(7));
        assert_eq!(CmpFile::clan(16, 1), Some(31));
        assert_eq!(CmpFile::clan(0, 0), None);
        assert_eq!(CmpFile::clan(1, 2), None);
    }

    #[test]
    fn entries_are_read_at_their_offsets() {
        let mut b = vec![0u8; SIZE];
        b[0x800 + 4 * 5..0x800 + 4 * 5 + 4].copy_from_slice(&[1, 2, 3, 4]);
        let at = 0x4800 + 7 * 0x1400;
        b[at + 4 * 9..at + 4 * 9 + 4].copy_from_slice(&[10, 20, 30, 255]);
        b[at + 0x400 + 8 * 2..at + 0x400 + 8 * 2 + 8].copy_from_slice(&[1, 1, 1, 255, 9, 9, 9, 9]);
        let f = CmpFile::parse(&b).unwrap();
        assert_eq!(f.shared(Shared::Lips, 5), Rgba([1, 2, 3, 4]));
        assert_eq!(f.skin(7, 9), Some(Rgba([10, 20, 30, 255])));
        assert_eq!(f.hair(7, 2), Some((Rgba([1, 1, 1, 255]), Rgba([9, 9, 9, 9]))));
        assert_eq!(f.skin(32, 0), None);
        // proportions: tribe 3 -> group 1, slot 0; female height range = floats 4 and 5
        let at = PROPORTIONS_AT + 560;
        b[at..at + 4].copy_from_slice(&0.9f32.to_le_bytes());
        b[at + 4..at + 8].copy_from_slice(&1.1f32.to_le_bytes());
        b[at + 16..at + 20].copy_from_slice(&0.8f32.to_le_bytes());
        b[at + 20..at + 24].copy_from_slice(&1.2f32.to_le_bytes());
        let f = CmpFile::parse(&b).unwrap();
        assert_eq!(f.stature_range(3, 0), Some((0.9, 1.1)));
        assert_eq!(f.stature_range(3, 1), Some((0.8, 1.2)));
        assert_eq!(f.stature_range(17, 0), None);
        b[at + 32..at + 36].copy_from_slice(&0.5f32.to_le_bytes());
        b[at + 44..at + 48].copy_from_slice(&1.5f32.to_le_bytes());
        let f = CmpFile::parse(&b).unwrap();
        assert_eq!(f.bust_range(3), Some(([0.5, 0.0, 0.0], [1.5, 0.0, 0.0])));
        assert_eq!(f.bust_range(0), None);
        // the byte 21 range: floats 2 and 3 for men, 6 and 7 for women
        b[at + 8..at + 12].copy_from_slice(&0.6f32.to_le_bytes());
        b[at + 12..at + 16].copy_from_slice(&1.0f32.to_le_bytes());
        b[at + 24..at + 28].copy_from_slice(&0.7f32.to_le_bytes());
        b[at + 28..at + 32].copy_from_slice(&1.3f32.to_le_bytes());
        let f = CmpFile::parse(&b).unwrap();
        assert_eq!((f.tail_range(3, 0), f.tail_range(3, 1), f.tail_range(0, 0)), (Some((0.6, 1.0)), Some((0.7, 1.3)), None));
        let s = Rgba([255, 0, 51, 128]).shaded();
        assert!((s[0] - 1.0).abs() < 1e-6 && s[1] == 0.0 && (s[2] - 0.04).abs() < 1e-6 && (s[3] - 128.0 / 255.0).abs() < 1e-6);
    }
}
