//! Local first: each file of an announced manifest is looked for at the receiver's by path AND hash (the installed game and
//! its overlay, local packs such as the 8.0 character pack, then the skin cache); only what is not found, or found with another
//! hash, is asked of the server (docs/tech/skin-share.md section 2). Read only on every source.

use crate::cache::{BlobStore, LruCache};
use crate::hash::Hash;
use crate::manifest::{FileSource, Manifest};
use std::collections::{BTreeMap, BTreeSet};

/// A place files can be read from, in order of preference.
pub struct Layer<'a> {
    pub label: &'a str,
    pub src: &'a dyn FileSource,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    /// hash -> index of the layer that holds the file under the manifest's path with the manifest's hash
    pub local: BTreeMap<Hash, usize>,
    /// already in the skin cache (by hash)
    pub cached: BTreeSet<Hash>,
    /// to ask of the server
    pub remote: Vec<Hash>,
}

impl Resolution {
    /// Hashes the downloader must not request: found at home, in a layer or in the cache.
    pub fn at_home(&self) -> BTreeSet<Hash> {
        self.local.keys().chain(self.cached.iter()).copied().collect()
    }
}

/// Resolves every distinct file of the manifest. Layers are tried in order; a file whose bytes hash differently is not a match.
pub fn resolve<S: BlobStore>(m: &Manifest, layers: &[Layer], cache: &LruCache<S>) -> Resolution {
    resolve_with(m, layers, cache, &Probe::none())
}

/// [`resolve`] with one more layer, read asynchronously and already probed (the pack mounted in the browser, which has no synchronous
/// read): a file the probe found is a hit of the layer index `probe.at()` and comes BEFORE the synchronous layers, as the packs come
/// before the installed game (docs/tech/skin-share.md section 16.2).
pub fn resolve_with<S: BlobStore>(m: &Manifest, layers: &[Layer], cache: &LruCache<S>, probe: &Probe) -> Resolution {
    let mut r = Resolution::default();
    let mut done: BTreeSet<Hash> = BTreeSet::new();
    for f in &m.files {
        if !done.insert(f.sha256) {
            continue;
        }
        if probe.found.contains(&f.sha256) {
            r.local.insert(f.sha256, probe.at);
            continue;
        }
        let hit = layers.iter().position(|l| l.src.read(&f.path).is_some_and(|b| b.len() as u64 == f.size as u64 && Hash::of(&b) == f.sha256));
        match hit {
            Some(i) => {
                r.local.insert(f.sha256, i);
            }
            None if cache.contains(&f.sha256) => {
                r.cached.insert(f.sha256);
            }
            None => r.remote.push(f.sha256),
        }
    }
    r
}

/// The file a [`Probe`] wants read next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub hash: Hash,
    pub path: String,
    pub size: u64,
}

/// Resolution against a layer that can only be read asynchronously. It does no I/O itself: the caller reads `wanted()` from the layer
/// (however it likes: one file at a time, a future per frame), hands the bytes (or `None` when the layer has no such path) to `offer`,
/// and repeats until `is_done()`. A file counts only when its size AND hash agree with the manifest, as in the synchronous layers.
/// Bytes are hashed and dropped at once; the probe keeps only the hashes it found.
#[derive(Clone, Debug)]
pub struct Probe {
    todo: Vec<Wanted>,
    next: usize,
    found: BTreeSet<Hash>,
    at: usize,
    /// reads answered with bytes that did not match (same path, other content)
    pub mismatched: u32,
}

impl Probe {
    /// A probe with nothing to read (no such layer).
    pub fn none() -> Probe {
        Probe { todo: Vec::new(), next: 0, found: BTreeSet::new(), at: 0, mismatched: 0 }
    }

