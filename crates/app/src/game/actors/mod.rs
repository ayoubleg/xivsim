//! Game models on the fight's entities. Reads only the client's view (through the placeholders `scene` spawns) and
//! the pack: every player / NPC capsule gets the game model of its entity, parented to the same root (so it follows
//! the view's position and facing), and the capsule is hidden while the model shows. A model that cannot be loaded
//! leaves the capsule visible and is logged once (`XIVSIM_MODEL_FAIL`). Models load in tasks (native: worker threads;
//! web: HTTP), so the fight never waits for them. docs/tech/render-models.md.
//!
//! Frames: the game's model space is right-handed, Y up, forward +Z, yalms - the same handedness as Bevy and as the
//! world frame of `shapes.rs` (no mirror anywhere). The entity root is turned by `bearing_rot`, which points its -Z at
//! the facing bearing. Rotate the model 180 degrees about Y under the root (+Z forward -> root -Z).

pub mod animate;
/// The library of saved appearances (docs/tech/chara-import.md section 10); read by the future character creator.
#[allow(dead_code)]
pub mod appearance_store;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub mod chara;
/// Read by the future character interface; the viewer only resolves `--chara-dat <number>` through it.
#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub mod chara_dat_list;
pub mod converted;
pub mod ghost;
/// The local player's own character in a fight (the library's active appearance).
#[cfg(not(target_arch = "wasm32"))]
pub mod local_look;
// the default players drawn by the assembler: native from the game files of the pack (or the installation), web from the pack's
// `game/assembled.toml` over HTTP
pub mod assembled_manifest;
pub mod assembled_party;
#[cfg(not(target_arch = "wasm32"))]
pub mod collect_assembled;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod creator_data_tests;
pub mod index;
pub mod pose;
pub mod preload;
pub mod reader;
pub mod seat_jobs;
pub mod viewer;

#[allow(unused_imports)]
pub use pose::{actor_pose, ActorPose, ActorPoses, GearFx};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_render::model::load::{self, FileReader};
use xivsim_render::model::load::TexMemo;
use xivsim_render::model::{BuiltModel, CpuModel, ModelAssets, ModelLighting, ModelPlugin, XivMaterial};
use xivsim_render::progress::LoadProgress;
use xivsim_sim_core::{EntityRef, Slot};

use super::scene::Placeholder;
use super::{Opts, Shown, Static};
use crate::shell::FightApp;
use index::{GameIndex, ModelKey, Spec};

/// Models read and decoded at once. A decoded model holds its textures as RGBA8 with mips (50-90 MB each for the players
/// and bosses), so the 11 models of a phase decoding together peak the wasm memory (which never shrinks) at 600+ MB
/// (docs/tech/perf.md, memory). Web only; native decodes on worker threads and the memory is freed as it goes.
/// `--model-par N` changes the limit (0 = no limit).
mod gate {
    use std::sync::Mutex;
    use std::task::{Poll, Waker};

    static STATE: Mutex<(usize, Vec<Waker>)> = Mutex::new((0, Vec::new()));

    pub fn limit() -> usize {
        let n = if cfg!(target_arch = "wasm32") { 4 } else { 0 };
        let a = crate::game::args::raw_args();
        let n = a.iter().position(|x| x == "--model-par").and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(n);
        if n == 0 {
            usize::MAX
        } else {
            n
        }
    }

    pub struct Permit;

    pub async fn acquire(max: usize) -> Permit {
        std::future::poll_fn(|cx| {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if s.0 < max {
                s.0 += 1;
                Poll::Ready(())
            } else {
                s.1.push(cx.waker().clone());
                Poll::Pending
            }
        })
        .await;
        Permit
    }

    impl Drop for Permit {
        fn drop(&mut self) {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            s.0 -= 1;
            for w in s.1.drain(..) {
                w.wake();
            }
        }
    }
}

/// Runs a loading task (a model or an animation set: file reads, decoding) to its end. Native: on a thread of its own, because
/// the async compute pool has four threads and the eight players plus the boss decode together (each holds a thread for
/// hundreds of ms: they waited in turn); web: on the pool, like every other task (one thread, the reads are HTTP).
pub(super) fn spawn_load(name: &str, task: impl std::future::Future<Output = ()> + bevy::tasks::ConditionalSend + 'static) {
    let label = name.to_string();
    let spawned = try_spawn_load(name, async move { Ok(task.await) }, move |result| {
        if let Err(e) = result {
            error!("{label}: {e}; this figure keeps its default model");
        }
    });
    if let Err(e) = spawned {
        error!("{name} thread: {e}");
    }
}

/// A started task reports its result once. A scheduling error is returned to the caller instead.
fn try_spawn_load<T>(
    name: &str,
    task: impl std::future::Future<Output = Result<T, String>> + bevy::tasks::ConditionalSend + 'static,
    complete: impl FnOnce(Result<T, String>) + bevy::tasks::ConditionalSend + 'static,
) -> std::io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // A malformed shared look can panic in a loader. Finish that request so the figure falls back to its role's model.
        std::thread::Builder::new().name(name.into()).stack_size(16 << 20).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bevy::tasks::block_on(task)))
                .unwrap_or_else(|_| Err("the loader gave up on a file (panic caught)".into()));
            complete(result);
        })?;
    }
    #[cfg(target_arch = "wasm32")]
    {
        // The release web build aborts on panic. A missing pool can still be reported before a task is scheduled.
        let _ = name;
        let pool = bevy::tasks::AsyncComputeTaskPool::try_get()
            .ok_or_else(|| std::io::Error::other("the async compute task pool is not initialized"))?;
        pool.spawn(async move {
            let result = task.await;
            complete(result);
        }).detach();
    }
    Ok(())
}

