//! The two transfer machines. Neither blocks nor owns a thread: the caller calls `step` again and again (a frame, a timer) and reads
//! [`Progress`] for the screen. A cut link pauses the machine; the next `step` resumes it (a download from the byte it had, an upload
//! from the first file the server still lacks).

use crate::cache::{BlobStore, CacheError, LruCache};
use crate::guard::{check_file, Analyzer, Reason, Trusting, Verdict, Violation};
use crate::hash::Hash;
use crate::kind::BlobKind;
use crate::manifest::{FileSource, KindTag, Manifest};
use crate::skinprofile::{check_skin_file, may_share, Sharing, SkinContext};
use crate::unpack::{unpack, Codec, UnpackError};
use crate::transport::{PlanFile, PlanMode, PlanRequest, SkinError, SkinTransport};
use crate::FRAME_PROTOCOL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    /// asking the server what it has
    Planning,
    Transferring,
    /// somebody else is sending files this appearance needs (or the server lost them and the owner was asked again): step again later
    Waiting,
    /// the link dropped or a limit was hit: the next `step` retries
    Paused,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub state: TransferState,
    /// files of the appearance that are in place (already there counts)
    pub files_done: u32,
    pub files_total: u32,
    /// bytes moved by this machine / bytes it has to move (known after the first plan)
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: Option<String>,
    pub error: Option<SkinError>,
    /// download: files the server does not have (the session layer sends `Resend` for them)
    pub unavailable: Vec<Hash>,
}

impl Progress {
    fn new(m: &Manifest) -> Progress {
        Progress { state: TransferState::Planning, files_done: 0, files_total: m.files.len() as u32, bytes_done: 0, bytes_total: m.total_bytes(), current: None, error: None, unavailable: Vec::new() }
    }

    pub fn fraction(&self) -> f32 {
        if self.bytes_total == 0 {
            1.0
        } else {
            (self.bytes_done as f32 / self.bytes_total as f32).min(1.0)
        }
    }
}

fn plan_files(m: &Manifest, only: Option<&dyn Fn(&Hash) -> bool>) -> Vec<PlanFile> {
    let mut out: Vec<PlanFile> = Vec::new();
    for (hash, (size, kind)) in m.blobs() {
        if only.is_none_or(|f| f(&hash)) {
            out.push(PlanFile { hash, size, kind });
        }
    }
    out
}

/// May this manifest be announced and sent at all? The game's own files: yes. A converted skin: only when its author's manifest
/// says `SharingAllowed: true` (`skinprofile::may_share`); otherwise it stays on this machine and NOTHING is announced or sent.
/// `src` reads the files of the manifest (the skin's folder). Call it before any `Announce`.
pub fn announce_allowed(m: &Manifest, src: &dyn FileSource) -> Result<(), &'static str> {
    if !m.is_skin() {
        return Ok(());
    }
    match may_share(m, &|p| src.read(p)) {
        Sharing::Allowed => Ok(()),
        Sharing::LocalOnly(why) => Err(why),
    }
}

/// Sends the files of an appearance that the server does not have.
pub struct Uploader {
    manifest: Manifest,
    queue: Vec<(Hash, String)>,
    planned: bool,
    prog: Progress,
    sent: u64,
    /// a converted skin sends nothing until its sharing permission was read ([`Uploader::checked`])
    cleared: bool,
    /// the announced type and version, repeated in each plan so the server can check and journal it
    kind: Option<KindTag>,
    /// files of a hosted pack (the 8.0 character files): never planned, never sent, they do not count against the player's quotas
    sourced: std::collections::BTreeSet<Hash>,
}

impl Uploader {
    /// For the game's own files. A converted skin built with this constructor stays blocked: use [`Uploader::checked`].
    pub fn new(manifest: Manifest) -> Uploader {
        let prog = Progress::new(&manifest);
        let cleared = !manifest.is_skin();
        Uploader { manifest, queue: Vec::new(), planned: false, prog, sent: 0, cleared, kind: None, sourced: Default::default() }
    }

    /// The type and version announced with the manifest (sent with every plan).
    pub fn with_kind(mut self, kind: KindTag) -> Uploader {
        self.kind = Some(kind);
        self
    }

    /// Declares the files this player does not send: the ones its own copy of a hosted pack holds (docs/tech/skin-share.md
    /// section 15.5). The server serves them from the pack it hosts; where it hosts none, the viewers settle for their fallback.
    pub fn with_sourced(mut self, sourced: std::collections::BTreeSet<Hash>) -> Uploader {
        self.sourced = sourced;
        self
    }

