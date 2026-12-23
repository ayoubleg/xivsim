//! Writing an `.xpk` (native only): `xivsim-cli pack build`. The archive is deterministic (fixed dates, entries in a
//! fixed order, no extra fields): building twice gives the same bytes.
//!
//! Order of the entries (docs/tech/pack-format.md): `xpk.toml`, then the logic files of the fight layer and of its
//! base (`pack.toml`, tables, scripts, strats, locales: everything the mount reads), then the `game/` files of the fight
//! layer then of the base, then `players/`, each group sorted by path, so a folder is one contiguous run of bytes. The
//! index of game files does not say which phase uses which file, so game files are grouped by folder, not by phase.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufWriter, Seek, SeekFrom, Write};

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::source::{DirSource, PackPath, PackSource};
use crate::xpk::*;

/// Where the bytes of an input come from.
pub enum InputSrc {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

pub struct Input {
    pub name: String,
    pub src: InputSrc,
}

#[derive(Clone, Debug)]
pub struct BuildOptions {
    /// zstd level, 1..=19 (the decoder of the browser build reads windows up to 100 MB; level 19 uses 8 MB)
    pub level: i32,
    /// no `game/` files (except the indexes `game/index.toml`, `game/ui_index.toml`); no `players/` either; each layer gets
    /// `game/files.toml`, the list of the game files left out (path, size, SHA-256) the extractor reads
    pub public: bool,
    /// version of the game the `game/` files come from (`ffxivgame.ver`), recorded in `game/files.toml`
    pub game_version: Option<String>,
    pub threads: usize,
    /// ZIP64 records even for a small archive (tests)
    pub force_zip64: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions {
            level: 12,
            public: false,
            game_version: None,
            threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
            force_zip64: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BuildReport {
    pub entries: usize,
    pub zstd_entries: usize,
    pub stored_entries: usize,
    pub raw_bytes: u64,
    pub archive_bytes: u64,
    pub seconds: f64,
    pub meta: Option<XpkMeta>,
    /// files not stored because another path has the same bytes: (count, bytes) under `players/`, under `game/`, others
    pub aliased_players: (usize, u64),
    pub aliased_game: (usize, u64),
    pub aliased_other: (usize, u64),
}

struct Prepared {
    crc: u32,
    size: u64,
    method: u16,
    data: Vec<u8>,
}

fn prepare(src: &InputSrc, level: i32) -> Result<Prepared, String> {
    let owned;
    let bytes: &[u8] = match src {
        InputSrc::Bytes(b) => b,
        InputSrc::Path(p) => {
            owned = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            &owned
        }
    };
    let crc = crc32fast::hash(bytes);
    let size = bytes.len() as u64;
    if size >= 0xFFFF_FFFF {
        return Err("an entry of 4 GiB or more is not supported".into());
    }
    if bytes.len() >= 64 {
        let z = zstd::bulk::compress(bytes, level).map_err(|e| format!("zstd: {e}"))?;
        // keep the compressed form only if it saves at least 3 %: a stored entry reads faster
        if (z.len() as u64) * 100 < size * 97 {
            return Ok(Prepared { crc, size, method: METHOD_ZSTD, data: z });
        }
    }
    Ok(Prepared { crc, size, method: METHOD_STORED, data: bytes.to_vec() })
}

fn local_header(name: &str, method: u16, crc: u32, csize: u32, size: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(30 + name.len());
    h.extend(SIG_LOCAL.to_le_bytes());
    h.extend(63u16.to_le_bytes()); // version needed (zstd, method 93)
    h.extend(0x0800u16.to_le_bytes()); // flags: UTF-8 names
    h.extend(method.to_le_bytes());
    h.extend(0u16.to_le_bytes()); // time
    h.extend(0x0021u16.to_le_bytes()); // date: 1980-01-01
    h.extend(crc.to_le_bytes());
    h.extend(csize.to_le_bytes());
    h.extend(size.to_le_bytes());
    h.extend((name.len() as u16).to_le_bytes());
    h.extend(0u16.to_le_bytes()); // no extra field: the data follows the name (readers rely on it for ranges)
    h.extend(name.as_bytes());
    h
}

fn central_record(e: &Entry, force64: bool) -> Vec<u8> {
    let big_off = force64 || e.offset >= 0xFFFF_FFFF;
    let mut extra = Vec::new();
    if big_off {
        extra.extend(1u16.to_le_bytes());
        extra.extend(8u16.to_le_bytes());
        extra.extend(e.offset.to_le_bytes());
    }
    let mut h = Vec::with_capacity(46 + e.name.len() + extra.len());
    h.extend(SIG_CD.to_le_bytes());
    h.extend(63u16.to_le_bytes()); // made by
    h.extend(63u16.to_le_bytes()); // needed
    h.extend(0x0800u16.to_le_bytes());
    h.extend(e.method.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend(0x0021u16.to_le_bytes());
    h.extend(e.crc.to_le_bytes());
    h.extend((e.csize as u32).to_le_bytes());
    h.extend((e.size as u32).to_le_bytes());
    h.extend((e.name.len() as u16).to_le_bytes());
    h.extend((extra.len() as u16).to_le_bytes());
    h.extend(0u16.to_le_bytes()); // comment
    h.extend(0u16.to_le_bytes()); // disk
    h.extend(0u16.to_le_bytes()); // internal attrs
    h.extend(0u32.to_le_bytes()); // external attrs
    h.extend((if big_off { 0xFFFF_FFFFu32 } else { e.offset as u32 }).to_le_bytes());
    h.extend(e.name.as_bytes());
    h.extend(extra);
    h
}

fn meta_text(m: &XpkMeta) -> Result<String, String> {
    let mut t = String::from("# Description of this archive (docs/tech/pack-format.md). Written by `xivsim-cli pack build`.\n");
    t.push_str(&toml::to_string(m).map_err(|e| format!("xpk.toml: {e}"))?);
    Ok(t)
}

/// SHA-256 and size of every input, in parallel (inputs that are paths are read one at a time per thread).
fn hash_inputs(inputs: &[Input], threads: usize) -> Result<Vec<([u8; 32], u64)>, String> {
    let slots: Vec<Mutex<Option<Result<([u8; 32], u64), String>>>> = inputs.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(inputs.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(inp) = inputs.get(i) else { break };
                let r = match &inp.src {
                    InputSrc::Bytes(b) => Ok((Sha256::digest(b).into(), b.len() as u64)),
                    InputSrc::Path(p) => std::fs::read(p).map(|b| (Sha256::digest(&b).into(), b.len() as u64)).map_err(|e| format!("{}: {e}", p.display())),
                };
                *slots[i].lock().unwrap() = Some(r);
            });
        }
    });
    slots.into_iter().map(|s| s.into_inner().unwrap().ok_or_else(|| "worker did not finish".to_string())?).collect()
}

