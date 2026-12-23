//! `pack game-manifest` (the list of the game files a layer uses) and `pack public` (the public form of a pack as folders).

use std::path::{Path, PathBuf};
use std::process::Command;

fn cli(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_xivsim-cli")).args(args).output().expect("run xivsim-cli");
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("xivsim-cli-gm").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn put(p: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn files_under(root: &Path) -> Vec<String> {
    let mut v = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                v.push(e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    v.sort();
    v
}

/// The public form of the real `tea` pack (read only): logic, the two indexes, the manifest and the looks; no game file, no export.
#[test]
fn the_public_form_keeps_the_logic_the_indexes_the_manifest_and_the_looks_only() {
    let tea = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea");
    if !tea.join("pack.toml").is_file() {
        return;
    }
    let out = tmp("public");
    let (c, text) = cli(&["pack", "public", tea.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert_eq!(c, 0, "{text}");
    for layer in ["tea", "common"] {
        let files = files_under(&out.join(layer));
        assert!(files.iter().any(|f| f == "pack.toml") || layer == "common", "{layer}: {files:?}");
        for f in &files {
            if let Some(g) = f.strip_prefix("game/") {
                assert!(matches!(g, "index.toml" | "ui_index.toml" | "manifest.tsv"), "{layer}: {f} is not kept by a public pack");
            }
            if let Some(p) = f.strip_prefix("players/") {
                assert!(p.ends_with(".json") && !p.contains('/'), "{layer}: {f} is a player export");
            }
        }
        assert!(files.iter().any(|f| f == "game/index.toml"), "{layer}: the index is kept");
    }
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn manifest_lists_the_served_game_files_and_check_notices_a_change() {
    let layer = tmp("layer");
    put(&layer.join("game/bg/a.mdl"), b"abc");
    put(&layer.join("game/vfx/b.avfx"), b"");
    // Local SCDs are part of the fallback, pack metadata is excluded.
    put(&layer.join("game/index.toml"), b"[x]");
    put(&layer.join("game/sound/c.scd"), b"zz");
    let l = layer.to_str().unwrap();

    assert_eq!(cli(&["pack", "game-manifest", "--check", l]).0, 1, "no manifest yet");
    let (c, out) = cli(&["pack", "game-manifest", l]);
    assert_eq!(c, 0, "{out}");
    let text = std::fs::read_to_string(layer.join("game/manifest.tsv")).unwrap();
    assert!(text.contains("bg/a.mdl\t3\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n"), "{text}");
    assert!(text.contains("vfx/b.avfx\t0\t"), "{text}");
    assert!(text.contains("sound/c.scd\t2\t"), "{text}");
    assert!(!text.contains("index.toml") && !text.contains("manifest.tsv"), "{text}");
    assert_eq!(cli(&["pack", "game-manifest", "--check", l]).0, 0);
    put(&layer.join("game/bg/a.mdl"), b"abd");
    assert_eq!(cli(&["pack", "game-manifest", "--check", l]).0, 1, "a changed file is noticed");
    // writing again keeps the version already recorded when no game folder is given
    std::fs::write(layer.join("game/manifest.tsv"), format!("version\tV1\n{text}")).unwrap();
    let (c, _) = cli(&["pack", "game-manifest", l]);
    assert_eq!(c, 0);
    assert!(std::fs::read_to_string(layer.join("game/manifest.tsv")).unwrap().contains("version\tV1\n"));
    let _ = std::fs::remove_dir_all(&layer);
}
