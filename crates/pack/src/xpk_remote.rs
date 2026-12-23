//! An `.xpk` over HTTP `Range` requests (browser build). Same archive as [`crate::xpk`], other transport: the end of the
//! file (end of central directory, ZIP64 if needed), then the directory, then each entry by its byte range. Requests for
//! entries that are close in the file are merged into one range; entries asked at the same moment by several tasks
//! are planned together (each task waits one tick before it sends its request, see [`RemoteArchive::read`]).
//!
//! The transport is the [`RangeFetch`] trait (the app implements it with `fetch` and a `Range` header; tests with a
//! byte vector), so nothing here depends on the browser. Single-threaded by design (`Rc`, `RefCell`): the wasm main thread.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::Poll;

use crate::source::{MemorySource, PackPath};
use crate::xpk::*;

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + 'a>>;

/// Message of a server that ignores `Range` (the transport returns it when it gets a 200 for a ranged request).
pub const NO_RANGE: &str = "the server does not support HTTP Range requests (it answered with the whole file): serve the .xpk with a server that handles Range (tools/serve-web.py, the Cloudflare Worker, nginx, any static host)";

pub trait RangeFetch {
    /// The last `n` bytes of the file and the length of the whole file (`Range: bytes=-n`, `Content-Range`).
    fn fetch_tail<'a>(&'a self, url: &'a str, n: u64) -> Fut<'a, (Vec<u8>, u64)>;
    /// `len` bytes from `start`. Must fail with [`NO_RANGE`] on a 200.
    fn fetch_range<'a>(&'a self, url: &'a str, start: u64, len: u64) -> Fut<'a, Vec<u8>>;
    /// Gives other tasks the chance to run (a timer of `ms` milliseconds; `0` = next tick).
    fn sleep_ms<'a>(&'a self, ms: u32) -> Fut<'a, ()>;
    /// Whether long decompressions are cut in slices with a `sleep_ms(0)` between them (the browser, where the page
    /// shares one thread with the drawing); `false` = decoded in one piece.
    fn slices(&self) -> bool {
        false
    }
}

/// Output of a zstd entry decoded between two yields (bytes): about 10-20 ms of wasm.
const DECODE_SLICE: usize = 384 * 1024;

/// Two entries whose ranges are at most this far apart (bytes) are fetched in one request: the gap is read and dropped.
pub const MERGE_GAP: u64 = 32 * 1024;
/// A merged range never grows past this size.
pub const MAX_RANGE: u64 = 12 * 1024 * 1024;
const TAIL: u64 = 64 * 1024;

/// Groups the entries (by index in `dir`) into ranges: sorted by offset, merged while the gap is small and the range
/// not too big. Returns `(start, end, entry indexes)`.
pub fn plan_ranges(dir: &Directory, idx: &[usize], gap: u64, max: u64) -> Vec<(u64, u64, Vec<usize>)> {
    let mut v: Vec<usize> = idx.to_vec();
    v.sort_by_key(|&i| dir.entries[i].offset);
    let mut out: Vec<(u64, u64, Vec<usize>)> = Vec::new();
    for i in v {
        let e = &dir.entries[i];
        let (s, en) = (e.offset, e.span_end());
        match out.last_mut() {
            Some((rs, re, list)) if s <= *re + gap && en.max(*re) - *rs <= max => {
                *re = en.max(*re);
                list.push(i);
            }
            _ => out.push((s, en, vec![i])),
        }
    }
    out
}

/// A range that serves a request for a single small entry is widened to this size with the entries that follow it in the
/// same folder (they are contiguous in the archive and usually wanted next: the textures of an effect, the files of a model).
pub const READ_AHEAD: u64 = 256 * 1024;
/// Entries fetched but not asked for yet are kept only while the memory held stays under this size.
pub const READ_AHEAD_CACHE: u64 = 64 * 1024 * 1024;

fn parent(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(p, _)| p)
}

