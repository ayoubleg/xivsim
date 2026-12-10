//! The face-paint alpha of the players' blobs against the game's `human.cmp` palette (docs/tech/npc-re/chara-7x-shaders.md,
//! "Peinture de visage"). Needs `XIVSIM_GAME_DIR` and the players' blobs under `packs/common/players` (git-ignored); each test returns
//! at once without them. Nothing is written.

use std::path::Path;

use xivsim_extract::sqpack::SqPack;
use xivsim_xivformats::cmp::{CmpFile, Shared};

/// Where the exports and look files are: `XIVSIM_REF_DIR/players` when set (set without the folder: nothing to check), else the
/// old place `packs/common/players` of a checkout that still has it.
fn players_root() -> std::path::PathBuf {
    match std::env::var_os("XIVSIM_REF_DIR") {
        Some(r) => std::path::PathBuf::from(r).join("players"),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/players"),
    }
}

fn blob_decal(role: &str) -> Option<[f32; 4]> {
    let dir = players_root().join(role);
    let f = std::fs::read_dir(&dir).ok()?.flatten().find(|e| e.file_name().to_string_lossy().ends_with("_blob.json"))?;
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
    let d = &j["CustomizeParameter"]["DecalColor"];
    Some([d["X"].as_f64()? as f32, d["Y"].as_f64()? as f32, d["Z"].as_f64()? as f32, d["W"].as_f64()? as f32])
}

fn appearance_paint(role: &str) -> Option<u8> {
    let f = players_root().join(format!("{role}.json"));
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(f).ok()?).ok()?;
    Some(j["customize"]["FacePaintColor"].as_u64()? as u8)
}

/// In the 7.x players' blobs the alpha the shader receives (`DecalColor.w`) is the palette entry's own alpha byte, whatever the
/// opacity byte (47): MT's paint colour 129 has alpha 46 / 255 = 0.18, not 0.
#[test]
fn decal_alpha_is_the_palette_alpha() {
    let Ok(dir) = std::env::var("XIVSIM_GAME_DIR") else { return };
    let Some(root) = xivsim_extract::locate::game_dir(Path::new(&dir)) else { return };
    let Ok(bytes) = SqPack::open(&root.join("sqpack")).read("chara/xls/charamake/human.cmp") else { return };
    let cmp = CmpFile::parse(&bytes).unwrap();
    let mut checked = 0;
    for role in ["mt", "ot", "h1", "h2", "m1", "m2", "r1", "r2"] {
        let (Some(blob), Some(color)) = (blob_decal(role), appearance_paint(role)) else { continue };
        let pal = cmp.shared(Shared::FacePaint, color).0;
        assert!((pal[3] as f32 / 255.0 - blob[3]).abs() < 1.5 / 255.0, "{role}: palette alpha {} vs blob {}", pal[3], blob[3]);
        checked += 1;
    }
    eprintln!("checked {checked} roles");
}