/// Writes `inputs` (in the order given; `xpk.toml` is put first by this function) to `out`. Inputs with the same bytes
/// are stored once, at the first of their paths; the others become aliases listed in the [`ALIAS`] entry (right after
/// `xpk.toml`).
pub fn write_archive(out: &Path, mut meta: XpkMeta, inputs: Vec<Input>, opts: &BuildOptions) -> Result<BuildReport, String> {
    let t0 = Instant::now();
    let mut report = BuildReport::default();
    let hashes = hash_inputs(&inputs, opts.threads)?;
    let mut first: HashMap<[u8; 32], usize> = HashMap::new();
    let mut alias: BTreeMap<String, String> = BTreeMap::new();
    let mut kept: Vec<&Input> = Vec::with_capacity(inputs.len());
    for (i, inp) in inputs.iter().enumerate() {
        match first.get(&hashes[i].0) {
            Some(&j) => {
                alias.insert(inp.name.clone(), inputs[j].name.clone());
                let st = if inp.name.contains("/players/") {
                    &mut report.aliased_players
                } else if inp.name.contains("/game/") {
                    &mut report.aliased_game
                } else {
                    &mut report.aliased_other
                };
                st.0 += 1;
                st.1 += hashes[i].1;
            }
            None => {
                first.insert(hashes[i].0, i);
                kept.push(inp);
            }
        }
    }
    let alias_input;
    if !alias.is_empty() {
        #[derive(serde::Serialize)]
        struct T<'a> {
            alias: &'a BTreeMap<String, String>,
        }
        let text = toml::to_string(&T { alias: &alias }).map_err(|e| format!("{ALIAS}: {e}"))?;
        alias_input = Input { name: ALIAS.to_string(), src: InputSrc::Bytes(text.into_bytes()) };
        kept.insert(0, &alias_input);
    }
    meta.entries = kept.len() as u64 + 1;
    meta.content_hash = "0".repeat(64);
    let placeholder = meta_text(&meta)?;
    let file = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let mut pos: u64 = 0;
    let mut entries: Vec<Entry> = Vec::with_capacity(kept.len() + 1);
    let werr = |e: std::io::Error| format!("{}: {e}", out.display());

    // xpk.toml: stored, fixed length so it can be patched once the content hash is known
    let mbytes = placeholder.as_bytes();
    let mcrc = crc32fast::hash(mbytes);
    let me = Entry { name: META.into(), method: METHOD_STORED, crc: mcrc, csize: mbytes.len() as u64, size: mbytes.len() as u64, offset: 0 };
    let hdr = local_header(META, METHOD_STORED, mcrc, mbytes.len() as u32, mbytes.len() as u32);
    w.write_all(&hdr).map_err(werr)?;
    w.write_all(mbytes).map_err(werr)?;
    pos += hdr.len() as u64 + mbytes.len() as u64;
    entries.push(me);

    let window = opts.threads.max(1) * 4;
    for batch in kept.chunks(window) {
        let slots: Vec<Mutex<Option<Result<Prepared, String>>>> = batch.iter().map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..opts.threads.max(1).min(batch.len()) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= batch.len() {
                        break;
                    }
                    let r = prepare(&batch[i].src, opts.level).map_err(|e| format!("{}: {e}", batch[i].name));
                    *slots[i].lock().unwrap() = Some(r);
                });
            }
        });
        for (inp, slot) in batch.iter().zip(slots) {
            let p = slot.into_inner().unwrap().ok_or("worker did not finish")??;
            let e = Entry { name: inp.name.clone(), method: p.method, crc: p.crc, csize: p.data.len() as u64, size: p.size, offset: pos };
            let hdr = local_header(&e.name, e.method, e.crc, e.csize as u32, e.size as u32);
            w.write_all(&hdr).map_err(werr)?;
            w.write_all(&p.data).map_err(werr)?;
            pos += hdr.len() as u64 + p.data.len() as u64;
            report.raw_bytes += p.size;
            if p.method == METHOD_ZSTD {
                report.zstd_entries += 1;
            } else {
                report.stored_entries += 1;
            }
            entries.push(e);
        }
    }

    // content hash, then patch xpk.toml in place (same length)
    meta.content_hash = content_hash(&entries, &alias);
    let final_text = meta_text(&meta)?;
    if final_text.len() != placeholder.len() {
        return Err("xpk.toml changed length".into());
    }
    let fcrc = crc32fast::hash(final_text.as_bytes());
    let data_at = entries[0].data_start();
    w.seek(SeekFrom::Start(14)).map_err(werr)?;
    w.write_all(&fcrc.to_le_bytes()).map_err(werr)?;
    w.seek(SeekFrom::Start(data_at)).map_err(werr)?;
    w.write_all(final_text.as_bytes()).map_err(werr)?;
    w.seek(SeekFrom::Start(pos)).map_err(werr)?;
    entries[0].crc = fcrc;
    report.raw_bytes += mbytes.len() as u64;
    report.stored_entries += 1;

    // central directory and end records
    let cd_off = pos;
    let mut cd_len = 0u64;
    for e in &entries {
        let r = central_record(e, opts.force_zip64);
        w.write_all(&r).map_err(werr)?;
        cd_len += r.len() as u64;
    }
    pos += cd_len;
    let n = entries.len() as u64;
    let z64 = opts.force_zip64 || n > 0xFFFE || cd_off >= 0xFFFF_FFFF || cd_len >= 0xFFFF_FFFF;
    if z64 {
        let rec_off = pos;
        let mut r = Vec::with_capacity(56 + 20);
        r.extend(SIG_EOCD64.to_le_bytes());
        r.extend(44u64.to_le_bytes());
        r.extend(63u16.to_le_bytes());
        r.extend(63u16.to_le_bytes());
        r.extend(0u32.to_le_bytes());
        r.extend(0u32.to_le_bytes());
        r.extend(n.to_le_bytes());
        r.extend(n.to_le_bytes());
        r.extend(cd_len.to_le_bytes());
        r.extend(cd_off.to_le_bytes());
        r.extend(SIG_LOC64.to_le_bytes());
        r.extend(0u32.to_le_bytes());
        r.extend(rec_off.to_le_bytes());
        r.extend(1u32.to_le_bytes());
        w.write_all(&r).map_err(werr)?;
        pos += r.len() as u64;
    }
    let mut eocd = Vec::with_capacity(EOCD_LEN);
    eocd.extend(SIG_EOCD.to_le_bytes());
    eocd.extend(0u16.to_le_bytes());
    eocd.extend(0u16.to_le_bytes());
    let c16 = if z64 { 0xFFFFu16 } else { n as u16 };
    eocd.extend(c16.to_le_bytes());
    eocd.extend(c16.to_le_bytes());
    eocd.extend((if z64 { 0xFFFF_FFFFu32 } else { cd_len as u32 }).to_le_bytes());
    eocd.extend((if z64 { 0xFFFF_FFFFu32 } else { cd_off as u32 }).to_le_bytes());
    eocd.extend(0u16.to_le_bytes());
    w.write_all(&eocd).map_err(werr)?;
    pos += eocd.len() as u64;
    w.flush().map_err(werr)?;

    report.entries = entries.len();
    report.archive_bytes = pos;
    report.seconds = t0.elapsed().as_secs_f64();
    report.meta = Some(meta);
    Ok(report)
}

