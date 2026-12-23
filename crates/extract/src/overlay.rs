//! The optional second game folder laid over the installed game (docs/tech/chara-import.md section 20.5): the files of the 8.0
//! benchmark, or any folder of raw files kept under their game path (what a `chara_8.0` pack will be). Its files win, file by file;
//! the installed game answers for the rest. Without an overlay nothing changes.
//!
//! The kind is told by the folder's contents, never by a setting: a folder that holds `sqpack/ffxiv` (the folder itself, its `game`
//! folder or its `sqpack` folder) is read as archives, through `.index2` alone when there is no `.index`; any other folder is read
//! as raw files, `<folder>/<game path in lower case>`.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::locate::game_dir;
use crate::sqpack::{ReadError, SqPack};

/// Environment variable that names the overlay folder (tests and the command-line option of the viewer and the creator). Several
/// folders may be given, separated like a `PATH` (`;` on Windows, `:` elsewhere): the first one that has a file wins.
pub const ENV: &str = "XIVSIM_GAME_OVERLAY";

/// Environment variable that turns the automatic use of the `chara_8.0` pack off (any non-empty value).
pub const ENV_NO_PACK: &str = "XIVSIM_NO_CHARA_PACK";

/// Environment variable that names a journal file: every game path the overlay serves (read, or answered "exists") is appended to it,
/// once per process, in lower case, one per line. Off when unset. It is how `chara-overlay` learns which files a run really used.
pub const ENV_TRACE: &str = "XIVSIM_OVERLAY_TRACE";

/// Name of the private pack folder that holds the 8.0 character files (`packs/chara_8.0/game`).
pub const PACK_DIR: &str = "chara_8.0";

/// A folder of overlay files.
pub enum Overlay {
    /// archives (`sqpack/`), read like the installed game's
    Archives(SqPack),
    /// raw files under their game path
    Folder(PathBuf),
    /// several overlays, the first one that has a file answering for it
    Stack(Vec<Overlay>),
}

/// The journal of [`ENV_TRACE`]: the open file and the paths already written.
static TRACE: OnceLock<Option<Mutex<(std::fs::File, HashSet<String>)>>> = OnceLock::new();

fn trace(path: &str) {
    let t = TRACE.get_or_init(|| {
        let f = std::env::var_os(ENV_TRACE).filter(|v| !v.is_empty())?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(f).ok()?;
        Some(Mutex::new((file, HashSet::new())))
    });
    if let Some(m) = t {
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        let p = path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
        if !g.1.contains(&p) {
            let _ = writeln!(g.0, "{p}");
            g.1.insert(p);
        }
    }
}

impl Overlay {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_texture_cache(&mut self, cache: &std::sync::Arc<crate::sqpack::TextureCache>) {
        match self {
            Self::Archives(sqpack) => sqpack.set_texture_cache(cache),
            Self::Stack(overlays) => {
                for overlay in overlays {
                    overlay.set_texture_cache(cache);
                }
            }
            Self::Folder(_) => {}
        }
    }

    /// Opens the folder `given`. Errors: it is not a folder.
    pub fn open(given: &Path) -> Result<Overlay, String> {
        if !given.is_dir() {
            return Err(format!("{}: not a folder", given.display()));
        }
        Ok(match game_dir(given) {
            Some(root) => Overlay::Archives(SqPack::open(&root.join("sqpack"))),
            None => Overlay::Folder(given.to_path_buf()),
        })
    }

