//! Collection of the files the assembled players read (`xivsim --collect-assembled-players <packs folder>`, docs/tech/collect.md,
//! docs/tech/chara-import.md section 31). Native, headless: no window, no GPU.
//!
//! The list is not written by hand: every look of `<packs>/common/players/*.json` is assembled and its model, animations and
//! weapons are loaded exactly as the fight does (`chara::load_appearance_in`, `load_monster`, `animate::read_set`) on a game folder
//! that notes each file it reads or finds. Those files are copied, byte for byte, under `<packs>/common/game/<game path>`, and
//! `<packs>/common/game/assembled.toml` records for each look its resolved description (what the web build reads, it has no archives
//! to resolve against) and the files it needs (what the app checks before it trusts the pack, `assembled_party`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use xivsim_xivformats::appearance::Appearance;

use super::assembled_manifest::{Entry, Manifest};
use super::index::{ModelKey, Spec};
use super::{animate, chara};

/// Name of the manifest under `game/`.
pub const MANIFEST: &str = "assembled.toml";

/// What a run did.
#[derive(Default, Debug)]
pub struct Report {
    pub roles: Vec<(String, usize)>,
    pub files: usize,
    pub bytes: u64,
    pub written: usize,
    pub written_bytes: u64,
    pub missing: Vec<String>,
    /// per role: size of the Meddle export folder of the same name the assembled player replaces (0 when there is none)
    pub meddle_bytes: Vec<(String, u64)>,
}

/// Every file of the folder, summed.
pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => dir_size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