fn base_dir(dir: &Path, base_id: &str) -> PathBuf {
    dir.parent().unwrap_or(dir).join(base_id)
}

/// Paths of one layer folder, with the group they sort in (0 logic, 1 game, 2 players). The two indexes of `game/`
/// only name paths: they are logic files, kept in a public archive.
fn layer_files(root: &Path) -> Result<Vec<(u8, PackPath)>, String> {
    let src = DirSource::new(root);
    let mut v = Vec::new();
    for p in src.list().map_err(|e| e.to_string())? {
        let s = p.as_str();
        if s == "manifest.json" || s == "game/files.json" || s == crate::extracted::MANIFEST || s.starts_with(".git") {
            continue; // artefacts of the browser build (folder manifests) and of this build, not part of a pack
        }
        let group = if s.starts_with("players/") {
            2
        } else if s.starts_with("game/") && s != "game/index.toml" && s != "game/ui_index.toml" && s != crate::gamemanifest::FILE {
            1
        } else {
            0
        };
        v.push((group, p));
    }
    Ok(v)
}

/// `players/<seat>.json`: the appearance of a seat (docs/tech/pack-format.md section 11), kept by a public pack.
fn is_look_json(path: &str) -> bool {
    path.strip_prefix("players/").is_some_and(|r| r.ends_with(".json") && !r.contains('/'))
}

