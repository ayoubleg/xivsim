//! The personal looks of the players, shared through the session (docs/tech/skin-share.md sections 8 to 13).
//!
//! A player who sits with an appearance of the library announces it (`SkinMsg::Announce`: the manifest, the game files it is made of by path
//! and SHA-256, and the index of the look as its description) and sends to the cache server only the files it lacks. Each other player
//! resolves the files at home first (installed game, `packs/*/game`, its cache of received files: path AND hash must agree), asks the
//! server for the rest, checks every file (`guard::check_file` with the bounded readers of `xivformats`), and only then draws the look on
//! that player's seat, assembled by the very code that draws the local player's own (`actors::Models::set_figure`, the index of the
//! look). Until then, and whenever anything fails, the seat keeps the role's default character: nothing is ever shown half-loaded.
//!
//! All the work is on worker threads (native) or stepped per frame (page); this file is the glue on the main thread.
//!
//! The page receives and draws the looks of the others; sending a look is native only (the local look is read from the game folder).
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

pub mod analyze;
#[cfg(not(target_arch = "wasm32"))]
pub mod folder;
pub mod jobs;
pub mod layers;
pub mod net;
#[cfg(test)]
mod robust_tests;

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use bevy::prelude::*;
use xivsim_render::model::load::FileReader;
use xivsim_session::ClientStatus;
use xivsim_sim_core::Slot;
use xivsim_skinshare::guard::{check_announced, Reason, Verdict};
use xivsim_skinshare::http::HttpSkin;
use xivsim_skinshare::{AppearanceKind, FileSource, Hash, Limits, LruCache, Manifest, SkinMsg, TransferState};

use super::actors::index::{GameIndex, ModelKey};
use super::actors::Models;
use super::solo::Solo;
use crate::shell::FightApp;
#[cfg(test)]
mod jobs_tests;
use jobs::{DlJob, DlOutcome, DlShared, Runner, UpJob, UpOutcome, UpShared};
use layers::{Cache, Layers};

/// The key the index of a look is written under by whoever shares it (`chara::CHARA_OID`); the receiver puts it under its own.
pub const LOOK_KEY: u32 = u32::MAX - 1;

/// Seconds the model of the local figure must have stopped reading files before its manifest is made (the files it read are the manifest).
const SETTLE_S: f64 = 1.5;

#[cfg(not(target_arch = "wasm32"))]
type Http = net::NativeHttp;
#[cfg(target_arch = "wasm32")]
type Http = net::WebHttp;

/// The index of a received look: its description, parsed, with the look under `oid`. A description that holds anything but the one
/// character entry and the race table is refused; every path it names is read through the manifest, so it reaches nothing else.
#[cfg(test)]
pub fn figure_index(description: &str, oid: u32) -> Result<GameIndex, String> {
    figure_index_with(description, oid, false)
}

/// Does the index of a look carry the 8.0 settings (bytes 26..55 of its customisation: byte 26 set)? The look was drawn on the 8.0 source.
pub fn description_is_8_0(description: &str) -> bool {
    let Ok(root) = toml::from_str::<toml::Table>(description) else { return false };
    root.get("npc").and_then(|n| n.as_table()).into_iter().flat_map(|n| n.values()).any(|e| {
        let c = e.get("customize").and_then(|c| c.as_table());
        xivsim_xivformats::chara_ext::bytes_from_columns(|k| c.and_then(|c| c.get(k)).and_then(|v| v.as_integer())).is_some()
    })
}

/// [`figure_index`]; `first_26_only` = the fallback of an 8.0 appearance whose 8.0 files nobody could give: the extension bytes
/// are dropped, which is what `xivformats::chara_legacy::first_26_only` does (the saved appearance is not touched).
pub fn figure_index_with(description: &str, oid: u32, first_26_only: bool) -> Result<GameIndex, String> {
    let mut root: toml::Table = toml::from_str(description).map_err(|e| format!("description: {e}"))?;
    // `motion_attach`: the idle attach bytes the resolver of a look adds to its index (`chara::add_motion_attach`, weapons at rest)
    if root.keys().any(|k| k != "npc" && k != "race" && k != "motion_attach") {
        return Err("description: unexpected section".into());
    }
    let npc = root.get_mut("npc").and_then(|v| v.as_table_mut()).ok_or("description: no character")?;
    let look = match npc.remove(&LOOK_KEY.to_string()) {
        Some(l) if npc.is_empty() => l,
        _ => return Err("description: not exactly one character".into()),
    };
    let mut look = look;
    if first_26_only {
        if let Some(c) = look.get_mut("customize").and_then(|c| c.as_table_mut()) {
            for k in xivsim_xivformats::chara_ext::COLUMNS {
                c.remove(k);
            }
        }
    }
    npc.insert(oid.to_string(), look);
    Ok(GameIndex::from_root(root))
}

/// Which look each seat shows (the figures of the players that share one, complete and checked). Read by `actors::attach_models`.
#[derive(Resource, Default)]
pub struct SeatLooks {
    by_seat: BTreeMap<Slot, ModelKey>,
    /// the default players drawn by the assembler (`actors::assembled_party`), under the shared looks
    party: BTreeMap<Slot, ModelKey>,
    /// the assembled default players are being prepared: the seats show nothing yet (not the exports they would then replace)
    party_pending: bool,
}

impl SeatLooks {
    /// The assembled default players are on their way (`true`) or settled (`false`, mounted or given up).
    pub fn set_party_pending(&mut self, pending: bool) {
        self.party_pending = pending;
    }

