use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use super::{ReadError, decode_entry, read_at, u32le};

// The version covers both the record layout and the SqPack decoder's output.
const NAMESPACE: &str = "sqpack-textures-v1";
const MAGIC: &[u8; 8] = b"XSTEX001";
const HEADER_BYTES: usize = 48;
const MIN_BYTES: usize = 64 * 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;
// Sixteen shards cap the total at 1 GiB and keep writes from scanning the entire cache.
const SHARD_BYTES: u64 = 64 * 1024 * 1024;
// Large scenes decode in parallel. Cache writes must never stall a loading or render
// task. A dropped entry can be filled on a later visit if the disk cannot keep up.
const MAX_QUEUED_BYTES: usize = 96 * 1024 * 1024;

/// Counters for eligible textures since the cache was enabled in this process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureCacheStats {
    pub hits: u64,
    pub misses: u64,
    /// Payload bytes served from disk cache.
    pub bytes_read: u64,
    /// Payload bytes successfully published to the cache.
    pub bytes_written: u64,
}

pub(crate) struct TextureCache {
    root: PathBuf,
    directory: OnceLock<Option<PathBuf>>,
    hits: AtomicU64,
    misses: AtomicU64,
    bytes_read: AtomicU64,
    writer: OnceLock<Option<Writer>>,
}

#[derive(Default)]
struct WriteStats {
    queued: AtomicUsize,
    published: AtomicU64,
}

struct Writer {
    tx: Option<mpsc::Sender<(Entry, Vec<u8>)>>,
    worker: Option<thread::JoinHandle<()>>,
    stats: Arc<WriteStats>,
}

