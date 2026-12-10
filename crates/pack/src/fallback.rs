//! Last-rank source for the game files of a pack (docs/tech/game-dir-source.md): when it is installed, a game file that no
//! pack layer holds is served from the player's own game installation instead of being reported missing.
//!
//! The pack crate does not know how to read the archives of the game; the application installs a [`GameFallback`]
//! (explicit option, off by default). The rule lives here, in one place, because every reader of the app goes through
//! [`crate::xpk::read_file`] / [`crate::xpk::file_exists`] with a path `<layer root>/game/<game path>`:
//!
//! * only the LAST layer root of a pack (the base layer, or its `extracted/` folder) falls back, so a file the base layer
//!   holds always wins over the installation, and a layer that merely does not have a file lets the next layer answer;
//! * only game files are served ([`serves`]): sounds are left to the audio packs, and the pack's own index, script and text
//!   files (`.toml`, `.json`) stay in the pack;
//! * with no fallback installed nothing here changes any answer.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use sha2::{Digest, Sha256};

use crate::gamemanifest::{self, Entry, Manifest, Verdict};

/// What the application provides: the bytes of a game file (lower-case game path, forward slashes) or its absence.
pub trait GameFallback: Send + Sync {
    fn read(&self, game_path: &str) -> Option<Vec<u8>>;
    fn exists(&self, game_path: &str) -> bool;
}

/// The installed source; replaced when the player changes the game folder, removed when the option is turned off.
static FALLBACK: RwLock<Option<Arc<dyn GameFallback>>> = RwLock::new(None);

fn current() -> Option<Arc<dyn GameFallback>> {
    FALLBACK.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How many files that differ from the reference version are kept for the journal (the count goes on).
pub const DIFF_CAP: usize = 40;

/// What the layers' manifests (`game/manifest.tsv`) say about the files, and what the installation answered.
#[derive(Default)]
struct Reference {
    /// roots whose manifest was looked up
    roots: BTreeSet<String>,
    /// game path -> its entry and the game version of the manifest it comes from (the first layer that lists it wins)
    files: HashMap<String, (Entry, Option<String>)>,
    /// version of the first manifest read
    version: Option<String>,
    installed: Option<String>,
    checked: HashSet<String>,
    diffs: Vec<Diff>,
    differing: u64,
    reported: usize,
}

/// A file read from the installation that is not the one of the reference version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    pub path: String,
    pub what: Verdict,
}

/// What the comparison with the reference version found so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// game version of the pack's manifests (`None` = no manifest, or one without a version)
    pub reference_version: Option<String>,
    /// game version of the installation (`None` = not known)
    pub installed_version: Option<String>,
    /// both are known and differ: every file read is then compared with its entry
    pub version_differs: bool,
    /// files compared so far
    pub checked: u64,
    /// of which different from the reference
    pub differing: u64,
}

fn reference() -> &'static Mutex<Reference> {
    static R: OnceLock<Mutex<Reference>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn lock_ref() -> std::sync::MutexGuard<'static, Reference> {
    reference().lock().unwrap_or_else(|e| e.into_inner())
}

/// The game version of the installation the next reads come from (`None` = unknown: every listed file is then compared).
pub fn set_installed_version(v: Option<String>) {
    let mut r = lock_ref();
    r.installed = v;
    r.checked.clear();
    r.diffs.clear();
    r.differing = 0;
    r.reported = 0;
}

/// Looks up the manifest of each of `roots` once (the layer roots of a pack, fight layer first). Nothing happens without an
/// installed source: the manifests only matter to it.
pub(crate) fn note_roots(roots: &[String]) {
    if !active() {
        return;
    }
    let fresh: Vec<String> = {
        let mut r = lock_ref();
        roots.iter().filter(|x| r.roots.insert(slashes(x))).cloned().collect()
    };
    for root in fresh {
        // outside the lock: reading goes through `xpk::read_file`, which may come back here
        let Ok(bytes) = crate::xpk::read_file(&format!("{}/{}", root.trim_end_matches(['/', '\\']), gamemanifest::FILE)) else { continue };
        let m = Manifest::parse(&String::from_utf8_lossy(&bytes));
        let mut r = lock_ref();
        if r.version.is_none() {
            r.version = m.version.clone();
        }
        for (p, e) in m.files {
            r.files.entry(p).or_insert((e, m.version.clone()));
        }
    }
}

/// Compares the bytes just read from the installation with the reference of their layer: nothing when the installed version is
/// the manifest's (the whole game is then the reference), else the size and, when it agrees, the hash, once per file.
fn compare(game_path: &str, bytes: &[u8]) {
    let entry = {
        let mut r = lock_ref();
        let Some((e, ver)) = r.files.get(game_path).cloned() else { return };
        if r.installed.is_some() && r.installed == ver {
            return;
        }
        if !r.checked.insert(game_path.to_string()) {
            return;
        }
        e
    };
    let what = gamemanifest::verdict(&entry, bytes);
    if what != Verdict::Same {
        let mut r = lock_ref();
        r.differing += 1;
        if r.diffs.len() < DIFF_CAP {
            r.diffs.push(Diff { path: game_path.to_string(), what });
        }
    }
}