pub struct ActorsPlugin;

impl Plugin for ActorsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ModelPlugin)
            .init_resource::<Models>()
            .init_resource::<Instances>()
            .init_resource::<ActorPoses>()
            .init_resource::<ghost::DeathWatch>()
            .init_resource::<seat_jobs::JobTable>()
            .fight_update(|| {
                #[cfg(not(target_arch = "wasm32"))]
                let own = (local_look::drive, assembled_party::drive);
                #[cfg(target_arch = "wasm32")]
                let own = (reader::local_appearance, assembled_party::drive);
                (own, receive_models, attach_models, seat_jobs::update, animate::animate)
                    .chain()
                    .after(super::scene::sync)
                    .before(super::control::place_camera)
                    .before(super::scene::place_tags)
            });
        if std::env::var("XIVSIM_ANIM_CHECK").is_ok_and(|v| v == "1") {
            app.add_systems(PostUpdate, animate::check_pose.after(xivsim_render::model::cpu::write_joints).run_if(crate::shell::in_fight));
        }
    }
}

/// The fight is over: the models loaded for it, the instances and poses go.
pub fn reset(world: &mut World) {
    // the assembled party figures outlive the fight (a try, a mechanic, the lobby scene that becomes the fight): they are the
    // costly part of the load and the same for every fight of a pack
    let warm = world.get_resource_mut::<Models>().and_then(|mut m| m.take_warm());
    super::reset_resource::<Models>(world);
    if let (Some(w), Some(mut m)) = (warm, world.get_resource_mut::<Models>()) {
        m.put_warm(w);
    }
    super::reset_resource::<Instances>(world);
    super::reset_resource::<ActorPoses>(world);
    super::reset_resource::<ghost::DeathWatch>(world);
}

/// The model resources without the fight systems (model viewer).
pub struct ActorsPluginViewer;

impl Plugin for ActorsPluginViewer {
    fn build(&self, app: &mut App) {
        app.add_plugins(ModelPlugin).init_resource::<Models>().init_resource::<Instances>();
    }
}

pub enum ModelState {
    Loading,
    Ready(ModelAssets),
    Failed(String),
}

/// A model made by its task: the Bevy values (images, meshes), what the log says about it and its notes.
pub struct ModelBuilt {
    built: BuiltModel,
    /// `<name>: n parts, ... bounds ...` (the log line, seconds added on arrival)
    line: String,
    notes: Vec<String>,
    /// MB of textures (memory measurement)
    #[allow(dead_code)]
    tex_mb: f64,
    /// the reader's memo of textures (the creator's preview): the images this model made are remembered in it
    memo: Option<TexMemo>,
}

/// What the task makes of a loaded model: everything that needs no world (images with their mips joined, meshes with their skin).
fn make_built(mut cpu: CpuModel, memo: Option<TexMemo>) -> ModelBuilt {
    let tris: usize = cpu.meshes.iter().map(|m| m.indices.len() / 3).sum();
    let (lo, hi) = cpu.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO));
    let line = format!(
        "{}: {} parts, {tris} triangles, {} materials, {} textures, scale {}, bounds {:?}..{:?} (x scale: height {:.3} y)",
        cpu.name,
        cpu.meshes.len(),
        cpu.materials.len(),
        cpu.textures.len(),
        cpu.scale,
        lo,
        hi,
        (hi.y - lo.y) * cpu.scale
    );
    let tex_mb = cpu.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0;
    let notes = std::mem::take(&mut cpu.notes);
    ModelBuilt { built: cpu.build_with(memo.as_ref()), line, notes, tex_mb, memo }
}

type Inbox = Arc<Mutex<VecDeque<(ModelKey, Result<ModelBuilt, String>, f64)>>>;

/// Loaded / loading models by key, shared by every entity of that key.
#[derive(Resource, Default)]
pub struct Models {
    pub states: BTreeMap<ModelKey, ModelState>,
    pub inbox: Inbox,
    /// Optional creator progress captured by each new model load.
    pub(crate) load_progress: Option<LoadProgress>,
    /// the phase (index in the run's definitions) whose NPC models were asked for up front ([`preload`])
    preloaded_phase: Option<u8>,
    reader: Option<Arc<dyn FileReader>>,
    index: Option<Result<GameIndex, String>>,
    event_objects: std::collections::BTreeSet<u32>,
    /// animation files of the models and the action timelines (docs/tech/animation.md)
    pub anims: animate::AnimStore,
    /// the local player's own character (docs/tech/creator.md): its files come from the game folder, not from the pack
    pub local: Option<LocalFigure>,
    /// what the local figure's index says and which files its model read (the appearance this player shares, `skinshare`)
    #[cfg(not(target_arch = "wasm32"))]
    pub local_share: Option<super::skinshare::layers::LocalShare>,
    /// the looks of the other players, by key (`FIGURE_OID_BASE` and up)
    pub figures: BTreeMap<u32, LocalFigure>,
    /// converted skins (`converted.rs`): built on the first request of their model, by key (`skin-local`, `skin-<n>`)
    skins: BTreeMap<String, LocalFigure>,
    skin_pending: BTreeMap<String, converted::SkinPending>,
    /// the local player's own converted skin
    pub local_skin: Option<converted::LocalSkin>,
    /// What the kept party figures were built from (`assembled_party::party_key`): they survive the fight ([`Models::take_warm`])
    pub warm_key: Option<String>,
    /// Only upload handles, shared by the default party from one set of pack layers.
    /// The loader never stores decoded mip chains here.
    party_images: TexMemo,
    /// What the kept local figure was built from (`local_look::look_key`): it survives the fight like the party figures
    #[cfg(not(target_arch = "wasm32"))]
    pub warm_local_key: Option<String>,
}

