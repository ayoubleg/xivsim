//! `pack`: loading of xivsim content packs (docs/design/03-pack-format.md, 06-i18n.md).
//!
//! A pack is mounted from one or two layers (`packs/common` then the fight pack) read through [`PackSource`]
//! (directory, memory; zip/HTTP later), with file override by path and key-wise merge of the TOML tables listed in 03
//! §2.2. The schemas are validated (`file:line:col` diagnostics), the timelines expanded, and [`Pack::run_defs`] builds
//! the static data of a run for `sim-core`. [`i18n::Localizer`] renders texts. Compiles for `wasm32-unknown-unknown`.

pub mod audio;
pub mod check;
pub mod choices;
pub mod diag;
pub mod extracted;
/// Last-rank source of the game files: the player's own installation (native, explicit option, off by default).
#[cfg(not(target_arch = "wasm32"))]
pub mod fallback;
/// `game/manifest.tsv`: the game files a layer uses, with size and hash, and the game version they come from (native only: it
/// serves the installation source and the pack tool).
#[cfg(not(target_arch = "wasm32"))]
pub mod gamemanifest;
pub mod gate;
pub mod i18n;
pub mod lobby;
pub mod merge;
/// Download of a pack over HTTP from its `manifest.json` (browser), behind the `Fetch` trait.
pub mod remote;
pub mod schema;
pub mod source;
pub mod strat;
pub mod timeline;
pub mod tolerant;
/// `.xpk`: a pack in one ZIP file (zstd per entry): directory, entries, layers as sources, virtual paths.
pub mod xpk;
/// Writing an `.xpk` (`xivsim-cli pack build`).
#[cfg(all(not(target_arch = "wasm32"), feature = "build"))]
pub mod xpk_build;
/// An `.xpk` read over HTTP `Range` requests (browser).
pub mod xpk_remote;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use xivsim_sim_core::{
    defs::sort_entries, ArenaDef, ArenaShape, ChoiceDecl, DeathwallMode, EntrySource, FailRule, MechanicDef, NpcDef,
    PartyDef, PhaseDef, RunDefs, StartPoint, StartReach, StatusDef, TimelineEntry, Value, Vec2, VulnSpec,
};

pub use choices::{axis_roles, differs_peers, Axis, AxisOn, ChoiceInfo, ItemLabel, NumbersGrid};
pub use diag::{Diagnostic, Severity};
pub use schema::PackManifest;
pub use source::{MemorySource, PackPath, PackSource};
#[cfg(not(target_arch = "wasm32"))]
pub use source::DirSource;
pub use strat::{
    Frame, GuideStep, KeyKind, KeyOrigin, North, Origin, StepDecl, StratDef, StratPhase, StratTable, TableValue, When,
};

use diag::toml_error;
use i18n::LocaleFiles;

/// Version of the script API (`sim_script::API_VERSION` re-exports it): `[pack].engine` is a semver requirement on
/// it (P003). Lives here because `pack` cannot depend on `sim-script` (07 §1: sim-script -> pack).
pub const ENGINE_API_VERSION: &str = "0.1.0";
/// Pack formats this engine reads (03 §6).
pub const SUPPORTED_FORMATS: &[u32] = &[1];
/// Oldest pack format this engine still reads: below it a pack is refused with "pack to update" (P021). Only a decided
/// break raises it; the formats evolve by addition (PACK_GUIDE section 0, point 12).
pub const MIN_FORMAT: u32 = 1;
/// Version of the sim the `[pack].engine_min` / `engine_best` thresholds are compared with (gate.rs). Raised at each
/// release, together with the version announced on the site.
pub const SIM_VERSION: &str = "0.1.30";

/// A run's starting jobs, before each player's own character takes precedence.
pub const PARTY_JOBS: &str = "_party_jobs";

pub mod jobs;
/// Check rules that appeared after the first release (0.1.3), with the sim version that introduced them: for a pack
/// whose `engine_best` is lower (or absent) they are warnings, not errors ([`Pack::relax`]).
pub const RULES_SINCE: &[(&str, &str)] = &[("C003", "0.1.4"), ("S012", "0.1.4")];

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("i/o: {0}")]
    Io(String),
}

/// One logic file after layering. `layer` is the layer id, or "<base>+<fight>" for a file merged key by key.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedFile {
    pub path: PackPath,
    pub layer: String,
    pub bytes: Arc<[u8]>,
}

impl ResolvedFile {
    /// "<layer>:<path>" (03 §2.1)
    pub fn origin(&self) -> String {
        format!("{}:{}", self.layer, self.path)
    }
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).unwrap_or("")
    }
}

/// ids.toml after layering (03 §3.3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdsDef {
    /// [action] [tether] [icon] [misc] flattened (module `ids::`)
    pub consts: BTreeMap<String, i64>,
    pub npcs: BTreeMap<String, NpcDef>,
    /// Explicit enemy_list = false. These actors can still be clicked or
    /// focused without entering the hostile tab cycle or the enmity HUD.
    pub off_enemy_list: BTreeSet<String>,
    pub statuses: BTreeMap<String, StatusDef>,
}

/// party.toml role entry (03 §3.2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoleDef {
    pub job: Option<String>,
    pub player: Option<String>,
    /// maximum HP / MP of the seat, display only (party list); None = nothing shown
    pub hp: Option<u32>,
    pub mp: Option<u32>,
}

/// theme.toml (03 §3.9): RGBA 0..1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeDef {
    pub telegraph: BTreeMap<String, [f64; 4]>,
    pub npc: BTreeMap<String, [f64; 4]>,
}

/// One row of the HUD Timeline (phases/<p>/hud_timeline.toml): display data, never read by the sim.
#[derive(Clone, Debug, PartialEq)]
pub struct HudRow {
    /// snapshot of the action (the zero of the row), phase seconds
    pub t: f64,
    pub aid: u32,
    /// other actions the row may stand for (a choice picks one)
    pub alt: Vec<u32>,
    pub source: u32,
    /// seconds of cast before the snapshot (0 = instant)
    pub cast_s: f64,
    /// label used only when the game has no name for `aid`
    pub name: Option<String>,
}

/// One phase of pack.toml with its files (03 §3.1, §3.5-3.7).
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseFiles {
    pub id: String,
    pub index: u8,
    pub dir: String,
    pub label: String,
    pub pull_offset: f64,
    pub arena: ArenaDef,
    pub starts: Vec<StartPoint>,
    pub mechanics: Vec<MechanicDef>,
    /// phase timeline expanded, NOT sorted with the strat entries yet (see [`Pack::run_defs`])
    pub entries: Vec<TimelineEntry>,
    /// params.toml (module `p::`), arrays of two numbers as `Vec2`
    pub params: BTreeMap<String, Value>,
    /// boss.rhai, declared shared mechanics, then the phase mechanics (alphabetical)
    pub scripts: Vec<PackPath>,
    /// "<layer>:<dir>/timeline.toml"
    pub timeline_file: String,
    /// hud_timeline.toml rows sorted by snapshot (empty: the file is absent)
    pub hud_timeline: Vec<HudRow>,
}

/// Logic files of one layer, as read.
pub type LayerFiles = BTreeMap<PackPath, Arc<[u8]>>;

pub struct Pack {
    /// pack.toml of the fight layer
    pub manifest: PackManifest,
    /// id of the base layer ("common"), if any
    pub base_id: Option<String>,
    /// declared version (`[pack].version`) of the base layer
    pub base_version: Option<String>,
    /// logic files after layering
    pub files: BTreeMap<PackPath, ResolvedFile>,
    /// every file of each layer, base first (game files included), for `resolve_game_path` and A001/A003
    pub layer_paths: Vec<(String, BTreeSet<PackPath>)>,
    /// logic files of each layer before merging, base first (diagnostics per layer)
    pub layer_files: Vec<(String, LayerFiles)>,
    pub ids: IdsDef,
    pub party: PartyDef,
    pub party_roles: BTreeMap<String, RoleDef>,
    pub choices: Vec<ChoiceDecl>,
    pub choice_info: BTreeMap<String, ChoiceInfo>,
    pub phases: Vec<PhaseFiles>,
    pub strats: BTreeMap<String, StratDef>,
    pub theme: ThemeDef,
    pub locales: LocaleFiles,
    /// rules.toml (declarative fail rules for `resolve`, 01 §11.1). Not in 03 §8: added.
    pub rules: BTreeMap<String, FailRule>,
    /// hp.toml (R8)
    pub hp_curves: Vec<xivsim_sim_core::HpCurveDef>,
    /// hp.toml `[[gap]]`
    pub hp_gaps: Vec<xivsim_sim_core::HpGapDef>,
    pub logic_hash: [u8; 32],
    /// warnings and infos found while mounting (errors make `mount` fail)
    pub mount_warnings: Vec<Diagnostic>,
    /// The audio pack laid over this combat pack (sibling folder `<id>-audio`, [`audio`]), when there is one that loads.
    /// Not part of the logic hash: the sound changes nothing in the simulation.
    pub audio: Option<audio::AudioPack>,
}

