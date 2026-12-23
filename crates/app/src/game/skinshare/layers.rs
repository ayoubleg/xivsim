//! Where the files of an announced appearance are read from at home, and the reader the model loader gets for it
//! (docs/tech/skin-share.md sections 8 and 12 bis). Layers in order: the installed game with its overlay, then the packs' `game/` folders
//! (`packs/*/game`), then the cache of files received (named by their hash). A file counts at home only when its path AND its hash
//! agree with the manifest (`xivsim_skinshare::resolve`). Read only on every layer.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bevy::tasks::BoxedFuture;
use xivsim_render::model::load::FileReader;
use xivsim_skinshare::{FileSource, Hash, LruCache, Manifest};

/// The cache of files received: on disk natively (files named by their hash), in memory in the browser.
#[cfg(not(target_arch = "wasm32"))]
pub type Store = xivsim_skinshare::FsStore;
#[cfg(target_arch = "wasm32")]
pub type Store = xivsim_skinshare::MemStore;
pub type Cache = Arc<Mutex<LruCache<Store>>>;

/// Seconds since the epoch: the clock of the cache's last-access order.
pub fn unix_now() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }
}

/// The private pack of the 8.0 character files (`packs/chara_8.0`): the files of a hosted pack that a player never sends.
pub const PACK_8_0: &str = "chara_8.0";

/// The label of the layer of that pack (`pack_game_folders`).
pub const PACK_8_0_LAYER: &str = "pack chara_8.0";

/// A layer of files at home, by game path.
pub type Layer = Box<dyn FileSource + Send + Sync>;

/// The layers and their labels, in order of preference.
#[derive(Default)]
pub struct Layers {
    pub list: Vec<(String, Layer)>,
}

impl Layers {
    /// Resolution of a manifest against the layers and the cache: which files are at home, in which layer, which remain to ask the server.
    pub fn resolve(&self, m: &Manifest, cache: &LruCache<Store>) -> xivsim_skinshare::resolve::Resolution {
        let layers: Vec<xivsim_skinshare::resolve::Layer> = self.list.iter().map(|(label, src)| xivsim_skinshare::resolve::Layer { label, src: src.as_ref() }).collect();
        xivsim_skinshare::resolve::resolve(m, &layers, cache)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use crate::game::actors::chara::GameDir;
    use xivsim_xivformats::GameSource;

    /// The installed game (and the benchmark folder laid over it).
    pub struct GameLayer(pub Arc<GameDir>);

    impl FileSource for GameLayer {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            if !xivsim_skinshare::valid_path(path) {
                return None;
            }
            self.0.read(path).ok()
        }
    }

    /// A folder laid out like the game's (`packs/<id>/game`): `chara/...` below it.
    pub struct FolderLayer(pub std::path::PathBuf);

    impl FileSource for FolderLayer {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            if !xivsim_skinshare::valid_path(path) {
                return None; // also keeps `..` and absolute paths out
            }
            std::fs::read(self.0.join(path)).ok()
        }
    }

    /// Every `game` folder of the packs folder `packs_dir` (`packs/chara_8.0/game`, `packs/tea/game`, ...), in name order.
    pub fn pack_game_folders(packs_dir: &std::path::Path) -> Vec<(String, FolderLayer)> {
        // `XIVSIM_NO_CHARA_PACK` (any non-empty value) turns the 8.0 character pack off for this process, here as for the overlay of the game folder
        let no_8 = std::env::var_os("XIVSIM_NO_CHARA_PACK").is_some_and(|v| !v.is_empty());
        let mut out: Vec<(String, FolderLayer)> = std::fs::read_dir(packs_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| !(no_8 && e.file_name() == PACK_8_0))
            .filter(|e| e.path().join("game").is_dir())
            .map(|e| (format!("pack {}", e.file_name().to_string_lossy()), FolderLayer(e.path().join("game"))))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::{pack_game_folders, GameLayer};

/// The reader of a shared look: the paths of its manifest, from the layer that holds the file at home, else from the cache. Any other
/// path is not found: a description that names a file outside the manifest reaches nothing.
pub struct ManifestReader {
    by_path: HashMap<String, Hash>,
    layers: Arc<Layers>,
    /// hash -> index of the layer that holds it at home
    at_home: BTreeMap<Hash, usize>,
    cache: Cache,
    /// files settled for (hosted pack files that nobody could give): the figure reads its OWN copy of the same path, whatever its hash
    absent: std::collections::BTreeSet<Hash>,
    /// the pack mounted in the page, readable only asynchronously (`probe_pack`): the files it holds are `at_home` under the index
    /// `layers.list.len()`, one past the synchronous layers
    pack: Option<Arc<dyn FileReader>>,
}

/// How one read is served.
enum Source {
    Done(Result<Vec<u8>, String>),
    /// the mounted pack, then (if it fails now) the cache
    Pack(BoxedFuture<'static, Result<Vec<u8>, String>>, Hash, String),
}

impl ManifestReader {
    pub fn new(m: &Manifest, layers: Arc<Layers>, at_home: BTreeMap<Hash, usize>, cache: Cache) -> ManifestReader {
        ManifestReader { by_path: m.files.iter().map(|f| (f.path.clone(), f.sha256)).collect(), layers, at_home, cache, absent: Default::default(), pack: None }
    }

    /// The pack mounted in the page, behind the layers' indices (see `xivsim_skinshare::resolve::Probe`).
    pub fn with_pack(mut self, pack: Option<Arc<dyn FileReader>>) -> ManifestReader {
        self.pack = pack;
        self
    }

    /// Files to draw without: for each, the receiver's own file at the same path (the game before 8.0) or nothing.
    pub fn with_absent(mut self, absent: std::collections::BTreeSet<Hash>) -> ManifestReader {
        self.absent = absent;
        self
    }

    fn get(&self, game_path: &str) -> Source {
        let Some(path) = game_path.strip_prefix("game/") else { return Source::Done(Err(format!("{game_path}: not a game file"))) };
        let Some(hash) = self.by_path.get(path) else { return Source::Done(Err(format!("{path}: not in the shared appearance"))) };
        if self.absent.contains(hash) {
            return Source::Done(self.layers.list.iter().find_map(|(_, l)| l.read(path)).ok_or_else(|| format!("{path}: not available (the server hosts no pack that has it)")));
        }
        if let Some(i) = self.at_home.get(hash) {
            if let Some(b) = self.layers.list.get(*i).and_then(|(_, l)| l.read(path)) {
                return Source::Done(Ok(b));
            }
            if let (true, Some(pack)) = (*i == self.layers.list.len(), &self.pack) {
                return Source::Pack(pack.read(game_path), *hash, path.to_string());
            }
        }
        Source::Done(self.from_cache(hash, path))
    }

    fn from_cache(&self, hash: &Hash, path: &str) -> Result<Vec<u8>, String> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.get(hash, unix_now()).ok_or_else(|| format!("{path}: not in the cache"))
    }
}

impl FileReader for ManifestReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        match self.get(path) {
            Source::Done(r) => Box::pin(async move { r }),
            Source::Pack(fut, hash, path) => {
                let cache = self.cache.clone();
                Box::pin(async move {
                    match fut.await {
                        // the probe checked this file (size and hash) when the look was resolved; the pack does not change under a session
                        Ok(b) => Ok(b),
                        Err(e) => cache.lock().unwrap_or_else(|e| e.into_inner()).get(&hash, unix_now()).ok_or_else(|| format!("{path}: the pack no longer gives it ({e})")),
                    }
                })
            }
        }
    }
}

