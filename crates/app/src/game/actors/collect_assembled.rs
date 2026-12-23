//! Collection of the files the assembled players read (`xivsim --collect-assembled-players <packs folder>`, docs/tech/collect.md,
//! docs/tech/chara-import.md section 31). Native, headless: no window, no GPU.
//!
//! Each look in `<packs>/common/players/` (or the selected fight's `players/`) is assembled and its model, animations and
//! weapons are loaded exactly as the fight does (`chara::load_appearance_in`, `load_monster`, `animate::read_set`) on a game folder
//! that notes each file it reads or finds. Files are copied under the selected layer's `game/` when needed, and
//! `game/assembled.toml` records for each look its resolved description (what the web build reads, it has no archives
//! to resolve against) and the files it needs (what the app checks before it trusts the pack, `assembled_party`).

use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use xivsim_pack::schema::{PackManifest, PartyToml};
use xivsim_sim_core::Slot;
use xivsim_xivformats::appearance::Appearance;
use xivsim_xivformats::items::WeaponJobs;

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
    /// models of `game/weapon_jobs.toml`
    pub weapon_jobs: usize,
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
    let layer = Path::new(packs).join("common");
    let players = layer.join("players");
    let mut looks: Vec<_> = std::fs::read_dir(&players)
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
    collect(&layer, game_dir, &looks, None)
}

fn is_pack_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