/// The comparison so far.
pub fn report() -> Report {
    let r = lock_ref();
    Report {
        reference_version: r.version.clone(),
        installed_version: r.installed.clone(),
        version_differs: r.version.is_some() && r.installed.is_some() && r.version != r.installed,
        checked: r.checked.len() as u64,
        differing: r.differing,
    }
}

/// The differing files not yet handed out, at most [`DIFF_CAP`] over the whole run (for one journal note each).
pub fn take_new_diffs() -> Vec<Diff> {
    let mut r = lock_ref();
    let new = r.diffs[r.reported..].to_vec();
    r.reported = r.diffs.len();
    new
}

/// Layer roots that are the last of their list (see [`crate::xpk::layer_roots`]).
fn last_roots() -> &'static Mutex<BTreeSet<String>> {
    static R: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Files and bytes served by the fallback, and the nanoseconds spent in it (read side), for the measurements.
static FILES: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static NANOS: AtomicU64 = AtomicU64::new(0);

/// Installs the fallback, replacing the one there is (the player changed the game folder); `false` when one was installed.
pub fn install(f: Arc<dyn GameFallback>) -> bool {
    let mut g = FALLBACK.write().unwrap_or_else(|e| e.into_inner());
    let first = g.is_none();
    *g = Some(f);
    first
}

/// Removes the fallback (the player turned the option off): every read is the one of the pack alone again.
pub fn uninstall() {
    *FALLBACK.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Whether a fallback is installed.
pub fn active() -> bool {
    FALLBACK.read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// `(files, bytes, seconds)` served so far.
pub fn stats() -> (u64, u64, f64) {
    (FILES.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed), NANOS.load(Ordering::Relaxed) as f64 / 1e9)
}

/// Called by `layer_roots`: `root` is the last root of a list.
pub(crate) fn note_last_root(root: &str) {
    if active() {
        last_roots().lock().unwrap_or_else(|e| e.into_inner()).insert(slashes(root));
    }
}

/// Same spelling for a root given with either slash.
fn slashes(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}

/// Top-level game folders the fallback serves. `sound` is not one of them (audio packs); `exd` (data sheets) and `shader`
/// are raw files of the archives like the others.
const SERVED: [&str; 8] = ["bg", "bgcommon", "vfx", "chara", "ui", "common", "shader", "exd"];

/// Whether a game path is served from the installation: a file of a served folder that is not a pack text (`.toml`,
/// `.json`). Pure.
pub fn serves(game_path: &str) -> bool {
    let p = game_path.trim_start_matches('/');
    let Some((top, rest)) = p.split_once('/') else { return false };
    if !SERVED.contains(&top) || rest.split('/').any(|c| c == ".." || c.is_empty()) {
        return false;
    }
    let ext = p.rsplit('.').next().unwrap_or("");
    !(ext.eq_ignore_ascii_case("toml") || ext.eq_ignore_ascii_case("json"))
}

/// The game path of `path` when `path` is `<last root>/game/<game path>` of a pack that falls back and the file is served.
fn game_path_of(path: &str) -> Option<&str> {
    let roots = last_roots().lock().unwrap_or_else(|e| e.into_inner());
    let norm = path.replace('\\', "/");
    let gp = roots.iter().find_map(|r| norm.strip_prefix(r.as_str()).and_then(|t| t.strip_prefix("/game/")))?;
    serves(gp).then(|| path.get(path.len() - gp.len()..)).flatten()
}

/// The bytes of `path` (`<root>/game/<game path>`) from the installation, `None` when this path does not fall back or the
/// game does not have the file.
pub fn read(path: &str) -> Option<Vec<u8>> {
    let f = current()?;
    let gp = game_path_of(path)?;
    let t = std::time::Instant::now();
    let b = f.read(gp);
    if let Some(b) = &b {
        FILES.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(b.len() as u64, Ordering::Relaxed);
        NANOS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        // never blocks the read: a difference is a note, not an error
        compare(gp, b);
    }
    b
}

/// Whether the installation has `path` (same rule as [`read`]; nothing is read).
pub fn exists(path: &str) -> bool {
    current().is_some_and(|f| game_path_of(path).is_some_and(|gp| f.exists(gp)))
}

/// SHA-256 of `bytes`, lower-case hex (the hash of the public-pack manifest, docs/tech/game-dir-source.md).
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_game_files_are_served() {
        assert!(serves("bg/ex1/02_dra_d2/a.mdl"));
        assert!(serves("vfx/common/eff/x.avfx"));
        assert!(serves("chara/monster/m0001/obj/body/b0001/model/m0001b0001.mdl"));
        assert!(serves("ui/uld/x.tex"));
        // sounds stay with the audio packs; pack texts stay in the pack; unknown folders and escapes are refused
        assert!(!serves("sound/zingle/a.scd"));
        assert!(!serves("index.toml"));
        assert!(!serves("chara/x/assembled.toml"));
        assert!(!serves("ui_index.toml"));
        assert!(!serves("bg/../x.mdl"));
        assert!(!serves("misc/a.mdl"));
    }

    #[test]
    fn hash_is_sha256() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