    /// Either profile: refuses (`Err(reason)`, nothing to announce) a converted skin whose author did not allow sharing.
    pub fn checked(manifest: Manifest, src: &dyn FileSource) -> Result<Uploader, &'static str> {
        announce_allowed(&manifest, src)?;
        let mut u = Uploader::new(manifest);
        u.cleared = true;
        Ok(u)
    }

    /// Check permission on the full skin (including its author metadata), then restrict the
    /// upload plan, progress and retries to the files requested by viewers.
    pub fn requested(manifest: Manifest, src: &dyn FileSource, wanted: &std::collections::BTreeSet<Hash>) -> Result<Uploader, &'static str> {
        let mut u = Self::checked(manifest, src)?;
        u.manifest.files.retain(|f| wanted.contains(&f.sha256));
        u.prog = Progress::new(&u.manifest);
        Ok(u)
    }

    pub fn progress(&self) -> &Progress {
        &self.prog
    }

    pub fn step(&mut self, t: &mut dyn SkinTransport, src: &dyn FileSource) -> &Progress {
        if matches!(self.prog.state, TransferState::Done | TransferState::Failed) {
            return &self.prog;
        }
        if !self.cleared {
            self.prog.state = TransferState::Failed;
            self.prog.error = Some(SkinError::Refused("sharing permission of the skin not checked".into()));
            return &self.prog;
        }
        if !self.planned {
            self.plan(t);
        } else if let Some((hash, path)) = self.queue.first().cloned() {
            self.send_one(t, src, hash, path);
        } else {
            self.planned = false; // nothing left to send: ask once more (files other people were sending, or a resume that finds all there)
            self.plan(t);
        }
        &self.prog
    }

    fn pause_or_fail(&mut self, e: SkinError) {
        self.prog.state = if e.retryable() { TransferState::Paused } else { TransferState::Failed };
        self.prog.error = Some(e);
        self.planned = false;
    }

    fn plan(&mut self, t: &mut dyn SkinTransport) {
        self.prog.state = TransferState::Planning;
        // the files of a hosted pack are not part of what this player sends: not even asked about (no room reserved for them)
        let sourced = &self.sourced;
        let own = |h: &Hash| !sourced.contains(h);
        let req = PlanRequest { v: FRAME_PROTOCOL, mode: PlanMode::Put, files: plan_files(&self.manifest, Some(&own)), kind: self.kind };
        if req.files.is_empty() {
            // everything is a hosted pack's: nothing to send
            self.prog.state = TransferState::Done;
            self.prog.files_done = self.prog.files_total;
            self.planned = true;
            return;
        }
        match t.plan(&req) {
            Ok(r) => {
                self.prog.error = None;
                let paths = |h: &Hash| self.manifest.files.iter().find(|f| f.sha256 == *h).map(|f| f.path.clone()).unwrap_or_default();
                self.queue = r.upload.iter().map(|h| (*h, paths(h))).collect();
                self.planned = true;
                let blobs = self.manifest.blobs();
                let to_send: u64 = self.queue.iter().map(|(h, _)| blobs.get(h).map_or(0, |b| b.0 as u64)).sum();
                self.prog.bytes_total = self.sent + to_send;
                // files in place = the ones the server has (neither still to send nor being sent by somebody else); a hosted pack's count as in place
                let outstanding = |h: &Hash| self.queue.iter().any(|q| q.0 == *h) || r.wait.contains(h);
                self.prog.files_done = self.manifest.files.iter().filter(|f| !outstanding(&f.sha256)).count() as u32;
                if self.queue.is_empty() {
                    if r.wait.is_empty() {
                        self.prog.state = TransferState::Done;
                        self.prog.bytes_total = self.sent;
                        self.prog.files_done = self.prog.files_total;
                    } else {
                        self.prog.state = TransferState::Waiting;
                        self.planned = false;
                    }
                } else {
                    self.prog.state = TransferState::Transferring;
                }
            }
            Err(e) => self.pause_or_fail(e),
        }
    }

    fn send_one(&mut self, t: &mut dyn SkinTransport, src: &dyn FileSource, hash: Hash, path: String) {
        self.prog.current = Some(path.clone());
        let Some(bytes) = src.read(&path).filter(|b| Hash::of(b) == hash) else {
            self.prog.state = TransferState::Failed;
            self.prog.error = Some(SkinError::Refused(format!("{path} changed or vanished on this machine")));
            return;
        };
        match t.put(&hash, &bytes) {
            Ok(()) => {
                self.sent += bytes.len() as u64;
                self.prog.bytes_done = self.sent;
                self.queue.remove(0);
                let n = self.manifest.files.iter().filter(|f| f.sha256 == hash).count() as u32;
                self.prog.files_done += n;
                self.prog.state = TransferState::Transferring;
            }
            // the reservation was lost (expired, evicted by a reap): plan again, which grants it anew or finds the file there
            Err(SkinError::Refused(_)) => self.planned = false,
            Err(e) => self.pause_or_fail(e),
        }
    }
}

