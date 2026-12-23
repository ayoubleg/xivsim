//! The manifest of a shared appearance: what the player looks like (a description) and the game files that draw it
//! (logical path, size, SHA-256). Computed from a resolved appearance by [`build_manifest`].

use crate::hash::Hash;
use crate::kind::{valid_path, BlobKind, FileKind};
use crate::Limits;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const MANIFEST_VERSION: u16 = 1;

/// The kind of appearance an announcement carries (which validation profile, which base files, what the host shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceKind {
    /// the game's current appearance (26 bytes of customisation): the files are the game's own
    Game26,
    /// the 8.0 appearance (56 bytes, `Appearance::generation()` = `V8`) drawn with the 8.0 source files
    Game80,
    /// the output of `tools/skinfit`, with the version of its format
    ConvertedSkin { format: u16 },
    /// a kind a newer program announced: the default character and a note, no error
    Unknown(u16),
}

/// Version of the converted-skin format this program reads (`tools/skinfit`'s output, `skinprofile`).
pub const SKIN_FORMAT: u16 = 1;

/// Codes of [`KindTag::kind`]. A code is never reused.
pub const TAG_GAME: u8 = 0;
pub const TAG_GAME80: u8 = 1;
pub const TAG_SKIN: u8 = 2;

/// The type and version of an announcement, as it travels (docs/tech/skin-share.md section 15.5): the tail of the body of
/// `Announce` / `PlayerSkin` frames. A program that does not know it ignores the bytes; an announcement without it is the game's
/// current appearance (or, for a manifest of relative paths, a converted skin of format 1: the profile follows the paths).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindTag {
    /// [`TAG_GAME`], [`TAG_GAME80`], [`TAG_SKIN`], or a code of a newer program
    pub kind: u8,
    /// the version of the converted-skin format (0 for the game's appearances)
    pub format: u16,
    /// the version of the manifest schema the sender wrote (`MANIFEST_VERSION`)
    pub schema: u16,
}

impl AppearanceKind {
    /// What goes on the wire for this kind.
    pub fn tag(self) -> KindTag {
        match self {
            AppearanceKind::Game26 => KindTag { kind: TAG_GAME, format: 0, schema: MANIFEST_VERSION },
            AppearanceKind::Game80 => KindTag { kind: TAG_GAME80, format: 0, schema: MANIFEST_VERSION },
            AppearanceKind::ConvertedSkin { format } => KindTag { kind: TAG_SKIN, format, schema: MANIFEST_VERSION },
            AppearanceKind::Unknown(k) => KindTag { kind: k.min(255) as u8, format: 0, schema: MANIFEST_VERSION },
        }
    }

    /// What a tag says. A code or a version this program does not know is [`AppearanceKind::Unknown`]: never an error.
    pub fn from_tag(t: KindTag) -> AppearanceKind {
        match t.kind {
            _ if t.schema > MANIFEST_VERSION => AppearanceKind::Unknown(t.kind as u16),
            TAG_GAME => AppearanceKind::Game26,
            TAG_GAME80 => AppearanceKind::Game80,
            TAG_SKIN if (1..=SKIN_FORMAT).contains(&t.format) => AppearanceKind::ConvertedSkin { format: t.format },
            k => AppearanceKind::Unknown(k as u16),
        }
    }

    /// This program can draw this kind.
    pub fn known(self) -> bool {
        !matches!(self, AppearanceKind::Unknown(_))
    }

