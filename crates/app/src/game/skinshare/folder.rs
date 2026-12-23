//! The converted skins of this installation (native): choosing one, checking it, keeping it in the library (docs/tech/skin-share.md
//! section 15). A converted skin is the output folder of `tools/skinfit`; here it becomes an entry of the library of appearances like any
//! other (named, renamed, deleted, made the active one), its files copied under `skins/<id>` next to the library.
//!
//! The library entry is an ordinary appearance record (the default Hyur) that carries one extra top-level key, [`MARK`]: older programs keep
//! unknown keys as they are and show the default look. Everything the engine will ever read of a skin passes [`check_folder`] first: the
//! same profile the other players apply to what they receive (`skinshare::skinprofile`), the load caps (`skinshare::skinload`), and the
//! reduction of the index snippet to known keys.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use xivsim_skinshare::guard::{check_announced, Verdict};
use xivsim_skinshare::skinload::{check_load, skin_player_table, LoadLimits, LoadReport};
use xivsim_skinshare::skinprofile::{check_skin_file, valid_skin_path, SkinContext};
use xivsim_skinshare::{announce_allowed, FileSource, Hash, Limits, Manifest, ManifestFile, MANIFEST_VERSION};
use xivsim_xivformats::appearance::Appearance;

use crate::game::actors::appearance_store;
use crate::game::actors::converted::known_class;

/// The key of the library entry's top level that says the appearance is a converted skin: `{"folder": "<16 hex digits>"}`.
pub const MARK: &str = "XivsimSkin";

/// A folder of a converted skin, read relative to its root (nothing outside it).
#[derive(Debug)]
pub struct SkinFolder(pub PathBuf);

impl FileSource for SkinFolder {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        if !valid_skin_path(path) {
            return None;
        }
        std::fs::read(self.0.join(path)).ok()
    }
}

fn walk_pngs(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 6 {
        return;
    }
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_pngs(root, &p, depth + 1, out);
        } else if p.extension().is_some_and(|x| x == "png") {
            if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// The files of a skin output folder that belong to the skin: the glb, the manifest `*_blob.json` and the index snippet at the top, the
/// PNG textures under `cache/`. (The review images and `report.json` of the tool are not part of it.)
pub fn skin_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if e.path().is_file() && (name.ends_with(".glb") || name.ends_with("_blob.json") || name == "index-snippet.toml") {
            out.push(name);
        }
    }
    walk_pngs(root, &root.join("cache"), 0, &mut out);
    out.retain(|p| valid_skin_path(p));
    out.sort();
    out
}

/// A skin that passed every check.
#[derive(Debug)]
pub struct Checked {
    pub manifest: Manifest,
    pub src: Arc<SkinFolder>,
    /// the player table of its snippet, reduced to what the engine reads
    pub table: toml::Table,
    pub load: LoadReport,
    /// `Ok` = its author allows sharing; `Err` = why it stays on this machine
    pub sharing: Result<(), &'static str>,
}

/// Everything the others would check, run on the local folder: profile of every file, caps of the load, the snippet.
pub fn check_folder(root: &Path) -> Result<Checked, String> {
    let paths = skin_files(root);
    let src = SkinFolder(root.to_path_buf());
    let mut bytes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut files = Vec::new();
    for p in paths {
        let b = src.read(&p).ok_or_else(|| format!("{p}: not readable"))?;
        let size = u32::try_from(b.len()).map_err(|_| format!("{p}: too big"))?;
        files.push(ManifestFile { sha256: Hash::of(&b), size, path: p.clone() });
        bytes.insert(p, b);
    }
    let manifest = Manifest { version: MANIFEST_VERSION, description: String::new(), files };
    if manifest.files.is_empty() {
        return Err("no skin in this folder (a .glb, its _blob.json, index-snippet.toml and cache/*.png)".into());
    }
    manifest.validate(&Limits::default()).map_err(|e| format!("not a skin: {e}"))?;
    if let Verdict::Violation(v) = check_announced(&manifest) {
        return Err(format!("not a skin ({:?}: {})", v.reason, v.detail));
    }
    let ctx = SkinContext::from_manifest(&manifest);
    for f in &manifest.files {
        match check_skin_file(&f.path, f.size, &f.sha256, &bytes[&f.path], &ctx) {
            Verdict::Ok => {}
            Verdict::Violation(v) => return Err(format!("{}: refused ({:?}: {})", f.path, v.reason, v.detail)),
            Verdict::Transport => return Err(format!("{}: incomplete", f.path)),
        }
    }
    let load = check_load(&manifest, &|p| bytes.get(p).cloned(), &LoadLimits::default()).map_err(|v| v.detail)?;
    let table = skin_player_table(&manifest, &|p| bytes.get(p).cloned())?;
    let sharing = announce_allowed(&manifest, &src);
    Ok(Checked { manifest, src: Arc::new(src), table, load, sharing })
}