    /// The assembled default players are on their way: a seat without a figure waits instead of loading its export.
    pub fn party_pending(&self) -> bool {
        self.party_pending
    }

    /// The model of the look a seat shows (a shared look: an assembled figure or a converted skin; else the assembled default player).
    pub fn key_of(&self, s: Slot) -> Option<ModelKey> {
        self.by_seat.get(&s).or_else(|| self.party.get(&s)).cloned()
    }

    /// Sets (or clears) the assembled default player of a seat.
    pub fn set_party(&mut self, s: Slot, key: Option<ModelKey>) {
        match key {
            Some(k) => self.party.insert(s, k),
            None => self.party.remove(&s),
        };
    }
}

/// How far a transfer line has got, for the interface.
#[derive(Clone, Debug, PartialEq)]
pub enum LineEnd {
    Running,
    /// complete and checked: drawn
    Shown,
    /// refused (a file did not conform, or the server could not give it)
    Refused,
    /// the look could not be received (the transfer failed, a file did not conform, a reader gave up): the role's character stays
    /// on screen and the interface says so
    Failed,
}

/// One line of the interface: the upload of the local look, or the download of another player's.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// nickname of the player the look belongs to (empty = the local player)
    pub who: String,
    pub upload: bool,
    pub state: TransferState,
    pub end: LineEnd,
    pub files_done: u32,
    pub files_total: u32,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// files found at home (no request)
    pub at_home: u32,
    /// files asked of the player who owns the look, not here yet (a download waiting for the deposit, `Resend`)
    pub waiting: u32,
    /// the mounted pack is being looked through: (files asked about, files in all); the page only
    pub searching: Option<(u32, u32)>,
}

/// A report of a player who refused somebody's look, for the host.
#[derive(Clone, Debug, PartialEq)]
pub struct FlagLine {
    pub reporter: String,
    pub player: String,
    pub reason: Reason,
}

#[derive(Resource, Default, Clone, PartialEq)]
pub struct SkinStatus {
    pub lines: Vec<Line>,
    pub flags: Vec<FlagLine>,
    /// the local look is not shared, and why (a converted skin whose author did not allow it)
    pub local_only: Option<String>,
    /// the type of the local player's own look, once announced
    pub mine: Option<AppearanceKind>,
    /// the type each other player announced (nickname), seen by every player and so by the host
    pub kinds: Vec<(String, AppearanceKind)>,
}

// ---- the sender ---------------------------------------------------------------------------------------------------------------

type Inbox<T> = Arc<std::sync::Mutex<Option<T>>>;

/// What the build thread brings back.
enum Made {
    /// the game files of the local figure (or a converted skin that may be shared)
    /// (+ the announced type, and the files of the 8.0 pack that this player does not send)
    Share(Manifest, Arc<dyn FileSource + Send + Sync>, AppearanceKind, Vec<Hash>),
    /// stays on this machine
    Local(String),
    Error(String),
}

struct Upload {
    shared: Arc<UpShared>,
    /// lazy deposit: the files this run was asked for (empty for an eager run)
    of: std::collections::BTreeSet<Hash>,
    #[allow(dead_code)] // the page steps it
    runner: Runner,
}

impl Drop for Upload {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }
}

enum Sender {
    Idle { reads: u64, since: f64 },
    Building(Inbox<Made>),
    /// `lazy` (an appearance made of the game's files): nothing is deposited at the announcement, only the files a receiver could not
    /// get at home or from a hosted pack and asked for with `Resend` (`pending`). A converted skin has no other source: it is sent whole.
    Ready { manifest: Manifest, src: Arc<dyn FileSource + Send + Sync>, kind: AppearanceKind, sourced: Vec<Hash>, for_client: u32, announced: bool, upload: Option<Upload>, uploaded: bool, lazy: bool, pending: std::collections::BTreeSet<Hash> },
    /// nothing to share (no look, not allowed, refused): idle for good until the next fight
    Off,
}

impl Default for Sender {
    fn default() -> Sender {
        Sender::Idle { reads: 0, since: 0.0 }
    }
}

// ---- the receivers --------------------------------------------------------------------------------------------------------------

struct Download {
    id: Hash,
    oid: u32,
    kind: AppearanceKind,
    shared: Arc<DlShared>,
    #[allow(dead_code)]
    runner: Runner,
    /// the figure was mounted on the models
    mounted: bool,
    /// the model the look is mounted as: a figure of the key `oid`, or a converted skin (`skin-<oid>`)
    key: Option<ModelKey>,
    ended: LineEnd,
    asked_again: f64,
    logged: f64,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }
}

struct Cfg {
    server: String,
    player: String,
    code: String,
    cache: Cache,
    layers: Arc<Layers>,
}

#[derive(Resource, Default)]
pub struct Share {
    cfg: Option<Cfg>,
    /// the session has no cache server to speak to (solo fight, no session code)
    off: bool,
    sender: Sender,
    inc: BTreeMap<u32, Download>,
    next_oid: u32,
    last_logged_up: f64,
    /// the type each other player announced (kept also for a type this program cannot draw)
    kinds: BTreeMap<u32, AppearanceKind>,
}

/// The fight is rebuilt: the shared looks go with the models they were mounted on, the session announces again.
pub fn reset(world: &mut World) {
    super::reset_resource::<Share>(world);
    super::reset_resource::<SeatLooks>(world);
    super::reset_resource::<SkinStatus>(world);
}

pub struct SkinSharePlugin;

impl Plugin for SkinSharePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SeatLooks>().init_resource::<SkinStatus>().init_resource::<Share>().fight_update(|| skin_step.after(super::session_step).before(super::actors::attach_models));
    }
}