/// What `pack public` writes: the folders of the pack and of its base layer under `out`, each as a public archive holds it (the
/// logic files, `game/index.toml`, `game/ui_index.toml`, `game/manifest.tsv`, the looks `players/<seat>.json`; no other file
/// of `game/`, nothing else of `players/`). Nothing is written next to the pack and nothing is published: the folders are for
/// a machine that has the game. Returns the folders written.
pub fn write_public_folders(dir: &Path, out: &Path) -> Result<Vec<(String, usize)>, String> {
    let pack = crate::mount_dir(dir).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    let mut layers = vec![dir.to_path_buf()];
    if let Some(b) = &pack.base_id {
        layers.push(base_dir(dir, b));
    }
    let mut written = Vec::new();
    for root in layers {
        let name = root.file_name().map(|n| n.to_string_lossy().to_string()).ok_or_else(|| format!("{}: no folder name", root.display()))?;
        let target = out.join(&name);
        if target.canonicalize().ok() == root.canonicalize().ok() {
            return Err(format!("{}: the output folder is the pack's own", target.display()));
        }
        let mut n = 0;
        for (g, p) in layer_files(&root)? {
            if g == 1 || (g == 2 && !is_look_json(p.as_str())) {
                continue;
            }
            let dest = layer_path(&target, &p);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            std::fs::copy(layer_path(&root, &p), &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            n += 1;
        }
        written.push((name, n));
    }
    Ok(written)
}

/// `players/<seat>/<Name>.gltf`, and `<Name>.bin` next to it, when `<Name>.glb` is there too: the export's second copy.
fn is_duplicate_gltf(path: &str, have: &std::collections::HashSet<&str>) -> bool {
    let (stem, ext) = match path.rsplit_once('.') {
        Some(x) => x,
        None => return false,
    };
    match ext {
        "gltf" => have.contains(format!("{stem}.glb").as_str()),
        "bin" => have.contains(format!("{stem}.glb").as_str()) && have.contains(format!("{stem}.gltf").as_str()),
        _ => false,
    }
}

fn machine_path(path: &str) -> bool {
    // Meddle prefixes some FullPath values with a Penumbra token separated by pipes.
    path.split('|').map(str::trim_start).any(|part| {
        part.starts_with(['/', '\\', '~'])
            || part.contains(':')
            || part.split(['/', '\\']).any(|segment| segment == "..")
    })
}

fn strip_machine_paths(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::Array(values) => {
            for value in values {
                changed |= strip_machine_paths(value);
            }
        }
        Value::Object(fields) => {
            if fields.get("FullPath").and_then(Value::as_str).is_some_and(machine_path) {
                let game_path = fields
                    .get("GamePath")
                    .and_then(Value::as_str)
                    .filter(|path| !machine_path(path) && !path.contains('|') && !path.chars().any(char::is_control))
                    .and_then(PackPath::new);
                let logical = game_path.as_ref().map_or("", PackPath::as_str);
                fields.insert("FullPath".into(), Value::String(logical.into()));
                changed = true;
            }
            if fields.get("GamePath").and_then(Value::as_str).is_some_and(machine_path) {
                fields.insert("GamePath".into(), Value::String(String::new()));
                changed = true;
            }
            for value in fields.values_mut() {
                changed |= strip_machine_paths(value);
            }
        }
        _ => {}
    }
    changed
}

