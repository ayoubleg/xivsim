//! Conformity of what a stranger sends, and what happens to a sender who breaks the rules (docs/tech/skin-share.md section 7).
//!
//! [`check_file`] decides on ONE received file, before it is stored, served or read: size against the announcement, extension,
//! magic of the format, executable / archive magic, hash, then the bounded reader of the format (an [`Analyzer`], provided by
//! the app from `xivformats`) which must explain the whole file. [`Ledger`] turns violations into the graduated answer:
//! shoot (the skin is rejected), flag (a journal event for the host), ban (no more skins for a while).
//! A cut link is NOT a violation: a body shorter than announced is [`Verdict::Transport`].
//! Nothing here executes, loads or writes anything; no clock, no thread, no network (builds for wasm32).

use crate::hash::Hash;
use crate::kind::{valid_path, FileKind};
use crate::manifest::Manifest;
use crate::transport::SkinError;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Why a file or a manifest does not conform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Reason {
    /// the announced size is over the limit of its kind or of the file cap
    TooBigAnnounced,
    /// the stream is longer than the announcement
    LargerThanAnnounced,
    /// the extension is not in the white list
    BadExtension,
    /// the start of the file is not the one of its format
    BadMagic,
    /// the bounded reader of the format refused the file
    ParseFailed,
    /// the bytes do not hash to the announced hash (right length)
    HashMismatch,
    /// the path is not a normalised character path
    BadPath,
    /// executable code or a script, whatever the extension
    Executable,
    /// a container (zip, 7z, rar, cab, gzip, ...)
    Archive,
    /// bytes after the logical end of a valid file
    TrailingData,
    /// the extra bytes carry an executable or archive magic
    TrailingExecutable,
    /// a file or a hash the announced manifest does not name
    Unreferenced,
    /// the manifest names paths that are not character paths
    NotCharacterPath,
    /// a decompression bomb (the declared size of the output is far over the input)
    Bomb,
    /// many unrelated files sent: the storage is used as a drop box
    DropBox,
}