    /// The overlay named by [`ENV`] (one folder, or several separated like a `PATH`, the first listed winning), if the variable is
    /// set and non-empty.
    pub fn from_env() -> Option<Result<Overlay, String>> {
        let v = std::env::var_os(ENV).filter(|v| !v.is_empty())?;
        let mut all = Vec::new();
        for p in std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()) {
            match Overlay::open(&p) {
                Ok(o) => all.push(o),
                Err(e) => return Some(Err(e)),
            }
        }
        match all.len() {
            0 => None,
            1 => all.pop().map(Ok),
            _ => Some(Ok(Overlay::Stack(all))),
        }
    }

    /// The `chara_8.0` pack folder (`<packs>/chara_8.0/game`) when there is one next to the other packs: in `packs` or beside the
    /// executable, then in `packs` or in the current folder. `None` when [`ENV_NO_PACK`] is set or no such folder holds anything.
    pub fn auto_pack_dir() -> Option<PathBuf> {
        if std::env::var_os(ENV_NO_PACK).is_some_and(|v| !v.is_empty()) {
            return None;
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            dirs.push(d.join("packs"));
            dirs.push(d);
        }
        dirs.push(PathBuf::from("packs"));
        dirs.push(PathBuf::from("."));
        dirs.into_iter().map(|d| d.join(PACK_DIR).join("game")).find(|p| std::fs::read_dir(p).is_ok_and(|mut r| r.next().is_some()))
    }

    /// What the sim lays over the installed game without being told: the overlay of [`ENV`] if set, else the `chara_8.0` pack
    /// ([`Overlay::auto_pack_dir`]) if there is one. The public sim has no such folder and gets `None`.
    pub fn from_env_or_pack() -> Option<Result<Overlay, String>> {
        Overlay::from_env().or_else(|| Overlay::auto_pack_dir().map(|d| Overlay::open(&d)))
    }

    fn file(root: &Path, path: &str) -> PathBuf {
        let p = path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
        p.split('/').fold(root.to_path_buf(), |a, s| a.join(s))
    }

    /// Bytes of the file at the game path `path`, or [`ReadError::NotFound`] (the caller then asks the installed game).
    pub fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let r = match self {
            Overlay::Archives(s) => s.read(path),
            Overlay::Folder(root) => match std::fs::read(Overlay::file(root, path)) {
                Ok(b) => Ok(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ReadError::NotFound),
                Err(e) => Err(ReadError::Io(format!("{path}: {e}"))),
            },
            Overlay::Stack(all) => {
                for o in all {
                    match o.read(path) {
                        Err(ReadError::NotFound) => {}
                        r => return r,
                    }
                }
                Err(ReadError::NotFound)
            }
        };
        if r.is_ok() && !matches!(self, Overlay::Stack(_)) {
            trace(path);
        }
        r
    }

    pub fn exists(&self, path: &str) -> bool {
        let found = match self {
            Overlay::Archives(s) => s.exists(path),
            Overlay::Folder(root) => Overlay::file(root, path).is_file(),
            Overlay::Stack(all) => return all.iter().any(|o| o.exists(path)),
        };
        if found {
            trace(path);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_a_stack_the_first_folder_that_has_the_file_wins() {
        let d = std::env::temp_dir().join(format!("xivsim-overlay-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (n, files) in [("a", &["x.bin", "y.bin"][..]), ("b", &["y.bin", "z.bin"][..])] {
            std::fs::create_dir_all(d.join(n).join("chara")).unwrap();
            for f in files {
                std::fs::write(d.join(n).join("chara").join(f), n.as_bytes()).unwrap();
            }
        }
        let s = Overlay::Stack(vec![Overlay::open(&d.join("a")).unwrap(), Overlay::open(&d.join("b")).unwrap()]);
        assert_eq!(s.read("chara/x.bin").unwrap(), b"a");
        assert_eq!(s.read("chara/y.bin").unwrap(), b"a");
        assert_eq!(s.read("chara/z.bin").unwrap(), b"b");
        assert!(s.exists("chara/z.bin") && !s.exists("chara/w.bin"));
        assert!(matches!(s.read("chara/w.bin"), Err(ReadError::NotFound)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_of_raw_files_is_read_by_game_path() {
        let d = std::env::temp_dir().join(format!("xivsim-overlay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("chara/xls/charamake")).unwrap();
        std::fs::write(d.join("chara/xls/charamake/human.cmp"), b"raw").unwrap();
        let o = Overlay::open(&d).unwrap();
        assert!(matches!(o, Overlay::Folder(_)));
        assert_eq!(o.read("chara\\XLS/charamake/human.cmp").unwrap(), b"raw");
        assert!(o.exists("/chara/xls/charamake/human.cmp"));
        assert!(matches!(o.read("chara/xls/other.cmp"), Err(ReadError::NotFound)));
        assert!(Overlay::open(&d.join("nope")).is_err());
        // laid over an installation (here an empty one): the overlay answers for its files, the rest is not found
        let sq = SqPack::open(&d.join("sqpack")).with_overlay(Overlay::open(&d).unwrap());
        assert!(sq.has_overlay() && sq.exists("chara/xls/charamake/human.cmp") && !sq.exists("chara/xls/other.cmp"));
        assert_eq!(sq.read("chara/xls/charamake/human.cmp").unwrap(), b"raw");
        assert!(matches!(sq.read("chara/xls/other.cmp"), Err(ReadError::NotFound)));
        let _ = std::fs::remove_dir_all(&d);
    }
}
