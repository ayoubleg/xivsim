//! The 8.0 layout of the customise bytes turned into the values of the extended `g_CustomizeParameter` (17 `float4`) of the 8.0
//! character shaders, as far as the reverse of the executable establishes them (docs/tech/npc-re/chara-8.0-shaders.md section 5).
//!
//! Byte 26 is the switch of the executable: zero keeps the old 7-`float4` branch (palette indices in the old bytes), non-zero takes
//! the extended branch (colours of the skin, the hair and the eyes are RGB bytes, the new settings are read). Only what the note
//! marks as established is computed here; the bytes whose role is OPEN (43, 46, 54, 55, the lip mask and the constants of the
//! customise object) are not read.

use crate::chara::{BYTES_8_0, EXT_LEN};
use crate::cmp::{CmpFile, Shared};

/// Names of the 30 extended bytes in the `customize` table of an index entry (`Ext26` .. `Ext55`).
pub const COLUMNS: [&str; EXT_LEN] = [
    "Ext26", "Ext27", "Ext28", "Ext29", "Ext30", "Ext31", "Ext32", "Ext33", "Ext34", "Ext35", "Ext36", "Ext37", "Ext38", "Ext39", "Ext40", "Ext41", "Ext42",
    "Ext43", "Ext44", "Ext45", "Ext46", "Ext47", "Ext48", "Ext49", "Ext50", "Ext51", "Ext52", "Ext53", "Ext54", "Ext55",
];

/// The `BNpcCustomize` names of bytes 0..26, in byte order (the `customize` table of an index entry; `Chara::bnpc_columns`).
const BASE_COLUMNS: [&str; 26] = [
    "Race", "Gender", "BodyType", "Height", "Tribe", "Face", "HairStyle", "HairHighlight", "SkinColor", "EyeHeterochromia", "HairColor", "HairHighlightColor",
    "FacialFeature", "FacialFeatureColor", "Eyebrows", "EyeColor", "EyeShape", "Nose", "Jaw", "Mouth", "LipColor", "BustOrTone1", "ExtraFeature1",
    "ExtraFeature2OrBust", "FacePaint", "FacePaintColor",
];

/// The 56 bytes of an index entry's `customize` table (`get` = value of a column), `None` when it carries no extended byte 26.
pub fn bytes_from_columns(get: impl Fn(&str) -> Option<i64>) -> Option<[u8; BYTES_8_0]> {
    get(COLUMNS[0]).filter(|v| *v != 0)?;
    let mut b = [0u8; BYTES_8_0];
    for (i, n) in BASE_COLUMNS.iter().chain(COLUMNS.iter()).enumerate() {
        b[i] = get(n).unwrap_or(0).clamp(0, 255) as u8;
    }
    Some(b)
}

/// Whether the bytes take the executable's extended branch (byte 26 is not zero).
pub fn is_extended(b: &[u8; BYTES_8_0]) -> bool {
    b[26] != 0
}

/// Au Ra skin divisors (`0x1429D0BB0` of the 8.0 executable): the extended skin colour is divided by a row of this table, indexed by
/// gender + 2 x ((clan - 1) & 1).
const AURA_SKIN_DIVISOR: [[f32; 3]; 4] = [[0.7991, 0.72306, 0.67954], [0.77582, 0.65141, 0.50289], [0.80695, 0.7011, 0.67244], [0.95597, 0.65141, 0.50289]];

