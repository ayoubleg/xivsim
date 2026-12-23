//! A player character from a `.chara` file, drawn from the installed game's files (model viewer `--chara <file> --game-dir <dir>`,
//! docs/tech/chara-import.md). Native only: the game archives are read where the program runs.
//!
//! The file is read by `xivsim_xivformats::chara`, its game files are resolved by `xivsim_xivformats::chara_files` (the rules the
//! collector applies to a dressed NPC), and the result is written as the very `[npc."<oid>"]` entry a collected NPC has in
//! `game/index.toml`: the assembler (`index.rs`, `human_spec`) therefore receives the same description for both. The files are
//! read on demand from the archives (`GameDirReader`). Native builds cache eligible textures locally. Dyes and accessories travel as part fields
//! (`dye`, `dye2`) and parts of kind `accessory`; the two dye template files are named by `dye_templates`.

use std::path::Path;
use std::sync::Arc;

use bevy::tasks::BoxedFuture;
use toml::{Table, Value};
use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_render::model::load::FileReader;
use xivsim_xivformats::chara::CharaFile;
use xivsim_xivformats::chara_dat::CharaDat;
use xivsim_xivformats::chara_files::{self, HumanFiles};
use xivsim_xivformats::creator::{Creator, Field};
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::glamourer::Design;
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::{FormatError, GameSource};

use super::index::GameIndex;

/// Key of the character in the index built for it (an NPC id no sheet row uses).
pub const CHARA_OID: u32 = u32::MAX - 1;

/// The installed game's archives.
pub struct GameDir {
    /// the installed game; `None` when the files come from the pack alone
    sq: Option<SqPack>,
    /// pack layer roots, fight layer first (`<root>/game/<game path>` answers before the archives, chara-import.md section 31)
    roots: Vec<String>,
    /// every file read or found (lower-case game paths), when the collector asks for it (`collect_assembled`)
    seen: Option<std::sync::Mutex<Seen>>,
    /// files the game has that the pack does not hold: only asked about (`exists`) when the look was resolved, never read
    present: std::collections::BTreeSet<String>,
}

/// What a recording folder saw: the files whose bytes were read, and those only found to exist.
#[derive(Default)]
struct Seen {
    read: std::collections::BTreeSet<String>,
    found: std::collections::BTreeSet<String>,
}

/// Lower-case game path with forward slashes, as the archives and the pack's `game/` folders spell it.
fn norm(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase()
}

/// Which of the two folders [`GameDir::open_layered`] could not use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerError {
    Game,
    Overlay,
}

/// The simulator uses an installation-local, disposable cache. Never populate
/// it for recordings, tests, raw overlays, the CLI extractor or the web reader.
/// A read-only installation transparently keeps the original archive path.
#[cfg(not(target_arch = "wasm32"))]
fn playback_archive(sq: SqPack) -> SqPack {
    if cfg!(test) || std::env::var("XIVSIM_TEXTURE_CACHE").is_ok_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")
    }) {
        return sq;
    }
    let Some(directory) = std::env::var_os("XIVSIM_TEXTURE_CACHE_DIR")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok()?.parent().map(|d| d.join("cache"))) else {
        return sq;
    };
    sq.with_texture_cache(&directory)
}

impl GameDir {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn report_texture_cache(&self) {
        if let Some(s) = self.sq.as_ref().and_then(SqPack::texture_cache_stats) {
            bevy::log::info!(
                "XIVSIM_TEXTURE_CACHE {} hits {} misses {} bytes read {} bytes written",
                s.hits, s.misses, s.bytes_read, s.bytes_written
            );
        }
    }

    /// `given`: the install folder, its `game` folder or its `sqpack` folder.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(given: &str) -> Result<Arc<GameDir>, String> {
        let g = xivsim_extract::Game::open(Some(Path::new(given)))?;
        Ok(Arc::new(GameDir { sq: Some(playback_archive(g.sqpack)), roots: Vec::new(), seen: None, present: Default::default() }))
    }

    /// The dedicated worker exposes files relative to the selected sqpack directory.
    #[cfg(target_arch = "wasm32")]
    pub fn open(_given: &str) -> Result<Arc<GameDir>, String> {
        Ok(Self::web_archives(false))
    }

    /// Two independent index sets. A benchmark can override one file in a
    /// chunk while the rest of that same chunk still comes from the game.
    #[cfg(target_arch = "wasm32")]
    pub fn web_archives(benchmark: bool) -> Arc<GameDir> {
        let mut sq = SqPack::open(Path::new(""));
        if benchmark {
            let extra = SqPack::open(Path::new("benchmark"));
            sq = sq.with_overlay(xivsim_extract::overlay::Overlay::Archives(extra));
        }
        Arc::new(GameDir {
            sq: Some(sq),
            roots: Vec::new(),
            seen: None,
            present: Default::default(),
        })
    }

    /// The installed game alone, noting every file read or found (the collector's list). Never an overlay: neither
    /// `XIVSIM_GAME_OVERLAY` nor the `chara_8.0` pack, whose files are another game version and must not reach a pack of the current one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_recording(given: &str) -> Result<Arc<GameDir>, String> {
        let g = xivsim_extract::Game::open_plain(Some(Path::new(given)))?;
        Ok(Arc::new(GameDir { sq: Some(g.sqpack), roots: Vec::new(), seen: Some(Default::default()), present: Default::default() }))
    }

    /// The pack's `game/` folders first (`roots`: fight layer, then its base), then the installed game when `game` is given and
    /// can be opened (with its optional benchmark overlay). No game folder and a pack that lacks a file: that file is not found.
    /// `present`: game paths the pack's manifest says exist in the game without holding them (found while resolving the looks).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pack_first(roots: Vec<String>, game: Option<&str>, overlay: Option<&str>, present: std::collections::BTreeSet<String>) -> Arc<GameDir> {
        let sq = game.and_then(|g| Self::open_layered(g, overlay).or_else(|_| Self::open_layered(g, None)).ok()).and_then(|d| Arc::try_unwrap(d).ok()).and_then(|d| d.sq);
        Arc::new(GameDir { sq, roots, seen: None, present })
    }

    /// Whether an overlay (benchmark folder or `chara_8.0` pack) is laid over the archives.
    pub fn has_overlay(&self) -> bool {
        self.sq.as_ref().is_some_and(|s| s.has_overlay())
    }

    /// Whether the installed game is mounted (a pack alone: no).
    pub fn has_game(&self) -> bool {
        self.sq.is_some()
    }

    /// A file of the pack's layers, `None` when no layer has it.
    #[cfg(not(target_arch = "wasm32"))]
    fn pack_read(&self, path: &str) -> Option<Vec<u8>> {
        self.roots.iter().find_map(|r| xivsim_pack::xpk::read_file(&format!("{r}/game/{path}")).ok())
    }

    fn note(&self, path: &str, read: bool) {
        if let Some(s) = &self.seen {
            let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
            if read { &mut s.read } else { &mut s.found }.insert(path.to_string());
        }
    }

    /// The bytes of a game file: the pack's layers, then the archives.
    pub fn read_game(&self, game_path: &str) -> Result<Vec<u8>, ReadError> {
        let path = norm(game_path);
        #[cfg(not(target_arch = "wasm32"))]
        let packed = self.pack_read(&path);
        #[cfg(target_arch = "wasm32")]
        let packed = None;
        let found = match packed {
            Some(b) => Ok(b),
            None => match &self.sq {
                Some(sq) => sq.read(&path),
                None => Err(ReadError::NotFound),
            },
        };
        if found.is_ok() {
            self.note(&path, true);
        }
        found
    }

    /// Whether a game file exists in the pack's layers or the archives.
    pub fn has_game_file(&self, game_path: &str) -> bool {
        let path = norm(game_path);
        #[cfg(not(target_arch = "wasm32"))]
        let packed = self.roots.iter().any(|r| xivsim_pack::xpk::file_exists(&format!("{r}/game/{path}")));
        #[cfg(target_arch = "wasm32")]
        let packed = false;
        let there = packed || self.present.contains(&path) || self.sq.as_ref().is_some_and(|sq| sq.exists(&path));
        if there {
            self.note(&path, false);
        }
        there
    }

    /// The game files read, and those only found to exist (a recording folder; both sorted, the second without the first).
    pub fn seen(&self) -> (Vec<String>, Vec<String>) {
        let Some(s) = &self.seen else { return Default::default() };
        let s = s.lock().unwrap_or_else(|e| e.into_inner());
        (s.read.iter().cloned().collect(), s.found.difference(&s.read).cloned().collect())
    }

    /// The bytes of a file from the archives alone (what the collector copies into the pack).
    pub fn read_archive(&self, game_path: &str) -> Option<Vec<u8>> {
        self.sq.as_ref()?.read(&norm(game_path)).ok()
    }

    /// The game folder with the optional benchmark folder laid over it (docs/tech/chara-import.md section 11.1). The benchmark
    /// folder is checked here (its archives must be present); `None` or empty = no overlay.
    ///
    /// The installed game alone: no overlay, not even the one `XIVSIM_GAME_OVERLAY` names (`Game::open` reads that variable).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_plain(given: &str) -> Option<Arc<GameDir>> {
        let root = xivsim_extract::locate::game_dir(Path::new(given))?;
        Some(Arc::new(GameDir { sq: Some(playback_archive(SqPack::open(&root.join("sqpack")))), roots: Vec::new(), seen: None, present: Default::default() }))
    }

    /// The overlay is `xivsim_extract::Game::open_with_overlay` (docs/tech/chara-import.md section 20.5): its files win, the installed
    /// game answers for the rest. The path given here wins over `XIVSIM_GAME_OVERLAY`, which `Game::open` reads alone. A benchmark
    /// folder must exist and hold something (archives or raw files).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_layered(given: &str, overlay: Option<&str>) -> Result<Arc<GameDir>, LayerError> {
        let Some(o) = overlay.map(|o| o.trim().trim_matches('"')).filter(|o| !o.is_empty()) else {
            return Self::open(given).map_err(|_| LayerError::Game);
        };
        xivsim_extract::Game::open(Some(Path::new(given))).map_err(|_| LayerError::Game)?;
        let empty = std::fs::read_dir(o).map(|mut d| d.next().is_none()).unwrap_or(true);
        if empty {
            return Err(LayerError::Overlay);
        }
        let g = xivsim_extract::Game::open_with_overlay(Some(Path::new(given)), Path::new(o)).map_err(|_| LayerError::Overlay)?;
        Ok(Arc::new(GameDir { sq: Some(playback_archive(g.sqpack)), roots: Vec::new(), seen: None, present: Default::default() }))
    }
}

impl GameSource for GameDir {
    fn read(&self, game_path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.read_game(game_path).map_err(|e| match e {
            ReadError::NotFound => FormatError::NotFound(game_path.to_string()),
            e => FormatError::Io { path: game_path.to_string(), message: e.to_string() },
        })
    }
    fn exists(&self, game_path: &str) -> bool {
        self.has_game_file(game_path)
    }
}