impl Reason {
    /// Cases that are never an accident: ban at once, no counter.
    pub fn malicious(self) -> bool {
        matches!(
            self,
            Reason::LargerThanAnnounced
                | Reason::BadPath
                | Reason::Executable
                | Reason::Archive
                | Reason::TrailingExecutable
                | Reason::Unreferenced
                | Reason::NotCharacterPath
                | Reason::Bomb
                | Reason::DropBox
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub reason: Reason,
    pub detail: String,
}

impl Violation {
    fn new(reason: Reason, detail: impl Into<String>) -> Violation {
        Violation { reason, detail: detail.into() }
    }
}

/// Result of a check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    /// the body is shorter than announced (a cut link): retry, count nothing
    Transport,
    Violation(Violation),
}

/// The transport errors never sanction anyone: only the content does.
pub fn is_transport_fault(e: &SkinError) -> bool {
    matches!(e, SkinError::Offline | SkinError::Pending | SkinError::Disabled | SkinError::RateLimited | SkinError::QuotaFull | SkinError::Storage(_) | SkinError::Malformed)
}

/// The full reader of a format (from `xivformats`, in the app): how many bytes of the file the format explains.
pub trait Analyzer {
    fn analyze(&self, kind: FileKind, bytes: &[u8]) -> Result<usize, String>;
}

/// An analyzer that explains the whole file (tests, and the server side where no full reader runs).
pub struct Trusting;
impl Analyzer for Trusting {
    fn analyze(&self, _kind: FileKind, bytes: &[u8]) -> Result<usize, String> {
        Ok(bytes.len())
    }
}

/// Alignment slack allowed after the logical end of a file (padding to 16 bytes, game files are padded further for some types).
pub const TRAILING_TOLERANCE: usize = 64;

/// What an executable or a container looks like at its start. Checked on the content whatever the announced extension.
pub fn hostile_magic(b: &[u8]) -> Option<Reason> {
    let s = |p: &[u8]| b.starts_with(p);
    if s(b"MZ") || s(b"\x7fELF") || s(&[0xCA, 0xFE, 0xBA, 0xBE]) || s(&[0xFE, 0xED, 0xFA, 0xCE]) || s(&[0xFE, 0xED, 0xFA, 0xCF]) || s(&[0xCE, 0xFA, 0xED, 0xFE]) || s(&[0xCF, 0xFA, 0xED, 0xFE]) || s(b"#!") || s(b"\0asm") || s(&[0x4C, 0, 0, 0, 1, 0x14, 2, 0]) {
        return Some(Reason::Executable);
    }
    if s(b"PK\x03\x04") || s(b"PK\x05\x06") || s(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) || s(b"Rar!") || s(b"MSCF") || s(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) || s(&[0x1F, 0x8B]) || s(b"BZh") || s(&[0xFD, b'7', b'z', b'X', b'Z', 0]) || s(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Some(Reason::Archive);
    }
    None
}

/// Checks one received file against what was announced (`size`, `hash`, `path` of the manifest) and the format.
pub fn check_file(path: &str, size: u32, hash: &Hash, bytes: &[u8], analyzer: &dyn Analyzer) -> Verdict {
    use Verdict::{Ok as Fine, Violation as V};
    if !valid_path(path) {
        let r = if FileKind::of_path(path).is_none() && path.starts_with("chara/") { Reason::BadExtension } else { Reason::BadPath };
        return V(Violation::new(r, path));
    }
    let Some(kind) = FileKind::of_path(path) else { return V(Violation::new(Reason::BadExtension, path)) };
    if size > kind.max_size() {
        return V(Violation::new(Reason::TooBigAnnounced, format!("{path}: announced {size}")));
    }
    if bytes.len() as u64 > size as u64 {
        return V(Violation::new(Reason::LargerThanAnnounced, format!("{path}: {} bytes for {size} announced", bytes.len())));
    }
    if (bytes.len() as u64) < size as u64 {
        return Verdict::Transport;
    }
    if let Some(r) = hostile_magic(bytes) {
        return V(Violation::new(r, path));
    }
    if Hash::of(bytes) != *hash {
        return V(Violation::new(Reason::HashMismatch, path));
    }
    if !kind.magic_ok(&bytes[..bytes.len().min(8)]) {
        return V(Violation::new(Reason::BadMagic, path));
    }
    match analyzer.analyze(kind, bytes) {
        Err(e) => V(Violation::new(Reason::ParseFailed, format!("{path}: {e}"))),
        Ok(used) if used > bytes.len() => V(Violation::new(Reason::ParseFailed, format!("{path}: reader claims {used} of {}", bytes.len()))),
        Ok(used) if bytes.len() - used > TRAILING_TOLERANCE => {
            let extra = &bytes[used..];
            // an executable or a container hidden after a valid file, anywhere in the surplus (it is refused either way: this only names it)
            let hidden = (0..extra.len()).any(|o| hostile_magic(&extra[o..]).is_some());
            V(Violation::new(if hidden { Reason::TrailingExecutable } else { Reason::TrailingData }, format!("{path}: {} extra bytes", extra.len())))
        }
        Ok(_) => Fine,
    }
}

/// Checks an announced manifest as a whole, by its profile: the game's character files or a converted skin.
pub fn check_announced(m: &Manifest) -> Verdict {
    if m.is_skin() {
        crate::skinprofile::check_skin_manifest(m)
    } else {
        check_manifest(m)
    }
}

/// Checks an announced manifest of the FIRST profile (the game's own files): character paths only, no repeated hash under two sizes.
pub fn check_manifest(m: &Manifest) -> Verdict {
    for f in &m.files {
        if !valid_path(&f.path) {
            return Verdict::Violation(Violation::new(if f.path.starts_with("chara/") { Reason::BadPath } else { Reason::NotCharacterPath }, f.path.clone()));
        }
    }
    let mut sizes: BTreeMap<Hash, u32> = BTreeMap::new();
    for f in &m.files {
        if sizes.insert(f.sha256, f.size).is_some_and(|s| s != f.size) {
            return Verdict::Violation(Violation::new(Reason::Unreferenced, "one hash announced with two sizes"));
        }
    }
    Verdict::Ok
}

/// A file offered for upload must be named by the manifest the player announced.
pub fn check_referenced(m: &Manifest, hash: &Hash) -> Verdict {
    if m.files.iter().any(|f| f.sha256 == *hash) {
        Verdict::Ok
    } else {
        Verdict::Violation(Violation::new(Reason::Unreferenced, "hash not in the announced manifest"))
    }
}

// ---- sanctions --------------------------------------------------------------------------------------------------------

/// Who is sanctioned: a salted digest of the keys the server sees (never an address in clear). See the doc for what a
/// sender can change to start again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity(pub [u8; 16]);

impl Identity {
    /// `salt` is a server secret; `parts` = the stable keys (installation id of the client, session token of the site, a digest of the address).
    pub fn derive(salt: &[u8], parts: &[&[u8]]) -> Identity {
        let mut h = Sha256::new();
        h.update(salt);
        for p in parts {
            h.update((p.len() as u32).to_le_bytes());
            h.update(p);
        }
        let d = h.finalize();
        Identity(d[..16].try_into().unwrap())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// non-conformities (not malicious) before a ban
    pub ban_after: u32,
    /// length of a ban, seconds
    pub ban_secs: u64,
    /// strikes older than this are forgotten, seconds
    pub memory_secs: u64,
    /// distinct unreferenced uploads before the drop-box ban
    pub drop_box_after: u32,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { ban_after: 3, ban_secs: 24 * 3600, memory_secs: 7 * 24 * 3600, drop_box_after: 3 }
    }
}

/// One journal line for the server and the host's interface: who (digest), what (hash), why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    pub who: Identity,
    pub hash: Option<Hash>,
    pub reason: Reason,
    pub detail: String,
    pub at: u64,
}