/// The installation id: 16 hex digits drawn once and kept next to the library (stable per installation, not an identity).
#[cfg(not(target_arch = "wasm32"))]
fn data_dir() -> std::path::PathBuf {
    super::actors::appearance_store::default_dir().parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

fn player_id() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let file = data_dir().join("skin-player");
        if let Some(s) = std::fs::read_to_string(&file).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())) {
            return s;
        }
        let seed = format!("{:?}{}{}", std::time::SystemTime::now(), std::process::id(), file.display());
        let id = Hash::of(seed.as_bytes()).hex()[..16].to_string();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(".")));
        let _ = std::fs::write(&file, &id);
        id
    }
    #[cfg(target_arch = "wasm32")]
    {
        let seed = format!("{}{}", js_sys::Date::now(), js_sys::Math::random());
        Hash::of(seed.as_bytes()).hex()[..16].to_string()
    }
}

fn build_cfg(solo: &Solo, settings: &crate::ui::settings::UiSettings, opts: &super::Opts) -> Option<Cfg> {
    let net = solo.net.as_ref()?;
    let server = net::server_of(&net.server);
    #[cfg(not(target_arch = "wasm32"))]
    let (cache, layers) = {
        let dir = data_dir().join("skin-cache");
        let store = layers::Store::open(&dir).map_err(|e| warn!("XIVSIM_SKIN cache folder: {e}")).ok()?;
        let cache: Cache = Arc::new(std::sync::Mutex::new(LruCache::open(store, xivsim_skinshare::LOCAL_CAP_DEFAULT)));
        let mut layers = Layers::default();
        // order of resolution (docs/tech/skin-share.md section 16): 1 the packs, 2 the installed game, 3 (not a layer) the shared files
        let packs = std::path::Path::new(&opts.0.pack).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let packs = if packs.as_os_str().is_empty() { std::path::PathBuf::from(".") } else { packs };
        for (label, l) in layers::pack_game_folders(&packs) {
            layers.list.push((label, Box::new(l)));
        }
        if let Some(g) = super::actors::local_look::game_dir(settings) {
            let overlay = super::actors::local_look::game_overlay(settings);
            let open = super::actors::chara::GameDir::open_layered(&g, overlay.as_deref()).or_else(|_| super::actors::chara::GameDir::open_layered(&g, None));
            match open {
                Ok(d) => layers.list.push(("game".to_string(), Box::new(layers::GameLayer(d)))),
                Err(e) => warn!("XIVSIM_SKIN game folder not usable as a layer: {e:?}"),
            }
        }
        (cache, Arc::new(layers))
    };
    #[cfg(target_arch = "wasm32")]
    let (cache, layers) = {
        let _ = (settings, opts);
        let cache: Cache = Arc::new(std::sync::Mutex::new(LruCache::open(layers::Store::default(), 256 << 20)));
        (cache, Arc::new(Layers::default()))
    };
    info!("XIVSIM_SKIN ready: layers [{}]", layers.list.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>().join(", "));
    Some(Cfg { server, player: player_id(), code: net.code.clone(), cache, layers })
}

fn http_for(cfg: &Cfg) -> HttpSkin<Http> {
    #[cfg(not(target_arch = "wasm32"))]
    let h = net::NativeHttp { server: cfg.server.clone() };
    #[cfg(target_arch = "wasm32")]
    let h = net::WebHttp::new(cfg.server.clone());
    HttpSkin::new(h, &cfg.code, &cfg.player)
}

/// The pack mounted in the page, as a reader of `game/<path>` (rank 1 of the resolution in the browser, which cannot read a pack
/// synchronously). Natively the packs are layers (`packs/*/game`), not this.
fn mounted_pack(models: &Models) -> Option<Arc<dyn FileReader>> {
    #[cfg(target_arch = "wasm32")]
    {
        models.pack_reader()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = models;
        None
    }
}

fn short(h: &Hash) -> String {
    h.hex()[..8].to_string()
}

/// The look of a player that leaves, is cleared or changes: its model and files go.
fn unmount(models: &mut Models, d: &Download) {
    match &d.key {
        Some(ModelKey::Player(k)) => models.drop_skin(k),
        Some(ModelKey::Npc(o)) => models.drop_figure(*o),
        _ => {}
    }
}

// ---- the local look: its manifest (native) -------------------------------------------------------------------------------------

/// The manifest of the local player's converted skin folder: the second profile, checked as the others will check it (profile of every
/// file, caps of the load). Shared only when its author allowed it.
#[cfg(not(target_arch = "wasm32"))]
fn make_skin_folder(folder: std::path::PathBuf) -> Made {
    match folder::check_folder(&folder) {
        Err(e) => Made::Error(format!("the skin folder is not usable: {e}")),
        // the author's permission first: without it nothing is announced, nothing is sent
        Ok(c) => match c.sharing {
            Ok(()) => Made::Share(c.manifest, c.src, AppearanceKind::ConvertedSkin { format: xivsim_skinshare::manifest::SKIN_FORMAT }, Vec::new()),
            Err(why) => Made::Local(why.to_string()),
        },
    }
}