/// Model-loader reader over the archives: `game/<game path>` as the index paths are asked for.
pub struct GameDirReader(pub Arc<GameDir>);

impl FileReader for GameDirReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let dir = self.0.clone();
        let path = path.to_string();
        Box::pin(async move {
            let Some(game) = path.strip_prefix("game/") else { return Err(format!("{path}: not a game file (only the game archives are mounted)")) };
            dir.read_game(game).map_err(|e| format!("{game}: {e}"))
        })
    }
}

/// The bytes of the game files the creator's preview already read, kept from one build of the character to the next: a change
/// of one piece (or of a colour) then reads, decompresses and decodes nothing for the files it did not touch. Shared by clones;
/// emptied when it holds more than [`FileCache::LIMIT`] bytes (the next build refills what it needs).
#[derive(Clone, Default)]
pub struct FileCache {
    files: Arc<std::sync::Mutex<(std::collections::HashMap<String, Option<Arc<Vec<u8>>>>, usize)>>,
    /// the textures the models of this cache decoded and put on the graphics card (the next build of the character takes them as they are)
    pub textures: xivsim_render::model::load::TexMemo,
    hits: Arc<std::sync::atomic::AtomicUsize>,
    misses: Arc<std::sync::atomic::AtomicUsize>,
}

impl FileCache {
    pub const LIMIT: usize = 256 << 20;

    /// (files served from the cache, files read from the archives) since the cache was made.
    pub fn counts(&self) -> (usize, usize) {
        (self.hits.load(std::sync::atomic::Ordering::Relaxed), self.misses.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// `Some(Some(bytes))` a file already read, `Some(None)` a path known to be absent, `None` not asked yet.
    fn get(&self, path: &str) -> Option<Option<Arc<Vec<u8>>>> {
        let hit = self.files.lock().unwrap_or_else(|e| e.into_inner()).0.get(path).cloned();
        let counter = if hit.is_some() { &self.hits } else { &self.misses };
        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        hit
    }

    fn put(&self, path: &str, bytes: Option<&[u8]>) {
        let n = bytes.map_or(0, <[u8]>::len);
        if n > Self::LIMIT {
            return;
        }
        let mut g = self.files.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(old)) = g.0.remove(path) {
            g.1 -= old.len();
        }
        if g.1 + n > Self::LIMIT {
            g.0.clear();
            g.1 = 0;
        }
        g.1 += n;
        g.0.insert(path.to_string(), bytes.map(|b| Arc::new(b.to_vec())));
    }
}

#[test]
fn scene_memory_counts_only_the_latest_copy_of_a_cached_file() {
    let cache = FileCache::default();
    for n in 1..16 {
        cache.put("same", Some(&vec![0; n]));
        assert_eq!(cache.files.lock().unwrap().1, n);
    }
    cache.put("same", None);
    assert_eq!(cache.files.lock().unwrap().1, 0);
}

/// The game folder seen through a [`FileCache`]: the files the resolver asks again at each change (human.cmp, skeleton, the IMC and
/// model files of the pieces that did not change, sheets) come from memory; the absence of a file is remembered too.
pub struct CachedSource<'a> {
    pub dir: &'a GameDir,
    pub cache: &'a FileCache,
}

impl GameSource for CachedSource<'_> {
    fn read(&self, game_path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        let key = norm(game_path);
        match self.cache.get(&key) {
            Some(Some(b)) => return Ok(b.as_ref().clone()),
            Some(None) => return Err(FormatError::NotFound(game_path.to_string())),
            None => {}
        }
        let r = GameSource::read(self.dir, game_path);
        match &r {
            Ok(b) => self.cache.put(&key, Some(b)),
            Err(FormatError::NotFound(_)) => self.cache.put(&key, None),
            Err(_) => {}
        }
        r
    }
    fn exists(&self, game_path: &str) -> bool {
        self.dir.has_game_file(game_path)
    }
}

/// A reader that serves the files of a [`FileCache`] and fills it with what the inner reader brings (native and web alike: it wraps any reader).
pub struct CachedReader {
    pub inner: Arc<dyn FileReader>,
    pub cache: FileCache,
}

impl FileReader for CachedReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        // (the same entries as the resolver's: the reader's paths are the game paths under `game/`)
        let key = norm(path.strip_prefix("game/").unwrap_or(path));
        if let Some(Some(b)) = self.cache.get(&key) {
            return Box::pin(async move { Ok(b.as_ref().clone()) });
        }
        let (fut, cache) = (self.inner.read(path), self.cache.clone());
        Box::pin(async move {
            let r = fut.await;
            if let Ok(b) = &r {
                cache.put(&key, Some(b));
            }
            r
        })
    }

    fn memo(&self) -> Option<&xivsim_render::model::load::TexMemo> {
        Some(&self.cache.textures)
    }
}

fn strs(v: &[String]) -> Value {
    Value::Array(v.iter().map(|s| Value::String(s.clone())).collect())
}

fn put(t: &mut Table, k: &str, v: Value) {
    t.insert(k.to_string(), v);
}

/// The index of the character: `[npc."<CHARA_OID>"]` as the collector writes a dressed NPC, plus the one `[race]` entry the
/// assembler reads (the skeleton the borrowed animations were made for).
pub fn index_root(f: &HumanFiles, scale: f32) -> Table {
    let mut n = Table::new();
    put(&mut n, "names", strs(&["chara".to_string()]));
    put(&mut n, "kind", Value::String("human".into()));
    put(&mut n, "race", Value::String(f.race.clone()));
    put(&mut n, "race_lineage", strs(&f.lineage));
    put(&mut n, "scale", Value::Float(scale as f64));
    put(&mut n, "deformer", Value::String(chara_files::HUMAN_PBD.into()));
    put(&mut n, "color_table", Value::String(chara_files::HUMAN_CMP.into()));
    put(&mut n, "equipment_parameter", Value::String(chara_files::HUMAN_EQP.into()));
    put(&mut n, "skeleton", strs(&f.skeletons));
    for (k, v) in [("eid", &f.eid), ("atch", &f.atch), ("attach_types", &f.attach_types)] {
        if let Some(v) = v {
            put(&mut n, k, Value::String(v.clone()));
        }
    }
    put(&mut n, "pap_resident", strs(&f.pap_resident));
    put(&mut n, "pap_fallback", strs(&f.pap_fallback));
    if !f.pap_fallback.is_empty() {
        put(&mut n, "pap_fallback_race", Value::String(chara_files::FALLBACK_RACE.into()));
    }
    let mut cu = Table::new();
    for (k, v) in &f.customize {
        put(&mut cu, k, Value::Integer(*v));
    }
    put(&mut n, "customize", Value::Table(cu));
    let mut parts = Vec::new();
    for p in &f.parts {
        let mut t = Table::new();
        put(&mut t, "slot", Value::String(p.slot.clone()));
        put(&mut t, "kind", Value::String(p.kind.into()));
        put(&mut t, "mdl", Value::String(p.mdl.clone()));
        put(&mut t, "race_code", Value::String(p.race_code.clone()));
        put(&mut t, "set", Value::Integer(p.set as i64));
        if let Some(ty) = p.weapon_type {
            put(&mut t, "type", Value::Integer(ty as i64));
        }
        put(&mut t, "variant", Value::Integer(p.variant as i64));
        if let Some(m) = p.imc_attribute_mask {
            put(&mut t, "imc_attribute_mask", Value::Integer(m as i64));
        }
        // the piece's looped effect (docs/tech/chara-import.md section 32): the id of its `.imc` entry and the file the rule names
        if p.imc_vfx_id != 0 {
            put(&mut t, "imc_vfx_id", Value::Integer(p.imc_vfx_id as i64));
        }
        if p.material_animation != 0 {
            put(&mut t, "material_animation", Value::Integer(p.material_animation as i64));
        }
        if let Some(v) = &p.vfx {
            put(&mut t, "vfx", Value::String(v.clone()));
        }
        put(&mut t, "materials", strs(&p.materials));
        for (k, d) in [("dye", p.dye[0]), ("dye2", p.dye[1])] {
            if d != 0 {
                put(&mut t, k, Value::Integer(d as i64));
            }
        }
        parts.push(Value::Table(t));
    }
    put(&mut n, "part", Value::Array(parts));
    if let Some(j) = f.job.as_deref().filter(|j| !j.is_empty()) {
        put(&mut n, "job", Value::String(j.into()));
    }
    put(&mut n, "dye_templates", strs(&chara_files::DYE_TEMPLATES.map(String::from)));
    put(&mut n, "eyes_by_side", Value::Boolean(true));
    // the weapons are dressed by their own skeleton and posed by their rest clip, as the game draws them
    put(&mut n, "weapon_rest", Value::Boolean(true));
    if !f.hide_attributes.is_empty() {
        put(&mut n, "hide_attributes", strs(&f.hide_attributes));
    }
    if let Some(d) = f.visor_degrees {
        put(&mut n, "visor_degrees", Value::Array(d.iter().map(|x| Value::Integer(*x as i64)).collect()));
    }
    if let Some(b) = f.bust_scale {
        put(&mut n, "bust_scale", Value::Array(b.iter().map(|x| Value::Float(*x as f64)).collect()));
    }
    if let Some(s) = f.ear_scale {
        // (an array of one: the index reads every bone tweak as a list of floats)
        put(&mut n, "ear_scale", Value::Array(vec![Value::Float(s as f64)]));
    }
    if let Some((s, all_axes)) = f.tail_scale {
        // [s, 1 when the three axes of the bone scale, 0 for its X axis only]
        put(&mut n, "tail_scale", Value::Array(vec![Value::Float(s as f64), Value::Float(if all_axes { 1.0 } else { 0.0 })]));
    }
    if let Some(d) = &f.direct_colors {
        let arr = |v: &[f32]| Value::Array(v.iter().map(|x| Value::Float(*x as f64)).collect());
        let mut t = Table::new();
        for (k, v) in [("skin", d.skin.map(|v| v.to_vec())), ("lip", d.lip.map(|v| v.to_vec())), ("hair", d.hair.map(|v| v.to_vec())), ("highlight", d.highlight.map(|v| v.to_vec())), ("feature", d.feature.map(|v| v.to_vec())), ("eye_left", d.eye_left.map(|v| v.to_vec())), ("eye_right", d.eye_right.map(|v| v.to_vec())), ("paint", d.paint.map(|v| v.to_vec()))] {
            if let Some(v) = v {
                put(&mut t, k, arr(&v));
            }
        }
        put(&mut n, "direct_colors", Value::Table(t));
    }
    let mut npc = Table::new();
    put(&mut npc, &CHARA_OID.to_string(), Value::Table(n));
    let mut root = Table::new();
    put(&mut root, "npc", Value::Table(npc));
    // the base skeleton of the fallback race: what the borrowed animations are retargeted from
    let fb = format!("chara/human/{0}/skeleton/base/b0001/skl_{0}b0001.sklb", chara_files::FALLBACK_RACE);
    let mut race = Table::new();
    let mut r = Table::new();
    put(&mut r, "skeletons", strs(&[fb]));
    put(&mut race, chara_files::FALLBACK_RACE, Value::Table(r));
    put(&mut root, "race", Value::Table(race));
    root
}