impl std::fmt::Debug for Pack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pack").field("id", &self.manifest.pack.id).field("files", &self.files.len()).finish()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Mounting
// ---------------------------------------------------------------------------------------------------------------------

struct Layer {
    id: String,
    manifest: PackManifest,
    all: BTreeSet<PackPath>,
    files: BTreeMap<PackPath, Arc<[u8]>>,
}

/// Logic files are loaded in memory; game files and player exports never are (03 §4).
pub fn is_logic_path(p: &PackPath) -> bool {
    let s = p.as_str();
    if s.starts_with("players/") {
        return false;
    }
    if s.starts_with("game/") {
        return s == "game/index.toml";
    }
    true
}

fn case_collisions(paths: &BTreeSet<PackPath>, file: &str, diags: &mut Vec<Diagnostic>) {
    let mut seen: BTreeMap<String, &PackPath> = BTreeMap::new();
    for p in paths {
        let low = p.as_str().to_lowercase();
        if let Some(prev) = seen.get(&low) {
            diags.push(Diagnostic::error("P010", file, format!("paths {prev} and {p} differ only by case")));
        } else {
            seen.insert(low, p);
        }
    }
}

fn load_layer(src: &dyn PackSource, diags: &mut Vec<Diagnostic>) -> Option<Layer> {
    let hint = src.id_hint();
    let all: BTreeSet<PackPath> = match src.list() {
        Ok(l) => l.into_iter().collect(),
        Err(e) => {
            diags.push(Diagnostic::error("P001", format!("{hint}:"), format!("cannot list the pack: {e}")));
            return None;
        }
    };
    let manifest_path = PackPath::new("pack.toml").expect("static path");
    let file = format!("{hint}:pack.toml");
    if !all.contains(&manifest_path) {
        diags.push(Diagnostic::error("P001", file, "pack.toml is missing"));
        return None;
    }
    let bytes = match src.read(&manifest_path) {
        Ok(b) => b,
        Err(e) => {
            diags.push(Diagnostic::error("P001", file, format!("cannot read pack.toml: {e}")));
            return None;
        }
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // the version gate comes first: a pack that asks for a newer sim must get that message, not the list of what this
    // sim does not understand in it
    if !gate::check(&file, &text, diags) {
        return None;
    }
    let manifest: PackManifest = tolerant::parse(&file, &text, diags)?;
    let id = manifest.pack.id.clone();
    if id != hint {
        diags.push(Diagnostic::error("P002", &file, format!("[pack].id {id:?} differs from the folder name {hint:?}"))
            .near(&text, "id"));
    }
    case_collisions(&all, &format!("{id}:"), diags);
    let mut files = BTreeMap::new();
    for p in all.iter().filter(|p| is_logic_path(p)) {
        match src.read(p) {
            Ok(b) => {
                files.insert(p.clone(), Arc::from(b.into_boxed_slice()));
            }
            Err(e) => diags.push(Diagnostic::error("P001", format!("{id}:{p}"), format!("cannot read: {e}"))),
        }
    }
    Some(Layer { id, manifest, all, files })
}

fn text_of(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Mounts `fight` over `base` (03 §2). Returns every error found; warnings stay in [`Pack::mount_warnings`].
pub fn mount(base: Option<&dyn PackSource>, fight: &dyn PackSource) -> Result<Pack, Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let Some(fl) = load_layer(fight, &mut diags) else { return Err(diags) };
    let base_layer = match (&fl.manifest.pack.base, base) {
        (Some(b), Some(src)) => match load_layer(src, &mut diags) {
            Some(bl) => {
                let f = format!("{}:pack.toml", bl.id);
                if &bl.id != b {
                    diags.push(Diagnostic::error("P002", &f, format!("base {b:?} expected, layer {:?} given", bl.id)));
                }
                if bl.manifest.pack.base.is_some() {
                    diags.push(Diagnostic::error("P002", &f, "a base pack cannot have a base (two layers at most)"));
                }
                if !bl.manifest.phase.is_empty() {
                    diags.push(Diagnostic::warn("P002", &f, "phases of a base pack are ignored"));
                }
                Some(bl)
            }
            None => None,
        },
        (Some(b), None) => {
            diags.push(Diagnostic::error("P002", format!("{}:pack.toml", fl.id), format!("base {b:?} not found")));
            None
        }
        (None, Some(_)) => {
            diags.push(Diagnostic::error("P002", format!("{}:pack.toml", fl.id),
                "a base layer was given but pack.toml declares no `base`"));
            None
        }
        (None, None) => None,
    };
    if diags.iter().any(Diagnostic::is_error) {
        return Err(diags);
    }
    let mut pack = assemble(base_layer, fl, &mut diags);
    if diags.iter().any(Diagnostic::is_error) {
        return Err(diags);
    }
    pack.mount_warnings = diags;
    Ok(pack)
}

/// Mounts a pack folder and, when its pack.toml names a base, the sibling folder of that name (native helper).
#[cfg(not(target_arch = "wasm32"))]
pub fn mount_dir(dir: impl AsRef<std::path::Path>) -> Result<Pack, Vec<Diagnostic>> {
    let dir = dir.as_ref();
    let fight = DirSource::new(dir);
    let base_id = std::fs::read_to_string(dir.join("pack.toml"))
        .ok()
        // read without the schema: a key this sim does not know in pack.toml must not hide the base
        .and_then(|t| toml::from_str::<toml::Table>(&t).ok())
        .and_then(|m| m.get("pack")?.get("base")?.as_str().map(str::to_string));
    // game files extracted next to a public pack folder count as files of their layer (extracted.rs)
    let loc = dir.to_string_lossy().replace('\\', "/");
    let fight_id = xpk::fight_id(&loc).unwrap_or_default();
    let fight = extracted::WithExtracted::new(&fight, &loc, &fight_id);
    let mounted = match base_id {
        Some(b) => {
            let base = DirSource::new(dir.parent().unwrap_or(dir).join(&b));
            mount(Some(&extracted::WithExtracted::new(&base, &loc, &b)), &fight)
        }
        None => mount(None, &fight),
    };
    // an audio pack next to it (`<id>-audio`) is laid over it; none = nothing to say
    mounted.map(|mut p| {
        let (audio, diags) = audio::for_combat_dir(dir, p.id());
        p.audio = audio;
        p.mount_warnings.extend(diags);
        p
    })
}

fn parse_table(file: &str, text: &str, diags: &mut Vec<Diagnostic>) -> Option<toml::Table> {
    match text.parse::<toml::Table>() {
        Ok(t) => Some(t),
        Err(e) => {
            diags.push(toml_error("P011", file, text, &e));
            None
        }
    }
}

/// Validates one layer file against a schema with positions (P011).
fn validate<T: serde::de::DeserializeOwned>(file: &str, text: &str, diags: &mut Vec<Diagnostic>) -> Option<T> {
    tolerant::parse::<T>(file, text, diags)
}

/// `#rrggbb`.
pub fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Checks of placeholders.toml / placeholders.colors.toml: colours are `#rrggbb`, an indicator names exactly one thing, a status
/// indicator names a status of ids.toml.
fn check_placeholders(file: &str, ph: &schema::PlaceholdersToml, ids: &IdsDef, diags: &mut Vec<Diagnostic>) {
    for (table, m) in [("status", &ph.status), ("tether", &ph.tether), ("lockon", &ph.lockon), ("eobj", &ph.eobj)] {
        for (k, c) in m {
            if k.parse::<u32>().is_err() || parse_hex_color(c).is_none() {
                diags.push(Diagnostic::error("P011", file, format!("[{table}] {k:?} = {c:?}: expected an id and a \"#rrggbb\" colour")));
            }
        }
    }
    for (i, ind) in ph.indicator.iter().enumerate() {
        let n = ind.status.is_some() as u8 + ind.icon.is_some() as u8 + ind.marker.is_some() as u8 + ind.label_tag.is_some() as u8;
        if n != 1 {
            diags.push(Diagnostic::error("P011", file, format!("indicator {}: exactly one of status, icon, marker, label_tag", i + 1)));
        }
        if ind.param.is_some() && ind.status.is_none() {
            diags.push(Diagnostic::error("P011", file, format!("indicator {}: param only goes with a status", i + 1)));
        }
        if ind.life_s.is_some_and(|l| l <= 0.0) {
            diags.push(Diagnostic::error("P011", file, format!("indicator {}: life_s must be > 0", i + 1)));
        }
        if let Some(s) = &ind.status {
            if !ids.statuses.contains_key(s) {
                diags.push(Diagnostic::error("P011", file, format!("indicator {}: status {s:?} is not in ids.toml", i + 1)));
            }
        }
    }
    for (i, z) in ph.zone.iter().enumerate() {
        if z.icon.is_some() as u8 + z.marker.is_some() as u8 != 1 {
            diags.push(Diagnostic::error("P011", file, format!("zone {}: exactly one of icon, marker", i + 1)));
        }
        if z.radius <= 0.0 || z.life_s.is_some_and(|l| l <= 0.0) {
            diags.push(Diagnostic::error("P011", file, format!("zone {}: radius and life_s must be > 0", i + 1)));
        }
        if z.inner_radius.is_some_and(|r| r < 0.0 || r >= z.radius) {
            diags.push(Diagnostic::error("P011", file, format!("zone {}: inner_radius must be in [0, radius)", i + 1)));
        }
    }
}

fn assemble(base: Option<Layer>, fight: Layer, diags: &mut Vec<Diagnostic>) -> Pack {
    let fight_id = fight.id.clone();
    let base_id = base.as_ref().map(|b| b.id.clone());
    let base_version = base.as_ref().map(|b| b.manifest.pack.version.clone());
    let mut layers: Vec<&Layer> = Vec::new();
    if let Some(b) = &base {
        layers.push(b);
    }
    layers.push(&fight);
    // P010 across layers
    let union: BTreeSet<PackPath> = layers.iter().flat_map(|l| l.all.iter().cloned()).collect();
    if base.is_some() {
        case_collisions(&union, &format!("{fight_id}:"), diags);
    }

    // --- layering -----------------------------------------------------------------------------------------------------
    let mut files: BTreeMap<PackPath, ResolvedFile> = BTreeMap::new();
    let mut merged_tables: BTreeMap<PackPath, toml::Table> = BTreeMap::new();
    let logic_union: BTreeSet<&PackPath> = layers.iter().flat_map(|l| l.files.keys()).collect();
    for p in logic_union {
        let present: Vec<&Layer> = layers.iter().copied().filter(|l| l.files.contains_key(p)).collect();
        if merge::is_merged_toml(p.as_str()) {
            let mut acc: Option<toml::Table> = None;
            for l in &present {
                let file = format!("{}:{p}", l.id);
                if let Some(t) = parse_table(&file, &text_of(&l.files[p]), diags) {
                    acc = Some(match acc {
                        None => t,
                        Some(a) => merge::merge_tables(&a, &t),
                    });
                }
            }
            if let Some(t) = acc {
                let layer = present.iter().map(|l| l.id.as_str()).collect::<Vec<_>>().join("+");
                let bytes: Arc<[u8]> = if present.len() == 1 {
                    present[0].files[p].clone()
                } else {
                    Arc::from(toml::to_string(&t).unwrap_or_default().into_bytes().into_boxed_slice())
                };
                files.insert(p.clone(), ResolvedFile { path: p.clone(), layer, bytes });
                merged_tables.insert(p.clone(), t);
            }
        } else {
            let l = present.last().expect("present in one layer at least");
            files.insert(p.clone(), ResolvedFile { path: p.clone(), layer: l.id.clone(), bytes: l.files[p].clone() });
        }
    }
    let origin = |p: &str| -> String {
        PackPath::new(p).and_then(|pp| files.get(&pp)).map(|f| f.origin()).unwrap_or_else(|| format!("{fight_id}:{p}"))
    };
    let text = |p: &str| -> Option<String> { PackPath::new(p).and_then(|pp| files.get(&pp)).map(|f| f.text().to_string()) };

    // --- locales -----------------------------------------------------------------------------------------------------
    let mut locales = LocaleFiles::default();
    for l in &layers {
        for (p, b) in &l.files {
            let s = p.as_str();
            if let Some(name) = s.strip_prefix("locales/") {
                if let Some(lang) = name.strip_suffix(".ftl") {
                    if !lang.contains('/') {
                        locales.ftl.add(lang, format!("{}:{p}", l.id), text_of(b));
                    }
                }
            }
        }
    }
    for (p, t) in &merged_tables {
        if let Some(lang) = p.as_str().strip_prefix("locales/game.").and_then(|r| r.strip_suffix(".toml")) {
            match i18n::parse_game_names(t) {
                Ok(g) => {
                    locales.game.insert(lang.to_string(), g);
                }
                Err(e) => diags.push(Diagnostic::error("P011", origin(p.as_str()), e).at(1, 1)),
            }
        }
    }

    // --- ids.toml ----------------------------------------------------------------------------------------------------
    let ids = build_ids(&layers, merged_tables.get(&pp("ids.toml")), &origin("ids.toml"), diags);

    // --- party.toml --------------------------------------------------------------------------------------------------
    let (party, party_roles) = build_party(&layers, merged_tables.get(&pp("party.toml")), &origin("party.toml"), diags);

    // --- theme.toml --------------------------------------------------------------------------------------------------
    let theme = build_theme(&layers, merged_tables.get(&pp("theme.toml")), &origin("theme.toml"), diags);

    // --- choices.toml ------------------------------------------------------------------------------------------------
    let mut choices = Vec::new();
    let mut choice_info = BTreeMap::new();
    let strict_choices = gate::declares_at_least(fight.manifest.pack.engine_best.as_deref(), "0.1.4");
    if let Some(src) = text("choices.toml") {
        let file = origin("choices.toml");
        if let Some(ct) = validate::<schema::ChoicesToml>(&file, &src, diags) {
            for c in &ct.choice {
                if choice_info.contains_key(&c.key) {
                    diags.push(choices::diag("C001", &file, &src, &c.key, format!("duplicate choice key {:?}", c.key)));
                    continue;
                }
                match choices::build(c, strict_choices) {
                    Ok((d, i)) => {
                        if c.player_dependent {
                            diags.push(choices::diag("C003", &file, &src, &c.key, format!(
                                "choice {}: player_dependent is refused from sim 0.1.4 on (an attribution choice covers every role, never the \
                                 player alone); read as before because this pack does not declare engine_best >= 0.1.4", c.key)).into_warning());
                        }
                        choices.push(d);
                        choice_info.insert(c.key.clone(), i);
                    }
                    Err((code, m)) => diags.push(choices::diag(code, &file, &src, &c.key, m)),
                }
            }
            let lists = choices::check_numbers(&choice_info).into_iter().chain(choices::check_differs(&choice_info, &choices)).chain(choices::check_axes(&choice_info));
            for (key, m) in lists {
                diags.push(choices::diag("C002", &file, &src, &key, m));
            }
        }
    }

    // --- placeholders.toml, placeholders.colors.toml (what is drawn when the game's effects are missing) --------------------
    for name in ["placeholders.toml", "placeholders.colors.toml"] {
        if let Some(src) = text(name) {
            if let Some(ph) = validate::<schema::PlaceholdersToml>(&origin(name), &src, diags) {
                check_placeholders(&origin(name), &ph, &ids, diags);
            }
        }
    }

    // --- hp.toml (R8) ------------------------------------------------------------------------------------------------
    let mut hp_curves = Vec::new();
    let mut hp_gaps = Vec::new();
    if let Some(src) = text("hp.toml") {
        let file = origin("hp.toml");
        if let Some(ht) = validate::<schema::HpToml>(&file, &src, diags) {
            for (key, c) in &ht.curve {
                match build_hp_curve(key, c, &ids) {
                    Ok(d) => hp_curves.push(d),
                    Err(m) => diags.push(Diagnostic::error("P011", &file, format!("curve {key}: {m}"))),
                }
            }
            for (i, g) in ht.gap.iter().enumerate() {
                if let Some(k) = g.curves.iter().find(|k| !ht.curve.contains_key(*k)) {
                    diags.push(Diagnostic::error("P011", &file, format!("gap {}: curve {k:?} is not declared", i + 1)));
                    continue;
                }
                if g.at_most < 0.0 {
                    diags.push(Diagnostic::error("P011", &file, format!("gap {}: at_most must be >= 0", i + 1)));
                    continue;
                }
                hp_gaps.push(xivsim_sim_core::HpGapDef {
                    a: g.curves[0].clone(),
                    b: g.curves[1].clone(),
                    entry: g.entry.clone(),
                    offset: g.offset,
                    at_most: g.at_most,
                    fail: g.fail.clone(),
                });
            }
        }
    }

    // --- rules.toml --------------------------------------------------------------------------------------------------
    let mut rules = BTreeMap::new();
    if let Some(src) = text("rules.toml") {
        if let Some(rt) = validate::<schema::RulesToml>(&origin("rules.toml"), &src, diags) {
            for (k, r) in rt.rule {
                rules.insert(k.clone(), FailRule {
                    key: k,
                    enabled: r.enabled.unwrap_or(true),
                    // check_overlaps(max_hits := 1), SEQ:886
                    max_hits: r.max_hits.unwrap_or(1),
                    // status defaults to the vuln key when ids.toml declares it (02 §5.6, same rule as hit())
                    vuln: r.vuln.map(|v| {
                        let status = v.status.or_else(|| ids.statuses.contains_key(&v.key).then(|| v.key.clone()));
                        VulnSpec { key: v.key, secs: v.secs, status }
                    }),
                    kill_if_status: r.kill_if_status,
                    min_stack: r.min_stack.unwrap_or(0),
                    foreign_kills: r.foreign_kills.unwrap_or(false),
                });
            }
        }
    }

    // --- phases ------------------------------------------------------------------------------------------------------
    let manifest = fight.manifest.clone();
    // --- pack options (R9) -------------------------------------------------------------------------------------------
    let mut seen_opt = BTreeSet::new();
    for o in &manifest.option {
        if !seen_opt.insert(o.id.clone()) {
            diags.push(Diagnostic::error("P011", "pack.toml", format!("option {:?} declared twice", o.id)));
        }
        if option_value(&o.kind, &o.default).is_none() {
            diags.push(Diagnostic::error("P011", "pack.toml", format!(
                "option {}: type {:?} with default {} is not supported (type \"bool\", default true / false)", o.id, o.kind, o.default)));
        }
    }
    // --- player actions (R7) -----------------------------------------------------------------------------------------
    for a in &manifest.action {
        if let Err(why) = action_effect(a, &manifest.phase) {
            diags.push(Diagnostic::error("P011", "pack.toml", format!("action {}: {why}", a.key)));
        }
    }
    for (role, keys) in &manifest.actions {
        if !xivsim_sim_core::Slot::ALL.iter().any(|s| s.key() == role) {
            diags.push(Diagnostic::error("P011", "pack.toml", format!("[actions]: unknown role {role:?}")));
        }
        for k in keys {
            if !manifest.action.iter().any(|a| &a.key == k) {
                diags.push(Diagnostic::error("P011", "pack.toml", format!("[actions] {role}: undeclared action {k:?}")));
            }
        }
    }
    let mut phases = Vec::new();
    for (i, ph) in manifest.phase.iter().enumerate() {
        if let Some(p) = build_phase(i, ph, &files, &ids, &choice_info, diags) {
            phases.push(p);
        }
    }
    let mut seen_phase = BTreeSet::new();
    for p in &manifest.phase {
        if !seen_phase.insert(p.id.clone()) {
            diags.push(Diagnostic::error("P011", format!("{fight_id}:pack.toml"), format!("duplicate phase id {:?}", p.id)));
        }
    }

    // --- strats ------------------------------------------------------------------------------------------------------
    let mut strats = BTreeMap::new();
    let mf = format!("{fight_id}:pack.toml");
    let strat_diags_from = diags.len();
    let mut strat_ctx = StratCtx::read(&manifest, &files, diags);
    for s in &manifest.pack.strats {
        if let Some(sd) = build_strat(s, &mut strat_ctx, &manifest, &phases, &files, &ids, diags) {
            strats.insert(s.clone(), sd);
        }
    }
    // a base is resolved again for every strat that inherits from it: report its errors once
    let mut seen_diag = BTreeSet::new();
    let tail: Vec<Diagnostic> = diags.split_off(strat_diags_from).into_iter().filter(|d| seen_diag.insert(d.to_string())).collect();
    diags.extend(tail);
    if let Some(d) = &manifest.pack.default_strat {
        if !manifest.pack.strats.contains(d) {
            diags.push(Diagnostic::error("G001", &mf, format!("default_strat {d:?} is not in strats")));
        }
    }

    // --- logic hash (03 §6) --------------------------------------------------------------------------------------------
    let logic_hash = logic_hash(&layers, &files);

    let layer_paths = layers.iter().map(|l| (l.id.clone(), l.all.clone())).collect();
    let layer_files = layers.iter().map(|l| (l.id.clone(), l.files.clone())).collect();
    Pack {
        manifest,
        base_id,
        base_version,
        files,
        layer_paths,
        layer_files,
        ids,
        party,
        party_roles,
        choices,
        choice_info,
        phases,
        strats,
        theme,
        locales,
        rules,
        hp_curves,
        hp_gaps,
        logic_hash,
        mount_warnings: Vec::new(),
        audio: None,
    }
}

fn pp(s: &str) -> PackPath {
    PackPath::new(s).expect("static path")
}

fn logic_hash(layers: &[&Layer], files: &BTreeMap<PackPath, ResolvedFile>) -> [u8; 32] {
    let mut h = Sha256::new();
    let mut feed = |name: &str, bytes: &[u8]| {
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    // pack.toml of every layer (the base one is shadowed in `files`)
    for l in layers {
        if let Some(b) = l.files.get(&pp("pack.toml")) {
            feed(&format!("{}:pack.toml", l.id), b);
        }
    }
    for (p, f) in files {
        let s = p.as_str();
        if s == "ids.toml" || s == "choices.toml" || s == "rules.toml" || s == "hp.toml" || s == "party.toml"
            || (s.starts_with("phases/") && !s.ends_with("/hud_timeline.toml")) || s.starts_with("strats/") || s.starts_with("mechanics/") {
            feed(s, &f.bytes);
        }
    }
    h.finalize().into()
}

fn build_ids(layers: &[&Layer], merged: Option<&toml::Table>, file: &str, diags: &mut Vec<Diagnostic>) -> IdsDef {
    for l in layers {
        if let Some(b) = l.files.get(&pp("ids.toml")) {
            validate::<schema::IdsToml>(&format!("{}:ids.toml", l.id), &text_of(b), diags);
        }
    }
    let Some(t) = merged else { return IdsDef::default() };
    let src = toml::to_string(t).unwrap_or_default();
    let Ok(ids) = toml::Value::Table(t.clone()).try_into::<schema::IdsToml>() else { return IdsDef::default() };
    let mut def = IdsDef::default();
    for (table, m) in [("action", &ids.action), ("tether", &ids.tether), ("icon", &ids.icon), ("misc", &ids.misc)] {
        for (k, v) in m {
            if def.consts.insert(k.clone(), *v).is_some() {
                diags.push(Diagnostic::error("I001", file, format!("[{table}] {k}: name already used in another table"))
                    .near(&src, k));
            }
        }
    }
    for (k, s) in &ids.status {
        let list = match (&s.id, &s.ids) {
            (Some(id), None) => vec![*id],
            (None, Some(l)) if !l.is_empty() => l.clone(),
            _ => {
                diags.push(Diagnostic::error("P011", file, format!("[status.{k}] needs `id` or a non-empty `ids`"))
                    .near(&src, k));
                continue;
            }
        };
        def.statuses.insert(k.clone(), StatusDef { ids: list, stackable: s.stackable.unwrap_or(false) });
    }
    for (k, n) in &ids.npc {
        let near = format!("npc.{k}");
        let Some(oid) = n.oid else {
            diags.push(Diagnostic::error("I002", file, format!("[npc.{k}] has no `oid`")).near(&src, &near));
            continue;
        };
        let name_id = n.name_id.unwrap_or(0);
        if name_id == 0 && n.name.is_none() {
            diags.push(Diagnostic::error("I002", file, format!("[npc.{k}] name_id = 0 needs a `name` key")).near(&src, &near));
            continue;
        }
        let Some(hitbox) = n.hitbox else {
            // tea_seq.gd:353-354: spawn_npc has no default hitbox
            diags.push(Diagnostic::error("I002", file, format!("[npc.{k}] has no `hitbox`")).near(&src, &near));
            continue;
        };
        if n.enemy_list == Some(false) {
            def.off_enemy_list.insert(k.clone());
        }
        def.npcs.insert(k.clone(), NpcDef {
            oid,
            name_id,
            name: n.name.clone(),
            hitbox,
            // tea_seq.gd:354 `height := 6.0`
            height: n.height.unwrap_or(6.0),
            color: n.color.clone(),
            // 03 §3.3: default true
            visible: n.visible.unwrap_or(true),
            targetable: n.targetable.unwrap_or(true),
            enemy_list: n.enemy_list.unwrap_or(false),
        });
    }
    def
}

fn build_party(layers: &[&Layer], merged: Option<&toml::Table>, file: &str, diags: &mut Vec<Diagnostic>)
    -> (PartyDef, BTreeMap<String, RoleDef>) {
    for l in layers {
        if let Some(b) = l.files.get(&pp("party.toml")) {
            validate::<schema::PartyToml>(&format!("{}:party.toml", l.id), &text_of(b), diags);
        }
    }
    let mut party = PartyDef::default();
    let mut roles = BTreeMap::new();
    let Some(t) = merged else { return (party, roles) };
    let Ok(pt) = toml::Value::Table(t.clone()).try_into::<schema::PartyToml>() else { return (party, roles) };
    if !pt.movement.run_speed.is_finite() || pt.movement.run_speed <= 0.0
        || !pt.movement.sprint_multiplier.is_finite() || pt.movement.sprint_multiplier < 1.0
        || !(pt.movement.run_speed * pt.movement.sprint_multiplier).is_finite()
    {
        diags.push(Diagnostic::error("P011", file, "[movement] requires finite run_speed > 0 and sprint_multiplier >= 1"));
    } else {
        party.movement = pt.movement;
    }
    if let Some(h) = pt.spawn.as_ref().and_then(|s| s.height) {
        party.height = h;
    }
    for (k, r) in &pt.role {
        if xivsim_sim_core::Slot::from_key(k).is_none() {
            diags.push(Diagnostic::error("P011", file, format!("[role.{k}]: not a role key (t1..r2)")));
            continue;
        }
        roles.insert(k.clone(), RoleDef { job: r.job.clone(), player: r.player.clone(), hp: r.hp, mp: r.mp });
        let i = xivsim_sim_core::Slot::from_key(k).map(|s| s.index()).unwrap_or(0);
        if let Some(m) = r.mobility {
            party.mobility[i] = m;
        }
        if let Some(reach) = r.reach {
            if reach < 0.0 {
                diags.push(Diagnostic::error("P011", file, format!("[role.{k}] reach must be >= 0")));
            }
            party.reach[i] = reach;
        }
    }
    let missing: Vec<&str> =
        xivsim_sim_core::Slot::ALL.iter().map(|s| s.key()).filter(|k| !roles.contains_key(*k)).collect();
    if !missing.is_empty() {
        diags.push(Diagnostic::error("P011", file, format!("party.toml after layering lacks roles {missing:?}")));
    }
    (party, roles)
}

fn build_theme(layers: &[&Layer], merged: Option<&toml::Table>, file: &str, diags: &mut Vec<Diagnostic>) -> ThemeDef {
    for l in layers {
        if let Some(b) = l.files.get(&pp("theme.toml")) {
            validate::<schema::ThemeToml>(&format!("{}:theme.toml", l.id), &text_of(b), diags);
        }
    }
    let mut def = ThemeDef::default();
    let Some(t) = merged else { return def };
    let Ok(th) = toml::Value::Table(t.clone()).try_into::<schema::ThemeToml>() else { return def };
    let src = toml::to_string(t).unwrap_or_default();
    for (table, from, to) in [("telegraph", &th.telegraph, &mut def.telegraph), ("npc", &th.npc, &mut def.npc)] {
        for (k, v) in from {
            if v.len() != 4 || v.iter().any(|c| !(0.0..=1.0).contains(c)) {
                diags.push(Diagnostic::error("H001", file, format!("[{table}] {k}: expected 4 components in [0, 1]"))
                    .near(&src, k));
                continue;
            }
            to.insert(k.clone(), [v[0], v[1], v[2], v[3]]);
        }
    }
    def
}

/// `t` multiple of 1/60 s within 1e-9 (T020).
fn on_tick_grid(t: f64) -> bool {
    let k = t * 60.0;
    (k - k.round()).abs() <= 1e-9 * 60.0
}

fn build_phase(i: usize, ph: &schema::PhaseSection, files: &BTreeMap<PackPath, ResolvedFile>, ids: &IdsDef,
    choice_info: &BTreeMap<String, ChoiceInfo>, diags: &mut Vec<Diagnostic>) -> Option<PhaseFiles> {
    let dir = PackPath::new(&ph.dir).map(|p| p.as_str().to_string()).unwrap_or_default();
    let arena = match &ph.arena {
        None => ArenaDef::default(),
        Some(a) => {
            let deathwall = match a.deathwall.as_deref() {
                None | Some("listed_not_counted") => Some(DeathwallMode::ListedNotCounted),
                Some("counted") => Some(DeathwallMode::Counted),
                Some("kill") => Some(DeathwallMode::Kill),
                Some("off") => Some(DeathwallMode::Off),
                Some(_) => None,
            };
            let shape = match (a.shape.as_str(), a.radius, a.half_width) {
                ("circle", Some(r), None) if r.is_finite() && r > 0.0 => Some(ArenaShape::Circle { r }),
                ("square", None, Some(h)) if h.is_finite() && h > 0.0 => Some(ArenaShape::Square { half_width: h }),
                _ => None,
            };
            if shape.is_none() || deathwall.is_none() || a.center.is_some_and(|c| !c.iter().all(|n| n.is_finite())) {
                diags.push(Diagnostic::error("P011", "pack.toml", format!(
                    "phase {}: use a finite center, circle with positive radius or square with positive half_width, deathwall listed_not_counted | counted | kill | off", ph.id)));
            }
            ArenaDef {
                center: a.center.map(|c| Vec2::new(c[0], c[1])).unwrap_or(xivsim_sim_core::geom::CENTER),
                shape: shape.unwrap_or_else(|| ArenaDef::default().shape),
                deathwall: deathwall.unwrap_or(DeathwallMode::ListedNotCounted),
            }
        }
    };
    // params.toml
    let mut params = BTreeMap::new();
    if let Some(f) = PackPath::join(&dir, "params.toml").and_then(|p| files.get(&p)) {
        let file = f.origin();
        if let Some(t) = parse_table(&file, f.text(), diags) {
            for (k, v) in &t {
                match timeline::toml_to_value(v, true) {
                    Ok(val) => {
                        params.insert(k.clone(), val);
                    }
                    Err(e) => diags.push(Diagnostic::error("P011", &file, format!("{k}: {e}")).near(f.text(), k)),
                }
            }
        }
    }
    // scripts
    let mut scripts = Vec::new();
    if let Some(b) = PackPath::join(&dir, "boss.rhai").filter(|p| files.contains_key(p)) {
        scripts.push(b);
    }
    for name in &ph.shared_mechanics {
        let path = PackPath::new(&format!("mechanics/{name}.rhai")).filter(|p| {
            !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                && files.contains_key(p) && !scripts.contains(p)
        });
        if let Some(path) = path {
            scripts.push(path);
        } else {
            diags.push(Diagnostic::error("P011", "pack.toml",
                format!("phase {}: missing, repeated or invalid shared mechanic {name:?} in mechanics/", ph.id)));
        }
    }
    let mech_dir = format!("{dir}/mechanics/");
    let mut mechs: Vec<PackPath> = files
        .keys()
        .filter(|p| p.starts_with(&mech_dir) && p.as_str().ends_with(".rhai") && !p.as_str()[mech_dir.len()..].contains('/'))
        .cloned()
        .collect();
    mechs.sort();
    scripts.extend(mechs);
    // timeline.toml
    let tl_path = PackPath::join(&dir, "timeline.toml")?;
    let Some(f) = files.get(&tl_path) else {
        diags.push(Diagnostic::error("T001", "pack.toml", format!("phase {}: {} is missing", ph.id, tl_path)));
        return None;
    };
    let file = f.origin();
    let src = f.text().to_string();
    let tl: schema::TimelineToml = validate(&file, &src, diags)?;
    let mut starts = Vec::new();
    for (si, s) in tl.start.iter().enumerate() {
        let near = format!("\"{}\"", s.key);
        if si == 0 && s.t != 0.0 {
            diags.push(Diagnostic::error("T001", &file, format!("first [[start]] {:?} must have t = 0.0", s.key)).near(&src, &near));
        }
        if !on_tick_grid(s.t) {
            diags.push(Diagnostic::error("T020", &file, format!("[[start]] {:?}: t = {} is not a multiple of 1/60 s", s.key, s.t)).near(&src, &near));
        }
        let reach = match s.reach.as_deref() {
            None | Some("replay") => StartReach::Replay,
            Some("script") => StartReach::Script,
            Some(r) => {
                diags.push(Diagnostic::error("T001", &file, format!("[[start]] {:?}: unknown reach {r:?}", s.key)).near(&src, &near));
                StartReach::Replay
            }
        };
        if starts.iter().any(|x: &StartPoint| x.key == s.key) {
            diags.push(Diagnostic::error("T001", &file, format!("duplicate [[start]] key {:?}", s.key)).near(&src, &near));
        }
        starts.push(StartPoint { key: s.key.clone(), label: s.label.clone(), t: s.t, reach });
    }
    if starts.is_empty() {
        diags.push(Diagnostic::error("T001", &file, "a phase timeline needs at least one [[start]] (t = 0.0)").at(1, 1));
    }
    let mut mechanics = Vec::new();
    for m in &tl.mechanic {
        let near = format!("\"{}\"", m.key);
        let Some(si) = starts.iter().position(|s| s.key == m.start) else {
            diags.push(Diagnostic::error("T001", &file, format!("[[mechanic]] {:?}: unknown start {:?}", m.key, m.start)).near(&src, &near));
            continue;
        };
        if let Some(end) = m.end {
            if end <= starts[si].t {
                diags.push(Diagnostic::error("T001", &file, format!("[[mechanic]] {:?}: end {end} <= start t {}", m.key, starts[si].t)).near(&src, &near));
            }
            if !on_tick_grid(end) {
                diags.push(Diagnostic::error("T020", &file, format!("[[mechanic]] {:?}: end = {end} is not a multiple of 1/60 s", m.key)).near(&src, &near));
            }
        }
        for c in &m.choices {
            if !choice_info.contains_key(c) {
                diags.push(Diagnostic::error("C001", &file, format!("[[mechanic]] {:?}: unknown choice {c:?}", m.key)).near(&src, c));
            }
        }
        mechanics.push(MechanicDef { key: m.key.clone(), label: m.label.clone(), start: si, end: m.end, choices: m.choices.clone() });
    }
    let ctx = timeline::ExpandCtx { params: &params, ids: &ids.consts, file: &file, src: &src };
    let entries = timeline::expand(&ctx, &tl.entry, EntrySource::Phase, 0, diags);
    let hud_timeline = build_hud_timeline(&dir, files, diags);
    Some(PhaseFiles {
        id: ph.id.clone(),
        index: i as u8,
        dir,
        label: ph.label.clone(),
        pull_offset: ph.pull_offset,
        arena,
        starts,
        mechanics,
        entries,
        params,
        scripts,
        timeline_file: file,
        hud_timeline,
    })
}

/// phases/<p>/hud_timeline.toml (optional): the rows of the HUD Timeline. Errors carry file:line.
fn build_hud_timeline(dir: &str, files: &BTreeMap<PackPath, ResolvedFile>, diags: &mut Vec<Diagnostic>) -> Vec<HudRow> {
    let Some(f) = PackPath::join(dir, "hud_timeline.toml").and_then(|p| files.get(&p)) else { return Vec::new() };
    let file = f.origin();
    let src = f.text().to_string();
    let Some(t) = validate::<schema::HudTimelineToml>(&file, &src, diags) else { return Vec::new() };
    let mut rows = Vec::new();
    for r in &t.row {
        let near = format!("aid = {}", r.aid);
        if !r.t.is_finite() || r.t < 0.0 || !r.cast_s.is_finite() || r.cast_s < 0.0 || r.cast_s > r.t {
            diags.push(Diagnostic::error("H001", &file, format!("row aid = {}: t = {} cast_s = {} (t is the snapshot: 0 <= cast_s <= t)", r.aid, r.t, r.cast_s))
                .near(&src, &near));
            continue;
        }
        if r.aid == 0 {
            diags.push(Diagnostic::error("H001", &file, "row aid = 0".to_string()).near(&src, "aid = 0"));
            continue;
        }
        rows.push(HudRow { t: r.t, aid: r.aid, alt: r.alt.clone(), source: r.source, cast_s: r.cast_s, name: r.name.clone() });
    }
    rows.sort_by(|a, b| a.t.total_cmp(&b.t));
    rows
}

/// What `build_strat` shares between strats: the raw strat files and the strat timelines already expanded.
struct StratCtx {
    raws: BTreeMap<String, strat::RawStrat>,
    /// (strat, phase) -> entries of that strat's own strats/<s>/phases/<p>/timeline.toml (None: no such file)
    own_timeline: BTreeMap<(String, String), Option<Vec<TimelineEntry>>>,
}

impl StratCtx {
    /// Reads the `strat.toml` of every strat declared by pack.toml.
    fn read(manifest: &PackManifest, files: &BTreeMap<PackPath, ResolvedFile>, diags: &mut Vec<Diagnostic>) -> StratCtx {
        let mf = format!("{}:pack.toml", manifest.pack.id);
        let mut raws = BTreeMap::new();
        for s in &manifest.pack.strats {
            let Some(path) = PackPath::new(&format!("strats/{s}/strat.toml")) else { continue };
            let Some(f) = files.get(&path) else {
                diags.push(Diagnostic::error("G001", &mf, format!("strat {s:?}: {path} is missing")));
                continue;
            };
            if let Some(r) = strat::parse_raw(&f.origin(), f.text(), diags) {
                raws.insert(s.clone(), r);
            }
        }
        StratCtx { raws, own_timeline: BTreeMap::new() }
    }

    /// Strats from the root base to `s` (G008 on an unknown or circular base), or None when an error was reported.
    fn chain<'a>(&'a self, s: &str, manifest: &PackManifest, diags: &mut Vec<Diagnostic>) -> Option<Vec<&'a strat::RawStrat>> {
        let mut out: Vec<&strat::RawStrat> = Vec::new();
        let mut cur = self.raws.get(s)?;
        loop {
            if out.iter().any(|r| r.header.key == cur.header.key) {
                diags.push(Diagnostic::error("G008", &cur.file, format!("strat base cycle through {:?}", cur.header.key))
                    .near(&cur.src, "base"));
                return None;
            }
            out.push(cur);
            let Some(b) = &cur.header.base else { break };
            if !manifest.pack.strats.contains(b) {
                diags.push(Diagnostic::error("G008", &cur.file, format!("base {b:?} is not in the pack's `strats`")).near(&cur.src, "base"));
                return None;
            }
            match self.raws.get(b) {
                Some(r) => cur = r,
                None => return None, // its own error (missing / unreadable file) is already reported
            }
        }
        out.reverse();
        Some(out)
    }

    /// Entries of the strat timeline file of (`strat`, `phase`), expanded once.
    fn timeline(&mut self, strat: &str, ph: &PhaseFiles, files: &BTreeMap<PackPath, ResolvedFile>, ids: &IdsDef,
        diags: &mut Vec<Diagnostic>) -> Option<Vec<TimelineEntry>> {
        let key = (strat.to_string(), ph.id.clone());
        if let Some(c) = self.own_timeline.get(&key) {
            return c.clone();
        }
        let mut result = None;
        if let Some(tf) = PackPath::new(&format!("strats/{strat}/phases/{}/timeline.toml", ph.id)).and_then(|p| files.get(&p)) {
            let tfile = tf.origin();
            let tsrc = tf.text().to_string();
            if let Some(t) = validate::<schema::TimelineToml>(&tfile, &tsrc, diags) {
                if !t.start.is_empty() || !t.mechanic.is_empty() {
                    diags.push(Diagnostic::error("T001", &tfile, "a strat timeline holds [[entry]] only").at(1, 1));
                }
                let ctx = timeline::ExpandCtx { params: &ph.params, ids: &ids.consts, file: &tfile, src: &tsrc };
                result = Some(timeline::expand(&ctx, &t.entry, EntrySource::Strat, 0, diags));
            }
        }
        self.own_timeline.insert(key, result.clone());
        result
    }
}