impl Writer {
    fn start(directory: PathBuf) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<(Entry, Vec<u8>)>();
        let stats = Arc::<WriteStats>::default();
        let progress = Arc::clone(&stats);
        let worker = thread::Builder::new().name("texture-cache".into()).spawn(move || {
            for (entry, bytes) in rx {
                if TextureCache::store(&directory, &entry, &bytes).unwrap_or(false) {
                    progress.published.fetch_add(bytes.len() as u64, Relaxed);
                }
                progress.queued.fetch_sub(bytes.len(), Relaxed);
            }
        }).ok()?;
        Some(Self { tx: Some(tx), worker: Some(worker), stats })
    }

    fn enqueue(&self, entry: Entry, data: &[u8]) {
        let Some(tx) = &self.tx else { return };
        let len = data.len();
        if self.stats.queued.try_update(Relaxed, Relaxed, |n| {
            n.checked_add(len).filter(|sum| *sum <= MAX_QUEUED_BYTES)
        }).is_err() {
            return;
        }
        if tx.send((entry, data.to_vec())).is_err() {
            self.stats.queued.fetch_sub(len, Relaxed);
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Drain pending files before a directory change or a clean shutdown.
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(PartialEq, Eq)]
struct Generation {
    modified: SystemTime,
    len: u64,
}

impl Generation {
    fn of(file: &File) -> Option<Self> {
        let metadata = file.metadata().ok()?;
        Some(Self { modified: metadata.modified().ok()?, len: metadata.len() })
    }
}

struct Entry {
    key: [u8; 32],
    path: PathBuf,
    size: usize,
}

impl Entry {
    fn new(directory: &Path, dat: &Path, offset: u64, generation: &Generation, head: &[u8], size: usize) -> Option<Self> {
        let dat = std::path::absolute(dat).ok()?;
        let modified = generation.modified.duration_since(UNIX_EPOCH).ok()?;
        let dat = dat.as_os_str().as_encoded_bytes();
        let mut key = Sha256::new();
        key.update(MAGIC);
        key.update((dat.len() as u64).to_le_bytes());
        key.update(dat);
        key.update(generation.len.to_le_bytes());
        key.update(modified.as_secs().to_le_bytes());
        key.update(modified.subsec_nanos().to_le_bytes());
        key.update(offset.to_le_bytes());
        key.update(head);
        let digest = key.finalize();
        let hex = format!("{digest:x}");
        let path = directory.join(&hex[..1]).join(format!("{hex}.texcache"));
        Some(Self { key: digest.into(), path, size })
    }

    fn read(&self) -> Option<Vec<u8>> {
        let metadata = fs::symlink_metadata(&self.path).ok()?;
        if !is_regular(&metadata) || metadata.len() != (HEADER_BYTES + self.size) as u64 {
            return None;
        }
        let mut file = File::open(&self.path).ok()?;
        let mut header = [0; HEADER_BYTES];
        file.read_exact(&mut header).ok()?;
        if &header[..8] != MAGIC || header[8..40] != self.key || header[40..44] != (self.size as u32).to_le_bytes() {
            return None;
        }
        let mut data = vec![0; self.size];
        file.read_exact(&mut data).ok()?;
        (header[44..48] == crc32fast::hash(&data).to_le_bytes()).then_some(data)
    }

    fn publish(&self, pending: &Path, data: &[u8]) -> io::Result<()> {
        let mut temp = OpenOptions::new().write(true).create_new(true).open(pending)?;
        let mut header = [0; HEADER_BYTES];
        header[..8].copy_from_slice(MAGIC);
        header[8..40].copy_from_slice(&self.key);
        header[40..44].copy_from_slice(&(self.size as u32).to_le_bytes());
        header[44..48].copy_from_slice(&crc32fast::hash(data).to_le_bytes());
        let written = temp.write_all(&header).and_then(|()| temp.write_all(data));
        drop(temp);
        let published = written.and_then(|()| fs::rename(pending, &self.path));
        if published.is_err() {
            let _ = fs::remove_file(pending);
        }
        published
    }
}

impl TextureCache {
    pub(crate) fn open(directory: &Path) -> Option<Self> {
        // Detecting a game install also happens with full XPKs. Don't create
        // anything on disk until a cacheable SqPack texture is actually used.
        let root = std::path::absolute(directory).ok()?;
        if present(&root.join(NAMESPACE)).ok()?.is_some_and(|m| !m.is_dir() || is_reparse_point(&m)) {
            return None;
        }
        Some(Self {
            root,
            directory: OnceLock::new(),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            bytes_read: AtomicU64::new(0),
            writer: OnceLock::new(),
        })
    }

    pub(crate) fn stats(&self) -> TextureCacheStats {
        TextureCacheStats {
            hits: self.hits.load(Relaxed),
            misses: self.misses.load(Relaxed),
            bytes_read: self.bytes_read.load(Relaxed),
            bytes_written: self.writer.get().and_then(Option::as_ref)
                .map_or(0, |w| w.stats.published.load(Relaxed)),
        }
    }

    pub(crate) fn read_texture(&self, dat: &File, path: &Path, offset: u64) -> Result<Vec<u8>, ReadError> {
        let head = read_at(dat, offset, 24)?;
        let size = u32le(&head, 8)? as usize;
        let decode = || decode_entry(dat, offset, &head);
        if !(MIN_BYTES..=MAX_BYTES).contains(&size) || !matches!(u32le(&head, 4)?, 2 | 4) {
            return decode();
        }
        let Some(generation) = Generation::of(dat) else { return decode() };
        let Some(directory) = self.directory.get_or_init(|| {
            fs::create_dir_all(&self.root).ok()?;
            let directory = self.root.canonicalize().ok()?.join(NAMESPACE);
            ensure_dir(&directory).ok()?;
            Some(directory)
        }) else { return decode() };
        let Some(entry) = Entry::new(directory, path, offset, &generation, &head, size) else { return decode() };
        if let Some(data) = entry.read() {
            self.hits.fetch_add(1, Relaxed);
            self.bytes_read.fetch_add(size as u64, Relaxed);
            return Ok(data);
        }
        self.misses.fetch_add(1, Relaxed);
        let data = decode()?;
        if data.len() == size && Generation::of(dat).as_ref() == Some(&generation) {
            if let Some(writer) = self.writer.get_or_init(|| Writer::start(directory.clone())) {
                writer.enqueue(entry, &data);
            }
        }
        Ok(data)
    }

    fn store(directory: &Path, entry: &Entry, data: &[u8]) -> io::Result<bool> {
        let shard = entry.path.parent().unwrap();
        ensure_dir(directory)?;
        ensure_dir(shard)?;
        let lock_path = shard.join(".write-lock");
        if present(&lock_path)?.is_some_and(|metadata| !is_regular(&metadata)) {
            return Ok(false);
        }
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path)?;
        if lock.try_lock().is_err() || entry.read().is_some() {
            return Ok(false);
        }
        let pending = shard.join(".pending");
        if let Some(metadata) = present(&pending)? {
            if !is_regular(&metadata) {
                return Ok(false);
            }
            fs::remove_file(&pending)?;
        }
        if make_room(shard, &entry.path, (HEADER_BYTES + data.len()) as u64, SHARD_BYTES)? {
            entry.publish(&pending, data)?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn present(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

fn is_reparse_point(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn is_regular(metadata: &Metadata) -> bool {
    metadata.is_file() && !is_reparse_point(metadata)
}

fn ensure_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() && !is_reparse_point(&metadata) {
        Ok(())
    } else {
        Err(io::Error::other("cache directory redirected"))
    }
}

fn make_room(shard: &Path, destination: &Path, incoming: u64, budget: u64) -> io::Result<bool> {
    let mut total = incoming;
    let mut old = Vec::new();
    for candidate in fs::read_dir(shard)? {
        let candidate = candidate?;
        let name = candidate.file_name();
        let Some(key) = name.to_str().and_then(|name| name.strip_suffix(".texcache")) else { continue };
        if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
            continue;
        }
        let path = candidate.path();
        let metadata = candidate.metadata()?;
        if is_regular(&metadata) && path != destination {
            total = total.saturating_add(metadata.len());
            old.push((metadata.modified().unwrap_or(UNIX_EPOCH), path, metadata.len()));
        }
    }
    if total > budget {
        old.sort_unstable();
        for (_, path, len) in old {
            if fs::remove_file(path).is_ok() {
                total -= len;
                if total <= budget {
                    return Ok(true);
                }
            }
        }
    }
    Ok(total <= budget)
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::time::Duration;

    use super::*;
    use crate::overlay::Overlay;
    use crate::sqpack::{SqPack, hash, tests::index_file};

    const TEXTURE: &str = "chara/test/large.tex";
    const SMALL: &str = "chara/test/small.tex";
    const MODEL: &str = "chara/test/same-bytes.mdl";
    const LOOSE: &str = "chara/test/loose.tex";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("xivsim-texture-cache-{name}-{}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn archive_entry(byte: u8, size: usize) -> Vec<u8> {
        let payload = vec![byte; size];
        let compressed = miniz_oxide::deflate::compress_to_vec(&payload, 6);
        let block_bytes = 16 + compressed.len() as u32;
        let mut entry = Vec::new();
        for word in [46u32, 4, (80 + size) as u32, 0, 0, 1, 80, block_bytes, size as u32, 0, 1] {
            entry.extend(word.to_le_bytes());
        }
        entry.extend((block_bytes as u16).to_le_bytes());
        entry.extend([0; 80]);
        for word in [16u32, 0, compressed.len() as u32, size as u32] {
            entry.extend(word.to_le_bytes());
        }
        entry.extend(compressed);
        entry
    }

    fn write_dat(path: &Path, byte: u8, nanos: u32) {
        let mut dat = File::create(path).unwrap();
        let mut bytes = vec![0; 0x800];
        bytes.extend(archive_entry(byte, MIN_BYTES));
        bytes.resize(0x1000, 0);
        bytes.extend(archive_entry(byte, 32));
        dat.write_all(&bytes).unwrap();
        dat.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, nanos))).unwrap();
    }

    fn install(archive: &Path) -> PathBuf {
        let repo = archive.join("ffxiv");
        fs::create_dir_all(&repo).unwrap();
        let rows: Vec<_> = [(TEXTURE, 0x800u32), (MODEL, 0x800), (SMALL, 0x1000)]
            .iter()
            .map(|(path, offset)| [hash(path).to_le_bytes(), (offset / 8).to_le_bytes()].concat())
            .collect();
        fs::write(repo.join("040000.win32.index2"), index_file(&rows)).unwrap();
        let dat = repo.join("040000.win32.dat0");
        write_dat(&dat, 42, 100_000_000);
        dat
    }

    fn assert_texture(bytes: Vec<u8>, expected: u8) {
        assert_eq!(bytes.len(), MIN_BYTES + 80);
        assert_eq!(&bytes[..80], &[0; 80]);
        assert!(bytes[80..].iter().all(|&b| b == expected));
    }

    fn wait_for_writer(sq: &SqPack) {
        let writer = sq.texture_cache.as_ref().unwrap().writer.get().unwrap().as_ref().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while writer.stats.queued.load(Relaxed) != 0 {
            assert!(std::time::Instant::now() < deadline, "cache writer stalled");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn cache_survives_reopen_repairs_corruption_and_tracks_archive_updates() {
        let scratch = Scratch::new("reuse");
        let archive = scratch.0.join("archive");
        let folder = scratch.0.join("loose");
        let directory = scratch.0.join("cache");
        let dat = install(&archive);
        fs::create_dir(&directory).unwrap();
        let occupied = directory.join(NAMESPACE);
        fs::write(&occupied, b"existing file").unwrap();
        let uncached = SqPack::open(&archive).with_texture_cache(&directory);
        assert_eq!(uncached.texture_cache_stats(), None);
        assert_texture(uncached.read(TEXTURE).unwrap(), 42);
        assert_eq!(fs::read(&occupied).unwrap(), b"existing file");
        fs::remove_file(occupied).unwrap();
        drop(uncached);
        fs::create_dir_all(folder.join("chara/test")).unwrap();
        fs::write(folder.join(LOOSE), vec![3; MIN_BYTES]).unwrap();
        let overlay = || Overlay::Stack(vec![Overlay::Folder(folder.clone()), Overlay::Archives(SqPack::open(&archive))]);
        let sq = SqPack::open(&scratch.0).with_texture_cache(&directory).with_overlay(overlay());
        assert_eq!(sq.read(LOOSE).unwrap(), vec![3; MIN_BYTES]);
        assert_eq!(sq.read(SMALL).unwrap().len(), 112);
        assert_texture(sq.read(MODEL).unwrap(), 42);
        assert_eq!(sq.texture_cache_stats(), Some(TextureCacheStats::default()));
        assert!(!directory.join(NAMESPACE).exists());
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        wait_for_writer(&sq);
        assert_eq!(sq.texture_cache_stats().unwrap().bytes_written, (MIN_BYTES + 80) as u64);
        drop(sq);

        let sq = SqPack::open(&scratch.0).with_overlay(overlay()).with_texture_cache(&directory);
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        assert_eq!(sq.texture_cache_stats().unwrap().hits, 1);
        assert_eq!(sq.texture_cache_stats().unwrap().bytes_read, (MIN_BYTES + 80) as u64);
        let path = fs::read_dir(directory.join(NAMESPACE)).unwrap()
            .flat_map(|shard| fs::read_dir(shard.unwrap().path()).unwrap())
            .map(|leaf| leaf.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "texcache"))
            .unwrap();
        let mut corrupt = fs::read(&path).unwrap();
        corrupt[HEADER_BYTES + 80] ^= 0xFF;
        fs::write(&path, corrupt).unwrap();
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        wait_for_writer(&sq);
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        assert_eq!(sq.texture_cache_stats().unwrap().hits, 2);
        assert_eq!(sq.texture_cache_stats().unwrap().misses, 1);
        drop(sq);

        write_dat(&dat, 43, 200_000_000);
        let sq = SqPack::open(&archive).with_texture_cache(&directory);
        assert_texture(sq.read(TEXTURE).unwrap(), 43);
        assert_eq!(sq.texture_cache_stats().unwrap().misses, 1);
    }

    #[test]
    fn concurrent_misses_publish_one_complete_entry() {
        let scratch = Scratch::new("writers");
        let archive = scratch.0.join("archive");
        install(&archive);
        let sq = SqPack::open(&archive).with_texture_cache(&scratch.0.join("cache"));
        assert!(!scratch.0.join("cache").exists());
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    assert_texture(sq.read(TEXTURE).unwrap(), 42);
                });
            }
        });
        wait_for_writer(&sq);
        assert_eq!(sq.texture_cache_stats().unwrap().bytes_written, (MIN_BYTES + 80) as u64);
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        assert!(sq.texture_cache_stats().unwrap().hits > 0);
    }

    #[test]
    fn closing_the_archive_drains_queued_writes_and_full_queues_never_block() {
        let dir = Scratch::new("drain");
        let archive = dir.0.join("archive");
        install(&archive);
        let open = || SqPack::open(&archive).with_texture_cache(&dir.0.join("cache"));
        {
            let sq = open();
            assert_texture(sq.read(TEXTURE).unwrap(), 42);
        }
        let sq = open();
        assert_texture(sq.read(TEXTURE).unwrap(), 42);
        assert_eq!(sq.texture_cache_stats().unwrap().hits, 1);
        assert!(sq.texture_cache.as_ref().unwrap().writer.get().is_none());

        // Simulate a saturated disk with an intentionally unconsumed channel.
        let (tx, rx) = mpsc::channel();
        let writer = Writer { tx: Some(tx), worker: None, stats: Arc::default() };
        writer.stats.queued.store(MAX_QUEUED_BYTES, Relaxed);
        writer.enqueue(Entry { key: [0; 32], path: PathBuf::new(), size: MIN_BYTES }, &[0; MIN_BYTES]);
        assert!(rx.try_recv().is_err());
        assert_eq!(writer.stats.queued.load(Relaxed), MAX_QUEUED_BYTES);
    }

    #[test]
    fn pruning_removes_only_cache_entries() {
        let dir = Scratch::new("prune");
        let evicted = dir.0.join(format!("{}.texcache", "a".repeat(64)));
        let destination = dir.0.join(format!("{}.texcache", "b".repeat(64)));
        let unrelated = dir.0.join("notes.texcache");
        fs::write(&evicted, [0; 16]).unwrap();
        fs::write(&unrelated, [0; 42]).unwrap();
        assert!(make_room(&dir.0, &destination, 10, 20).unwrap());
        assert!(!evicted.exists());
        assert_eq!(fs::read(unrelated).unwrap(), [0; 42]);
    }
}
