//! `.xpk`: a pack in one file (docs/tech/pack-format.md). A standard ZIP container (readable by 7-Zip), one entry per
//! file, each entry compressed on its own with zstd (ZIP method 93) or stored. This module reads: the central directory
//! (once), then one entry at a time by seek + decompression, nothing is extracted. It compiles for wasm; the HTTP
//! `Range` reader is in [`crate::xpk_remote`], the writer in `xpk_build` (native only).
//!
//! Layout of a fight pack: the entries of the fight layer under `fight/`, those of its base under `common/`, and first
//! of all `xpk.toml` (stored) with the id, the version and the hashes. The fight layer overrides `common/` file by file
//! and the TOML tables are merged, exactly as for two folders (the loader is [`crate::mount`] on two [`XpkLayer`]s).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::source::{PackPath, PackSource};
use crate::PackError;

#[cfg(not(target_arch = "wasm32"))]
mod decoded_cache;

/// Version of the `xpk.toml` format written by this code. 1 = no aliases (still read); 2 = identical files stored once,
/// the paths that share bytes listed in the [`ALIAS`] entry.
pub const FORMAT: u32 = 2;
/// Oldest format this reader accepts.
pub const FORMAT_MIN: u32 = 1;
/// Name of the entry that describes the archive (always the first one).
pub const META: &str = "xpk.toml";
/// Name of the entry (right after `xpk.toml`, only when there are aliases) that lists the paths whose bytes are those
/// of another entry: a TOML table `[alias]`, `"path" = "path of the stored entry"`.
pub const ALIAS: &str = "xpk-alias.toml";
/// Prefix of the fight layer, and of its base layer.
pub const PREFIX_FIGHT: &str = "fight";
pub const PREFIX_BASE: &str = "common";
pub const METHOD_STORED: u16 = 0;
pub const METHOD_ZSTD: u16 = 93;
/// Separator of an archive location and an entry inside it in the "virtual path" strings the app builds
/// (`/data/tea.xpk#xpk/fight/game/vfx/a.avfx`), see [`virtual_split`].
pub const VIRTUAL_MARK: &str = "#xpk/";

pub(crate) const SIG_LOCAL: u32 = 0x0403_4b50;
pub(crate) const SIG_CD: u32 = 0x0201_4b50;
pub(crate) const SIG_EOCD: u32 = 0x0605_4b50;
pub(crate) const SIG_EOCD64: u32 = 0x0606_4b50;
pub(crate) const SIG_LOC64: u32 = 0x0706_4b50;
pub(crate) const LOCAL_LEN: u64 = 30;
pub(crate) const EOCD_LEN: usize = 22;

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// One entry of the central directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub crc: u32,
    /// stored (compressed) size and original size
    pub csize: u64,
    pub size: u64,
    /// offset of the local header
    pub offset: u64,
}

impl Entry {
    /// First byte of the data, when the local header has no extra field (always the case for archives written here).
    pub fn data_start(&self) -> u64 {
        self.offset + LOCAL_LEN + self.name.len() as u64
    }
    /// One past the last byte of the entry (header + data, no extra field).
    pub fn span_end(&self) -> u64 {
        self.data_start() + self.csize
    }
}

/// Where the central directory is, from the end of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locator {
    pub cd_offset: u64,
    pub cd_size: u64,
    pub count: u64,
}

/// Finds the end of central directory record in `tail` (the last bytes of a file of `total` bytes), following the ZIP64
/// locator when a field is saturated.
pub fn locate_directory(tail: &[u8], total: u64) -> Result<Locator, String> {
    if tail.len() < EOCD_LEN {
        return Err("not an .xpk: file too short".into());
    }
    let lowest = tail.len().saturating_sub(EOCD_LEN + 65_535);
    let mut pos = None;
    for i in (lowest..=tail.len() - EOCD_LEN).rev() {
        if u32le(tail, i) == SIG_EOCD && i + EOCD_LEN + u16le(tail, i + 20) as usize == tail.len() {
            pos = Some(i);
            break;
        }
    }
    let i = pos.ok_or("not an .xpk (nor a ZIP): no end of central directory record")?;
    let count16 = u16le(tail, i + 10);
    let size32 = u32le(tail, i + 12);
    let off32 = u32le(tail, i + 16);
    if count16 != 0xFFFF && size32 != 0xFFFF_FFFF && off32 != 0xFFFF_FFFF {
        return Ok(Locator { cd_offset: off32 as u64, cd_size: size32 as u64, count: count16 as u64 });
    }
    // ZIP64: locator (20 bytes) just before the EOCD, then the ZIP64 EOCD record it points to
    if i < 20 || u32le(tail, i - 20) != SIG_LOC64 {
        return Err("ZIP64 archive without a ZIP64 locator".into());
    }
    let rec = u64le(tail, i - 20 + 8);
    let tail_start = total.saturating_sub(tail.len() as u64);
    if rec < tail_start || ((rec - tail_start) as usize) + 56 > tail.len() {
        return Err("ZIP64 end of central directory record is outside the tail read".into());
    }
    let r = (rec - tail_start) as usize;
    if u32le(tail, r) != SIG_EOCD64 {
        return Err("bad ZIP64 end of central directory record".into());
    }
    Ok(Locator { count: u64le(tail, r + 32), cd_size: u64le(tail, r + 40), cd_offset: u64le(tail, r + 48) })
}