fn build_strat(s: &str, ctx: &mut StratCtx, manifest: &PackManifest, phases: &[PhaseFiles],
    files: &BTreeMap<PackPath, ResolvedFile>, ids: &IdsDef, diags: &mut Vec<Diagnostic>) -> Option<StratDef> {
    let chain = ctx.chain(s, manifest, diags)?;
    let chain_keys: Vec<String> = chain.iter().map(|r| r.header.key.clone()).collect();
    let raw = *chain.last()?;
    let (file, src) = (raw.file.clone(), raw.src.clone());
    let params_of = |p: &str| phases.iter().find(|x| x.id == p).map(|x| x.params.clone());
    let mut sd = strat::resolve(&chain, &params_of, diags);
    drop(chain);
    if sd.key != s {
        diags.push(Diagnostic::error("G001", &file, format!("[strat].key {:?} differs from the folder {s:?}", sd.key)).near(&src, "key"));
    }
    // phases named by a strat file of the chain must be phases of the pack
    let named: BTreeSet<String> =
        sd.per_phase.keys().cloned().chain(sd.phases.iter().cloned()).collect();
    for p in &named {
        if !phases.iter().any(|x| &x.id == p) {
            let (what, needle) = if sd.phases.contains(p) { ("phases: ", "phases".to_string()) } else { ("", format!("[{p}")) };
            diags.push(Diagnostic::error("G001", &file, format!("{what}{p:?}: not a phase of pack.toml")).near(&src, &needle));
        }
    }
    for ph in phases {
        // bot scripts: every strat of the chain that has a file for the phase, root base first
        let mut files_of_phase = Vec::new();
        for k in &chain_keys {
            if let Some(bots) = PackPath::new(&format!("strats/{k}/bots/{}.rhai", ph.id)).filter(|b| files.contains_key(b)) {
                if k == s {
                    sd.bots.insert(ph.id.clone(), bots.clone());
                }
                files_of_phase.push((k.clone(), bots));
            }
        }
        if files_of_phase.is_empty() && sd.phases.contains(&ph.id) {
            diags.push(Diagnostic::warn("G002", &file, format!("phase {} has no strats/{s}/bots/{}.rhai", ph.id, ph.id)));
        }
        if !files_of_phase.is_empty() {
            sd.bot_chain.insert(ph.id.clone(), files_of_phase);
        }
        // strat timeline: this strat's own file, else the nearest base's (whole file, 03 §3.8.1)
        let mut tl_defs = Vec::new();
        let mut effective = None;
        for (i, k) in chain_keys.iter().enumerate() {
            if let Some(e) = ctx.timeline(k, ph, files, ids, diags) {
                tl_defs.push(i);
                effective = Some(e);
            }
        }
        if let Some(e) = effective {
            sd.timeline.insert(ph.id.clone(), e);
            sd.origins.push(strat::KeyOrigin {
                phase: ph.id.clone(),
                kind: strat::KeyKind::Timeline,
                name: "timeline".to_string(),
                origin: strat::origin_of(&tl_defs, &chain_keys),
            });
        }
        if let Some(sp) = sd.per_phase.get(&ph.id) {
            // G005: `on` must be called by an entry of the phase (or of this strat's timeline)
            for st in &sp.steps {
                let called = ph.entries.iter().any(|e| e.call == st.on)
                    || sd.timeline.get(&ph.id).is_some_and(|v| v.iter().any(|e| e.call == st.on));
                if !called {
                    diags.push(Diagnostic::error("G005", &file, format!("[[{}.step]] on {:?}: no timeline entry calls it", ph.id, st.on))
                        .near(&src, &format!("\"{}\"", st.on)));
                }
            }
            // G009: a guide step's mechanic is a [[mechanic]] of the phase
            for g in &sp.guide {
                if let Some(m) = &g.mechanic {
                    if !ph.mechanics.iter().any(|x| &x.key == m) {
                        diags.push(Diagnostic::error("G009", &file, format!(
                            "[[{}.guide]] {:?}: mechanic {m:?} is not a [[mechanic]] of phase {}", ph.id, g.id, ph.id)).near(&src, m));
                    }
                }
            }
        }
    }
    sd.origins.sort_by(|a, b| (&a.phase, a.kind, &a.name).cmp(&(&b.phase, b.kind, &b.name)));
    // `shared` names key paths that exist
    for p in &sd.shared {
        // function keys (`p2.functions.setup`) are known to sim-script only
        if !p.contains(".functions.") && !sd.origins.iter().any(|o| &o.path() == p) {
            diags.push(Diagnostic::warn("G008", &file, format!("[strat].shared: {p:?} is not a key of this strat or of its bases"))
                .near(&src, "shared"));
        }
    }
    Some(sd)
}