    /// Every distinct file of the manifest, to look for in the layer that will be numbered `at` in the resolution.
    pub fn new(m: &Manifest, at: usize) -> Probe {
        let mut seen = BTreeSet::new();
        let todo = m.files.iter().filter(|f| seen.insert(f.sha256)).map(|f| Wanted { hash: f.sha256, path: f.path.clone(), size: f.size as u64 }).collect();
        Probe { todo, next: 0, found: BTreeSet::new(), at, mismatched: 0 }
    }

    /// The layer index a found file is reported under.
    pub fn at(&self) -> usize {
        self.at
    }

    /// What to read next, `None` when every file has been asked about.
    pub fn wanted(&self) -> Option<&Wanted> {
        self.todo.get(self.next)
    }

    /// The answer for `wanted()`: the layer's bytes, or `None` for "not there" (and for a read that failed: the file is then asked of the
    /// share instead, which is always correct).
    pub fn offer(&mut self, bytes: Option<&[u8]>) {
        let Some(w) = self.todo.get(self.next) else { return };
        if let Some(b) = bytes {
            if b.len() as u64 == w.size && Hash::of(b) == w.hash {
                self.found.insert(w.hash);
            } else {
                self.mismatched += 1;
            }
        }
        self.next += 1;
    }

    pub fn is_done(&self) -> bool {
        self.next >= self.todo.len()
    }

    /// (files asked about, files to ask about in all)
    pub fn progress(&self) -> (usize, usize) {
        (self.next.min(self.todo.len()), self.todo.len())
    }

    /// Files found so far.
    pub fn found(&self) -> &BTreeSet<Hash> {
        &self.found
    }
}

/// Reads a file of the manifest for the assembler: its layer first, then the skin cache (verified at storage).
pub fn read<S: BlobStore>(m: &Manifest, res: &Resolution, layers: &[Layer], cache: &mut LruCache<S>, path: &str, now: u64) -> Option<Vec<u8>> {
    let f = m.files.iter().find(|f| f.path == path)?;
    if let Some(&i) = res.local.get(&f.sha256) {
        if let Some(b) = layers[i].src.read(path) {
            return Some(b);
        }
    }
    cache.get(&f.sha256, now)
}

