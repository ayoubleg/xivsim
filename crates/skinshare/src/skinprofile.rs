//! The SECOND validation profile: a converted skin (the folder written by `tools/skinfit`), as opposed to the first profile
//! of `kind.rs` / `guard.rs` (the game's own files under `chara/`). docs/tech/skin-share.md section 11.5.
//!
//! A converted skin is a few files relative to the skin's root: one `.glb` (the race's skeleton and the fitted meshes), its PNG
//! textures (under `cache/`), a couple of `.json` (the player blob, the fit report) and an `.toml` (the index snippet).
//! Nothing else: no script, no shader, no archive, no executable, no reference to anything outside the skin. Every file is
//! analysed here with a bounded reader written for the purpose (no decoder is run, no image is decoded): a glTF container whose
//! two chunks cover the file exactly, accessors and views inside the buffer, no external URI; a PNG that is a valid chunk
//! sequence ending at `IEND` with its dimensions bounded BEFORE anything could allocate for them; JSON and TOML that parse
//! strictly with a bounded depth and bounded values.
//!
//! The decision to SHARE a converted skin at all is the author's licence, not a technical one: the manifest of the skin
//! (`<Name>_blob.json`, top-level key [`SHARING_KEY`]) must say `true`, absent or anything else is "keep it local"
//! ([`may_share`]).
//!
//! No clock, no thread, no file, no network (builds for wasm32).

use crate::guard::{hostile_magic, Reason, Verdict, Violation};
use crate::hash::Hash;
use crate::manifest::Manifest;
use serde_json::Value;
use std::collections::BTreeSet;

/// Top-level key of `<Name>_blob.json` holding the author's permission to share the skin with other players.
/// Boolean; ABSENT OR NOT `true` MEANS NO (the default of a converted skin is local only).
pub const SHARING_KEY: &str = "SharingAllowed";

/// Files of one skin.
pub const MAX_FILES: usize = 64;
/// All the files of one skin together (the typical skin is 8 to 9 MiB).
pub const MAX_TOTAL: u64 = 64 << 20;
/// Widest and tallest a texture may be, and the most pixels (4096 x 4096).
pub const MAX_SIDE: u32 = 8192;
pub const MAX_PIXELS: u64 = 4096 * 4096;
/// Uncompressed size of a texture, the figure the renderer would allocate: a full 4096 x 4096 RGBA8 image and its filter bytes.
pub const MAX_RAW_IMAGE: u64 = MAX_PIXELS * 4 + 2 * MAX_SIDE as u64;
/// Nesting of arrays and objects in JSON / TOML.
pub const MAX_DEPTH: usize = 24;
/// Values (every node) in one JSON / TOML document, and the longest string.
const MAX_NODES: usize = 200_000;
const MAX_STRING: usize = 4096;
const MAX_ARRAY: usize = 100_000;
/// zlib cannot do better than about 1032:1; a texture whose image data is far smaller than its pixels need is a lie about its size.
const ZLIB_BEST_RATIO: u64 = 1032;

/// What a converted skin may contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SkinKind {
    Glb,
    Png,
    Json,
    Toml,
}

impl SkinKind {
    pub const ALL: [SkinKind; 4] = [SkinKind::Glb, SkinKind::Png, SkinKind::Json, SkinKind::Toml];

    pub fn ext(self) -> &'static str {
        match self {
            SkinKind::Glb => "glb",
            SkinKind::Png => "png",
            SkinKind::Json => "json",
            SkinKind::Toml => "toml",
        }
    }

    /// By extension, lowercase only.
    pub fn of_path(path: &str) -> Option<SkinKind> {
        let ext = path.rsplit_once('.')?.1;
        SkinKind::ALL.into_iter().find(|k| k.ext() == ext)
    }

    /// Largest file of the kind (measured: glb 4.6 MiB, textures well under 1 MiB each, json a few tens of KiB).
    pub fn max_size(self) -> u32 {
        match self {
            SkinKind::Glb | SkinKind::Png => 8 << 20,
            SkinKind::Json => 1 << 20,
            SkinKind::Toml => 64 << 10,
        }
    }

    /// The start of the file, checked before anything else is read. `head` = the first bytes (at least 8 when the file has them).
    pub fn magic_ok(self, head: &[u8]) -> bool {
        match self {
            SkinKind::Glb => head.starts_with(b"glTF") && head.len() >= 8 && head[4..8] == 2u32.to_le_bytes(),
            SkinKind::Png => head.starts_with(&PNG_SIG),
            SkinKind::Json => head.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'),
            SkinKind::Toml => true, // no magic: the strict parse is the check
        }
    }
}

/// A path relative to the root of the skin, normalised: ASCII letters, digits, `_ - .` and `/`; no leading slash, no empty or dot
/// segment, no `..`, no backslash, no drive or scheme; at most 8 levels and 160 bytes. A supported extension.
pub fn valid_skin_path(path: &str) -> bool {
    path.len() <= 160
        && !path.is_empty()
        && path.split('/').count() <= 8
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with('.'))
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
        && SkinKind::of_path(path).is_some()
}

fn v(reason: Reason, detail: impl Into<String>) -> Violation {
    Violation { reason, detail: detail.into() }
}
fn parse_failed(path: &str, why: impl std::fmt::Display) -> Violation {
    v(Reason::ParseFailed, format!("{path}: {why}"))
}

/// The files the manifest names: what a glTF or an index may refer to.
#[derive(Clone, Debug, Default)]
pub struct SkinContext {
    files: BTreeSet<String>,
}

impl SkinContext {
    pub fn new<'a>(paths: impl IntoIterator<Item = &'a str>) -> SkinContext {
        SkinContext { files: paths.into_iter().map(str::to_string).collect() }
    }
    pub fn from_manifest(m: &Manifest) -> SkinContext {
        SkinContext::new(m.files.iter().map(|f| f.path.as_str()))
    }
    fn has(&self, path: &str) -> bool {
        self.files.contains(path)
    }
}

// ---- manifest ------------------------------------------------------------------------------------------------------------