// ---------------------------------------------------------------------------------------------------------------------
// Pack API
// ---------------------------------------------------------------------------------------------------------------------

impl Pack {
    pub fn id(&self) -> &str {
        &self.manifest.pack.id
    }

    /// Does this pack follow the rules that appeared in sim version `since` (`[pack].engine_best` at least that)?
    pub fn declares_at_least(&self, since: &str) -> bool {
        gate::declares_at_least(self.manifest.pack.engine_best.as_deref(), since)
    }

    /// Is the pack made for a sim newer than this one (`engine_best` above [`SIM_VERSION`], P022)?
    pub fn declares_newer_than_sim(&self) -> bool {
        let sim = semver::Version::parse(SIM_VERSION).ok();
        let best = self.manifest.pack.engine_best.as_deref().and_then(|b| semver::Version::parse(b.trim()).ok());
        matches!((best, sim), (Some(b), Some(s)) if b > s)
    }

    /// Turns into warnings the errors of the check rules that appeared after this pack was written ([`RULES_SINCE`]):
    /// a pack that does not declare `engine_best` at the version of the rule keeps working (two-way compatibility).
    pub fn relax(&self, diags: &mut [Diagnostic]) {
        for d in diags.iter_mut().filter(|d| d.is_error()) {
            if let Some((_, since)) = RULES_SINCE.iter().find(|(c, _)| *c == d.code) {
                if !self.declares_at_least(since) {
                    d.severity = diag::Severity::Warn;
                    d.message = format!("{} (a warning: this pack does not declare engine_best >= {since})", d.message);
                }
            }
        }
    }