/// The entries of an archive and an index by name. Aliases (format 2: identical files stored once) are resolved here,
/// at one place: `get` and `index_of` answer an alias with the entry that really holds the bytes, `names` lists the
/// virtual paths (entries and aliases), and `entries` holds the stored entries only.
#[derive(Clone, Debug, Default)]
pub struct Directory {
    pub entries: Vec<Entry>,
    by_name: HashMap<String, usize>,
    /// alias path -> path of the stored entry
    alias: BTreeMap<String, String>,
}

impl Directory {
    /// Parses `count` central directory records.
    pub fn parse(cd: &[u8], count: u64) -> Result<Directory, String> {
        let mut entries = Vec::with_capacity(count as usize);
        let mut p = 0usize;
        for n in 0..count {
            if p + 46 > cd.len() || u32le(cd, p) != SIG_CD {
                return Err(format!("central directory: bad record {n}"));
            }
            let flags = u16le(cd, p + 8);
            let method = u16le(cd, p + 10);
            let crc = u32le(cd, p + 16);
            let mut csize = u32le(cd, p + 20) as u64;
            let mut size = u32le(cd, p + 24) as u64;
            let nlen = u16le(cd, p + 28) as usize;
            let elen = u16le(cd, p + 30) as usize;
            let clen = u16le(cd, p + 32) as usize;
            let mut offset = u32le(cd, p + 42) as u64;
            if p + 46 + nlen + elen + clen > cd.len() {
                return Err(format!("central directory: record {n} is cut"));
            }
            if flags & 1 != 0 {
                return Err(format!("entry {n}: encrypted entries are not supported"));
            }
            let name = String::from_utf8(cd[p + 46..p + 46 + nlen].to_vec()).map_err(|_| format!("entry {n}: name is not UTF-8"))?;
            // ZIP64 extra field: the saturated fields, in the order size, compressed size, offset
            let mut e = p + 46 + nlen;
            let end = e + elen;
            while e + 4 <= end {
                let (id, len) = (u16le(cd, e), u16le(cd, e + 2) as usize);
                if id == 1 {
                    let mut q = e + 4;
                    let mut take = |sat: bool, v: &mut u64| -> Result<(), String> {
                        if sat {
                            if q + 8 > end {
                                return Err(format!("entry {name}: short ZIP64 extra field"));
                            }
                            *v = u64le(cd, q);
                            q += 8;
                        }
                        Ok(())
                    };
                    take(size == 0xFFFF_FFFF, &mut size)?;
                    take(csize == 0xFFFF_FFFF, &mut csize)?;
                    take(offset == 0xFFFF_FFFF, &mut offset)?;
                }
                e += 4 + len;
            }
            entries.push(Entry { name, method, crc, csize, size, offset });
            p += 46 + nlen + elen + clen;
        }
        let by_name = entries.iter().enumerate().map(|(i, e)| (e.name.clone(), i)).collect();
        Ok(Directory { entries, by_name, alias: BTreeMap::new() })
    }

    /// Declares the aliases (path -> stored path): each target must be a stored entry, each alias a new name.
    pub fn set_aliases(&mut self, alias: BTreeMap<String, String>) -> Result<(), String> {
        for (a, t) in &alias {
            let i = *self.by_name.get(t).filter(|_| !alias.contains_key(t)).ok_or_else(|| format!("{a}: alias of {t}, which is not a stored entry"))?;
            if self.by_name.contains_key(a) {
                return Err(format!("{a}: is both a stored entry and an alias"));
            }
            self.by_name.insert(a.clone(), i);
        }
        self.alias = alias;
        Ok(())
    }