/// Widens each range with the entries after its last one (`order` = entry indexes by offset) while they share the
/// folder of that last entry and the range stays within `limit` bytes. Entries that are already in the range are untouched.
pub fn widen_ranges(dir: &Directory, order: &[usize], ranges: Vec<(u64, u64, Vec<usize>)>, limit: u64) -> Vec<(u64, u64, Vec<usize>)> {
    ranges
        .into_iter()
        .map(|(s, mut e, list)| {
            let last = list.iter().copied().max_by_key(|&i| dir.entries[i].offset).unwrap_or(0);
            let folder = parent(&dir.entries[last].name);
            let mut p = order.partition_point(|&i| dir.entries[i].offset <= dir.entries[last].offset);
            while let Some(&n) = order.get(p) {
                let en = &dir.entries[n];
                if parent(&en.name) != folder || en.span_end() - s > limit || en.offset < e {
                    break;
                }
                e = en.span_end();
                p += 1;
            }
            (s, e, list)
        })
        .collect()
}

#[derive(Default)]
struct State {
    /// stored bytes of entries fetched and not read yet, and their total size
    raw_bytes: u64,
    raw: HashMap<usize, Vec<u8>>,
    inflight: HashSet<usize>,
    wanted: BTreeSet<usize>,
    failed: HashMap<usize, String>,
}

pub struct RemoteArchive {
    fetch: Rc<dyn RangeFetch>,
    pub url: String,
    pub dir: Directory,
    pub meta: XpkMeta,
    pub file_len: u64,
    state: RefCell<State>,
    /// entry indexes by offset in the file
    order: Vec<usize>,
    /// requests sent and bytes received since the archive was opened (the directory reads included)
    pub requests: Cell<u32>,
    pub bytes: Cell<u64>,
    /// the logic layers once downloaded: a second mount of the same archive (change of fight, back to the home board) reads none of them again
    layers: RefCell<Option<Layers>>,
    /// bytes decoded since the thread was last given back (see `decode`)
    debt: Cell<usize>,
}

type Layers = (MemorySource, Option<MemorySource>);