/// The values of the extended customise parameter that the sim draws. Colours are linear: `(byte / 255)^2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtLook {
    /// `float4` 0: skin colour from the RGB bytes 8, 36, 37
    pub skin: [f32; 3],
    /// `float4` 16: the second skin colour (`m_SkinColorAdjusted`); equal to `skin` except for the Au Ra
    pub skin_adjusted: [f32; 3],
    /// `float4` 1: lip colour (palette `0x800`, byte 20) and opacity `(byte 34 & 0xF) / 15`
    pub lip: [f32; 4],
    /// `float4` 2 and 3: hair colours from the RGB bytes 10, 27, 28 and 11, 29, 30
    pub main: [f32; 3],
    pub mesh: [f32; 3],
    /// `float4` 4 and 5: left eye (bytes 40, 41, 42) and right eye (bytes 9, 38, 39)
    pub left_eye: [f32; 3],
    pub right_eye: [f32; 3],
    /// `float4` 6: facial feature colour (palette `0xC00`, byte 13)
    pub option: [f32; 3],
    /// `float4` 9 and 10 (`.xyz`): eyebrows (palette `0x1400`, byte 32) and eyelashes (palette `0x1800`, byte 31); `0xFF` = the main hair colour
    pub brow: [f32; 3],
    pub lash: [f32; 3],
    /// face paint layers 1 to 3: colour (palette `0x1000`, bytes 25, 49, 52) and opacity (bytes 47, 50, 53 over 15)
    pub paint: [[f32; 4]; 3],
    /// pattern number of each layer (bytes 24, 48, 51 without the mirror bit); 0 = none
    pub pattern: [u8; 3],
    /// mirror bit of each layer (bit 7 of bytes 24, 48, 51)
    pub mirrored: [bool; 3],
    /// `float4` 16 `.w`: `m_CustomizeFlag`, bit k set when layer k + 1 is pattern 22 (the seam is kept off the middle of the texture)
    pub flag: u32,
    /// byte 15, the pupil size (the left eye colour of the 26-byte layout): `EyePupilRate` is computed from it ([`crate::chara_face::pupil_rate`])
    pub pupil_size: u8,
    /// `float4` 4 and 5 `.w`: the limbal ring weight of the left and the right eye, 1 for an Au Ra whose byte 12 has bit 6 (left) or bit 5 (right)
    pub ring: [f32; 2],
    /// `float4` 9 `.w`: `m_LipGlossRate` (bits 4 to 6 of byte 34, [`crate::chara_face::lip_gloss_rate`])
    pub lip_gloss: f32,
    /// `float4` 7 `.w`: `m_EyeHighlightRate` (byte 33, [`crate::chara_face::eye_highlight_rate`])
    pub highlight: f32,
    /// byte 35: the lip outline (the mask file is `lip<byte + 1>`, [`crate::chara_face::lip_mask_number`])
    pub lip_outline: u8,
}

/// The eyebrow and eyelash colours of the 8.0 executable (`FUN_140446F90` lines 563-622, docs/tech/npc-re/customize-8.0-exe.md 10.4), shared
/// by both generations of an appearance. A palette byte other than `0xFF` is the palette entry as it is (`0x1400` for the eyebrows, `0x1800`
/// for the eyelashes, squared). `0xFF` is the main hair colour; for the eyebrows, in the five cases of [`brow_factor_entry`], that colour is
/// multiplied by the (squared) entry of the `0x1400` palette that function names. The alpha of every entry of the pack's palettes is 255.
pub fn eyebrow_color(cmp: &CmpFile, byte32: u8, main: [f32; 3], race: u8, gender: u8, clan: u8, face: u8, byte12: u8) -> [f32; 3] {
    if byte32 != UNSET_PALETTE {
        let e = cmp.shared(Shared::Eyebrows, byte32).shaded();
        return [e[0], e[1], e[2]];
    }
    match brow_factor_entry(race, gender, clan, face, byte12) {
        Some(i) => {
            let e = cmp.shared(Shared::Eyebrows, i).shaded();
            [main[0] * e[0], main[1] * e[1], main[2] * e[2]]
        }
        None => main,
    }
}

/// The eyelash colour: the `0x1800` palette entry squared, or the main hair colour for `0xFF` (without exception).
pub fn eyelash_color(cmp: &CmpFile, byte31: u8, main: [f32; 3]) -> [f32; 3] {
    if byte31 == UNSET_PALETTE {
        return main;
    }
    let e = cmp.shared(Shared::Eyelashes, byte31).shaded();
    [e[0], e[1], e[2]]
}