    pub fn file(&self, path: &str) -> Option<&ResolvedFile> {
        PackPath::new(path).and_then(|p| self.files.get(&p))
    }

    pub fn phase(&self, id: &str) -> Option<&PhaseFiles> {
        self.phases.iter().find(|p| p.id == id)
    }

    /// The strat used for `phase`: `strat` when it lists the phase, else `default_strat` (03 §3.8).
    pub fn strat_for_phase(&self, strat: &str, phase: &str) -> Option<&StratDef> {
        let s = self.strats.get(strat)?;
        if s.phases.is_empty() || s.phases.iter().any(|p| p == phase) {
            return Some(s);
        }
        self.manifest.pack.default_strat.as_ref().and_then(|d| self.strats.get(d)).or(Some(s))
    }

    /// Static data of a run with `strat` (01 §4.1): phase timelines + strat timelines sorted.
    pub fn run_defs(&self, strat: &str) -> Result<RunDefs, Vec<Diagnostic>> {
        if !self.strats.contains_key(strat) && !(self.strats.is_empty() && strat.is_empty()) {
            return Err(vec![Diagnostic::error("G001", format!("{}:pack.toml", self.id()),
                format!("unknown strat {strat:?} (known: {:?})", self.strats.keys().collect::<Vec<_>>()))]);
        }
        let mut phases = Vec::new();
        for p in &self.phases {
            let mut entries = p.entries.clone();
            if let Some(sd) = self.strat_for_phase(strat, &p.id) {
                if let Some(extra) = sd.timeline.get(&p.id) {
                    entries.extend(extra.iter().cloned());
                }
            }
            sort_entries(&mut entries);
            phases.push(PhaseDef {
                id: p.id.clone(),
                index: p.index,
                pull_offset: p.pull_offset,
                arena: p.arena,
                starts: p.starts.clone(),
                mechanics: p.mechanics.clone(),
                entries,
            });
        }
        Ok(RunDefs {
            pack_id: self.id().to_string(),
            logic_hash: self.logic_hash,
            arena: self.phases.first().map(|p| p.arena).unwrap_or_default(),
            phases,
            choices: self.choices.clone(),
            npc_defs: self.ids.npcs.clone(),
            status_defs: {
                // each action's status, named by the action key (R7), unless ids.toml declares it
                let mut s = self.ids.statuses.clone();
                for a in &self.manifest.action {
                    s.entry(a.key.clone()).or_insert(xivsim_sim_core::StatusDef { ids: vec![a.status], stackable: false });
                }
                s
            },
            player_hitbox: xivsim_sim_core::geom::PLAYER_HITBOX,
            party: self.party,
            aggro: self
                .manifest
                .aggro
                .as_ref()
                .map(|a| xivsim_sim_core::AggroDef { speed: a.speed, melee_gap: a.melee_gap })
                .unwrap_or_default(),
            actions: self.run_actions(),
            role_actions: self.role_actions(),
            jobs: self.job_kits(),
            hp_curves: self.hp_curves.clone(),
            hp_gaps: self.hp_gaps.clone(),
            options: self.manifest.option.iter().filter_map(|o| {
                Some(xivsim_sim_core::PackOptionDef {
                    id: o.id.clone(),
                    label: o.label.clone(),
                    description: o.description.clone(),
                    category: o.category.clone(),
                    default: option_value(&o.kind, &o.default)?,
                })
            }).collect(),
        })
    }

