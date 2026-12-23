//! `common/graphics/chara_shader_param.spm` of the installed game (docs/tech/npc-re/chara-7x-shaders.md, "Table d'ombrage").
//! Needs `XIVSIM_GAME_DIR`; returns at once without it. Nothing is written.

use std::path::Path;

use xivsim_extract::sqpack::SqPack;
use xivsim_xivformats::spm::{LightingType, ShaderParam};

fn load(path: &str) -> Option<ShaderParam> {
    let root = xivsim_extract::locate::game_dir(Path::new(&std::env::var("XIVSIM_GAME_DIR").ok()?))?;
    let bytes = SqPack::open(&root.join("sqpack")).read(path).ok()?;
    Some(ShaderParam::parse(&bytes).expect("the game's file parses"))
}

#[test]
fn chara_table_rows_used_by_the_players() {
    let Some(p) = load("common/graphics/chara_shader_param.spm") else { return };
    // 32 rows of the CHARA group, 17 filled (0..=16), the others zero
    assert_eq!(p.rows().filter(|(g, _, _)| *g == "CHARA").count(), 32);
    // row 47 of the buffer (iris, written by iris.shpk's G-buffer pass) = CHARA index 15
    let iris = p.row("CHARA", 15).unwrap();
    assert_eq!(iris.lighting_type, LightingType::Half);
    assert_eq!((iris.sub_surface_width, iris.sub_surface_power, iris.back_scatter_power), (0.5, 1.3, 1.0));
    assert_eq!((iris.use_sub_surface_rate, iris.fur_length, iris.sub_surface_profile_id), (0.0, 0.0, 0));
    // skin of the humanoid bodies and faces (material constant 0x59bda0b1 = 1)
    let skin = p.row("CHARA", 1).unwrap();
    assert_eq!((skin.sub_surface_width, skin.sub_surface_power, skin.back_scatter_power), (0.5, 1.0, 1.0));
    // hair (constant 3): the only row whose lighting type is HAIR
    let hair = p.row("CHARA", 3).unwrap();
    assert_eq!(hair.lighting_type, LightingType::Hair);
    assert_eq!(hair.sub_surface_profile_id, 5);
    let long = p.row("CHARA", 4).unwrap();
    assert_eq!((long.lighting_type, long.fur_length, long.back_scatter_power, long.sub_surface_profile_id),
               (LightingType::Default, 3.0, 0.5, 5));
    let tail = p.row("CHARA", 5).unwrap();
    assert_eq!(tail.sub_surface_profile_id, 5);
    assert_eq!((tail.lighting_type, tail.fur_length, tail.back_scatter_power), (LightingType::Default, 0.6, 0.5));
    assert!((hair.hair_specular_primary_shift - 13f32.to_radians()).abs() < 1e-6);
    // default row: nothing
    let d = p.row("CHARA", 0).unwrap();
    assert_eq!((d.sub_surface_width, d.back_scatter_power, d.use_sub_surface_rate), (0.0, 0.0, 0.0));
}

#[test]
fn directional_hair_transmission_kernel() {
    use xivsim_xivformats::tex::{TexFile, TexFormat};
    let Some(game) = std::env::var_os("XIVSIM_GAME_DIR") else { return };
    let Some(root) = xivsim_extract::locate::game_dir(Path::new(&game)) else { return };
    let b = SqPack::open(&root.join("sqpack")).read("common/graphics/texture/-sss_kernel_ssst.tex").unwrap();
    let t = TexFile::parse(&b).unwrap();
    assert_eq!((t.header.format, t.header.width, t.header.height), (TexFormat::R16G16B16A16F, 32, 64));
    // PS 1, column origins 0.875, 0.90625, 0.9375 and row 5 / 64.
    // These are the three scalar RGB weights in hair_transmission, stored as binary16.
    for (x, expected) in [(28, 0x3699), (29, 0x3648), (30, 0x31ff)] {
        for c in 0..3 {
            let at = (5 * 32 + x) * 8 + c * 2;
            assert_eq!(u16::from_le_bytes(t.mips[0].data[at..at + 2].try_into().unwrap()), expected);
        }
    }
}