// Operate only inside the selected layer, including when a Windows junction or a symlink points at a different layer.
fn layer_path(layer: &Path, relative: &str) -> Result<PathBuf, String> {
    let mut path = layer.to_path_buf();
    for part in relative.split('/') {
        if part.is_empty() || part.ends_with(['.', ' ']) || part.contains(['\\', ':']) {
            return Err(format!("invalid layer path: {relative:?}"));
        }
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(_) if std::fs::canonicalize(&path).is_ok_and(|resolved| resolved == path) => {}
            Ok(_) => return Err(format!("{}: redirected layer path", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Ok(path)
}

fn party_toml(layer: &Path) -> Result<PartyToml, String> {
    let path = layer_path(layer, "party.toml")?;
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PartyToml::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn run_fight(packs: &str, game_dir: &str, id: &str) -> Result<Report, String> {
    if !is_pack_id(id) || id == "common" {
        return Err(format!("invalid fight pack ID: {id:?}"));
    }
    let root = std::fs::canonicalize(packs).map_err(|e| format!("{packs}: {e}"))?;
    let layer = layer_path(&root, id)?;
    let pack_path = layer_path(&layer, "pack.toml")?;
    let text = std::fs::read_to_string(&pack_path).map_err(|e| format!("{}: {e}", pack_path.display()))?;
    let pack: PackManifest = toml::from_str(&text).map_err(|e| format!("{}: {e}", pack_path.display()))?;
    if pack.pack.id != id {
        return Err(format!("{}: expected pack ID {id:?}", pack_path.display()));
    }
    let base = match pack.pack.base.as_deref() {
        Some(base) if is_pack_id(base) && base != id => Some(layer_path(&root, base)?),
        Some(base) => return Err(format!("invalid base pack ID: {base:?}")),
        None => None,
    };
    let base_party = base.as_deref().map(party_toml).transpose()?.unwrap_or_default();
    let party = party_toml(&layer)?;
    let mut looks = Vec::new();
    for slot in Slot::ALL {
        let role = slot.key();
        let folder = party.role.get(role).and_then(|r| r.player.as_ref())
            .or_else(|| base_party.role.get(role).and_then(|r| r.player.as_ref()))
            .ok_or_else(|| format!("{id}: no player folder configured for {role}"))?;
        if folder.is_empty() || folder.ends_with(['.', ' ']) || folder.contains(['/', '\\', ':']) {
            return Err(format!("{id}: invalid player folder for {role}: {folder:?}"));
        }
        let path = layer_path(&layer, &format!("players/{folder}.json"))?;
        if !path.is_file() {
            return Err(format!("{role}: missing look file {}", path.display()));
        }
        looks.push((folder.clone(), path));
    }
    collect(&layer, game_dir, &looks, Some(base.as_deref()))
}

// Replace a changed fight file by rename so any existing hard link to a base file remains untouched.
fn write_fight_file(layer: &Path, base: Option<&Path>, relative: &str, bytes: &[u8]) -> Result<bool, String> {
    let path = layer_path(layer, relative)?;
    match std::fs::read(&path) {
        Ok(old) if old == bytes => return Ok(false),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let shared = base.and_then(|base| layer_path(base, relative).ok()).and_then(|path| std::fs::read(path).ok());
            if shared.is_some_and(|old| old == bytes) {
                return Ok(false);
            }
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let parent = path.parent().expect("file in pack layer");
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let tmp = path.with_extension(format!("collect-{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let written = file.write_all(bytes);
    drop(file);
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, &path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(true)
}

fn collect(layer: &Path, game_dir: &str, looks: &[(String, PathBuf)], fight_base: Option<Option<&Path>>) -> Result<Report, String> {
    let players = layer.join("players");
    let write = |relative: &str, bytes: &[u8], share: bool| match fight_base {
        Some(base) => write_fight_file(layer, base.filter(|_| share), relative, bytes),
        None => write_if_changed(&layer.join(relative), bytes),
    };
    let mut report = Report::default();
    let mut manifest = Manifest::default();
    let mut union: BTreeSet<String> = BTreeSet::new();
    for (folder, path) in looks {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let look = Appearance::parse(&text).map_err(|e| format!("{folder}: {e}"))?;
        let entry = files_of_look(game_dir, &look).map_err(|e| format!("{folder}: {e}"))?;
        report.roles.push((folder.clone(), entry.files.len()));
        let meddle = match fight_base {
            Some(_) => layer_path(layer, &format!("players/{folder}"))?,
            None => players.join(folder),
        };
        report.meddle_bytes.push((folder.clone(), dir_size(&meddle)));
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
        if write(&format!("game/{f}"), &bytes, true)? {
            report.written += 1;
            report.written_bytes += bytes.len() as u64;
        }
    }
    // only what was copied is promised: a file the archives did not give is left out of the lists
    if !report.missing.is_empty() {
        if fight_base.is_some() {
            return Ok(report);
        }
        for e in manifest.players.values_mut() {
            e.files.retain(|f| !report.missing.contains(f));
        }
    }
    let manifest_path = format!("game/{MANIFEST}");
    if fight_base.is_none() {
        write(&manifest_path, manifest.to_text().as_bytes(), false)?;
    }
    // the job of every weapon model, for the readers that cannot open the item table (the page, a machine without the game)
    let jobs = super::seat_jobs::weapon_jobs_of_game(game_dir)?;
    report.weapon_jobs = jobs.len();
    write(WeaponJobs::PATH, jobs.to_text().as_bytes(), true)?;
    if fight_base.is_some() {
        write(&manifest_path, manifest.to_text().as_bytes(), false)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emission_pap_follows_the_imc_variant_even_when_another_pap_exists() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        for (seat, set, animated) in [("m2", "w0342", true), ("h2", "w2701", false)] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../packs/common/players/{seat}.json"));
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            let look = Appearance::parse(&text).unwrap();
            let entry = files_of_look(&game, &look).unwrap();
            let path = format!("chara/weapon/{set}/animation/s0001/body/material.pap");
            assert_eq!(entry.files.contains(&path), animated, "{seat}: {path}");
            assert_eq!(entry.index.contains("material_animation = 1"), animated, "{seat}");
        }
    }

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

/// `--collect-assembled-players <packs folder> [--game-dir <folder>] [--fight <pack id>]`.
pub fn cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--collect-assembled-players")?;
    let packs = args.get(i + 1).filter(|a| !a.starts_with("--")).map_or("packs", String::as_str);
    let mut selectors = args.iter().enumerate().filter(|(_, a)| matches!(a.as_str(), "--fight" | "--players-pack"));
    let fight = if let Some((i, flag)) = selectors.next() {
        if selectors.next().is_some() {
            eprintln!("collect-assembled-players: specify one of --fight or --players-pack once");
            return Some(2);
        }
        let Some(id) = args.get(i + 1).filter(|a| !a.starts_with("--")) else {
            eprintln!("collect-assembled-players: {flag} needs a pack ID");
            return Some(2);
        };
        Some(id.as_str())
    } else {
        None
    };
    let game = args.iter().position(|a| a == "--game-dir").and_then(|j| args.get(j + 1)).cloned().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok()).filter(|d| !d.trim().is_empty());
    let Some(game) = game else {
        eprintln!("collect-assembled-players: needs the game folder (--game-dir or XIVSIM_GAME_DIR)");
        return Some(2);
    };
    let result = match fight {
        Some(id) => run_fight(packs, &game, id),
        None => run(packs, &game),
    };
    match result {
        Ok(r) => {
            let layer = fight.unwrap_or("common");
            println!("assembled players: {layer}, {} looks, {} files ({} bytes), {} written ({} bytes added or changed)", r.roles.len(), r.files, r.bytes, r.written, r.written_bytes);
            for (role, n) in &r.roles {
                println!("  {role}: {n} files");
            }
            let meddle: u64 = r.meddle_bytes.iter().map(|(_, b)| b).sum();
            println!("Meddle exports of the same roles: {meddle} bytes");
            if fight.is_none() || r.missing.is_empty() {
                println!("game/weapon_jobs.toml: {} weapon models", r.weapon_jobs);
            }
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