/// The manifest of the local figure: the files its model read, from the game folder.
#[cfg(not(target_arch = "wasm32"))]
fn make_game_look(paths: Vec<String>, description: String, game: String, overlay: Option<String>, layers: Arc<Layers>) -> Made {
    let dir = match super::actors::chara::GameDir::open_layered(&game, overlay.as_deref()).or_else(|_| super::actors::chara::GameDir::open_layered(&game, None)) {
        Ok(d) => d,
        Err(e) => return Made::Error(format!("game folder: {e:?}")),
    };
    let src = layers::GameLayer(dir);
    let roots: Vec<String> = paths.into_iter().filter(|p| xivsim_skinshare::valid_path(p) && src.read(p).is_some()).collect();
    // an 8.0 appearance listed more than the equipment: every file the assembler read is in `roots`, the ones of the 8.0 source too
    // (they come through the same reader), so the manifest names them all; the receivers that lack them ask the server.
    let lim = Limits::default().for_kind(AppearanceKind::Game80);
    let built = match xivsim_skinshare::build_manifest(description.clone(), &roots, &src, &|_, _| Vec::new(), &lim) {
        Ok(b) => b,
        Err(e) => return Made::Error(format!("manifest: {e}")),
    };
    let manifest = built.manifest;
    // the files this player's copy of the 8.0 pack holds (same path, same bytes): they are served from the pack the server hosts, never sent
    let pack = layers.list.iter().find(|(l, _)| l == layers::PACK_8_0_LAYER).map(|(_, l)| l);
    let sourced: Vec<Hash> = pack
        .map(|p| manifest.files.iter().filter(|f| p.read(&f.path).is_some_and(|b| Hash::of(&b) == f.sha256)).map(|f| f.sha256).collect::<std::collections::BTreeSet<_>>().into_iter().collect())
        .unwrap_or_default();
    // the type: the generation of the library's active appearance (`Appearance::generation`), 8.0 only when it was really drawn on the 8.0 source
    let generation = super::actors::appearance_store::open_default().ok().and_then(|l| l.active().map(|a| a.generation()));
    let drawn_8_0 = description_is_8_0(&description);
    let kind = match (generation, drawn_8_0) {
        (Some(xivsim_xivformats::chara_legacy::Generation::V8), true) => AppearanceKind::Game80,
        (Some(xivsim_xivformats::chara_legacy::Generation::V8), false) => {
            info!("XIVSIM_SKIN note {}: announced as the current game's appearance", xivsim_xivformats::chara_legacy::FALLBACK_NOTE);
            AppearanceKind::Game26
        }
        _ => AppearanceKind::Game26,
    };
    Made::Share(manifest, Arc::new(src), kind, sourced)
}

/// What a manifest is made of, for the journal: files and bytes in all, from the 8.0 pack, the `.shpk` among them.
fn breakdown(m: &Manifest, sourced: &[Hash]) -> String {
    let from_pack = |f: &&xivsim_skinshare::ManifestFile| sourced.contains(&f.sha256);
    let (n, b) = m.files.iter().filter(from_pack).fold((0usize, 0u64), |a, f| (a.0 + 1, a.1 + f.size as u64));
    let (sn, sb) = m.files.iter().filter(|f| f.path.ends_with(".shpk")).fold((0usize, 0u64), |a, f| (a.0 + 1, a.1 + f.size as u64));
    format!("{} files {} bytes; from the 8.0 pack {n} files {b} bytes; shaders (.shpk) {sn} files {sb} bytes", m.files.len(), m.total_bytes())
}

// ---- the system ---------------------------------------------------------------------------------------------------------------

fn line_of(who: String, upload: bool, p: &xivsim_skinshare::Progress, end: LineEnd, at_home: u32) -> Line {
    Line { who, upload, state: p.state, end, files_done: p.files_done, files_total: p.files_total, bytes_done: p.bytes_done, bytes_total: p.bytes_total, at_home, waiting: 0, searching: None }
}

