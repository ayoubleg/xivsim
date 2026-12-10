//! The link to the cache server, abstract: three calls (what does the server have, send a file, read a file). The real one
//! is HTTP to the Worker (`cloudflare/src/skinshare.js`, routes in docs/tech/skin-share.md section 2); [`crate::memserver`] is
//! the in-memory one the tests use. The request and reply types are the JSON of the Worker's `/skin/plan`.

use crate::hash::Hash;
use crate::kind::BlobKind;
use crate::unpack::Codec;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanMode {
    /// I will send what is missing: reserve room for it.
    Put,
    /// I only want to read: which of these are there?
    Get,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanFile {
    pub hash: Hash,
    pub size: u32,
    /// of either profile: the lowercase extension on the wire (`mdl`, `tex`, ..., `glb`, `png`, `json`, `toml`)
    pub kind: BlobKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRequest {
    pub v: u16,
    pub mode: PlanMode,
    pub files: Vec<PlanFile>,
    /// The announced type and version of the appearance these files belong to (docs/tech/skin-share.md section 15.5): the server
    /// checks it against the file types, journals it, and may refuse a type it does not serve. `None` = not said (an older program).
    #[serde(default)]
    pub kind: Option<crate::manifest::KindTag>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanReply {
    /// on the server, readable now
    pub have: Vec<Hash>,
    /// `Put` only: send these (room is reserved)
    pub upload: Vec<Hash>,
    /// somebody else is sending these right now: ask again in a moment
    pub wait: Vec<Hash>,
    /// `Get` only: not on the server at all (never sent, or evicted)
    pub missing: Vec<Hash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub bytes: Vec<u8>,
    /// full (decoded) size of the file
    pub total: u64,
    /// `Stored`: `bytes` are file bytes from the asked offset. `Zstd`: a file served from a hosted pack as the archive holds it
    /// (`x-skin-codec`): `bytes` are the WHOLE compressed frame (offset 0 only), `total` the decoded size the server announced;
    /// the downloader decodes it with [`crate::unpack::unpack`] under the manifest's own size, never the server's.
    pub codec: Codec,
}

impl Chunk {
    pub fn plain(bytes: Vec<u8>, total: u64) -> Chunk {
        Chunk { bytes, total, codec: Codec::Stored }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkinError {
    #[error("the link is down")]
    Offline,
    /// the request of this call is in flight (a browser `fetch` answers later): the caller steps again, nothing is wrong
    #[error("the answer has not arrived yet")]
    Pending,
    #[error("too many requests")]
    RateLimited,
    #[error("the server cache is full of files in use")]
    QuotaFull,
    #[error("upload quota reached ({0})")]
    QuotaExceeded(&'static str),
    #[error("file or appearance too big")]
    TooBig,
    #[error("file type not allowed")]
    BadType,
    #[error("the bytes do not match their hash")]
    BadHash,
    #[error("not found")]
    NotFound,
    /// the server has the sharing switched off, or the session is not alive there: nobody shares, the default characters show, no error is shown
    #[error("sharing is not available on this server")]
    Disabled,
    #[error("refused: {0}")]
    Refused(String),
    #[error("malformed answer")]
    Malformed,
    #[error("storage: {0}")]
    Storage(String),
}

impl SkinError {
    /// A cut or a limit that goes away by itself: the transfer pauses and tries again instead of failing.
    pub fn retryable(&self) -> bool {
        matches!(self, SkinError::Offline | SkinError::Pending | SkinError::RateLimited | SkinError::QuotaFull)
    }
}

pub trait SkinTransport {
    fn plan(&mut self, req: &PlanRequest) -> Result<PlanReply, SkinError>;
    /// Sends one whole file (it must have been granted by a `Put` plan). A cut leaves nothing on the server.
    fn put(&mut self, hash: &Hash, bytes: &[u8]) -> Result<(), SkinError>;
    /// Reads at most `max` bytes of a file from `offset`; fewer when the link is cut (the caller resumes from what it has).
    fn get(&mut self, hash: &Hash, offset: u64, max: usize) -> Result<Chunk, SkinError>;
}
