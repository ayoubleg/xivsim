use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use super::Entry;

pub(super) fn next_archive_id() -> u64 {
    static NEXT: Mutex<u64> = Mutex::new(0);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    let id = *next;
    *next = id.checked_add(1).expect("XPK archive identity exhausted");
    id
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    archive: u64,
    offset: u64,
    stored: u64,
    size: u64,
    crc: u32,
    method: u16,
}

impl Key {
    pub(super) fn new(archive: u64, entry: &Entry) -> Self {
        // Aliases share a directory entry. Conflicting records at the same offset
        // still need their own size, method and CRC validation.
        Self {
            archive,
            offset: entry.offset,
            stored: entry.csize,
            size: entry.size,
            crc: entry.crc,
            method: entry.method,
        }
    }
}

struct Cached {
    bytes: Arc<Vec<u8>>,
    stamp: u64,
}

pub(super) struct Cache {
    limit: usize,
    used: usize,
    clock: u64,
    entries: HashMap<Key, Cached>,
    order: BTreeMap<u64, Key>,
}

// Charge small buffers a minimum weight to bound the number of cache records.
fn weight(capacity: usize) -> usize {
    capacity.max(128)
}

impl Cache {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            used: 0,
            clock: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    fn get(&mut self, key: Key) -> Option<Arc<Vec<u8>>> {
        let entry = self.entries.get_mut(&key)?;
        self.order.remove(&entry.stamp);
        self.clock += 1;
        entry.stamp = self.clock;
        self.order.insert(entry.stamp, key);
        Some(Arc::clone(&entry.bytes))
    }

    fn insert(&mut self, key: Key, bytes: Arc<Vec<u8>>) {
        let cost = weight(bytes.capacity());
        if cost > self.limit || self.get(key).is_some() {
            return;
        }
        while cost > self.limit - self.used {
            let (_, oldest) = self.order.pop_first().expect("XPK cache eviction order");
            let entry = self.entries.remove(&oldest).expect("XPK cache entry");
            self.used -= weight(entry.bytes.capacity());
        }
        self.clock += 1;
        self.order.insert(self.clock, key);
        self.entries.insert(
            key,
            Cached {
                bytes,
                stamp: self.clock,
            },
        );
        self.used += cost;
    }
}

fn parse_limit(value: &str) -> Option<usize> {
    let mib: usize = value.parse().ok()?;
    mib.checked_mul(1024 * 1024).filter(|limit| *limit != 0)
}

pub(super) struct DecodedCache {
    limit: usize,
    state: Mutex<Cache>,
}

impl DecodedCache {
    pub(super) fn get(&self, key: Key) -> Option<Arc<Vec<u8>>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
    }

    pub(super) fn insert(&self, key: Key, bytes: &[u8]) {
        if weight(bytes.len()) <= self.limit {
            // Copy outside the lock. A simultaneous miss may already have populated the cache.
            let bytes = Arc::new(bytes.to_vec());
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, bytes);
        }
    }
}

pub(super) fn global() -> Option<&'static DecodedCache> {
    static CACHE: OnceLock<Option<DecodedCache>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let limit = parse_limit(&std::env::var("XIVSIM_XPK_CACHE_MIB").ok()?)?;
            Some(DecodedCache {
                limit,
                state: Mutex::new(Cache::new(limit)),
            })
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(archive: u64, offset: u64) -> Key {
        Key {
            archive,
            offset,
            stored: 128,
            size: 128,
            crc: 0,
            method: 0,
        }
    }

    #[test]
    fn archive_identity_and_entry_validation_do_not_cross() {
        let first = key(next_archive_id(), 42);
        let second = key(next_archive_id(), first.offset);
        let conflicting = Key { crc: 42, ..first };
        let mut cache = Cache::new(256);
        cache.insert(first, Arc::new(vec![1; 128]));
        assert!(cache.get(second).is_none());
        assert!(cache.get(conflicting).is_none());
        cache.insert(second, Arc::new(vec![2; 128]));
        assert_eq!(cache.get(first).unwrap()[0], 1);
        assert_eq!(cache.get(second).unwrap()[0], 2);
    }

    #[test]
    fn eviction_accounts_for_capacity_and_touches_hits() {
        let mut cache = Cache::new(257);
        let a = key(1, 0);
        let b = key(1, 1);
        let c = key(1, 2);
        cache.insert(a, Arc::new(Vec::with_capacity(128)));
        cache.insert(b, Arc::new(Vec::new()));
        assert_eq!(cache.used, 256);
        assert!(cache.get(a).is_some());
        cache.insert(c, Arc::new(Vec::with_capacity(129)));
        assert!(cache.get(a).is_some());
        assert!(cache.get(b).is_none());
        assert!(cache.get(c).is_some());
        assert_eq!(cache.used, 257);
    }

    #[test]
    fn oversize_and_racing_insert_preserve_the_existing_entry() {
        let mut cache = Cache::new(128);
        let a = key(1, 0);
        cache.insert(a, Arc::new(vec![1; 128]));
        cache.insert(key(1, 1), Arc::new(vec![2; 129]));
        cache.insert(a, Arc::new(vec![3; 128]));
        assert_eq!(cache.get(a).unwrap()[0], 1);
        assert_eq!(cache.used, 128);
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn configuration_requires_positive_mib_without_overflow() {
        assert_eq!(parse_limit("32"), Some(32 * 1024 * 1024));
        for value in ["", "0", "-1", "1.5", "off", &usize::MAX.to_string()] {
            assert_eq!(parse_limit(value), None);
        }
    }
}