    /// All distinct MT/OT pairs supported by this pack, with party.toml's default first.
    pub fn tank_pairs(&self) -> Vec<[String; 2]> {
        let mut jobs = Vec::new();
        for action in self.manifest.action.iter().filter(|a| a.effect == "invulnerability") {
            for job in &action.jobs {
                if !jobs.contains(job) {
                    jobs.push(job.clone());
                }
            }
        }
        let mut pairs = Vec::new();
        for mt in &jobs {
            for ot in &jobs {
                if mt != ot {
                    pairs.push([mt.clone(), ot.clone()]);
                }
            }
        }
        let default = ["t1", "t2"].map(|slot| self.party_roles.get(slot).and_then(|r| r.job.as_ref()));
        if let Some(i) = pairs.iter().position(|[mt, ot]| [Some(mt), Some(ot)] == default) {
            pairs.swap(0, i);
            pairs
        } else {
            Vec::new()
        }
    }

    fn run_actions(&self) -> Vec<xivsim_sim_core::ActionDef> {
        self.manifest
            .action
            .iter()
            .filter_map(|a| {
                Some(xivsim_sim_core::ActionDef {
                    key: a.key.clone(),
                    id: a.id,
                    status: a.status,
                    duration: a.duration,
                    recast: a.recast,
                    effect: action_effect(a, &self.manifest.phase).ok()?,
                })
            })
            .collect()
    }