/// A manifest of a converted skin as a whole: skin paths and types only, ONE glb, bounded counts and sizes, no path twice
/// (also not differing by case: a Windows disk would merge them).
pub fn check_skin_manifest(m: &Manifest) -> Verdict {
    if m.files.is_empty() || m.files.len() > MAX_FILES {
        return Verdict::Violation(v(Reason::TooBigAnnounced, format!("{} files (1 to {MAX_FILES})", m.files.len())));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    let mut glbs = 0;
    for f in &m.files {
        if !valid_skin_path(&f.path) {
            let r = if SkinKind::of_path(&f.path).is_none() && !f.path.contains("..") && !f.path.starts_with('/') { Reason::BadExtension } else { Reason::BadPath };
            return Verdict::Violation(v(r, f.path.clone()));
        }
        let kind = SkinKind::of_path(&f.path).expect("valid path has a kind");
        if f.size == 0 || f.size > kind.max_size() {
            return Verdict::Violation(v(Reason::TooBigAnnounced, format!("{}: announced {}", f.path, f.size)));
        }
        if !seen.insert(f.path.to_ascii_lowercase()) {
            return Verdict::Violation(v(Reason::BadPath, format!("{}: twice", f.path)));
        }
        total += f.size as u64;
        glbs += usize::from(kind == SkinKind::Glb);
    }
    if total > MAX_TOTAL {
        return Verdict::Violation(v(Reason::TooBigAnnounced, format!("skin of {total} bytes (limit {MAX_TOTAL})")));
    }
    if glbs != 1 {
        return Verdict::Violation(v(Reason::NotCharacterPath, format!("{glbs} models in the skin (exactly one)")));
    }
    Verdict::Ok
}

/// May this skin be offered to other players? Only when the author says so in the skin's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sharing {
    Allowed,
    /// stays on this machine, the others see the default character
    LocalOnly(&'static str),
}

/// The permission to share, read from the skin's manifest (`<Name>_blob.json`). `read` gives the bytes of a file of the skin by path.
/// No blob, an unreadable one, a missing key or any value but `true`: local only.
pub fn may_share(m: &Manifest, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Sharing {
    let mut blobs = m.files.iter().filter(|f| f.path.ends_with("_blob.json"));
    let (Some(blob), None) = (blobs.next(), blobs.next()) else { return Sharing::LocalOnly("no manifest of the skin (exactly one _blob.json)") };
    let Some(bytes) = read(&blob.path) else { return Sharing::LocalOnly("manifest of the skin not readable") };
    match sharing_flag(&bytes) {
        Some(true) => Sharing::Allowed,
        Some(false) => Sharing::LocalOnly("the author does not allow sharing"),
        None => Sharing::LocalOnly("the skin does not say it may be shared"),
    }
}

/// `Some(value)` of the key [`SHARING_KEY`] when the JSON is an object holding a boolean there; `None` otherwise.
pub fn sharing_flag(blob_json: &[u8]) -> Option<bool> {
    if blob_json.len() > SkinKind::Json.max_size() as usize || !depth_ok(blob_json, MAX_DEPTH) {
        return None;
    }
    serde_json::from_slice::<Value>(blob_json).ok()?.get(SHARING_KEY)?.as_bool()
}

// ---- one file ------------------------------------------------------------------------------------------------------------

/// Checks one received file of a converted skin against its announcement, its type and the files of the skin.
/// Same order as `guard::check_file`: path, extension, announced size, stream longer / shorter than announced, executable or
/// container magic, hash, magic of the format, then the full bounded analysis.
pub fn check_skin_file(path: &str, size: u32, hash: &Hash, bytes: &[u8], ctx: &SkinContext) -> Verdict {
    use Verdict::{Ok as Fine, Violation as Bad};
    if !valid_skin_path(path) {
        return Bad(v(if SkinKind::of_path(path).is_none() && !path.contains("..") && !path.starts_with('/') { Reason::BadExtension } else { Reason::BadPath }, path));
    }
    let Some(kind) = SkinKind::of_path(path) else { return Bad(v(Reason::BadExtension, path)) };
    if size > kind.max_size() {
        return Bad(v(Reason::TooBigAnnounced, format!("{path}: announced {size}")));
    }
    if bytes.len() as u64 > size as u64 {
        return Bad(v(Reason::LargerThanAnnounced, format!("{path}: {} bytes for {size} announced", bytes.len())));
    }
    if (bytes.len() as u64) < size as u64 {
        return Verdict::Transport;
    }
    if let Some(r) = hostile_magic(bytes) {
        return Bad(v(r, path));
    }
    if Hash::of(bytes) != *hash {
        return Bad(v(Reason::HashMismatch, path));
    }
    if !kind.magic_ok(&bytes[..bytes.len().min(8)]) {
        return Bad(v(Reason::BadMagic, path));
    }
    let r = match kind {
        SkinKind::Glb => check_glb(path, bytes, ctx),
        SkinKind::Png => check_png(path, bytes),
        SkinKind::Json => check_json(path, bytes),
        SkinKind::Toml => check_toml(path, bytes),
    };
    match r {
        Ok(()) => Fine,
        Err(e) => Bad(e),
    }
}

/// An executable or a container hiding after the logical end of a file is named; either way the surplus is refused.
fn trailing(path: &str, extra: &[u8]) -> Violation {
    let hidden = (0..extra.len()).any(|o| hostile_magic(&extra[o..]).is_some());
    v(if hidden { Reason::TrailingExecutable } else { Reason::TrailingData }, format!("{path}: {} extra bytes", extra.len()))
}

// ---- JSON / TOML helpers ---------------------------------------------------------------------------------------------------

/// Nesting depth of a JSON text, counted before any parser runs (a parser's own recursion is not what bounds this).
fn depth_ok(b: &[u8], max: usize) -> bool {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for &c in b {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > max {
                        return false;
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    true
}

/// The same for TOML (strings, literal strings and comments skipped). An unbalanced multi-line string can only make it refuse.
fn toml_depth_ok(b: &[u8], max: usize) -> bool {
    let (mut depth, mut quote, mut esc, mut comment) = (0usize, 0u8, false, false);
    for &c in b {
        if comment {
            comment = c != b'\n';
        } else if quote != 0 {
            if esc {
                esc = false;
            } else if c == b'\\' && quote == b'"' {
                esc = true;
            } else if c == quote {
                quote = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'#' => comment = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > max {
                        return false;
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    true
}

/// Schemes that load, run or reach something. Written WITHOUT `//` they still count (`data:`, `javascript:`), when the string has no space
/// (a sentence such as "file: not found" is text, not a reference).
const SCHEMES: [&str; 14] = ["http:", "https:", "ftp:", "file:", "data:", "javascript:", "vbscript:", "blob:", "about:", "mailto:", "ws:", "wss:", "smb:", "res:"];

/// Does a string look like a reference to something outside the skin: `scheme://`, `//host`, or one of the schemes above?
fn looks_external(s: &str) -> bool {
    let t = s.trim_start();
    let lower = t.to_ascii_lowercase();
    lower.contains("://") || t.starts_with("//") || (!t.contains(char::is_whitespace) && SCHEMES.iter().any(|p| lower.starts_with(p)))
}

/// Is the key one that designates a script, a shader or a program?
fn scripting_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["script", "shader", "exec", "command"].iter().any(|w| k.contains(w))
}

struct Scan<'a> {
    nodes: usize,
    ctx: Option<&'a SkinContext>,
}

/// Walks a document: every key and value bounded, no scripting key, no external reference. In a glTF (`ctx` given) the texture paths
/// of the generic material (`*_PngCachePath`, relative to `cache/`) must name a PNG of the skin.
fn scan(val: &Value, key: &str, depth: usize, st: &mut Scan, path: &str) -> Result<(), Violation> {
    st.nodes += 1;
    if st.nodes > MAX_NODES || depth > MAX_DEPTH {
        return Err(parse_failed(path, "document too large or too deep"));
    }
    match val {
        Value::Object(m) => {
            for (k, x) in m {
                if k.len() > 256 {
                    return Err(parse_failed(path, "key too long"));
                }
                if scripting_key(k) {
                    // the one shader field the generic material carries: its value must be the engine's own generic material
                    if k == "ShaderPackage" && x.as_str() == Some("xivsim_generic") {
                        continue;
                    }
                    return Err(v(Reason::Executable, format!("{path}: field {k:?} designates a script or a shader")));
                }
                scan(x, k, depth + 1, st, path)?;
            }
        }
        Value::Array(a) => {
            if a.len() > MAX_ARRAY {
                return Err(parse_failed(path, format!("array of {} elements", a.len())));
            }
            for x in a {
                scan(x, key, depth + 1, st, path)?;
            }
        }
        Value::String(s) => {
            if s.len() > MAX_STRING {
                return Err(parse_failed(path, format!("string of {} bytes under {key:?}", s.len())));
            }
            if let (Some(ctx), true) = (st.ctx, key.ends_with("_PngCachePath")) {
                // relative to `cache/` at the root of the skin
                let full = format!("cache/{s}");
                if !valid_skin_path(&full) || !full.ends_with(".png") || !ctx.has(&full) {
                    return Err(v(Reason::Unreferenced, format!("{path}: texture {s:?} is not a PNG of the skin")));
                }
            } else if looks_external(s) {
                return Err(v(Reason::Unreferenced, format!("{path}: {key:?} refers outside the skin")));
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_json_doc(path: &str, b: &[u8], max: usize) -> Result<Value, Violation> {
    if b.len() > max {
        return Err(parse_failed(path, "text too long"));
    }
    if !depth_ok(b, MAX_DEPTH) {
        return Err(parse_failed(path, format!("nesting deeper than {MAX_DEPTH}")));
    }
    serde_json::from_slice(b).map_err(|e| parse_failed(path, e))
}

// ---- glb -----------------------------------------------------------------------------------------------------------------

const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;
pub(crate) const GLB_JSON_MAX: usize = 1 << 20;
/// glTF extensions that change nothing the engine could be made to fetch or run. None is REQUIRED.
const KNOWN_EXTENSIONS: [&str; 3] = ["KHR_materials_emissive_strength", "KHR_materials_unlit", "KHR_texture_transform"];
const LIMIT_ITEMS: usize = 4096;

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn items<'a>(doc: &'a Value, key: &str, max: usize, path: &str) -> Result<&'a [Value], Violation> {
    match doc.get(key) {
        None => Ok(&[]),
        Some(Value::Array(a)) if a.len() <= max => Ok(a),
        Some(_) => Err(parse_failed(path, format!("{key}: not an array, or more than {max}"))),
    }
}

fn index(x: &Value, below: usize, what: &str, path: &str) -> Result<usize, Violation> {
    match x.as_u64() {
        Some(i) if (i as usize) < below && i < u32::MAX as u64 => Ok(i as usize),
        _ => Err(parse_failed(path, format!("{what}: index out of range"))),
    }
}

fn uint(x: Option<&Value>, default: Option<u64>, what: &str, path: &str) -> Result<u64, Violation> {
    match (x, default) {
        (Some(v), _) => v.as_u64().ok_or_else(|| parse_failed(path, format!("{what}: not an unsigned integer"))),
        (None, Some(d)) => Ok(d),
        (None, None) => Err(parse_failed(path, format!("{what}: missing"))),
    }
}

/// Directory of a path of the skin ("" at the root).
fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

pub fn check_glb(path: &str, b: &[u8], ctx: &SkinContext) -> Result<(), Violation> {
    let total = b.len() as u64;
    if b.len() < 20 {
        return Err(parse_failed(path, "shorter than a header and a chunk"));
    }
    // container: header, then a JSON chunk, then at most one BIN chunk, and the lengths cover the file EXACTLY
    if le32(b, 4) != Some(2) {
        return Err(v(Reason::BadMagic, format!("{path}: not glTF version 2")));
    }
    let declared = le32(b, 8).unwrap_or(0) as u64;
    if declared != total {
        return Err(parse_failed(path, format!("header says {declared} bytes, the file has {total}")));
    }
    let jlen = le32(b, 12).unwrap_or(0) as u64;
    if le32(b, 16) != Some(CHUNK_JSON) || jlen % 4 != 0 || jlen as usize > GLB_JSON_MAX {
        return Err(parse_failed(path, "first chunk is not a JSON chunk of a sane length"));
    }
    let jend = 20 + jlen;
    if jend > total {
        return Err(parse_failed(path, format!("JSON chunk of {jlen} bytes runs past the end of the file")));
    }
    let json_bytes = &b[20..jend as usize];
    let mut bin: Option<(usize, usize)> = None; // (start, length) of the BIN data
    let mut end = jend;
    if jend < total {
        if total - jend < 8 {
            return Err(trailing(path, &b[jend as usize..]));
        }
        let blen = le32(b, jend as usize).unwrap_or(0) as u64;
        let btype = le32(b, jend as usize + 4);
        if btype != Some(CHUNK_BIN) {
            return Err(trailing(path, &b[jend as usize..]));
        }
        if blen % 4 != 0 {
            return Err(parse_failed(path, "BIN chunk length is not a multiple of 4"));
        }
        let bstart = jend + 8;
        if bstart + blen > total {
            return Err(parse_failed(path, format!("BIN chunk of {blen} bytes runs past the end of the file ({total})")));
        }
        bin = Some((bstart as usize, blen as usize));
        end = bstart + blen;
    }
    if end < total {
        return Err(trailing(path, &b[end as usize..]));
    }

    let doc = parse_json_doc(path, json_bytes, GLB_JSON_MAX)?;
    if !doc.is_object() {
        return Err(parse_failed(path, "the JSON chunk is not an object"));
    }
    scan(&doc, "", 0, &mut Scan { nodes: 0, ctx: Some(ctx) }, path)?;
    if doc.pointer("/asset/version").and_then(Value::as_str) != Some("2.0") {
        return Err(parse_failed(path, "asset.version is not 2.0"));
    }
    // extensions: none required, only harmless ones used
    if doc.get("extensionsRequired").is_some_and(|x| x.as_array().is_none_or(|a| !a.is_empty())) {
        return Err(parse_failed(path, "extensionsRequired: the skin may not require an extension"));
    }
    for e in items(&doc, "extensionsUsed", 64, path)? {
        if !e.as_str().is_some_and(|s| KNOWN_EXTENSIONS.contains(&s)) {
            return Err(parse_failed(path, format!("extension {e} is not known")));
        }
    }
    if doc.get("animations").is_some() || doc.get("cameras").is_some() {
        return Err(parse_failed(path, "animations and cameras are not part of a skin"));
    }

    // the one buffer: embedded (no uri), covered by the BIN chunk
    let buffers = items(&doc, "buffers", 1, path)?;
    let mut buf_len = 0u64;
    if let Some(buf) = buffers.first() {
        if buf.get("uri").is_some() {
            return Err(v(Reason::Unreferenced, format!("{path}: the buffer is loaded from a uri")));
        }
        buf_len = uint(buf.get("byteLength"), None, "buffer.byteLength", path)?;
        match bin {
            Some((_, blen)) if buf_len <= blen as u64 && blen as u64 - buf_len < 4 => {}
            Some((_, blen)) => return Err(parse_failed(path, format!("buffer of {buf_len} bytes in a BIN chunk of {blen}"))),
            None => return Err(parse_failed(path, "a buffer but no BIN chunk")),
        }
    } else if bin.is_some_and(|(_, l)| l > 0) {
        return Err(parse_failed(path, "a BIN chunk that no buffer describes"));
    }

    // views inside the buffer
    let views = items(&doc, "bufferViews", LIMIT_ITEMS, path)?;
    let mut view_info: Vec<(u64, Option<u64>)> = Vec::new(); // (byteLength, byteStride)
    for (i, w) in views.iter().enumerate() {
        if uint(w.get("buffer"), None, "view.buffer", path)? != 0 || buffers.is_empty() {
            return Err(parse_failed(path, format!("bufferViews[{i}]: not in the buffer")));
        }
        let off = uint(w.get("byteOffset"), Some(0), "view.byteOffset", path)?;
        let len = uint(w.get("byteLength"), None, "view.byteLength", path)?;
        if len == 0 || off.checked_add(len).is_none_or(|e| e > buf_len) {
            return Err(parse_failed(path, format!("bufferViews[{i}]: {off}+{len} past the {buf_len} bytes of the buffer")));
        }
        let stride = match w.get("byteStride") {
            None => None,
            Some(s) => {
                let s = s.as_u64().filter(|s| (4..=252).contains(s) && s % 4 == 0).ok_or_else(|| parse_failed(path, format!("bufferViews[{i}]: bad byteStride")))?;
                Some(s)
            }
        };
        view_info.push((len, stride));
    }

    // accessors inside their view
    let accessors = items(&doc, "accessors", LIMIT_ITEMS, path)?;
    for (i, a) in accessors.iter().enumerate() {
        if a.get("sparse").is_some() {
            return Err(parse_failed(path, format!("accessors[{i}]: sparse accessors are not accepted")));
        }
        let comp = match uint(a.get("componentType"), None, "accessor.componentType", path)? {
            5120 | 5121 => 1u64,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            c => return Err(parse_failed(path, format!("accessors[{i}]: component type {c}"))),
        };
        let n = match a.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1u64,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") | Some("MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            _ => return Err(parse_failed(path, format!("accessors[{i}]: unknown type"))),
        };
        let count = uint(a.get("count"), None, "accessor.count", path)?;
        if count == 0 || count > 10_000_000 {
            return Err(parse_failed(path, format!("accessors[{i}]: count {count}")));
        }
        if let Some(bv) = a.get("bufferView") {
            let vi = index(bv, view_info.len(), "accessor.bufferView", path)?;
            let (vlen, stride) = view_info[vi];
            let elem = comp * n;
            let stride = stride.unwrap_or(elem);
            let off = uint(a.get("byteOffset"), Some(0), "accessor.byteOffset", path)?;
            let last = (count - 1).checked_mul(stride).and_then(|x| x.checked_add(off)).and_then(|x| x.checked_add(elem));
            if stride < elem || last.is_none_or(|l| l > vlen) {
                return Err(parse_failed(path, format!("accessors[{i}]: {count} elements do not fit their view of {vlen} bytes")));
            }
        }
    }

    // images: only PNG files of the skin, named relatively; nothing embedded, nothing fetched
    let images = items(&doc, "images", 64, path)?;
    for (i, im) in images.iter().enumerate() {
        let Some(uri) = im.get("uri").and_then(Value::as_str) else {
            return Err(parse_failed(path, format!("images[{i}]: an embedded image (only files of the skin are accepted)")));
        };
        let dir = dir_of(path);
        let full = if dir.is_empty() { uri.to_string() } else { format!("{dir}/{uri}") };
        if looks_external(uri) || !valid_skin_path(&full) || !full.ends_with(".png") || !ctx.has(&full) {
            return Err(v(Reason::Unreferenced, format!("{path}: images[{i}] {uri:?} is not a PNG of the skin")));
        }
    }
    items(&doc, "samplers", LIMIT_ITEMS, path)?;
    let textures = items(&doc, "textures", LIMIT_ITEMS, path)?;
    for t in textures {
        if let Some(s) = t.get("source") {
            index(s, images.len(), "texture.source", path)?;
        }
    }

    // materials, meshes
    let materials = items(&doc, "materials", 256, path)?.len();
    let meshes = items(&doc, "meshes", 256, path)?;
    for (mi, m) in meshes.iter().enumerate() {
        let prims = items(m, "primitives", 64, path)?;
        for p in prims {
            let Some(attrs) = p.get("attributes").and_then(Value::as_object) else {
                return Err(parse_failed(path, format!("meshes[{mi}]: a primitive without attributes")));
            };
            for x in attrs.values() {
                index(x, accessors.len(), "primitive attribute", path)?;
            }
            if let Some(x) = p.get("indices") {
                index(x, accessors.len(), "primitive.indices", path)?;
            }
            if let Some(x) = p.get("material") {
                index(x, materials, "primitive.material", path)?;
            }
            if let Some(mode) = p.get("mode") {
                if mode.as_u64().is_none_or(|m| m > 6) {
                    return Err(parse_failed(path, format!("meshes[{mi}]: bad mode")));
                }
            }
            for t in items(p, "targets", 64, path)? {
                for x in t.as_object().ok_or_else(|| parse_failed(path, "morph target"))?.values() {
                    index(x, accessors.len(), "morph target", path)?;
                }
            }
        }
    }

    // nodes: references in range, a tree (one parent at most, no cycle), skins and scenes
    let nodes = items(&doc, "nodes", LIMIT_ITEMS, path)?;
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    let skins = items(&doc, "skins", 16, path)?;
    for (ni, n) in nodes.iter().enumerate() {
        for c in items(n, "children", LIMIT_ITEMS, path)? {
            let ci = index(c, nodes.len(), "node.children", path)?;
            if ci == ni || parent[ci].replace(ni).is_some() {
                return Err(parse_failed(path, format!("nodes[{ci}]: two parents or its own parent")));
            }
        }
        if let Some(x) = n.get("mesh") {
            index(x, meshes.len(), "node.mesh", path)?;
        }
        if let Some(x) = n.get("skin") {
            index(x, skins.len(), "node.skin", path)?;
        }
    }
    for start in 0..nodes.len() {
        let (mut at, mut steps) = (start, 0);
        while let Some(p) = parent[at] {
            at = p;
            steps += 1;
            if steps > nodes.len() {
                return Err(parse_failed(path, "the nodes form a cycle"));
            }
        }
    }
    for (si, s) in skins.iter().enumerate() {
        let joints = items(s, "joints", 1024, path)?;
        if joints.is_empty() {
            return Err(parse_failed(path, format!("skins[{si}]: no joints")));
        }
        for j in joints {
            index(j, nodes.len(), "skin.joints", path)?;
        }
        if let Some(x) = s.get("inverseBindMatrices") {
            index(x, accessors.len(), "skin.inverseBindMatrices", path)?;
        }
        if let Some(x) = s.get("skeleton") {
            index(x, nodes.len(), "skin.skeleton", path)?;
        }
    }
    let scenes = items(&doc, "scenes", 16, path)?;
    for s in scenes {
        for x in items(s, "nodes", LIMIT_ITEMS, path)? {
            index(x, nodes.len(), "scene.nodes", path)?;
        }
    }
    if let Some(x) = doc.get("scene") {
        index(x, scenes.len(), "scene", path)?;
    }
    Ok(())
}

// ---- png -----------------------------------------------------------------------------------------------------------------

const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}
static CRC: [u32; 256] = crc_table();

/// CRC-32 of the PNG chunks (type and data).
pub fn png_crc(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for p in parts {
        for &b in *p {
            c = CRC[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
        }
    }
    !c
}

/// Chunks a texture may carry besides the three that make the image: small, fixed-format ones. Text, profiles and EXIF (free-form payloads) are refused.
const PNG_ANCILLARY: [&[u8; 4]; 8] = [b"gAMA", b"cHRM", b"sRGB", b"sBIT", b"pHYs", b"tRNS", b"bKGD", b"tIME"];

pub fn check_png(path: &str, b: &[u8]) -> Result<(), Violation> {
    let total = b.len();
    if total < 8 + 25 + 12 || b[..8] != PNG_SIG {
        return Err(parse_failed(path, "not a PNG"));
    }
    let mut pos = 8usize;
    let (mut width, mut height, mut color, mut depth) = (0u32, 0u32, 0u8, 0u8);
    let (mut seen_ihdr, mut seen_plte, mut idat_total, mut idat_open, mut idat_done) = (false, false, 0u64, false, false);
    loop {
        if total - pos < 12 {
            return Err(parse_failed(path, "the chunks end before IEND"));
        }
        let len = u32::from_be_bytes(b[pos..pos + 4].try_into().unwrap()) as u64;
        let ty: [u8; 4] = b[pos + 4..pos + 8].try_into().unwrap();
        if len > 0x7FFF_FFFF || pos as u64 + 12 + len > total as u64 {
            return Err(parse_failed(path, format!("chunk {:?} of {len} bytes runs past the end of the file", String::from_utf8_lossy(&ty))));
        }
        if !ty.iter().all(u8::is_ascii_alphabetic) || ty[2].is_ascii_lowercase() {
            return Err(parse_failed(path, "bad chunk type"));
        }
        let data = &b[pos + 8..pos + 8 + len as usize];
        let crc = u32::from_be_bytes(b[pos + 8 + len as usize..pos + 12 + len as usize].try_into().unwrap());
        if png_crc(&[&ty, data]) != crc {
            return Err(parse_failed(path, format!("chunk {:?}: wrong CRC", String::from_utf8_lossy(&ty))));
        }
        if !seen_ihdr && &ty != b"IHDR" {
            return Err(parse_failed(path, "the first chunk is not IHDR"));
        }
        if idat_open && &ty != b"IDAT" {
            idat_open = false;
            idat_done = true;
        }
        match &ty {
            b"IHDR" => {
                if seen_ihdr || len != 13 {
                    return Err(parse_failed(path, "bad IHDR"));
                }
                seen_ihdr = true;
                width = u32::from_be_bytes(data[0..4].try_into().unwrap());
                height = u32::from_be_bytes(data[4..8].try_into().unwrap());
                (depth, color) = (data[8], data[9]);
                // the dimensions are bounded HERE, from the header alone: no allocation, no decoding has happened or will happen before this
                if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > MAX_PIXELS {
                    return Err(v(Reason::Bomb, format!("{path}: image of {width}x{height} pixels (limit {MAX_PIXELS} pixels, {MAX_SIDE} a side)")));
                }
                let ok = match color {
                    0 => [1, 2, 4, 8, 16].contains(&depth),
                    2 | 4 | 6 => [8, 16].contains(&depth),
                    3 => [1, 2, 4, 8].contains(&depth),
                    _ => false,
                };
                if !ok || data[10] != 0 || data[11] != 0 || data[12] > 1 {
                    return Err(parse_failed(path, "bad colour type, depth, compression, filter or interlace"));
                }
            }
            b"PLTE" => {
                if seen_plte || idat_open || idat_done || len == 0 || len % 3 != 0 || len > 768 || color == 0 || color == 4 {
                    return Err(parse_failed(path, "bad PLTE"));
                }
                seen_plte = true;
            }
            b"IDAT" => {
                if idat_done {
                    return Err(parse_failed(path, "IDAT chunks are not contiguous"));
                }
                idat_open = true;
                idat_total += len;
            }
            b"IEND" => {
                if len != 0 || idat_total == 0 || (color == 3 && !seen_plte) {
                    return Err(parse_failed(path, "bad IEND, no image data, or a palette image without a palette"));
                }
                pos += 12;
                if pos < total {
                    return Err(trailing(path, &b[pos..]));
                }
                break;
            }
            t if t[0].is_ascii_uppercase() => return Err(parse_failed(path, format!("critical chunk {:?} is unknown", String::from_utf8_lossy(t)))),
            t if PNG_ANCILLARY.contains(&t) && len <= 1024 => {}
            t => return Err(parse_failed(path, format!("chunk {:?} is not accepted in a texture", String::from_utf8_lossy(t)))),
        }
        pos += 12 + len as usize;
    }
    // what the image would take once decoded, against what the compressed data can possibly hold
    let channels = [1u64, 0, 3, 1, 2, 0, 4][color as usize];
    let row = (width as u64 * channels * depth as u64).div_ceil(8) + 1;
    let raw = row * height as u64;
    if raw > MAX_RAW_IMAGE || raw > idat_total.saturating_mul(ZLIB_BEST_RATIO) + 1024 {
        return Err(v(Reason::Bomb, format!("{path}: {raw} bytes decoded from {idat_total} bytes of image data")));
    }
    Ok(())
}

// ---- json ----------------------------------------------------------------------------------------------------------------

pub fn check_json(path: &str, b: &[u8]) -> Result<(), Violation> {
    let doc = parse_json_doc(path, b, SkinKind::Json.max_size() as usize)?;
    if !doc.is_object() {
        return Err(parse_failed(path, "the top level is not an object"));
    }
    scan(&doc, "", 0, &mut Scan { nodes: 0, ctx: None }, path)?;
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.ends_with("_blob.json") {
        // the skin's manifest (the player blob): the fields of the engine, the author's permission, unknown fields tolerated but bounded above
        match doc.get("GenderRace").and_then(Value::as_u64) {
            Some(g) if g <= 10_000 => {}
            _ => return Err(parse_failed(path, "GenderRace: missing or out of range")),
        }
        if !doc.get("Skeleton").is_some_and(Value::is_object) {
            return Err(parse_failed(path, "Skeleton: missing"));
        }
        for k in ["Models", "Attaches"] {
            if let Some(x) = doc.get(k) {
                if x.as_array().is_none_or(|a| a.len() > 256) {
                    return Err(parse_failed(path, format!("{k}: not an array of at most 256")));
                }
            }
        }
        if doc.get("SkinFit").is_some_and(|x| !x.is_object()) {
            return Err(parse_failed(path, "SkinFit: not an object"));
        }
        if doc.get(SHARING_KEY).is_some_and(|x| !x.is_boolean()) {
            return Err(parse_failed(path, format!("{SHARING_KEY}: not a boolean")));
        }
        for k in ["License", "Author"] {
            if doc.get(k).is_some_and(|x| x.as_str().is_none_or(|s| s.len() > 256)) {
                return Err(parse_failed(path, format!("{k}: not a short string")));
            }
        }
    } else if name == "report.json" {
        if doc.get("warnings").is_some_and(|w| w.as_array().is_none_or(|a| a.len() > 1000 || a.iter().any(|s| !s.is_string()))) {
            return Err(parse_failed(path, "warnings: not a list of strings"));
        }
    }
    Ok(())
}

// ---- toml ----------------------------------------------------------------------------------------------------------------

fn scan_toml(val: &toml::Value, key: &str, depth: usize, nodes: &mut usize, path: &str) -> Result<(), Violation> {
    *nodes += 1;
    if *nodes > 5000 || depth > 12 {
        return Err(parse_failed(path, "document too large or too deep"));
    }
    match val {
        toml::Value::Table(t) => {
            for (k, x) in t {
                if k.len() > 128 {
                    return Err(parse_failed(path, "key too long"));
                }
                if scripting_key(k) {
                    return Err(v(Reason::Executable, format!("{path}: field {k:?} designates a script or a shader")));
                }
                scan_toml(x, k, depth + 1, nodes, path)?;
            }
        }
        toml::Value::Array(a) => {
            if a.len() > 256 {
                return Err(parse_failed(path, "array too long"));
            }
            for x in a {
                scan_toml(x, key, depth + 1, nodes, path)?;
            }
        }
        toml::Value::String(s) => {
            if s.len() > 512 {
                return Err(parse_failed(path, format!("string of {} bytes under {key:?}", s.len())));
            }
            if looks_external(s) {
                return Err(v(Reason::Unreferenced, format!("{path}: {key:?} refers outside the skin")));
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn check_toml(path: &str, b: &[u8]) -> Result<(), Violation> {
    let text = std::str::from_utf8(b).map_err(|_| v(Reason::BadMagic, format!("{path}: not UTF-8 text")))?;
    if !toml_depth_ok(b, MAX_DEPTH) {
        return Err(parse_failed(path, format!("nesting deeper than {MAX_DEPTH}")));
    }
    let doc: toml::Table = text.parse().map_err(|e| parse_failed(path, e))?;
    let root = toml::Value::Table(doc);
    scan_toml(&root, "", 0, &mut 0, path)?;
    if path.rsplit('/').next() == Some("index-snippet.toml") {
        // `[player."<id>"]` with the folder of the skin, the race, the gender-race
        let players = root.get("player").and_then(toml::Value::as_table).filter(|p| p.len() == 1);
        let Some((id, p)) = players.and_then(|p| p.iter().next()) else { return Err(parse_failed(path, "expected one [player.\"<id>\"] table")) };
        if id.is_empty() || id.len() > 64 || !id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-')) {
            return Err(parse_failed(path, "player id"));
        }
        let folder = p.get("folder").and_then(toml::Value::as_str).unwrap_or("");
        if folder.is_empty() || folder.starts_with('/') || folder.contains('\\') || folder.split('/').any(|s| s.is_empty() || s == "." || s == "..") || folder.len() > 160 {
            return Err(v(Reason::BadPath, format!("{path}: folder {folder:?}")));
        }
        let race = p.get("race").and_then(toml::Value::as_str).unwrap_or("");
        if !(race.len() == 5 && race.starts_with('c') && race[1..].bytes().all(|c| c.is_ascii_digit())) {
            return Err(parse_failed(path, "race is not a game race code"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{ManifestFile, MANIFEST_VERSION};
    use serde_json::json;

    // ---- builders of valid files, shaped like what skinfit writes

    fn png(w: u32, h: u32, idat: &[u8]) -> Vec<u8> {
        let mut o = PNG_SIG.to_vec();
        let mut chunk = |ty: &[u8; 4], data: &[u8]| {
            o.extend_from_slice(&(data.len() as u32).to_be_bytes());
            o.extend_from_slice(ty);
            o.extend_from_slice(data);
            o.extend_from_slice(&png_crc(&[ty, data]).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", idat);
        chunk(b"IEND", &[]);
        o
    }

    fn glb_from(doc: &Value, bin: &[u8]) -> Vec<u8> {
        let mut js = serde_json::to_vec(doc).unwrap();
        while js.len() % 4 != 0 {
            js.push(b' ');
        }
        let mut bin = bin.to_vec();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let total = 12 + 8 + js.len() + 8 + bin.len();
        let mut o = b"glTF".to_vec();
        o.extend_from_slice(&2u32.to_le_bytes());
        o.extend_from_slice(&(total as u32).to_le_bytes());
        o.extend_from_slice(&(js.len() as u32).to_le_bytes());
        o.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        o.extend_from_slice(&js);
        o.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        o.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        o.extend_from_slice(&bin);
        o
    }

    /// One mesh of one triangle (positions + indices), a generic material with its texture under `cache/`.
    fn skin_doc() -> (Value, Vec<u8>) {
        let mut bin = Vec::new();
        for f in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        for i in [0u32, 1, 2] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let doc = json!({
            "asset": {"version": "2.0", "generator": "xivsim-skinfit"},
            "scene": 0,
            "scenes": [{"nodes": [0, 1]}],
            "nodes": [{"name": "Character-x", "children": [2]}, {"name": "m", "mesh": 0, "skin": 0}, {"name": "j_kosi"}],
            "skins": [{"joints": [2], "skeleton": 2}],
            "meshes": [{"name": "m", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0, "mode": 4}]}],
            "materials": [{"name": "0_x", "extras": {"ShaderPackage": "xivsim_generic", "Material": "skinfit/X/0_x", "g_SamplerDiffuse_PngCachePath": "skinfit/X/tex00.png", "RenderBackfaces": true}}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}, {"bufferView": 1, "componentType": 5125, "count": 3, "type": "SCALAR"}],
            "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962}, {"buffer": 0, "byteOffset": 36, "byteLength": 12, "target": 34963}],
            "buffers": [{"byteLength": 48}],
        });
        (doc, bin)
    }

    /// A web address written in pieces: the code carries no address, the tests need one to refuse.
    fn web(rest: &str) -> String {
        format!("{}://{rest}", "http")
    }

    const GLB: &str = "X.glb";
    const TEX: &str = "cache/skinfit/X/tex00.png";
    fn ctx() -> SkinContext {
        SkinContext::new([GLB, TEX, "X_blob.json", "report.json", "index-snippet.toml"])
    }
    fn good_png() -> Vec<u8> {
        png(16, 16, &[1, 2, 3, 4, 5, 6, 7, 8])
    }
    fn chk(path: &str, bytes: &[u8]) -> Verdict {
        check_skin_file(path, bytes.len() as u32, &Hash::of(bytes), bytes, &ctx())
    }
    fn reason(v: Verdict) -> Reason {
        match v {
            Verdict::Violation(v) => v.reason,
            o => panic!("{o:?}"),
        }
    }
    fn glb_with(f: impl FnOnce(&mut Value)) -> Vec<u8> {
        let (mut doc, bin) = skin_doc();
        f(&mut doc);
        glb_from(&doc, &bin)
    }

    #[test]
    fn a_skin_shaped_like_skinfits_output_passes() {
        let (doc, bin) = skin_doc();
        assert_eq!(chk(GLB, &glb_from(&doc, &bin)), Verdict::Ok);
        assert_eq!(chk(TEX, &good_png()), Verdict::Ok);
        let blob = json!({"GenderRace": 801, "Skeleton": {"Transform": {}}, "Models": [], "Attaches": [], "SkinFit": {"source": "x"}});
        assert_eq!(chk("X_blob.json", blob.to_string().as_bytes()), Verdict::Ok);
        assert_eq!(chk("report.json", br#"{"matched":[],"warnings":["a"],"future_field":{"k":1}}"#), Verdict::Ok, "unknown fields are tolerated");
        let snippet = b"# comment\n[player.\"x\"]\nfolder = \"players/x\"\nrace = \"c0801\"\ngender_race = \"801\"\nsource = \"X\"\nweapon_sets = [1, 2]\n";
        assert_eq!(chk("index-snippet.toml", snippet), Verdict::Ok);
    }

    #[test]
    fn the_four_kinds_and_their_paths() {
        for (p, ok) in [("X.glb", true), ("cache/skinfit/X/tex00.png", true), ("a_blob.json", true), ("index-snippet.toml", true), ("X.mdl", false), ("X.exe", false), ("X.GLB", false), ("../X.glb", false), ("/X.glb", false), ("a//b.glb", false), ("a\\b.glb", false), ("c:/x.glb", false), (".hidden.glb", false), ("a b.png", false)] {
            assert_eq!(valid_skin_path(p), ok, "{p}");
        }
        assert!(SkinKind::Glb.magic_ok(b"glTF\x02\0\0\0") && !SkinKind::Glb.magic_ok(b"glTF\x01\0\0\0") && !SkinKind::Png.magic_ok(b"MZ\x90\0"));
        assert_eq!(reason(chk("x.mdl", b"abc")), Reason::BadExtension);
        assert_eq!(reason(chk("../x.png", b"abc")), Reason::BadPath);
    }

    #[test]
    fn refused_a_glb_that_loads_something_from_outside() {
        for (name, f) in [
            ("http image", Box::new(|d: &mut Value| d["images"] = json!([{"uri": web("host.invalid/a.png")}])) as Box<dyn FnOnce(&mut Value)>),
            ("file image", Box::new(|d| d["images"] = json!([{"uri": "file:///c:/windows/x.png"}]))),
            ("data image", Box::new(|d| d["images"] = json!([{"uri": "data:image/png;base64,AAAA"}]))),
            ("escaping image", Box::new(|d| d["images"] = json!([{"uri": "../other/tex.png"}]))),
            ("image not in the manifest", Box::new(|d| d["images"] = json!([{"uri": "cache/skinfit/X/tex99.png"}]))),
            ("buffer uri", Box::new(|d| d["buffers"][0]["uri"] = json!(web("host.invalid/b.bin")))),
            ("data buffer", Box::new(|d| d["buffers"][0]["uri"] = json!("data:application/octet-stream;base64,AAAA"))),
            ("texture path of the material outside", Box::new(|d| d["materials"][0]["extras"]["g_SamplerDiffuse_PngCachePath"] = json!("../../x.png"))),
            ("texture path not in the manifest", Box::new(|d| d["materials"][0]["extras"]["g_SamplerNormal_PngCachePath"] = json!("skinfit/X/tex77.png"))),
            ("url in a free string", Box::new(|d| d["nodes"][0]["extras"] = json!({"homepage": web("host.invalid")}))),
        ] {
            let g = glb_with(f);
            assert_eq!(reason(chk(GLB, &g)), Reason::Unreferenced, "{name}");
        }
        assert!(Reason::Unreferenced.malicious());
        // an image kept inside the buffer is refused too: only files of the skin are accepted, and the text of a warning is not a reference
        let g = glb_with(|d| d["images"] = json!([{"bufferView": 0, "mimeType": "image/png"}]));
        assert_eq!(reason(chk(GLB, &g)), Reason::ParseFailed);
        assert_eq!(chk("report.json", br#"{"warnings":["file: not found", "note: bone j_x matched by position"]}"#), Verdict::Ok);
    }

    #[test]
    fn refused_a_glb_with_a_script_a_shader_or_an_unknown_required_extension() {
        let g = glb_with(|d| d["materials"][0]["extras"]["ShaderPackage"] = json!("evil.shpk"));
        assert_eq!(reason(chk(GLB, &g)), Reason::Executable);
        let g = glb_with(|d| d["materials"][0]["extras"]["PixelShaderFile"] = json!("x"));
        assert_eq!(reason(chk(GLB, &g)), Reason::Executable);
        let g = glb_with(|d| d["nodes"][0]["extras"] = json!({"onLoadScript": "run()"}));
        assert_eq!(reason(chk(GLB, &g)), Reason::Executable);
        let g = glb_with(|d| d["extensionsRequired"] = json!(["VENDOR_magic"]));
        assert_eq!(reason(chk(GLB, &g)), Reason::ParseFailed);
        let g = glb_with(|d| d["extensionsUsed"] = json!(["VENDOR_magic"]));
        assert_eq!(reason(chk(GLB, &g)), Reason::ParseFailed);
        let g = glb_with(|d| d["extensionsUsed"] = json!(["KHR_materials_unlit"]));
        assert_eq!(chk(GLB, &g), Verdict::Ok);
    }

    #[test]
    fn refused_a_bin_chunk_longer_than_the_file_and_other_container_lies() {
        let (doc, bin) = skin_doc();
        let ok = glb_from(&doc, &bin);
        // the BIN chunk header claims 1 MiB: it runs past the end of the file, whose own header is honest
        let mut long = ok.clone();
        let bin_hdr = 12 + 8 + (u32::from_le_bytes(ok[12..16].try_into().unwrap()) as usize);
        long[bin_hdr..bin_hdr + 4].copy_from_slice(&(1u32 << 20).to_le_bytes());
        assert_eq!(reason(chk(GLB, &long)), Reason::ParseFailed);
        // the total length of the header is not the length of the file
        let mut lie = ok.clone();
        lie[8..12].copy_from_slice(&((ok.len() as u32) + 100).to_le_bytes());
        assert_eq!(reason(chk(GLB, &lie)), Reason::ParseFailed);
        // the JSON chunk claims to run past the end
        let mut j = ok.clone();
        j[12..16].copy_from_slice(&(1u32 << 24).to_le_bytes());
        assert_eq!(reason(chk(GLB, &j)), Reason::ParseFailed);
        // bytes after the last chunk (and a program hidden there)
        let mut tail = ok.clone();
        tail.extend_from_slice(&[0u8; 40]);
        tail[ok.len()..ok.len() + 4].copy_from_slice(b"junk");
        let header_total = tail.len() as u32;
        tail[8..12].copy_from_slice(&header_total.to_le_bytes());
        assert_eq!(reason(chk(GLB, &tail)), Reason::TrailingData);
        let mut hidden = tail.clone();
        hidden[ok.len() + 8..ok.len() + 10].copy_from_slice(b"MZ");
        assert_eq!(reason(chk(GLB, &hidden)), Reason::TrailingExecutable);
        // a BIN chunk shorter than the buffer it must hold
        let g = glb_with(|d| d["buffers"][0]["byteLength"] = json!(4096));
        assert_eq!(reason(chk(GLB, &g)), Reason::ParseFailed);
    }

    #[test]
    fn refused_views_and_accessors_outside_the_buffer_and_broken_graphs() {
        for (name, f) in [
            ("view past the buffer", Box::new(|d: &mut Value| d["bufferViews"][1]["byteLength"] = json!(1000)) as Box<dyn FnOnce(&mut Value)>),
            ("view offset overflow", Box::new(|d| d["bufferViews"][1]["byteOffset"] = json!(u64::MAX - 3))),
            ("accessor larger than its view", Box::new(|d| d["accessors"][0]["count"] = json!(1000))),
            ("accessor count huge", Box::new(|d| d["accessors"][0]["count"] = json!(u64::MAX))),
            ("accessor view missing", Box::new(|d| d["accessors"][0]["bufferView"] = json!(9))),
            ("sparse accessor", Box::new(|d| d["accessors"][0]["sparse"] = json!({"count": 1}))),
            ("attribute accessor missing", Box::new(|d| d["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(40))),
            ("child out of range", Box::new(|d| d["nodes"][0]["children"] = json!([99]))),
            ("two parents", Box::new(|d| d["nodes"][1]["children"] = json!([2]))),
            ("cycle", Box::new(|d| d["nodes"][2]["children"] = json!([0]))),
            ("animations", Box::new(|d| d["animations"] = json!([]))),
        ] {
            let g = glb_with(f);
            assert_eq!(reason(chk(GLB, &g)), Reason::ParseFailed, "{name}");
        }
    }

    #[test]
    fn refused_a_png_that_announces_an_image_bomb() {
        // 60000 x 60000: 14 GB decoded. Refused from the header, nothing is read further.
        let p = png(60_000, 60_000, &[1, 2, 3, 4]);
        assert_eq!(reason(chk(TEX, &p)), Reason::Bomb);
        // plausible dimensions, absurdly little data: 4096 x 4096 RGBA from 8 bytes
        let p = png(4096, 4096, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(reason(chk(TEX, &p)), Reason::Bomb);
        // a side over the limit even with few pixels
        assert_eq!(reason(chk(TEX, &png(100_000, 1, &[0; 64]))), Reason::Bomb);
        assert!(Reason::Bomb.malicious());
        // the largest honest one passes the header test: 4096 x 4096 with the data a real compressor needs
        assert_eq!(chk(TEX, &png(4096, 4096, &vec![9u8; 70_000])), Verdict::Ok);
    }

    #[test]
    fn refused_bytes_after_iend_and_a_renamed_program() {
        let mut p = good_png();
        p.extend_from_slice(&[0u8; 100]);
        assert_eq!(reason(chk(TEX, &p)), Reason::TrailingData);
        p[good_png().len() + 20..good_png().len() + 22].copy_from_slice(b"MZ");
        assert_eq!(reason(chk(TEX, &p)), Reason::TrailingExecutable);
        // the same, a handful of bytes: still refused (no tolerance for a texture)
        let mut p = good_png();
        p.push(0);
        assert_eq!(reason(chk(TEX, &p)), Reason::TrailingData);
        // a program, an archive, a script under the name of a texture
        let mut exe = b"MZ\x90\0\x03".to_vec();
        exe.resize(400, 0);
        assert_eq!(reason(chk(TEX, &exe)), Reason::Executable);
        let mut zip = b"PK\x03\x04".to_vec();
        zip.resize(400, 0);
        assert_eq!(reason(chk(TEX, &zip)), Reason::Archive);
        let mut sh = b"#!/bin/sh\n".to_vec();
        sh.resize(400, 0);
        assert_eq!(reason(chk("X.glb", &sh)), Reason::Executable);
        assert_eq!(reason(chk("a_blob.json", b"MZ\x90\0 {}")), Reason::Executable);
    }

    #[test]
    fn refused_a_damaged_or_loaded_png() {
        let mut p = good_png();
        let n = p.len();
        p[n - 20] ^= 0xFF; // inside IDAT: the CRC says so
        assert_eq!(reason(chk(TEX, &p)), Reason::ParseFailed);
        let mut cut = good_png();
        cut.truncate(cut.len() - 12); // no IEND
        assert_eq!(reason(chk(TEX, &cut)), Reason::ParseFailed);
        // a text chunk is a free-form payload: refused
        let mut o = PNG_SIG.to_vec();
        let g = good_png();
        o.extend_from_slice(&g[8..33]); // IHDR
        let text = b"Comment\0hello";
        o.extend_from_slice(&(text.len() as u32).to_be_bytes());
        o.extend_from_slice(b"tEXt");
        o.extend_from_slice(text);
        o.extend_from_slice(&png_crc(&[b"tEXt", text]).to_be_bytes());
        o.extend_from_slice(&g[33..]);
        assert_eq!(reason(chk(TEX, &o)), Reason::ParseFailed);
    }

    #[test]
    fn refused_json_too_deep_and_json_that_names_a_script() {
        let deep = format!("{{\"GenderRace\":1,\"Skeleton\":{{}},\"x\":{}1{}}}", "[".repeat(500), "]".repeat(500));
        assert_eq!(reason(chk("a_blob.json", deep.as_bytes())), Reason::ParseFailed);
        let ok_depth = format!("{{\"GenderRace\":1,\"Skeleton\":{{}},\"x\":{}1{}}}", "[".repeat(10), "]".repeat(10));
        assert_eq!(chk("a_blob.json", ok_depth.as_bytes()), Verdict::Ok);
        // an object of the wrong shape, a trailing comma, a bare scalar, a script field, a url value
        assert_eq!(reason(chk("a_blob.json", br#"{"Skeleton":{}}"#)), Reason::ParseFailed);
        assert_eq!(reason(chk("report.json", br#"{"a":1,}"#)), Reason::ParseFailed);
        assert_eq!(reason(chk("report.json", br#"{"postLoadScript":"x"}"#)), Reason::Executable);
        assert_eq!(reason(chk("report.json", format!("{{\"source\":\"{}\"}}", web("host.invalid/x")).as_bytes())), Reason::Unreferenced);
        assert_eq!(reason(chk("a_blob.json", br#"{"GenderRace":801,"Skeleton":{},"SharingAllowed":"yes"}"#)), Reason::ParseFailed);
        // a value too long
        let long = format!("{{\"k\":\"{}\"}}", "a".repeat(5000));
        assert_eq!(reason(chk("report.json", long.as_bytes())), Reason::ParseFailed);
    }

    #[test]
    fn refused_toml_that_is_not_the_expected_snippet() {
        assert_eq!(reason(chk("index-snippet.toml", b"[player.\"x\"\nfolder = ")), Reason::ParseFailed);
        assert_eq!(reason(chk("index-snippet.toml", b"[player.\"x\"]\nfolder = \"../x\"\nrace = \"c0801\"\n")), Reason::BadPath);
        assert_eq!(reason(chk("index-snippet.toml", b"[player.\"x\"]\nfolder = \"players/x\"\nrace = \"evil\"\n")), Reason::ParseFailed);
        assert_eq!(reason(chk("index-snippet.toml", b"[player.\"x\"]\nfolder = \"players/x\"\nrace = \"c0801\"\nrun_command = \"x\"\n")), Reason::Executable);
        let home = format!("[player.\"x\"]\nfolder = \"players/x\"\nrace = \"c0801\"\nhome = \"{}\"\n", web("host.invalid"));
        assert_eq!(reason(chk("index-snippet.toml", home.as_bytes())), Reason::Unreferenced);
        let deep = format!("a = {}1{}\n", "[".repeat(300), "]".repeat(300));
        assert_eq!(reason(chk("other.toml", deep.as_bytes())), Reason::ParseFailed);
        assert_eq!(reason(chk("other.toml", &[0xFF, 0xFE, 0x00])), Reason::BadMagic);
    }

    fn man(files: &[(&str, u32)]) -> Manifest {
        Manifest { version: MANIFEST_VERSION, description: String::new(), files: files.iter().map(|(p, s)| ManifestFile { path: p.to_string(), size: *s, sha256: Hash::of(p.as_bytes()) }).collect() }
    }

    #[test]
    fn a_manifest_of_a_measured_skin_passes_and_the_bad_ones_do_not() {
        // measured: 25 files (1 glb of 4.6 MiB, 21 png, 2 json, 1 toml), 8 to 9 MiB
        let mut f: Vec<(String, u32)> = vec![("X.glb".into(), 4_600_000), ("X_blob.json".into(), 400), ("report.json".into(), 30_000), ("index-snippet.toml".into(), 300)];
        for i in 0..21 {
            f.push((format!("cache/skinfit/X/tex{i:02}.png"), 200_000));
        }
        let m = man(&f.iter().map(|(p, s)| (p.as_str(), *s)).collect::<Vec<_>>());
        assert_eq!(check_skin_manifest(&m), Verdict::Ok);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 10), ("../evil.png", 10)]))), Reason::BadPath);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 10), ("a.exe", 10)]))), Reason::BadExtension);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 10), ("chara/human/x.mdl", 10)]))), Reason::BadExtension);
        assert_eq!(reason(check_skin_manifest(&man(&[("A.glb", 10), ("B.glb", 10)]))), Reason::NotCharacterPath);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 10), ("x.GLB", 10)]))), Reason::BadExtension);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 10), ("a.png", 10), ("A.png", 10)]))), Reason::BadPath);
        assert_eq!(reason(check_skin_manifest(&man(&[("X.glb", 9 << 20)]))), Reason::TooBigAnnounced);
        assert_eq!(reason(check_skin_manifest(&man(&[]))), Reason::TooBigAnnounced);
        let many: Vec<(String, u32)> = (0..70).map(|i| (format!("t{i}.png"), 10)).collect();
        assert_eq!(reason(check_skin_manifest(&man(&many.iter().map(|(p, s)| (p.as_str(), *s)).collect::<Vec<_>>()))), Reason::TooBigAnnounced);
    }

    #[test]
    fn a_cut_link_and_a_longer_stream_are_told_apart() {
        let p = good_png();
        assert_eq!(check_skin_file(TEX, p.len() as u32, &Hash::of(&p), &p[..p.len() - 5], &ctx()), Verdict::Transport);
        assert_eq!(reason(check_skin_file(TEX, p.len() as u32 - 5, &Hash::of(&p), &p, &ctx())), Reason::LargerThanAnnounced);
        assert_eq!(reason(check_skin_file(TEX, 9 << 20, &Hash::of(&p), &p, &ctx())), Reason::TooBigAnnounced);
        assert_eq!(reason(check_skin_file(TEX, p.len() as u32, &Hash::of(b"other"), &p, &ctx())), Reason::HashMismatch);
    }

    #[test]
    fn sharing_is_off_unless_the_author_says_so() {
        let allowed = br#"{"GenderRace":801,"Skeleton":{},"SharingAllowed":true}"#.to_vec();
        let denied = br#"{"GenderRace":801,"Skeleton":{},"SharingAllowed":false}"#.to_vec();
        let silent = br#"{"GenderRace":801,"Skeleton":{}}"#.to_vec();
        let m = man(&[("X.glb", 10), ("X_blob.json", 50)]);
        let with = |b: Vec<u8>| move |p: &str| (p == "X_blob.json").then(|| b.clone());
        assert_eq!(may_share(&m, &with(allowed)), Sharing::Allowed);
        assert!(matches!(may_share(&m, &with(denied)), Sharing::LocalOnly(_)));
        assert!(matches!(may_share(&m, &with(silent)), Sharing::LocalOnly(_)), "absent = no (a converted skin is local by default)");
        assert!(matches!(may_share(&m, &with(br#"{"SharingAllowed":"true"}"#.to_vec())), Sharing::LocalOnly(_)), "only a real boolean counts");
        assert!(matches!(may_share(&m, &with(b"not json".to_vec())), Sharing::LocalOnly(_)));
        assert!(matches!(may_share(&man(&[("X.glb", 10)]), &|_| None), Sharing::LocalOnly(_)), "no manifest of the skin");
        assert!(matches!(may_share(&man(&[("X.glb", 10), ("a_blob.json", 5), ("b_blob.json", 5)]), &|_| Some(b"{\"SharingAllowed\":true}".to_vec())), Sharing::LocalOnly(_)), "two manifests: ambiguous, local");
        assert_eq!(sharing_flag(b"{\"SharingAllowed\":true}"), Some(true));
        assert_eq!(sharing_flag(&format!("{{\"SharingAllowed\":true,\"x\":{}1{}}}", "[".repeat(100), "]".repeat(100)).into_bytes()), None, "too deep: not read at all");
    }
}