/// The files one look needs, by assembling it and loading its model and animations on a recording game folder; with the
/// description of the look (what the app builds its figure from).
pub fn files_of_look(game_dir: &str, look: &Appearance) -> Result<Entry, String> {
    let dir = chara::GameDir::open_recording(game_dir)?;
    let (index, reader, _notes) = chara::load_appearance_in(dir.clone(), look)?;
    let oid = chara::CHARA_OID;
    let table = index.table("npc", &oid.to_string()).ok_or("no character in the index")?;
    let Spec::Monster(spec) = index.human_spec(oid, table)? else { return Err("not a monster spec".into()) };
    let anim = spec.anim.clone();
    let eid = index.eid(&ModelKey::Npc(oid));
    bevy::tasks::block_on(async {
        xivsim_render::model::load::load_monster(reader.as_ref(), spec).await.map(|_| ()).map_err(|e| format!("model: {e}"))?;
        if let Some(a) = anim {
            let (set, _) = animate::read_set(reader.as_ref(), a, eid).await;
            set.map_err(|e| format!("animations: {e}"))?;
        }
        Ok::<(), String>(())
    })?;
    // the looped effects of the worn pieces (docs/tech/chara-import.md section 32) and what they read: their textures (the models
    // of an effect are inside its file). A file the game lacks is a note of the assembler, not a failure.
    for g in index.gear_fx(&ModelKey::Npc(oid)) {
        let Ok(bytes) = dir.read_game(&g.path) else { continue };
        match xivsim_xivformats::avfx::AvfxFile::parse(&bytes) {
            Ok(f) => {
                for t in &f.textures {
                    let _ = dir.read_game(&t.to_ascii_lowercase().replace('\\', "/"));
                }
            }
            Err(e) => eprintln!("{}: {e}", g.path),
        }
    }
    let (files, present) = dir.seen();
    Ok(Entry { index: index.root_text(), files, present })
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Reads `<packs>/common/players/*.json`, finds the files of each look in the game folder and copies them under
/// `<packs>/common/game/`, then writes the manifest.
pub fn run(packs: &str, game_dir: &str) -> Result<Report, String> {
    let common = Path::new(packs).join("common");
    let players = common.join("players");
    let game = common.join("game");
    let mut looks: Vec<(String, PathBuf)> = std::fs::read_dir(&players)
        .map_err(|e| format!("{}: {e}", players.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    looks.sort();
    if looks.is_empty() {
        return Err(format!("{}: no look file (*.json)", players.display()));
    }
    let mut report = Report::default();
    let mut manifest = Manifest::default();
    let mut union: BTreeSet<String> = BTreeSet::new();
    for (folder, path) in &looks {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let look = Appearance::parse(&text).map_err(|e| format!("{folder}: {e}"))?;
        let entry = files_of_look(game_dir, &look).map_err(|e| format!("{folder}: {e}"))?;
        report.roles.push((folder.clone(), entry.files.len()));
        report.meddle_bytes.push((folder.clone(), dir_size(&players.join(folder))));
        union.extend(entry.files.iter().cloned());
        manifest.players.insert(folder.clone(), entry);
    }
    // the paths only found to exist are listed for every look: one that another look reads is read, not merely present
    for e in manifest.players.values_mut() {
        e.present.retain(|p| !union.contains(p));
    }
    let dir = chara::GameDir::open_recording(game_dir)?;
    // the pack holds the files of the installed game, never those of another version: an overlay is refused, not copied
    if dir.has_overlay() {
        return Err("an overlay (XIVSIM_GAME_OVERLAY, chara_8.0 pack) is laid over the game: refusing to copy its files into the pack".into());
    }
    for f in &union {
        let Some(bytes) = dir.read_archive(f) else {
            report.missing.push(f.clone());
            continue;
        };
        report.files += 1;
        report.bytes += bytes.len() as u64;
        if write_if_changed(&game.join(f), &bytes)? {
            report.written += 1;
            report.written_bytes += bytes.len() as u64;
        }
    }
    // only what was copied is promised: a file the archives did not give is left out of the lists
    if !report.missing.is_empty() {
        for e in manifest.players.values_mut() {
            e.files.retain(|f| !report.missing.contains(f));
        }
    }
    write_if_changed(&game.join(MANIFEST), manifest.to_text().as_bytes())?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the real game files (skipped without `XIVSIM_GAME_DIR`, or without a look file in the common pack): the list is the same
    /// twice, holds every kind of file the assembler reads, and a folder that holds only those files resolves the look again.
    #[test]
    fn the_list_comes_from_the_assembler_and_a_pack_of_those_files_resolves_the_look() {
        let (Ok(game), Ok(text)) = (std::env::var("XIVSIM_GAME_DIR"), std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/common/players/mt.json"))) else {
            eprintln!("no game folder or look file: skipped");
            return;
        };
        let look = Appearance::parse(&text).unwrap();
        let a = files_of_look(&game, &look).unwrap();
        assert_eq!(a, files_of_look(&game, &look).unwrap(), "the list does not depend on the run");
        // the look of this role holds a weapon whose `.imc` entry names an effect (`vfx/eff/vw*.avfx`) and its textures
        for ext in [".mdl", ".mtrl", ".tex", ".sklb", ".pap", ".imc", ".cmp", ".atch", ".avfx", ".atex"] {
            assert!(a.files.iter().any(|f| f.ends_with(ext)), "no {ext} in the list");
        }
        assert!(a.files.windows(2).all(|w| w[0] < w[1]), "sorted, each once");
        // a pack with those files and no game folder gives the same description of the look
        let root = std::env::temp_dir().join(format!("xivsim-collect-test-{}", std::process::id()));
        let dir = chara::GameDir::open_recording(&game).unwrap();
        for f in &a.files {
            let p = root.join("game").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, dir.read_archive(f).unwrap()).unwrap();
        }
        let only = chara::GameDir::pack_first(vec![root.to_string_lossy().into_owned()], None, None, a.present.iter().cloned().collect());
        let (index, _, _) = chara::load_appearance_in(only, &look).unwrap();
        assert_eq!(index.root_text(), a.index, "resolved from the pack alone");
        let _ = std::fs::remove_dir_all(root);
    }

    /// An overlay never reaches the collector: the recording folder is the installed game alone, and a folder laid over the
    /// archives is told apart from it (skipped without `XIVSIM_GAME_DIR`).
    #[test]
    fn the_recording_folder_has_no_overlay() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("no game folder: skipped");
            return;
        };
        let over = std::env::temp_dir().join(format!("xivsim-collect-overlay-{}", std::process::id()));
        std::fs::create_dir_all(over.join("chara/xls/charamake")).unwrap();
        std::fs::write(over.join("chara/xls/charamake/human.cmp"), b"another version").unwrap();
        let layered = chara::GameDir::open_layered(&game, Some(&over.to_string_lossy())).unwrap();
        let plain = chara::GameDir::open_recording(&game).unwrap();
        let f = "chara/xls/charamake/human.cmp";
        let (a, b) = (layered.read_archive(f), plain.read_archive(f));
        let _ = std::fs::remove_dir_all(&over);
        assert!(layered.has_overlay() && !plain.has_overlay());
        assert_eq!(a.unwrap(), b"another version");
        assert_ne!(b.unwrap(), b"another version", "the collector reads the game's own file");
    }
}

/// `--collect-assembled-players <packs folder> [--game-dir <folder>]`: the command line mode; `Some(exit code)` when it was asked for.
pub fn cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--collect-assembled-players")?;
    let packs = args.get(i + 1).cloned().unwrap_or_else(|| "packs".into());
    let game = args.iter().position(|a| a == "--game-dir").and_then(|j| args.get(j + 1)).cloned().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok()).filter(|d| !d.trim().is_empty());
    let Some(game) = game else {
        eprintln!("collect-assembled-players: needs the game folder (--game-dir or XIVSIM_GAME_DIR)");
        return Some(2);
    };
    match run(&packs, &game) {
        Ok(r) => {
            println!("assembled players: {} looks, {} files ({} bytes) in packs/common/game, {} written ({} bytes added or changed)", r.roles.len(), r.files, r.bytes, r.written, r.written_bytes);
            for (role, n) in &r.roles {
                println!("  {role}: {n} files");
            }
            let meddle: u64 = r.meddle_bytes.iter().map(|(_, b)| b).sum();
            println!("Meddle exports of the same roles: {meddle} bytes");
            for m in &r.missing {
                println!("  missing in the archives: {m}");
            }
            Some(if r.missing.is_empty() { 0 } else { 3 })
        }
        Err(e) => {
            eprintln!("collect-assembled-players: {e}");
            Some(2)
        }
    }
}