/// The answer to one violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sanction {
    /// (a) the skin is rejected and purged, the player shows the default character to everybody
    pub shoot: bool,
    /// (b) the event to journal and show to the host
    pub flag: Flag,
    /// (c) banned until this second, if the case or the counter says so
    pub banned_until: Option<u64>,
    pub strikes: u32,
}

#[derive(Default)]
pub struct Ledger {
    pub policy: Policy,
    strikes: HashMap<Identity, Vec<u64>>,
    bans: HashMap<Identity, u64>,
    stray: HashMap<Identity, BTreeSet<Hash>>,
    /// every flag, oldest first
    pub journal: Vec<Flag>,
}

impl Ledger {
    pub fn new(policy: Policy) -> Ledger {
        Ledger { policy, ..Default::default() }
    }

    pub fn is_banned(&self, who: &Identity, now: u64) -> bool {
        self.bans.get(who).is_some_and(|&t| t > now)
    }

    /// Records a violation. Always shoots and flags; bans at once for a malicious case, or at the N-th non-conformity.
    pub fn report(&mut self, who: Identity, v: &Violation, hash: Option<Hash>, now: u64) -> Sanction {
        let mem = self.policy.memory_secs;
        let list = self.strikes.entry(who).or_default();
        list.retain(|&t| now.saturating_sub(t) < mem);
        list.push(now);
        let strikes = list.len() as u32;
        let ban = v.reason.malicious() || strikes >= self.policy.ban_after;
        let banned_until = ban.then(|| now + self.policy.ban_secs);
        if let Some(t) = banned_until {
            self.bans.insert(who, t);
        }
        let flag = Flag { who, hash, reason: v.reason, detail: v.detail.clone(), at: now };
        self.journal.push(flag.clone());
        Sanction { shoot: true, flag, banned_until, strikes }
    }

    /// A hash sent that the announced manifest does not name; the third distinct one is a drop box (ban), the first ones are refused and flagged.
    pub fn report_stray(&mut self, who: Identity, hash: Hash, now: u64) -> Sanction {
        let n = {
            let s = self.stray.entry(who).or_default();
            s.insert(hash);
            s.len() as u32
        };
        let reason = if n >= self.policy.drop_box_after { Reason::DropBox } else { Reason::Unreferenced };
        let v = Violation { reason, detail: format!("{n} unreferenced hashes") };
        self.report(who, &v, Some(hash), now)
    }
}

