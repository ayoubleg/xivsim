//! Reader of the game's `sqpack` container: finds a file by its game path and returns its logical bytes, the same bytes
//! Lumina's `GameData.GetFile(path).Data` gives (what `tools/collect` copies), checked byte for byte against it.
//!
//! Layout (all little-endian), as read by Lumina (`SqPack`, `SqPackStream`, MIT):
//! - a game path picks a category by its first folder (`chara` = 04, `vfx` = 08...) and an expansion by its second one
//!   (`ex1`..., else the base game), which name the files `<sqpack>/<ffxiv|exN>/CCEEnn.win32.index` (`nn` = chunk);
//! - `.index`: a 0x400 header, then the index header whose first segment is a table of 16-byte entries: hash of the
//!   file name (low 32 bits) and of its folder (high 32 bits), then `data`; `.index2`: 8-byte entries keyed by the hash
//!   of the whole path. The hash is CRC-32 without the final inversion, over the lower-case text. `.index` may be
//!   absent (8.0 benchmark): the `.index2` alone then finds files;
//! - `data`: bit 0 = the hash collides (look in `.index2`), bits 1-3 = number of the `.datN` file, the rest * 8 = offset;
//! - at that offset: an entry header (size, type, raw size, block count), block tables, then blocks. A block is a
//!   16-byte header and raw deflate data, or stored bytes when its compressed size is 32000;
//! - type 2 (standard): the blocks one after the other; type 4 (texture): the `.tex` header stored as is, then the
//!   blocks of each mip level; type 3 (model): stack, runtime, then vertex / edge / index buffers of three levels of
//!   detail, behind a 0x44-byte `.mdl` header rebuilt from the entry header.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Why a file could not be read.
#[derive(Debug)]
pub enum ReadError {
    /// no index of the game knows this path
    NotFound,
    /// the path names no known category (first folder)
    BadPath(String),
    /// the container does not have the expected shape (damaged install, or a layout this reader does not know)
    Invalid(String),
    Io(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::NotFound => write!(f, "not in the game files"),
            ReadError::BadPath(m) => write!(f, "{m}"),
            ReadError::Invalid(m) => write!(f, "unexpected sqpack data: {m}"),
            ReadError::Io(m) => write!(f, "{m}"),
        }
    }
}

fn inv(m: impl Into<String>) -> ReadError {
    ReadError::Invalid(m.into())
}

fn u16le(b: &[u8], o: usize) -> Result<u16, ReadError> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| inv("table cut short"))
}
fn u32le(b: &[u8], o: usize) -> Result<u32, ReadError> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| inv("table cut short"))
}

/// The game's path hash: CRC-32 (IEEE) without the final inversion.
pub fn hash(text: &str) -> u32 {
    !crc32fast::hash(text.as_bytes())
}

/// Category number of a game path (its first folder).
pub fn category(path: &str) -> Option<u8> {
    Some(match path.split('/').next()? {
        "common" => 0x00,
        "bgcommon" => 0x01,
        "bg" => 0x02,
        "cut" => 0x03,
        "chara" => 0x04,
        "shader" => 0x05,
        "ui" => 0x06,
        "sound" => 0x07,
        "vfx" => 0x08,
        "ui_script" => 0x09,
        "exd" => 0x0a,
        "game_script" => 0x0b,
        "music" => 0x0c,
        _ => return None,
    })
}

/// Expansion number of a game path: `bg/ex2/...` is 2, anything else the base game (0).
pub fn expansion(path: &str) -> u8 {
    path.split('/').nth(1).and_then(|s| s.strip_prefix("ex")).and_then(|n| n.parse::<u8>().ok()).unwrap_or(0)
}

/// One `CCEEnn` chunk: its two hash tables and where its `.datN` files are.
struct Chunk {
    /// `<repo>/CCEEnn.win32`
    stem: PathBuf,
    by_folder_file: HashMap<u64, u32>,
    by_path: HashMap<u32, u32>,
}

fn read_table(path: &Path, entry: usize) -> Result<Vec<u8>, ReadError> {
    let b = std::fs::read(path).map_err(|e| ReadError::Io(format!("{}: {e}", path.display())))?;
    if b.len() < 0x10 || &b[..6] != b"SqPack" {
        return Err(inv(format!("{}: not a sqpack index", path.display())));
    }
    let h = u32le(&b, 0x0C)? as usize;
    let (off, size) = (u32le(&b, h + 8)? as usize, u32le(&b, h + 12)? as usize);
    let t = b.get(off..off + size).ok_or_else(|| inv(format!("{}: index table outside the file", path.display())))?;
    Ok(t[..size - size % entry].to_vec())
}