/// Polls all the futures until every one is done (a minimal `join_all`).
async fn join_all<'a, T>(futs: Vec<Pin<Box<dyn Future<Output = T> + 'a>>>) -> Vec<T> {
    let mut futs: Vec<Option<Pin<Box<dyn Future<Output = T> + 'a>>>> = futs.into_iter().map(Some).collect();
    let mut out: Vec<Option<T>> = futs.iter().map(|_| None).collect();
    std::future::poll_fn(move |cx| {
        let mut pending = false;
        for (i, f) in futs.iter_mut().enumerate() {
            if let Some(fut) = f {
                match fut.as_mut().poll(cx) {
                    Poll::Ready(v) => {
                        out[i] = Some(v);
                        *f = None;
                    }
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(out.iter_mut().map(|o| o.take().unwrap()).collect::<Vec<T>>())
        }
    })
    .await
}

impl RemoteArchive {
    /// Reads the end of the file, the central directory and `xpk.toml`: 3 requests (2 when the directory fits in the tail).
    pub async fn open(fetch: Rc<dyn RangeFetch>, url: &str) -> Result<Rc<RemoteArchive>, String> {
        let mut requests = 0u32;
        let mut bytes = 0u64;
        let (tail, total) = fetch.fetch_tail(url, TAIL).await.map_err(|e| format!("{url}: {e}"))?;
        requests += 1;
        bytes += tail.len() as u64;
        let loc = locate_directory(&tail, total).map_err(|e| format!("{url}: {e}"))?;
        if loc.cd_offset.checked_add(loc.cd_size).is_none_or(|e| e > total) {
            return Err(format!("{url}: central directory outside the file (truncated archive?)"));
        }
        let tail_start = total - tail.len() as u64;
        let cd: Vec<u8> = if loc.cd_offset >= tail_start {
            let s = (loc.cd_offset - tail_start) as usize;
            tail[s..s + loc.cd_size as usize].to_vec()
        } else {
            let head_len = tail_start - loc.cd_offset;
            let mut v = fetch.fetch_range(url, loc.cd_offset, head_len).await.map_err(|e| format!("{url}: {e}"))?;
            requests += 1;
            bytes += v.len() as u64;
            let rest = loc.cd_size.saturating_sub(head_len) as usize;
            v.extend_from_slice(&tail[..rest.min(tail.len())]);
            v
        };
        let mut dir = Directory::parse(&cd, loc.count).map_err(|e| format!("{url}: {e}"))?;
        let m = dir.get(META).ok_or_else(|| format!("{url}: not an .xpk: no xpk.toml entry"))?.clone();
        // the alias entry (format 2) follows xpk.toml: one request for both when they touch
        let al = dir.get(ALIAS).cloned();
        let end = al.as_ref().filter(|a| a.offset >= m.span_end() && a.offset - m.span_end() < 4096).map_or(m.span_end(), |a| a.span_end());
        let raw = fetch.fetch_range(url, m.offset, end - m.offset).await.map_err(|e| format!("{url}: {e}"))?;
        requests += 1;
        bytes += raw.len() as u64;
        let data = &raw[(m.data_start() - m.offset) as usize..(m.span_end() - m.offset) as usize];
        let meta = parse_meta(&decode_entry(&m, data)?).map_err(|e| format!("{url}: {e}"))?;
        if let Some(a) = al {
            let abytes = if a.span_end() <= end {
                raw[(a.data_start() - m.offset) as usize..(a.span_end() - m.offset) as usize].to_vec()
            } else {
                requests += 1;
                let r = fetch.fetch_range(url, a.offset, a.span_end() - a.offset).await.map_err(|e| format!("{url}: {e}"))?;
                bytes += r.len() as u64;
                r[(a.data_start() - a.offset) as usize..].to_vec()
            };
            dir.set_aliases(parse_aliases(&decode_entry(&a, &abytes)?)?).map_err(|e| format!("{url}: {e}"))?;
        }
        let mut order: Vec<usize> = (0..dir.entries.len()).collect();
        order.sort_by_key(|&i| dir.entries[i].offset);
        Ok(Rc::new(RemoteArchive {
            fetch,
            url: url.to_string(),
            order,
            dir,
            meta,
            file_len: total,
            state: RefCell::new(State::default()),
            requests: Cell::new(requests),
            bytes: Cell::new(bytes),
            layers: RefCell::new(None),
            debt: Cell::new(0),
        }))
    }

    pub fn has(&self, name: &str) -> bool {
        self.dir.get(name).is_some()
    }

    /// Fetches the entries `idx` (not already here or on their way) with merged ranges, ranges in parallel. With
    /// `ahead`, each range is widened with the entries that follow in the same folder ([`widen_ranges`]) and those are
    /// kept for the next reads (while the memory they take stays under [`READ_AHEAD_CACHE`]).
    async fn fetch_batch(&self, idx: Vec<usize>, ahead: bool) {
        let todo: Vec<usize> = {
            let mut st = self.state.borrow_mut();
            let v: Vec<usize> = idx.into_iter().filter(|i| !st.raw.contains_key(i) && !st.inflight.contains(i)).collect();
            for i in &v {
                st.inflight.insert(*i);
                st.wanted.remove(i);
            }
            v
        };
        if todo.is_empty() {
            return;
        }
        let mut ranges = plan_ranges(&self.dir, &todo, MERGE_GAP, MAX_RANGE);
        if ahead {
            ranges = widen_ranges(&self.dir, &self.order, ranges, READ_AHEAD);
        }
        let futs: Vec<Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + '_>>> = ranges
            .iter()
            .map(|(s, e, _)| {
                let f = self.fetch.fetch_range(&self.url, *s, e - s);
                Box::pin(f) as Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + '_>>
            })
            .collect();
        let results = join_all(futs).await;
        for ((s, e, list), res) in ranges.into_iter().zip(results) {
            self.requests.set(self.requests.get() + 1);
            match res {
                Ok(buf) if buf.len() as u64 == e - s => {
                    self.bytes.set(self.bytes.get() + buf.len() as u64);
                    // every entry that lies wholly in the range (the asked ones, the ones in the gaps, the read-ahead)
                    let first = self.order.partition_point(|&i| self.dir.entries[i].offset < s);
                    for &i in self.order[first..].iter().take_while(|&&i| self.dir.entries[i].span_end() <= e) {
                        let asked = list.contains(&i);
                        let en = &self.dir.entries[i];
                        let at = (en.offset - s) as usize;
                        // the local header says where the data starts (no extra field in our archives)
                        let elen = u16::from_le_bytes([buf[at + 28], buf[at + 29]]) as usize;
                        let ds = at + LOCAL_LEN as usize + en.name.len() + elen;
                        let de = ds + en.csize as usize;
                        let mut st = self.state.borrow_mut();
                        if asked {
                            st.inflight.remove(&i);
                        } else if st.raw.contains_key(&i) || st.inflight.contains(&i) || st.raw_bytes >= READ_AHEAD_CACHE {
                            continue;
                        }
                        if de <= buf.len() {
                            st.raw_bytes += en.csize;
                            st.raw.insert(i, buf[ds..de].to_vec());
                        } else if asked {
                            st.failed.insert(i, format!("{}: local header with an extra field, not supported", en.name));
                        }
                    }
                }
                other => {
                    let msg = match other {
                        Ok(b) => format!("range {s}-{e}: got {} bytes", b.len()),
                        Err(m) => m,
                    };
                    let mut st = self.state.borrow_mut();
                    for i in list {
                        st.inflight.remove(&i);
                        st.failed.insert(i, format!("{}: {msg}", self.dir.entries[i].name));
                    }
                }
            }
        }
    }

    /// Loads the named entries now (merged ranges); `read` then answers from memory. Unknown names are ignored.
    pub async fn prefetch(&self, names: &[&str]) {
        let idx: Vec<usize> = names.iter().filter_map(|n| self.dir.index_of(n)).collect();
        self.fetch_batch(idx, false).await;
    }

    /// Same, by directory order index (fast path for big lists).
    pub async fn prefetch_indexes(&self, idx: Vec<usize>) {
        self.fetch_batch(idx, false).await;
    }

    /// [`decode_entry`], in slices of [`DECODE_SLICE`] bytes with a yield between them when the transport asks for it and the
    /// entry is big enough to matter (same bytes, same checks).
    async fn decode(&self, e: &Entry, raw: &[u8]) -> Result<Vec<u8>, String> {
        if !self.fetch.slices() {
            return decode_entry(e, raw);
        }
        // `debt` = bytes decoded since the thread was last given back: many small entries woken together (one fetched range
        // answers a dozen readers) add up to one slice just as a big one does
        if e.method != METHOD_ZSTD {
            let out = decode_entry(e, raw)?;
            self.pay(out.len()).await?;
            return Ok(out);
        }
        use std::io::Read;
        let mut dec = ruzstd::decoding::StreamingDecoder::new(raw).map_err(|x| format!("{}: zstd: {x}", e.name))?;
        let mut out = Vec::with_capacity(e.size as usize);
        loop {
            let before = out.len();
            (&mut dec).take(DECODE_SLICE as u64).read_to_end(&mut out).map_err(|x| format!("{}: zstd: {x}", e.name))?;
            let n = out.len() - before;
            self.pay(n).await?;
            if n < DECODE_SLICE {
                break;
            }
        }
        check_entry(e, &out)?;
        self.pay(out.len() / 4).await?; // the CRC-32 pass
        Ok(out)
    }

    /// Adds `n` decoded bytes to the debt and gives the thread back once it reaches a slice.
    async fn pay(&self, n: usize) -> Result<(), String> {
        let d = self.debt.get() + n;
        if d >= DECODE_SLICE {
            self.debt.set(0);
            self.fetch.sleep_ms(0).await
        } else {
            self.debt.set(d);
            Ok(())
        }
    }

    /// One entry, decompressed and checked. Tasks that call this together share their requests: each one queues its
    /// entry, waits one tick, and the first to wake sends the merged ranges of everything queued.
    pub async fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let idx = self.dir.index_of(name).ok_or_else(|| format!("{name}: not in the archive"))?;
        loop {
            {
                let mut st = self.state.borrow_mut();
                if let Some(raw) = st.raw.remove(&idx) {
                    st.raw_bytes = st.raw_bytes.saturating_sub(raw.len() as u64);
                    drop(st);
                    return self.decode(&self.dir.entries[idx], &raw).await;
                }
                if let Some(e) = st.failed.remove(&idx) {
                    return Err(e);
                }
                if st.inflight.contains(&idx) {
                    drop(st);
                    self.fetch.sleep_ms(2).await?;
                    continue;
                }
                st.wanted.insert(idx);
            }
            self.fetch.sleep_ms(0).await?;
            let batch: Vec<usize> = {
                let st = self.state.borrow();
                if !st.wanted.contains(&idx) {
                    continue; // another task's batch took it
                }
                st.wanted.iter().copied().collect()
            };
            self.fetch_batch(batch, true).await;
        }
    }

    /// The two layers, downloaded: every logic file in a few merged ranges (they are the first entries of the archive).
    pub async fn download_layers(&self) -> Result<Layers, String> {
        if let Some(l) = self.layers.borrow().clone() {
            return Ok(l);
        }
        // (virtual path, stored entry): identical logic files stored once appear under several paths
        let mut files: Vec<(String, usize)> = Vec::new();
        for (name, i) in self.dir.names() {
            let rel = name.strip_prefix(&format!("{PREFIX_FIGHT}/")).or_else(|| name.strip_prefix(&format!("{PREFIX_BASE}/")));
            if let Some(p) = rel.and_then(PackPath::new) {
                if crate::is_logic_path(&p) {
                    files.push((name.to_string(), i));
                }
            }
        }
        let mut idx: Vec<usize> = files.iter().map(|f| f.1).collect();
        idx.sort_unstable();
        idx.dedup();
        self.fetch_batch(idx.clone(), false).await;
        let mut fight = MemorySource::new(self.meta.id.clone());
        let mut base = self.meta.base.clone().map(MemorySource::new);
        let mut read: HashMap<usize, Vec<u8>> = HashMap::new();
        for (name, i) in files {
            let bytes = match read.get(&i) {
                Some(b) => b.clone(),
                None => {
                    let b = self.read(&name).await?;
                    read.insert(i, b.clone());
                    b
                }
            };
            if let Some(r) = name.strip_prefix(&format!("{PREFIX_FIGHT}/")) {
                fight.insert(r, bytes);
            } else if let (Some(r), Some(b)) = (name.strip_prefix(&format!("{PREFIX_BASE}/")), base.as_mut()) {
                b.insert(r, bytes);
            }
        }
        *self.layers.borrow_mut() = Some((fight.clone(), base.clone()));
        Ok((fight, base))
    }

    /// Downloads the logic files and mounts the pack (same checks as a folder).
    pub async fn mount(&self) -> Result<crate::Pack, String> {
        let (fight, base) = self.download_layers().await?;
        crate::mount(base.as_ref().map(|b| b as &dyn crate::PackSource), &fight)
            .map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))
    }
}

