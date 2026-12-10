//! Local cache of blobs addressed by SHA-256, capped in total size, evicting the least recently used first.
//! The storage is a trait: memory for tests and the browser, a directory for the native program (`FsStore`).

use crate::hash::Hash;
use crate::lru::LruIndex;
use std::collections::{BTreeSet, HashMap};

pub trait BlobStore {
    fn get(&self, h: &Hash) -> Option<Vec<u8>>;
    fn put(&mut self, h: &Hash, bytes: &[u8]) -> Result<(), String>;
    fn remove(&mut self, h: &Hash);
    /// (hash, size, last access in seconds) of every stored blob
    fn list(&self) -> Vec<(Hash, u64, u64)>;
    /// Records an access (a directory store sets the file's modification time, so the order survives a restart).
    fn touch(&mut self, _h: &Hash, _now: u64) {}
}

#[derive(Debug, Default)]
pub struct MemStore {
    blobs: HashMap<Hash, (Vec<u8>, u64)>,
}

impl BlobStore for MemStore {
    fn get(&self, h: &Hash) -> Option<Vec<u8>> {
        self.blobs.get(h).map(|b| b.0.clone())
    }
    fn put(&mut self, h: &Hash, bytes: &[u8]) -> Result<(), String> {
        self.blobs.insert(*h, (bytes.to_vec(), 0));
        Ok(())
    }
    fn remove(&mut self, h: &Hash) {
        self.blobs.remove(h);
    }
    fn list(&self) -> Vec<(Hash, u64, u64)> {
        self.blobs.iter().map(|(h, (b, t))| (*h, b.len() as u64, *t)).collect()
    }
    fn touch(&mut self, h: &Hash, now: u64) {
        if let Some(b) = self.blobs.get_mut(h) {
            b.1 = now;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CacheError {
    #[error("the bytes do not hash to the address")]
    HashMismatch,
    #[error("{0} bytes is more than the whole cache ({1})")]
    TooBig(u64, u64),
    #[error("no room: everything left is in use by a displayed appearance")]
    Full,
    #[error("storage: {0}")]
    Store(String),
}

pub struct LruCache<S: BlobStore> {
    store: S,
    cap: u64,
    idx: LruIndex,
    pinned: BTreeSet<Hash>,
}

impl<S: BlobStore> LruCache<S> {
    /// Opens a store: what it holds is indexed with the access times it kept, then trimmed to `cap` (the setting may have shrunk).
    pub fn open(store: S, cap: u64) -> LruCache<S> {
        let mut idx = LruIndex::default();
        for (h, size, last) in store.list() {
            idx.insert(h, size, last);
        }
        let mut c = LruCache { store, cap, idx, pinned: BTreeSet::new() };
        // over the cap: `free` is 0 there, so asking for the excess drops the oldest blobs until it is gone
        let excess = c.idx.used().saturating_sub(cap);
        if excess > 0 {
            for h in c.idx.victims(excess, cap, &|_| false).unwrap_or_default() {
                c.drop_blob(&h);
            }
        }
        c
    }

    fn drop_blob(&mut self, h: &Hash) {
        self.idx.remove(h);
        self.store.remove(h);
    }

    /// Removes a blob (a shot skin), pinned or not. True if it was there.
    pub fn forget(&mut self, h: &Hash) -> bool {
        self.pinned.remove(h);
        let had = self.idx.contains(h);
        if had {
            self.drop_blob(h);
        }
        had
    }

    pub fn contains(&self, h: &Hash) -> bool {
        self.idx.contains(h)
    }

    pub fn used(&self) -> u64 {
        self.idx.used()
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    pub fn len(&self) -> usize {
        self.idx.len()
    }

    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    /// Reads a blob and marks the access. A blob that the store lost (file deleted by hand) is forgotten.
    pub fn get(&mut self, h: &Hash, now: u64) -> Option<Vec<u8>> {
        if !self.idx.contains(h) {
            return None;
        }
        match self.store.get(h) {
            Some(b) => {
                self.idx.touch(h, now);
                self.store.touch(h, now);
                Some(b)
            }
            None => {
                self.idx.remove(h);
                None
            }
        }
    }

    /// Stores a blob after checking its hash; drops the least recently used unpinned blobs to make room. Returns what was dropped.
    pub fn put(&mut self, h: &Hash, bytes: &[u8], now: u64) -> Result<Vec<Hash>, CacheError> {
        if Hash::of(bytes) != *h {
            return Err(CacheError::HashMismatch);
        }
        let size = bytes.len() as u64;
        if size > self.cap {
            return Err(CacheError::TooBig(size, self.cap));
        }
        if self.idx.contains(h) {
            self.idx.touch(h, now);
            self.store.touch(h, now);
            return Ok(Vec::new());
        }
        let pinned = &self.pinned;
        let victims = self.idx.victims(size, self.cap, &|x| pinned.contains(x)).ok_or(CacheError::Full)?;
        for v in &victims {
            self.drop_blob(v);
        }
        self.store.put(h, bytes).map_err(CacheError::Store)?;
        self.store.touch(h, now);
        self.idx.insert(*h, size, now);
        Ok(victims)
    }

    /// Blobs of the appearances on screen: never evicted while pinned.
    pub fn pin(&mut self, h: &Hash) {
        self.pinned.insert(*h);
    }

    pub fn unpin(&mut self, h: &Hash) {
        self.pinned.remove(h);
    }

    pub fn into_store(self) -> S {
        self.store
    }
}

/// A directory of files named by the hex digest (native only). Written to a temporary name, then renamed: a cut leaves no half file.
#[cfg(not(target_arch = "wasm32"))]
pub struct FsStore {
    dir: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FsStore {
    pub fn open(dir: impl Into<std::path::PathBuf>) -> std::io::Result<FsStore> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(FsStore { dir })
    }

    fn path(&self, h: &Hash) -> std::path::PathBuf {
        self.dir.join(h.hex())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl BlobStore for FsStore {
    fn get(&self, h: &Hash) -> Option<Vec<u8>> {
        std::fs::read(self.path(h)).ok()
    }
    fn put(&mut self, h: &Hash, bytes: &[u8]) -> Result<(), String> {
        let tmp = self.dir.join(format!("{}.part", h.hex()));
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.path(h)).map_err(|e| e.to_string())
    }
    fn remove(&mut self, h: &Hash) {
        let _ = std::fs::remove_file(self.path(h));
    }
    fn list(&self) -> Vec<(Hash, u64, u64)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") {
                // a copy cut short by a crash: never a blob
                let _ = std::fs::remove_file(e.path());
                continue;
            }
            let (Some(h), Ok(md)) = (Hash::from_hex(&name), e.metadata()) else { continue };
            let last = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            out.push((h, md.len(), last));
        }
        out
    }
    fn touch(&mut self, h: &Hash, now: u64) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(self.path(h)) {
            let _ = f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(n: u8, len: usize) -> (Hash, Vec<u8>) {
        let b = vec![n; len];
        (Hash::of(&b), b)
    }

    #[test]
    fn evicts_least_recently_used_and_respects_pins() {
        let mut c = LruCache::open(MemStore::default(), 300);
        let (a, ab) = blob(1, 100);
        let (b, bb) = blob(2, 100);
        let (d, db) = blob(3, 100);
        c.put(&a, &ab, 1).unwrap();
        c.put(&b, &bb, 2).unwrap();
        c.put(&d, &db, 3).unwrap();
        assert_eq!(c.get(&a, 4).as_deref(), Some(&ab[..]), "a is now the freshest");
        let (e, eb) = blob(4, 100);
        assert_eq!(c.put(&e, &eb, 5).unwrap(), vec![b]);
        assert!(!c.contains(&b) && c.contains(&a) && c.contains(&d) && c.contains(&e));
        assert_eq!(c.used(), 300);
        c.pin(&a);
        c.pin(&d);
        c.pin(&e);
        let (f, fb) = blob(5, 100);
        assert_eq!(c.put(&f, &fb, 6), Err(CacheError::Full));
        c.unpin(&d);
        assert_eq!(c.put(&f, &fb, 7).unwrap(), vec![d]);
    }

    #[test]
    fn refuses_a_wrong_hash_and_an_oversized_blob() {
        let mut c = LruCache::open(MemStore::default(), 50);
        let (h, b) = blob(1, 10);
        assert_eq!(c.put(&Hash::of(b"other"), &b, 1), Err(CacheError::HashMismatch));
        let (big, bigb) = blob(2, 51);
        assert_eq!(c.put(&big, &bigb, 1), Err(CacheError::TooBig(51, 50)));
        assert!(c.put(&h, &b, 1).is_ok() && c.put(&h, &b, 2).unwrap().is_empty());
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn reopening_keeps_the_order_and_trims_to_a_smaller_cap() {
        let mut c = LruCache::open(MemStore::default(), 1000);
        let (a, ab) = blob(1, 100);
        let (b, bb) = blob(2, 100);
        c.put(&a, &ab, 10).unwrap();
        c.put(&b, &bb, 20).unwrap();
        c.get(&a, 30);
        let c = LruCache::open(c.into_store(), 150);
        assert!(c.contains(&a) && !c.contains(&b), "b was the least recently used");
        assert_eq!(c.used(), 100);
    }

    #[test]
    fn a_lost_file_is_forgotten() {
        let mut c = LruCache::open(MemStore::default(), 1000);
        let (a, ab) = blob(1, 10);
        c.put(&a, &ab, 1).unwrap();
        let mut c2 = LruCache::open(MemStore::default(), 1000);
        c2.idx.insert(a, 10, 1); // indexed, but the store has nothing
        assert_eq!(c2.get(&a, 2), None);
        assert!(!c2.contains(&a));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn directory_store_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("xivsim-skinshare-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, ab) = blob(1, 100);
        let (b, bb) = blob(2, 100);
        {
            let mut c = LruCache::open(FsStore::open(&dir).unwrap(), 1000);
            c.put(&a, &ab, 1_000_000).unwrap();
            c.put(&b, &bb, 2_000_000).unwrap();
            c.get(&a, 3_000_000);
        }
        std::fs::write(dir.join(format!("{}.part", Hash::of(b"z").hex())), b"half").unwrap();
        std::fs::write(dir.join("not-a-hash"), b"x").unwrap();
        let mut c = LruCache::open(FsStore::open(&dir).unwrap(), 150);
        assert!(c.contains(&a) && !c.contains(&b), "order read back from the file times");
        assert_eq!(c.get(&a, 4_000_000), Some(ab));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
