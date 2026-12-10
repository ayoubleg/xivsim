//! The table "hash -> where the file sits in a hosted pack" (docs/tech/skin-share.md section 4). One small JSON file per pack,
//! written when the pack is built, stored next to the archive on the host, read by the Worker (`cloudflare/src/skinpacks.js`),
//! which then serves a file out of the monolithic `.xpk` with ONE ranged read: `[offset, offset + stored)` of the object.
//! The bytes are returned as they are stored (`method` 0 = stored, 93 = zstd, like the archive) and the receiving client
//! decompresses and verifies the SHA-256: the Worker never decompresses, never hashes, and the `.xpk` format is unchanged
//! (the central directory already holds everything, `Entry::data_start` / `csize` / `method` / `size`).

use crate::hash::Hash;
use crate::kind::valid_path;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const INDEX_VERSION: u16 = 1;
/// ZIP method of a stored entry and of a zstd entry (`xivsim_pack::xpk::METHOD_*`).
pub const METHOD_STORED: u16 = 0;
pub const METHOD_ZSTD: u16 = 93;

/// Where one file sits in the archive object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// first byte of the stored data in the object
    pub offset: u64,
    /// stored (possibly compressed) length
    pub stored: u64,
    /// length once decompressed (the announced size of the skin manifest)
    pub size: u64,
    pub method: u16,
}

impl Location {
    /// The ranged read to make: `(offset, length)`.
    pub fn range(&self) -> (u64, u64) {
        (self.offset, self.stored)
    }

    /// Only the stored method can be read without a decoder; the client handles the other.
    pub fn is_stored(&self) -> bool {
        self.method == METHOD_STORED
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackIndex {
    pub v: u16,
    /// id and version of the pack (`xpk.toml`): the index is replaced with its archive, never kept
    pub pack: String,
    pub version: String,
    /// SHA-256 (hex) of the `content_hash` of the archive: ties the index to the archive it describes
    pub archive: String,
    /// the files, by SHA-256 in hex
    pub files: BTreeMap<String, Location>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IndexError {
    #[error("not an index: {0}")]
    Parse(String),
    #[error("index version {0} is not supported")]
    Version(u16),
}

impl PackIndex {
    pub fn new(pack: &str, version: &str, archive: &str) -> PackIndex {
        PackIndex { v: INDEX_VERSION, pack: pack.into(), version: version.into(), archive: archive.into(), files: BTreeMap::new() }
    }

    /// Adds one game file. Only files a skin can name are indexed: character paths with an allowed extension. The first path
    /// holding given bytes wins (two paths with the same hash need one entry). Returns whether it was indexed.
    pub fn add(&mut self, game_path: &str, hash: &Hash, loc: Location) -> bool {
        if !valid_path(game_path) {
            return false;
        }
        self.files.entry(hash.hex()).or_insert(loc);
        true
    }

    pub fn get(&self, hash: &Hash) -> Option<&Location> {
        self.files.get(&hash.hex())
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("an index always serializes")
    }

    pub fn from_json(s: &str) -> Result<PackIndex, IndexError> {
        let i: PackIndex = serde_json::from_str(s).map_err(|e| IndexError::Parse(e.to_string()))?;
        if i.v != INDEX_VERSION {
            return Err(IndexError::Version(i.v));
        }
        Ok(i)
    }
}

/// The game path of an archive entry name (`fight/game/chara/x.mdl` or `common/game/chara/x.mdl` -> `chara/x.mdl`).
pub fn game_path_of_entry(name: &str) -> Option<&str> {
    let (_, rest) = name.split_once("/game/")?;
    Some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_names_map_to_game_paths() {
        assert_eq!(game_path_of_entry("fight/game/chara/human/x.mdl"), Some("chara/human/x.mdl"));
        assert_eq!(game_path_of_entry("common/game/chara/x.tex"), Some("chara/x.tex"));
        assert_eq!(game_path_of_entry("fight/phases/p1/x.toml"), None);
    }

    #[test]
    fn only_skin_files_are_indexed_and_the_json_round_trips() {
        let mut i = PackIndex::new("chara_8.0", "0.1.0", "ab");
        let loc = Location { offset: 1000, stored: 50, size: 120, method: METHOD_ZSTD };
        let h = Hash::of(b"model");
        assert!(i.add("chara/human/c0101/x.mdl", &h, loc));
        assert!(i.add("chara/human/c0101/copy.mdl", &h, Location { offset: 9, ..loc }), "same bytes: indexed once");
        assert!(!i.add("exd/item.exd", &Hash::of(b"x"), loc), "not a character file");
        assert!(!i.add("chara/../evil.mdl", &Hash::of(b"y"), loc));
        assert_eq!(i.len(), 1);
        assert_eq!(i.get(&h).unwrap().offset, 1000, "first path wins");
        assert_eq!(i.get(&h).unwrap().range(), (1000, 50));
        let back = PackIndex::from_json(&i.to_json()).unwrap();
        assert_eq!(back, i);
        assert!(PackIndex::from_json("{}").is_err());
        assert!(PackIndex::from_json(&i.to_json().replace("\"v\":1", "\"v\":9")).is_err());
    }
}