/// The assembled party figures that outlive a fight: the figures, their models and their animation sets, with the key of what
/// they were built from. Released when the key changes (another pack, another game folder, another look file) or the program exits.
/// The local player's own figure (the active appearance of the library) goes the same way, under its own key.
pub struct Warm {
    key: Option<String>,
    figures: Vec<(u32, LocalFigure, ModelState)>,
    anims: animate::KeptAnims,
    #[cfg(not(target_arch = "wasm32"))]
    local: Option<WarmLocal>,
}

#[cfg(not(target_arch = "wasm32"))]
struct WarmLocal {
    key: String,
    figure: LocalFigure,
    share: Option<super::skinshare::layers::LocalShare>,
    state: Option<ModelState>,
}

/// `XIVSIM_PARTY_WARM=off` (native) or `?party-warm=off` (web): the party figures go with the fight, as before.
pub fn warm_enabled() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return !std::env::var("XIVSIM_PARTY_WARM").is_ok_and(|v| v.trim().eq_ignore_ascii_case("off"));
    #[cfg(target_arch = "wasm32")]
    {
        let a = crate::game::args::raw_args();
        !a.iter().position(|x| x == "--party-warm").and_then(|i| a.get(i + 1)).is_some_and(|v| v == "off")
    }
}

/// A character built from an appearance: its own file reader (the game archives, or the files of a shared appearance) and its index,
/// used for its own key only ([`chara::CHARA_OID`] for the local player, an oid from [`FIGURE_OID_BASE`] for another player's
/// shared look); every other key keeps the pack's reader and index.
pub struct LocalFigure {
    reader: Arc<dyn FileReader>,
    index: Option<Result<GameIndex, String>>,
}

/// Keys from here up are looks of players (the local one and the shared ones, `skinshare`), never an NPC of a sheet.
pub const FIGURE_OID_BASE: u32 = u32::MAX - 5000;

/// The key of a figure: the local player's own look or a shared one.
pub fn is_figure_oid(oid: u32) -> bool {
    oid >= FIGURE_OID_BASE
}