/// What the receiving client removes when a skin is shot: every blob of the manifest from its local cache.
pub fn purge<S: crate::cache::BlobStore>(cache: &mut crate::cache::LruCache<S>, m: &Manifest) -> usize {
    let mut n = 0;
    for h in m.blobs().into_keys() {
        if cache.forget(&h) {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{LruCache, MemStore};
    use crate::manifest::{ManifestFile, MANIFEST_VERSION};

    fn mdl(len: usize) -> Vec<u8> {
        let mut b = vec![7u8; len];
        b[..4].copy_from_slice(&[6, 0, 0, 1]);
        b
    }
    const P: &str = "chara/human/c0101/obj/body/b0001/model/c0101b0001_top.mdl";

    fn check(path: &str, announced: u32, bytes: &[u8]) -> Verdict {
        check_file(path, announced, &Hash::of(bytes), bytes, &Trusting)
    }
    fn reason(v: Verdict) -> Reason {
        match v {
            Verdict::Violation(v) => v.reason,
            o => panic!("{o:?}"),
        }
    }

    struct Strict(usize);
    impl Analyzer for Strict {
        fn analyze(&self, _k: FileKind, b: &[u8]) -> Result<usize, String> {
            if b.len() < self.0 { Err("too short".into()) } else { Ok(self.0) }
        }
    }

    #[test]
    fn a_conforming_file_passes() {
        let b = mdl(100);
        assert_eq!(check(P, 100, &b), Verdict::Ok);
    }

    #[test]
    fn announced_too_big_and_bigger_than_announced() {
        let b = mdl(100);
        assert_eq!(reason(check(P, 9 << 20, &b)), Reason::TooBigAnnounced);
        assert_eq!(reason(check(P, 50, &b)), Reason::LargerThanAnnounced);
        assert!(Reason::LargerThanAnnounced.malicious() && !Reason::TooBigAnnounced.malicious());
    }

    #[test]
    fn wrong_extension_magic_hash_and_path() {
        let b = mdl(100);
        assert_eq!(reason(check("chara/human/x.exe", 100, &b)), Reason::BadExtension);
        assert_eq!(reason(check("chara/../x.mdl", 100, &b)), Reason::BadPath);
        assert_eq!(reason(check("/etc/x.mdl", 100, &b)), Reason::BadPath);
        let mut notmdl = vec![9u8; 100];
        notmdl[0] = 1;
        assert_eq!(reason(check(P, 100, &notmdl)), Reason::BadMagic);
        assert_eq!(reason(check_file(P, 100, &Hash::of(b"other"), &b, &Trusting)), Reason::HashMismatch);
    }

    #[test]
    fn analysis_errors_are_refused() {
        let b = mdl(100);
        assert_eq!(reason(check_file(P, 100, &Hash::of(&b), &b, &Strict(500))), Reason::ParseFailed);
    }

    #[test]
    fn a_cut_link_is_not_a_violation() {
        let b = mdl(100);
        assert_eq!(check_file(P, 100, &Hash::of(&b), &b[..60], &Trusting), Verdict::Transport);
        for e in [SkinError::Offline, SkinError::RateLimited, SkinError::QuotaFull] {
            assert!(is_transport_fault(&e));
        }
        assert!(!is_transport_fault(&SkinError::BadType));
    }

    #[test]
    fn a_renamed_executable_or_archive_is_malicious() {
        let mut pe = b"MZ\x90\0\x03".to_vec();
        pe.resize(300, 0);
        let tex = "chara/human/c0101/obj/face/f0001/texture/a_n.tex";
        assert_eq!(reason(check(tex, 300, &pe)), Reason::Executable);
        let mut zip = b"PK\x03\x04".to_vec();
        zip.resize(300, 0);
        assert_eq!(reason(check(tex, 300, &zip)), Reason::Archive);
        assert!(Reason::Executable.malicious() && Reason::Archive.malicious());
        let mut sh = b"#!/bin/sh\n".to_vec();
        sh.resize(300, 0);
        assert_eq!(reason(check(tex, 300, &sh)), Reason::Executable);
    }

    #[test]
    fn data_after_the_end_of_a_valid_file() {
        let mut b = mdl(200);
        // the reader explains 100 bytes: 100 extra is over the tolerance
        assert_eq!(reason(check_file(P, 200, &Hash::of(&b), &b, &Strict(100))), Reason::TrailingData);
        assert!(!Reason::TrailingData.malicious());
        b[160..166].copy_from_slice(b"MZ\x90\0\0\0");
        assert_eq!(reason(check_file(P, 200, &Hash::of(&b), &b, &Strict(100))), Reason::TrailingExecutable);
        // padding within tolerance is fine
        let c = mdl(130);
        assert_eq!(check_file(P, 130, &Hash::of(&c), &c, &Strict(100)), Verdict::Ok);
    }

    fn manifest(paths: &[&str], b: &[u8]) -> Manifest {
        Manifest { version: MANIFEST_VERSION, description: String::new(), files: paths.iter().map(|p| ManifestFile { path: p.to_string(), size: b.len() as u32, sha256: Hash::of(b) }).collect() }
    }

    #[test]
    fn manifests_name_character_paths_and_uploads_name_manifest_hashes() {
        let b = mdl(100);
        assert_eq!(check_manifest(&manifest(&[P], &b)), Verdict::Ok);
        assert_eq!(reason(check_manifest(&manifest(&["exe/evil.mdl"], &b))), Reason::NotCharacterPath);
        assert_eq!(reason(check_manifest(&manifest(&["chara/../evil.mdl"], &b))), Reason::BadPath);
        let m = manifest(&[P], &b);
        assert_eq!(check_referenced(&m, &Hash::of(&b)), Verdict::Ok);
        assert_eq!(reason(check_referenced(&m, &Hash::of(b"loose"))), Reason::Unreferenced);
    }

    fn who(n: u8) -> Identity {
        Identity::derive(b"salt", &[&[n]])
    }

    #[test]
    fn graduated_sanctions_and_ban_after_n() {
        let mut l = Ledger::new(Policy { ban_after: 3, ban_secs: 100, ..Policy::default() });
        let v = Violation { reason: Reason::HashMismatch, detail: "x".into() };
        let a = l.report(who(1), &v, None, 10);
        assert!(a.shoot && a.banned_until.is_none() && a.strikes == 1);
        assert!(l.report(who(1), &v, None, 11).banned_until.is_none());
        let c = l.report(who(1), &v, None, 12);
        assert_eq!(c.banned_until, Some(112));
        assert!(l.is_banned(&who(1), 50) && !l.is_banned(&who(1), 113) && !l.is_banned(&who(2), 50));
        assert_eq!(l.journal.len(), 3);
        // strikes are forgotten after the memory window
        let mut l = Ledger::new(Policy { memory_secs: 100, ..Policy::default() });
        l.report(who(1), &v, None, 0);
        l.report(who(1), &v, None, 1);
        assert!(l.report(who(1), &v, None, 500).banned_until.is_none());
    }

    #[test]
    fn a_malicious_case_bans_at_once_and_a_drop_box_after_three_strays() {
        let mut l = Ledger::new(Policy::default());
        let v = Violation { reason: Reason::Executable, detail: String::new() };
        assert!(l.report(who(1), &v, None, 5).banned_until.is_some());
        // an upload nobody announced is malicious by itself; the third distinct one is named a drop box
        let mut l = Ledger::new(Policy { ban_after: 99, ..Policy::default() });
        assert!(l.report_stray(who(2), Hash::of(b"a"), 0).banned_until.is_some());
        l.report_stray(who(2), Hash::of(b"b"), 1);
        let s = l.report_stray(who(2), Hash::of(b"c"), 2);
        assert_eq!(s.flag.reason, Reason::DropBox);
    }

    #[test]
    fn identity_is_a_salted_digest() {
        assert_eq!(who(1), who(1));
        assert_ne!(who(1), Identity::derive(b"other", &[&[1]]));
        assert_ne!(Identity::derive(b"s", &[b"ab", b"c"]), Identity::derive(b"s", &[b"a", b"bc"]));
    }

    #[test]
    fn shooting_a_skin_purges_it_from_the_cache() {
        let b = mdl(100);
        let m = manifest(&[P], &b);
        let mut c = LruCache::open(MemStore::default(), 1 << 20);
        c.put(&Hash::of(&b), &b, 1).unwrap();
        assert_eq!(purge(&mut c, &m), 1);
        assert!(!c.contains(&Hash::of(&b)));
    }
}