    /// Every virtual path with the index (in `entries`) of the stored entry that holds its bytes, aliases included.
    pub fn names(&self) -> impl Iterator<Item = (&str, usize)> + '_ {
        self.entries.iter().enumerate().map(|(i, e)| (e.name.as_str(), i)).chain(self.alias.iter().map(|(a, _)| (a.as_str(), self.by_name[a])))
    }

    /// The aliases (path -> stored path).
    pub fn aliases(&self) -> &BTreeMap<String, String> {
        &self.alias
    }

    /// [`content_hash`] of this directory.
    pub fn content_hash(&self) -> String {
        content_hash(&self.entries, &self.alias)
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(name).map(|&i| &self.entries[i])
    }

    /// Position of the entry in `entries`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }
}

/// Decompresses the data of an entry (`raw` = its stored bytes) and checks size and CRC-32.
pub fn decode_entry(e: &Entry, raw: &[u8]) -> Result<Vec<u8>, String> {
    decode(e, std::borrow::Cow::Borrowed(raw))
}

fn decode(e: &Entry, raw: std::borrow::Cow<'_, [u8]>) -> Result<Vec<u8>, String> {
    let out = match e.method {
        METHOD_STORED => raw.into_owned(),
        // Each XPK entry is a complete frame with a known output bound. Native builds
        // already link libzstd, so avoid a streaming decoder for every texture.
        #[cfg(all(feature = "build", not(target_arch = "wasm32")))]
        METHOD_ZSTD => zstd::bulk::decompress(&raw, e.size as usize).map_err(|x| format!("{}: zstd: {x}", e.name))?,
        #[cfg(any(not(feature = "build"), target_arch = "wasm32"))]
        METHOD_ZSTD => {
            use std::io::Read;
            let mut dec = ruzstd::decoding::StreamingDecoder::new(raw.as_ref()).map_err(|x| format!("{}: zstd: {x}", e.name))?;
            let mut v = Vec::with_capacity(e.size as usize);
            dec.read_to_end(&mut v).map_err(|x| format!("{}: zstd: {x}", e.name))?;
            v
        }
        m => return Err(format!("{}: compression method {m} is not supported (stored and zstd only)", e.name)),
    };
    check_entry(e, &out)?;
    Ok(out)
}

#[cfg(all(test, feature = "build", not(target_arch = "wasm32")))]
#[test]
fn native_zstd_checks_the_output_bound_and_crc() {
    let data = b"terrain".repeat(8192);
    let compressed = zstd::bulk::compress(&data, 3).unwrap();
    let mut entry = Entry {
        name: "floor.tex".into(), method: METHOD_ZSTD, crc: crc32fast::hash(&data),
        csize: compressed.len() as u64, size: data.len() as u64, offset: 0,
    };
    assert_eq!(decode_entry(&entry, &compressed).unwrap(), data);
    assert!(decode_entry(&entry, &compressed[..compressed.len() - 1]).is_err());
    entry.size -= 1;
    assert!(decode_entry(&entry, &compressed).is_err());
    entry.size += 2;
    assert!(decode_entry(&entry, &compressed).is_err());
    entry.size -= 1;
    entry.crc ^= 1;
    assert!(decode_entry(&entry, &compressed).unwrap_err().contains("CRC-32"));
}

/// Size and CRC-32 of the decompressed data against the directory.
pub fn check_entry(e: &Entry, out: &[u8]) -> Result<(), String> {
    if out.len() as u64 != e.size {
        return Err(format!("{}: {} bytes after decompression, the directory says {}", e.name, out.len(), e.size));
    }
    let crc = crc32fast::hash(out);
    if crc != e.crc {
        return Err(format!("{}: CRC-32 {crc:08x}, the directory says {:08x} (corrupted archive)", e.name, e.crc));
    }
    Ok(())
}

/// Positional read access to the bytes of an archive. `&self`: reads from several threads at once are safe.
pub trait ReadAt: Send + Sync {
    fn len(&self) -> u64;
    fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> Result<(), String>;
}

impl ReadAt for Vec<u8> {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }
    fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> Result<(), String> {
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= <[u8]>::len(self) as u64).ok_or("read past the end of the archive (truncated?)")?;
        buf.copy_from_slice(&self[off as usize..end as usize]);
        Ok(())
    }
}

