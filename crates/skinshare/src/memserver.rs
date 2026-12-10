//! The cache server, in memory: the same rules as the Worker (`cloudflare/src/skinindex.js`, `skinshare.js`) so the transfer
//! machines can be tested end to end without a network. Reservation before upload, hash and type check on arrival, least-recently-used
//! eviction under a total cap, per-player hourly quota, files of a request never evicted by that request.

use crate::hash::Hash;
use crate::kind::BlobKind;
use crate::lru::LruIndex;
use crate::transport::{Chunk, PlanMode, PlanReply, PlanRequest, SkinError, SkinTransport};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub cap: u64,
    pub max_file: u32,
    pub max_files: usize,
    pub max_appearance: u64,
    pub per_player_hour: u64,
    /// a reservation nobody completed is dropped after this many seconds
    pub pending_ttl: u64,
    /// a file read in the last `pin_s` seconds is never evicted
    pub pin_s: u64,
    /// last access is only rewritten when older than this (fewer writes in the Worker's index)
    pub touch_s: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig { cap: crate::SERVER_CAP, max_file: 8 << 20, max_files: 400, max_appearance: 64 << 20, per_player_hour: 128 << 20, pending_ttl: 900, pin_s: 600, touch_s: 3600 }
    }
}

#[derive(Debug)]
struct Pending {
    size: u32,
    kind: BlobKind,
    at: u64,
    owner: u32,
}

#[derive(Debug, Default, Clone)]
pub struct ServerStats {
    pub plans: u32,
    pub puts: u32,
    pub rejected_puts: u32,
    pub gets: u32,
    pub bytes_served: u64,
    /// bytes read out of a hosted pack instead of the cache of sent files
    pub hosted_served: u64,
    pub evicted: Vec<Hash>,
}

pub struct MemServer {
    pub cfg: ServerConfig,
    /// seconds; tests move it
    pub now: u64,
    index: LruIndex,
    blobs: HashMap<Hash, Vec<u8>>,
    /// files of the packs the server hosts (the Worker finds them through the pack index and reads them from the pack by range):
    /// never counted against the cap, never uploaded
    hosted: HashMap<Hash, Vec<u8>>,
    pending: HashMap<Hash, Pending>,
    quota: HashMap<(u32, u64), u64>,
    pub stats: ServerStats,
}

pub type Shared = Rc<RefCell<MemServer>>;

impl MemServer {
    pub fn new(cfg: ServerConfig) -> Shared {
        Rc::new(RefCell::new(MemServer { cfg, now: 1_000_000, index: LruIndex::default(), blobs: HashMap::new(), hosted: HashMap::new(), pending: HashMap::new(), quota: HashMap::new(), stats: ServerStats::default() }))
    }

    pub fn used(&self) -> u64 {
        self.index.used()
    }

    pub fn has(&self, h: &Hash) -> bool {
        self.blobs.contains_key(h)
    }

    /// Test hook: flips the last byte of a stored file (a bad disk, a man in the middle).
    pub fn corrupt(&mut self, h: &Hash) {
        if let Some(b) = self.blobs.get_mut(h).and_then(|b| b.last_mut()) {
            *b ^= 1;
        }
    }

