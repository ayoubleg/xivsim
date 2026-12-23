//! The face settings of the 8.0 customise bytes that the executable turns into shader values: the pupil size, the eye catchlights,
//! the lips (mask scale, opacity, gloss) and what the executable writes into the lip bytes of an old-layout appearance. Every number
//! is read in the benchmark executable (docs/tech/npc-re/customize-8.0-exe.md sections 1, 9.4, 10.1 to 10.3; the constants of the
//! `human.cmp` object are the ones its constructor stores).

/// `p0` of the pupil: the 15 values of the table at `0x1422809C0..` of the executable, by the 5-bit field (bits 18 to 22) of the
/// iris material's additional data word (section 1.1).
pub const PUPIL_P0: [f32; 15] = [
    f32::from_bits(0x3EDA_1CAC),
    f32::from_bits(0x3EDA_1CAC),
    f32::from_bits(0x3E9D_B22D),
    f32::from_bits(0x3F24_9BA6),
    f32::from_bits(0x3EEE_147B),
    f32::from_bits(0x3E79_DB23),
    f32::from_bits(0x3F1A_5E35),
    f32::from_bits(0x3EBE_F9DB),
    f32::from_bits(0x3EC4_1893),
    f32::from_bits(0x3EDA_1CAC),
    f32::from_bits(0x3EDA_1CAC),
    f32::from_bits(0x3EB3_B646),
    f32::from_bits(0x3F0D_D2F2),
    f32::from_bits(0x3EB3_B646),
    f32::from_bits(0x3E79_DB23),
];

/// The index of `p0` an iris material gives: bits 18 to 22 of its additional data word (`>> 0x12 & 0x1F`), kept when under 15, else 0.
pub fn pupil_p0_index(table_flags: u32) -> usize {
    let i = ((table_flags >> 18) & 0x1F) as usize;
    if i < PUPIL_P0.len() {
        i
    } else {
        0
    }
}

/// `(min, max)` of the pupil for a race (byte 0), clan (byte 4) and sex (byte 1): the constants of `FUN_14048E980` (section 1.2).
pub fn pupil_bounds(race: u8, clan: u8, sex: u8) -> (f32, f32) {
    let male = sex == 0;
    let default = (0.118, 0.729);
    match (race, clan) {
        (1, 1) => if male { (0.224, 0.735) } else { (0.296, 0.778) },
        (1, 2) => (0.224, 0.735),
        (3, 5) => if male { (0.335, 0.753) } else { (0.335, 0.798) },
        (3, 6) => (0.009, 0.625),
        (4, 7) => if male { (0.118, 0.707) } else { (0.186, 0.770) },
        (4, 8) => if male { (0.332, 0.818) } else { (0.332, 0.782) },
        (5, _) => if male { (0.149, 0.621) } else { default },
        (6, _) => if male { (0.171, 0.853) } else { (0.296, 0.778) },
        (7, 13) => (0.185, 0.845),
        (7, 14) => if male { (0.139, 0.720) } else { (0.244, 0.720) },
        (8, _) => if male { (0.118, 0.778) } else { (0.212, 0.729) },
        _ => default,
    }
}

/// `EyePupilRate` (`FUN_14046A190`, section 1.3): the size `b` (byte 15) picks `p` between the bounds and `p0` (`p0` itself at 7), and
/// the rate is `ln(p0) / ln(p)` when `0 < p < 1` and `p` differs from `p0`, else 1. The pixel shader raises the radial distance to
/// `IrisParam.z x rate`.
pub fn pupil_rate(p0: f32, min: f32, max: f32, size: u8) -> f32 {
    let b = size as f32;
    let p = if size == 7 {
        p0
    } else if size < 7 {
        min + (b / 7.0) * (p0 - min)
    } else {
        p0 + ((b - 7.0) * 0.125) * (max - p0)
    };
    if p > 0.0 && p < 1.0 && (p - p0).abs() >= 1e-8 {
        p0.ln() / p.ln()
    } else {
        1.0
    }
}

/// `m_EyeHighlightRate` (section 10.2): byte 33 `k` (0 when 16 or more); `k / 7` under 7, then `1 + (k - 7) (T3 - 1) / 8` with `T3` = 5.
pub fn eye_highlight_rate(k: u8) -> f32 {
    const T3: f32 = 5.0;
    let k = if k < 0x10 { k as f32 } else { 0.0 };
    if k < 7.0 {
        k / 7.0
    } else {
        1.0 + (k - 7.0) * (T3 - 1.0) * 0.125
    }
}