struct Partial {
    hash: Hash,
    buf: Vec<u8>,
    total: u64,
}

/// Brings the files of an appearance into the local cache.
pub struct Downloader {
    manifest: Manifest,
    queue: Vec<Hash>,
    planned: bool,
    partial: Option<Partial>,
    prog: Progress,
    bad: u8,
    chunk: usize,
    got: u64,
    /// files the player already has at home (installed game, local packs), found by path and hash: never asked of the server
    local: std::collections::BTreeSet<Hash>,
    analyzer: Box<dyn Analyzer + Send>,
    violation: Option<Violation>,
    kind: Option<KindTag>,
    /// files settled for: the server will never have them (hosted pack files it does not host); the appearance is drawn without them
    absent: std::collections::BTreeSet<Hash>,
}

impl Downloader {
    /// The announced type and version (sent with each plan, for the server's check and journal).
    pub fn with_kind(mut self, kind: KindTag) -> Downloader {
        self.kind = Some(kind);
        self
    }

    /// Settles for not having these files: the owner did not send them (hosted pack files) and the server has no pack that holds them.
    /// They no longer hold the download back; [`Downloader::absent`] tells the caller which ones to draw without.
    pub fn settle(&mut self, hashes: &[Hash]) {
        let named = self.manifest.blobs();
        self.absent.extend(hashes.iter().filter(|h| named.contains_key(h) && !self.local.contains(h)));
        self.prog.unavailable.retain(|h| !self.absent.contains(h));
        self.planned = false;
        if self.prog.state == TransferState::Waiting {
            self.prog.state = TransferState::Planning;
        }
    }

    pub fn absent(&self) -> &std::collections::BTreeSet<Hash> {
        &self.absent
    }

    /// Full analysis of each received file (the bounded readers of `xivformats`, given by the app) before it enters the cache.
    pub fn with_analyzer(mut self, a: Box<dyn Analyzer + Send>) -> Downloader {
        self.analyzer = a;
        self
    }

    /// The non-conformity that stopped this download, if any: the caller shoots the skin and reports the sender.
    pub fn violation(&self) -> Option<&Violation> {
        self.violation.as_ref()
    }

    pub fn new(manifest: Manifest) -> Downloader {
        let prog = Progress::new(&manifest);
        Downloader { manifest, queue: Vec::new(), planned: false, partial: None, prog, bad: 0, chunk: 1 << 20, got: 0, local: Default::default(), analyzer: Box::new(Trusting), violation: None, kind: None, absent: Default::default() }
    }

    /// Declares the files resolved locally (see [`crate::resolve`]): they cost no request and count as done.
    pub fn with_local(mut self, local: std::collections::BTreeSet<Hash>) -> Downloader {
        self.local = local;
        self
    }

    /// Size of one read request (the HTTP link may deliver less; default 1 MiB).
    pub fn with_chunk(mut self, chunk: usize) -> Downloader {
        self.chunk = chunk.max(1);
        self
    }

    pub fn progress(&self) -> &Progress {
        &self.prog
    }

    /// True when every file is in the local cache: the appearance may be drawn.
    pub fn ready(&self) -> bool {
        self.prog.state == TransferState::Done
    }

    /// The file of a manifest path, once the appearance is ready.
    pub fn read<S: BlobStore>(&self, cache: &mut LruCache<S>, path: &str, now: u64) -> Option<Vec<u8>> {
        let f = self.manifest.files.iter().find(|f| f.path == path)?;
        cache.get(&f.sha256, now)
    }