/// An archive file on disk, read with positional reads (no shared cursor, no lock).
#[cfg(not(target_arch = "wasm32"))]
pub struct FileAt {
    file: std::fs::File,
    len: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileAt {
    pub fn open(path: &std::path::Path) -> Result<FileAt, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
        Ok(FileAt { file, len })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ReadAt for FileAt {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_exact_at(&self, mut off: u64, mut buf: &mut [u8]) -> Result<(), String> {
        while !buf.is_empty() {
            #[cfg(windows)]
            let n = std::os::windows::fs::FileExt::seek_read(&self.file, buf, off);
            #[cfg(unix)]
            let n = std::os::unix::fs::FileExt::read_at(&self.file, buf, off);
            match n {
                Ok(0) => return Err("read past the end of the archive (truncated?)".into()),
                Ok(n) => {
                    buf = &mut buf[n..];
                    off += n as u64;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
}

/// `xpk.toml`: what the archive says about itself.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XpkMeta {
    pub format: u32,
    /// id of the fight pack (also `[pack].id` of its `pack.toml`)
    pub id: String,
    pub version: String,
    /// id of the base layer (the entries under `common/`), if any
    #[serde(default)]
    pub base: Option<String>,
    /// built with `--public`: no raw `game/` files (only the indexes and `game/files.toml`); no `players/` either
    pub public: bool,
    /// Hex SHA-256: the `logic_hash` the pack has once mounted (the value the multiplayer version check compares), the
    /// same as for the equivalent pack folder.
    pub logic_hash: String,
    /// Hex SHA-256 of the list of entries (see [`content_hash`]): changes with any byte of any file.
    pub content_hash: String,
    /// number of entries, `xpk.toml` included
    pub entries: u64,
}

/// SHA-256 over the virtual files (the entries but `xpk.toml` and the alias entry, plus the aliases, which count with
/// the size and CRC of their target) sorted by name: for each, name length (u64 LE), name, size (u64 LE), CRC-32
/// (u32 LE). So it does not depend on which identical files were stored once. Computed from the directory alone.
pub fn content_hash(entries: &[Entry], alias: &BTreeMap<String, String>) -> String {
    let by: HashMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    let mut v: Vec<(&str, u64, u32)> = entries.iter().filter(|e| e.name != META && e.name != ALIAS).map(|e| (e.name.as_str(), e.size, e.crc)).collect();
    v.extend(alias.iter().filter_map(|(a, t)| by.get(t.as_str()).map(|e| (a.as_str(), e.size, e.crc))));
    v.sort_by(|a, b| a.0.cmp(b.0));
    let mut h = Sha256::new();
    for (name, size, crc) in v {
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update(size.to_le_bytes());
        h.update(crc.to_le_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Parses the alias entry.
pub fn parse_aliases(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    #[derive(serde::Deserialize)]
    struct T {
        #[serde(default)]
        alias: BTreeMap<String, String>,
    }
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{ALIAS} is not UTF-8"))?;
    toml::from_str::<T>(text).map(|t| t.alias).map_err(|e| format!("{ALIAS}: {e}"))
}

/// An open archive: its directory and where the bytes come from.
pub struct Archive {
    reader: Box<dyn ReadAt>,
    #[cfg(not(target_arch = "wasm32"))]
    cache_id: u64,
    pub dir: Directory,
    pub meta: XpkMeta,
    /// size of the whole file
    pub file_len: u64,
}

impl Archive {
    /// Reads the end of the file, then the central directory, then `xpk.toml`.
    pub fn open(reader: Box<dyn ReadAt>) -> Result<Archive, String> {
        let total = reader.len();
        let tl = total.min(66_000) as usize;
        let mut tail = vec![0u8; tl];
        reader.read_exact_at(total - tl as u64, &mut tail)?;
        let loc = locate_directory(&tail, total)?;
        if loc.cd_offset.checked_add(loc.cd_size).is_none_or(|e| e > total) {
            return Err("central directory outside the file (truncated archive?)".into());
        }
        let mut cd = vec![0u8; loc.cd_size as usize];
        reader.read_exact_at(loc.cd_offset, &mut cd)?;
        let mut dir = Directory::parse(&cd, loc.count)?;
        let meta = Self::read_meta(&*reader, &dir)?;
        if let Some(e) = dir.get(ALIAS).cloned() {
            let raw = read_raw(&*reader, &e)?;
            dir.set_aliases(parse_aliases(&decode_entry(&e, &raw)?)?)?;
        }
        Ok(Archive {
            reader,
            #[cfg(not(target_arch = "wasm32"))]
            cache_id: decoded_cache::next_archive_id(),
            dir,
            meta,
            file_len: total,
        })
    }

    fn read_meta(reader: &dyn ReadAt, dir: &Directory) -> Result<XpkMeta, String> {
        let e = dir.get(META).ok_or("not an .xpk: no xpk.toml entry")?;
        let raw = read_raw(reader, e)?;
        let bytes = decode_entry(e, &raw)?;
        parse_meta(&bytes)
    }

    pub fn open_path(path: &std::path::Path) -> Result<Archive, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Archive::open(Box::new(FileAt::open(path)?))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = path;
            Err("archives on disk are not available in the browser".into())
        }
    }

    /// Bytes of an entry, decompressed and checked.
    ///
    /// On native builds, `XIVSIM_IO_PROBE=1` traces successful reads to stderr. Group
    /// by (archive, offset) to count rereads including aliases. The first capacity
    /// per group estimates the cost of retaining every decoded Vec, not process RSS.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let e = self.dir.get(name).ok_or_else(|| format!("{name}: not in the archive"))?;
        #[cfg(not(target_arch = "wasm32"))]
        let cache = decoded_cache::global().map(|cache| (cache, decoded_cache::Key::new(self.cache_id, e)));
        #[cfg(not(target_arch = "wasm32"))]
        let start = {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            (*ENABLED.get_or_init(|| std::env::var("XIVSIM_IO_PROBE").as_deref() == Ok("1"))).then(std::time::Instant::now)
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(bytes) = cache.and_then(|(cache, key)| cache.get(key)) {
            let out = bytes.as_ref().clone();
            if let Some(start) = start {
                self.trace_read(e, &out, "hit", 0, 0, start.elapsed().as_nanos());
            }
            return Ok(out);
        }
        let raw = read_raw(&*self.reader, e)?;
        #[cfg(not(target_arch = "wasm32"))]
        let io = start.map(|s| s.elapsed());
        let out = decode(e, std::borrow::Cow::Owned(raw))?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let decode = start.zip(io).map(|(start, io)| start.elapsed().saturating_sub(io));
            if let Some((cache, key)) = cache {
                cache.insert(key, &out);
            }
            if let Some((io, decode)) = io.zip(decode) {
                let state = if cache.is_some() { "miss" } else { "off" };
                self.trace_read(e, &out, state, io.as_nanos(), decode.as_nanos(), 0);
            }
        }
        Ok(out)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn trace_read(&self, e: &Entry, out: &Vec<u8>, state: &str, io_ns: u128, decode_ns: u128, hit_ns: u128) {
        use std::io::Write;
        // No paths or arbitrary text from an archive in logs. A closed pipe must not break a read.
        let archive = self.meta.content_hash.get(..16).filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("unknown");
        let _ = writeln!(
            std::io::stderr().lock(),
            "XIVSIM_IO_XPK archive={archive} offset={} method={} stored={} bytes={} capacity={} io_ns={io_ns} decode_ns={decode_ns} cache={state} archive_id={} hit_ns={hit_ns}",
            e.offset, e.method, if state == "hit" { 0 } else { e.csize }, out.len(), out.capacity(), self.cache_id
        );
    }

    pub fn has(&self, name: &str) -> bool {
        self.dir.get(name).is_some()
    }

    /// The layer under `prefix` (`fight`, `common`) as a pack source.
    pub fn layer(self: &Arc<Self>, prefix: &str, id: &str) -> XpkLayer {
        XpkLayer { archive: self.clone(), prefix: format!("{prefix}/"), id: id.to_string() }
    }

    /// Id of the base layer when the archive has one.
    pub fn has_base(&self) -> bool {
        let p = format!("{PREFIX_BASE}/");
        self.dir.names().any(|(n, _)| n.starts_with(&p))
    }
}

pub fn parse_meta(bytes: &[u8]) -> Result<XpkMeta, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "xpk.toml is not UTF-8".to_string())?;
    let m: XpkMeta = toml::from_str(text).map_err(|e| format!("xpk.toml: {e}"))?;
    if !(FORMAT_MIN..=FORMAT).contains(&m.format) {
        return Err(format!("xpk.toml: format {} is not supported (known: {FORMAT_MIN} to {FORMAT})", m.format));
    }
    Ok(m)
}

/// Reads the stored bytes of an entry: the local header (to find the data) then the data.
fn read_raw(reader: &dyn ReadAt, e: &Entry) -> Result<Vec<u8>, String> {
    let mut h = [0u8; LOCAL_LEN as usize];
    reader.read_exact_at(e.offset, &mut h)?;
    if u32le(&h, 0) != SIG_LOCAL {
        return Err(format!("{}: bad local header (corrupted archive)", e.name));
    }
    let start = e.offset + LOCAL_LEN + u16le(&h, 26) as u64 + u16le(&h, 28) as u64;
    if start.checked_add(e.csize).is_none_or(|x| x > reader.len()) {
        return Err(format!("{}: data past the end of the archive (truncated?)", e.name));
    }
    let mut raw = vec![0u8; e.csize as usize];
    reader.read_exact_at(start, &mut raw)?;
    Ok(raw)
}

/// One layer of an archive as a [`PackSource`]: `list` gives the paths under the prefix, `read` decompresses one.
#[derive(Clone)]
pub struct XpkLayer {
    archive: Arc<Archive>,
    prefix: String,
    id: String,
}

impl PackSource for XpkLayer {
    fn id_hint(&self) -> String {
        self.id.clone()
    }
    fn list(&self) -> Result<Vec<PackPath>, PackError> {
        let mut v: Vec<PackPath> = self
            .archive
            .dir
            .names()
            .filter_map(|(n, _)| n.strip_prefix(&self.prefix))
            .filter_map(PackPath::new)
            .collect();
        v.sort();
        Ok(v)
    }
    fn read(&self, path: &PackPath) -> Result<Vec<u8>, PackError> {
        let name = format!("{}{}", self.prefix, path);
        if !self.archive.has(&name) {
            return Err(PackError::NotFound(path.to_string()));
        }
        self.archive.read(&name).map_err(PackError::Io)
    }
}

/// Mounts an open archive: the fight layer over its base (when `xpk.toml` names one).
pub fn mount_archive(a: &Arc<Archive>) -> Result<crate::Pack, Vec<crate::Diagnostic>> {
    let fight = a.layer(PREFIX_FIGHT, &a.meta.id);
    match &a.meta.base {
        Some(b) => {
            let base = a.layer(PREFIX_BASE, b);
            crate::mount(Some(&base), &fight)
        }
        None => crate::mount(None, &fight),
    }
}

/// Opens and mounts an archive file (native).
#[cfg(not(target_arch = "wasm32"))]
pub fn mount_xpk(path: impl AsRef<std::path::Path>) -> Result<crate::Pack, Vec<crate::Diagnostic>> {
    let path = path.as_ref();
    let a = open_cached(&path.to_string_lossy()).map_err(|e| vec![crate::Diagnostic::error("P001", path.display().to_string(), e)])?;
    // game files extracted next to a public archive count as files of their layer (extracted.rs)
    use crate::extracted::WithExtracted;
    let loc = path.to_string_lossy().replace('\\', "/");
    let fight = a.layer(PREFIX_FIGHT, &a.meta.id);
    let fight = WithExtracted::new(&fight, &loc, &a.meta.id);
    let mounted = match &a.meta.base {
        Some(b) => {
            let base = a.layer(PREFIX_BASE, b);
            crate::mount(Some(&WithExtracted::new(&base, &loc, b)), &fight)
        }
        None => crate::mount(None, &fight),
    };
    // the audio pack of the fight (`<id>-audio.xpk` next to it or next to the program, or a folder `<id>-audio`); none = nothing to say
    mounted.map(|mut p| {
        let (audio, diags) = crate::audio::for_combat_loc(&loc, p.id());
        // none on disk: the sound index of a public archive, played from the installed game
        p.audio = audio.or_else(|| {
            let last = layer_roots(&loc, p.base_id.as_deref()).pop()?;
            crate::audio::from_public_archive(&a, p.id(), &last)
        });
        p.mount_warnings.extend(diags);
        p
    })
}

/// True for a location that names an archive (`.xpk`, case-insensitive; a URL may carry a query).
pub fn is_xpk_location(loc: &str) -> bool {
    let l = loc.split(['?', '#']).next().unwrap_or(loc).to_ascii_lowercase();
    l.ends_with(".xpk")
}

/// Roots to look for the raw files (`game/`, `players/`) of a pack, fight layer first: the folder and its sibling base
/// folder, or the two layers of an archive as virtual roots (see [`virtual_split`]).
///
/// Native: each layer is followed by `<parent of the pack>/extracted/<layer id>` when that folder exists: the game files
/// the extractor wrote next to a public pack ([`crate::extracted`]), so a public pack and its extracted files read as a
/// complete pack.
pub fn layer_roots(loc: &str, base_id: Option<&str>) -> Vec<String> {
    let l = loc.trim_end_matches(['/', '\\']);
    let mut v = Vec::new();
    #[cfg(not(target_arch = "wasm32"))]
    let mut push = |root: String, id: Option<&str>| {
        v.push(root);
        if let Some(d) = id.map(|id| crate::extracted::layer_dir(l, id)).filter(|d| std::path::Path::new(d).is_dir()) {
            v.push(d);
        }
    };
    #[cfg(target_arch = "wasm32")]
    let mut push = |root: String, _id: Option<&str>| v.push(root);
    if is_xpk_location(l) {
        push(format!("{l}{VIRTUAL_MARK}{PREFIX_FIGHT}"), fight_id(l).as_deref());
        if base_id.is_some() {
            push(format!("{l}{VIRTUAL_MARK}{PREFIX_BASE}"), base_id);
        }
        note_last(&v);
        return v;
    }
    push(l.to_string(), fight_id(l).as_deref());
    if let Some(b) = base_id {
        let parent = match l.rfind(['/', '\\']) {
            Some(i) => l[..i].to_string(),
            None => ".".to_string(),
        };
        push(format!("{parent}/{b}"), Some(b));
    }
    note_last(&v);
    v
}

/// The last root of a list is where a game file that no layer holds falls back to the installation ([`crate::fallback`]).
fn note_last(_roots: &[String]) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(r) = _roots.last() {
        crate::fallback::note_last_root(r);
        // every layer's manifest (`game/manifest.tsv`) tells what the installation is compared with
        crate::fallback::note_roots(_roots);
    }
}

/// Id of the fight layer of a pack location: `xpk.toml` of an archive (native), else the name of the folder or file.
pub fn fight_id(loc: &str) -> Option<String> {
    let l = loc.trim_end_matches(['/', '\\']);
    #[cfg(not(target_arch = "wasm32"))]
    if is_xpk_location(l) {
        if let Ok(a) = open_cached(l) {
            return Some(a.meta.id.clone());
        }
    }
    let name = l.rsplit(['/', '\\']).next()?;
    let name = if is_xpk_location(name) { &name[..name.len() - 4] } else { name };
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_string())
}

/// What to tell the user when the pack at `loc` is public and its game files are not (all) next to it: `None` when
/// there is nothing to say. `Err` = nothing extracted (the fight shows without game art), `Ok` = a warning.
#[cfg(not(target_arch = "wasm32"))]
pub fn extract_notice(loc: &str, base_id: Option<&str>) -> Option<Result<String, String>> {
    use crate::extracted::{layer_dir, layer_state, LayerState, MANIFEST};
    let l = loc.trim_end_matches(['/', '\\']);
    let roots: Vec<(String, String)> = if is_xpk_location(l) {
        let mut v = vec![(format!("{l}{VIRTUAL_MARK}{PREFIX_FIGHT}"), fight_id(l)?)];
        v.extend(base_id.map(|b| (format!("{l}{VIRTUAL_MARK}{PREFIX_BASE}"), b.to_string())));
        v
    } else {
        let parent = l.rfind(['/', '\\']).map_or(".", |i| &l[..i]);
        let mut v = vec![(l.to_string(), fight_id(l)?)];
        v.extend(base_id.map(|b| (format!("{parent}/{b}"), b.to_string())));
        v
    };
    let (mut absent, mut stale, mut changed, mut missing) = (Vec::new(), Vec::new(), 0usize, 0usize);
    for (root, id) in &roots {
        let m = read_file(&format!("{root}/{MANIFEST}")).ok();
        match layer_state(m.as_deref(), &layer_dir(l, id)) {
            LayerState::NotNeeded => {}
            LayerState::Absent => absent.push(id.as_str()),
            LayerState::Stale => stale.push(id.as_str()),
            LayerState::Ready(s) => {
                changed += s.changed.len();
                missing += s.missing.len();
            }
        }
    }
    let cmd = format!("xivsim-extract --game <game folder> \"{l}\"");
    if !absent.is_empty() {
        return Some(Err(format!(
            "this pack is public: it has no game files, and none were extracted next to it ({}). Run:  {cmd}  (docs/tech/extract.md)",
            absent.join(", ")
        )));
    }
    if !stale.is_empty() {
        return Some(Ok(format!("the game files next to this pack were extracted for another version of it ({}). Run again:  {cmd}", stale.join(", "))));
    }
    if missing > 0 {
        return Some(Ok(format!("{missing} game file(s) of this pack were not found in your game (see extracted/*/extract.toml); some art may be absent")));
    }
    if changed > 0 {
        return Some(Ok(format!("{changed} game file(s) differ from the ones this pack was built with (other game version); they are used as they are")));
    }
    None
}

/// Splits a virtual path `<archive location>#xpk/<entry>` into the location and the entry name.
pub fn virtual_split(path: &str) -> Option<(&str, &str)> {
    path.split_once(VIRTUAL_MARK)
}

// ---- opened archives, shared by every reader of the process (native) ----------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn registry() -> &'static std::sync::Mutex<HashMap<String, Arc<Archive>>> {
    static R: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Arc<Archive>>>> = std::sync::OnceLock::new();
    R.get_or_init(Default::default)
}

/// The archive at `path`, opened once per process.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_cached(path: &str) -> Result<Arc<Archive>, String> {
    let mut r = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = r.get(path) {
        return Ok(a.clone());
    }
    let a = Arc::new(Archive::open_path(std::path::Path::new(path))?);
    r.insert(path.to_string(), a.clone());
    Ok(a)
}