// ---- the library --------------------------------------------------------------------------------------------------------------

/// `<config folder>/xivsim/skins`: next to the library of appearances.
pub fn skins_dir() -> PathBuf {
    appearance_store::default_dir().parent().map(Path::to_path_buf).unwrap_or_default().join("skins")
}

fn valid_folder_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The folder of the skin an appearance stands for (`None` for an ordinary appearance).
pub fn skin_dir_of(a: &Appearance) -> Option<PathBuf> {
    let id = a.unknown.get(MARK)?.get("folder")?.as_str().filter(|s| valid_folder_id(s))?;
    Some(skins_dir().join(id))
}

/// The class (a ClassJob abbreviation) a skin's folder declares: the `job` of its index snippet (`None` without a snippet or a known job).
/// The default class of a converted skin; the player's own choice (`class_of`) goes over it.
pub fn snippet_class(dir: &Path) -> Option<String> {
    let bytes = std::fs::read(dir.join("index-snippet.toml")).ok()?;
    let table = xivsim_skinshare::skinload::player_table_of(&bytes).ok()?;
    known_class(table.get("job").and_then(|v| v.as_str()))
}

/// The class of a converted skin as the player set it (`job` of the library entry, the field a pack also uses to force the job of a
/// look: an older program keeps it as an unknown key), else the `default` of the skin's own snippet.
pub fn class_of(a: &Appearance, default: Option<&str>) -> Option<String> {
    known_class(a.job_override()).or_else(|| known_class(default))
}

/// Sets (or, with `None`, clears) the player's own class on a converted skin's entry.
pub fn set_class(a: &mut Appearance, job: Option<&str>) {
    match known_class(job) {
        Some(j) => {
            a.unknown.insert("job".to_string(), Value::String(j));
        }
        None => {
            a.unknown.remove("job");
        }
    }
}

/// A converted skin's entry is not an appearance to edit: everything but its class, name and existence is fixed by its files.
pub fn is_locked(a: &Appearance) -> bool {
    a.unknown.get(MARK).is_some()
}

/// The class the active entry of the library gives its converted skin, when the player chose one (not with `--appearance-skin`, which
/// plays a folder in place without any entry).
pub fn chosen_class() -> Option<String> {
    if crate::game::args::raw_args().iter().any(|a| a == "--appearance-skin") {
        return None;
    }
    let lib = appearance_store::open_default().ok()?;
    lib.active().and_then(|a| known_class(a.job_override()))
}

/// Imports a skin output folder into the library: checked, copied under `skins/<id>`, entered under `name` (the glb's name by default,
/// made unique). Returns the id of the new appearance. Nothing is kept when a check fails.
pub fn import(src: &Path, name: Option<&str>) -> Result<String, String> {
    let checked = check_folder(src)?;
    let folder = checked.manifest.id().hex()[..16].to_string();
    let dest = skins_dir().join(&folder);
    if !dest.is_dir() {
        let tmp = skins_dir().join(format!("{folder}.tmp"));
        let _ = std::fs::remove_dir_all(&tmp);
        for f in &checked.manifest.files {
            let to = tmp.join(&f.path);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            let b = checked.src.read(&f.path).ok_or_else(|| format!("{}: not readable", f.path))?;
            std::fs::write(&to, b).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        std::fs::rename(&tmp, &dest).map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp);
            format!("{}: {e}", dest.display())
        })?;
    }
    let stem = checked.manifest.files.iter().find_map(|f| f.path.strip_suffix(".glb")).unwrap_or("skin");
    let mut lib = appearance_store::open_default().map_err(|e| format!("library: {e}"))?;
    let mut a = Appearance::default();
    a.unknown.insert(MARK.to_string(), serde_json::json!({ "folder": folder }));
    lib.create(name.unwrap_or(stem), a).map_err(|e| format!("library: {e}"))
}