impl Chunk {
    fn load(stem: PathBuf) -> Result<Chunk, ReadError> {
        let with = |ext: &str| PathBuf::from(format!("{}.{ext}", stem.display()));
        let mut c = Chunk { stem: stem.clone(), by_folder_file: HashMap::new(), by_path: HashMap::new() };
        // `.index` is optional: some installations (the 8.0 benchmark) ship `.index2` only, and the lookup by whole
        // path is then the only one
        let i1 = with("index");
        if i1.is_file() {
            let t = read_table(&i1, 16)?;
            c.by_folder_file.reserve(t.len() / 16);
            for e in t.chunks_exact(16) {
                c.by_folder_file.insert(u64::from_le_bytes(e[..8].try_into().unwrap()), u32::from_le_bytes(e[8..12].try_into().unwrap()));
            }
        }
        let i2 = with("index2");
        if i2.is_file() {
            let t = read_table(&i2, 8)?;
            c.by_path.reserve(t.len() / 8);
            for e in t.chunks_exact(8) {
                c.by_path.insert(u32::from_le_bytes(e[..4].try_into().unwrap()), u32::from_le_bytes(e[4..8].try_into().unwrap()));
            }
        }
        Ok(c)
    }

    /// The `data` word of a path in this chunk.
    fn find(&self, path: &str) -> Option<u32> {
        let (folder, file) = path.rsplit_once('/')?;
        let key = (hash(folder) as u64) << 32 | hash(file) as u64;
        match self.by_folder_file.get(&key) {
            Some(d) if d & 1 == 0 => Some(*d),
            // absent, or two paths share the hash pair: the table keyed by the whole path settles it
            _ => self.by_path.get(&hash(path)).copied().filter(|d| d & 1 == 0),
        }
    }
}

/// A game installation opened for reading. Indexes are loaded on first use; safe to share between threads.
pub struct SqPack {
    root: PathBuf,
    chunks: Mutex<HashMap<(u8, u8), Arc<Vec<Chunk>>>>,
    dats: Mutex<HashMap<PathBuf, Arc<File>>>,
    /// files laid over this installation, asked first (docs/tech/chara-import.md section 20.5)
    overlay: Option<Box<crate::overlay::Overlay>>,
}

impl SqPack {
    /// `root` is the `sqpack` folder (the one that holds `ffxiv/`).
    pub fn open(root: &Path) -> SqPack {
        SqPack { root: root.to_path_buf(), chunks: Mutex::default(), dats: Mutex::default(), overlay: None }
    }

    /// The same installation with `overlay` laid over it: a file the overlay has is read from it, the others from the installation.
    pub fn with_overlay(mut self, overlay: crate::overlay::Overlay) -> SqPack {
        self.overlay = Some(Box::new(overlay));
        self
    }

    /// Whether an overlay is laid over this installation.
    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    fn chunks(&self, cat: u8, ex: u8) -> Result<Arc<Vec<Chunk>>, ReadError> {
        let mut m = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = m.get(&(cat, ex)) {
            return Ok(c.clone());
        }
        let repo = self.root.join(if ex == 0 { "ffxiv".to_string() } else { format!("ex{ex}") });
        let mut v = Vec::new();
        // A chunk exists when it has an `.index` or an `.index2`. All 256 numbers are tried: a partial installation
        // (the benchmark has chunk 08 of `bg/ex5` without 00..07) has gaps. Files with another suffix between
        // `win32` and the extension (`020601.win32.d.index2` in the benchmark) are not chunks of this scheme and are
        // never opened: they repeat most of the paths of the plain chunk with other contents, and which of the two
        // the game prefers is not established.
        for n in 0..=255u8 {
            let stem = repo.join(format!("{cat:02x}{ex:02x}{n:02x}.win32"));
            let has = |ext: &str| PathBuf::from(format!("{}.{ext}", stem.display())).is_file();
            if has("index") || has("index2") {
                v.push(Chunk::load(stem)?);
            }
        }
        let v = Arc::new(v);
        m.insert((cat, ex), v.clone());
        Ok(v)
    }

    fn dat(&self, path: PathBuf) -> Result<Arc<File>, ReadError> {
        let mut m = self.dats.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = m.get(&path) {
            return Ok(f.clone());
        }
        let f = Arc::new(File::open(&path).map_err(|e| ReadError::Io(format!("{}: {e}", path.display())))?);
        m.insert(path, f.clone());
        Ok(f)
    }