    pub fn step<S: BlobStore>(&mut self, t: &mut dyn SkinTransport, cache: &mut LruCache<S>, now: u64) -> &Progress {
        if matches!(self.prog.state, TransferState::Done | TransferState::Failed) {
            return &self.prog;
        }
        if !self.planned {
            self.plan(t, cache, now);
        } else if !self.queue.is_empty() {
            self.fetch(t, cache, now);
        } else {
            self.finish(cache);
        }
        &self.prog
    }

    fn pause_or_fail(&mut self, e: SkinError) {
        self.prog.state = if e.retryable() { TransferState::Paused } else { TransferState::Failed };
        self.prog.error = Some(e);
        if !self.prog.state.eq(&TransferState::Paused) {
            self.partial = None;
        }
    }

    fn missing_locally<S: BlobStore>(&self, cache: &LruCache<S>) -> Vec<Hash> {
        self.manifest.blobs().into_keys().filter(|h| !cache.contains(h) && !self.local.contains(h) && !self.absent.contains(h)).collect()
    }

    fn finish<S: BlobStore>(&mut self, cache: &mut LruCache<S>) {
        if self.missing_locally(cache).is_empty() {
            self.prog.state = TransferState::Done;
            self.prog.files_done = self.prog.files_total;
            self.prog.current = None;
        } else {
            self.planned = false; // something was evicted locally meanwhile: plan again
        }
    }

    fn plan<S: BlobStore>(&mut self, t: &mut dyn SkinTransport, cache: &mut LruCache<S>, now: u64) {
        // what the cache already holds costs no request at all (a player met before, a common body)
        let blobs = self.manifest.blobs();
        for h in blobs.keys() {
            if cache.contains(h) {
                cache.pin(h);
                let _ = cache.get(h, now); // marks the access
            }
        }
        let need: Vec<Hash> = self.missing_locally(cache);
        self.prog.files_done = self.manifest.files.iter().filter(|f| cache.contains(&f.sha256) || self.local.contains(&f.sha256)).count() as u32;
        self.prog.bytes_total = self.got + need.iter().map(|h| blobs[h].0 as u64).sum::<u64>();
        if need.is_empty() {
            self.prog.state = TransferState::Done;
            self.prog.current = None;
            self.planned = true;
            return;
        }
        self.prog.state = TransferState::Planning;
        let want = |h: &Hash| need.contains(h);
        let req = PlanRequest { v: FRAME_PROTOCOL, mode: PlanMode::Get, files: plan_files(&self.manifest, Some(&want)), kind: self.kind };
        match t.plan(&req) {
            Ok(r) => {
                self.prog.error = None;
                self.planned = true;
                self.queue = r.have;
                self.prog.unavailable = r.missing.clone();
                if self.queue.is_empty() {
                    // nothing readable yet: the owner is still sending, or the server lost the files
                    self.prog.state = TransferState::Waiting;
                    self.planned = false;
                } else {
                    self.prog.state = TransferState::Transferring;
                }
            }
            Err(e) => {
                self.planned = false;
                self.pause_or_fail(e);
            }
        }
    }