/// Deletes an appearance of the library; a skin's files go with it when no other entry uses them.
pub fn delete(id: &str) -> Result<(), String> {
    let mut lib = appearance_store::open_default().map_err(|e| format!("library: {e}"))?;
    let dir = lib.get(id).and_then(skin_dir_of);
    lib.delete(id).map_err(|e| format!("library: {e}"))?;
    if let Some(d) = dir {
        if !lib.list().iter().any(|s| lib.get(&s.id).and_then(skin_dir_of).as_deref() == Some(d.as_path())) {
            let _ = std::fs::remove_dir_all(&d);
        }
    }
    Ok(())
}

/// The skin folder this run plays with: `--appearance-skin <folder>` (read in place, checked like an import, nothing written), else the
/// skin of the library's active appearance.
pub fn chosen() -> Option<PathBuf> {
    let raw = crate::game::args::raw_args();
    if let Some(p) = raw.iter().position(|a| a == "--appearance-skin").and_then(|i| raw.get(i + 1)) {
        return Some(PathBuf::from(p));
    }
    let lib = appearance_store::open_default().ok()?;
    skin_dir_of(lib.active()?).filter(|d| d.is_dir())
}

/// The library commands of the command line, run before any window opens: `--import-skin <folder> [--skin-name <name>]` (checks the
/// output folder of `skinfit`, copies it into the library, prints the id of the new appearance), `--delete-skin <id>`. `Some(exit code)` =
/// a command was given and has run.
pub fn cli_manage() -> Option<i32> {
    let raw = crate::game::args::raw_args();
    let arg = |k: &str| raw.iter().position(|a| a == k).and_then(|i| raw.get(i + 1)).cloned();
    if let Some(folder) = arg("--import-skin") {
        return Some(match import(Path::new(&folder), arg("--skin-name").as_deref()) {
            Ok(id) => {
                println!("imported: {id}");
                0
            }
            Err(e) => {
                eprintln!("xivsim: --import-skin: {e}");
                2
            }
        });
    }
    if let Some(id) = arg("--delete-skin") {
        return Some(match delete(&id) {
            Ok(()) => {
                println!("deleted: {id}");
                0
            }
            Err(e) => {
                eprintln!("xivsim: --delete-skin: {e}");
                2
            }
        });
    }
    None
}