/// Reads the character file, resolves its files in the game archives and builds what the model viewer needs: the index of the
/// character and the reader of the archives. Warnings and unresolved items come back as text for the log.
pub fn load(chara_path: &str, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let text = std::fs::read_to_string(chara_path).map_err(|e| format!("{chara_path}: {e}"))?;
    let chara = CharaFile::parse(&text).map_err(|e| format!("{chara_path}: {e}"))?;
    // XIVSIM_CHARA_DEFAULT_PIECES=1: the game's default pieces in the empty body / hands / legs / feet slots, as the creator and the
    // saved appearances show them (diagnostic views of the skin joins, docs/tech/npc-re/skin-seams-diagnostic.md)
    build(chara, game_dir, std::env::var_os("XIVSIM_CHARA_DEFAULT_PIECES").is_some())
}

/// Same as [`load`] for a saved appearance file (`FFXIV_CHARA_NN.dat`): its customisation, no equipment.
pub fn load_dat(dat_path: &str, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let bytes = std::fs::read(dat_path).map_err(|e| format!("{dat_path}: {e}"))?;
    let dat = CharaDat::parse(&bytes).map_err(|e| format!("{dat_path}: {e}"))?;
    build(dat.to_chara(), game_dir, true)
}

/// Same as [`load`] for a Glamourer design (`--glamourer`): a shared text or a design file of the plugin; the item ids are turned into
/// models by the game's item table (docs/tech/chara-import.md section 8). Empty slots show the default pieces, as for a saved appearance.
pub fn load_glamourer(design_path: &str, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let text = std::fs::read_to_string(design_path).map_err(|e| format!("{design_path}: {e}"))?;
    let design = Design::parse_text(&text).map_err(|e| format!("design: {e}"))?;
    let dir = GameDir::open(game_dir)?;
    let items = ItemSheet::load(dir.as_ref(), Language::English).map_err(|e| format!("item table: {e}"))?;
    build_in(dir, design.to_chara(&items), true, None)
}

/// An appearance of the player's library (`--appearance`, docs/tech/chara-import.md section 10): the pieces it has, the game's default
/// pieces in the empty body, hands, legs and feet slots. The item ids are not needed: the pieces carry their models.
pub fn load_appearance(a: &xivsim_xivformats::appearance::Appearance, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(GameDir::open(game_dir)?, a.to_chara(), true, a.job_override())
}

/// Same as [`load_appearance`] on a game folder that is already open (the creator keeps one open for its catalogs).
#[allow(dead_code)] // read by the future creator screen; the data tests use it
pub fn load_appearance_in(dir: Arc<GameDir>, a: &xivsim_xivformats::appearance::Appearance) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(dir, a.to_chara(), true, a.job_override())
}

/// The blob of a Meddle export folder (`<Name>_blob.json`) and the stem `<Name>`.
pub fn meddle_blob(folder: &str) -> Result<(String, String), String> {
    let rd = std::fs::read_dir(folder).map_err(|e| format!("{folder}: {e}"))?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix("_blob.json") {
            let text = std::fs::read_to_string(e.path()).map_err(|e| format!("{name}: {e}"))?;
            return Ok((stem.to_string(), text));
        }
    }
    Err(format!("{folder}: no *_blob.json"))
}

/// A Meddle export read by the assembler (`--meddle-as-look <folder>`, docs/tech/chara-import.md section 21): the look the blob
/// describes, its colours as palette indices where they are exactly an entry, drawn from the game's files. The look's own notes (what
/// the blob does not give, what was deduced) come back with the resolver's.
pub fn load_meddle_look(folder: &str, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let (_, text) = meddle_blob(folder)?;
    let dir = GameDir::open(game_dir)?;
    let mut look = xivsim_xivformats::meddle_look::MeddleLook::parse(&text).map_err(|e| e.to_string())?;
    look.resolve(dir.as_ref(), true).map_err(|e| format!("meddle look: {e}"))?;
    let mut extra: Vec<String> = look.unknown.iter().map(|u| format!("meddle: unknown: {u}")).collect();
    extra.extend(look.notes.iter().map(|n| format!("meddle: {n}")));
    extra.push(format!("meddle: palette {:?}", look.palette));
    let (index, reader, mut notes) = build_in(dir, look.appearance.to_chara(), true, None)?;
    notes.extend(extra);
    Ok((index, reader, notes))
}

fn build(chara: CharaFile, game_dir: &str, default_pieces: bool) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(GameDir::open(game_dir)?, chara, default_pieces, None)
}

fn build_in(dir: Arc<GameDir>, chara: CharaFile, default_pieces: bool, job: Option<&str>) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_with(dir, chara, default_pieces, job, None)
}

/// What the creator keeps from one build of the preview to the next: the bytes of the files, and the creator's parsed tables (the
/// slider ranges the proportions read: parsing them again at each change cost most of the resolution time).
#[derive(Clone, Copy)]
pub struct Kept<'a> {
    pub cache: &'a FileCache,
    pub creator: &'a Creator,
}

/// What a built character is made of, apart from what a change can write into it without building it again: the colours of its human
/// materials (their parameters), its scale and its bone tweaks (height, chest). `rest` is everything else of the model's description
/// (files, parts, dyes, attributes): when it is the same, the character on the screen is the new one but for those values.
pub struct Shown {
    rest: String,
    pub colors: Option<(xivsim_render::model::load::ColorSpec, xivsim_render::model::HumanColors)>,
}

/// The description the assembler gets for the character, split as [`Shown`] says. The colours are computed from `human.cmp` (read
/// through the cache: after the first build of a character it costs no archive read).
pub fn shown_of(spec: xivsim_render::model::load::MonsterSpec, dir: &GameDir, cache: &FileCache) -> (xivsim_render::model::load::MonsterSpec, Shown) {
    let mut bare = spec.clone();
    (bare.colors, bare.scale, bare.name) = (None, 0.0, String::new());
    bare.joint_tweaks.clear();
    let colors = spec.colors.as_ref().and_then(|c| {
        let bytes = CachedSource { dir, cache }.read(&c.cmp).ok()?;
        let cmp = xivsim_xivformats::cmp::CmpFile::parse(&bytes).ok()?;
        xivsim_render::model::HumanColors::from_cmp(&cmp, c).map(|h| (c.clone(), h))
    });
    (spec, Shown { rest: format!("{bare:?}"), colors })
}

/// Whether the new character can be had from the one on the screen by writing values (colours, scale, bone tweaks) into it.
pub fn patchable(old: &Shown, new: &Shown) -> bool {
    old.rest == new.rest
        && match (&old.colors, &new.colors) {
            (Some(o), Some(n)) => xivsim_render::model::only_colours_differ((&o.0, &o.1), (&n.0, &n.1)),
            (None, None) => true,
            _ => false,
        }
}

/// Which equipment slots hold a piece that takes a dye, by the slot code of the material files (`mt_c0101e0015_top_a.mtrl`: `top` body,
/// `met` head, `glv` hands, `dwn` legs, `sho` feet, `ear`, `nek`, `wrs`, `rir`, `ril`): a slot is dyeable when one of the materials of its
/// piece has a dye table (the game's own rule: `xivformats::dye`, "the material has no dye table"). A slot with no material is absent.
pub fn dyeable_slots(spec: &xivsim_render::model::load::MonsterSpec, dir: &GameDir, cache: &FileCache) -> std::collections::BTreeMap<String, bool> {
    let mut out = std::collections::BTreeMap::new();
    for p in &spec.materials {
        let file = p.rsplit('/').next().unwrap_or(p);
        let Some(code) = file.strip_prefix("mt_c").and_then(|r| r.get(4..)).filter(|r| r.starts_with('e')).and_then(|r| r.split('_').nth(1)) else { continue };
        let dyeable = CachedSource { dir, cache }.read(p).ok().and_then(|b| xivsim_xivformats::mtrl::MtrlFile::parse(&b).ok()).is_some_and(|m| m.dye_table.is_some());
        *out.entry(code.to_string()).or_insert(false) |= dyeable;
    }
    out
}

/// The slot code of the material files of the piece worn in `slot` (see [`dyeable_slots`]).
pub fn slot_code(slot: xivsim_xivformats::chara::CharaSlot) -> &'static str {
    use xivsim_xivformats::chara::CharaSlot as S;
    match slot {
        S::Head => "met",
        S::Body => "top",
        S::Hands => "glv",
        S::Legs => "dwn",
        S::Feet => "sho",
        S::Ears => "ear",
        S::Neck => "nek",
        S::Wrists => "wrs",
        S::RightRing => "rir",
        S::LeftRing => "ril",
    }
}

fn build_with(dir: Arc<GameDir>, chara: CharaFile, default_pieces: bool, job: Option<&str>, kept: Option<Kept>) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let cached = kept.map(|k| CachedSource { dir: dir.as_ref(), cache: k.cache });
    let src: &dyn GameSource = match &cached {
        Some(c) => c,
        None => dir.as_ref(),
    };
    let mut files = chara_files::resolve_with(&src, &chara, default_pieces).map_err(|e| format!("game files of the character: {e}"))?;
    files.job = job.map(String::from);
    let mut notes: Vec<String> = chara.warnings.iter().map(|w| format!("chara: {w}")).collect();
    notes.extend(files.notes.iter().map(|w| format!("files: {w}")));
    let (scale, bust, ears, tail) = proportions(src, kept.map(|k| k.creator), &chara, &mut notes);
    files.bust_scale = bust;
    files.ear_scale = ears;
    files.tail_scale = tail;
    // Load the lobby cycle and optional resting poses only for the creator. The exercise
    // packs and the standalone viewer keep their original resident sets.
    if kept.is_some() {
        use crate::game::studio::motion::{CYCLE, STATIC_POSES};
        for key in CYCLE.iter().map(|(_, key, _)| key).chain(STATIC_POSES.iter().map(|(key, _)| key)) {
            let path = format!("chara/human/{}/animation/a0001/bt_common/emote/{key}.pap", files.race);
            if src.exists(&path) {
                files.pap_resident.push(path);
            }
        }
    }
    let mut root = index_root(&files, scale);
    add_motion_attach(&mut root, src, &mut notes);
    let reader: Arc<dyn FileReader> = Arc::new(GameDirReader(dir));
    let reader = match kept {
        Some(k) => Arc::new(CachedReader { inner: reader, cache: k.cache.clone() }) as Arc<dyn FileReader>,
        None => reader,
    };
    Ok((GameIndex::from_root(root), reader, notes))
}