fn player_blob_for_archive(bytes: Vec<u8>) -> Result<Vec<u8>, serde_json::Error> {
    let json = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let mut blob = serde_json::from_slice(json)?;
    if strip_machine_paths(&mut blob) {
        serde_json::to_vec(&blob)
    } else {
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn archived_player_blob_uses_logical_paths_and_drops_other_machine_paths() {
        let input = json!({
            "Attaches": [
                {"Path": {"FullPath": r"|mod|D:\local\mod.tex", "GamePath": r"chara\model\diffuse.tex"}},
                {"Path": {"FullPath": r"\\computer\share\other.tex"}},
                {"Path": {"FullPath": "/home/user/local.tex", "GamePath": "file:///local/other.tex"}},
                {"Path": {"FullPath": "|variant|chara/model/unchanged.tex", "GamePath": "unchanged.tex"}}
            ],
            "Note": "custom equipment"
        });
        let bytes = player_blob_for_archive(serde_json::to_vec(&input).unwrap()).unwrap();
        let output: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(output["Attaches"][0]["Path"]["FullPath"], "chara/model/diffuse.tex");
        assert_eq!(output["Attaches"][1]["Path"]["FullPath"], "");
        assert_eq!(output["Attaches"][2]["Path"]["FullPath"], "");
        assert_eq!(output["Attaches"][2]["Path"]["GamePath"], "");
        assert_eq!(output["Attaches"][3], input["Attaches"][3]);
        assert_eq!(output["Note"], input["Note"]);
    }

    #[test]
    fn player_blob_without_machine_paths_keeps_its_original_bytes() {
        let bytes = b"\xef\xbb\xbf{\n  \"Path\": {\"FullPath\": \"chara/model/a.tex\"}\n}\n".to_vec();
        assert_eq!(player_blob_for_archive(bytes.clone()).unwrap(), bytes);
    }
}

fn layer_path(root: &Path, p: &PackPath) -> PathBuf {
    let mut file = root.to_path_buf();
    for c in p.as_str().split('/') {
        file.push(c);
    }
    file
}

/// `game/files.toml` of a layer: the game files of its folder (`paths`, relative to the layer), hashed.
fn game_manifest(root: &Path, paths: &[PackPath], game_version: Option<&str>, threads: usize) -> Result<Vec<u8>, String> {
    use crate::extracted::{sha256_hex, FileRef, GameManifest, FORMAT};
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(String, Result<FileRef, String>)>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(paths.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(p) = paths.get(i) else { break };
                let file = layer_path(root, p);
                let r = std::fs::read(&file).map(|b| FileRef { size: b.len() as u64, sha256: sha256_hex(&b) }).map_err(|e| format!("{}: {e}", file.display()));
                let game_path = p.as_str().strip_prefix("game/").unwrap_or(p.as_str()).to_string();
                done.lock().unwrap().push((game_path, r));
            });
        }
    });
    let mut m = GameManifest { format: FORMAT, game_version: game_version.map(str::to_string), files: Default::default() };
    for (p, r) in done.into_inner().unwrap() {
        m.files.insert(p, r?);
    }
    Ok(m.to_text().into_bytes())
}

