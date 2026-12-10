//! A player character from a `.chara` file, drawn from the installed game's files (model viewer `--chara <file> --game-dir <dir>`,
//! docs/tech/chara-import.md). Native only: the game archives are read where the program runs.
//!
//! The file is read by `xivsim_xivformats::chara`, its game files are resolved by `xivsim_xivformats::chara_files` (the rules the
//! collector applies to a dressed NPC), and the result is written as the very `[npc."<oid>"]` entry a collected NPC has in
//! `game/index.toml`: the assembler (`index.rs`, `human_spec`) therefore receives the same description for both. The files are
//! read on demand from the archives (`GameDirReader`); nothing is copied to disk. Dyes and accessories travel as part fields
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

impl GameDir {
    /// `given`: the install folder, its `game` folder or its `sqpack` folder.
    pub fn open(given: &str) -> Result<Arc<GameDir>, String> {
        let g = xivsim_extract::Game::open(Some(Path::new(given)))?;
        Ok(Arc::new(GameDir { sq: Some(g.sqpack), roots: Vec::new(), seen: None, present: Default::default() }))
    }

    /// The installed game alone, noting every file read or found (the collector's list). Never an overlay: neither
    /// `XIVSIM_GAME_OVERLAY` nor the `chara_8.0` pack, whose files are another game version and must not reach a pack of the current one.
    pub fn open_recording(given: &str) -> Result<Arc<GameDir>, String> {
        let g = xivsim_extract::Game::open_plain(Some(Path::new(given)))?;
        Ok(Arc::new(GameDir { sq: Some(g.sqpack), roots: Vec::new(), seen: Some(Default::default()), present: Default::default() }))
    }

    /// The pack's `game/` folders first (`roots`: fight layer, then its base), then the installed game when `game` is given and
    /// can be opened (with its optional benchmark overlay). No game folder and a pack that lacks a file: that file is not found.
    /// `present`: game paths the pack's manifest says exist in the game without holding them (found while resolving the looks).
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
        let found = match self.pack_read(&path) {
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
        let there = self.roots.iter().any(|r| xivsim_pack::xpk::file_exists(&format!("{r}/game/{path}"))) || self.present.contains(&path) || self.sq.as_ref().is_some_and(|sq| sq.exists(&path));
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
    pub fn open_plain(given: &str) -> Option<Arc<GameDir>> {
        let root = xivsim_extract::locate::game_dir(Path::new(given))?;
        Some(Arc::new(GameDir { sq: Some(SqPack::open(&root.join("sqpack"))), roots: Vec::new(), seen: None, present: Default::default() }))
    }

    /// The overlay is `xivsim_extract::Game::open_with_overlay` (docs/tech/chara-import.md section 20.5): its files win, the installed
    /// game answers for the rest. The path given here wins over `XIVSIM_GAME_OVERLAY`, which `Game::open` reads alone. A benchmark
    /// folder must exist and hold something (archives or raw files).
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
        Ok(Arc::new(GameDir { sq: Some(g.sqpack), roots: Vec::new(), seen: None, present: Default::default() }))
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
    build(chara, game_dir, false)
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
    build_in(dir, design.to_chara(&items), true)
}

/// An appearance of the player's library (`--appearance`, docs/tech/chara-import.md section 10): the pieces it has, the game's default
/// pieces in the empty body, hands, legs and feet slots. The item ids are not needed: the pieces carry their models.
pub fn load_appearance(a: &xivsim_xivformats::appearance::Appearance, game_dir: &str) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(GameDir::open(game_dir)?, a.to_chara(), true)
}

/// Same as [`load_appearance`] on a game folder that is already open (the creator keeps one open for its catalogs).
#[allow(dead_code)] // read by the future creator screen; the data tests use it
pub fn load_appearance_in(dir: Arc<GameDir>, a: &xivsim_xivformats::appearance::Appearance) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(dir, a.to_chara(), true)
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
    let (index, reader, mut notes) = build_in(dir, look.appearance.to_chara(), true)?;
    notes.extend(extra);
    Ok((index, reader, notes))
}

fn build(chara: CharaFile, game_dir: &str, default_pieces: bool) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    build_in(GameDir::open(game_dir)?, chara, default_pieces)
}