    fn fetch<S: BlobStore>(&mut self, t: &mut dyn SkinTransport, cache: &mut LruCache<S>, now: u64) {
        let hash = self.queue[0];
        let declared = self.manifest.blobs().get(&hash).copied();
        let Some((size, kind)) = declared else {
            self.queue.remove(0);
            return;
        };
        self.prog.current = self.manifest.files.iter().find(|f| f.sha256 == hash).map(|f| f.path.clone());
        let offset = self.partial.as_ref().filter(|p| p.hash == hash).map_or(0, |p| p.buf.len() as u64);
        // never ask for more than what is missing of the announced size
        let want = (size as u64).saturating_sub(offset).min(self.chunk as u64).max(1) as usize;
        match t.get(&hash, offset, want) {
            // a file served out of a hosted pack, as the archive stores it: one whole frame, decoded here under the MANIFEST's size
            Ok(c) if c.codec != Codec::Stored => {
                if offset != 0 || c.total != size as u64 {
                    self.partial = None;
                    return self.fail_file(hash, SkinError::BadHash);
                }
                match unpack(c.codec, &c.bytes, size, kind.max_size()) {
                    Ok(decoded) => {
                        self.got += decoded.len() as u64;
                        self.prog.bytes_done = self.got;
                        self.partial = None;
                        self.complete(cache, hash, kind, decoded, now);
                    }
                    Err(UnpackError::Transport) => self.pause_or_fail(SkinError::Offline),
                    Err(UnpackError::Violation(v)) => self.violated(hash, v),
                }
            }
            Ok(c) => {
                let p = self.partial.get_or_insert_with(|| Partial { hash, buf: Vec::new(), total: c.total });
                if p.hash != hash {
                    *p = Partial { hash, buf: Vec::new(), total: c.total };
                }
                // a stream that goes past the announcement is cut AS IT ARRIVES, at the first chunk over: nothing of it is kept, the
                // sender is malicious (`LargerThanAnnounced`) and the appearance is abandoned at once
                if p.buf.len() as u64 + c.bytes.len() as u64 > size as u64 {
                    self.partial = None;
                    self.violation = Some(Violation { reason: Reason::LargerThanAnnounced, detail: format!("more than the {size} bytes announced") });
                    self.prog.state = TransferState::Failed;
                    self.prog.error = Some(SkinError::BadType);
                    return;
                }
                // a server that lies about the size is cut off too: the file is not trusted
                if c.total != size as u64 || p.buf.len() as u64 + c.bytes.len() as u64 > p.total || c.bytes.is_empty() && (p.buf.len() as u64) < p.total {
                    self.partial = None;
                    self.fail_file(hash, SkinError::BadHash);
                    return;
                }
                self.got += c.bytes.len() as u64;
                self.prog.bytes_done = self.got;
                self.prog.state = TransferState::Transferring;
                self.prog.error = None;
                p.buf.extend_from_slice(&c.bytes);
                if p.buf.len() as u64 == p.total {
                    let buf = std::mem::take(&mut p.buf);
                    self.partial = None;
                    self.complete(cache, hash, kind, buf, now);
                }
            }
            Err(SkinError::NotFound) => {
                // evicted between the plan and the read: plan again (it will say missing, and the owner is asked)
                self.partial = None;
                self.planned = false;
                self.prog.state = TransferState::Waiting;
            }
            Err(e) => self.pause_or_fail(e),
        }
    }

    /// A non-conformity: a malicious one abandons the appearance at once, another one gets one more try (`fail_file`).
    fn violated(&mut self, hash: Hash, v: Violation) {
        let (hard, e) = (v.reason.malicious(), if v.reason == Reason::HashMismatch { SkinError::BadHash } else { SkinError::BadType });
        self.violation = Some(v);
        if hard {
            self.partial = None;
            self.prog.state = TransferState::Failed;
            self.prog.error = Some(e);
        } else {
            self.fail_file(hash, e);
        }
    }

    fn complete<S: BlobStore>(&mut self, cache: &mut LruCache<S>, hash: Hash, kind: BlobKind, buf: Vec<u8>, now: u64) {
        let (path, size) = self.manifest.files.iter().find(|f| f.sha256 == hash).map(|f| (f.path.clone(), f.size)).unwrap_or_default();
        // each profile has its own conformity check (the game's files: the app's bounded readers; a converted skin: `skinprofile`)
        let verdict = if kind.is_skin() {
            check_skin_file(&path, size, &hash, &buf, &SkinContext::from_manifest(&self.manifest))
        } else {
            check_file(&path, size, &hash, &buf, self.analyzer.as_ref())
        };
        match verdict {
            Verdict::Ok => {}
            // a short body is a cut link, not a fault of the sender
            Verdict::Transport => return self.pause_or_fail(SkinError::Offline),
            Verdict::Violation(v) => return self.violated(hash, v),
        }
        match cache.put(&hash, &buf, now) {
            Ok(_) => {
                cache.pin(&hash);
                self.queue.remove(0);
                self.prog.files_done = self.manifest.files.iter().filter(|f| cache.contains(&f.sha256) || self.local.contains(&f.sha256)).count() as u32;
                self.prog.state = TransferState::Transferring;
                if self.queue.is_empty() {
                    self.finish(cache);
                }
            }
            Err(CacheError::HashMismatch) => self.fail_file(hash, SkinError::BadHash),
            Err(e) => {
                self.prog.state = TransferState::Failed;
                self.prog.error = Some(SkinError::Storage(e.to_string()));
            }
        }
    }

    /// A file that does not hash to its address: one more try (a transient corruption), then the appearance is abandoned.
    fn fail_file(&mut self, _hash: Hash, e: SkinError) {
        self.bad += 1;
        self.partial = None;
        if self.bad >= 2 {
            self.prog.state = TransferState::Failed;
            self.prog.error = Some(e);
        } else {
            self.prog.state = TransferState::Paused;
            self.prog.error = Some(e);
        }
    }
}