/// The palette byte that stands for the main hair colour (`0xFF`).
pub const UNSET_PALETTE: u8 = 0xFF;

/// The five cases where the executable multiplies the main hair colour by an entry of the eyebrow palette when the eyebrow byte is `0xFF`
/// (table of customize-8.0-exe.md 10.4; `f = face % 100`, `p = (clan - 1) & 1`, sex 1 = female, `byte12` the facial feature byte): `None`
/// for every other appearance.
pub fn brow_factor_entry(race: u8, gender: u8, clan: u8, face: u8, byte12: u8) -> Option<u8> {
    let f = face % 100;
    let p = clan.wrapping_sub(1) & 1;
    let f13 = matches!(f, 1 | 3);
    match (race, gender, p) {
        (1, 1, 0) => Some(4),
        (1, 1, 1) if f13 => Some(2),
        (1, 1, 1) if f == 2 => Some(4),
        (4, 1, 0) if f13 && byte12 & 1 == 0 => Some(3),
        (4, 1, 1) if f13 => Some(2),
        _ => None,
    }
}

/// The highlights switch: byte 7 (`0x80` as the game stores it, any non-zero value as the saved files and the index columns carry it).
pub fn highlights_on(b: &[u8; BYTES_8_0]) -> bool {
    b[7] != 0
}

fn sq(b: u8) -> f32 {
    let f = b as f32 / 255.0;
    f * f
}

fn rgb(b: &[u8; BYTES_8_0], r: usize, g: usize, bl: usize) -> [f32; 3] {
    [sq(b[r]), sq(b[g]), sq(b[bl])]
}