/// [`load_appearance_in`] with what the creator keeps between two builds ([`Kept`]).
pub fn load_appearance_kept(dir: Arc<GameDir>, a: &xivsim_xivformats::appearance::Appearance, kept: Kept) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_with(dir, a.to_chara(), true, a.job_override(), Some(kept))
}

/// `[motion_attach.battle|normal] idle = <byte>` read from the installed game's `ActionTimeline` sheet: the table a pack's common index
/// carries, for a character shown without a pack (`--appearance`, `--chara`, ...). Without it the weapons would stay in the hands.
fn add_motion_attach(root: &mut Table, dir: &dyn GameSource, notes: &mut Vec<String>) {
    use xivsim_xivformats::weapon::{attach_bytes_from_sheet, IDLE_ROW_BATTLE, IDLE_ROW_NORMAL};
    match attach_bytes_from_sheet(dir, &[IDLE_ROW_BATTLE, IDLE_ROW_NORMAL]) {
        Ok(bytes) => {
            let mut all = Table::new();
            for (stance, row) in [("battle", IDLE_ROW_BATTLE), ("normal", IDLE_ROW_NORMAL)] {
                if let Some(b) = bytes.get(&row) {
                    let mut t = Table::new();
                    t.insert("idle".into(), Value::Integer(i64::from(*b)));
                    all.insert(stance.into(), Value::Table(t));
                }
            }
            root.insert("motion_attach".into(), Value::Table(all));
        }
        Err(e) => notes.push(format!("files: attach bytes of the ActionTimeline rows not read ({e}): weapons stay in the hands")),
    }
}