impl Models {
    /// Mounts the character of the local player (see [`LocalFigure`]). The reader is wrapped to note the files the model
    /// reads: the manifest of a shared appearance is made of them (`skinshare`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_local(&mut self, reader: Arc<dyn FileReader>, index: GameIndex) {
        let (reader, share) = super::skinshare::layers::record(reader, index.root_text());
        self.local_share = Some(share);
        self.local = Some(LocalFigure { reader, index: Some(Ok(index)) });
    }

    /// Mounts the look of another player under its own key (a shared appearance, `skinshare`).
    pub fn set_figure(&mut self, oid: u32, reader: Arc<dyn FileReader>, index: GameIndex) {
        self.figures.insert(oid, LocalFigure { reader, index: Some(Ok(index)) });
    }

    /// The party figures that are completely read (model and animations), taken out to outlive the fight. `None` when there is
    /// nothing worth keeping.
    pub fn take_warm(&mut self) -> Option<Warm> {
        let key = self.warm_key.take();
        #[cfg(not(target_arch = "wasm32"))]
        let local_key = self.warm_local_key.take();
        if !warm_enabled() {
            return None;
        }
        let oids: Vec<u32> = if key.is_some() { Slot::ALL.iter().map(|s| assembled_party::oid_of(*s)).collect() } else { Vec::new() };
        #[allow(unused_mut)]
        let mut keys: Vec<ModelKey> = oids.iter().map(|o| ModelKey::Npc(*o)).collect();
        #[cfg(not(target_arch = "wasm32"))]
        if local_key.is_some() {
            keys.push(ModelKey::Npc(chara::CHARA_OID));
        }
        let anims = self.anims.take_ready(&keys);
        let mut figures = Vec::new();
        for oid in oids {
            let k = ModelKey::Npc(oid);
            // a figure is kept whole or not at all: ready model, and the animation set `take_ready` found
            if !matches!(self.states.get(&k), Some(ModelState::Ready(_))) || !anims.has(&k) {
                continue;
            }
            if let (Some(f), Some(s)) = (self.figures.remove(&oid), self.states.remove(&k)) {
                figures.push((oid, f, s));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let local = local_key.and_then(|key| {
            // the figure (its resolved index and file reader: the seconds of the assembly) is kept whenever it is mounted; its model
            // and animations only when they are completely read, like the party's
            let k = ModelKey::Npc(chara::CHARA_OID);
            let figure = self.local.take()?;
            let whole = matches!(self.states.get(&k), Some(ModelState::Ready(_))) && anims.has(&k);
            let state = if whole { self.states.remove(&k) } else { None };
            Some(WarmLocal { key, figure, share: self.local_share.take(), state })
        });
        #[cfg(not(target_arch = "wasm32"))]
        let any_local = local.is_some();
        #[cfg(target_arch = "wasm32")]
        let any_local = false;
        (!figures.is_empty() || any_local).then_some(Warm {
            key: if figures.is_empty() { None } else { key },
            figures,
            anims,
            #[cfg(not(target_arch = "wasm32"))]
            local,
        })
    }

    /// Puts back what [`Models::take_warm`] took, on the models of the next fight.
    pub fn put_warm(&mut self, w: Warm) {
        for (oid, f, s) in w.figures {
            self.figures.insert(oid, f);
            self.states.insert(ModelKey::Npc(oid), s);
        }
        self.anims.restore(w.anims);
        self.warm_key = w.key;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(l) = w.local {
            self.local = Some(l.figure);
            self.local_share = l.share;
            if let Some(s) = l.state {
                self.states.insert(ModelKey::Npc(chara::CHARA_OID), s);
            }
            self.warm_local_key = Some(l.key);
        }
    }

    /// The local figure is built again from something else (or is gone): the kept one is released.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn forget_local(&mut self) {
        self.local = None;
        self.local_share = None;
        self.states.remove(&ModelKey::Npc(chara::CHARA_OID));
        self.anims.forget(&ModelKey::Npc(chara::CHARA_OID));
        self.warm_local_key = None;
    }

    /// Whether the kept party figures were built from `key`, and which seats have a ready figure.
    pub fn warm_party(&self, key: &str) -> Vec<Slot> {
        if self.warm_key.as_deref() != Some(key) {
            return Vec::new();
        }
        Slot::ALL.iter().copied().filter(|s| self.ready(&ModelKey::Npc(assembled_party::oid_of(*s))).is_some()).collect()
    }

    /// The party figures are being built again from something else: the kept ones are released.
    pub fn forget_party(&mut self) {
        self.party_images = TexMemo::default();
        for s in Slot::ALL {
            let oid = assembled_party::oid_of(s);
            self.drop_figure(oid);
            self.anims.forget(&ModelKey::Npc(oid));
        }
        self.warm_key = None;
    }

    /// A figure no seat shows any more: its model and files go.
    pub fn drop_figure(&mut self, oid: u32) {
        self.figures.remove(&oid);
        self.states.remove(&ModelKey::Npc(oid));
    }

    /// The index of the look mounted under `oid` (the local player's own, or another seat's), when it is built.
    pub fn figure_index(&self, oid: u32) -> Option<&GameIndex> {
        match self.figure(oid)?.index.as_ref()? {
            Ok(ix) => Some(ix),
            Err(_) => None,
        }
    }

    fn figure(&self, oid: u32) -> Option<&LocalFigure> {
        if oid == chara::CHARA_OID {
            return self.local.as_ref();
        }
        self.figures.get(&oid)
    }

    /// Some model (or its animation files) is still loading, and at least one was asked for.
    #[cfg(target_arch = "wasm32")]
    pub fn pending(&self) -> bool {
        !self.states.is_empty() && (self.states.values().any(|s| matches!(s, ModelState::Loading)) || self.anims.pending())
    }

    /// The reader of the mounted pack (`game/<path>`), once it is mounted: the shared looks look into it first in the browser.
    #[cfg(target_arch = "wasm32")]
    pub fn pack_reader(&self) -> Option<Arc<dyn FileReader>> {
        self.reader.clone()
    }

    /// Creates the reader and reads the index once the pack is mounted.
    pub fn init(&mut self, pack: &xivsim_pack::Pack, pack_dir: &str) {
        self.init_with(pack, pack_dir, None);
    }

    /// Swaps the index read by [`Models::init`] for another one (the pack's, with one more player).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn replace_index(&mut self, index: GameIndex) {
        self.event_objects = index.event_objects();
        self.index = Some(Ok(index));
    }

    /// [`Models::init`] with one more folder read after the pack's (the viewer's `--meddle`: the folder that holds an export).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn init_with_extra_root(&mut self, pack: &xivsim_pack::Pack, pack_dir: &str, extra: &str) {
        self.init_with(pack, pack_dir, Some(extra));
    }

    fn init_with(&mut self, pack: &xivsim_pack::Pack, pack_dir: &str, extra: Option<&str>) {
        if self.reader.is_some() {
            return;
        }
        let mut roots = reader::layer_roots(pack_dir, pack.base_id.as_deref());
        roots.extend(extra.map(String::from));
        info!("XIVSIM_MODEL reader roots {roots:?}");
        let reader: Arc<dyn FileReader> = Arc::new(reader::PackReader { roots });
        self.reader = Some(reader.clone());
        self.index = Some(GameIndex::of(pack));
        match &self.index {
            Some(Err(e)) => warn!("XIVSIM_MODEL_FAIL index: {e}"),
            Some(Ok(ix)) => {
                self.event_objects = ix.event_objects();
                self.anims.set_motion_attach(&ix.motion_attach("battle"), &ix.motion_attach("normal"));
                self.anims.set_action_attach(ix.action_attach());
                self.anims.set_model_states(ix.model_states());
                self.anims.set_model_state_entries(ix.model_state_entries());
                self.anims.start_timelines(reader, ix.action_timelines(), ix.npc_timelines(), ix.motion_timelines("battle"))
            }
            None => {}
        }
    }

    /// Mounts a reader and an index that do not come from a pack (a character read from the game folder, `chara.rs`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn init_game_dir(&mut self, reader: Arc<dyn FileReader>, index: GameIndex) {
        if self.reader.is_some() {
            return;
        }
        // the weapons' rest state of the viewer without a pack: the byte of the idle rows read from the installed game
        self.anims.set_motion_attach(&index.motion_attach("battle"), &index.motion_attach("normal"));
        self.reader = Some(reader);
        self.index = Some(Ok(index));
    }

    /// Starts loading `key` if it was never asked for.
    pub fn request(&mut self, pack: &xivsim_pack::Pack, key: &ModelKey, now: f64) {
        if self.states.contains_key(key) {
            return;
        }
        // a player's character (the local one: the game archives; another's: the files of its shared appearance) has its own
        // reader and index; everything else the pack
        self.prepare_skin(pack, key);
        let (reader, index) = match self.figure_of_key(key) {
            Some(l) => (Some(l.reader.clone()), &l.index),
            None => (self.reader.clone(), &self.index),
        };
        let spec = match index {
            Some(Ok(ix)) => ix.spec(pack, key),
            Some(Err(e)) => Err(e.clone()),
            None => Err("pack not mounted".into()),
        };
        let spec = match spec {
            Ok(s) => s,
            Err(e) => {
                note_model_failure(key, &e);
                self.states.insert(key.clone(), ModelState::Failed(e));
                return;
            }
        };
        let Some(reader) = reader else { return };
        let mut anim = match &spec {
            Spec::Monster(s) => s.anim.clone(),
            Spec::Player(s) => s.anim.clone(),
        };
        if matches!(key, ModelKey::Player(_)) || self.figure_of_key(key).is_some() {
            if let (Some(Ok(ix)), Some(a)) = (&self.index, &mut anim) {
                ix.add_limit_break_clips(a, pack.manifest.action.iter()
                    .filter(|v| matches!(v.effect.as_str(), "tank_limit_break" | "ground_limit_break")).map(|v| v.id));
            }
        }
        let eid = match index {
            Some(Ok(ix)) => ix.eid(key),
            _ => None,
        };
        if let Some(Ok(ix)) = index {
            self.anims.set_gear(key, ix.gear_fx(key));
        }
        self.anims.start(reader.clone(), key, anim, eid);
        self.start_model(reader, key, spec, now);
    }

    /// Loads the creator's local character from its resolved index, with a separate key for each build.
    /// The caller starts its animation set when the model replaces the displayed character.
    #[cfg(target_arch = "wasm32")]
    pub fn request_local(
        &mut self,
        reader: Arc<dyn FileReader>,
        index: &GameIndex,
        key: &ModelKey,
        now: f64,
    ) -> Result<Option<load::AnimSpec>, String> {
        let spec = index.spec_of(&ModelKey::Npc(chara::CHARA_OID))?;
        let anim = match &spec {
            Spec::Monster(s) => s.anim.clone(),
            Spec::Player(s) => s.anim.clone(),
        };
        self.start_model(reader, key, spec, now);
        Ok(anim)
    }

    fn start_model(&mut self, reader: Arc<dyn FileReader>, key: &ModelKey, spec: Spec, now: f64) {
        self.states.insert(key.clone(), ModelState::Loading);
        let reader = reader::SceneReader::new(reader, &self.inbox);
        let inbox = reader.inbox.clone();
        let task_key = key.clone();
        let load_progress = self.load_progress.clone();
        let task = async move {
            let _permit = gate::acquire(gate::limit()).await;
            if reader.cancelled() {
                return Err("scene unloaded".into());
            }
            let r = match spec {
                Spec::Monster(s) => load::load_monster_with_progress(&reader, s, load_progress.as_ref()).await,
                Spec::Player(s) => load::load_player_with_progress(&reader, s, load_progress.as_ref()).await,
            };
            if reader.cancelled() {
                return Err("scene unloaded".into());
            }
            let memo = reader.memo().cloned();
            r.map(|m| make_built(m, memo))
        };
        let spawned = try_spawn_load("model-load", task, move |result| {
            if let Some(inbox) = inbox.upgrade() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push_back((task_key, result, now));
            }
        });
        if let Err(e) = spawned {
            let result = Err(format!("could not start the model loader: {e}"));
            self.inbox.lock().unwrap_or_else(|e| e.into_inner()).push_back((key.clone(), result, now));
        }
    }

    pub fn failed(&self, key: &ModelKey) -> bool {
        matches!(self.states.get(key), Some(ModelState::Failed(_)))
    }

    pub fn ready(&self, key: &ModelKey) -> Option<&ModelAssets> {
        match self.states.get(key) {
            Some(ModelState::Ready(a)) => Some(a),
            _ => None,
        }
    }
}