#[allow(clippy::too_many_arguments)]
pub fn skin_step(
    solo: Option<NonSendMut<Solo>>,
    mut share: ResMut<Share>,
    mut looks: ResMut<SeatLooks>,
    mut status: ResMut<SkinStatus>,
    mut models: ResMut<Models>,
    settings: Res<crate::ui::settings::UiSettings>,
    opts: Res<super::Opts>,
    real: Res<Time<Real>>,
) {
    let Some(mut solo) = solo else { return };
    if share.off || *solo.client.status() != ClientStatus::Welcomed {
        return;
    }
    let now = real.elapsed_secs_f64();
    if share.cfg.is_none() {
        match build_cfg(&solo, &settings, &opts) {
            Some(c) => share.cfg = Some(c),
            None => {
                share.off = true; // a solo fight: no session, no sharing
                return;
            }
        }
    }
    let Some(my) = solo.client.id() else { return };
    let capable = solo.client.skin_capable();
    let share = &mut *share;

    // the page steps its jobs
    #[cfg(target_arch = "wasm32")]
    {
        let ms = now * 1000.0;
        if let Sender::Ready { upload: Some(u), .. } = &mut share.sender {
            u.runner.tick(ms);
        }
        for d in share.inc.values_mut() {
            d.runner.tick(ms);
        }
    }

    let mut lines: Vec<Line> = Vec::new();
    let mut out: Vec<SkinMsg> = Vec::new();

    // ---- what the host and the other players say
    let msgs = if capable { solo.client.take_skin() } else { Vec::new() };
    let nick_of = |solo: &Solo, id: u32| solo.client.lobby().and_then(|l| l.client(id)).map(|c| c.nickname.clone()).unwrap_or_default();
    for m in msgs {
        match m {
            SkinMsg::PlayerSkin { player, manifest_id, manifest, kind } if player != my => {
                if share.inc.get(&player).is_some_and(|d| d.id == manifest_id) {
                    continue;
                }
                if let Some(old) = share.inc.remove(&player) {
                    unmount(&mut models, &old);
                }
                share.kinds.remove(&player);
                // the announced type and version; no tag = what the files say (an older program)
                let announced = kind.map(AppearanceKind::from_tag).unwrap_or_else(|| manifest.appearance_kind());
                share.kinds.insert(player, announced);
                if !announced.known() || matches!(announced, AppearanceKind::ConvertedSkin { format } if format > xivsim_skinshare::manifest::SKIN_FORMAT) {
                    // a type of a newer program: the role's character and a note, no error, nothing downloaded
                    info!("XIVSIM_SKIN look of {} is of a type this program does not know ({announced:?}): the role's character is shown", nick_of(&solo, player));
                    continue;
                }
                // the announced type against what the files are: an appearance that holds a converted skin, or the reverse, does not conform
                if !announced.fits(&manifest) {
                    warn!("XIVSIM_SKIN look of {} REFUSED: announced as {announced:?} but its files are not; the host is told", nick_of(&solo, player));
                    out.push(SkinMsg::Flag { player, manifest_id, reason: Reason::NotCharacterPath });
                    continue;
                }
                let bad = manifest.id() != manifest_id || manifest.validate(&Limits::default().for_kind(announced)).is_err() || !matches!(check_announced(&manifest), Verdict::Ok);
                if bad {
                    warn!("XIVSIM_SKIN look of {} refused: not a valid manifest", nick_of(&solo, player));
                    continue;
                }
                let cfg = share.cfg.as_ref().expect("built above");
                share.next_oid = (share.next_oid + 1) % 4000;
                let oid = super::actors::FIGURE_OID_BASE + share.next_oid;
                let (job, shared) = DlJob::new(manifest.clone(), cfg.layers.clone(), cfg.cache.clone(), oid, http_for(cfg), announced, mounted_pack(&models));
                info!(
                    "XIVSIM_SKIN receive {} (type {:?}): manifest {} {} files {} bytes, {} found at home",
                    nick_of(&solo, player),
                    announced,
                    short(&manifest_id),
                    manifest.files.len(),
                    manifest.total_bytes(),
                    shared.at_home.load(Ordering::Relaxed)
                );
                let runner = Runner::start("skin-download", Box::new(job));
                share.inc.insert(player, Download { id: manifest_id, oid, kind: announced, shared, runner, mounted: false, key: None, ended: LineEnd::Running, asked_again: -100.0, logged: -100.0 });
            }
            SkinMsg::Uploaded { manifest_id, sourced } => {
                // the files the owner does not send: this download may settle for the ones the server cannot give
                if let Some(d) = share.inc.values().find(|d| d.id == manifest_id) {
                    *d.shared.sourced.lock().unwrap_or_else(|e| e.into_inner()) = sourced;
                }
            }
            SkinMsg::Cleared { player } => {
                share.kinds.remove(&player);
                if let Some(old) = share.inc.remove(&player) {
                    info!("XIVSIM_SKIN look of {} cleared: the role's character again", nick_of(&solo, player));
                    unmount(&mut models, &old);
                }
            }
            SkinMsg::Refused { reason, .. } => {
                warn!("XIVSIM_SKIN the host did not take my look ({reason:?}): the others see the role's character");
                share.sender = Sender::Off;
                status.local_only = Some(format!("{reason:?}"));
            }
            SkinMsg::Resend { manifest_id, hashes } => {
                if let Sender::Ready { manifest, upload, uploaded, lazy, pending, .. } = &mut share.sender {
                    if *lazy {
                        // somebody could not get these at home nor from a hosted pack: they are deposited now, and only they
                        if manifest.id() == manifest_id {
                            let mine = manifest.blobs();
                            let wanted: Vec<Hash> = hashes.into_iter().filter(|h| mine.contains_key(h)).collect();
                            if !wanted.is_empty() {
                                info!("XIVSIM_SKIN {} file(s) asked for: deposited on request", wanted.len());
                            }
                            pending.extend(wanted);
                        }
                    } else if upload.is_none() {
                        // the server lost files of mine: the same plan finds what is missing and sends it again
                        *uploaded = false;
                    }
                }
            }
            _ => {}
        }
    }

    // ---- my own look
    #[cfg(not(target_arch = "wasm32"))]
    sender_tick(share, &mut solo, &models, &settings, my, capable, now, &mut out, &mut status);
    #[cfg(target_arch = "wasm32")]
    let _ = (&settings, &mut status);

    // an upload that is not running (first time, a reconnection, a `Resend`): start it
    if let Sender::Ready { manifest, src, kind, sourced, upload, uploaded, announced, lazy, pending, .. } = &mut share.sender {
        let wanted = if *lazy { !pending.is_empty() } else { !*uploaded };
        if *announced && upload.is_none() && wanted {
            let cfg = share.cfg.as_ref().expect("built above");
            // lazy: what is not asked for is skipped (like the files of a hosted pack)
            let of: std::collections::BTreeSet<Hash> = if *lazy { pending.clone() } else { Default::default() };
            let skip: Vec<Hash> = if *lazy { manifest.blobs().into_keys().filter(|h| !of.contains(h)).collect() } else { sourced.clone() };
            match UpJob::new(manifest.clone(), src.clone(), http_for(cfg), kind.tag(), &skip) {
                Ok((job, shared)) => {
                    *upload = Some(Upload { shared, of, runner: Runner::start("skin-upload", Box::new(job)) });
                }
                Err(why) => {
                    warn!("XIVSIM_SKIN not shared: {why}");
                    status.local_only = Some(why.to_string());
                    *uploaded = true;
                    pending.clear();
                }
            }
        }
        if let Some(u) = upload {
            let p = u.shared.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let done = u.shared.outcome.lock().unwrap_or_else(|e| e.into_inner()).take();
            let end = match &done {
                Some(UpOutcome::Done) => LineEnd::Shown,
                Some(UpOutcome::Failed(_)) | Some(UpOutcome::Disabled) => LineEnd::Refused,
                None => LineEnd::Running,
            };
            lines.push(line_of(String::new(), true, &p, end, 0));
            if now - share.last_logged_up >= 1.0 && done.is_none() {
                share.last_logged_up = now;
                info!("XIVSIM_SKIN progress up: {:?} files {}/{} bytes {}/{}", p.state, p.files_done, p.files_total, p.bytes_done, p.bytes_total);
            }
            let of = u.of.clone();
            match done {
                Some(UpOutcome::Done) => {
                    let c = &u.shared.counts;
                    info!(
                        "XIVSIM_SKIN upload done: {} files ({} of the 8.0 pack, not sent), {} already on the server, {} sent ({} bytes), {} plan(s)",
                        manifest.blobs().len(),
                        sourced.len(),
                        u.shared.already.load(Ordering::Relaxed),
                        c.puts.load(Ordering::Relaxed),
                        c.put_bytes.load(Ordering::Relaxed),
                        c.plans.load(Ordering::Relaxed)
                    );
                    if !*lazy {
                        out.push(SkinMsg::Uploaded { manifest_id: manifest.id(), sourced: sourced.clone() });
                    }
                    *uploaded = true;
                    pending.retain(|h| !of.contains(h));
                    *upload = None;
                }
                Some(UpOutcome::Disabled) => {
                    info!("XIVSIM_SKIN the server does not share looks: the default characters show");
                    *uploaded = true;
                    pending.retain(|h| !of.contains(h));
                    *upload = None;
                }
                Some(UpOutcome::Failed(e)) => {
                    warn!("XIVSIM_SKIN upload failed: {e}");
                    *uploaded = true;
                    pending.retain(|h| !of.contains(h)); // the receivers ask again
                    *upload = None;
                }
                None => {}
            }
        }
    }

    // ---- the looks of the others
    let mut flags: Vec<(u32, Hash, Reason)> = Vec::new();
    for (player, d) in share.inc.iter_mut() {
        let who = solo.client.lobby().and_then(|l| l.client(*player)).map(|c| c.nickname.clone()).unwrap_or_default();
        let p = d.shared.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let at_home = d.shared.at_home.load(Ordering::Relaxed);
        if d.ended == LineEnd::Running {
            if now - d.logged >= 1.0 {
                d.logged = now;
                info!("XIVSIM_SKIN progress down {who}: {:?} files {}/{} bytes {}/{} (at home {at_home})", p.state, p.files_done, p.files_total, p.bytes_done, p.bytes_total);
            }
            // files the server does not have: the owner is asked to send them again (at most every 5 s)
            let missing = d.shared.unavailable.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !missing.is_empty() && now - d.asked_again >= 5.0 {
                d.asked_again = now;
                out.push(SkinMsg::Resend { manifest_id: d.id, hashes: missing });
            }
            let done = d.shared.outcome.lock().unwrap_or_else(|e| e.into_inner()).take();
            match done {
                Some(DlOutcome::Ready(built)) => {
                    let c = &d.shared.counts;
                    let distinct = d.shared.distinct.load(Ordering::Relaxed);
                    info!(
                        "XIVSIM_SKIN look of {who} complete: {distinct} files, {at_home} found at home, {} downloaded ({} bytes, {} read(s), {} plan(s)), analysis {} ms",
                        distinct.saturating_sub(at_home),
                        c.get_bytes.load(Ordering::Relaxed),
                        c.gets.load(Ordering::Relaxed),
                        c.plans.load(Ordering::Relaxed),
                        d.shared.analysis_ms.load(Ordering::Relaxed)
                    );
                    let absent = d.shared.absent.load(Ordering::Relaxed);
                    if absent > 0 {
                        if d.kind == AppearanceKind::Game80 {
                            info!("XIVSIM_SKIN note ({who}, {absent} file(s) of the 8.0 pack not on the server): {}", xivsim_xivformats::chara_legacy::FALLBACK_NOTE);
                        } else {
                            info!("XIVSIM_SKIN note ({who}): {absent} file(s) of the 8.0 pack are not on the server: drawn with this player's own copies of those paths");
                        }
                    }
                    if let Some(b) = built {
                        models.set_figure(d.oid, b.reader, b.index);
                        d.mounted = true;
                        d.key = Some(ModelKey::Npc(d.oid));
                        info!("XIVSIM_SKIN look of {who} mounted as key {}", d.oid);
                    }
                    d.ended = LineEnd::Shown;
                }
                Some(DlOutcome::Skin(s)) => {
                    let c = &d.shared.counts;
                    let distinct = d.shared.distinct.load(Ordering::Relaxed);
                    info!(
                        "XIVSIM_SKIN skin of {who} complete: {distinct} files, {} downloaded ({} bytes, {} read(s), {} plan(s)); {} vertices, {} triangles, {} MiB of textures, {:.2} m",
                        distinct.saturating_sub(at_home),
                        c.get_bytes.load(Ordering::Relaxed),
                        c.gets.load(Ordering::Relaxed),
                        c.plans.load(Ordering::Relaxed),
                        s.load.vertices,
                        s.load.triangles,
                        s.load.texture_bytes >> 20,
                        s.load.height
                    );
                    let key = format!("skin-{}", d.oid);
                    models.set_skin(&key, s.files, s.table);
                    d.mounted = true;
                    d.key = Some(ModelKey::Player(key.clone()));
                    info!("XIVSIM_SKIN skin of {who} mounted as {key}");
                    d.ended = LineEnd::Shown;
                }
                Some(DlOutcome::Rejected(v)) => {
                    warn!("XIVSIM_SKIN look of {who} REFUSED: {:?} ({}); the host is told", v.reason, v.detail);
                    flags.push((*player, d.id, v.reason));
                    d.ended = LineEnd::Failed;
                }
                Some(DlOutcome::Disabled) => {
                    info!("XIVSIM_SKIN the server does not share looks: {who} shows the role's character");
                    d.ended = LineEnd::Refused;
                }
                Some(DlOutcome::Failed(e)) => {
                    warn!("XIVSIM_SKIN look of {who} not received: {e}; the role's character stays");
                    d.ended = LineEnd::Failed;
                }
                None => {}
            }
        }
        let mut line = line_of(who, false, &p, d.ended.clone(), at_home);
        let total = d.shared.probe_total.load(Ordering::Relaxed);
        if total > 0 {
            line.searching = Some((d.shared.probe_done.load(Ordering::Relaxed), total));
        }
        // waiting for the owner's deposit: the files asked of the server and not there yet
        line.waiting = if p.state == TransferState::Waiting { d.shared.unavailable.lock().unwrap_or_else(|e| e.into_inner()).len() as u32 } else { 0 };
        lines.push(line);
    }
    for (player, id, reason) in flags {
        out.push(SkinMsg::Flag { player, manifest_id: id, reason });
    }
    for m in out {
        solo.client.send_skin(&m);
    }

    // ---- which seat shows which look
    let mut by_seat = BTreeMap::new();
    if let Some(l) = solo.client.lobby() {
        for c in &l.clients {
            if let (Some(seat), Some(d)) = (c.seat, share.inc.get(&c.id)) {
                if let (true, true, Some(k)) = (d.mounted, c.id != my, d.key.clone()) {
                    by_seat.insert(seat, k);
                }
            }
        }
    }
    if looks.by_seat != by_seat {
        info!("XIVSIM_SKIN seats showing a shared look: {:?}", by_seat.iter().map(|(s, k)| format!("{s:?}={k}")).collect::<Vec<_>>());
        looks.by_seat = by_seat;
    }

    // ---- what the host sees
    if let Some(h) = solo.host.as_mut() {
        for f in h.take_skin_flags() {
            let nick = |id: u32| solo.client.lobby().and_then(|l| l.client(id)).map(|c| c.nickname.clone()).unwrap_or_else(|| format!("#{id}"));
            warn!("XIVSIM_SKIN flag: {} refused the look of {}: {:?}", nick(f.reporter), nick(f.player), f.reason);
            status.flags.push(FlagLine { reporter: nick(f.reporter), player: nick(f.player), reason: f.reason });
            if status.flags.len() > 8 {
                status.flags.remove(0);
            }
        }
    }
    if status.lines != lines {
        status.lines = lines;
    }
    let kinds: Vec<(String, AppearanceKind)> = share.kinds.iter().map(|(id, k)| (nick_of(&solo, *id), *k)).collect();
    if status.kinds != kinds {
        status.kinds = kinds;
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn sender_tick(share: &mut Share, solo: &mut Solo, models: &Models, settings: &crate::ui::settings::UiSettings, my: u32, capable: bool, now: f64, out: &mut Vec<SkinMsg>, status: &mut SkinStatus) {
    if !capable {
        return;
    }
    // a new client id = a reconnection: the host forgot the announcement, say it again (the files are on the server: nothing is sent)
    if let Sender::Ready { for_client, announced, upload, uploaded, .. } = &mut share.sender {
        if *for_client != my {
            *for_client = my;
            *announced = false;
            *upload = None;
            *uploaded = false;
        }
    }
    let layers = share.cfg.as_ref().map(|c| c.layers.clone()).unwrap_or_default();
    match &mut share.sender {
        Sender::Idle { reads, since } => {
            // the local player plays with a converted skin: its folder is the look to share (or to keep)
            if let Some(f) = models.local_skin.as_ref().map(|s| s.dir.clone()) {
                let inbox: Inbox<Made> = Arc::default();
                let out = inbox.clone();
                let _ = std::thread::Builder::new().name("skin-manifest".into()).spawn(move || *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(make_skin_folder(f)));
                share.sender = Sender::Building(inbox);
                return;
            }
            let Some(local) = &models.local_share else { return };
            if models.ready(&super::actors::index::ModelKey::Npc(super::actors::chara::CHARA_OID)).is_none() {
                return;
            }
            let (paths, count) = local.paths();
            if count != *reads {
                *reads = count;
                *since = now;
                return;
            }
            if now - *since < SETTLE_S {
                return;
            }
            let Some(game) = super::actors::local_look::game_dir(settings) else {
                share.sender = Sender::Off;
                return;
            };
            let overlay = super::actors::local_look::game_overlay(settings);
            let desc = local.description.clone();
            let inbox: Inbox<Made> = Arc::default();
            let o = inbox.clone();
            let _ = std::thread::Builder::new().name("skin-manifest".into()).spawn(move || *o.lock().unwrap_or_else(|e| e.into_inner()) = Some(make_game_look(paths, desc, game, overlay, layers)));
            share.sender = Sender::Building(inbox);
        }
        Sender::Building(inbox) => {
            let Some(made) = inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            share.sender = match made {
                Made::Share(manifest, src, kind, sourced) => {
                    info!("XIVSIM_SKIN my look: type {kind:?}, manifest {}: {}", short(&manifest.id()), breakdown(&manifest, &sourced));
                    status.mine = Some(kind);
                    // which files are the 8.0 pack's (not sent, served by the server's hosted pack): one line each, for the measure of a character
                    for f in manifest.files.iter().filter(|f| sourced.contains(&f.sha256)) {
                        info!("XIVSIM_SKIN pack-sourced {} {} bytes", f.path, f.size);
                    }
                    let lazy = !matches!(kind, AppearanceKind::ConvertedSkin { .. });
                    Sender::Ready { manifest, src, kind, sourced, for_client: my, announced: false, upload: None, uploaded: false, lazy, pending: Default::default() }
                }
                Made::Local(why) => {
                    info!("XIVSIM_SKIN my look stays on this machine: {why}; nothing is announced or sent");
                    status.local_only = Some(why);
                    Sender::Off
                }
                Made::Error(e) => {
                    warn!("XIVSIM_SKIN my look cannot be shared: {e}");
                    Sender::Off
                }
            };
        }
        Sender::Ready { manifest, kind, announced, lazy, sourced, .. } => {
            if !*announced {
                let m = manifest.clone();
                if let Err(e) = m.validate(&Limits::default().for_kind(*kind)) {
                    warn!("XIVSIM_SKIN my manifest is over the limits: {e}");
                    share.sender = Sender::Off;
                    return;
                }
                info!("XIVSIM_SKIN announce: manifest {} to the host (client {my}), type {kind:?}", short(&m.id()));
                out.push(SkinMsg::Announce { manifest: m, kind: Some(kind.tag()) });
                *announced = true;
                if *lazy {
                    // no deposit: the others look at home first, then ask for what they lack (`Resend`)
                    info!("XIVSIM_SKIN deposit on request: nothing is sent at the announcement, only the files a player asks for");
                    out.push(SkinMsg::Uploaded { manifest_id: manifest.id(), sourced: sourced.clone() });
                }
            }
        }
        Sender::Off => {}
    }
    let _ = solo;
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_render::model::load::FileReader;
    use xivsim_skinshare::{ManifestFile, MANIFEST_VERSION};

    const DESC: &str = "[npc.\"4294967294\"]\nkind = \"human\"\nrace = \"c0101\"\n\n[race.c0101]\nskeletons = [\"x.sklb\"]\n";

    #[test]
    fn a_description_is_rekeyed_and_nothing_else_gets_through() {
        assert_eq!(LOOK_KEY, super::super::actors::chara::CHARA_OID);
        let oid = super::super::actors::FIGURE_OID_BASE + 7;
        assert!(figure_index(DESC, oid).is_ok());
        assert!(figure_index("[evil]\nx = 1\n", oid).is_err());
        assert!(figure_index("[npc.\"1\"]\nkind = \"human\"\n", oid).is_err(), "the character must be under the look's key");
        assert!(figure_index("[npc.\"4294967294\"]\nkind = \"a\"\n\n[npc.\"2\"]\nkind = \"b\"\n", oid).is_err(), "one character only");
        assert!(figure_index("not toml [", oid).is_err());
    }

    #[test]
    fn an_8_0_description_without_its_8_0_files_keeps_its_first_26_bytes() {
        let eight = "[npc.\"4294967294\"]\nkind = \"human\"\nrace = \"c0101\"\n\n[npc.\"4294967294\".customize]\nRace = 1\nExt26 = 3\nExt27 = 9\n\n[race.c0101]\nskeletons = [\"x.sklb\"]\n";
        assert!(description_is_8_0(eight));
        assert!(!description_is_8_0(DESC));
        let oid = super::super::actors::FIGURE_OID_BASE + 1;
        let kept = figure_index_with(eight, oid, false).unwrap().root_text();
        assert!(kept.contains("Ext26"), "8.0 files present: the extension is kept");
        let dropped = figure_index_with(eight, oid, true).unwrap().root_text();
        assert!(!dropped.contains("Ext26") && !dropped.contains("Ext27") && dropped.contains("Race = 1"), "fallback: first 26 bytes only");
        let plain = xivsim_xivformats::chara_legacy::first_26_only(&[7u8; 56]);
        assert!(plain[26..].iter().all(|b| *b == 0), "the rule of xivformats: the extension is zero");
    }

    #[test]
    fn the_reader_of_a_look_reaches_its_manifest_and_nothing_else() {
        let bytes = b"model bytes".to_vec();
        let m = Manifest { version: MANIFEST_VERSION, description: String::new(), files: vec![ManifestFile { path: "chara/a/x.mdl".into(), size: bytes.len() as u32, sha256: Hash::of(&bytes) }] };
        let dir = std::env::temp_dir().join(format!("xivsim-skin-test-{}", std::process::id()));
        let cache: Cache = Arc::new(std::sync::Mutex::new(LruCache::open(layers::Store::open(&dir).unwrap(), 1 << 20)));
        let r = layers::ManifestReader::new(&m, Arc::new(Layers::default()), BTreeMap::new(), cache.clone());
        assert!(bevy::tasks::block_on(r.read("game/chara/a/x.mdl")).is_err(), "not in the cache yet");
        cache.lock().unwrap().put(&Hash::of(&bytes), &bytes, 1).unwrap();
        assert_eq!(bevy::tasks::block_on(r.read("game/chara/a/x.mdl")).unwrap(), bytes);
        assert!(bevy::tasks::block_on(r.read("game/chara/a/other.mdl")).is_err());
        assert!(bevy::tasks::block_on(r.read("game/../../secret")).is_err());
        assert!(bevy::tasks::block_on(r.read("chara/a/x.mdl")).is_err(), "only `game/` paths");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
