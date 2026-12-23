//! Shading-model rows of the game (`g_ShaderTypeParameter`, read from `common/graphics/chara_shader_param.spm`) that the player
//! materials select, and the rules the lit passes derive from them (docs/tech/npc-re/chara-7x-shaders.md, "Table d'ombrage").
//!
//! The values below are the rows of the `CHARA` group as the game's file holds them (`xivsim_xivformats::spm`, checked on the real
//! file by `crates/xivformats/tests/spm.rs`). Only the rows a player material reaches are written out: skin (constant `0x59bda0b1` = 1, 6 or 16),
//! hair (3), fur cards (4 and 5) and the iris (row 47 of the buffer = index 15, fixed in `iris.shpk`'s geometry pass).

use xivsim_xivformats::spm::{LightingType, ShaderTypeRow};

/// Index of the `CHARA` row the iris writes (buffer row 47 = 32 + 15).
pub const IRIS_INDEX: u8 = 15;
/// Index of the `CHARA` row of the skin of the humanoid bodies and faces.
pub const SKIN_INDEX: u8 = 1;
/// Index of the `CHARA` row of the hair.
pub const HAIR_INDEX: u8 = 3;
/// Hair shader on fur cards, e.g. the third Miqo'te tail.
pub const FUR_INDEX: u8 = 5;

/// The `CHARA` row at `index` for the indices above; every other index reads as the default row (index 0: all zero).
pub fn chara_row(index: u8) -> ShaderTypeRow {
    let z = ShaderTypeRow { sheen_aperture: 1.0, ..ShaderTypeRow::default() };
    match index {
        SKIN_INDEX => ShaderTypeRow { sub_surface_width: 0.5, sub_surface_power: 1.0, back_scatter_power: 1.0, ..z },
        // Hrothgar (buffer row 38) has no second specular lobe. Au Ra (48) does.
        4 => ShaderTypeRow { fur_length: 3.0, ..chara_row(FUR_INDEX) },
        FUR_INDEX => ShaderTypeRow {
            lighting_type: LightingType::Default,
            fur_length: 0.6,
            back_scatter_power: 0.5,
            ..chara_row(HAIR_INDEX)
        },
        6 => ShaderTypeRow { sub_surface_profile_id: 5, fur_length: 1.5, back_scatter_power: 0.5, ..z },
        16 => ShaderTypeRow { sub_surface_profile_id: 6, sub_surface_width: 0.25, sub_surface_power: 0.6, back_scatter_power: 0.5, ..z },
        HAIR_INDEX => ShaderTypeRow {
            lighting_type: LightingType::Hair,
            sub_surface_profile_id: 5,
            back_scatter_power: 1.0,
            hair_scatter_color_shift: 0.8,
            hair_specular_primary_shift: 13f32.to_radians(),
            hair_specular_back_scatter_shift: 14f32.to_radians(),
            hair_specular_secondary_shift: 15f32.to_radians(),
            hair_back_scatter_roughness_offset_rate: 0.7,
            hair_secondary_roughness_offset_rate: 0.3,
            ..z
        },
        // facial hair (`etc_a`, constant 2): plain lighting type, back scatter 1
        2 => ShaderTypeRow { sub_surface_profile_id: 5, back_scatter_power: 1.0, ..z },
        IRIS_INDEX => ShaderTypeRow {
            lighting_type: LightingType::Half,
            sub_surface_width: 0.5,
            sub_surface_power: 1.3,
            back_scatter_power: 1.0,
            ..z
        },
        _ => z,
    }
}

/// Metalness the iris lit pass uses (`iris.shpk` PS 8, lines 490 to 515): 0 when the row has back scatter or fur, or a sub-surface
/// rate; otherwise `g_IrisThickness`.
pub fn iris_metal(row: &ShaderTypeRow, thickness: f32) -> f32 {
    if row.fur_length > 0.0 || row.back_scatter_power > 0.0 || row.use_sub_surface_rate > 0.0 {
        0.0
    } else {
        thickness.clamp(0.0, 1.0)
    }
}

/// Factor on the camera light's specular term (`movc r0.w, r8.w, 0, r0.w`, PS 8 line 758): 0 for the `HALF` lighting type.
pub fn camera_specular_scale(row: &ShaderTypeRow) -> f32 {
    if row.lighting_type == LightingType::Half {
        0.0
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_iris_row_has_no_metal_and_no_camera_specular() {
        let r = chara_row(IRIS_INDEX);
        assert_eq!(iris_metal(&r, 0.5), 0.0);
        assert_eq!(iris_metal(&r, 1.0), 0.0);
        assert_eq!(camera_specular_scale(&r), 0.0);
    }

    #[test]
    fn a_plain_row_keeps_the_thickness_as_metal() {
        let r = chara_row(0);
        assert_eq!(iris_metal(&r, 0.5), 0.5);
        assert_eq!(camera_specular_scale(&r), 1.0);
        let u = ShaderTypeRow { use_sub_surface_rate: 1.0, ..r };
        assert_eq!(iris_metal(&u, 0.5), 0.0);
    }

    #[test]
    fn skin_and_hair_rows_follow_the_table() {
        let s = chara_row(SKIN_INDEX);
        assert_eq!((s.sub_surface_width, s.back_scatter_power, s.lighting_type), (0.5, 1.0, LightingType::Default));
        assert_eq!((chara_row(6).sub_surface_width, chara_row(6).fur_length), (0.0, 1.5));
        assert_eq!((chara_row(16).sub_surface_width, chara_row(16).sub_surface_profile_id), (0.25, 6));
        assert_eq!(chara_row(HAIR_INDEX).lighting_type, LightingType::Hair);
        assert_eq!((chara_row(4).fur_length, chara_row(4).back_scatter_power), (3.0, 0.5));
        let tail = chara_row(FUR_INDEX);
        assert_eq!(tail.sub_surface_profile_id, 5);
        assert_eq!((tail.lighting_type, tail.fur_length, tail.back_scatter_power), (LightingType::Default, 0.6, 0.5));
    }
}