/// Registers an archive held in memory (embedded in the program) under the pseudo-location `loc`: every reader that opens `loc`
/// (`open_cached`, `mount_xpk`, virtual paths `<loc>#xpk/...`) is then served from these bytes, no file is involved. A location
/// already registered is left as it is. Returns whether the archive could be read.
#[cfg(not(target_arch = "wasm32"))]
pub fn register_bytes(loc: &str, bytes: &'static [u8]) -> Result<XpkMeta, String> {
    struct Mem(&'static [u8]);
    impl ReadAt for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_exact_at(&self, off: u64, buf: &mut [u8]) -> Result<(), String> {
            let end = off.checked_add(buf.len() as u64).filter(|e| *e <= self.0.len() as u64).ok_or("read past the end of the archive (truncated?)")?;
            buf.copy_from_slice(&self.0[off as usize..end as usize]);
            Ok(())
        }
    }
    let mut r = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = r.get(loc) {
        return Ok(a.meta.clone());
    }
    let a = Arc::new(Archive::open(Box::new(Mem(bytes)))?);
    let meta = a.meta.clone();
    r.insert(loc.to_string(), a);
    Ok(meta)
}

/// Drops the cached archive (hot reload after a rebuild).
#[cfg(not(target_arch = "wasm32"))]
pub fn forget(path: &str) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).remove(path);
}