/// Model instances spawned under entity roots, by placeholder entity.
#[derive(Resource, Default)]
pub struct Instances {
    by_placeholder: HashMap<Entity, (Entity, ModelKey)>,
}

/// Whether a key is the Meddle export of a pack role (`players/<folder>/`, the `[player.<folder>]` entry of the index): not a skin of
/// the player's own, not the viewer's `--meddle`.
pub fn is_pack_export(key: &ModelKey) -> bool {
    matches!(key, ModelKey::Player(n) if !n.starts_with("skin-") && n != "meddle")
}

/// A model that cannot be drawn. A pack role's export that the pack no longer holds (the packs ship look files, the default players are
/// assembled from the game's files) is a note: the seat keeps the generic placeholder. Any other failure is a warning.
fn note_model_failure(key: &ModelKey, why: &str) {
    if is_pack_export(key) {
        info!("XIVSIM_MODEL_NOTE {key}: no export in the pack ({why}); the generic placeholder stays");
    } else {
        warn!("XIVSIM_MODEL_FAIL {key}: {why}; the placeholder stays");
    }
}

/// Turns finished CPU models into Bevy assets (main thread) and logs what was approximated.
pub fn receive_models(
    mut models: ResMut<Models>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<XivMaterial>>,
    mut ibms: ResMut<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
    lighting: Res<ModelLighting>,
    real: Res<Time<Real>>,
) {
    // Keep the FIFO allocation and release the lock before uploading one model per frame.
    let done = models.inbox.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
    if let Some((key, r, started)) = done {
        crate::game::bench::mark("model_first");
        crate::game::bench::mark_last("model_last");
        let secs = real.elapsed_secs_f64() - started;
        let state = match r {
            Ok(m) => {
                info!("XIVSIM_MODEL {key} {}, {secs:.2} s", m.line);
                for n in &m.notes {
                    info!("XIVSIM_MODEL_NOTE {key}: {n}");
                }
                #[cfg(feature = "memstat")]
                crate::memstat::event(&format!("model {key} received ({:.1} MB textures)", m.tex_mb));
                // Custom looks may resolve the same path to different files.
                // Keep the pack's image handles on the scene, never on a worker.
                let memo = m.memo.as_ref().or_else(|| match &key {
                    ModelKey::Npc(oid) if models.warm_key.is_some() && models.figures.contains_key(oid)
                        && Slot::ALL.iter().any(|&s| assembled_party::oid_of(s) == *oid) => Some(&models.party_images),
                    _ => None,
                });
                let a = m.built.add(&mut meshes, &mut images, &mut mats, &mut ibms, &lighting, memo);
                #[cfg(feature = "memstat")]
                crate::memstat::event(&format!("model {key} converted"));
                ModelState::Ready(a)
            }
            Err(e) => {
                note_model_failure(&key, &e);
                ModelState::Failed(e)
            }
        };
        models.states.insert(key, state);
    }
}