    /// Does a manifest of this content profile fit this kind? The game's appearances are files under `chara/`, a converted skin
    /// is a folder of relative paths (`.glb`, `.png`, ...): one announced as the other is not conformant.
    pub fn fits(self, m: &Manifest) -> bool {
        match self {
            AppearanceKind::Game26 | AppearanceKind::Game80 => !m.is_skin(),
            AppearanceKind::ConvertedSkin { .. } => m.is_skin(),
            AppearanceKind::Unknown(_) => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// the game's own path (`chara/human/c0101/.../x.mdl`), lowercase
    pub path: String,
    pub size: u32,
    pub sha256: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u16,
    /// The appearance itself, as text the app understands (customisation bytes, worn pieces, dyes: the `.chara` JSON of
    /// the resolved design). Opaque here; bounded by [`Limits::max_description`].
    pub description: String,
    /// Sorted by path, no duplicate: the manifest has ONE encoding, so one id.
    pub files: Vec<ManifestFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest version {0} is not supported")]
    Version(u16),
    #[error("no file")]
    Empty,
    #[error("{0} files (limit {1})")]
    TooManyFiles(usize, usize),
    #[error("description of {0} bytes (limit {1})")]
    Description(usize, usize),
    #[error("path {0:?} is not a valid game path")]
    Path(String),
    #[error("{0:?}: file type not allowed")]
    Kind(String),
    #[error("{0:?}: {1} bytes (limit {2})")]
    FileTooBig(String, u32, u32),
    #[error("{0:?}: empty file")]
    EmptyFile(String),
    #[error("appearance of {0} bytes (limit {1})")]
    TooBig(u64, u64),
    #[error("files not sorted by path, or a path twice ({0:?})")]
    NotCanonical(String),
    #[error("{0:?}: not readable")]
    Missing(String),
}

impl Manifest {
    /// The id of the appearance: SHA-256 of the postcard encoding.
    pub fn id(&self) -> Hash {
        Hash::of(&postcard::to_allocvec(self).expect("manifest is encodable"))
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size as u64).sum()
    }

    /// Which of the two profiles this manifest is: one whose first path is under `chara/` is the game's own files, any other is a
    /// converted skin (relative paths). The two never mix: the profile's own validation refuses a path of the other.
    pub fn is_skin(&self) -> bool {
        self.files.first().is_some_and(|f| !f.path.starts_with("chara/"))
    }

    /// What the CONTENT of this manifest is (docs/tech/skin-share.md section 15.5): the profile follows the paths. This is what an
    /// announcement without a type tag means; the announced type ([`KindTag`]) is checked against it ([`AppearanceKind::fits`]).
    pub fn appearance_kind(&self) -> AppearanceKind {
        if self.is_skin() {
            AppearanceKind::ConvertedSkin { format: SKIN_FORMAT }
        } else {
            AppearanceKind::Game26
        }
    }

    /// Everything a receiver checks before it trusts a manifest it was sent (the host checks it too, before relaying).
    pub fn validate(&self, lim: &Limits) -> Result<(), ManifestError> {
        if self.version != MANIFEST_VERSION {
            return Err(ManifestError::Version(self.version));
        }
        if self.files.is_empty() {
            return Err(ManifestError::Empty);
        }
        if self.is_skin() {
            return self.validate_skin(lim);
        }
        if self.files.len() > lim.max_files {
            return Err(ManifestError::TooManyFiles(self.files.len(), lim.max_files));
        }
        if self.description.len() > lim.max_description {
            return Err(ManifestError::Description(self.description.len(), lim.max_description));
        }
        let mut prev: Option<&str> = None;
        for f in &self.files {
            if !valid_path(&f.path) {
                return Err(ManifestError::Path(f.path.clone()));
            }
            if prev.is_some_and(|p| p >= f.path.as_str()) {
                return Err(ManifestError::NotCanonical(f.path.clone()));
            }
            prev = Some(&f.path);
            let kind = FileKind::of_path(&f.path).ok_or_else(|| ManifestError::Kind(f.path.clone()))?;
            if f.size == 0 {
                return Err(ManifestError::EmptyFile(f.path.clone()));
            }
            let max = kind.max_size().min(lim.max_file);
            if f.size > max {
                return Err(ManifestError::FileTooBig(f.path.clone(), f.size, max));
            }
        }
        let total = self.total_bytes();
        if total > lim.max_appearance {
            return Err(ManifestError::TooBig(total, lim.max_appearance));
        }
        Ok(())
    }

    /// The second profile (converted skin): the profile's own manifest rules, plus the description and size limits of the host.
    fn validate_skin(&self, lim: &Limits) -> Result<(), ManifestError> {
        if self.description.len() > lim.max_description {
            return Err(ManifestError::Description(self.description.len(), lim.max_description));
        }
        match crate::skinprofile::check_skin_manifest(self) {
            crate::guard::Verdict::Violation(v) if v.reason == crate::guard::Reason::TooBigAnnounced => Err(ManifestError::TooBig(self.total_bytes(), lim.max_appearance)),
            crate::guard::Verdict::Violation(v) => Err(ManifestError::Path(v.detail)),
            _ => Ok(()),
        }
    }

    /// The distinct blobs (two paths may hold the same bytes) with their size and type (of either profile).
    pub fn blobs(&self) -> BTreeMap<Hash, (u32, BlobKind)> {
        self.files.iter().filter_map(|f| Some((f.sha256, (f.size, BlobKind::of_path(&f.path)?)))).collect()
    }

    /// Only distinct files of this announcement that the owner can supply.
    pub fn requested(&self, hashes: Vec<Hash>, sourced: &[Hash]) -> BTreeSet<Hash> {
        let mine = self.blobs();
        hashes.into_iter().filter(|h| mine.contains_key(h) && !sourced.contains(h)).collect()
    }
}

/// Where the bytes of the game files come from (the player's game folder; a map in tests). Read-only.
pub trait FileSource {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

impl FileSource for BTreeMap<String, Vec<u8>> {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.get(path).cloned()
    }
}

#[derive(Debug)]
pub struct Built {
    pub manifest: Manifest,
    /// files named by a file but absent from the game (a dummy texture, a variant the game does not ship): not shared
    pub skipped: Vec<String>,
}

/// The manifest of a resolved appearance. `roots` = every file the assembler asks for by name (models, materials, `.imc`,
/// skeletons, animations, tables: `HumanFiles` of `xivformats::chara_files`); `expand(path, bytes)` = the files a file
/// names in turn (a material names its textures). The closure is walked breadth first, each path once; a root that cannot
/// be read is an error, a file named by another one that is absent is skipped (and listed).
pub fn build_manifest(description: String, roots: &[String], src: &dyn FileSource, expand: &dyn Fn(&str, &[u8]) -> Vec<String>, lim: &Limits) -> Result<Built, ManifestError> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<(String, bool)> = roots.iter().map(|p| (p.clone(), true)).collect();
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    while let Some((path, root)) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(bytes) = src.read(&path) else {
            if root {
                return Err(ManifestError::Missing(path));
            }
            skipped.push(path);
            continue;
        };
        if !valid_path(&path) {
            return Err(ManifestError::Path(path));
        }
        if files.len() >= lim.max_files {
            return Err(ManifestError::TooManyFiles(files.len() + 1, lim.max_files));
        }
        let size = u32::try_from(bytes.len()).map_err(|_| ManifestError::FileTooBig(path.clone(), u32::MAX, lim.max_file))?;
        for child in expand(&path, &bytes) {
            queue.push_back((child, false));
        }
        files.push(ManifestFile { sha256: Hash::of(&bytes), size, path });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest = Manifest { version: MANIFEST_VERSION, description, files };
    manifest.validate(lim)?;
    Ok(Built { manifest, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src() -> BTreeMap<String, Vec<u8>> {
        let mut m = BTreeMap::new();
        m.insert("chara/a/x.mdl".to_string(), vec![6, 0, 0, 1, 1, 2, 3]);
        m.insert("chara/a/x.mtrl".to_string(), b"tex:chara/a/x.tex tex:chara/a/missing.tex".to_vec());
        m.insert("chara/a/x.tex".to_string(), vec![9; 100]);
        m
    }

    fn expand(_p: &str, b: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(b).split(' ').filter_map(|s| s.strip_prefix("tex:").map(String::from)).collect()
    }

    #[test]
    fn closure_is_walked_sorted_and_deduplicated() {
        let roots = vec!["chara/a/x.mtrl".to_string(), "chara/a/x.mdl".to_string(), "chara/a/x.mtrl".to_string()];
        let b = build_manifest("{}".into(), &roots, &src(), &expand, &Limits::default()).unwrap();
        let paths: Vec<&str> = b.manifest.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["chara/a/x.mdl", "chara/a/x.mtrl", "chara/a/x.tex"]);
        assert_eq!(b.skipped, ["chara/a/missing.tex"]);
        let again = build_manifest("{}".into(), &[roots[1].clone(), roots[0].clone()], &src(), &expand, &Limits::default()).unwrap();
        assert_eq!(b.manifest.id(), again.manifest.id(), "the id does not depend on the order of the roots");
    }

    #[test]
    fn a_missing_root_is_an_error() {
        let e = build_manifest(String::new(), &["chara/a/none.mdl".to_string()], &src(), &expand, &Limits::default()).unwrap_err();
        assert_eq!(e, ManifestError::Missing("chara/a/none.mdl".into()));
    }

    #[test]
    fn validation_refuses_what_it_should() {
        let ok = build_manifest(String::new(), &["chara/a/x.mdl".to_string()], &src(), &expand, &Limits::default()).unwrap().manifest;
        let lim = Limits::default();
        let mut m = ok.clone();
        m.files[0].path = "chara/a/x.exe".into();
        assert!(matches!(m.validate(&lim), Err(ManifestError::Path(_))));
        let mut m = ok.clone();
        m.files[0].size = lim.max_file + 1;
        assert!(matches!(m.validate(&lim), Err(ManifestError::FileTooBig(..))));
        let mut m = ok.clone();
        m.files.push(m.files[0].clone());
        assert!(matches!(m.validate(&lim), Err(ManifestError::NotCanonical(_))));
        let mut m = ok.clone();
        m.description = "x".repeat(lim.max_description + 1);
        assert!(matches!(m.validate(&lim), Err(ManifestError::Description(..))));
        let mut m = ok;
        m.version = 9;
        assert_eq!(m.validate(&lim), Err(ManifestError::Version(9)));
    }
}