/// `m_LipGlossRate` (section 10.3): bits 4 to 6 of byte 34, `g` under 3: `T1 + (1 - T1) g / 3`, else `1 + (g - 3) (T2 - 1) / 4`, with `T1`
/// = 0 and `T2` = 3.
pub fn lip_gloss_rate(byte34: u8) -> f32 {
    const T1: f32 = 0.0;
    const T2: f32 = 3.0;
    let g = ((byte34 >> 4) & 7) as f32;
    if g < 3.0 {
        T1 + (1.0 - T1) * g / 3.0
    } else {
        1.0 + (g - 3.0) * (T2 - 1.0) * 0.25
    }
}

/// The opacity of the lips: the low 4 bits of byte 34 over 15.
pub fn lip_opacity(byte34: u8) -> f32 {
    (byte34 & 0xF) as f32 / 15.0
}

/// `m_LipMaskUvScale` (xy) and `m_LipMaskUvOffset` (zw) (section 10.3): the scale is `(a / E0, b / E4)` and the offset `(0, T / b)`, with
/// `(a, b)` = (512, 1024) for every race but the Au Ra (1024, 1024), `E0` = `E4` = 128 and `T` = 595: `uv' = (uv - offset) x scale`.
pub fn lip_mask_uv(race: u8) -> [f32; 4] {
    const E0: f32 = 128.0;
    const E4: f32 = 128.0;
    const T: f32 = 595.0;
    let (a, b) = if race == 6 { (1024.0, 1024.0) } else { (512.0, 1024.0) };
    [a / E0, b / E4, 0.0, T / b]
}

/// The file number of the lip mask texture (`..._lip<NN>_mask.tex`): byte 35 plus 1.
pub fn lip_mask_number(byte35: u8) -> u32 {
    byte35 as u32 + 1
}

/// The game path of the lip mask of a figure (`FUN_140469F10`, sections 9.3 and 10.3): `chara/human/c<code>/obj/face/f<face>/texture/
/// c<code>f<face>_lip<byte 35 + 1>_mask.tex`. `face_file` is any file of the figure's face set (a path of the face model or of its
/// textures: it gives the race code and the face number the model was found under); the face number is brought back by 100 when it is in
/// 101..=200, unless the tribe is 2 or the figure is a male of tribe 10 with the face 103 (the executable's own exceptions). `None` for a
/// Hrothgar (race 7: the executable loads no mask) or when `face_file` is not a path of a face set.
pub fn lip_mask_file(face_file: &str, race: u8, tribe: u8, gender: u8, outline: u8) -> Option<String> {
    if race == 7 {
        return None;
    }
    let rest = face_file.strip_prefix("chara/human/c")?;
    let code: u32 = rest.get(..4)?.parse().ok()?;
    let rest = rest.get(4..)?.strip_prefix("/obj/face/f")?;
    let face: u32 = rest.get(..4)?.parse().ok()?;
    let face = if (101..=200).contains(&face) && tribe != 2 && !(tribe == 10 && gender == 0 && face == 0x67) { face - 100 } else { face };
    Some(format!("chara/human/c{code:04}/obj/face/f{face:04}/texture/c{code:04}f{face:04}_lip{:02}_mask.tex", lip_mask_number(outline)))
}

/// The lip tables of `FUN_14195FCF0` (section 9.4), indexed by `x & 7`.
const T68: [u8; 8] = [9, 9, 9, 9, 9, 9, 10, 11];
const T60: [u8; 8] = [4, 4, 4, 4, 4, 4, 4, 5];
const T58: [u8; 8] = [7, 7, 7, 7, 7, 7, 8, 9];
const T50: [u8; 8] = [3, 3, 3, 3, 3, 3, 3, 4];
const T48: [u8; 8] = [6, 6, 6, 6, 6, 6, 7, 8];
const T40: [u8; 8] = [3; 8];
const T38: [u8; 8] = [5; 8];
const T30: [u8; 8] = [2; 8];

