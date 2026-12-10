//! The white list of file types an appearance may carry, and the checks made on them before anything is stored or parsed.
//! Nothing executable is in the list. The magic numbers were read on the files of two real characters
//! (docs/tech/skin-share.md section 1); a type without a stable magic is checked by size only.

use crate::skinprofile::SkinKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FileKind {
    Mdl,
    Mtrl,
    Tex,
    Sklb,
    Pap,
    Imc,
    Eid,
    Atch,
    Wtd,
    Pbd,
    Cmp,
    Eqp,
    Est,
    Stm,
}

impl FileKind {
    pub const ALL: [FileKind; 14] = [
        FileKind::Mdl,
        FileKind::Mtrl,
        FileKind::Tex,
        FileKind::Sklb,
        FileKind::Pap,
        FileKind::Imc,
        FileKind::Eid,
        FileKind::Atch,
        FileKind::Wtd,
        FileKind::Pbd,
        FileKind::Cmp,
        FileKind::Eqp,
        FileKind::Est,
        FileKind::Stm,
    ];

    pub fn ext(self) -> &'static str {
        match self {
            FileKind::Mdl => "mdl",
            FileKind::Mtrl => "mtrl",
            FileKind::Tex => "tex",
            FileKind::Sklb => "sklb",
            FileKind::Pap => "pap",
            FileKind::Imc => "imc",
            FileKind::Eid => "eid",
            FileKind::Atch => "atch",
            FileKind::Wtd => "wtd",
            FileKind::Pbd => "pbd",
            FileKind::Cmp => "cmp",
            FileKind::Eqp => "eqp",
            FileKind::Est => "est",
            FileKind::Stm => "stm",
        }
    }

    pub fn from_ext(ext: &str) -> Option<FileKind> {
        FileKind::ALL.into_iter().find(|k| k.ext() == ext)
    }

    /// The kind of a logical path, by its extension (lowercase only).
    pub fn of_path(path: &str) -> Option<FileKind> {
        FileKind::from_ext(path.rsplit_once('.')?.1)
    }

    /// Largest size accepted for one file of this kind (the biggest file measured is a 2.7 MiB texture; models stay under 1 MiB).
    pub fn max_size(self) -> u32 {
        match self {
            FileKind::Tex | FileKind::Mdl => 8 << 20,
            FileKind::Sklb | FileKind::Pap | FileKind::Cmp | FileKind::Stm | FileKind::Pbd | FileKind::Atch => 2 << 20,
            _ => 1 << 20,
        }
    }

    /// Does the start of the file look like its kind? `head` = the first bytes (at least 8 when the file has them).
    pub fn magic_ok(self, head: &[u8]) -> bool {
        match self {
            FileKind::Sklb => head.starts_with(b"blks"),
            FileKind::Pap => head.starts_with(b"pap "),
            FileKind::Eid => head.starts_with(b"die\0"),
            FileKind::Stm => head.starts_with(b"MS"),
            // u32 LE version 0x0100_0005 .. 0x0100_0009 (the files read have 6)
            FileKind::Mdl => head.len() >= 4 && head[1] == 0 && head[2] == 0 && head[3] == 1 && (3..=9).contains(&head[0]),
            // u32 LE version 0x0101_0000 .. 0x0103_0000 (the files read have 0x0103_0000)
            FileKind::Mtrl => head.len() >= 4 && head[0] == 0 && head[1] == 0 && head[3] == 1 && (1..=3).contains(&head[2]),
            _ => true,
        }
    }
}

/// The kind of one file of either profile: the game's own formats (first profile) or a converted skin's (second profile,
/// `skinprofile.rs`). On the wire (the Worker's `kind`) it is the lowercase extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BlobKind {
    Game(FileKind),
    Skin(SkinKind),
}

impl From<FileKind> for BlobKind {
    fn from(k: FileKind) -> BlobKind {
        BlobKind::Game(k)
    }
}

impl From<SkinKind> for BlobKind {
    fn from(k: SkinKind) -> BlobKind {
        BlobKind::Skin(k)
    }
}

impl BlobKind {
    pub fn ext(self) -> &'static str {
        match self {
            BlobKind::Game(k) => k.ext(),
            BlobKind::Skin(k) => k.ext(),
        }
    }

    pub fn from_ext(ext: &str) -> Option<BlobKind> {
        FileKind::from_ext(ext).map(BlobKind::Game).or_else(|| SkinKind::ALL.into_iter().find(|k| k.ext() == ext).map(BlobKind::Skin))
    }

    /// By the extension of a path (lowercase only; the extensions of the two profiles never collide).
    pub fn of_path(path: &str) -> Option<BlobKind> {
        BlobKind::from_ext(path.rsplit_once('.')?.1)
    }

    pub fn max_size(self) -> u32 {
        match self {
            BlobKind::Game(k) => k.max_size(),
            BlobKind::Skin(k) => k.max_size(),
        }
    }

    pub fn magic_ok(self, head: &[u8]) -> bool {
        match self {
            BlobKind::Game(k) => k.magic_ok(head),
            BlobKind::Skin(k) => k.magic_ok(head),
        }
    }

    pub fn is_skin(self) -> bool {
        matches!(self, BlobKind::Skin(_))
    }
}

impl Serialize for BlobKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.ext())
    }
}

impl<'de> Deserialize<'de> for BlobKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<BlobKind, D::Error> {
        let s = String::deserialize(d)?;
        BlobKind::from_ext(&s).ok_or_else(|| serde::de::Error::custom("unknown file kind"))
    }
}

/// A logical path is the game's own file path: lowercase ASCII, under `chara/`, no `..`, no empty segment, a white-listed extension.
pub fn valid_path(path: &str) -> bool {
    path.len() <= 160
        && path.starts_with("chara/")
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with('.'))
        && path.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'/' | b'-'))
        && FileKind::of_path(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_the_games_and_nothing_else() {
        assert!(valid_path("chara/human/c0101/obj/body/b0001/model/c0101b0001_top.mdl"));
        for bad in ["/etc/x.mdl", "chara/../x.mdl", "chara//x.mdl", "chara/x.exe", "chara/x.MDL", "other/x.mdl", "chara/a b.mdl", "chara/.hidden.mdl", "chara/x", "chara/x.dll"] {
            assert!(!valid_path(bad), "{bad}");
        }
        assert!(!valid_path(&format!("chara/{}.mdl", "a".repeat(200))));
    }

    #[test]
    fn magic_numbers_of_the_measured_files() {
        assert!(FileKind::Sklb.magic_ok(&[0x62, 0x6c, 0x6b, 0x73, 0x30, 0x30, 0x32, 0x31]));
        assert!(FileKind::Pap.magic_ok(&[0x70, 0x61, 0x70, 0x20, 1, 0, 2, 0]));
        assert!(FileKind::Eid.magic_ok(&[0x64, 0x69, 0x65, 0, 0x32, 0x31, 0x30, 0x31]));
        assert!(FileKind::Stm.magic_ok(&[0x4d, 0x53, 1, 1]));
        assert!(FileKind::Mdl.magic_ok(&[6, 0, 0, 1, 0x98, 1, 0, 0]));
        assert!(FileKind::Mtrl.magic_ok(&[0, 0, 3, 1, 0, 2, 0, 0]));
        assert!(!FileKind::Mdl.magic_ok(b"MZ\x90\0"), "an executable is not a model");
        assert!(!FileKind::Sklb.magic_ok(b"MZ\x90\0"));
        assert!(!FileKind::Mtrl.magic_ok(b""));
    }
}