fn build_in(dir: Arc<GameDir>, chara: CharaFile, default_pieces: bool) -> Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String> {
    let mut files = chara_files::resolve_with(dir.as_ref(), &chara, default_pieces).map_err(|e| format!("game files of the character: {e}"))?;
    let mut notes: Vec<String> = chara.warnings.iter().map(|w| format!("chara: {w}")).collect();
    notes.extend(files.notes.iter().map(|w| format!("files: {w}")));
    let (scale, bust) = proportions(dir.as_ref(), &chara, &mut notes);
    files.bust_scale = bust;
    let mut root = index_root(&files, scale);
    add_motion_attach(&mut root, dir.as_ref(), &mut notes);
    Ok((GameIndex::from_root(root), Arc::new(GameDirReader(dir)), notes))
}

/// `[motion_attach.battle|normal] idle = <byte>` read from the installed game's `ActionTimeline` sheet: the table a pack's common index
/// carries, for a character shown without a pack (`--appearance`, `--chara`, ...). Without it the weapons would stay in the hands.
fn add_motion_attach(root: &mut Table, dir: &GameDir, notes: &mut Vec<String>) {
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
fn slider_fraction(dir: &GameDir, c: &xivsim_xivformats::chara::CharaCustomize, field: Field, value: u8) -> Option<f32> {
    let catalog = Creator::load(dir, Language::English).ok()?.catalog(c.race, c.tribe, c.gender)?;
    let (lo, hi) = catalog.control(field)?.bounds();
    (hi > lo).then(|| (value.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32)
}

/// The stature factor of the model and the chest scale: both are the lerp of a range `human.cmp` gives the tribe (height: by
/// gender; chest: one range per tribe, three components) by where the `Height` / `BustSize` byte stands in its creator slider
/// (docs/tech/chara-import.md section 7). Stature 1 / no chest scale when the file or the sheet cannot be read.
fn proportions(dir: &GameDir, chara: &CharaFile, notes: &mut Vec<String>) -> (f32, Option<[f32; 3]>) {
    let c = &chara.customize;
    let cmp = dir.read(chara_files::HUMAN_CMP).ok().and_then(|b| xivsim_xivformats::cmp::CmpFile::parse(&b).ok());
    let height = slider_fraction(dir, c, Field::Height, c.height).unwrap_or_else(|| {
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
    let bust = match (cmp.as_ref().and_then(|f| f.bust_range(c.tribe)), slider_fraction(dir, c, Field::Bust, c.bust)) {
        (Some((small, full)), Some(t)) => Some([0, 1, 2].map(|i| small[i] + (full[i] - small[i]) * t)),
        _ => {
            notes.push("files: no chest range or no BustSize slider for this clan: chest not scaled".to_string());
            None
        }
    };
    (stature, bust)
}

#[cfg(test)]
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
            customize: vec![("Race", 2), ("Gender", 0), ("Tribe", 3)],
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
        assert_eq!(m.held.unwrap().parts, vec![(1, 202, false)]);
        let a = m.anim.unwrap();
        assert_eq!(a.paps[1].1.as_deref(), Some("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb"));
    }

    /// End to end on the real game files (skipped without `XIVSIM_GAME_DIR`): the test character, written from the ids of
    /// Haurchefant's own index entry, resolves to exactly the description the collected entry gives the assembler.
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
        // the character file hides the facial feature groups whose bit is off (`atr_fv_*`, section 12); the collected entry keeps its
        // older rule of drawing them all (the DSR figures are not changed by that rule)
        assert!(b.hide_attributes.iter().all(|h| h.starts_with("atr_fv_")), "{:?}", b.hide_attributes);
        b.hide_attributes.clear();
        // the character's floating weapons are dressed by their own skeleton and posed by the rest clip (`weapon_rest`); the collected
        // NPC keeps rigid weapons (docs/tech/chara-import.md 21.11)
        assert!(b.held.as_ref().is_some_and(|h| !h.rigs.is_empty()));
        b.held.as_mut().unwrap().rigs.clear();
        // and gives each eye its colour (the character's two eye bytes are equal here: the collected entry names one)
        let colors = b.colors.as_mut().unwrap();
        assert_eq!(colors.eyes_right, Some(colors.eyes));
        colors.eyes_right = None;
        // the face / hair skeletons: the character reads them from the game's extra skeleton tables (face f0005, hair h0003 for
        // Haurchefant's face 2 / hair 2), the collector's entry keeps its older rule (hair h0002, no face skeleton); everything else is equal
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
        let (stature, bust) = proportions(dir.as_ref(), &chara, &mut notes);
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
}