/// What the executable writes into bytes 20 and 34 of an old-layout appearance (`FUN_14195F960`, section 9.4): when the lipstick flag (bit
/// 7 of byte 19) is set or the race is 7, byte 34 is `(table[l] & 0xF) + 0x30` and byte 20 is `b` (0xFF or 0 in the cases of the note), with
/// `x` the old byte 20, `b = x & 0x7F`, `g = b >> 3`, `l = b & 7` and the table picked by race, sex and `x >= 0x80`; otherwise byte 20 is 0
/// and byte 34 is 0x30.
pub fn legacy_lip(race: u8, sex: u8, byte19: u8, byte20: u8) -> (u8, u8) {
    if byte19 & 0x80 == 0 && race != 7 {
        return (0, 0x30);
    }
    let x = byte20;
    let b = x & 0x7F;
    let (g, l) = (b >> 3, (b & 7) as usize);
    let high = x >= 0x80;
    let table = if sex == 0 {
        match race {
            1 | 2 | 4 | 5 | 8 => if high { &T50 } else { &T58 },
            3 => if high { &T40 } else { &T48 },
            6 => if high { &T30 } else { &T38 },
            _ => if high { &T60 } else { &T68 },
        }
    } else if high {
        &T60
    } else {
        &T68
    };
    let out20 = match g {
        15 => {
            if l == 7 {
                0xFF
            } else {
                0
            }
        }
        12..=14 => 0,
        _ => b,
    };
    (out20, (table[l] & 0xF) + 0x30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_pupil_size_is_the_neutral_rate() {
        for race in 1..=8 {
            for clan in 1..=16 {
                for sex in 0..=1 {
                    let (min, max) = pupil_bounds(race, clan, sex);
                    for i in 0..15 {
                        assert_eq!(pupil_rate(PUPIL_P0[i], min, max, 7), 1.0);
                    }
                }
            }
        }
    }

    /// The values of the note (section 10.1): race 4, sex 1, clan 8: bounds (0.332, 0.782), `p0` of the index 10.
    #[test]
    fn the_pupil_rate_of_a_keeper_of_the_moon_woman_matches_the_note() {
        let (min, max) = pupil_bounds(4, 8, 1);
        assert_eq!((min, max), (0.332, 0.782));
        let p0 = PUPIL_P0[10];
        let rate = |b: u8| pupil_rate(p0, min, max, b);
        for (b, want) in [(0u8, 0.7739f32), (3, 0.8636), (6, 0.9638), (7, 1.0), (8, 1.1318), (10, 1.4694), (14, 2.8025)] {
            assert!((rate(b) - want).abs() < 6e-4, "size {b}: {} vs {want}", rate(b));
        }
    }

    #[test]
    fn the_pupil_table_index_is_the_bit_field_of_the_material() {
        assert_eq!(pupil_p0_index(10 << 18), 10);
        assert_eq!(pupil_p0_index((10 << 18) | 0x3FFF), 10);
        assert_eq!(pupil_p0_index(14 << 18), 14);
        assert_eq!(pupil_p0_index(15 << 18), 0, "an index of 15 or more is 0");
        assert_eq!(pupil_p0_index(0), 0);
    }

    #[test]
    fn the_bounds_follow_the_table_of_the_executable() {
        assert_eq!(pupil_bounds(1, 1, 0), (0.224, 0.735));
        assert_eq!(pupil_bounds(1, 1, 1), (0.296, 0.778));
        assert_eq!(pupil_bounds(2, 3, 1), (0.118, 0.729), "an Elezen takes the default");
        assert_eq!(pupil_bounds(3, 6, 0), (0.009, 0.625));
        assert_eq!(pupil_bounds(7, 14, 1), (0.244, 0.720));
        assert_eq!(pupil_bounds(8, 15, 0), (0.118, 0.778));
    }

    #[test]
    fn the_catchlight_and_gloss_rates_follow_the_note() {
        let h: Vec<f32> = (0..16).map(eye_highlight_rate).collect();
        assert_eq!(h[0], 0.0);
        assert!((h[3] - 3.0 / 7.0).abs() < 1e-6);
        assert_eq!(h[7], 1.0);
        for (k, want) in [(8usize, 1.5f32), (9, 2.0), (10, 2.5), (11, 3.0), (12, 3.5), (13, 4.0), (14, 4.5), (15, 5.0)] {
            assert!((h[k] - want).abs() < 1e-6, "{k}");
        }
        assert_eq!(eye_highlight_rate(200), 0.0, "16 or more is 0");
        let g: Vec<f32> = (0..8).map(|g| lip_gloss_rate(g << 4)).collect();
        for (i, want) in [0.0f32, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.5, 2.0, 2.5, 3.0].into_iter().enumerate() {
            assert!((g[i] - want).abs() < 1e-6, "{i}");
        }
        assert!((lip_opacity(0x7F) - 1.0).abs() < 1e-6);
        assert!((lip_opacity(0x78) - 8.0 / 15.0).abs() < 1e-6);
    }

    #[test]
    fn the_lip_mask_constants_give_the_note_values() {
        assert_eq!(lip_mask_uv(4), [4.0, 8.0, 0.0, 595.0 / 1024.0]);
        assert_eq!(lip_mask_uv(6), [8.0, 8.0, 0.0, 595.0 / 1024.0]);
        assert_eq!(lip_mask_number(0), 1);
        assert_eq!(lip_mask_number(3), 4);
    }

    /// The mask file: byte 35 plus 1; the second clan's faces 101..200 are brought back by 100 (tribe 2 and the male face 103 of tribe 10
    /// excepted); none for a Hrothgar.
    #[test]
    fn the_lip_mask_file_follows_the_executable() {
        let model = |code: u32, face: u32| format!("chara/human/c{code:04}/obj/face/f{face:04}/texture/c{code:04}f{face:04}_fac_d.tex");
        let want = |code: u32, face: u32, lip: u32| format!("chara/human/c{code:04}/obj/face/f{face:04}/texture/c{code:04}f{face:04}_lip{lip:02}_mask.tex");
        assert_eq!(lip_mask_file(&model(1401, 2), 4, 7, 1, 0), Some(want(1401, 2, 1)));
        assert_eq!(lip_mask_file(&model(1401, 102), 4, 8, 1, 3), Some(want(1401, 2, 4)));
        assert_eq!(lip_mask_file(&model(901, 102), 2, 2, 0, 1), Some(want(901, 102, 2)), "tribe 2 keeps its numbers");
        assert_eq!(lip_mask_file(&model(1001, 103), 3, 10, 0, 0), Some(want(1001, 103, 1)), "male tribe 10 face 103");
        assert_eq!(lip_mask_file(&model(1001, 103), 3, 10, 1, 0), Some(want(1001, 3, 1)));
        assert_eq!(lip_mask_file(&model(1301, 1), 7, 13, 0, 0), None);
        assert_eq!(lip_mask_file("chara/human/c0101/obj/hair/h0001/texture/x.tex", 1, 1, 0, 0), None);
    }

    /// The examples of the note (section 9.4): race 4, sex 0, x = 0 -> byte 34 = 0x37; race 1, sex 0, x = 0x95 -> byte 20 = 0x15, byte 34 = 0x33.
    #[test]
    fn the_old_layout_lip_bytes_follow_the_eight_tables() {
        assert_eq!(legacy_lip(4, 0, 0x80, 0x00), (0x00, 0x37));
        assert_eq!(legacy_lip(1, 0, 0x80, 0x95), (0x15, 0x33));
        // no lipstick flag: nothing, except for the Hrothgar
        assert_eq!(legacy_lip(4, 0, 0x00, 0x2B), (0, 0x30));
        assert_eq!(legacy_lip(7, 0, 0x00, 0x00), (0x00, 0x39), "race 7 reads the table without the flag (T68[0] = 9)");
        // the sex picks T68 / T60 whatever the race; the Lalafell and the Au Ra have their own tables for men
        assert_eq!(legacy_lip(4, 1, 0x80, 0x2B).1, 0x39);
        assert_eq!(legacy_lip(4, 1, 0x80, 0xAB).1, 0x34);
        assert_eq!(legacy_lip(3, 0, 0x80, 0x00).1, 0x36);
        assert_eq!(legacy_lip(6, 0, 0x80, 0x80).1, 0x32);
        // g = 15: l = 7 gives 0xFF, else 0; g 12 to 14: 0
        assert_eq!(legacy_lip(1, 0, 0x80, 0x7F).0, 0xFF);
        assert_eq!(legacy_lip(1, 0, 0x80, 0x78).0, 0);
        assert_eq!(legacy_lip(1, 0, 0x80, 0x60).0, 0);
        assert_eq!(legacy_lip(1, 0, 0x80, 0x5F).0, 0x5F);
    }
}