/// Spawns one model instance (child of `parent`): rotated 180 degrees about Y (game +Z forward -> root -Z), scaled.
pub fn spawn_instance(commands: &mut Commands, parent: Option<Entity>, a: &ModelAssets) -> Entity {
    let mut e = commands.spawn((
        Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)).with_scale(Vec3::splat(a.scale)),
        Visibility::Inherited,
    ));
    if let Some(p) = parent {
        e.insert(ChildOf(p));
    }
    let id = e.id();
    a.spawn(commands, id);
    id
}

/// The figure drawn on seat `s` (`seat` = the local player's own seat): the one place that decides it, for the seat itself and for
/// every NPC declared a copy of it (`body_of`).
fn seat_key(pack: &xivsim_pack::Pack, models: &Models, looks: &super::skinshare::SeatLooks, seat: Option<Slot>, s: Slot) -> Option<ModelKey> {
    seat_key_with(models, looks, seat, s, || index::player_of(pack, s).map(ModelKey::Player))
}

/// [`seat_key`] with the pack's own export of the role (what a seat shows when it has no figure of its own) given as `fallback`.
fn seat_key_with(models: &Models, looks: &super::skinshare::SeatLooks, seat: Option<Slot>, s: Slot, fallback: impl FnOnce() -> Option<ModelKey>) -> Option<ModelKey> {
    // the seat the local player sits on wears the player's own character (the appearance is the player's, not the seat's)
    if models.local.is_some() && seat == Some(s) && !models.failed(&ModelKey::Npc(chara::CHARA_OID)) {
        return Some(ModelKey::Npc(chara::CHARA_OID));
    }
    // the seat the local player sits on wears the player's own converted skin (docs/tech/skin-share.md section 15)
    if seat == Some(s) && models.local_skin_key().is_some() {
        return models.local_skin_key();
    }
    // another player's shared appearance, once complete and checked (`skinshare`): until then, and when it cannot be drawn,
    // the seat shows the role's character
    match looks.key_of(s).filter(|k| !models.failed(k)) {
        Some(k) => Some(k),
        // the assembled players are being prepared: the export they replace is not loaded meanwhile
        None if looks.party_pending() => None,
        None => fallback(),
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), panic = "unwind"))]
#[test]
fn a_panicking_load_reports_one_error() {
    let (sender, receiver) = std::sync::mpsc::channel::<Result<(), String>>();
    try_spawn_load("test-model-load", async { panic!("model loader panicked") }, move |result| {
        sender.send(result).unwrap();
    }).unwrap();
    let replies: Vec<_> = receiver.into_iter().collect();
    assert_eq!(replies.len(), 1);
    assert!(replies[0].as_ref().unwrap_err().contains("panic caught"));
}

#[cfg(test)]
mod seat_key_tests {
    use super::*;
    use super::super::skinshare::SeatLooks;

    fn export(s: Slot) -> Option<ModelKey> {
        Some(ModelKey::Player(format!("export_{}", s.key())))
    }

