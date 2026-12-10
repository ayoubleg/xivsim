//! Where the bytes of a game file come from.
//!
//! The readers never open files themselves: they take bytes. A [`GameSource`] maps a game path
//! (`vfx/monster/m0361/eff/m0361sp_16c0t.avfx`, as written inside the game's own files) to the bytes stored in the
//! pack. The pack layout (docs/design/03-pack-format.md §3.13-§4): the game files of a pack live under
//! `packs/<id>/game/<game path>`. Layered resolution across a base pack and a fight pack is `pack::Pack::resolve_game_path`
//! (03 §8); this crate does not depend on `pack`, so a caller with a `Pack` wraps it in its own `GameSource`.

use crate::{FormatError, Result};
use std::collections::BTreeMap;

/// Normalises a game path: '/' separators, no leading '/', lower case (the game's paths are lower case and its
/// lookups are case-insensitive: sqpack hashes the lower-cased path).
pub fn normalize_game_path(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.trim_start_matches('/').to_ascii_lowercase()
}

/// Read access to the game files of a pack, by game path.
pub trait GameSource {
    /// The bytes of the file, or [`FormatError::NotFound`].
    fn read(&self, game_path: &str) -> Result<Vec<u8>>;
    /// Whether the file exists. The default reads it.
    fn exists(&self, game_path: &str) -> bool {
        self.read(game_path).is_ok()
    }
}

impl<T: GameSource + ?Sized> GameSource for &T {
    fn read(&self, game_path: &str) -> Result<Vec<u8>> {
        (**self).read(game_path)
    }
    fn exists(&self, game_path: &str) -> bool {
        (**self).exists(game_path)
    }
}

/// Files held in memory (tests, browser: the files are fetched first, then mounted here).
#[derive(Clone, Debug, Default)]
pub struct MemSource {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl MemSource {
    pub fn new() -> Self {
        Self::default()
    }
    /// Adds or replaces a file. The path is normalised.
    pub fn insert(&mut self, game_path: &str, bytes: Vec<u8>) {
        self.files.insert(normalize_game_path(game_path), bytes);
    }
}

impl GameSource for MemSource {
    fn read(&self, game_path: &str) -> Result<Vec<u8>> {
        let key = normalize_game_path(game_path);
        self.files.get(&key).cloned().ok_or(FormatError::NotFound(key))
    }
    fn exists(&self, game_path: &str) -> bool {
        self.files.contains_key(&normalize_game_path(game_path))
    }
}

/// Several sources laid over each other: a file is read from the first layer that has it, file by file (docs/tech/chara-import.md
/// section 20.5). The 8.0 overlay goes first and the installed game last, so a file the overlay lacks (it is a subset of the game) comes
/// from the game. Only [`FormatError::NotFound`] passes to the next layer; any other error is the answer.
#[derive(Default)]
pub struct Layered {
    layers: Vec<Box<dyn GameSource + Send + Sync>>,
}

impl Layered {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a layer behind the ones already there.
    pub fn push(&mut self, layer: Box<dyn GameSource + Send + Sync>) -> &mut Self {
        self.layers.push(layer);
        self
    }

    /// Builder form of [`Layered::push`].
    pub fn with(mut self, layer: Box<dyn GameSource + Send + Sync>) -> Self {
        self.layers.push(layer);
        self
    }

    pub fn len(&self) -> usize {
        self.layers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Index of the layer that serves `game_path` (0 = the first), `None` when no layer has it. For logs and the documentation of what
    /// is taken from where.
    pub fn layer_of(&self, game_path: &str) -> Option<usize> {
        self.layers.iter().position(|l| l.exists(game_path))
    }
}

impl GameSource for Layered {
    fn read(&self, game_path: &str) -> Result<Vec<u8>> {
        for l in &self.layers {
            match l.read(game_path) {
                Err(FormatError::NotFound(_)) => continue,
                r => return r,
            }
        }
        Err(FormatError::NotFound(normalize_game_path(game_path)))
    }
    fn exists(&self, game_path: &str) -> bool {
        self.layers.iter().any(|l| l.exists(game_path))
    }
}

/// A directory that holds game files at their game paths (a pack's `game/` folder). Native only.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct DirSource {
    pub root: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirSource {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self { root: root.into() }
    }
    /// The file system path of a game path under this root.
    pub fn path_of(&self, game_path: &str) -> std::path::PathBuf {
        let mut p = self.root.clone();
        for part in normalize_game_path(game_path).split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
            p.push(part);
        }
        p
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl GameSource for DirSource {
    fn read(&self, game_path: &str) -> Result<Vec<u8>> {
        let path = self.path_of(game_path);
        match std::fs::read(&path) {
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(FormatError::NotFound(normalize_game_path(game_path))),
            Err(e) => Err(FormatError::Io { path: path.display().to_string(), message: e.to_string() }),
        }
    }
    fn exists(&self, game_path: &str) -> bool {
        self.path_of(game_path).is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_answer_file_by_file_the_first_one_winning() {
        let mut a = MemSource::new();
        a.insert("chara/a.bin", vec![1]);
        let mut b = MemSource::new();
        b.insert("chara/a.bin", vec![2]);
        b.insert("chara/b.bin", vec![3]);
        let l = Layered::new().with(Box::new(a)).with(Box::new(b));
        assert_eq!(l.read("Chara/A.bin").unwrap(), vec![1]);
        assert_eq!(l.read("chara/b.bin").unwrap(), vec![3]);
        assert!(l.exists("chara/b.bin") && !l.exists("chara/c.bin"));
        assert!(matches!(l.read("chara/c.bin"), Err(FormatError::NotFound(_))));
        assert_eq!((l.layer_of("chara/a.bin"), l.layer_of("chara/b.bin"), l.layer_of("x")), (Some(0), Some(1), None));
    }

    #[test]
    fn mem_source_normalises_paths() {
        let mut s = MemSource::new();
        s.insert("\\VFX/Common/a.avfx", vec![1, 2]);
        assert_eq!(s.read("vfx/common/a.avfx").unwrap(), vec![1, 2]);
        assert!(s.exists("/vfx\\common\\A.avfx"));
        assert!(matches!(s.read("vfx/none.avfx"), Err(FormatError::NotFound(_))));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn dir_source_strips_parent_components() {
        let d = DirSource::new("root");
        assert_eq!(d.path_of("../x/./y.tex"), std::path::Path::new("root").join("x").join("y.tex"));
    }
}
