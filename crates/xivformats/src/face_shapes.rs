//! The shape keys (`shp_*`) of the face model an appearance turns on (docs/tech/chara-import.md section 11.8, docs/tech/npc-re/customize-face-shapes.md).
//!
//! The client starts a face with no shape active, then each appearance byte activates ONE literally named shape: eyebrows 1..5 ->
//! `shp_brw_a..e`, eye shape (bits 0 to 6) 1..5 -> `shp_eye_a..e`, small iris (bit 7 of the same byte) -> `shp_irs_a`, nose 1..5 ->
//! `shp_nse_a..e`, jaw 1..3 -> `shp_chk_a..c`, mouth (bits 0 to 6; bit 7 is the lipstick) 1..3 -> `shp_mth_a..c`, and for the Elezen and the
//! Lalafell the ear shape (`TailEarsType`) 2..4 -> `shp_etc_a..c` (1 is the ear as the model has it). Value 0 activates nothing. The bytes
//! are those of `BNpcCustomize` / the character memory (the game's `+0xa2e`, `+0xa30`..`+0xa33` and `+0xa36` are customise bytes 14, 16 to 19
//! and 22 of an object whose customise array starts at `+0xa20`); the names are all present in the face models of the races that use them
//! (test `face_shapes`, which reads the game files).

/// The `shp_*` names of the face for these appearance bytes, in the order the client sets them (no shape for a value outside the
/// range the client reads). `race` is the game's race number (1 Hyur, 2 Elezen, 3 Lalafell ...); `eyes` and `mouth` are the whole bytes.
pub fn names(race: u8, eyebrows: u8, eyes: u8, nose: u8, jaw: u8, mouth: u8, ears: u8) -> Vec<String> {
    let mut out = Vec::new();
    let mut lettered = |prefix: &str, value: u8, max: u8, first: u8| {
        if value >= first && value <= max {
            out.push(format!("shp_{prefix}_{}", (b'a' + (value - first)) as char));
        }
    };
    lettered("brw", eyebrows, 5, 1);
    lettered("eye", eyes & 0x7F, 5, 1);
    lettered("nse", nose, 5, 1);
    lettered("chk", jaw, 3, 1);
    lettered("mth", mouth & 0x7F, 3, 1);
    if race == 2 || race == 3 {
        lettered("etc", ears, 4, 2);
    }
    if eyes & 0x80 != 0 {
        out.push("shp_irs_a".into());
    }
    out
}

/// [`names`] from the `BNpcCustomize` columns (Lumina names: `Race`, `Eyebrows`, `EyeShape`, `Nose`, `Jaw`, `Mouth`, `ExtraFeature1`); a
/// missing column reads 0.
pub fn from_columns(col: impl Fn(&str) -> Option<i64>) -> Vec<String> {
    let b = |k: &str| col(k).unwrap_or(0).clamp(0, 255) as u8;
    names(b("Race"), b("Eyebrows"), b("EyeShape"), b("Nose"), b("Jaw"), b("Mouth"), b("ExtraFeature1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_activates_nothing_and_a_value_is_a_letter() {
        assert!(names(1, 0, 0, 0, 0, 0, 0).is_empty());
        assert_eq!(names(1, 3, 2, 0, 3, 0x82, 0), ["shp_brw_c", "shp_eye_b", "shp_chk_c", "shp_mth_b"]);
        // a value past the client's chain activates nothing
        assert!(names(1, 6, 6, 6, 4, 4, 0).is_empty());
    }

    #[test]
    fn the_small_iris_is_bit_7_of_the_eye_byte_and_the_lipstick_bit_is_not_a_shape() {
        assert_eq!(names(1, 0, 0x80, 0, 0, 0, 0), ["shp_irs_a"]);
        assert_eq!(names(1, 0, 0x83, 0, 0, 0x80, 0), ["shp_eye_c", "shp_irs_a"]);
    }

    #[test]
    fn the_ear_shape_is_read_for_the_elezen_and_the_lalafell_only() {
        assert_eq!(names(2, 0, 0, 0, 0, 0, 4), ["shp_etc_c"]);
        assert_eq!(names(3, 0, 0, 0, 0, 0, 2), ["shp_etc_a"]);
        assert!(names(2, 0, 0, 0, 0, 0, 1).is_empty(), "1 is the ear as modelled");
        for race in [1, 4, 5, 6, 7, 8] {
            assert!(names(race, 0, 0, 0, 0, 0, 4).is_empty(), "race {race}");
        }
    }

    #[test]
    fn the_columns_are_read_by_their_sheet_names() {
        let cols = [("Race", 2), ("Eyebrows", 1), ("EyeShape", 0x85), ("Nose", 2), ("Jaw", 1), ("Mouth", 3), ("ExtraFeature1", 3)];
        let got = from_columns(|k| cols.iter().find(|c| c.0 == k).map(|c| c.1));
        assert_eq!(got, ["shp_brw_a", "shp_eye_e", "shp_nse_b", "shp_chk_a", "shp_mth_c", "shp_etc_b", "shp_irs_a"]);
    }
}