    #[test]
    fn a_copy_of_a_seat_wears_the_figure_of_that_seat() {
        let models = Models::default();
        let mut looks = SeatLooks::default();
        looks.set_party(Slot::H1, Some(ModelKey::Npc(FIGURE_OID_BASE + 3)));
        // the seat and its copy (`body_of`) ask the same function, so they get the same key: one loaded model, one set of textures
        let seat = seat_key_with(&models, &looks, None, Slot::H1, || export(Slot::H1));
        assert_eq!(seat, Some(ModelKey::Npc(FIGURE_OID_BASE + 3)));
        // another seat has another figure; a seat with none shows the role's export, as the seat itself does
        looks.set_party(Slot::M2, Some(ModelKey::Npc(FIGURE_OID_BASE + 4)));
        assert_eq!(seat_key_with(&models, &looks, None, Slot::M2, || export(Slot::M2)), Some(ModelKey::Npc(FIGURE_OID_BASE + 4)));
        assert_eq!(seat_key_with(&models, &looks, None, Slot::T1, || export(Slot::T1)), export(Slot::T1));
    }

    #[test]
    fn a_copy_waits_while_the_assembled_players_are_prepared() {
        let models = Models::default();
        let mut looks = SeatLooks::default();
        looks.set_party_pending(true);
        assert_eq!(seat_key_with(&models, &looks, None, Slot::T1, || export(Slot::T1)), None);
    }
}

#[derive(Default)]
pub struct AttachScratch {
    primary: HashMap<EntityRef, Entity>,
    npc_index: HashMap<xivsim_sim_core::NpcId, usize>,
    seen: std::collections::HashSet<Entity>,
}

