//! Least-recently-used index of blobs by total size: the one rule shared by the local cache and by the server mirror used in tests
//! (the Worker applies the same rule in SQL, `cloudflare/src/skinindex.js`).

use crate::hash::Hash;
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, Debug)]
struct Entry {
    size: u64,
    last: u64,
    seq: u64,
}

#[derive(Debug, Default)]
pub struct LruIndex {
    map: HashMap<Hash, Entry>,
    /// (last access, insertion sequence, hash): the first element is the next victim
    order: BTreeSet<(u64, u64, Hash)>,
    seq: u64,
    used: u64,
}

impl LruIndex {
    pub fn used(&self) -> u64 {
        self.used
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn contains(&self, h: &Hash) -> bool {
        self.map.contains_key(h)
    }

    pub fn size_of(&self, h: &Hash) -> Option<u64> {
        self.map.get(h).map(|e| e.size)
    }

    pub fn last_access(&self, h: &Hash) -> Option<u64> {
        self.map.get(h).map(|e| e.last)
    }

    /// Adds a blob (or refreshes it when it is already there).
    pub fn insert(&mut self, h: Hash, size: u64, now: u64) {
        self.remove(&h);
        self.seq += 1;
        self.order.insert((now, self.seq, h));
        self.map.insert(h, Entry { size, last: now, seq: self.seq });
        self.used += size;
    }

    /// Marks an access. False when the blob is not indexed.
    pub fn touch(&mut self, h: &Hash, now: u64) -> bool {
        let Some(e) = self.map.get_mut(h) else { return false };
        self.order.remove(&(e.last, e.seq, *h));
        self.seq += 1;
        e.last = e.last.max(now);
        e.seq = self.seq;
        self.order.insert((e.last, e.seq, *h));
        true
    }

    pub fn remove(&mut self, h: &Hash) -> Option<u64> {
        let e = self.map.remove(h)?;
        self.order.remove(&(e.last, e.seq, *h));
        self.used -= e.size;
        Some(e.size)
    }

    /// The blobs to drop, least recently used first, so that `need` more bytes fit under `cap`. `Some(vec![])` = it fits
    /// already; `None` = it cannot fit even by dropping every blob that is not `protected`.
    pub fn victims(&self, need: u64, cap: u64, protected: &dyn Fn(&Hash) -> bool) -> Option<Vec<Hash>> {
        let mut free = cap.saturating_sub(self.used);
        let mut out = Vec::new();
        if free >= need {
            return Some(out);
        }
        for (_, _, h) in &self.order {
            if protected(h) {
                continue;
            }
            free += self.map[h].size;
            out.push(*h);
            if free >= need {
                return Some(out);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: u8) -> Hash {
        Hash::of(&[n])
    }

    #[test]
    fn oldest_access_goes_first_and_touch_saves_a_blob() {
        let mut l = LruIndex::default();
        for (i, t) in [(1u8, 10u64), (2, 20), (3, 30)] {
            l.insert(h(i), 100, t);
        }
        assert_eq!(l.used(), 300);
        assert!(l.touch(&h(1), 40));
        assert_eq!(l.victims(150, 400, &|_| false), Some(vec![h(2)]));
        assert_eq!(l.victims(250, 400, &|_| false), Some(vec![h(2), h(3)]));
        assert_eq!(l.victims(50, 400, &|_| false), Some(vec![]));
        assert_eq!(l.victims(150, 400, &|x| *x == h(2)), Some(vec![h(3)]));
        assert_eq!(l.victims(250, 400, &|x| *x == h(2)), Some(vec![h(3), h(1)]));
        assert_eq!(l.victims(500, 400, &|_| false), None, "more than the cap cannot fit");
        assert_eq!(l.remove(&h(2)), Some(100));
        assert_eq!(l.used(), 200);
    }

    #[test]
    fn a_touch_never_moves_time_backwards() {
        let mut l = LruIndex::default();
        l.insert(h(1), 1, 50);
        l.touch(&h(1), 10);
        assert_eq!(l.last_access(&h(1)), Some(50));
    }
}