    /// Test hook: a file of a hosted pack (the table hash -> location of the pack index, here the bytes themselves).
    pub fn host_pack_file(&mut self, bytes: &[u8]) -> Hash {
        let h = Hash::of(bytes);
        self.hosted.insert(h, bytes.to_vec());
        h
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Bytes counted against the cap: stored + reserved.
    fn committed(&self) -> u64 {
        self.index.used() + self.pending.values().map(|p| p.size as u64).sum::<u64>()
    }

    fn reap(&mut self) {
        let (now, ttl) = (self.now, self.cfg.pending_ttl);
        self.pending.retain(|_, p| now.saturating_sub(p.at) < ttl);
    }

    fn plan(&mut self, pid: u32, req: &PlanRequest) -> Result<PlanReply, SkinError> {
        self.stats.plans += 1;
        self.reap();
        if req.files.is_empty() || req.files.len() > self.cfg.max_files {
            return Err(SkinError::TooBig);
        }
        let mut total = 0u64;
        for f in &req.files {
            if f.size == 0 || f.size > f.kind.max_size().min(self.cfg.max_file) {
                return Err(SkinError::TooBig);
            }
            total += f.size as u64;
        }
        if total > self.cfg.max_appearance {
            return Err(SkinError::TooBig);
        }
        let mut reply = PlanReply::default();
        let mut fresh = Vec::new();
        let mut seen = HashSet::new();
        for f in &req.files {
            if !seen.insert(f.hash) {
                continue;
            }
            if self.hosted.contains_key(&f.hash) {
                reply.have.push(f.hash); // in a hosted pack: nobody needs to send it
            } else if self.index.contains(&f.hash) {
                if self.index.last_access(&f.hash).is_some_and(|t| self.now.saturating_sub(t) >= self.cfg.touch_s) {
                    self.index.touch(&f.hash, self.now);
                }
                reply.have.push(f.hash);
            } else if let Some(p) = self.pending.get_mut(&f.hash) {
                if p.owner == pid && req.mode == PlanMode::Put {
                    // my own reservation (I was cut and plan again): still mine, the clock restarts
                    p.at = self.now;
                    reply.upload.push(f.hash);
                } else {
                    reply.wait.push(f.hash);
                }
            } else if req.mode == PlanMode::Put {
                fresh.push(f);
            } else {
                reply.missing.push(f.hash);
            }
        }
        if fresh.is_empty() {
            return Ok(reply);
        }
        let need: u64 = fresh.iter().map(|f| f.size as u64).sum();
        let hour = self.now / 3600;
        if self.quota.get(&(pid, hour)).copied().unwrap_or(0) + need > self.cfg.per_player_hour {
            return Err(SkinError::QuotaExceeded("player"));
        }
        // room: cap minus what is stored and reserved; drop the least recently used files that this request and recent readers do not need
        let mine: HashSet<Hash> = req.files.iter().map(|f| f.hash).collect();
        let (now, pin) = (self.now, self.cfg.pin_s);
        let idx = &self.index;
        let reserved = self.committed() - idx.used();
        let victims = idx
            .victims(need + reserved, self.cfg.cap, &|h| mine.contains(h) || idx.last_access(h).is_some_and(|t| now.saturating_sub(t) < pin))
            .ok_or(SkinError::QuotaFull)?;
        for v in victims {
            self.index.remove(&v);
            self.blobs.remove(&v);
            self.stats.evicted.push(v);
        }
        *self.quota.entry((pid, hour)).or_default() += need;
        for f in fresh {
            self.pending.insert(f.hash, Pending { size: f.size, kind: f.kind, at: self.now, owner: pid });
            reply.upload.push(f.hash);
        }
        Ok(reply)
    }

    fn put(&mut self, hash: &Hash, bytes: &[u8]) -> Result<(), SkinError> {
        self.reap();
        let Some((size, kind)) = self.pending.get(hash).map(|p| (p.size, p.kind)) else {
            self.stats.rejected_puts += 1;
            return Err(SkinError::Refused("no reservation for this file".into()));
        };
        // a refused file also loses its reservation: the sender plans again
        let bad = if bytes.len() as u64 != size as u64 || Hash::of(bytes) != *hash {
            Some(SkinError::BadHash)
        } else if !kind.magic_ok(&bytes[..bytes.len().min(8)]) {
            Some(SkinError::BadType)
        } else {
            None
        };
        if let Some(e) = bad {
            self.pending.remove(hash);
            self.stats.rejected_puts += 1;
            return Err(e);
        }
        self.pending.remove(hash);
        self.index.insert(*hash, bytes.len() as u64, self.now);
        self.blobs.insert(*hash, bytes.to_vec());
        self.stats.puts += 1;
        Ok(())
    }

    fn get(&mut self, hash: &Hash, offset: u64, max: usize) -> Result<Chunk, SkinError> {
        let from_pack = !self.blobs.contains_key(hash);
        let b = self.blobs.get(hash).or_else(|| self.hosted.get(hash)).ok_or(SkinError::NotFound)?;
        let total = b.len() as u64;
        let start = (offset.min(total)) as usize;
        let end = start.saturating_add(max).min(b.len());
        self.stats.gets += 1;
        self.stats.bytes_served += (end - start) as u64;
        if from_pack {
            self.stats.hosted_served += (end - start) as u64;
        }
        Ok(Chunk::plain(b[start..end].to_vec(), total))
    }
}

/// One client's link to a [`MemServer`], with faults: the link can go down after a number of calls, and answers can be short.
pub struct MemTransport {
    pub server: Shared,
    /// the player this link belongs to (the Worker derives it from the session token)
    pub pid: u32,
    /// `Some(n)`: after `n` more calls every call answers `Offline` until [`MemTransport::reconnect`]
    pub online_for: Option<u32>,
    /// largest answer of a `get`, in bytes
    pub chunk_cap: usize,
}

impl MemTransport {
    pub fn new(server: &Shared, pid: u32) -> MemTransport {
        MemTransport { server: server.clone(), pid, online_for: None, chunk_cap: usize::MAX }
    }

    pub fn reconnect(&mut self) {
        self.online_for = None;
    }

    fn gate(&mut self) -> Result<(), SkinError> {
        match &mut self.online_for {
            Some(0) => Err(SkinError::Offline),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl SkinTransport for MemTransport {
    fn plan(&mut self, req: &PlanRequest) -> Result<PlanReply, SkinError> {
        self.gate()?;
        self.server.borrow_mut().plan(self.pid, req)
    }
    fn put(&mut self, hash: &Hash, bytes: &[u8]) -> Result<(), SkinError> {
        self.gate()?;
        self.server.borrow_mut().put(hash, bytes)
    }
    fn get(&mut self, hash: &Hash, offset: u64, max: usize) -> Result<Chunk, SkinError> {
        self.gate()?;
        self.server.borrow_mut().get(hash, offset, max.min(self.chunk_cap))
    }
}