/// A JSON value for the log: what a checked skin weighs.
pub fn summary(c: &Checked) -> Value {
    serde_json::json!({
        "files": c.manifest.files.len(), "bytes": c.manifest.total_bytes(), "vertices": c.load.vertices, "triangles": c.load.triangles,
        "materials": c.load.materials, "joints": c.load.joints, "texture_mib": c.load.texture_bytes >> 20, "height_m": (c.load.height * 100.0).round() / 100.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("xivsim-skin-folder-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn only_the_files_of_the_skin_are_taken_and_a_folder_without_a_skin_is_refused() {
        let d = temp("files");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("cache/skinfit/A")).unwrap();
        std::fs::create_dir_all(d.join("review")).unwrap();
        for f in ["A.glb", "A_blob.json", "index-snippet.toml", "report.json", "review/front.png", "cache/skinfit/A/tex00.png", "notes.txt"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        assert_eq!(skin_files(&d), vec!["A.glb", "A_blob.json", "cache/skinfit/A/tex00.png", "index-snippet.toml"]);
        assert!(check_folder(&d).is_err(), "bytes that are not a glb");
        let empty = temp("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(check_folder(&empty).unwrap_err().contains("no skin"));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&empty);
    }

    const SNIPPET: &str = "[player.\"x\"]\nfolder = \"players/x\"\nrace = \"c0201\"\nsource = \"S\"\njob = \"BRD\"\nweapon_sets = [601]\n";

    /// The class of a converted skin: the one of its index snippet by default, the player's own choice over it, and nothing that is not a
    /// class the program knows.
    #[test]
    fn the_default_class_of_a_skin_is_the_one_of_its_snippet() {
        let d = temp("class");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(snippet_class(&d), None, "no snippet");
        std::fs::write(d.join("index-snippet.toml"), SNIPPET).unwrap();
        assert_eq!(snippet_class(&d).as_deref(), Some("BRD"));
        std::fs::write(d.join("index-snippet.toml"), SNIPPET.replace("BRD", "XXX")).unwrap();
        assert_eq!(snippet_class(&d), None, "a class the program does not know");
        let _ = std::fs::remove_dir_all(&d);

        let mut a = Appearance::default();
        a.unknown.insert(MARK.into(), serde_json::json!({"folder": "0123456789abcdef"}));
        assert_eq!(class_of(&a, Some("BRD")).as_deref(), Some("BRD"), "the snippet's");
        set_class(&mut a, Some("MCH"));
        assert_eq!(class_of(&a, Some("BRD")).as_deref(), Some("MCH"), "the player's own choice");
        set_class(&mut a, Some("nope"));
        assert_eq!(class_of(&a, Some("BRD")).as_deref(), Some("BRD"), "an unknown class clears the choice");
        assert_eq!(class_of(&a, None), None);
        // what the fight mounts: the choice, else the reduced table of the snippet
        let table = xivsim_skinshare::skinload::player_table_of(SNIPPET.as_bytes()).unwrap();
        assert_eq!(crate::game::actors::converted::class_of_table(&table, None).as_deref(), Some("BRD"));
        assert_eq!(crate::game::actors::converted::class_of_table(&table, Some("MCH")).as_deref(), Some("MCH"));
    }

    /// A library written before the class existed (the skin's entry has the mark and nothing else) reads back without loss, shows the
    /// snippet's class, and the class written now survives a program that does not know it (unknown fields are kept).
    #[test]
    fn an_old_library_entry_is_read_back_and_the_class_is_kept_as_an_unknown_field() {
        let old = r#"{"format":"xivsim-appearance","version":7,"name":"S","XivsimSkin":{"folder":"0123456789abcdef"},"future":{"k":[1,2]}}"#;
        let a = Appearance::parse(old).unwrap();
        assert!(is_locked(&a));
        assert_eq!(class_of(&a, Some("BRD")).as_deref(), Some("BRD"));
        let again = Appearance::parse(&a.to_text()).unwrap();
        assert_eq!(again, a, "nothing lost by a read and a write");
        let mut b = a.clone();
        set_class(&mut b, Some("MCH"));
        let back = Appearance::parse(&b.to_text()).unwrap();
        assert_eq!(back.unknown.get("job").and_then(|v| v.as_str()), Some("MCH"));
        assert_eq!(back.unknown.get("future"), a.unknown.get("future"));
        assert!(back.unknown.contains_key(MARK));
        // an ordinary appearance is not locked
        assert!(!is_locked(&Appearance::default()));
    }

    #[test]
    fn a_marked_appearance_points_at_its_folder_and_nothing_else_does() {
        let mut a = Appearance::default();
        assert!(skin_dir_of(&a).is_none());
        a.unknown.insert(MARK.into(), serde_json::json!({"folder": "../../etc"}));
        assert!(skin_dir_of(&a).is_none(), "the folder is 16 hex digits");
        a.unknown.insert(MARK.into(), serde_json::json!({"folder": "0123456789abcdef"}));
        assert!(skin_dir_of(&a).is_some_and(|p| p.ends_with("skins/0123456789abcdef") || p.ends_with("skins\\0123456789abcdef")));
        assert!(Appearance::parse(&a.to_text()).map(|b| b.unknown.contains_key(MARK)).unwrap_or(false), "the mark survives the file");
    }
}