// ---- opened archives of the page, by URL ------------------------------------------------------------------------------

thread_local! {
    static OPEN: RefCell<HashMap<String, Rc<RemoteArchive>>> = RefCell::new(HashMap::new());
}

/// Makes the archive known to the readers that take virtual paths (`<url>#xpk/<entry>`).
pub fn register(a: Rc<RemoteArchive>) {
    OPEN.with(|o| o.borrow_mut().insert(a.url.clone(), a));
}

pub fn registered(url: &str) -> Option<Rc<RemoteArchive>> {
    OPEN.with(|o| o.borrow().get(url).cloned())
}

/// Reads a virtual path. `None`: not a virtual path (the caller fetches it as before). `Some(Ok(None))`: the archive has
/// no such entry (the equivalent of a 404).
pub async fn read_virtual(path: &str) -> Option<Result<Option<Vec<u8>>, String>> {
    let (loc, entry) = virtual_split(path)?;
    let Some(a) = registered(loc) else { return Some(Err(format!("{loc}: archive not opened"))) };
    let entry = entry.trim_start_matches('/');
    if !a.has(entry) {
        return Some(Ok(None));
    }
    Some(a.read(entry).await.map(Some))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xpk_build::{write_archive, BuildOptions, Input, InputSrc};
    use std::task::{Context, RawWaker, RawWakerVTable, Waker};

    struct VecFetch {
        data: Vec<u8>,
        reqs: Cell<u32>,
        yields: bool,
    }
    struct YieldOnce(bool);
    impl Future for YieldOnce {
        type Output = Result<(), String>;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            if self.0 {
                Poll::Ready(Ok(()))
            } else {
                self.0 = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }
    impl RangeFetch for VecFetch {
        fn fetch_tail<'a>(&'a self, _u: &'a str, n: u64) -> Fut<'a, (Vec<u8>, u64)> {
            self.reqs.set(self.reqs.get() + 1);
            let t = self.data.len() as u64;
            let s = t.saturating_sub(n) as usize;
            Box::pin(async move { Ok((self.data[s..].to_vec(), t)) })
        }
        fn fetch_range<'a>(&'a self, _u: &'a str, start: u64, len: u64) -> Fut<'a, Vec<u8>> {
            self.reqs.set(self.reqs.get() + 1);
            Box::pin(async move {
                self.data.get(start as usize..(start + len) as usize).map(|s| s.to_vec()).ok_or_else(|| "416 range not satisfiable".to_string())
            })
        }
        fn sleep_ms<'a>(&'a self, _ms: u32) -> Fut<'a, ()> {
            if self.yields {
                Box::pin(YieldOnce(false))
            } else {
                Box::pin(async { Ok(()) })
            }
        }
    }

    fn block_on<F: Future>(f: F) -> F::Output {
        fn noop(_: *const ()) {}
        fn clone(p: *const ()) -> RawWaker {
            RawWaker::new(p, &VTABLE)
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn sample(n: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut inputs = Vec::new();
        let mut bodies = Vec::new();
        for i in 0..n {
            let body: Vec<u8> = format!("entry number {i} ").repeat(50 + i).into_bytes();
            inputs.push(Input { name: format!("fight/game/f{i:03}.bin"), src: InputSrc::Bytes(body.clone()) });
            bodies.push(body);
        }
        let meta = XpkMeta { format: FORMAT, id: "t".into(), version: "0.1.0".into(), base: None, public: false, logic_hash: "0".repeat(64), content_hash: String::new(), entries: 0 };
        // Two parallel tests use forty entries, so the count and process ID alone collide.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("xpk-remote-test-{}-{id}.xpk", std::process::id()));
        write_archive(&dir, meta, inputs, &BuildOptions { level: 3, ..Default::default() }).unwrap();
        let data = std::fs::read(&dir).unwrap();
        let _ = std::fs::remove_file(&dir);
        (data, bodies)
    }

    #[test]
    fn range_reads_match_and_merge() {
        let (data, bodies) = sample(40);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: false });
        let a = block_on(RemoteArchive::open(f.clone(), "mem://t.xpk")).unwrap();
        assert_eq!(a.meta.id, "t");
        let after_open = f.reqs.get();
        assert!(after_open <= 3, "open used {after_open} requests");
        // 40 contiguous small entries: one merged range
        let names: Vec<String> = (0..40).map(|i| format!("fight/game/f{i:03}.bin")).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        block_on(a.prefetch(&refs));
        assert_eq!(f.reqs.get() - after_open, 1, "prefetch of adjacent entries is one request");
        for (i, n) in names.iter().enumerate() {
            assert_eq!(block_on(a.read(n)).unwrap(), bodies[i]);
        }
        assert_eq!(f.reqs.get() - after_open, 1);
        assert!(block_on(a.read("fight/game/missing.bin")).is_err());
    }

    #[test]
    fn concurrent_reads_share_a_request() {
        let (data, bodies) = sample(12);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: true });
        let a = block_on(RemoteArchive::open(f.clone(), "mem://t.xpk")).unwrap();
        let base = f.reqs.get();
        let futs: Vec<Pin<Box<dyn Future<Output = Vec<u8>>>>> = (0..12)
            .map(|i| {
                let a = a.clone();
                Box::pin(async move { a.read(&format!("fight/game/f{i:03}.bin")).await.unwrap() }) as Pin<Box<dyn Future<Output = Vec<u8>>>>
            })
            .collect();
        let got = block_on(join_all(futs));
        assert_eq!(got, bodies);
        assert_eq!(f.reqs.get() - base, 1, "12 concurrent reads, one merged range");
    }

    #[test]
    fn a_read_brings_the_following_files_of_its_folder() {
        let (data, bodies) = sample(40);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: false });
        let a = block_on(RemoteArchive::open(f.clone(), "mem://t.xpk")).unwrap();
        let base = f.reqs.get();
        assert_eq!(block_on(a.read("fight/game/f000.bin")).unwrap(), bodies[0]);
        assert_eq!(f.reqs.get() - base, 1);
        // the next files of the folder came with it (the 40 samples are a few hundred bytes each: well under 256 KiB)
        for i in 1..40 {
            assert_eq!(block_on(a.read(&format!("fight/game/f{i:03}.bin"))).unwrap(), bodies[i]);
        }
        assert_eq!(f.reqs.get() - base, 1, "39 more reads, no more request");
        // a file of another folder is not pulled in
        let dir = &a.dir;
        let order: Vec<usize> = (0..dir.entries.len()).collect();
        let r = widen_ranges(dir, &order, vec![(dir.entries[1].offset, dir.entries[1].span_end(), vec![1])], 1 << 30);
        assert!(r[0].1 >= dir.entries[2].span_end());
        let other = parent("common/x/y.bin");
        assert_ne!(other, parent("fight/game/f000.bin"));
    }

    #[test]
    fn plan_splits_far_entries() {
        let (data, _) = sample(6);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: false });
        let a = block_on(RemoteArchive::open(f, "mem://t.xpk")).unwrap();
        let idx: Vec<usize> = (1..7).collect();
        assert_eq!(plan_ranges(&a.dir, &idx, MERGE_GAP, MAX_RANGE).len(), 1);
        assert_eq!(plan_ranges(&a.dir, &idx, 0, MAX_RANGE).len(), 1, "adjacent entries touch: gap 0 still merges");
        assert_eq!(plan_ranges(&a.dir, &idx, 0, 100).len(), 6, "a tiny maximum splits every entry");
        assert_eq!(plan_ranges(&a.dir, &[1, 5], 0, MAX_RANGE).len(), 2, "entries 1 and 5 are not adjacent");
    }

    #[test]
    fn aliases_are_read_by_ranges_like_any_path() {
        let a1: Vec<u8> = b"same bytes ".repeat(300);
        let a2: Vec<u8> = b"another file ".repeat(300);
        let mk = |n: &str, b: &Vec<u8>| Input { name: n.into(), src: InputSrc::Bytes(b.clone()) };
        let inputs = vec![
            mk("fight/game/a.bin", &a1),
            mk("fight/game/b.bin", &a2),
            mk("fight/game/a_copy.bin", &a1),
            mk("common/players/mt/x.bin", &a1),
            mk("common/players/h1/x.bin", &a2),
        ];
        let meta = XpkMeta { format: FORMAT, id: "t".into(), version: "0.1.0".into(), base: None, public: false, logic_hash: "0".repeat(64), content_hash: String::new(), entries: 0 };
        let p = std::env::temp_dir().join(format!("xpk-remote-alias-{}.xpk", std::process::id()));
        let rep = write_archive(&p, meta, inputs, &BuildOptions { level: 3, ..Default::default() }).unwrap();
        let data = std::fs::read(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(rep.aliased_game.0 + rep.aliased_players.0, 3);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: false });
        let a = block_on(RemoteArchive::open(f.clone(), "mem://t.xpk")).unwrap();
        assert!(f.reqs.get() <= 3, "the alias entry comes with xpk.toml: {} requests", f.reqs.get());
        assert_eq!(a.dir.entries.len(), 2 + 1 + 1, "xpk.toml, the alias entry and two stored files");
        for (n, want) in [("fight/game/a.bin", &a1), ("fight/game/a_copy.bin", &a1), ("common/players/mt/x.bin", &a1), ("fight/game/b.bin", &a2), ("common/players/h1/x.bin", &a2)] {
            assert!(a.has(n), "{n}");
            assert_eq!(&block_on(a.read(n)).unwrap(), want, "{n}");
        }
        block_on(a.prefetch(&["common/players/mt/x.bin", "common/players/h1/x.bin"]));
        assert_eq!(&block_on(a.read("common/players/mt/x.bin")).unwrap(), &a1);
        assert!(!a.has("common/players/nope.bin"));
    }

    #[test]
    fn truncated_archive_is_an_error() {
        let (mut data, _) = sample(5);
        data.truncate(data.len() - 40);
        let f = Rc::new(VecFetch { data, reqs: Cell::new(0), yields: false });
        assert!(block_on(RemoteArchive::open(f, "mem://t.xpk")).is_err());
    }
}
