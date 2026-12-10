//! Sharing of custom character appearances in multiplayer (docs/tech/skin-share.md). No Bevy, no clock, no thread: builds for wasm32.
//!
//! Wired into the session (`crates/session`) and the app (`crates/app/src/game/skinshare`): docs/tech/skin-share.md.

pub mod book;
pub mod cache;
pub mod guard;
pub mod hash;
pub mod http;
pub mod kind;
pub mod lru;
pub mod manifest;
pub mod memserver;
pub mod msg;
pub mod packindex;
pub mod resolve;
pub mod skinload;
pub mod skinprofile;
pub mod transfer;
pub mod transport;
pub mod unpack;

pub use book::{displayed, FlagReport, HostBook, Out, Shown};
pub use cache::{BlobStore, CacheError, LruCache, MemStore};
#[cfg(not(target_arch = "wasm32"))]
pub use cache::FsStore;
pub use hash::Hash;
pub use kind::{valid_path, BlobKind, FileKind};
pub use manifest::{build_manifest, AppearanceKind, Built, FileSource, KindTag, Manifest, ManifestError, ManifestFile, MANIFEST_VERSION};
pub use msg::{decode, encode, parse_capability, with_capability, Decoded, RefuseReason, SkinMsg, CAPABILITY};
pub use transfer::{announce_allowed, Downloader, Progress, TransferState, Uploader};
pub use transport::{Chunk, PlanFile, PlanMode, PlanReply, PlanRequest, SkinError, SkinTransport};

/// Version of the plan request the Worker and this crate speak.
pub const FRAME_PROTOCOL: u16 = 1;
/// Total cap of the server cache, all sessions together (the owner's decision).
pub const SERVER_CAP: u64 = 2 << 30;
/// Default cap of the local disk cache (a setting).
pub const LOCAL_CAP_DEFAULT: u64 = 1 << 30;

/// What an appearance may weigh. The server and the host apply the same numbers (`SKIN_*` settings of the Worker).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_file: u32,
    pub max_files: usize,
    pub max_appearance: u64,
    pub max_description: usize,
    /// Extra room of an 8.0 appearance for the files a hosted pack serves (not sent by the player, so not part of the send caps above):
    /// files and bytes, added to `max_files` / `max_appearance` for the manifest check. TO VALIDATE BY THE USER (docs/tech/skin-share.md 15.5).
    pub hosted_files: usize,
    pub hosted_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_file: 8 << 20, max_files: 400, max_appearance: 64 << 20, max_description: 16 << 10, hosted_files: HOSTED_FILES, hosted_bytes: HOSTED_BYTES }
    }
}

/// Download ceiling for the files served from a hosted pack, per appearance (proposed from the measure of docs/tech/skin-share.md 15.5).
/// Measured (a Hyur character with an 8.0 face and body texture): 13 files, 2.6 MiB; proposed ceiling = 10 times that (TO VALIDATE).
pub const HOSTED_FILES: usize = 128;
pub const HOSTED_BYTES: u64 = 32 << 20;

impl Limits {
    /// The limits that apply to a manifest of this announced kind: an 8.0 appearance may add files a hosted pack serves.
    pub fn for_kind(&self, kind: AppearanceKind) -> Limits {
        match kind {
            AppearanceKind::Game80 => Limits { max_files: self.max_files + self.hosted_files, max_appearance: self.max_appearance + self.hosted_bytes, ..self.clone() },
            _ => self.clone(),
        }
    }
}