impl ExtLook {
    /// `None` when the bytes take the old branch (byte 26 zero). `race` is byte 0, `tribe` byte 4, `gender` byte 1.
    pub fn compute(b: &[u8; BYTES_8_0], cmp: &CmpFile) -> Option<ExtLook> {
        if !is_extended(b) {
            return None;
        }
        let (race, gender, tribe) = (b[0], b[1], b[4]);
        let pal = |p: Shared, i: u8| {
            let e = cmp.shared(p, i).shaded();
            [e[0], e[1], e[2]]
        };
        let skin = rgb(b, 8, 36, 37);
        let skin_adjusted = if race == 6 {
            let row = AURA_SKIN_DIVISOR[(gender.min(1) as usize) + 2 * ((tribe.max(1) as usize - 1) & 1)];
            [skin[0] / row[0], skin[1] / row[1], skin[2] / row[2]]
        } else {
            skin
        };
        let main = rgb(b, 10, 27, 28);
        // the layers' opacity byte is read as a 0..15 value (the note: "if the byte is under 16"); a larger byte is no layer
        let opacity = |v: u8| if v < 16 { v as f32 / 15.0 } else { 0.0 };
        let layer = |colour: u8, o: u8| {
            let c = pal(Shared::FacePaint, colour);
            [c[0], c[1], c[2], opacity(o)]
        };
        let lip = pal(Shared::Lips, b[20]);
        let pattern = [b[24] & 0x7F, b[48] & 0x7F, b[51] & 0x7F];
        let flag = pattern.iter().enumerate().map(|(k, p)| ((*p == 22) as u32) << k).sum();
        Some(ExtLook {
            skin,
            skin_adjusted,
            lip: [lip[0], lip[1], lip[2], (b[34] & 0xF) as f32 / 15.0],
            main,
            // the highlights are drawn only when their switch (byte 7) is on; off, the second hair colour is the main one (the game's own
            // saves keep the two colour triplets equal in that case; the bytes of a switched-off highlight are still there to be switched
            // back on, and an appearance converted from the 26-byte layout carries the colour its old index picked, white at index 0)
            mesh: if highlights_on(b) { rgb(b, 11, 29, 30) } else { main },
            left_eye: rgb(b, 40, 41, 42),
            right_eye: rgb(b, 9, 38, 39),
            option: pal(Shared::FacialFeatures, b[13]),
            brow: eyebrow_color(cmp, b[32], main, race, gender, tribe, b[5], b[12]),
            lash: eyelash_color(cmp, b[31], main),
            paint: [layer(b[25], b[47]), layer(b[49], b[50]), layer(b[52], b[53])],
            pattern,
            mirrored: [b[24] & 0x80 != 0, b[48] & 0x80 != 0, b[51] & 0x80 != 0],
            flag,
            pupil_size: b[15],
            ring: [(race == 6 && b[12] & 0x40 != 0) as u32 as f32, (race == 6 && b[12] & 0x20 != 0) as u32 as f32],
            lip_gloss: crate::chara_face::lip_gloss_rate(b[34]),
            highlight: crate::chara_face::eye_highlight_rate(b[33]),
            lip_outline: b[35],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmp() -> CmpFile {
        let mut d = vec![0u8; crate::cmp::SIZE];
        // lips 5, eyebrows 7, eyelashes 9, face paint 3: distinct entries
        for (at, v) in [(0x800 + 5 * 4, [200u8, 100, 50, 255]), (0x1400 + 7 * 4, [10, 20, 30, 255]), (0x1800 + 9 * 4, [40, 50, 60, 255]), (0x1000 + 3 * 4, [255, 0, 0, 255])] {
            d[at..at + 4].copy_from_slice(&v);
        }
        CmpFile::parse(&d).unwrap()
    }

    fn bytes() -> [u8; BYTES_8_0] {
        let mut b = [0u8; BYTES_8_0];
        b[0] = 4;
        b[4] = 7;
        b[26] = 1;
        b
    }

    /// The 56 bytes of a saved appearance of the 8.0 benchmark (a real file; bytes only, no text of the file): both eyelash and eyebrow
    /// colours are the same palette index, both hair colours and both eyes the same RGB triplet, the paint layer 2 is pattern 22.
    #[test]
    fn the_bytes_of_a_real_benchmark_save_read_as_the_note_says() {
        let v: [u8; 56] = [
            0x04, 0x01, 0x01, 0x53, 0x08, 0x01, 0x06, 0x00, 0xC3, 0x47, 0x6B, 0x6B, 0x00, 0x02, 0x01, 0x0F, 0x02, 0x00, 0x03, 0x82, 0xBA, 0x00, 0x03, 0x64, 0x04, 0xB1, 0x01, 0x84,
            0x7F, 0x84, 0x7F, 0x5B, 0x5B, 0x0F, 0x7F, 0x00, 0xA3, 0x91, 0x7C, 0x8F, 0x47, 0x7C, 0x8F, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x16, 0x00, 0x0F, 0x00, 0x00, 0x09, 0x00, 0x00,
        ];
        let l = ExtLook::compute(&v, &cmp()).unwrap();
        assert_eq!(l.main, l.mesh, "highlights off: the two hair triplets are equal");
        assert_eq!(l.left_eye, l.right_eye);
        assert_eq!(l.pattern, [4, 22, 0]);
        assert_eq!(l.flag, 2, "layer 2 is pattern 22");
        assert_eq!((l.paint[0][3], l.paint[1][3], l.paint[2][3]), (1.0, 1.0, 9.0 / 15.0));
        // the lash and brow bytes are palette indices (0x5B twice), not RGB
        let mut w = v;
        w[31] = 0xFF;
        assert_eq!(ExtLook::compute(&w, &cmp()).unwrap().lash, l.main);
    }

    /// The highlight colour bytes are drawn only when the switch (byte 7) is on: a switched-off highlight whose colour bytes hold something
    /// else (white, the colour of index 0, after a conversion from the 26-byte layout) must not show.
    #[test]
    fn highlights_show_only_when_their_switch_is_on() {
        let mut b = bytes();
        (b[10], b[27], b[28]) = (200, 100, 50);
        (b[11], b[29], b[30]) = (255, 255, 255);
        let off = ExtLook::compute(&b, &cmp()).unwrap();
        assert_eq!(off.mesh, off.main, "switch off: the highlights are the main colour");
        // either way the game stores the switch: 0x80, or 1 in the index columns
        for on in [0x80u8, 1] {
            b[7] = on;
            let l = ExtLook::compute(&b, &cmp()).unwrap();
            assert_ne!(l.mesh, l.main, "switch {on}: the highlights show");
            assert_eq!(l.mesh, [1.0, 1.0, 1.0]);
            assert_eq!(l.main, off.main);
        }
    }

    #[test]
    fn byte_26_is_the_switch() {
        let mut b = bytes();
        b[26] = 0;
        assert!(ExtLook::compute(&b, &cmp()).is_none());
        assert!(ExtLook::compute(&bytes(), &cmp()).is_some());
    }

    #[test]
    fn colours_are_squared_rgb_bytes_and_palettes() {
        let mut b = bytes();
        (b[8], b[36], b[37]) = (255, 0, 51);
        (b[40], b[41], b[42]) = (51, 51, 51);
        (b[9], b[38], b[39]) = (0, 255, 0);
        b[20] = 5;
        b[34] = 0x68; // opacity 8 / 15, gloss 6 (not read here)
        b[32] = 7;
        b[31] = 9;
        let l = ExtLook::compute(&b, &cmp()).unwrap();
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(near(l.skin, [1.0, 0.0, 0.04]));
        assert_eq!(l.skin_adjusted, l.skin);
        assert!(near(l.left_eye, [0.04; 3]));
        assert_eq!(l.right_eye, [0.0, 1.0, 0.0]);
        assert!((l.lip[0] - (200.0f32 / 255.0).powi(2)).abs() < 1e-6 && (l.lip[3] - 8.0 / 15.0).abs() < 1e-6);
        assert!((l.brow[2] - (30.0f32 / 255.0).powi(2)).abs() < 1e-6 && (l.lash[0] - (40.0f32 / 255.0).powi(2)).abs() < 1e-6);
        // 0xFF = the main hair colour
        b[32] = 0xFF;
        (b[10], b[27], b[28]) = (255, 255, 0);
        assert_eq!(ExtLook::compute(&b, &cmp()).unwrap().brow, [1.0, 1.0, 0.0]);
    }

    /// The five eyebrow cases of the note (10.4): the main colour times the squared `0x1400` entry; every other appearance keeps the
    /// main colour, a palette byte other than 0xFF keeps its entry untouched, and the eyelashes take the main colour without exception.
    #[test]
    fn the_unset_eyebrow_is_the_main_colour_times_the_entry_of_the_five_cases() {
        let mut d = vec![0u8; crate::cmp::SIZE];
        for (i, v) in [(2usize, 0xA9u8), (3, 0x8F), (4, 0x6C)] {
            d[0x1400 + 4 * i..0x1400 + 4 * i + 4].copy_from_slice(&[v, v, v, 255]);
            d[0x1800 + 4 * i..0x1800 + 4 * i + 4].copy_from_slice(&[v, 0, 0, 255]);
        }
        let cmp = CmpFile::parse(&d).unwrap();
        let sq = |v: u8| (v as f32 / 255.0).powi(2);
        let main = [1.0, 0.5, 0.25];
        // race 4, female, clan 8 (p = 1): faces 1 and 3 take entry 2, the others the main colour
        let m4 = |face: u8, clan: u8, b12: u8| eyebrow_color(&cmp, 0xFF, main, 4, 1, clan, face, b12);
        assert_eq!(m4(1, 8, 0), [sq(0xA9), 0.5 * sq(0xA9), 0.25 * sq(0xA9)]);
        assert_eq!(m4(103, 8, 0)[0], sq(0xA9), "the face is taken modulo 100");
        assert_eq!(m4(2, 8, 0), main);
        // race 4, female, clan 7 (p = 0): faces 1 and 3 with bit 0 of byte 12 clear take entry 3
        assert_eq!(m4(3, 7, 0)[0], sq(0x8F));
        assert_eq!(m4(3, 7, 1), main, "bit 0 of byte 12 set: no factor");
        assert_eq!(m4(2, 7, 0), main);
        // race 1, female: clan 1 (p = 0) entry 4; clan 2 faces 1, 3 entry 2, face 2 entry 4
        let m1 = |face: u8, clan: u8| eyebrow_color(&cmp, 0xFF, main, 1, 1, clan, face, 0)[0];
        assert_eq!((m1(4, 1), m1(1, 2), m1(3, 2), m1(2, 2)), (sq(0x6C), sq(0xA9), sq(0xA9), sq(0x6C)));
        assert_eq!(m1(4, 2), main[0], "race 1, p = 1, face 4: the main colour");
        // males, other races, and a palette byte that is set
        assert_eq!(eyebrow_color(&cmp, 0xFF, main, 1, 0, 1, 1, 0), main);
        assert_eq!(eyebrow_color(&cmp, 0xFF, main, 2, 1, 1, 1, 0), main);
        assert_eq!(eyebrow_color(&cmp, 2, main, 4, 1, 8, 1, 0), [sq(0xA9); 3]);
        assert_eq!(eyelash_color(&cmp, 0xFF, main), main);
        assert_eq!(eyelash_color(&cmp, 3, main), [sq(0x8F), 0.0, 0.0]);
        assert_eq!(brow_factor_entry(4, 1, 8, 1, 0), Some(2));
    }

    /// The pupil size is byte 15 as it is; the limbal ring of an Au Ra is switched on by bits 6 (left) and 5 (right) of byte 12.
    #[test]
    fn the_pupil_size_and_the_limbal_ring_are_read_from_their_bytes() {
        let mut b = bytes();
        b[15] = 11;
        b[12] = 0x40;
        let l = ExtLook::compute(&b, &cmp()).unwrap();
        assert_eq!((l.pupil_size, l.ring), (11, [0.0, 0.0]), "only an Au Ra has a ring");
        b[0] = 6;
        b[4] = 12;
        assert_eq!(ExtLook::compute(&b, &cmp()).unwrap().ring, [1.0, 0.0]);
        b[12] = 0x20;
        assert_eq!(ExtLook::compute(&b, &cmp()).unwrap().ring, [0.0, 1.0]);
    }

    #[test]
    fn au_ra_skin_is_divided_by_its_row() {
        let mut b = bytes();
        b[0] = 6;
        b[4] = 12; // Xaela: (12 - 1) & 1 = 1
        b[1] = 1;
        (b[8], b[36], b[37]) = (255, 255, 255);
        let l = ExtLook::compute(&b, &cmp()).unwrap();
        assert!((l.skin_adjusted[0] - 1.0 / 0.95597).abs() < 1e-6 && (l.skin_adjusted[2] - 1.0 / 0.50289).abs() < 1e-6);
    }

    #[test]
    fn paint_layers_flag_and_mirror() {
        let mut b = bytes();
        (b[24], b[25], b[47]) = (0x80 | 22, 3, 15);
        (b[48], b[49], b[50]) = (5, 3, 8);
        (b[51], b[52], b[53]) = (22, 3, 16);
        let l = ExtLook::compute(&b, &cmp()).unwrap();
        assert_eq!(l.pattern, [22, 5, 22]);
        assert_eq!(l.mirrored, [true, false, false]);
        assert_eq!(l.flag, 1 + 4);
        assert_eq!(l.paint[0], [1.0, 0.0, 0.0, 1.0]);
        assert!((l.paint[1][3] - 8.0 / 15.0).abs() < 1e-6);
        assert_eq!(l.paint[2][3], 0.0);
    }
}
