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
        let by_palette = |p: Shared, i: u8| if i == 0xFF { main } else { pal(p, i) };
        let pattern = [b[24] & 0x7F, b[48] & 0x7F, b[51] & 0x7F];
        let flag = pattern.iter().enumerate().map(|(k, p)| ((*p == 22) as u32) << k).sum();
        Some(ExtLook {
            skin,
            skin_adjusted,
            lip: [lip[0], lip[1], lip[2], (b[34] & 0xF) as f32 / 15.0],
            main,
            mesh: rgb(b, 11, 29, 30),
            left_eye: rgb(b, 40, 41, 42),
            right_eye: rgb(b, 9, 38, 39),
            option: pal(Shared::FacialFeatures, b[13]),
            brow: by_palette(Shared::Eyebrows, b[32]),
            lash: by_palette(Shared::Eyelashes, b[31]),
            paint: [layer(b[25], b[47]), layer(b[49], b[50]), layer(b[52], b[53])],
            pattern,
            mirrored: [b[24] & 0x80 != 0, b[48] & 0x80 != 0, b[51] & 0x80 != 0],
            flag,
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