/// What the sharer still has to send, given the hashes the server already has or can serve from a hosted pack
/// (the answer to "which of these do you lack?" is the complement).
pub fn to_send(m: &Manifest, server_has: &BTreeSet<Hash>) -> Vec<Hash> {
    m.blobs().into_keys().filter(|h| !server_has.contains(h)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::MemStore;
    use crate::manifest::{ManifestFile, MANIFEST_VERSION};

    type Files = BTreeMap<String, Vec<u8>>;
    const A: &str = "chara/human/c0101/obj/body/b0001/model/c0101b0001_top.mdl";
    const B: &str = "chara/human/c0101/obj/body/b0001/texture/v01_c0101b0001_d.tex";
    const C: &str = "chara/human/c0101/obj/body/b0001/texture/v01_c0101b0001_n.tex";

    fn manifest(files: &[(&str, &[u8])]) -> Manifest {
        Manifest {
            version: MANIFEST_VERSION,
            description: String::new(),
            files: files.iter().map(|(p, b)| ManifestFile { path: p.to_string(), size: b.len() as u32, sha256: Hash::of(b) }).collect(),
        }
    }

    #[test]
    fn local_layers_then_cache_then_server_by_path_and_hash() {
        let m = manifest(&[(A, b"model bytes"), (B, b"texture d"), (C, b"texture n")]);
        let mut game = Files::new();
        game.insert(A.into(), b"model bytes".to_vec());
        game.insert(B.into(), b"another texture".to_vec()); // same path, other hash: not a match
        let mut pack = Files::new();
        pack.insert(B.into(), b"texture d".to_vec()); // a later layer has it
        let layers = [Layer { label: "game", src: &game }, Layer { label: "pack", src: &pack }];
        let mut cache = LruCache::open(MemStore::default(), 1 << 20);
        let res = resolve(&m, &layers, &cache);
        assert_eq!(res.local[&Hash::of(b"model bytes")], 0);
        assert_eq!(res.local[&Hash::of(b"texture d")], 1);
        assert_eq!(res.remote, vec![Hash::of(b"texture n")]);
        cache.put(&Hash::of(b"texture n"), b"texture n", 1).unwrap();
        let res = resolve(&m, &layers, &cache);
        assert!(res.remote.is_empty() && res.cached.contains(&Hash::of(b"texture n")));
        assert_eq!(res.at_home().len(), 3);
        assert_eq!(read(&m, &res, &layers, &mut cache, B, 2).unwrap(), b"texture d");
        assert_eq!(read(&m, &res, &layers, &mut cache, C, 2).unwrap(), b"texture n");
    }

    /// Drives a probe the way the browser does: one answer at a time, from a layer that is only read asynchronously.
    fn drive(p: &mut Probe, layer: &Files) -> Vec<String> {
        let mut asked = Vec::new();
        while let Some(w) = p.wanted().cloned() {
            asked.push(w.path.clone());
            p.offer(layer.get(&w.path).map(|b| b.as_slice()));
        }
        asked
    }

    #[test]
    fn an_asynchronous_layer_comes_first_and_is_checked_by_path_and_hash() {
        let m = manifest(&[(A, b"model bytes"), (B, b"texture d"), (C, b"texture n"), ("chara/x/same_as_a.mdl", b"model bytes")]);
        // the mounted pack has the model, a texture with other content, and not the last one
        let mut pack = Files::new();
        pack.insert(A.into(), b"model bytes".to_vec());
        pack.insert(B.into(), b"other content".to_vec());
        let mut probe = Probe::new(&m, 1);
        assert_eq!(probe.progress(), (0, 3), "distinct files only");
        let asked = drive(&mut probe, &pack);
        assert_eq!(asked, vec![A.to_string(), B.to_string(), C.to_string()]);
        assert!(probe.is_done() && probe.wanted().is_none());
        assert_eq!((probe.found().len(), probe.mismatched), (1, 1));
        // one synchronous layer behind it (the installed game, natively) holds the texture the pack got wrong
        let mut game = Files::new();
        game.insert(B.into(), b"texture d".to_vec());
        game.insert(A.into(), b"model bytes".to_vec());
        let layers = [Layer { label: "game", src: &game }];
        let mut cache = LruCache::open(MemStore::default(), 1 << 20);
        let r = resolve_with(&m, &layers, &cache, &probe);
        assert_eq!(r.local[&Hash::of(b"model bytes")], 1, "the probed layer is numbered as asked and wins over the game");
        assert_eq!(r.local[&Hash::of(b"texture d")], 0, "the file the pack got wrong is found in the game layer");
        assert_eq!(r.remote, vec![Hash::of(b"texture n")], "what no layer has is asked of the share");
        // the cache is behind both
        cache.put(&Hash::of(b"texture n"), b"texture n", 1).unwrap();
        let r = resolve_with(&m, &layers, &cache, &probe);
        assert!(r.remote.is_empty() && r.cached.contains(&Hash::of(b"texture n")));
        // no probe = the synchronous resolution, unchanged
        assert_eq!(resolve_with(&m, &layers, &cache, &Probe::none()), resolve(&m, &layers, &cache));
        // a failed read counts as "not there"; extra offers after the end are ignored
        let mut p = Probe::new(&m, 3);
        p.offer(None);
        p.offer(None);
        p.offer(None);
        p.offer(Some(b"late"));
        assert!(p.is_done() && p.found().is_empty() && p.mismatched == 0);
    }

    #[test]
    fn the_sharer_sends_only_what_the_server_lacks() {
        let m = manifest(&[(A, b"model bytes"), (B, b"texture d"), (C, b"texture n")]);
        let has: BTreeSet<Hash> = [Hash::of(b"model bytes"), Hash::of(b"texture d")].into();
        assert_eq!(to_send(&m, &has), vec![Hash::of(b"texture n")]);
        assert!(to_send(&m, &m.blobs().into_keys().collect()).is_empty());
    }
}