/// Where a slider byte stands between its ends, 0 to 1, by the range of the creator's own slider (`CharaMakeType` of the clan, read
/// through the creator catalogue: `Control::bounds`). `None` when the sheet cannot be read or has no such slider for the clan.
fn slider_fraction(dir: &dyn GameSource, kept: Option<&Creator>, c: &xivsim_xivformats::chara::CharaCustomize, field: Field, value: u8) -> Option<f32> {
    // (the creator screen has the tables parsed already: it hands them over, the others read them)
    let owned;
    let creator = match kept {
        Some(k) => k,
        None => {
            owned = Creator::load(dir, Language::English).ok()?;
            &owned
        }
    };
    let catalog = creator.catalog(c.race, c.tribe, c.gender)?;
    let (lo, hi) = catalog.control(field)?.bounds();
    (hi > lo).then(|| (value.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32)
}

/// The stature factor of the model and the chest scale (and the ear length of races 2 and 3): both are the lerp of a range `human.cmp` gives the tribe (height: by
/// gender; chest: one range per tribe, three components) by where the `Height` / `BustSize` byte stands in its creator slider
/// (docs/tech/chara-import.md section 7). Stature 1 / no chest scale when the file or the sheet cannot be read.
fn proportions(dir: &dyn GameSource, kept: Option<&Creator>, chara: &CharaFile, notes: &mut Vec<String>) -> (f32, Option<[f32; 3]>, Option<f32>, Option<(f32, bool)>) {
    let c = &chara.customize;
    let cmp = dir.read(chara_files::HUMAN_CMP).ok().and_then(|b| xivsim_xivformats::cmp::CmpFile::parse(&b).ok());
    let height = slider_fraction(dir, kept, c, Field::Height, c.height).unwrap_or_else(|| {
        notes.push("files: no creator slider range for Height: 0..100 assumed".to_string());
        c.height.min(100) as f32 / 100.0
    });
    let stature = match cmp.as_ref().and_then(|f| f.stature_range(c.tribe, c.gender)) {
        Some((short, tall)) => short + (tall - short) * height,
        None => {
            notes.push("files: no stature range for this tribe: scale 1".to_string());
            1.0
        }
    };
    let bust = match (cmp.as_ref().and_then(|f| f.bust_range(c.tribe)), slider_fraction(dir, kept, c, Field::Bust, c.bust)) {
        (Some((small, full)), Some(t)) => Some([0, 1, 2].map(|i| small[i] + (full[i] - small[i]) * t)),
        _ => {
            notes.push("files: no chest range or no BustSize slider for this clan: chest not scaled".to_string());
            None
        }
    };
    // the ears of races 2 and 3: s = min + v / 100 (max - min), v = 0 above 100 (customize-8.0-exe.md 10.5)
    // the same `s` for the tail of races 4, 6 and 7 (11.1: races 4 and 7 scale the bone's X only, race 6 its three axes)
    let s = matches!(c.race, 2 | 3 | 4 | 6 | 7)
        .then(|| cmp.as_ref().and_then(|f| f.tail_range(c.tribe, c.gender)))
        .flatten()
        .map(|(lo, hi)| {
            let v = if c.ear_muscle_tail_size > 100 { 0.0 } else { c.ear_muscle_tail_size as f32 / 100.0 };
            lo + v * (hi - lo)
        });
    let ears = s.filter(|_| matches!(c.race, 2 | 3));
    let tail = s.filter(|_| matches!(c.race, 4 | 6 | 7)).map(|s| (s, c.race == 6));
    (stature, bust, ears, tail)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::game::actors::index::Spec;

    const FIXTURE: &str = include_str!("../../../../xivformats/tests/fixtures/haurchefant.chara");

    fn spec_of(ix: &GameIndex, oid: u32) -> xivsim_render::model::load::MonsterSpec {
        let t = ix.table("npc", &oid.to_string()).expect("npc entry");
        match ix.human_spec(oid, t).expect("human spec") {
            Spec::Monster(m) => m,
            _ => panic!("not a monster spec"),
        }
    }

    #[test]
    fn the_index_entry_feeds_the_assembler() {
        let f = HumanFiles {
            race: "c0501".into(),
            lineage: vec!["c0501".into(), "c0101".into()],
            customize: vec![("Race", 2), ("Gender", 0), ("Tribe", 3), ("Eyebrows", 3), ("EyeShape", 0x82), ("Nose", 0), ("Jaw", 3), ("Mouth", 0x81), ("ExtraFeature1", 4)],
            parts: vec![
                chara_files::HumanPart { slot: "body".into(), kind: "body", mdl: "b.mdl".into(), race_code: "c0101".into(), materials: vec!["m.mtrl".into()], ..Default::default() },
                chara_files::HumanPart {
                    slot: "main_hand".into(),
                    kind: "weapon",
                    mdl: "w.mdl".into(),
                    race_code: "w0202".into(),
                    set: 202,
                    weapon_type: Some(1),
                    imc_attribute_mask: Some(1022),
                    ..Default::default()
                },
            ],
            skeletons: vec!["s.sklb".into()],
            atch: Some("c0501.atch".into()),
            attach_types: Some("attach.wtd".into()),
            pap_resident: vec!["idle.pap".into()],
            pap_fallback: vec!["move_b.pap".into()],
            ..Default::default()
        };
        let ix = GameIndex::from_root(index_root(&f, 1.0));
        let m = spec_of(&ix, CHARA_OID);
        assert_eq!(m.mdl, vec!["b.mdl", "w.mdl"]);
        assert_eq!(m.part_attribute_masks, vec![None, Some(1022)]);
        // the face shape keys the customise columns turn on (an Elezen: the ear shape too), in the client's order
        assert_eq!(m.face_shapes, ["shp_brw_c", "shp_eye_b", "shp_chk_c", "shp_mth_a", "shp_etc_c", "shp_irs_a"]);
        assert_eq!(m.held.unwrap().parts, vec![(1, 202, false)]);
        let a = m.anim.unwrap();
        assert_eq!(a.paps[1].1.as_deref(), Some("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb"));
    }

    /// The eight default players' looks (the pack's `players/*.json`) reach the assembler with the face shape keys their bytes turn on
    /// (the same function the creator's character uses), and the keys exist in the face models. Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn the_default_players_get_their_face_shapes() {
        use xivsim_xivformats::appearance::Appearance;
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let dir = GameDir::open(&game).unwrap();
        let mut with = 0;
        for role in ["mt", "ot", "h1", "h2", "m1", "m2", "r1", "r2"] {
            // (the looks are not in git: a clean copy of the repository has none, and the test has nothing to check there)
            let Ok(text) = std::fs::read_to_string(format!("{}/../../packs/common/players/{role}.json", env!("CARGO_MANIFEST_DIR"))) else {
                eprintln!("packs/common/players/{role}.json is not there: default-player test skipped");
                return;
            };
            let a = Appearance::parse(&text).unwrap();
            let (ix, _, _) = load_appearance_in(dir.clone(), &a).expect("the look resolves");
            let m = spec_of(&ix, CHARA_OID);
            let c = &a.customize;
            let want = xivsim_xivformats::face_shapes::names(c.race, c.eyebrows, c.eyes, c.nose, c.jaw, c.mouth, c.tail_ears_type);
            assert_eq!(m.face_shapes, want, "{role}");
            // every key the look asks for is in its face model
            let face = m.mdl.iter().zip(&m.part_slots).find(|(_, s)| *s == "face").map(|(p, _)| p.clone()).expect("a face part");
            let mdl = xivsim_xivformats::mdl::MdlFile::parse(&dir.read_game(&face).unwrap()).unwrap();
            for k in &want {
                assert!(mdl.shapes.iter().any(|s| &s.name == k), "{role}: {face} has no {k}");
            }
            with += !want.is_empty() as usize;
        }
        assert!(with >= 6, "only {with} of the eight players have a face shape");
    }

    /// End to end on the real game files (skipped without `XIVSIM_GAME_DIR`): the test character, written from the ids of
    /// Haurchefant's own index entry, resolves to the same appearance and shared animations as the collected entry.
    #[test]
    fn the_test_character_resolves_like_the_collected_npc() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let pack_index = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr/game/index.toml")).unwrap();
        let mut root: Table = toml::from_str(&pack_index).unwrap();
        // the pack's common layer owns the `[race]` tables; the character's own index carries the one it needs
        let own = index_root(&resolved(&game), 1.0);
        root.insert("race".into(), own["race"].clone());
        let collected = GameIndex::from_root(root);
        let drawn = GameIndex::from_root(own);
        let (mut a, mut b) = (spec_of(&collected, 13117), spec_of(&drawn, CHARA_OID));
        // labels only: the collected entry names its BNpcCustomize row, the character has none
        a.name.clear();
        b.name.clear();
        // Both sources hide the groups whose bits are off in the facial feature byte (0x60).
        assert_eq!(b.hide_attributes, ["atr_fv_a", "atr_fv_b", "atr_fv_c", "atr_fv_d", "atr_fv_e"]);
        // the character's floating weapons are dressed by their own skeleton and posed by the rest clip (`weapon_rest`); the collected
        // NPC keeps rigid weapons (docs/tech/chara-import.md 21.11)
        assert!(b.held.as_ref().is_some_and(|h| !h.rigs.is_empty()));
        b.held.as_mut().unwrap().rigs.clear();
        // and gives each eye its colour (the character's two eye bytes are equal here: the collected entry names one)
        let colors = b.colors.as_mut().unwrap();
        assert_eq!(colors.eyes_right, Some(colors.eyes));
        colors.eyes_right = None;
        // the face / hair skeletons: the character reads them from the game's extra skeleton tables (face f0005, hair h0003 for
        // Haurchefant's face 2 / hair 2), the collector's entry keeps its older rule (hair h0002, no face skeleton)
        let sk = b.anim.as_mut().unwrap().skeletons.clone();
        assert_eq!(
            sk,
            vec![
                "chara/human/c0501/skeleton/base/b0001/skl_c0501b0001.sklb",
                "chara/human/c0501/skeleton/face/f0005/skl_c0501f0005.sklb",
                "chara/human/c0501/skeleton/hair/h0003/skl_c0501h0003.sklb"
            ]
        );
        a.anim.as_mut().unwrap().skeletons.clear();
        b.anim.as_mut().unwrap().skeletons.clear();
        // the character also gets the clips of its drawn weapon (`bt_<main>_<off>`, chara_files); the collected NPC keeps its older list
        let bt = |p: &(String, Option<String>)| p.0.contains("/bt_") && !p.0.contains("/bt_common/");
        assert!(b.anim.as_ref().unwrap().paps.iter().any(bt), "the drawn-weapon clips are listed");
        b.anim.as_mut().unwrap().paps.retain(|p| !bt(p));
        // The collected NPC also carries Haurchefant's personal animation set for the encounter.
        let npc_pap = |(path, _): &(String, Option<String>)| path.starts_with("chara/human/c0501/animation/a0046/");
        let collected_paps = &mut a.anim.as_mut().unwrap().paps;
        assert!(collected_paps.iter().any(npc_pap), "Haurchefant's personal clips are listed");
        collected_paps.retain(|p| !npc_pap(p));
        let (da, db) = (format!("{a:#?}"), format!("{b:#?}"));
        assert_eq!(da, db, "the two assembler inputs differ");
    }

    fn files_of(game: &str, json: &str) -> HumanFiles {
        let dir = GameDir::open(game).unwrap();
        chara_files::resolve_with(dir.as_ref(), &CharaFile::parse(json).unwrap(), true).unwrap()
    }

    /// The viewer without a pack reads the idle rows' attach bytes from the installation: 1 on the battle row (drawn), 2 on the normal row
    /// (sheathed), the values `collect players` writes (skipped without `XIVSIM_GAME_DIR`).
    #[test]
    fn the_idle_rows_attach_bytes_are_read_from_the_installation() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        let mut root = Table::new();
        let mut notes = Vec::new();
        add_motion_attach(&mut root, dir.as_ref(), &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        let ix = GameIndex::from_root(root);
        assert_eq!((ix.motion_attach("battle").get("idle"), ix.motion_attach("normal").get("idle")), (Some(&1), Some(&2)));
    }

    /// What a weapon plays follows the owner's `ActionTimeline` row: its column at offset 4 is a `WeaponTimeline` row (1 `battle_idle` on
    /// the `battle/*` rows, 2 `normal_idle` on the `normal/*` ones), the weapon timelines name `cbbw_id0` / `cbnw_id0`, the clips of
    /// a weapon's `weapon.pap` (skipped without `XIVSIM_GAME_DIR`).
    #[test]
    fn the_weapon_clip_of_a_stance_is_named_by_the_action_timeline_row_in_the_game_files() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        use xivsim_xivformats::excel::{Language, Sheet};
        let text = |s: &Sheet, row: u32, col: usize| s.cell(row, col).and_then(|c| c.as_str().map(String::from)).unwrap_or_default();
        let wt = Sheet::load(dir.as_ref(), "WeaponTimeline", Language::English).unwrap();
        let at = Sheet::load(dir.as_ref(), "ActionTimeline", Language::English).unwrap();
        // the column at offset 4 of an ActionTimeline row (u16) names the WeaponTimeline row its stance plays on the weapon
        let col = at.header.columns.iter().position(|c| c.offset == 4).unwrap();
        let weapon_row = |key: &str| at.row_ids().find(|&r| text(&at, r, 6) == key).and_then(|r| at.cell(r, col)).and_then(|c| c.as_u64());
        assert_eq!((weapon_row("battle/idle"), weapon_row("battle/run"), weapon_row("normal/idle"), weapon_row("normal/run")), (Some(1), Some(1), Some(2), Some(2)));
        // the first file column of the weapon sheet is the timeline key: rows 1 and 2 are the battle and normal idles ...
        let key = |row: u32| text(&wt, row, (0..wt.header.columns.len()).find(|&c| wt.header.columns[c].offset == 0).unwrap());
        assert_eq!((key(1).as_str(), key(2).as_str()), ("weapon/battle_idle", "weapon/normal_idle"));
        // ... whose timelines name the clips of the weapon's `weapon.pap`
        for (row, clip) in [(1, "cbbw_id0"), (2, "cbnw_id0")] {
            let t = xivsim_xivformats::tmb::TmbFile::read(dir.as_ref(), &format!("chara/action/{}.tmb", key(row))).unwrap();
            let names: Vec<String> = xivsim_render::model::anim::player::timeline_animations(&t).into_iter().map(|a| a.name).collect();
            assert!(names.iter().any(|n| n == clip), "{names:?}");
        }
    }

    /// Game-file rules of docs/tech/chara-import.md section 7 (skipped without `XIVSIM_GAME_DIR`).
    #[test]
    fn game_rules_for_any_race_resolve_without_notes() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        // a Lalafel hair whose model names the material of another race code; Viera ears whose materials sit next to the model
        let f = files_of(&game, r#"{"Race":"Lalafel","Gender":"Feminine","Tribe":"Dunesfolk","Head":1,"Hair":153,"TailEarsType":0}"#);
        assert!(f.notes.iter().all(|n| !n.contains("not found")), "{:?}", f.notes);
        assert!(f.parts.iter().any(|p| p.kind == "hair" && p.materials.iter().any(|m| m.contains("mt_c0201h0153_hir_a"))));
        let f = files_of(&game, r#"{"Race":"Viera","Gender":"Feminine","Tribe":"Veena","Head":1,"Hair":10,"TailEarsType":1}"#);
        assert!(f.notes.iter().all(|n| !n.contains("not found")), "{:?}", f.notes);
        assert!(f.parts.iter().any(|p| p.kind == "zear" && !p.materials.is_empty()));
        // face and hair skeletons come from the extra skeleton tables: Miqo'te face 1 -> f0002
        let f = files_of(&game, r#"{"Race":"Miqote","Gender":"Feminine","Tribe":"Keeper","Head":1,"Hair":6}"#);
        assert!(f.skeletons.iter().any(|s| s.ends_with("skeleton/face/f0002/skl_c0801f0002.sklb")), "{:?}", f.skeletons);
        // no old body exists: the adult one is used (and said)
        let f = files_of(&game, r#"{"Race":"Hyur","Gender":"Masculine","Tribe":"Midlander","Age":"Old"}"#);
        assert_eq!(f.race, "c0101");
        assert!(f.notes.iter().any(|n| n.contains("adult body")));
    }

    /// The second clan of a race has its faces at byte + 100 (chara-import.md 12.13): the Keeper's face 1 is `f0101` (round pupils,
    /// `eye03`), the Seeker's is `f0001` (slit pupils, `eye02`). Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn second_clan_faces_are_shifted_by_one_hundred() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let face_of = |tribe: &str| {
            let f = files_of(&game, &format!(r#"{{"Race":"Miqote","Gender":"Feminine","Tribe":"{tribe}","Head":1,"Hair":6}}"#));
            f.parts.iter().find(|p| p.kind == "face").map(|p| p.mdl.clone()).unwrap()
        };
        let (keeper, seeker) = (face_of("KeeperOfTheMoon"), face_of("SeekerOfTheSun"));
        assert!(keeper.ends_with("f0101/model/c0801f0101_fac.mdl"), "{keeper}");
        assert!(seeker.ends_with("f0001/model/c0801f0001_fac.mdl"), "{seeker}");
    }

    /// `Height` and `BustSize` run over the creator's own slider range (read from `CharaMakeType`), and the middle of the chest slider
    /// is no scale at all for a Midlander (skipped without `XIVSIM_GAME_DIR`).
    #[test]
    fn sliders_follow_the_sheet_and_the_middle_of_the_chest_is_no_scale() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
        for clan in creator.clans() {
            let cat = creator.catalog(clan.race, clan.tribe, clan.gender).unwrap();
            for field in [Field::Height, Field::Bust] {
                if let Some(c) = cat.control(field) {
                    assert_eq!(c.bounds(), (0, 100), "{field:?} of race {} tribe {} gender {}", clan.race, clan.tribe, clan.gender);
                }
            }
        }
        let chara = CharaFile::parse(r#"{"Race":"Hyur","Gender":"Feminine","Tribe":"Midlander","Height":50,"Bust":50}"#).unwrap();
        let mut notes = Vec::new();
        let (stature, bust, ears, tail) = proportions(dir.as_ref(), None, &chara, &mut notes);
        assert!(ears.is_none() && tail.is_none(), "only races 2 and 3 scale ears, races 4, 6 and 7 the tail");
        assert!((stature - 1.0).abs() < 1e-5, "{stature} {notes:?}");
        let bust = bust.expect("a Midlander woman has the chest slider");
        assert!(bust.iter().all(|x| (x - 1.0).abs() < 1e-5), "{bust:?}");
    }

    /// The visor file and the glasses sheet on the game files (skipped without `XIVSIM_GAME_DIR`): the entries docs/tech/npc-re/visor.md
    /// read by hand (sets 767, 914, 6173, 855; 248 active entries over the 1 087 head sets of `c0101`), and the sheet's model column
    /// (row 1 is "Oval Spectacles", set 5501 variant 1) whose `_met` model exists.
    #[test]
    fn visor_entries_and_glasses_rows_match_the_game_files() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        let g = xivsim_xivformats::gmp::GimmickFile::parse(&dir.read(chara_files::GIMMICK_GMP).unwrap()).unwrap();
        let v = |set| g.visor(set);
        assert_eq!((v(767).enabled, v(767).animated, v(767).degrees, v(767).factor), (true, false, [90, 0, 0], [10, 10]));
        assert_eq!(v(914).degrees, [17, 0, 0]);
        assert_eq!(v(6173).degrees, [180, 180, 0]);
        assert_eq!(v(855).degrees, [35, 0, 0]);
        assert_eq!(v(962), xivsim_xivformats::gmp::VisorEntry::default(), "a head piece with an atr_vsr mesh but no active entry");
        // active entries over the 15 stored blocks: the note counts 248 among the 1 087 head sets of `c0101`; the file also has entries
        // for sets past those (267 in all, read here)
        let active = (0..64 * 160).filter(|s| g.visor(*s).enabled).count();
        assert_eq!(active, 267);
        let sheet = xivsim_xivformats::excel::Sheet::load(dir.as_ref(), "Glasses", Language::English).unwrap();
        assert_eq!(sheet.header.columns.len(), 14);
        let col = sheet.header.columns.iter().position(|c| c.offset == 24 && c.ty == xivsim_xivformats::excel::ColumnType::U32).unwrap();
        let model = sheet.cell(1, col).and_then(|c| c.as_u64()).unwrap();
        assert_eq!((model & 0xFFFF, model >> 16), (5501, 1));
        assert!(dir.exists("chara/equipment/e5501/model/c0101e5501_met.mdl"));
    }

    /// The item table on the game files (skipped without `XIVSIM_GAME_DIR`): Haurchefant's pieces are the "Vigil" set, whose models
    /// his index entry (`packs/dsr/game/index.toml`, `[npc."13117"]`) gives by number; names exist in the languages the game installs.
    #[test]
    fn item_table_gives_models_slots_and_names() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        use xivsim_xivformats::items::{ItemModel, ItemSlot};
        let dir = GameDir::open(&game).unwrap();
        let en = ItemSheet::load(dir.as_ref(), Language::English).unwrap();
        assert!(en.row_count() > 40_000);
        let body = en.get(31519).unwrap();
        assert_eq!((body.name.as_str(), body.slot), ("Vigil Haubergeon", Some(ItemSlot::Body)));
        assert_eq!(body.armour_model(), ItemModel { set: 15, weapon_type: 0, variant: 156 });
        let hands = en.get(31520).unwrap();
        assert_eq!(hands.armour_model(), ItemModel { set: 11, weapon_type: 0, variant: 182 });
        assert_eq!(en.get(31521).unwrap().armour_model(), ItemModel { set: 15, weapon_type: 0, variant: 70 });
        assert_eq!(en.get(31522).unwrap().armour_model(), ItemModel { set: 15, weapon_type: 0, variant: 160 });
        let main = en.get(31542).unwrap();
        assert_eq!((main.name.as_str(), main.slot), ("Dzemael Winglet", Some(ItemSlot::MainHand)));
        assert_eq!(main.main_hand_model(), ItemModel { set: 202, weapon_type: 1, variant: 5 });
        let shield = en.get(13118).unwrap();
        assert_eq!((shield.name.as_str(), shield.slot), ("House Fortemps Kite Shield", Some(ItemSlot::OffHand)));
        assert_eq!(shield.off_hand_model(), Some(ItemModel { set: 101, weapon_type: 9, variant: 2 }));
        // two-handed firearm: its own model, and the secondary one for the off-hand slot
        let gun = en.get(47061).unwrap();
        assert!(gun.two_handed && gun.slot == Some(ItemSlot::MainHand));
        assert_eq!(gun.main_hand_model(), ItemModel { set: 2027, weapon_type: 5, variant: 2 });
        assert_eq!(gun.off_hand_model(), Some(ItemModel { set: 2099, weapon_type: 1, variant: 1 }));
        assert_eq!(en.get(9295).unwrap().slot, Some(ItemSlot::FingerR));
        assert!(en.get(4_000_000_000).is_none());
        // names in the other languages whose files are installed (a language without files falls back, see `Sheet::load`)
        for (lang, name) in [(Language::French, "Chapeau de mondain"), (Language::German, "Boulevardier-Hut"), (Language::Japanese, "ブレヴァディエ・ハット")] {
            let t = ItemSheet::load(dir.as_ref(), lang).unwrap();
            assert_eq!((t.language(), t.get(22997).unwrap().name.as_str()), (lang, name));
        }
    }

    /// A design written from Haurchefant's own item ids resolves to his pieces, models and weapons, and the files all exist.
    #[test]
    fn a_design_of_known_items_resolves_to_the_known_models() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        use xivsim_xivformats::chara::CharaSlot;
        let dir = GameDir::open(&game).unwrap();
        let en = ItemSheet::load(dir.as_ref(), Language::English).unwrap();
        let json = r#"{"FileVersion":1,"Equipment":{
            "MainHand":{"ItemId":31542},"OffHand":{"ItemId":13118},
            "Body":{"ItemId":31519,"Stain":3},"Hands":{"ItemId":31520},"Legs":{"ItemId":31521},"Feet":{"ItemId":31522},
            "Head":{"ItemId":4294967165},"Ears":{"ItemId":9293},"RFinger":{"ItemId":9295}},
          "Customize":{"Race":{"Value":2},"Gender":{"Value":0},"BodyType":{"Value":1},"Clan":{"Value":3},"Face":{"Value":2},"Hairstyle":{"Value":2}}}"#;
        let design = Design::parse_text(json).unwrap();
        let chara = design.to_chara(&en);
        assert_eq!(chara.item(CharaSlot::Body).map(|i| (i.base, i.variant, i.dye)), Some((15, 156, 3)));
        assert_eq!(chara.item(CharaSlot::Hands).map(|i| (i.base, i.variant)), Some((11, 182)));
        assert_eq!(chara.item(CharaSlot::Legs).map(|i| (i.base, i.variant)), Some((15, 70)));
        assert_eq!(chara.item(CharaSlot::Feet).map(|i| (i.base, i.variant)), Some((15, 160)));
        assert_eq!(chara.item(CharaSlot::Head), None, "the plugin's 'nothing' leaves the slot empty");
        assert_eq!(chara.item(CharaSlot::Ears).map(|i| (i.base, i.variant)), Some((53, 1)));
        assert_eq!(chara.main_hand.map(|w| (w.set, w.base, w.variant)), Some((202, 1, 5)));
        assert_eq!(chara.off_hand.map(|w| (w.set, w.base, w.variant)), Some((101, 9, 2)));
        // the same description the test character of the `.chara` file gives: the pieces of Haurchefant's collected entry
        let files = chara_files::resolve_with(dir.as_ref(), &chara, true).unwrap();
        assert!(files.notes.iter().all(|n| !n.contains("not found")), "{:?}", files.notes);
        for (slot, set) in [("body", "e0015"), ("hands", "e0011"), ("legs", "e0015"), ("feet", "e0015")] {
            assert!(files.parts.iter().any(|p| p.slot == slot && p.mdl.contains(&format!("/{set}/"))), "{slot}: {:?}", files.parts.iter().map(|p| &p.mdl).collect::<Vec<_>>());
        }
        // the dyes travel to the parts: the body piece carries its first dye, the others none
        let dyes = |slot: &str| files.parts.iter().find(|p| p.slot == slot && p.kind == "equipment").map(|p| p.dye);
        assert_eq!((dyes("body"), dyes("legs")), (Some([3, 0]), Some([0, 0])));
        // accessories: ears (item 9293 = set 53) and the right ring (9295): the file of the first race of the lineage that ships one,
        // the part of the set's `.imc` of the slot (ears 0, right ring 3), and their materials
        for (slot, suffix, bit) in [("ears", "ear", 0u16), ("ring_right", "rir", 3)] {
            let p = files.parts.iter().find(|p| p.slot == slot).unwrap_or_else(|| panic!("{slot}: no part"));
            assert_eq!(p.kind, "accessory");
            assert!(p.mdl.starts_with("chara/accessory/a") && p.mdl.ends_with(&format!("_{suffix}.mdl")), "{}", p.mdl);
            assert!(!p.materials.is_empty() && p.imc_attribute_mask.is_some(), "{slot}: {p:?}");
            let imc = xivsim_xivformats::imc::ImcFile::parse(&dir.read(&p.imc).unwrap()).unwrap();
            assert!(imc.part_mask >> bit & 1 == 1, "{slot}: the set's imc has no part {bit} (mask {:#b})", imc.part_mask);
        }
    }

    /// The `Stain` sheet and the two `.stm` files on the game files (skipped without `XIVSIM_GAME_DIR`): the sheet reads, its names exist
    /// in the installed languages, and the diffuse colour a template gives a stain follows the colour the sheet gives it. That last
    /// check is what fixes how an index byte of the template is read (docs/tech/chara-import.md section 9): the diffuse green of
    /// templates 100 and 1100 over the 125 coloured stains has a Pearson coefficient of about 0.89 with the stain's green (sRGB
    /// decoded with exponent 2.2) read by stain number, and about 0.06 read one position earlier.
    #[test]
    fn dyes_follow_the_stain_sheet() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        use xivsim_xivformats::bytes::f16_to_f32;
        use xivsim_xivformats::stain::StainSheet;
        use xivsim_xivformats::stm::StmFile;
        let dir = GameDir::open(&game).unwrap();
        let sheet = StainSheet::load(dir.as_ref(), Language::English).unwrap();
        let snow = sheet.get(1).unwrap();
        assert_eq!((snow.name.as_str(), snow.color, snow.metallic), ("Snow White", [0xE4, 0xDF, 0xD0], false));
        assert!(sheet.get(120).unwrap().metallic && sheet.get(120).unwrap().name.starts_with("Metallic"));
        assert_eq!(sheet.get(0).unwrap().name, "No Color");
        for lang in [Language::French, Language::German, Language::Japanese] {
            let t = StainSheet::load(dir.as_ref(), lang).unwrap();
            assert_eq!(t.language(), lang);
            let name = t.get(1).unwrap().name;
            assert!(!name.is_empty() && name != "Snow White", "{lang:?}: {name}");
        }
        for lang in [Language::English, Language::French] {
            let t = StainSheet::load(dir.as_ref(), lang).unwrap();
            let names: Vec<String> = [1u8, 33, 36, 37, 101].iter().map(|&i| format!("{i} {}", t.get(i).unwrap().name)).collect();
            println!("{lang:?}: {names:?}");
        }
        for (path, key) in [(chara_files::DYE_TEMPLATES[0], 100), (chara_files::DYE_TEMPLATES[1], 1100)] {
            let stm = StmFile::parse(&dir.read(path).unwrap()).unwrap();
            assert_eq!(stm.keys().count(), 43, "{path}");
            let (mut xs, mut ys) = (Vec::new(), Vec::new());
            for s in 1..=125u8 {
                let d = stm.pack(key, s).unwrap().diffuse.expect("every stain of the sheet has a diffuse colour");
                xs.push(f16_to_f32(d[1]) as f64);
                ys.push((sheet.get(s).unwrap().color[1] as f64 / 255.0).powf(2.2));
            }
            let n = xs.len() as f64;
            let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
            let cov: f64 = xs.iter().zip(&ys).map(|(a, b)| (a - mx) * (b - my)).sum();
            let (vx, vy): (f64, f64) = (xs.iter().map(|a| (a - mx).powi(2)).sum(), ys.iter().map(|b| (b - my).powi(2)).sum());
            let r = cov / (vx * vy).sqrt();
            assert!(r > 0.85, "{path} template {key}: Pearson {r}");
        }
    }

    /// Over every accessory set of the game (the sets whose `c0101` file of a slot exists), the set's `.imc` has the part of that slot
    /// (ears 0, neck 1, wrists 2, right ring 3, left ring 4): the rule of `chara_files` for the part of an accessory.
    #[test]
    fn accessory_imc_parts_follow_the_slot() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        let (mut checked, mut wrong) = (0, Vec::new());
        for set in 1..=2000u32 {
            let imc_path = format!("chara/accessory/a{set:04}/a{set:04}.imc");
            if !dir.exists(&imc_path) {
                continue;
            }
            let imc = xivsim_xivformats::imc::ImcFile::parse(&dir.read(&imc_path).unwrap()).unwrap();
            for (suffix, bit) in [("ear", 0u16), ("nek", 1), ("wrs", 2), ("rir", 3), ("ril", 4)] {
                if dir.exists(&format!("chara/accessory/a{set:04}/model/c0101a{set:04}_{suffix}.mdl")) {
                    checked += 1;
                    if imc.part_mask >> bit & 1 == 0 {
                        wrong.push(format!("a{set:04} {suffix} (mask {:#b})", imc.part_mask));
                    }
                }
            }
        }
        println!("{checked} accessory files checked, {} without their part: {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);
        assert!(checked > 100 && wrong.is_empty(), "{wrong:?}");
    }

    /// The looped effect of a worn piece (docs/tech/chara-import.md section 32), on the eight default players (skipped without
    /// `XIVSIM_GAME_DIR` or without the look files): whenever a piece's `.imc` entry names an effect, the file of the rule exists in
    /// the installed game (a name that does not would be a wrong rule), and the part carries it. Prints, per role, the pieces that have one.
    #[test]
    fn imc_vfx_of_the_default_players_names_files_of_the_game() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/common/players");
        let Ok(rd) = std::fs::read_dir(dir_path) else { return };
        let dir = GameDir::open(&game).unwrap();
        let (mut with, mut bad) = (0, Vec::new());
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        for path in files {
            let role = path.file_stem().unwrap().to_string_lossy().into_owned();
            let look = xivsim_xivformats::appearance::Appearance::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let f = chara_files::resolve_with(dir.as_ref(), &look.to_chara(), true).unwrap();
            for p in f.parts.iter().filter(|p| p.imc_vfx_id != 0) {
                let want = if p.kind == "weapon" {
                    chara_files::weapon_vfx_path(p.set, p.weapon_type.unwrap(), p.imc_vfx_id)
                } else {
                    let (folder, letter) = if p.kind == "accessory" { ("accessory", 'a') } else { ("equipment", 'e') };
                    chara_files::piece_vfx_path(folder, letter, p.set, p.imc_vfx_id)
                };
                println!("{role}: {} {} set {} variant {} VfxId {} -> {want} ({})", p.slot, p.kind, p.set, p.variant, p.imc_vfx_id, if dir.exists(&want) { "exists" } else { "MISSING" });
                if dir.exists(&want) && p.vfx.as_deref() == Some(want.as_str()) {
                    with += 1;
                } else {
                    bad.push(format!("{role} {}: {want}", p.slot));
                }
            }
        }
        println!("{with} pieces with an effect, {} without its file: {bad:?}", bad.len());
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// The job of each default player, deduced from its main-hand weapon's item (`ClassJobCategory`), is the job `party.toml` declares
    /// for the role (skipped without `XIVSIM_GAME_DIR` or the look files): WAR GNB AST SGE DRG MNK MCH PCT.
    #[test]
    fn the_default_players_weapons_give_the_jobs_of_their_roles() {
        use xivsim_xivformats::items::{job_of_jobs, ItemSheet, JobCategories};
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/common/players");
        if !std::path::Path::new(dir_path).exists() {
            return;
        }
        let dir = GameDir::open(&game).unwrap();
        let items = ItemSheet::load(dir.as_ref(), xivsim_xivformats::excel::Language::English).unwrap();
        let cats = JobCategories::load(dir.as_ref()).unwrap();
        let party = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/common/party.toml")).unwrap();
        let party: toml::Table = party.parse().unwrap();
        for (seat, role) in [("t1", "mt"), ("t2", "ot"), ("h1", "h1"), ("h2", "h2"), ("m1", "m1"), ("m2", "m2"), ("r1", "r1"), ("r2", "r2")] {
            let look = xivsim_xivformats::appearance::Appearance::parse(&std::fs::read_to_string(format!("{dir_path}/{role}.json")).unwrap()).unwrap();
            let item = look.main_hand.as_ref().map(|w| w.item).unwrap_or(0);
            let info = items.get(item).unwrap();
            let deduced = job_of_jobs(cats.jobs(info.class_job_category)).expect("a job");
            let declared = party["role"][seat]["job"].as_str().unwrap();
            println!("{role}: item {item} -> ClassJob {deduced}, party.toml {declared}");
            assert_eq!(crate::ui::icons::classjob_id(declared), Some(deduced), "{role}");
        }
    }

    /// The path rule of the pieces' effects over every equipment and accessory set of the game (docs/tech/chara-import.md section 32):
    /// for each variant entry of a set's `.imc` that names an effect, the file `chara/<folder>/<letter><set>/vfx/eff/v<letter><id>.avfx`
    /// exists. Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn piece_vfx_rule_holds_over_the_equipment_and_accessory_sets() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        for (folder, letter) in [("equipment", 'e'), ("accessory", 'a')] {
            let (mut named, mut missing) = (0, Vec::new());
            for set in 1..=9999u32 {
                let Ok(bytes) = dir.read(&format!("chara/{folder}/{letter}{set:04}/{letter}{set:04}.imc")) else { continue };
                let Ok(imc) = xivsim_xivformats::imc::ImcFile::parse(&bytes) else { continue };
                let ids: std::collections::BTreeSet<u8> = imc.parts.iter().flat_map(|p| p.variants.iter()).map(|e| e.vfx_id).filter(|&v| v != 0).collect();
                for id in ids {
                    named += 1;
                    let path = chara_files::piece_vfx_path(folder, letter, set, id);
                    if !dir.exists(&path) {
                        missing.push(path);
                    }
                }
            }
            println!("{folder}: {named} (set, id) pairs name an effect, {} without a file: {:?}", missing.len(), &missing[..missing.len().min(8)]);
            assert!(missing.is_empty(), "{folder}: {missing:?}");
        }
    }

    /// `Hat.Show` and `Weapon.Show` of a design: unchecked, the head piece and the weapons are not part of the figure.
    #[test]
    fn hidden_hat_and_weapons_are_left_out() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open(&game).unwrap();
        let en = ItemSheet::load(dir.as_ref(), Language::English).unwrap();
        let parts = |show: bool| {
            let json = format!(
                r#"{{"FileVersion":1,"Equipment":{{"MainHand":{{"ItemId":31542}},"Head":{{"ItemId":22997}},"Hat":{{"Show":{show}}},"Weapon":{{"Show":{show}}}}},
                "Customize":{{"Race":{{"Value":2}},"Gender":{{"Value":0}},"BodyType":{{"Value":1}},"Clan":{{"Value":3}},"Face":{{"Value":2}},"Hairstyle":{{"Value":2}}}}}}"#
            );
            let chara = Design::parse_text(&json).unwrap().to_chara(&en);
            chara_files::resolve_with(dir.as_ref(), &chara, true).unwrap().parts.iter().map(|p| p.slot.clone()).collect::<Vec<_>>()
        };
        let shown = parts(true);
        assert!(shown.iter().any(|s| s == "head") && shown.iter().any(|s| s == "main_hand"), "{shown:?}");
        let hidden = parts(false);
        assert!(!hidden.iter().any(|s| s == "head" || s == "main_hand"), "{hidden:?}");
    }

    fn resolved(game: &str) -> HumanFiles {
        let chara = CharaFile::parse(FIXTURE).unwrap();
        let dir = GameDir::open(game).unwrap();
        chara_files::resolve(dir.as_ref(), &chara).unwrap()
    }

    #[test]
    fn the_test_character_is_the_collected_customization() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let f = resolved(&game);
        let pack_index = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr/game/index.toml")).unwrap();
        let root: Table = toml::from_str(&pack_index).unwrap();
        let npc = root["npc"]["13117"].as_table().unwrap();
        let cust = npc["customize"].as_table().unwrap();
        for (k, v) in &f.customize {
            assert_eq!(cust[*k].as_integer(), Some(*v), "{k}");
        }
        assert_eq!(f.race, npc["race"].as_str().unwrap());
    }

    /// What the assembler is given (the spec of the character: files, colours, scale, tweaks) for an appearance.
    fn given(dir: &Arc<GameDir>, creator: &Creator, cache: &FileCache, a: &xivsim_xivformats::appearance::Appearance) -> String {
        let (ix, _, _) = load_appearance_kept(dir.clone(), a, Kept { cache, creator }).expect("the character resolves");
        let t = ix.table("npc", &CHARA_OID.to_string()).expect("npc entry");
        let spec = match ix.human_spec(CHARA_OID, t).expect("human spec") {
            crate::game::actors::index::Spec::Monster(m) => format!("{m:?}"),
            _ => panic!("not a monster spec"),
        };
        // (the scale of the model is in the entry, not in the spec)
        format!("{spec} scale={:?} bust={:?}", t.get("scale"), t.get("bust_scale"))
    }

    /// A change of colour reloads nothing (every file comes from the cache, none is read from the archives again), and a change of one
    /// piece or of the hairstyle reads only the files of that piece. Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn a_colour_change_reads_no_file_again() {
        use xivsim_xivformats::appearance::Appearance;
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let dir = GameDir::open(&game).unwrap();
        let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
        let cat = creator.catalog(1, 1, 0).unwrap();
        let mut a = Appearance::new("t", 1, 1, 0);
        a.customize = cat.default_customize();
        let cache = FileCache::default();
        let reads = |a: &Appearance| {
            let before = cache.counts().1;
            // what the assembler task then asks the reader for: the files the index names
            let (ix, reader, _) = load_appearance_kept(dir.clone(), a, Kept { cache: &cache, creator: &creator }).unwrap();
            let t = ix.table("npc", &CHARA_OID.to_string()).unwrap();
            let paths: Vec<String> = ["mdl", "materials"].iter().flat_map(|k| t.get(*k).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str().map(|s| format!("game/{s}")))).collect();
            for p in &paths {
                let _ = pollster_block(reader.read(p));
            }
            cache.counts().1 - before
        };
        let first = reads(&a);
        assert!(first > 0);
        for field in [Field::SkinColor, Field::HairColor, Field::EyeColor, Field::LipColor, Field::FeatureColor, Field::Height, Field::Bust] {
            let mut b = a.clone();
            cat.apply_field(&mut b.customize, field, 3);
            assert_eq!(reads(&b), 0, "{field:?}: a change of this value must read no file again");
        }
        let mut b = a.clone();
        cat.apply_field(&mut b.customize, Field::Hairstyle, 4);
        let hair = reads(&b);
        assert!(hair > 0 && hair < first, "a hairstyle reads its own files only: {hair} of {first}");
    }

    /// The switch to the extended branch (first edit of a pupil size) changes the colour of no eye, skin or hair, in every clan whose
    /// catalog is the 8.0 one: the old indices become the RGB bytes of the same palette entries, and a round trip through the text of
    /// the appearance keeps every byte. Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn the_extended_switch_keeps_every_colour() {
        use xivsim_xivformats::appearance::Appearance;
        use xivsim_xivformats::creator::RGB_FIELDS;
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let dir = GameDir::open(&game).unwrap();
        let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
        let mut seen = 0;
        for c in creator.clans().to_vec() {
            let Some(cat) = creator.catalog(c.race, c.tribe, c.gender) else { continue };
            if !cat.is_extended() {
                continue;
            }
            seen += 1;
            for (right, left) in [(9u8, 9u8), (20, 133), (150, 41)] {
                let mut a = Appearance::new("t", c.race, c.tribe, c.gender);
                a.customize = cat.default_customize();
                a.customize.set_byte(9, right);
                a.customize.set_byte(15, left);
                let before: Vec<_> = RGB_FIELDS.iter().map(|f| cat.rgb_read(&a.customize, *f)).collect();
                assert!(
                    before.iter().all(|v| v.is_some()),
                    "{c:?}: a palette entry is missing {before:?}: palette {} control {} extras {:?} byte15 {}",
                    cat.palette_of(Field::EyeColorLeft).is_some(),
                    cat.control(Field::EyeColorLeft).is_some(),
                    cat.extras.iter().map(|e| (e.field, e.palette.is_some())).collect::<Vec<_>>(),
                    a.customize.byte(15)
                );
                let mut b = a.clone();
                cat.apply_field(&mut b.customize, Field::Pupil, 5);
                assert_ne!(b.customize.byte(26), 0);
                assert_eq!(b.customize.byte(15), 5, "{c:?}: the pupil size");
                let after: Vec<_> = RGB_FIELDS.iter().map(|f| cat.rgb_read(&b.customize, *f)).collect();
                assert_eq!(before, after, "{c:?} {right}/{left}: the switch changed a colour");
                // what the shaders get: both eyes
                let cmp = xivsim_xivformats::cmp::CmpFile::parse(&dir.read_game("chara/xls/charamake/human.cmp").unwrap()).unwrap();
                let look = xivsim_xivformats::chara_ext::ExtLook::compute(&b.customize.to_bytes_56(), &cmp).unwrap();
                let sq = |v: [u8; 3]| v.map(|x| (x as f32 / 255.0).powi(2));
                assert_eq!(look.right_eye, sq(before[3].unwrap()), "{c:?}: right eye");
                assert_eq!(look.left_eye, sq(before[4].unwrap()), "{c:?}: left eye");
                // and the text round trip keeps the bytes
                let text = b.to_text();
                let back = Appearance::parse(&text).unwrap();
                assert_eq!(back.customize.to_bytes_56(), b.customize.to_bytes_56(), "{c:?}: the text round trip");
            }
        }
        eprintln!("extended clans checked: {seen}");
    }

    /// A change of colour, height or chest only changes values of the model that is on the screen (`patchable`: nothing is read, decoded
    /// or built again, the preview writes the new values into its materials, its scale and its bone tweaks); a change of face, hairstyle
    /// or of any piece is a build. The extended branch included. Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn a_change_of_colour_or_size_is_a_patch_and_a_piece_is_a_build() {
        use xivsim_xivformats::appearance::Appearance;
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let dir = GameDir::open(&game).unwrap();
        let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
        let cache = FileCache::default();
        let mut checked = 0;
        for (race, tribe, gender, extended) in [(1u8, 1u8, 0u8, false), (1, 1, 1, false), (1, 1, 1, true)] {
            let Some(cat) = creator.catalog(race, tribe, gender) else { continue };
            if extended && !cat.is_extended() {
                continue;
            }
            let mut base = Appearance::new("t", race, tribe, gender);
            base.customize = cat.default_customize();
            if extended {
                cat.extend(&mut base.customize);
            }
            Field::Lipstick.apply(&mut base.customize, 1);
            let describe = |a: &Appearance| {
                let (ix, _, _) = load_appearance_kept(dir.clone(), a, Kept { cache: &cache, creator: &creator }).expect("the character resolves");
                let t = ix.table("npc", &CHARA_OID.to_string()).expect("npc entry");
                let Spec::Monster(m) = ix.human_spec(CHARA_OID, t).expect("human spec") else { panic!("not a monster spec") };
                shown_of(m, &dir, &cache)
            };
            let (spec0, s0) = describe(&base);
            assert!(s0.colors.is_some(), "the colours of the clan are read");
            let other = |f: Field| {
                let now = cat.shown(&base.customize, f);
                if now == 3 { 4 } else { 3 }
            };
            for f in [Field::SkinColor, Field::HairColor, Field::EyeColor, Field::LipColor, Field::FeatureColor, Field::HighlightsColor, Field::Height, Field::Bust] {
                if cat.control(f).is_none() {
                    continue;
                }
                let mut b = base.clone();
                cat.apply_field(&mut b.customize, f, other(f));
                let (spec1, s1) = describe(&b);
                assert!(patchable(&s0, &s1), "{race}/{tribe}/{gender} extended {extended}: a change of {f:?} is a patch");
                if f == Field::Height {
                    assert_ne!(spec0.scale, spec1.scale, "the height is the scale of the model");
                }
                if f == Field::Bust {
                    assert_ne!(format!("{:?}", spec0.joint_tweaks), format!("{:?}", spec1.joint_tweaks), "the chest is a bone tweak");
                }
                checked += 1;
            }
            if extended {
                let mut b = base.clone();
                cat.rgb_write(&mut b.customize, Field::SkinColor, [10, 200, 90]);
                cat.rgb_write(&mut b.customize, Field::EyeColorLeft, [200, 20, 90]);
                assert!(patchable(&s0, &describe(&b).1), "a free colour is a patch");
            }
            for f in [Field::Face, Field::Hairstyle] {
                let mut b = base.clone();
                cat.apply_field(&mut b.customize, f, other(f));
                assert!(!patchable(&s0, &describe(&b).1), "{race}/{tribe}/{gender}: a change of {f:?} is a build");
            }
        }
        assert!(checked >= 12, "{checked}");
    }

    /// Runs a future that does not wait on anything (the cache and the archives answer at once).
    fn pollster_block<T>(f: impl std::future::Future<Output = T>) -> T {
        let mut f = Box::pin(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            std::task::Poll::Pending => panic!("the reader waited"),
        }
    }

    /// Every control of the creator for a clan, moved from its starting value to another one, changes what the assembler is given
    /// (files, colours, scale), and moves only the bytes of its own field; the ones that do not are exactly the settings the game keeps
    /// but this program does not draw (`Field::drawn`). Skipped without `XIVSIM_GAME_DIR`.
    #[test]
    fn every_creator_control_changes_what_the_assembler_gets() {
        use xivsim_xivformats::appearance::Appearance;
        use xivsim_xivformats::creator::ControlKind;
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let dir = GameDir::open(&game).unwrap();
        let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
        let cache = FileCache::default();
        let mut silent: Vec<String> = Vec::new();
        // Hyur, Elezen, Lalafell, Miqo'te (tail), Roegadyn, Au Ra (tail, horns), Hrothgar, Viera (ears)
        for (race, tribe, gender) in [(1u8, 1u8, 0u8), (2, 3, 1), (3, 5, 0), (4, 7, 1), (5, 9, 0), (6, 11, 0), (7, 13, 0), (8, 15, 1)] {
            let Some(cat) = creator.catalog(race, tribe, gender) else {
                eprintln!("no catalog for clan {race}/{tribe}/{gender}");
                continue;
            };
            let mut base = Appearance::new("t", race, tribe, gender);
            base.customize = cat.default_customize();
            // the extended branch (8.0 sheets): the free colours and the pupil are read there
            if cat.is_extended() {
                cat.extend(&mut base.customize);
            }
            // (the lip colour is a tint only while the lipstick switch is on: the old branch's rule, chara_files.rs)
            Field::Lipstick.apply(&mut base.customize, 1);
            let reference = given(&dir, &creator, &cache, &base);
            for ctl in &cat.controls {
                if matches!(ctl.field, Field::Other(_)) {
                    continue;
                }
                let now = cat.shown(&base.customize, ctl.field);
                // another value of the menu: the next choice, the next palette entry, the other end of the slider
                let other = match ctl.kind {
                    ControlKind::List | ControlKind::Pictures => ctl.choices.iter().map(|c| c.value).find(|v| *v != now),
                    ControlKind::Palette => ctl.palette.as_ref().and_then(|p| p.swatches.iter().map(|s| s.index).find(|i| *i != now && *i > 2)),
                    ControlKind::Slider => {
                        let (lo, hi) = ctl.bounds();
                        Some(if now == hi { lo } else { hi })
                    }
                    ControlKind::Flags => Some(now ^ 1),
                };
                let Some(other) = other else { continue };
                let mut a = base.clone();
                cat.apply_field(&mut a.customize, ctl.field, other);
                // only its own bytes moved (the extended branch may already be on, so byte 26 and the colours do not move)
                let (before, after) = (base.customize.to_bytes_56(), a.customize.to_bytes_56());
                let moved: Vec<usize> = (0..56).filter(|i| before[*i] != after[*i]).collect();
                let own = ctl.field.byte_mask().map(|(i, _)| i);
                assert!(moved.iter().all(|i| Some(*i) == own || (ctl.field == Field::EyeColor && *i == 15)), "{:?} moved bytes {moved:?}", ctl.field);
                if given(&dir, &creator, &cache, &a) == reference {
                    eprintln!("silent in clan {race}/{tribe}/{gender}: {:?}", ctl.field);
                    if ctl.field.drawn(race) {
                        silent.push(format!("{race}/{tribe}/{gender} {:?}", ctl.field));
                    }
                } else {
                    // (and a control marked as not drawn that does change the output is a stale mark)
                    // (the 8.0 bytes 33 to 35 are handed over to the assembler, which does not draw them: only the old bytes are checked)
                    assert!(ctl.field.drawn(race) || ctl.field.extension_only(), "{:?} changes the assembler's input: not 'not drawn'", ctl.field);
                }
            }
            // the free colours of the extended branch
            if cat.is_extended() {
                for f in xivsim_xivformats::creator::RGB_FIELDS {
                    let mut a = base.clone();
                    cat.rgb_write(&mut a.customize, f, [12, 200, 77]);
                    if given(&dir, &creator, &cache, &a) == reference {
                        silent.push(format!("rgb {f:?}"));
                    }
                }
            }
        }
        // the settings marked "not drawn" are the only ones allowed to be silent
        assert!(silent.is_empty(), "controls with no effect on what the assembler is given: {silent:?}");
    }
}
