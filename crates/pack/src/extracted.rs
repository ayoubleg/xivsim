//! Game files of a public pack (docs/tech/extract.md). A public pack carries no game file, only the list of the ones it
//! needs: `game/files.toml` in each layer ([`GameManifest`], written by `xivsim-cli pack build --public`). The extractor
//! (`crates/extract`) reads them from the user's game and writes them NEXT TO the pack, never into it:
//!
//! ```text
//! tea.xpk                              the public pack, untouched
//! extracted/tea/game/<game path>       files of the fight layer
//! extracted/tea/extract.toml           what was extracted ([`Stamp`]), written last
//! extracted/common/game/<game path>    files of the base layer, shared by every fight
//! ```
//!
//! `xpk::layer_roots` adds `extracted/<layer id>` after each layer, so every reader of `<root>/game/<path>` finds them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Entry of a layer that lists its game files.
pub const MANIFEST: &str = "game/files.toml";
/// Folder, sibling of the pack, that holds one folder per layer id.
pub const DIR: &str = "extracted";
/// File of `extracted/<id>/` written once the extraction of the layer is over.
pub const STAMP: &str = "extract.toml";
pub const FORMAT: u32 = 1;

/// Size and hex SHA-256 of a game file as it was when the pack was built. Only used to tell the user that their game
/// has other bytes (a later patch): a file that differs is still extracted and used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub size: u64,
    pub sha256: String,
}

/// `game/files.toml`: every game file a layer needs, by game path (relative to `game/`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameManifest {
    pub format: u32,
    /// version of the game the pack was built from (`ffxivgame.ver`), when the builder knew it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    #[serde(default)]
    pub files: BTreeMap<String, FileRef>,
}

impl GameManifest {
    pub fn parse(bytes: &[u8]) -> Result<GameManifest, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{MANIFEST} is not UTF-8"))?;
        let m: GameManifest = toml::from_str(text).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if m.format != FORMAT {
            return Err(format!("{MANIFEST}: format {} is not supported (known: {FORMAT}); update xivsim", m.format));
        }
        Ok(m)
    }

    /// Deterministic text: files sorted by path, one per line.
    pub fn to_text(&self) -> String {
        let mut t = String::from("# Game files this layer needs, with their size and SHA-256 when the pack was built. No game data.\n# Written by `xivsim-cli pack build --public`, read by `xivsim-extract` (docs/tech/extract.md).\n");
        t.push_str(&format!("format = {}\n", self.format));
        if let Some(v) = &self.game_version {
            t.push_str(&format!("game_version = {v:?}\n"));
        }
        t.push_str("\n[files]\n");
        for (p, f) in &self.files {
            t.push_str(&format!("{p:?} = {{ size = {}, sha256 = {:?} }}\n", f.size, f.sha256));
        }
        t
    }
}

/// `extracted/<id>/extract.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub format: u32,
    /// hex SHA-256 of the `game/files.toml` that was extracted: the sim compares it with the one of the pack
    pub manifest_sha256: String,
    /// version of the game the files were read from
    #[serde(default)]
    pub game_version: String,
    /// number of files of the manifest present on disk
    pub files: u64,
    /// files whose bytes are not the ones the pack was built with (game patched since)
    #[serde(default)]
    pub changed: Vec<String>,
    /// files the game does not have (any more)
    #[serde(default)]
    pub missing: Vec<String>,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Folder that holds the extracted files of the layer `id` for the pack at `loc` (a folder or an `.xpk`):
/// `<parent of the pack>/extracted/<id>`.
pub fn layer_dir(loc: &str, id: &str) -> String {
    let l = loc.trim_end_matches(['/', '\\']);
    let parent = match l.rfind(['/', '\\']) {
        Some(i) => &l[..i],
        None => ".",
    };
    format!("{parent}/{DIR}/{id}")
}

/// State of the game files of one layer of a public pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerState {
    /// the layer lists no game file to extract (not a public pack, or nothing needed)
    NotNeeded,
    /// nothing was extracted yet
    Absent,
    /// extracted for another list of files (the pack was updated since)
    Stale,
    Ready(Stamp),
}

/// Compares the manifest of a layer (its bytes, when the layer has one) with what is on disk at `dir`.
#[cfg(not(target_arch = "wasm32"))]
pub fn layer_state(manifest: Option<&[u8]>, dir: &str) -> LayerState {
    let Some(m) = manifest else { return LayerState::NotNeeded };
    let Ok(text) = std::fs::read_to_string(format!("{dir}/{STAMP}")) else { return LayerState::Absent };
    match toml::from_str::<Stamp>(&text) {
        Ok(s) if s.manifest_sha256 == sha256_hex(m) => LayerState::Ready(s),
        _ => LayerState::Stale,
    }
}

/// A layer followed by the game files extracted for it: what the mount lists (A001, `resolve_game_path`) for a public
/// pack with `extracted/<id>/game/` next to it. Only `game/` paths are taken from the folder; the layer wins.
#[cfg(not(target_arch = "wasm32"))]
pub struct WithExtracted<'a> {
    pub layer: &'a dyn crate::PackSource,
    extra: Option<crate::source::DirSource>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> WithExtracted<'a> {
    /// `loc`: location of the pack; `id`: id of this layer. Without an extracted folder this is the layer alone.
    pub fn new(layer: &'a dyn crate::PackSource, loc: &str, id: &str) -> WithExtracted<'a> {
        let dir = layer_dir(loc, id);
        let extra = std::path::Path::new(&dir).join("game").is_dir().then(|| crate::source::DirSource::new(dir));
        WithExtracted { layer, extra }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::PackSource for WithExtracted<'_> {
    fn id_hint(&self) -> String {
        self.layer.id_hint()
    }
    fn list(&self) -> Result<Vec<crate::source::PackPath>, crate::PackError> {
        let mut v = self.layer.list()?;
        if let Some(x) = &self.extra {
            v.extend(x.list()?.into_iter().filter(|p| p.starts_with("game/")));
            v.sort();
            v.dedup();
        }
        Ok(v)
    }
    fn read(&self, path: &crate::source::PackPath) -> Result<Vec<u8>, crate::PackError> {
        match (self.layer.read(path), &self.extra) {
            (Err(crate::PackError::NotFound(_)), Some(x)) if path.starts_with("game/") => x.read(path),
            (r, _) => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trip() {
        let mut m = GameManifest { format: FORMAT, game_version: Some("2026.11.25.0000.0000".into()), files: BTreeMap::new() };
        m.files.insert("vfx/common/eff/a.avfx".into(), FileRef { size: 12, sha256: "ab".repeat(32) });
        m.files.insert("bg/ex2/b.mdl".into(), FileRef { size: 3, sha256: "cd".repeat(32) });
        let t = m.to_text();
        assert_eq!(GameManifest::parse(t.as_bytes()).unwrap(), m);
        assert!(t.find("bg/ex2").unwrap() < t.find("vfx/common").unwrap());
    }

    #[test]
    fn layer_dir_is_a_sibling_of_the_pack() {
        assert_eq!(layer_dir("dist/tea.xpk", "tea"), "dist/extracted/tea");
        assert_eq!(layer_dir("packs/tea/", "common"), "packs/extracted/common");
        assert_eq!(layer_dir("tea.xpk", "tea"), "./extracted/tea");
    }
}
