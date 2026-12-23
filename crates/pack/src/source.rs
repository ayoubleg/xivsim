//! Pack paths and file sources (03 §2.1, §4, §8): a directory (native), memory (tests, browser). A zip or HTTP source
//! implements the same trait later.

use std::collections::BTreeMap;

use crate::PackError;

/// Paths eligible for lookup in the game installation. The same rule applies to
/// pack validation and the native fallback. Pack indexes always come from a layer.
pub fn installation_serves(game_path: &str) -> bool {
    const SERVED: [&str; 11] = ["bg", "bgcommon", "vfx", "chara", "ui", "common", "shader", "exd", "sound", "music", "cut"];
    let p = game_path.trim_start_matches('/');
    let Some((top, rest)) = p.split_once('/') else { return false };
    if !SERVED.contains(&top) || rest.split('/').any(|c| c == ".." || c.is_empty()) {
        return false;
    }
    let ext = p.rsplit('.').next().unwrap_or("");
    !(ext.eq_ignore_ascii_case("toml") || ext.eq_ignore_ascii_case("json"))
}

/// Normalised pack path: '/' separated, relative to the pack root, no leading '/', no "." or ".." component.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackPath(String);

impl PackPath {
    /// Normalises `p` (backslashes become '/', empty and "." components are dropped). `None` for a path that leaves
    /// the root ("..") or is empty.
    pub fn new(p: &str) -> Option<PackPath> {
        let mut parts = Vec::new();
        for c in p.split(['/', '\\']) {
            match c {
                "" | "." => {}
                ".." => return None,
                c => parts.push(c),
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(PackPath(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// File name (last component).
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// Parent directory ("" at the root).
    pub fn parent(&self) -> &str {
        match self.0.rfind('/') {
            Some(i) => &self.0[..i],
            None => "",
        }
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        self.0.starts_with(prefix)
    }

    pub fn join(dir: &str, name: &str) -> Option<PackPath> {
        if dir.is_empty() {
            PackPath::new(name)
        } else {
            PackPath::new(&format!("{dir}/{name}"))
        }
    }
}

impl std::fmt::Display for PackPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where the files of one pack layer come from.
pub trait PackSource {
    /// Folder name, for P002 (`[pack].id` must equal it).
    fn id_hint(&self) -> String;
    /// Every file of the pack (game files included: `pack` only reads the logic files, 03 §4).
    fn list(&self) -> Result<Vec<PackPath>, PackError>;
    fn read(&self, path: &PackPath) -> Result<Vec<u8>, PackError>;
}

/// A pack held in memory (tests, browser after downloading the `manifest.json` files).
#[derive(Clone, Debug, Default)]
pub struct MemorySource {
    pub id: String,
    pub files: BTreeMap<PackPath, Vec<u8>>,
}

impl MemorySource {
    pub fn new(id: impl Into<String>) -> MemorySource {
        MemorySource { id: id.into(), files: BTreeMap::new() }
    }

    /// Adds a file (builder style). Panics on an invalid path: test helper.
    pub fn with(mut self, path: &str, content: impl AsRef<[u8]>) -> MemorySource {
        self.insert(path, content);
        self
    }

    pub fn insert(&mut self, path: &str, content: impl AsRef<[u8]>) {
        let p = PackPath::new(path).unwrap_or_else(|| panic!("invalid pack path {path:?}"));
        self.files.insert(p, content.as_ref().to_vec());
    }
}

impl PackSource for MemorySource {
    fn id_hint(&self) -> String {
        self.id.clone()
    }
    fn list(&self) -> Result<Vec<PackPath>, PackError> {
        Ok(self.files.keys().cloned().collect())
    }
    fn read(&self, path: &PackPath) -> Result<Vec<u8>, PackError> {
        self.files.get(path).cloned().ok_or_else(|| PackError::NotFound(path.to_string()))
    }
}

/// A pack folder on disk (native only).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct DirSource {
    pub root: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirSource {
    pub fn new(root: impl Into<std::path::PathBuf>) -> DirSource {
        DirSource { root: root.into() }
    }

    fn walk(&self, dir: &std::path::Path, rel: &str, out: &mut Vec<PackPath>) -> Result<(), PackError> {
        let rd = std::fs::read_dir(dir).map_err(|e| PackError::Io(format!("{}: {e}", dir.display())))?;
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let ft = e.file_type().map_err(|err| PackError::Io(err.to_string()))?;
            if ft.is_dir() {
                self.walk(&e.path(), &child_rel, out)?;
            } else if let Some(p) = PackPath::new(&child_rel) {
                out.push(p);
            }
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DirSource {
    /// Fingerprint of the logic files (path, size, modification date) for the hot-reload poll of 02 §8 (every 500 ms,
    /// no `notify` dependency): a different value means a logic file was added, removed or changed.
    pub fn fingerprint(&self) -> Result<u64, PackError> {
        // FNV-1a 64 (stable across runs; no hash randomisation)
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for b in bytes {
                h ^= *b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for p in self.list()?.iter().filter(|p| crate::is_logic_path(p)) {
            let mut full = self.root.clone();
            for c in p.as_str().split('/') {
                full.push(c);
            }
            let meta = std::fs::metadata(&full).map_err(|e| PackError::Io(format!("{}: {e}", full.display())))?;
            feed(p.as_str().as_bytes());
            feed(&meta.len().to_le_bytes());
            if let Ok(m) = meta.modified() {
                if let Ok(d) = m.duration_since(std::time::UNIX_EPOCH) {
                    feed(&d.as_nanos().to_le_bytes());
                }
            }
        }
        Ok(h)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PackSource for DirSource {
    fn id_hint(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
    fn list(&self) -> Result<Vec<PackPath>, PackError> {
        let mut out = Vec::new();
        self.walk(&self.root, "", &mut out)?;
        out.sort();
        Ok(out)
    }
    fn read(&self, path: &PackPath) -> Result<Vec<u8>, PackError> {
        let mut full = self.root.clone();
        for c in path.as_str().split('/') {
            full.push(c);
        }
        std::fs::read(&full).map_err(|e| PackError::Io(format!("{}: {e}", full.display())))
    }
}