    /// Whether the game has a file at `path` (index lookup only, nothing is read).
    pub fn exists(&self, path: &str) -> bool {
        let path = path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
        if self.overlay.as_ref().is_some_and(|o| o.exists(&path)) {
            return true;
        }
        let Some(cat) = category(&path) else { return false };
        let Ok(chunks) = self.chunks(cat, expansion(&path)) else { return false };
        chunks.iter().any(|c| c.find(&path).is_some())
    }

    /// Logical bytes of the file at `path` (a game path, any case).
    pub fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let path = path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
        if let Some(o) = &self.overlay {
            match o.read(&path) {
                Err(ReadError::NotFound) => {}
                r => return r,
            }
        }
        let cat = category(&path).ok_or_else(|| ReadError::BadPath(format!("{path}: unknown game folder")))?;
        let chunks = self.chunks(cat, expansion(&path))?;
        for c in chunks.iter() {
            if let Some(d) = c.find(&path) {
                let dat = self.dat(PathBuf::from(format!("{}.dat{}", c.stem.display(), (d >> 1) & 7)))?;
                return read_entry(&dat, (d & !0xF) as u64 * 8);
            }
        }
        Err(ReadError::NotFound)
    }
}

fn read_at(f: &File, mut off: u64, len: usize) -> Result<Vec<u8>, ReadError> {
    let mut v = vec![0u8; len];
    let mut buf = &mut v[..];
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(f, buf, off);
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(f, buf, off);
        match n {
            Ok(0) => return Err(inv("read past the end of a .dat file")),
            Ok(n) => {
                buf = &mut buf[n..];
                off += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ReadError::Io(e.to_string())),
        }
    }
    Ok(v)
}

/// Appends the content of the block at `off` to `out`; returns the number of bytes added.
fn read_block(f: &File, off: u64, out: &mut Vec<u8>) -> Result<u32, ReadError> {
    let h = read_at(f, off, 16)?;
    let (hsize, csize, usize_) = (u32le(&h, 0)?, u32le(&h, 8)?, u32le(&h, 12)?);
    if usize_ > 64 << 20 {
        return Err(inv("block larger than 64 MiB"));
    }
    if csize == 32000 {
        out.extend(read_at(f, off + hsize as u64, usize_ as usize)?);
        return Ok(usize_);
    }
    let raw = read_at(f, off + hsize as u64, csize as usize)?;
    let data = miniz_oxide::inflate::decompress_to_vec_with_limit(&raw, usize_ as usize).map_err(|e| inv(format!("deflate: {e}")))?;
    if data.len() != usize_ as usize {
        return Err(inv("block shorter than announced"));
    }
    out.extend(data);
    Ok(usize_)
}

fn read_entry(f: &File, off: u64) -> Result<Vec<u8>, ReadError> {
    let head = read_at(f, off, 24)?;
    let (hsize, kind, raw_size, blocks) = (u32le(&head, 0)?, u32le(&head, 4)?, u32le(&head, 8)?, u32le(&head, 20)?);
    if !(24..=1 << 20).contains(&hsize) {
        return Err(inv(format!("entry header of {hsize} bytes")));
    }
    let h = read_at(f, off, hsize as usize)?;
    let base = off + hsize as u64;
    let mut out = Vec::with_capacity(raw_size as usize);
    match kind {
        2 => {
            for i in 0..blocks as usize {
                read_block(f, base + u32le(&h, 24 + i * 8)? as u64, &mut out)?;
            }
        }
        4 => read_texture(f, &h, base, blocks as usize, &mut out)?,
        3 => read_model(f, &h, base, &mut out)?,
        1 => return Err(inv("empty placeholder entry")),
        k => return Err(inv(format!("entry type {k}"))),
    }
    // The entry announces the size of the file. A few textures (volume textures such as bgcommon/nature/sky/texture/
    // sky_001.tex) store fewer bytes than announced: the file is that size, zero-filled at the end (as Lumina gives it).
    if out.len() < raw_size as usize && kind != 3 {
        out.resize(raw_size as usize, 0);
    }
    Ok(out)
}