/// `std::fs::read` for a path that may be virtual (`<archive>#xpk/<entry>`): same error kinds (`NotFound` for an
/// absent entry), so the readers that walk layer roots need no other change.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_file(path: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind};
    let found = match virtual_split(path) {
        None => std::fs::read(path),
        Some((loc, entry)) => {
            let a = open_cached(loc).map_err(|e| Error::new(ErrorKind::Other, e))?;
            let entry = entry.trim_start_matches('/');
            if a.has(entry) {
                a.read(entry).map_err(|e| Error::new(ErrorKind::InvalidData, e))
            } else {
                Err(Error::new(ErrorKind::NotFound, format!("{entry}: not in {loc}")))
            }
        }
    };
    match found {
        // last rank: the installation answers for a game file the last layer does not hold (off unless installed)
        Err(e) if e.kind() == ErrorKind::NotFound => crate::fallback::read(path).ok_or(e),
        r => r,
    }
}

/// Whether a file exists at a path that may be virtual (`<archive>#xpk/<entry>`), without reading it.
#[cfg(not(target_arch = "wasm32"))]
pub fn file_exists(path: &str) -> bool {
    let there = match virtual_split(path) {
        None => std::path::Path::new(path).is_file(),
        Some((loc, entry)) => open_cached(loc).is_ok_and(|a| a.has(entry.trim_start_matches('/'))),
    };
    there || crate::fallback::exists(path)
}

/// Archives found in a folder (`*.xpk`, not recursive), with their `xpk.toml`.
#[cfg(not(target_arch = "wasm32"))]
pub fn discover(dir: &std::path::Path) -> Vec<(std::path::PathBuf, XpkMeta)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_xpk_location(&p.to_string_lossy()))
        .filter_map(|p| open_cached(&p.to_string_lossy()).ok().filter(|a| !crate::audio::is_audio_archive(a)).map(|a| (p, a.meta.clone())))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}