    /// Layered resolution of a game path (relative to `game/`): the fight layer first, then the base (03 §4).
    pub fn resolve_game_path(&self, game_path: &str) -> Option<(String, PackPath)> {
        let p = PackPath::new(&format!("game/{game_path}"))?;
        self.layer_paths.iter().rev().find(|(_, all)| all.contains(&p)).map(|(l, _)| (l.clone(), p.clone()))
    }

    /// True when some layer has game files besides `game/index.toml` (A001 / A002).
    pub fn has_game_files(&self) -> bool {
        // the indexes and the list of files to extract only name game files
        const LISTS: [&str; 3] = ["game/index.toml", "game/ui_index.toml", extracted::MANIFEST];
        self.layer_paths.iter().any(|(_, all)| all.iter().any(|p| p.starts_with("game/") && !LISTS.contains(&p.as_str())))
    }

    pub fn has_players(&self) -> bool {
        self.layer_paths.iter().any(|(_, all)| all.iter().any(|p| p.starts_with("players/")))
    }

    /// Static checks of 03 §5 (P, I, C, T, G, L, H, A codes); S* are in `sim-script`, R* in `cli`.
    pub fn check_static(&self) -> Vec<Diagnostic> {
        check::check_static(self)
    }

    /// `(path, layer)` of every logic file (`cli check --show-sources`).
    pub fn sources(&self) -> impl Iterator<Item = (&PackPath, &str)> {
        self.files.iter().map(|(p, f)| (p, f.layer.as_str()))
    }