/// Texture entry: per mip level (offset, compressed size, size, first block, block count), then the compressed size
/// of every block. The bytes before the first level are the `.tex` header, stored as is.
fn read_texture(f: &File, h: &[u8], base: u64, lods: usize, out: &mut Vec<u8>) -> Result<(), ReadError> {
    let sizes = 24 + lods * 20;
    if lods == 0 {
        return Ok(());
    }
    let header_len = u32le(h, 24)?;
    out.extend(read_at(f, base, header_len as usize)?);
    for i in 0..lods {
        let e = 24 + i * 20;
        let (coff, csize, first, count) = (u32le(h, e)?, u32le(h, e + 4)?, u32le(h, e + 12)? as usize, u32le(h, e + 16)? as usize);
        if csize == 0 {
            continue;
        }
        let mut at = base + coff as u64;
        for j in 0..count {
            read_block(f, at, out)?;
            at += u16le(h, sizes + (first + j) * 2)? as u64;
        }
    }
    Ok(())
}

/// Model entry. Field offsets in the entry header (`ModelBlock` of Lumina): sizes at 0x18, compressed sizes at 0x44,
/// offsets at 0x70, first block of each part at 0x9C, block counts at 0xB2, then the counts copied to the `.mdl` header.
/// Each group of 11 values is: stack, runtime, vertex[3], edge geometry[3], index[3].
fn read_model(f: &File, h: &[u8], base: u64, out: &mut Vec<u8>) -> Result<(), ReadError> {
    const HEADER: usize = 0x44;
    let offset = |k: usize| u32le(h, 0x70 + k * 4);
    let first = |k: usize| u16le(h, 0x9C + k * 2);
    let count = |k: usize| u16le(h, 0xB2 + k * 2);
    let total: usize = (0..11).map(|k| count(k).map(|c| c as usize)).sum::<Result<usize, _>>()?;
    let sizes = 0xD0usize;
    if h.len() < sizes + total * 2 {
        return Err(inv("model block table outside the entry header"));
    }
    out.resize(HEADER, 0);
    // reads the blocks of part `k`, returns the bytes added
    let part = |k: usize, out: &mut Vec<u8>| -> Result<u32, ReadError> {
        let (mut at, i0) = (base + offset(k)? as u64, first(k)? as usize);
        let mut n = 0;
        for j in 0..count(k)? as usize {
            n += read_block(f, at, out)?;
            at += u16le(h, sizes + (i0 + j) * 2)? as u64;
        }
        Ok(n)
    };
    let stack = part(0, out)?;
    let runtime = part(1, out)?;
    let (mut voff, mut ioff, mut vsize, mut isize_) = ([0u32; 3], [0u32; 3], [0u32; 3], [0u32; 3]);
    for l in 0..3 {
        if count(2 + l)? != 0 {
            let at = out.len() as u32;
            voff[l] = if l == 0 || at != voff[l - 1] { at } else { 0 };
            vsize[l] = part(2 + l, out)?;
        }
        if count(5 + l)? != 0 {
            part(5 + l, out)?;
        }
        if count(8 + l)? != 0 {
            let at = out.len() as u32;
            ioff[l] = if l == 0 || at != ioff[l - 1] { at } else { 0 };
            isize_[l] = part(8 + l, out)?;
        }
    }
    let mut head = Vec::with_capacity(HEADER);
    head.extend(u32le(h, 0x14)?.to_le_bytes()); // version
    head.extend(stack.to_le_bytes());
    head.extend(runtime.to_le_bytes());
    head.extend(&h[0xC8..0xCC]); // vertex declaration count, material count
    for v in [voff, ioff, vsize, isize_] {
        for x in v {
            head.extend(x.to_le_bytes());
        }
    }
    head.extend(&h[0xCC..0xCF]); // level of detail count, index buffer streaming, edge geometry
    head.push(0);
    out[..HEADER].copy_from_slice(&head);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_to_category_and_expansion() {
        assert_eq!(category("vfx/common/eff/a.avfx"), Some(8));
        assert_eq!(category("nope/a"), None);
        assert_eq!(expansion("bg/ex2/01_gyr_g3/a.lgb"), 2);
        assert_eq!(expansion("bg/ffxiv/a.lgb"), 0);
        assert_eq!(expansion("chara/monster/m0001/a.mdl"), 0);
    }

    #[test]
    fn hash_is_crc32_without_final_inversion() {
        assert_eq!(hash(""), 0xFFFF_FFFF);
        assert_eq!(hash("a"), !crc32fast::hash(b"a"));
    }

    /// An index file of the given table (`entry` bytes per row), shaped as `read_table` expects.
    fn index_file(rows: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..6].copy_from_slice(b"SqPack");
        b[0x0C..0x10].copy_from_slice(&0x400u32.to_le_bytes());
        let body: Vec<u8> = rows.concat();
        // the index header sits at 0x400; its first segment says where the table is and how long
        b.resize(0x800, 0);
        b[0x408..0x40C].copy_from_slice(&0x800u32.to_le_bytes());
        b[0x40C..0x410].copy_from_slice(&(body.len() as u32).to_le_bytes());
        b.extend(body);
        b
    }

    /// A one-block stored entry of type 2 holding `payload`.
    fn stored_entry(payload: &[u8]) -> Vec<u8> {
        let mut e = Vec::new();
        for v in [32u32, 2, payload.len() as u32, 0, 0, 1] {
            e.extend(v.to_le_bytes());
        }
        e.extend(0u32.to_le_bytes()); // block offset, from the end of the entry header
        e.extend((16 + payload.len() as u32).to_le_bytes());
        for v in [16u32, 0, 32000, payload.len() as u32] {
            e.extend(v.to_le_bytes());
        }
        e.extend(payload);
        e
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xivsim-sqpack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A chunk with `.index2` and `.dat0` only (no `.index`), another chunk number with a gap before it, and a
    /// `.d` pair that must stay unread: the file is found by the whole-path table alone.
    #[test]
    fn reads_a_chunk_with_index2_only() {
        let root = scratch("index2");
        let repo = root.join("ffxiv");
        std::fs::create_dir_all(&repo).unwrap();
        let path = "chara/xls/charamake/test.cmp";
        let entry = stored_entry(b"hello index2");
        // the entry sits at 0x800 in the .dat0; the data word is offset / 8 (a multiple of 16 here), dat 0, no synonym
        let mut dat = vec![0u8; 0x800];
        dat.extend(&entry);
        let mut row = hash(path).to_le_bytes().to_vec();
        row.extend((0x800u32 / 8).to_le_bytes());
        // chunk 03 (04 = chara, ex 00): numbers 00..02 do not exist
        std::fs::write(repo.join("040003.win32.index2"), index_file(&[row.clone()])).unwrap();
        std::fs::write(repo.join("040003.win32.dat0"), &dat).unwrap();
        // a `.d` pair with the same path and other content
        let other = stored_entry(b"not this one!");
        let mut dat_d = vec![0u8; 0x800];
        dat_d.extend(&other);
        std::fs::write(repo.join("040003.win32.d.index2"), index_file(&[row])).unwrap();
        std::fs::write(repo.join("040003.win32.d.dat0"), &dat_d).unwrap();

        let sq = SqPack::open(&root);
        assert!(sq.exists(path));
        assert!(!sq.exists("chara/xls/charamake/other.cmp"));
        assert_eq!(sq.read(path).unwrap(), b"hello index2");
        assert!(matches!(sq.read("chara/xls/charamake/other.cmp"), Err(ReadError::NotFound)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A few character files of the 8.0 benchmark and the current game's: reads on both
    /// installations (skipped without `XIVSIM_GAME_DIR` / `XIVSIM_BENCH_GAME_DIR`).
    #[test]
    fn character_files_read_on_the_game_and_the_8_0_benchmark() {
        let files = [
            ("chara/xls/charamake/human.cmp", 186_752usize),
            ("chara/xls/bonedeformer/human.pbd", 256_228),
            ("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb", 8_625),
            ("chara/human/c0101/obj/body/b0001/material/v0001/mt_c0101b0001_a.mtrl", 492),
            ("shader/sm5/shpk/skin.shpk", 0),
        ];
        let mut ran = false;
        for var in ["XIVSIM_GAME_DIR", "XIVSIM_BENCH_GAME_DIR"] {
            let Ok(dir) = std::env::var(var) else { continue };
            let Some(root) = crate::locate::game_dir(Path::new(&dir)) else { panic!("{var} is not a game folder") };
            let sq = SqPack::open(&root.join("sqpack"));
            for (f, size) in files {
                let b = sq.read(f).unwrap_or_else(|e| panic!("{var}: {f}: {e}"));
                assert!(sq.exists(f));
                if size != 0 {
                    assert_eq!(b.len(), size, "{var}: {f}");
                } else {
                    assert_eq!(&b[..4], b"ShPk", "{var}: {f}");
                }
            }
            ran = true;
        }
        if !ran {
            eprintln!("no game folder given: game-file test skipped");
        }
    }
}