/// Probes the pack mounted in the page for every file of the manifest (one read at a time, each answer hashed and dropped), the way the
/// native build looks into `packs/*/game`. `stop` ends it early (the look is gone); the files not reached are asked of the share.
pub async fn probe_pack(pack: Arc<dyn FileReader>, probe: Arc<Mutex<xivsim_skinshare::resolve::Probe>>, stop: Arc<std::sync::atomic::AtomicBool>) {
    loop {
        let wanted = probe.lock().unwrap_or_else(|e| e.into_inner()).wanted().cloned();
        let Some(w) = wanted else { break };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // an error and "not there" both mean: ask the share
        let bytes = pack.read(&format!("game/{}", w.path)).await.ok();
        probe.lock().unwrap_or_else(|e| e.into_inner()).offer(bytes.as_deref());
    }
}

/// The files of a received converted skin: its manifest's relative paths, read from the cache of files received (by hash).
pub struct CacheFiles {
    by_path: HashMap<String, Hash>,
    cache: Cache,
}

impl CacheFiles {
    pub fn new(m: &Manifest, cache: Cache) -> CacheFiles {
        CacheFiles { by_path: m.files.iter().map(|f| (f.path.clone(), f.sha256)).collect(), cache }
    }
}

impl FileSource for CacheFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let hash = self.by_path.get(path)?;
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(hash, unix_now())
    }
}

/// What the local figure shares: its index as text and the files its model has read so far.
pub struct LocalShare {
    /// the `[npc."<key>"]` index of the look, as text (the description of the manifest)
    pub description: String,
    rec: Arc<Recorder>,
}

impl LocalShare {
    /// Game paths read so far, and how many reads there were (a count that stops changing says the model is loaded).
    pub fn paths(&self) -> (Vec<String>, u64) {
        (self.rec.seen.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect(), self.rec.reads.load(Ordering::Relaxed))
    }
}

#[derive(Default)]
struct Recorder {
    seen: Mutex<BTreeSet<String>>,
    reads: AtomicU64,
}

struct Recording {
    inner: Arc<dyn FileReader>,
    rec: Arc<Recorder>,
}

impl FileReader for Recording {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let fut = self.inner.read(path);
        let (rec, path) = (self.rec.clone(), path.to_string());
        Box::pin(async move {
            let r = fut.await;
            if r.is_ok() {
                if let Some(p) = path.strip_prefix("game/") {
                    if rec.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(p.to_string()) {
                        rec.reads.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            r
        })
    }

    /// (only the creator's preview has one, and it shares nothing: the files a texture served from the memo did not read are not noted)
    fn memo(&self) -> Option<&xivsim_render::model::load::TexMemo> {
        self.inner.memo()
    }
}

/// Wraps the reader of the local figure so the files its model reads are noted.
pub fn record(reader: Arc<dyn FileReader>, description: String) -> (Arc<dyn FileReader>, LocalShare) {
    let rec = Arc::new(Recorder::default());
    (Arc::new(Recording { inner: reader, rec: rec.clone() }), LocalShare { description, rec })
}