    /// Hex form of the logic hash.
    pub fn logic_hash_hex(&self) -> String {
        self.logic_hash.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// pack.toml `[[action]] effect` (R7).
fn action_effect(a: &schema::ActionSection, phases: &[schema::PhaseSection]) -> Result<xivsim_sim_core::ActionEffectKind, String> {
    use xivsim_sim_core::{fire_tick, ActionEffectKind as Effect};
    if a.window.is_some() && !matches!(a.effect.as_str(), "tank_limit_break" | "ground_limit_break") {
        return Err("window requires a limit break effect".into());
    }
    if a.ground.is_some() && a.effect != "ground_limit_break" {
        return Err("ground targeting requires effect ground_limit_break".into());
    }
    match a.effect.as_str() {
        "knockback_immunity" => Ok(Effect::KnockbackImmunity),
        "sprint" => Ok(Effect::Sprint),
        "provoke" => Ok(Effect::Provoke),
        "shirk" => Ok(Effect::Shirk),
        "invulnerability" => Ok(Effect::Invulnerability),
        "tank_limit_break" | "ground_limit_break" => {
            let w = a.window.as_ref().ok_or("limit break requires a window")?;
            let phase = phases.iter().position(|p| p.id == w.phase).and_then(|i| u8::try_from(i).ok())
                .ok_or_else(|| format!("unknown limit break phase {:?}", w.phase))?;
            let (from, until) = (fire_tick(w.from), fire_tick(w.until));
            if !w.from.is_finite() || !w.until.is_finite() || w.from < 0.0 || from >= until {
                return Err("invalid limit break window, expected 0 <= from < until in phase seconds".into());
            }
            if !a.duration.is_finite() || a.duration <= 0.0 || !a.recast.is_finite() || a.recast < 0.0 {
                return Err("invalid limit break duration or recast".into());
            }
            if a.effect == "ground_limit_break" {
                let g = a.ground.as_ref().ok_or("ground_limit_break requires ground targeting")?;
                if g.range == 0 || g.radius == 0 || !g.resolve.is_finite() || g.resolve <= 0.0 || g.resolve > a.duration {
                    return Err("invalid ground action range, radius or resolution time".into());
                }
                return Ok(Effect::GroundLimitBreak {
                    phase, from, until, range: g.range, radius: g.radius, resolve_ticks: fire_tick(g.resolve).max(1),
                });
            }
            if a.status == 0 {
                return Err("invalid tank limit break status".into());
            }
            Ok(Effect::TankLimitBreak { phase, from, until })
        }
        other => Err(format!("unknown effect {other:?} (knockback_immunity, sprint, provoke, shirk, invulnerability, tank_limit_break, ground_limit_break)")),
    }
}

/// pack.toml `[[option]]` value (R9): `type = "bool"` with a boolean default.
fn option_value(kind: &str, v: &toml::Value) -> Option<xivsim_sim_core::OptionValue> {
    match (kind, v) {
        ("bool", toml::Value::Boolean(b)) => Some(xivsim_sim_core::OptionValue::Bool(*b)),
        _ => None,
    }
}

/// hp.toml `[curve.<key>]` (R8): checkpoints (exactly one of `t`, `entry`, `at`), requirements, npc definition.
fn build_hp_curve(key: &str, c: &schema::HpCurveToml, ids: &IdsDef) -> Result<xivsim_sim_core::HpCurveDef, String> {
    use xivsim_sim_core::{HpAt, HpPointDef, HpRequireDef, HpWhen};
    if let Some(n) = &c.npc {
        if !ids.npcs.contains_key(n) {
            return Err(format!("npc {n:?} is not an ids.toml [npc.*] definition"));
        }
    }
    if c.points.is_empty() {
        return Err("no checkpoint".into());
    }
    let mut points = Vec::new();
    for (i, p) in c.points.iter().enumerate() {
        if !(0.0..=100.0).contains(&p.hp) {
            return Err(format!("point {}: hp {} out of 0..100", i + 1, p.hp));
        }
        let at = match (&p.t, &p.entry, p.at.as_deref()) {
            (Some(t), None, None) if *t >= 0.0 => HpAt::T(*t),
            (None, Some(e), None) => HpAt::Entry { call: e.clone(), n: p.n.unwrap_or(1).max(1), offset: p.offset.unwrap_or(0.0) },
            (None, None, Some("spawn")) => HpAt::Spawn,
            (None, None, Some("phase_end")) => HpAt::PhaseEnd,
            _ => return Err(format!("point {}: give exactly one of t (>= 0), entry, at = \"spawn\" | \"phase_end\"", i + 1)),
        };
        if (p.n.is_some() || p.offset.is_some()) && p.entry.is_none() {
            return Err(format!("point {}: n / offset need entry", i + 1));
        }
        points.push(HpPointDef { at, hp: p.hp });
    }
    let mut require = Vec::new();
    for r in &c.require {
        let when = match r.when.as_str() {
            "remove" => HpWhen::Remove,
            w => return Err(format!("require: when {w:?} is not \"remove\"")),
        };
        require.push(HpRequireDef { when, at_most: r.at_most, fail: r.fail.clone() });
    }
    Ok(xivsim_sim_core::HpCurveDef {
        key: key.to_string(),
        npc: c.npc.clone(),
        phase: c.phase.clone(),
        npc_key: c.key.clone(),
        max_hp: c.max_hp,
        points,
        require,
    })
}
