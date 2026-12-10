//! The readers a shared appearance reaches, on variants of the INSTALLED game's own files (the packs' files are covered by
//! `xivformats/tests/robust.rs`; these are the files of the archives, including the 8.0 ones). Each test returns at once without
//! `XIVSIM_GAME_DIR`; nothing is written, nothing of the files is kept or printed.

use xivsim_xivformats::robust::sweep;
use xivsim_xivformats::GameSource;

use crate::game::actors::chara::GameDir;

fn game() -> Option<std::sync::Arc<GameDir>> {
    let g = std::env::var("XIVSIM_GAME_DIR").ok()?;
    GameDir::open(&g).ok()
}

/// Sweeps one real file; a missing file is skipped.
fn one(dir: &GameDir, ext: &str, path: &str, zone: usize, random: usize) {
    let Ok(bytes) = dir.read(path) else { return };
    let r = sweep(ext, &bytes, 0xA11CE, zone, random);
    let bad: Vec<String> = r.findings.iter().map(|f| format!("  {} -> {}", f.what, f.panic)).collect();
    assert!(bad.is_empty(), "{path}: {} variants, panics:\n{}", r.variants, bad.join("\n"));
    assert!(r.slowest.1 < std::time::Duration::from_secs(5), "{path}: {} took {:?}", r.slowest.0, r.slowest.1);
}

#[test]
fn the_games_own_character_files_survive_hostile_variants() {
    let Some(dir) = game() else { return };
    const BODY: &str = "chara/human/c0101/obj/body/b0001";
    one(&dir, "mdl", &format!("{BODY}/model/c0101b0001_top.mdl"), 1536, 400);
    one(&dir, "mdl", "chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl", 1536, 400);
    one(&dir, "mdl", "chara/equipment/e0001/model/c0101e0001_top.mdl", 1536, 400);
    one(&dir, "mtrl", &format!("{BODY}/material/v0001/mt_c0101b0001_a.mtrl"), 3000, 600);
    one(&dir, "mtrl", "chara/equipment/e0001/material/v0001/mt_c0101e0001_top_a.mtrl", 3000, 600);
    one(&dir, "sklb", "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb", 1024, 400);
    one(&dir, "sklb", "chara/human/c0101/skeleton/face/f0001/skl_c0101f0001.sklb", 1024, 400);
    one(&dir, "pap", "chara/human/c0101/animation/a0001/bt_common/resident/emote.pap", 1024, 300);
    one(&dir, "pap", "chara/human/c0101/animation/a0001/bt_common/resident/idle.pap", 1024, 300);
    one(&dir, "eid", "chara/human/c0101/skeleton/base/b0001/eid_c0101b0001.eid", 1024, 600);
    one(&dir, "imc", "chara/equipment/e0001/e0001.imc", 1024, 600);
    for (ext, p) in [
        ("pbd", xivsim_xivformats::chara_files::HUMAN_PBD),
        ("cmp", xivsim_xivformats::chara_files::HUMAN_CMP),
        ("eqp", xivsim_xivformats::chara_files::HUMAN_EQP),
        ("est", xivsim_xivformats::chara_files::FACE_EST),
        ("est", xivsim_xivformats::chara_files::HAIR_EST),
        ("wtd", xivsim_xivformats::chara_files::ATTACH_TYPES),
        ("wtd", xivsim_xivformats::chara_files::MOTION_TYPES),
        ("stm", xivsim_xivformats::chara_files::DYE_TEMPLATES[0]),
        ("atch", "chara/xls/attachoffset/c0101.atch"),
    ] {
        one(&dir, ext, p, 1024, 300);
    }
    // the textures the body's own material names
    if let Ok(m) = dir.read(&format!("{BODY}/material/v0001/mt_c0101b0001_a.mtrl")).map_err(|_| ()).and_then(|b| xivsim_xivformats::mtrl::MtrlFile::parse(&b).map_err(|_| ())) {
        for t in m.textures.iter().take(3) {
            one(&dir, "tex", &t.path, 128, 300);
        }
    }
}
