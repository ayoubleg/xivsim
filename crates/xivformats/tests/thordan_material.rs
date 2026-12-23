//! Report (not a check): what the materials of Thordan (`d1053` `e0001`, variants 1 and 2) hold: shader package, keys, constants, textures,
//! samplers and the colour table's diffuse / emissive / specular rows (docs/tech/animation.md 2.1 bis, "Thordan"). Run, with the pack's game
//! files present: `cargo test --target-dir target-t5 -p xivsim-xivformats --test thordan_material -- --ignored --nocapture`.

use std::path::PathBuf;
use xivsim_xivformats::mtrl::MtrlFile;
use xivsim_xivformats::{DirSource, GameSource};

#[test]
#[ignore = "needs the pack's game files"]
fn thordan_materials() {
    let game = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    if !game.exists() {
        return;
    }
    let src = DirSource::new(&game);
    for v in ["v0001", "v0002"] {
        for part in ["top_a", "top_b"] {
            let path = format!("chara/demihuman/d1053/obj/equipment/e0001/material/{v}/mt_d1053e0001_{part}.mtrl");
            if !src.exists(&path) {
                println!("{path}: absent");
                continue;
            }
            let m = MtrlFile::read(&src, &path).unwrap();
            println!("== {path}");
            println!("shader {} flags {:#x} version {:#x}", m.shader_package_name, m.shader_flags, m.version);
            println!("keys {:?}", m.shader_keys.iter().map(|k| format!("{:#x}={:#x}", k.key, k.value)).collect::<Vec<_>>());
            println!("constants {:?}", m.constants.iter().map(|c| format!("{:#x}@{}+{}", c.id, c.byte_offset, c.byte_size)).collect::<Vec<_>>());
            println!("textures {:?}", m.textures.iter().map(|t| format!("{} ({:#x})", t.path, t.flags)).collect::<Vec<_>>());
            println!("uv sets {:?} color sets {:?}", m.uv_sets.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), m.color_sets.iter().map(|a| a.name.clone()).collect::<Vec<_>>());
            println!("samplers {:?}", m.samplers.iter().map(|s| format!("{:#x}->tex{}", s.id, s.texture_index)).collect::<Vec<_>>());
            if let Some(ct) = &m.color_table {
                let (rows, _) = ct.shape().unwrap_or((0, 0));
                for r in 0..rows.min(4) {
                    let g = |i| ct.get(r, i).unwrap_or(f32::NAN);
                    println!("row {r}: diffuse {:.3} {:.3} {:.3} specular {:.3} {:.3} {:.3} emissive {:.3} {:.3} {:.3}", g(0), g(1), g(2), g(4), g(5), g(6), g(8), g(9), g(10));
                }
            }
        }
    }
}