/// Builds the `.xpk` of the pack folder `dir` (and of its base folder, the sibling named by `pack.toml`). The pack is
/// mounted first: a pack that does not mount is not archived. `xpk.toml` records the `logic_hash` of that mount.
pub fn build_pack(dir: &Path, out: &Path, opts: &BuildOptions) -> Result<BuildReport, String> {
    if crate::audio::is_audio_dir(dir) {
        return build_audio_pack(dir, out, opts);
    }
    let pack = crate::mount_dir(dir).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    let base_id = pack.base_id.clone();
    let mut groups: Vec<(u8, u8, String, InputSrc)> = Vec::new(); // (group, layer order, entry name, bytes)
    let mut add = |root: &Path, prefix: &str, layer: u8| -> Result<(), String> {
        let mut game: Vec<PackPath> = Vec::new();
        let files = layer_files(root)?;
        let have: std::collections::HashSet<&str> = files.iter().map(|(_, p)| p.as_str()).collect();
        for (g, p) in &files {
            let (g, p) = (*g, p.clone());
            // a Meddle export is written twice (`X.glb`, and `X.gltf` + `X.bin`); the loader reads the `.glb` only
            // (render/src/model/meddle.rs), so the second copy stays on disk and out of the archive
            if g == 2 && is_duplicate_gltf(p.as_str(), &have) {
                continue;
            }
            // public: the raw game files are left out and listed; the player exports (`players/`) are derived from
            // the game data and are left out too (nothing lists them: the user copies their own, docs/tech/extract.md)
            if opts.public && g == 1 {
                game.push(p);
                continue;
            }
            // the looks (`players/<seat>.json`, an appearance and no game file) stay: the installation assembles the characters
            if opts.public && g == 2 && !is_look_json(p.as_str()) {
                continue;
            }
            let file = layer_path(root, &p);
            let input = if g == 2 && p.file_name().ends_with("_blob.json") {
                // Only the archive sees these bytes. Keep the local export and its cache intact.
                let bytes = std::fs::read(&file).map_err(|e| format!("{prefix}/{p}: {e}"))?;
                InputSrc::Bytes(player_blob_for_archive(bytes).map_err(|e| format!("{prefix}/{p}: {e}"))?)
            } else {
                InputSrc::Path(file)
            };
            groups.push((g, layer, format!("{prefix}/{p}"), input));
        }
        if opts.public && !game.is_empty() {
            let m = game_manifest(root, &game, opts.game_version.as_deref(), opts.threads)?;
            // `game/manifest.tsv` (what the application compares the installation with): the folder's own when it has one
            // (`xivsim-cli pack game-manifest`), else the same numbers as `files.toml`
            if !have.contains(crate::gamemanifest::FILE) {
                let g = crate::extracted::GameManifest::parse(&m)?;
                let tsv = crate::gamemanifest::Manifest {
                    version: g.game_version.clone(),
                    files: g.files.iter().filter(|(p, _)| crate::fallback::serves(p)).map(|(p, f)| (p.clone(), crate::gamemanifest::Entry { size: f.size, sha256: f.sha256.clone() })).collect(),
                };
                groups.push((0, layer, format!("{prefix}/{}", crate::gamemanifest::FILE), InputSrc::Bytes(tsv.to_text().into_bytes())));
            }
            groups.push((0, layer, format!("{prefix}/{}", crate::extracted::MANIFEST), InputSrc::Bytes(m)));
        }
        Ok(())
    };
    add(dir, PREFIX_FIGHT, 0)?;
    if let Some(b) = &base_id {
        add(&base_dir(dir, b), PREFIX_BASE, 1)?;
    }
    // public: the sound index of the fight (`<id>-audio` beside the pack: its two logic files, never a `.scd`), so the sound can be
    // read from the installed game. An older program ignores the folder.
    if opts.public {
        let adir = dir.parent().unwrap_or(dir).join(format!("{}-audio", pack.id()));
        if crate::audio::is_audio_dir(&adir) {
            for name in ["pack.toml", "game/index.toml"] {
                let p = PackPath::new(name).expect("static path");
                groups.push((0, 2, format!("{}/{name}", crate::audio::PREFIX_AUDIO), InputSrc::Path(layer_path(&adir, &p))));
            }
        }
    }
    groups.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    let inputs = groups.into_iter().map(|(_, _, name, src)| Input { name, src }).collect();
    let meta = XpkMeta {
        format: FORMAT,
        id: pack.id().to_string(),
        version: pack.manifest.pack.version.clone(),
        base: base_id,
        public: opts.public,
        logic_hash: pack.logic_hash_hex(),
        content_hash: String::new(),
        entries: 0,
    };
    write_archive(out, meta, inputs, opts)
}

