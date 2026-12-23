//! Readers for the game's native file formats, read from a pack's `game/` directory.
//!
//! Scope (PLAN.md, "crates/xivformats"; docs/tech/xivformats.md): AVFX, TEX/ATEX, MDL, MTRL, EID, IMC, a small
//! glTF reader, the Meddle player export loader, and the animation formats: SKLB, PAP (Havok tagfile, skeletons,
//! spline-compressed clips, pose sampling in [`anim`]) and TMB action timelines; level files: LGB layouts and SGB
//! shared groups ([`layer`], [`lgb`], [`sgb`]) and the `.amb` SH ambient ([`amb`]); `.scd` sound files ([`scd`]: sound list,
//! Ogg Vorbis extraction, MS-ADPCM decoding); the dyes of a character ([`stain`] sheet, [`stm`] templates, [`dye`] applied to a
//! material's colour table). The parsing code only sees byte slices, so it builds for
//! `wasm32-unknown-unknown`; the bytes come from a [`source::GameSource`] (a directory on native, memory in the browser
//! and in tests).
//!
//! Every reader keeps what it does not interpret: AVFX keeps the whole chunk tree (unknown tags as raw bytes, padding
//! included) and can write it back byte for byte; TEX keeps the header and every mip level as stored; MDL keeps the
//! whole file and every table entry with its padding; MTRL keeps offsets, flags, the raw data set and sampler padding;
//! EID keeps each record's bytes; the Meddle loader keeps the blob and glTF JSON.

pub mod amb;
pub mod anim;
pub mod appearance;
pub mod avfx;
mod bc7;
pub mod bytes;
pub mod chara;
pub mod chara_dat;
pub mod chara_ext;
pub mod chara_face;
pub mod chara_legacy;
pub mod chara_files;
pub mod cmp;
pub mod creator;
pub mod dye;
mod cursor;
pub mod eid;
pub mod eqp;
pub mod est;
pub mod excel;
pub mod envb;
pub mod face_shapes;
pub mod fdt;
pub mod glamourer;
pub mod gmp;
pub mod gltf;
pub mod havok;
pub mod imc;
pub mod items;
pub mod layer;
pub mod lgb;
pub mod library;
pub mod look_design;
pub mod mdl;
pub mod meddle;
pub mod meddle_look;
pub mod mtrl;
pub mod obsb;
pub mod pap;
pub mod pbd;
pub mod replay_looks;
pub mod robust;
pub mod scd;
pub mod sgb;
pub mod sklb;
pub mod source;
pub mod stain;
pub mod spm;
pub mod stm;
pub mod svb;
pub mod tex;
pub mod tmb;
pub mod uld;
pub mod wardrobe;
pub mod weapon;

pub use source::{GameSource, MemSource};
#[cfg(not(target_arch = "wasm32"))]
pub use source::DirSource;

/// Errors of every reader in this crate.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    /// The source has no file at this game path.
    #[error("game file not found: {0}")]
    NotFound(String),
    /// The source failed to read the file (I/O error text).
    #[error("cannot read {path}: {message}")]
    Io { path: String, message: String },
    /// The bytes do not follow the format.
    #[error("invalid {format} data: {message}")]
    Invalid { format: &'static str, message: String },
    /// A valid file uses something this reader does not handle yet (for example a texture format without a CPU decoder).
    #[error("unsupported {format} feature: {message}")]
    Unsupported { format: &'static str, message: String },
}

impl FormatError {
    pub(crate) fn invalid(format: &'static str, message: impl Into<String>) -> Self {
        FormatError::Invalid { format, message: message.into() }
    }
    pub(crate) fn unsupported(format: &'static str, message: impl Into<String>) -> Self {
        FormatError::Unsupported { format, message: message.into() }
    }
}

pub type Result<T> = std::result::Result<T, FormatError>;