/// Gives each placeholder its model once ready; hides the capsule; removes instances whose entity left the view.
#[allow(clippy::too_many_arguments)]
pub fn attach_models(
    mut commands: Commands,
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    opts: Res<Opts>,
    real: Res<Time<Real>>,
    mut models: ResMut<Models>,
    mut inst: ResMut<Instances>,
    mut watch: ResMut<ghost::DeathWatch>,
    looks: Res<super::skinshare::SeatLooks>,
    placeholders: Query<(Entity, &Placeholder, &ChildOf)>,
    mut vis: Query<&mut Visibility>,
    alive: Query<()>,
    mut scratch: Local<AttachScratch>,
    mut timing: Local<(Option<f64>, bool, bool)>,
) {
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    models.init(&st.pack, &opts.0.pack);
    let now = real.elapsed_secs_f64();
    // the models of the NPCs the phase will show are read and built now, behind the loading screen, not at their first appearance
    if models.preloaded_phase != Some(v.phase) {
        models.preloaded_phase = Some(v.phase);
        let keys = match (&models.index, st.defs.phases.get(v.phase as usize)) {
            (Some(Ok(ix)), Some(p)) => preload::phase_models(&st.pack, ix, &p.id),
            _ => Vec::new(),
        };
        info!("XIVSIM_PRELOAD phase {}: {} NPC models asked for up front", v.phase, keys.len());
        for k in &keys {
            models.request(&st.pack, k, now);
        }
    }
    // NPCs that died and were removed stay as ghosts for their linger (the view no longer lists them)
    let epoch = (shown.seek_epoch, v.phase);
    let phase_now = (v.phase_tick as f64 + shown.tick.fract()) / 60.0;
    let removed = watch.events(epoch, phase_now, &v.npcs, &shown.events);
    watch.replay(epoch, &v.recent_actions);
    for (id, r) in removed {
        if r.memo.linger <= 0.0 {
            continue;
        }
        let Some(a) = models.ready(&r.memo.key) else { continue };
        let root = commands
            .spawn((
                Transform::from_translation(super::shapes::to_world(r.memo.pos, r.memo.y)).with_rotation(super::shapes::bearing_rot(r.memo.face)),
                Visibility::default(),
            ))
            .id();
        let inst_e = spawn_instance(&mut commands, Some(root), a);
        let mut run = animate::AnimRun::new(EntityRef::Npc(id), r.memo.key.clone(), r.memo.model_id.clone());
        run.ghost = Some(ghost::Ghost {
            pos: r.memo.pos,
            face: r.memo.face,
            died: r.memo.died.unwrap_or(r.at),
            until: r.at + r.memo.linger,
            epoch,
        });
        info!("XIVSIM_ANIM_PLAY ghost {id:?} {} removed at phase t={:.2} at ({:.1}, {:.1}), dead since {:.2}, stays {:.1} s", r.memo.key, r.at, r.memo.pos.x, r.memo.pos.z, r.memo.died.unwrap_or(r.at), r.memo.linger);
        commands.entity(inst_e).insert((run, xivsim_render::model::JointPose::default()));
    }
    let AttachScratch { primary, npc_index, seen } = &mut *scratch;
    seen.clear();
    primary.clear();
    npc_index.clear();
    npc_index.extend(v.npcs.iter().enumerate().map(|(i, n)| (n.id, i)));
    // An NPC's placeholder is three entities (cylinder, footprint ring, facing wedge) that all carry the same `Placeholder`: the model
    // instance goes on the first of them only (it was spawned three times, three identical skinned figures to animate and to draw), the
    // others are hidden once it shows.
    // `XIVSIM_NPC_INSTANCES_PER_PLACEHOLDER=1`: the former behaviour (an instance on each of the three), for the A/B of the image
    static FORMER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*FORMER.get_or_init(|| std::env::var_os("XIVSIM_NPC_INSTANCES_PER_PLACEHOLDER").is_some()) {
        for (e, ph, _) in &placeholders {
            primary.entry(ph.0).and_modify(|p| *p = (*p).min(e)).or_insert(e);
        }
    }
    for (e, ph, child_of) in &placeholders {
        if let Some(first) = primary.get(&ph.0).filter(|p| **p != e) {
            if inst.by_placeholder.contains_key(first) {
                if let Ok(mut vv) = vis.get_mut(e) {
                    if *vv != Visibility::Hidden {
                        *vv = Visibility::Hidden;
                    }
                }
            }
            continue;
        }
        let npc = match ph.0 {
            EntityRef::Npc(id) => npc_index.get(&id).map(|&i| &v.npcs[i]),
            EntityRef::Player(_) => None,
        };
        let index = models.index.as_ref().and_then(|r| r.as_ref().ok());
        let key = match (ph.0, npc) {
            (EntityRef::Player(s), _) => seat_key(&st.pack, &models, &looks, shown.seat, s),
            (_, Some(n)) => match n.body_of {
                // A Fate Projection wears the same figure as the copied seat.
                Some(s) => seat_key(&st.pack, &models, &looks, shown.seat, s),
                None if models.event_objects.contains(&n.oid) => None,
                None => Some(index.map_or_else(|| ModelKey::Npc(n.oid), |ix| ix.npc_key(n.oid, &n.statuses))),
            },
            _ => None,
        };
        let Some(key) = key else { continue };
        if let Some(n) = npc {
            watch.note(n.id, key.clone(), index, n.pos, n.y, n.face);
        }
        seen.insert(e);
        models.request(&st.pack, &key, now);
        // a key change (an NPC taking a player's body, a transformation) replaces the instance; the same NPC changing its
        // look keeps the old one until the new files are read (the game swaps the model, it never shows nothing)
        if let Some((old, k)) = inst.by_placeholder.get(&e).cloned() {
            // a seat changing hands between the pack's character and the player's own: the old one stays until the new one is read
            let own_swap = (key.npc_oid().is_some_and(is_figure_oid) || k.npc_oid().is_some_and(is_figure_oid) || converted::is_skin_key(&key) || converted::is_skin_key(&k)) && models.ready(&key).is_none() && !models.failed(&key);
            if k == key || own_swap || (k.npc_oid().is_some() && k.npc_oid() == key.npc_oid() && models.ready(&key).is_none() && !models.failed(&key)) {
                continue;
            }
            if alive.get(old).is_ok() {
                commands.entity(old).despawn();
            }
            inst.by_placeholder.remove(&e);
            if let Ok(mut vv) = vis.get_mut(e) {
                *vv = Visibility::Inherited;
            }
        }
        let Some(a) = models.ready(&key) else { continue };
        let id = spawn_instance(&mut commands, Some(child_of.parent()), a);
        // `--isolate <seat>`: only that player's model is drawn (capture aid)
        let drawn = match (opts.0.isolate, ph.0) {
            (None, _) => true,
            (Some(super::args::Isolate::Seat(s)), EntityRef::Player(p)) => s == p,
            _ => false,
        };
        if !drawn {
            commands.entity(id).insert(Visibility::Hidden);
        }
        let model_id = match (key.npc_oid(), &models.index) {
            (Some(oid), Some(Ok(ix))) => ix.model_id(oid),
            _ => None,
        };
        commands.entity(id).insert((animate::AnimRun::new(ph.0, key.clone(), model_id), xivsim_render::model::JointPose::default()));
        if a.hide_body {
            info!("XIVSIM_MODEL {key}: body mesh not drawn (models.toml draw = false), joints spawned; capsule hidden (its look is its model effect)");
        }
        inst.by_placeholder.insert(e, (id, key));
        if let Ok(mut vv) = vis.get_mut(e) {
            *vv = Visibility::Hidden;
        }
    }
    // placeholders gone with their root: the instance went with it (recursive despawn); forget it
    inst.by_placeholder.retain(|ph, (id, _)| {
        let keep = seen.contains(ph);
        if !keep && alive.get(*id).is_ok() {
            commands.entity(*id).despawn();
        }
        keep
    });
    // measurement: from the first frame of this fight that has a view until every player has its model
    let first = *timing.0.get_or_insert(now);
    #[cfg(not(target_arch = "wasm32"))]
    if !timing.2 && models.local.is_some() && models.ready(&ModelKey::Npc(chara::CHARA_OID)).is_some() {
        timing.2 = true;
        info!("XIVSIM_LOCAL_DRAWN the local player's own character has its model {:.2} s after the fight's first frame (process time {now:.2} s)", now - first);
    }
    if !timing.1 {
        let drawn = placeholders.iter().filter(|(e, ph, _)| matches!(ph.0, EntityRef::Player(_)) && inst.by_placeholder.contains_key(e)).count();
        let total = placeholders.iter().filter(|(_, ph, _)| matches!(ph.0, EntityRef::Player(_))).count();
        if total >= 8 && drawn >= total {
            timing.1 = true;
            info!("XIVSIM_PARTY_DRAWN {drawn} players have their model {:.2} s after the fight's first frame (process time {now:.2} s)", now - first);
        }
    }
}