/// Builds the `.xpk` of an audio pack (`kind = "audio"`): its folder alone, no base layer. Refused with `--public`: the
/// `.scd` files are the game's own and are only ever shared privately (docs/tech/licence.md); an archive without them
/// would be an empty shell. Refused too when the index names files that are not in the folder (run `collect audio`).
fn build_audio_pack(dir: &Path, out: &Path, opts: &BuildOptions) -> Result<BuildReport, String> {
    if opts.public {
        return Err("--public is refused for an audio pack: its files are the game's own (copyrighted) and are shared privately only; \
            build it without --public and do not publish the archive"
            .into());
    }
    let audio = crate::audio::load_dir(dir).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    if audio.missing() > 0 {
        return Err(format!("{} of {} sound files of the index are not in {}: run `collect audio` first", audio.missing(), audio.index.file.len(), dir.display()));
    }
    let mut inputs = Vec::new();
    for (_, p) in layer_files(dir)? {
        inputs.push((p.as_str().to_string(), layer_path(dir, &p)));
    }
    inputs.sort();
    // logic_hash: the two logic files, the way the other archives hash theirs (name, length, bytes)
    let mut h = Sha256::new();
    for name in ["pack.toml", "game/index.toml"] {
        let bytes = std::fs::read(layer_path(dir, &PackPath::new(name).expect("static path"))).map_err(|e| format!("{name}: {e}"))?;
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    let meta = XpkMeta {
        format: FORMAT,
        id: audio.id.clone(),
        version: audio.version.clone(),
        base: None,
        public: false,
        logic_hash: h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        content_hash: String::new(),
        entries: 0,
    };
    let inputs = inputs.into_iter().map(|(name, path)| Input { name: format!("{PREFIX_FIGHT}/{name}"), src: InputSrc::Path(path) }).collect();
    write_archive(out, meta, inputs, opts)
}
