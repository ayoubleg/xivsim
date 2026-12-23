//! The game's VFX in the fight: the pack's game index says which effect goes with which event or state of the
//! client's view; `xivsim-xvfx` plays them on SIM time; `xivsim-render` draws them in the game's frame order.
//! See docs/tech/vfx-in-fight.md for the display rules and the historical trace references.
//! The placement and scale of worn items are covered in docs/tech/npc-re/gear-projection.md.
//!
//! Two kinds of effects:
//! - STATE effects mirror an item of the view and live exactly as long as it: cast glow and omen (an NPC's `cast`),
//!   status loops (`statuses`), tethers (`tethers`), lock-ons of head markers (`headmarkers`), model effects of an NPC.
//!   The sim removes what a mechanic / phase owned when it ends (01 §10.4, §15.3), so they stop with it. On a rewind
//!   they are rebuilt from the new view, advanced to their age.
//! - ONE-SHOT effects start from an event (`ActionEffect` hits at their timeline time, `StatusAdded` hit effect,
//!   `VfxSpawned` lock-on) and end by their own run (or the end of their action timeline). A rewind drops them.
//!
//! Rendering reads the view only; nothing here touches the sim.

mod actors;
mod assets;
mod death;
pub mod index;
pub(super) mod level;
mod omen;
pub(crate) mod rules;
mod seektest;
mod weather;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use bevy::camera::Hdr;
use bevy::core_pipeline::schedule::Core3d;
use bevy::prelude::*;
use bevy::render::view::{Msaa, Tonemapping};
use bevy::render::RenderApp;
use xivsim_render::{frame, GamePostCamera, GamePostPlugin, GamePostSystems, VfxScene};
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{EntityRef, NpcId, Shape, SimEvent, Vec2 as GVec2};
use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::tmb::{TmbData, TmbFile};
use xivsim_xvfx::instance::{ActorFrame, SpawnParams, ENDLESS};
use xivsim_xvfx::kinds::prvt;
use xivsim_xvfx::math::{Basis, Vec3, Xform};

use actors::ActorModel;
use super::actors::{actor_pose, ActorPoses};
use assets::{Loader, Payload};
use index::FxIndex;

use super::control::GameCamera;
use super::{Shown, Static};
use crate::shell::FightApp;

/// Evict the oldest one-shots first when exceeding the simulator's safety cap.
/// Log a warning so dropped effects remain visible in diagnostics.
const MAX_LIVE: usize = 400;
/// A tick jump larger than this (60 Hz ticks) is a seek: the effects are rebuilt.
const SEEK_TICKS: f64 = 90.0;
/// Backward steps of the shown tick under this many ticks are the play clock settling, not a rewind.
const BACK_DRIFT_TICKS: f64 = 1.0;
/// Longest advance of a state effect rebuilt late (AVFX frames at 30 / s).
const MAX_FF_FRAMES: u32 = 300;
/// AVFX clock: 30 frames per second (xvfx `FPS`); TMB frames are 30 per second too (exporter `TmbFps`).
const FPS: f64 = 30.0;
const GROUND_CURSOR: &str = "vfx/common/eff/gl_target1.avfx";
const GROUND_ALLY: &str = "vfx/omen/eff/general_1bpf.avfx";
/// Delay before a cast with no action effect falls back to playing its hits.
const CAST_END_GRACE: f64 = 0.25;
/// Lock-on reported twice (head marker + `VfxSpawned`) within this window is one lock-on.
const LOCKON_DUP_S: f64 = 0.5;
/// A pending hit whose timeline or effect is still loading is dropped after this much phase time.
const LATE_DROP_S: f64 = 2.0;
const MAX_WAITING_ACTIONS: usize = 400;

pub fn install(app: &mut App) {
    app.add_plugins(GamePostPlugin)
        .init_resource::<FxState>()
        .init_resource::<FxCovered>()
        .init_resource::<FxBodies>()
        .fight_update(|| (sync, hide_covered).chain().after(super::control::place_camera).before(super::scene::place_tags))
        .fight_update(|| seektest::seek_test.into_configs())
        .fight_update(|| hide_vfx_bodies.after(sync).after(super::actors::attach_models));
    // the UI stays after the game post chain (as the VFX viewer, main.rs)
    app.sub_app_mut(RenderApp).configure_sets(Core3d, GamePostSystems.before(bevy::ui_render::ui_pass));
    // the render scale: the upscale of the scene to the window comes before the interface of the same (2D) camera
    app.sub_app_mut(RenderApp).configure_sets(bevy::core_pipeline::schedule::Core2d, xivsim_render::upscale::UpscaleSystems.before(bevy::ui_render::ui_pass));
}

/// The fight is over: the effects it loaded and played go (the effect runtime starts again empty), the sky and the
/// colour filter of its level too.
pub fn reset(world: &mut World) {
    super::reset_resource::<FxState>(world);
    super::reset_resource::<FxCovered>(world);
    super::reset_resource::<FxBodies>(world);
    if let Some(mut scene) = world.get_resource_mut::<VfxScene>() {
        scene.world = frame::VfxWorld::new();
        scene.dt = 0.0;
        scene.env = frame::EnvTone::of(2).expect("entry 2");
        scene.sky = None;
        scene.cloud = None;
        scene.screen_fog = false;
        scene.color_filter = false;
        scene.last_stats = Default::default();
        scene.step_us = 0;
    }
}

/// Telegraph sequences an omen effect stands for this frame (the placeholder shape can be hidden for them; it stays
/// the fallback when no omen plays and the debug overlay).
#[derive(Resource, Default)]
pub struct FxCovered {
    pub target_ring: bool,
    /// telegraph seqs
    pub telegraphs: HashSet<u64>,
    /// indices in the view's tether list
    pub tethers: HashSet<usize>,
    /// indices in the strat's waymark list
    pub waymarks: HashSet<usize>,
    /// the level's own border effect plays (fx.toml `hides_deathwall`): the placeholder death wall is hidden
    pub deathwall: bool,
}

/// The placeholder death wall ring (spawned by `scene`).
#[derive(Component)]
pub struct DeathWallShape;

/// The placeholder disc / square of waymark `i` (spawned by `scene`).
#[derive(Component)]
pub struct WaymarkShape(pub usize);

/// Entities whose model effect (index `model_vfx` / `vfx`: the IMC VFX of the model, the effects of an event object's
/// SGB) is playing this frame: that effect IS their visible body (Liquid Rage m0287 vm0001, a draw = false mesh), so
/// the placeholder capsule is hidden for them. Ran after the actors code, which only hides the capsule once a mesh
/// is shown; an entity whose model effect is not playing (no entry, file failed) keeps its capsule.
#[derive(Resource, Default)]
pub struct FxBodies(pub HashSet<EntityRef>);

fn hide_vfx_bodies(bodies: Res<FxBodies>, mut caps: Query<(&super::scene::Placeholder, &mut Visibility)>) {
    for (p, mut vis) in caps.iter_mut() {
        if bodies.0.contains(&p.0) && *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
    }
}

/// The placeholder shape of telegraph `seq` (spawned by `scene`).
#[derive(Component)]
pub struct TelegraphShape(pub u64);

/// The placeholder line of the view's tether `i` (spawned by `scene`).
#[derive(Component)]
pub struct TetherShape(pub usize);

/// Hides the placeholder shape of every telegraph an omen effect stands for this frame, and the line of every tether
/// whose Channeling effect plays; shows them again otherwise (no effect in the index, file missing / failed, omen ended
/// 0.2 s before the cast). `XIVSIM_TELEGRAPHS=1` keeps every shape visible over the effects (debug overlay).
#[allow(clippy::type_complexity)]
fn hide_covered(
    covered: Res<FxCovered>,
    settings: Option<Res<crate::ui::settings::UiSettings>>,
    mut shapes: Query<(&TelegraphShape, &mut Visibility), (Without<TetherShape>, Without<WaymarkShape>, Without<DeathWallShape>)>,
    mut lines: Query<(&TetherShape, &mut Visibility), (Without<TelegraphShape>, Without<WaymarkShape>, Without<DeathWallShape>)>,
    mut marks: Query<(&WaymarkShape, &mut Visibility), (Without<TelegraphShape>, Without<TetherShape>, Without<DeathWallShape>)>,
    mut walls: Query<&mut Visibility, (With<DeathWallShape>, Without<TelegraphShape>, Without<TetherShape>, Without<WaymarkShape>)>,
    mut always: Local<Option<bool>>,
) {
    let always = *always.get_or_insert_with(|| std::env::var("XIVSIM_TELEGRAPHS").is_ok_and(|v| v == "1"));
    let pick = |hide: bool| if !always && hide { Visibility::Hidden } else { Visibility::Inherited };
    // The game-only preset suppresses simulated ground shapes, even on actions
    // with no native omen. Tethers, waymarks and the death wall are independent.
    let native_only = settings.is_some_and(|s| s.telegraph_preset == crate::ui::settings::NATIVE_TELEGRAPHS_ONLY);
    for (t, mut vis) in shapes.iter_mut() {
        let want = pick(native_only || covered.telegraphs.contains(&t.0));
        if *vis != want {
            *vis = want;
        }
    }
    for (t, mut vis) in lines.iter_mut() {
        let want = pick(covered.tethers.contains(&t.0));
        if *vis != want {
            *vis = want;
        }
    }
    for (t, mut vis) in marks.iter_mut() {
        let want = pick(covered.waymarks.contains(&t.0));
        if *vis != want {
            *vis = want;
        }
    }
    for mut vis in walls.iter_mut() {
        let want = pick(covered.deathwall);
        if *vis != want {
            *vis = want;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// npc, aid, cast start tick, index in the action's cast list
    Cast(NpcId, u32, u64, usize),
    /// npc, aid, cast start tick, telegraph seq (u64::MAX = on the caster)
    Omen(NpcId, u32, u64, u64),
    StatusLoop(EntityRef, u32, usize),
    Tether(EntityRef, EntityRef, u32),
    Marker(EntityRef, u32),
    Model(NpcId, usize),
    /// entity, index in its worn pieces' effects (`ActorPose::gear`, docs/tech/chara-import.md section 32)
    Gear(EntityRef, usize),
    /// npc, effect path: carried by the timeline of the clip the npc plays (index `clip_vfx`)
    Clip(NpcId, String),
    /// npc, death tick, C012 index in the configured death clip
    DeathClip(NpcId, u64, usize),
    /// phase, index in the phase's level effects
    Level(u8, usize),
    /// phase shown, index in the level effects of the phase its sky is borrowed from (`Decor::ArenaOnly`)
    Sky(u8, usize),
    /// simulation phase and exact persistent placement (fx.toml `[[level_start]]`)
    LevelStart(u8, usize),
    /// npc, companion event object id, index in its effects (fx.toml `[companions]`)
    Companion(NpcId, u32, usize),
    /// index in the strat's waymark list
    Waymark(usize),
    GroundPreview { confirmed: bool },
    TargetRing(EntityRef, &'static str),
    Once(u64),
}

#[derive(Clone, Copy, Debug)]
enum Attach {
    /// fixed in the world (engine space)
    World(Xform),
    /// A fixed impact with a Target Point binder. The binder reads this same
    /// ground point throughout its run, including when a seek advances it.
    GroundTarget { root: Xform, local: Xform },
    /// follows an actor: host = actor root x `local`
    Actor(EntityRef, Xform),
    /// at an actor's feet (follows its root) without being one of its effects: no bind points, actor scale 1 (an
    /// event object spawned with it has its own scale, ref/model_port/11_liquid_rage_dome.md "bTSc = 1 [I]")
    Feet(EntityRef, Xform),
    /// Follows a held model (set, off hand) and the ElementIds of its own animated skeleton.
    Held(EntityRef, u32, bool),
}

struct Live {
    id: u64,
    key: Key,
    kind: &'static str,
    path: String,
    attach: Attach,
    target: Option<EntityRef>,
    /// (phase tick, release) when the host stops it: the end of its action timeline
    stop_at: Option<(f64, bool)>,
    /// ends by itself (finite run, or an END / KILL clip): kept over a phase change
    finite: bool,
}

#[derive(Clone)]
enum Eff {
    Loading,
    Failed,
    Ready(EffInfo),
}

#[derive(Clone, Copy)]
struct EffInfo {
    idx: usize,
    /// a ring decal fan (DecalRing / Disc with RF < 1): a cone omen
    cone: bool,
    /// some item is bound to a Target binder or stretched by a Linear / Spline binder
    target_bound: bool,
    /// All active binders are point binders at the same origin. A local
    /// circle can leave these on the ground without moving a bone or link.
    root_binder: Option<RootBinder>,
    /// the effect has no binder and its emitters sit in world coordinates: it is not bound to its actor ([`hosted`])
    unbound: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RootBinder {
    Caster,
    Target,
}

/// One C012 record of an action timeline (exporter VfxExport.cs:210-238).
#[derive(Clone, Debug)]
struct HitRec {
    path: String,
    /// on each target (the hit timeline, or bind origin 2) instead of the caster
    on_target: bool,
    /// seconds after the action event: the record's own frame in its timeline, plus, for the hit timeline, the end timeline's
    /// C011 frame (where the hit timeline starts)
    delay: f64,
    /// C012 position (yalm, actor frame) and mean scale
    pos: [f32; 3],
    scale: f64,
    /// TMDH length of its timeline (s) and C012 visibility bit 0
    tl_len: f64,
    release_at_end: bool,
}

/// All records on one timeline share the action's target snapshot. Players can move several
/// yalms between an impact and its C012, especially during a moving stack.
#[derive(Default)]
struct HitTargets {
    ids: Vec<EntityRef>,
    inferred: bool,
    main: Option<EntityRef>,
    roots: Vec<(EntityRef, Xform)>,
}

impl HitTargets {
    /// A target-bound caster effect has one destination for a single area attack. A hit
    /// record placed on each target still uses the entire list.
    fn destinations(&self) -> &[EntityRef] {
        self.main.as_ref().map(std::slice::from_ref).unwrap_or(&self.ids)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum HitSource {
    Action(u32),
    Timeline { oid: u32, row: u32 },
}

impl std::fmt::Display for HitSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Action(id) => write!(f, "action {id}"),
            Self::Timeline { oid, row } => write!(f, "npc {oid} timeline {row}"),
        }
    }
}

impl HitSource {
    fn action(self) -> Option<u32> {
        match self {
            Self::Action(id) => Some(id),
            Self::Timeline { .. } => None,
        }
    }
}

#[derive(Clone)]
struct HitSnapshot {
    source: HitSource,
    src: EntityRef,
    targets: Arc<HitTargets>,
    pos: Option<GVec2>,
    /// Root at the event (a caster removed before the hit keeps its place).
    src_root: Option<Xform>,
    /// What the placement reads, taken at the EVENT (the snapshot of the action), not when the hit is due: the players
    /// inside the action's shape when the event named none, the main target of one area attack, and the bearings of
    /// the cones drawn at the caster's feet. A hit due later (its C011 / C012 frame) stays where the snapshot was.
    cones: Vec<f64>,
    /// Phase tick of the event. A cone drawn by the same script step as the event (`show_cone` then `effect`) is only in
    /// the view from the NEXT tick: `cones` is empty at the event, and is read again one tick later (`cones_open`,
    /// well before a hit delayed by 40 ticks plays and the 0.4 s cone is gone), or the effect would follow the
    /// caster's facing instead of the cone.
    event_at: f64,
    cones_open: bool,
    /// Scheduled by the cast end alone (no effect event seen yet): the action's real effect event, when it comes before
    /// this hit has played, replaces it (the same action never plays its hits twice).
    fallback: bool,
    /// From an event of the past played again after a seek (`WorldView::recent_actions`): the hit starts at its age
    replay: bool,
}

impl HitSnapshot {
    fn replaced_by(&self, src: EntityRef, aid: u32) -> bool {
        self.fallback && self.src == src && self.source == HitSource::Action(aid)
    }

    fn observe_next_tick(&mut self, v: &WorldView, frames: &Frames, now: f64, rules: &rules::FxRules) {
        if self.cones_open && now >= self.event_at + 1.0 {
            self.cones = cones_at(v, self.src, self.event_at, rules).unwrap_or_default();
            if self.src_root.is_none() {
                self.src_root = frames.get(&self.src).map(|src| src.root);
            }
            self.cones_open = false;
        }
    }
}

struct WaitingHitTimeline {
    snapshot: HitSnapshot,
    deadline: f64,
}

struct PendingHit {
    due: f64,
    rec: HitRec,
    snapshot: HitSnapshot,
    catch_up: bool,
}

impl PendingHit {
    fn age(&self, now: f64) -> f64 {
        ((now - self.due) / 60.0).max(0.0)
    }

    fn timing(&self, now: f64) -> HitTiming {
        HitTiming {
            age: if self.catch_up || self.snapshot.replay { self.age(now) } else { 0.0 },
            stop: (self.rec.tl_len > 0.0).then(|| ((self.rec.tl_len - self.rec.delay).max(0.0), self.rec.release_at_end)),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct HitTiming {
    age: f64,
    /// Seconds after the hit's C012, with the timeline's release flag.
    stop: Option<(f64, bool)>,
}

#[derive(Default)]
struct FrameStats {
    spawned: u32,
    window: f64,
}

#[derive(Resource, Default)]
pub struct FxState {
    started: bool,
    /// the territory's environment file was read (or has none / failed): `EnvTone::of` answers from it (weather.rs)
    envb_done: bool,
    /// the weather id whose sky volume is in `VfxScene::sky` (or is known to have none)
    sky_for: Option<u32>,
    /// the cloud numbers `(alt, main)` whose textures are in `VfxScene::cloud` (or are known to be absent from the pack)
    cloud_for: Option<(u32, u32)>,
    /// `XIVSIM_WEATHER=<id>`: shows that entry of the environment file whatever the scripts play (checks of fog and sky)
    weather_override: Option<u32>,
    disabled: bool,
    /// `XIVSIM_FX_TRACE=1`: one log line per started effect (its file stem is the name the game spawns it by)
    trace: bool,
    /// phase seconds of the current frame (for the trace)
    now_s: f64,
    index: Arc<FxIndex>,
    /// the pack's fx.toml (rules.rs)
    rules: Arc<rules::FxRules>,
    loader: Option<Loader>,
    effects: HashMap<String, Eff>,
    /// by-name caster bind ids of each loaded effect file (the weapon effects' bind points, `bind_point_bones`)
    bind_ids: HashMap<String, Vec<i32>>,
    bytes: HashMap<String, Option<Arc<Vec<u8>>>>,
    hits: HashMap<HitSource, Vec<HitRec>>,
    /// Active casts and party actions can resolve on the first ticks of a training start.
    early_timelines: Vec<u32>,
    death_clips: HashMap<u32, Option<death::Clip>>,
    death_ticks: HashMap<NpcId, u64>,
    /// Invisible directional emitters can spawn, hit and leave between two views.
    /// Only their transforms survive, never a model or a targetable entity.
    helper_roots: HashMap<NpcId, Xform>,
    models: HashMap<BindSource, ActorModel>,
    live: Vec<Live>,
    omen_owners: omen::Owners,
    waiting_hit_timelines: Vec<WaitingHitTimeline>,
    pending: Vec<PendingHit>,
    /// state keys whose effect ended by itself while the key stays in the view (no respawn)
    done: HashSet<Key>,
    last_tick: Option<f64>,
    last_epoch: u32,
    last_phase: Option<u8>,
    /// casts seen last frame: key -> (src, aid, start tick, cast seconds)
    casts: HashMap<(NpcId, u32, u64), f64>,
    /// start tick of the latest cast of each (npc, action) seen: the anchor of `[[model_vfx]]` windows (rules.rs), which
    /// open after the cast ended
    model_casts: HashMap<(NpcId, u32), u64>,
    /// last ActionEffect phase tick per (src, aid)
    effect_seen: HashMap<(EntityRef, u32), u64>,
    /// last lock-on spawn per (actor, file stem): phase seconds
    lock_seen: HashMap<(EntityRef, String), f64>,
    /// events received, waiting for the view's clock to reach them
    queue: Vec<xivsim_sim_core::StampedEvent>,
    /// level effects of each phase id, once resolved (level.rs)
    level_sets: HashMap<String, Arc<level::LevelSet>>,
    level_builds: HashMap<String, level::Building>,
    /// Stable ids for the few manual placements selected by the pack.
    manual_placements: Vec<(String, Xform, crate::game::arena::VfxKey)>,
    /// borrowed skies (`Decor::ArenaOnly`, `[arena_only_sky]`): steady state of the effects of a group's order mask, by
    /// (group file, mask)
    sky_steady: HashMap<(String, u16), Arc<BTreeMap<u32, (bool, Vec<i64>)>>>,
    /// per running level effect, how many of the trigger records the group timelines fired on it (`LevelSwitch::fired`) it
    /// already got
    level_sent: HashMap<Key, usize>,
    warned: HashSet<String>,
    serial: u64,
    /// video setting "share of the decorative effects" (1.0 = all) and the running count it thins (`play_hit`)
    density: f32,
    hit_count: u64,
    stats: FrameStats,
    /// what the sound effects read (`game::audio`): requests for the sounds of timelines and effects; off without an audio pack
    pub(crate) snd: super::audio::Tap,
    /// The sound tap of the frame that rebuilt the effects (a seek), put aside so that nothing it rebuilds is heard (a sound
    /// that is over is not played again, one still going is not restarted at its beginning); given back by the next frame.
    muted: Option<super::audio::Tap>,
    /// The events of `WorldView::recent_actions` are being played again (the frame that rebuilt the effects): their hits are
    /// marked, and they start at their age.
    replaying: bool,
}

fn norm(p: &str) -> String {
    p.to_ascii_lowercase().replace('\\', "/")
}

/// Preload the actions named by this phase's scripts, timeline and parameters.
/// Full pulls use the entire index. Unlisted actions are still loaded on first use.
fn phase_scope(st: &Static) -> Option<std::collections::HashSet<i64>> {
    let pid = match &st.req.mode {
        xivsim_sim_core::RunMode::Mechanic { phase, .. } | xivsim_sim_core::RunMode::Phase { phase, .. } => phase.clone(),
        xivsim_sim_core::RunMode::FullPull => return None,
    };
    let dir = st.pack.phase(&pid)?.dir.clone();
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    let mut set = std::collections::HashSet::new();
    for (path, f) in &st.pack.files {
        if !path.as_str().starts_with(&prefix) {
            continue;
        }
        for tok in f.text().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|t| !t.is_empty()) {
            if let Some(v) = st.pack.ids.consts.get(tok) {
                set.insert(*v);
            } else if let Ok(n) = tok.parse::<i64>() {
                set.insert(n);
            }
        }
    }
    Some(set)
}

impl FxState {
    fn replace_fallback_hits(&mut self, src: EntityRef, aid: u32) {
        self.pending.retain(|p| !p.snapshot.replaced_by(src, aid));
        self.waiting_hit_timelines.retain(|p| !p.snapshot.replaced_by(src, aid));
    }

    fn enqueue_timeline_hits(&mut self, snapshot: HitSnapshot, recs: Vec<HitRec>, catch_up: bool) {
        self.pending.extend(recs.into_iter().map(|rec| PendingHit {
            due: (snapshot.event_at + rec.delay * 60.0).max(snapshot.event_at + 1.0),
            rec,
            snapshot: snapshot.clone(),
            catch_up,
        }));
    }

    fn poll_hit_timelines(&mut self, now: f64) {
        for waiting in std::mem::take(&mut self.waiting_hit_timelines) {
            let source = waiting.snapshot.source;
            if now >= waiting.deadline {
                self.warn_once(format!("{source}: hit timelines did not load in time"));
                continue;
            }
            if let Some(recs) = self.timeline_hits(source) {
                self.enqueue_timeline_hits(waiting.snapshot, recs, true);
            } else {
                self.waiting_hit_timelines.push(waiting);
            }
        }
    }

    fn caster_root(&self, frames: &Frames, src: EntityRef) -> Option<Xform> {
        frames.get(&src).map(|f| f.root).or_else(|| match src {
            EntityRef::Npc(id) => self.helper_roots.get(&id).copied(),
            EntityRef::Player(_) => None,
        })
    }

    /// The actor table is already loaded even when effects are muted.
    pub(crate) fn ring_npc(&self, oid: u32) -> Option<&index::NpcEntry> {
        self.index.npcs.get(&oid)
    }

    /// Files still being read, or effects not yet built (capture gate: `--shot` waits until this is false).
    pub fn busy(&self) -> bool {
        self.loader.as_ref().is_some_and(|l| l.sent > l.received) || self.effects.values().any(|e| matches!(e, Eff::Loading))
    }

    /// Files read so far and files asked for so far (loading screen).
    pub fn progress(&self) -> (usize, usize) {
        self.loader.as_ref().map_or((0, 0), |l| (l.received, l.sent))
    }

    fn warn_once(&mut self, key: String) {
        if self.warned.insert(key.clone()) {
            warn!("XIVSIM_FX {key}");
        }
    }

    fn eff(&mut self, path: &str) -> Option<EffInfo> {
        let p = norm(path);
        match self.effects.get(&p) {
            Some(Eff::Ready(i)) => Some(*i),
            Some(_) => None,
            None => {
                self.effects.insert(p.clone(), Eff::Loading);
                if let Some(l) = self.loader.as_mut() {
                    l.request_avfx(&p);
                }
                None
            }
        }
    }

    fn failed(&self, path: &str) -> bool {
        matches!(self.effects.get(&norm(path)), Some(Eff::Failed))
    }

    fn raw(&mut self, path: &str) -> Option<Arc<Vec<u8>>> {
        let p = norm(path);
        match self.bytes.get(&p) {
            Some(b) => b.clone(),
            None => {
                if let Some(l) = self.loader.as_mut() {
                    if !l.was_requested(&p) {
                        l.request_bytes(&p);
                    }
                }
                None
            }
        }
    }

    /// A raw file for the level walk: ready, loading (requested now if needed) or failed.
    fn raw_state(&mut self, path: &str) -> level::Raw {
        let p = norm(path);
        match self.bytes.get(&p) {
            Some(Some(b)) => level::Raw::Ready(b.clone()),
            Some(None) => level::Raw::Failed,
            None => {
                if let Some(l) = self.loader.as_mut() {
                    if !l.was_requested(&p) {
                        l.request_bytes(&p);
                    }
                }
                level::Raw::Loading
            }
        }
    }

    fn prepare_death_clips(&mut self) {
        let rules = self.rules.clone();
        for (&oid, path) in &rules.death_clip_pap {
            if self.death_clips.contains_key(&oid) {
                continue;
            }
            let clip = match self.raw_state(path) {
                level::Raw::Loading => continue,
                level::Raw::Failed => None,
                level::Raw::Ready(bytes) => match death::Clip::from_pap(&bytes) {
                    Ok(clip) => {
                        for cue in &clip.cues {
                            self.eff(&cue.path);
                        }
                        Some(clip)
                    }
                    Err(e) => {
                        self.warn_once(format!("death clip {path}: {e}"));
                        None
                    }
                },
            };
            self.death_clips.insert(oid, clip);
        }
    }

    /// The steady state the order mask `flag` leaves the effects of the shared group file `group` in
    /// ([`crate::game::arena::steady_vfx`]); `None` while the file loads or when it does not parse.
    fn sky_steady(&mut self, group: &str, flag: u16) -> Option<Arc<BTreeMap<u32, (bool, Vec<i64>)>>> {
        let k = (norm(group), flag);
        if let Some(s) = self.sky_steady.get(&k) {
            return Some(s.clone());
        }
        let bytes = match self.raw_state(group) {
            level::Raw::Ready(b) => b,
            level::Raw::Loading => return None,
            level::Raw::Failed => {
                self.warn_once(format!("borrowed sky: {group} not readable"));
                return None;
            }
        };
        let sg = match xivsim_xivformats::sgb::SgbFile::parse(&bytes) {
            Ok(s) => s,
            Err(e) => {
                self.warn_once(format!("borrowed sky: {group}: {e}"));
                return None;
            }
        };
        let clips = sg.clips();
        let slots = sg.slots().unwrap_or_else(|| std::array::from_fn(|i| (i < clips.len()).then_some(i)));
        let s = Arc::new(crate::game::arena::steady_vfx(&clips, &slots, flag));
        info!("XIVSIM_FX borrowed sky: group {group} mask {flag:#06x} -> effects {:?}", s);
        self.sky_steady.insert(k, s.clone());
        Some(s)
    }

    /// The level effects of a phase (`None` while its layout files load, or when the index has no layers for it).
    fn level_set(&mut self, territory: &str, phase: &str) -> Option<Arc<level::LevelSet>> {
        if let Some(s) = self.level_sets.get(phase) {
            return Some(s.clone());
        }
        let te = self.index.territories.get(territory)?;
        let mut layers = te.phases.get(phase)?.clone();
        // An effects layer (`vfx.lgb`) with no `phase` key plays in every phase, unless the territory's phases list effects layers
        // themselves (`phase.pN` `layers = [.., "vfx.lgb:VFX_001"]`): then they follow that key like the model layers (a layer
        // absent from the list of the phase is not played). A pack that lists none (TEA) keeps the common effects in all phases.
        let is_fx = |l: &(String, String)| l.0.rsplit('/').next() == Some("vfx.lgb");
        let phased_fx = te.phases.values().any(|p| p.iter().any(is_fx));
        for l in &te.common {
            if phased_fx && is_fx(l) {
                continue;
            }
            if !layers.contains(l) {
                layers.push(l.clone());
            }
        }
        let mut build = self.level_builds.remove(phase).unwrap_or_default();
        let use_obsets = self.rules.level_obsets;
        let Some(set) = level::collect(&layers, &mut |p| self.raw_state(p), &mut build, use_obsets) else {
            self.level_builds.insert(phase.to_owned(), build);
            return None;
        };
        if use_obsets {
            info!("XIVSIM_FX obset {territory} {phase}: {} VFX placements with weather tracks", set.obset_count());
        }
        info!(
            "XIVSIM_FX level {territory} {phase}: {} auto-play effects in layers {:?}, {} VFX instances without IsAutoPlay not started, {} file errors {:?}",
            set.effects.len(),
            layers.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
            set.not_auto,
            set.errors.len(),
            set.errors
        );
        for (p, x) in &set.effects {
            info!("XIVSIM_FX level effect {p} at ({:.1}, {:.1}, {:.1})", x.origin.x, x.origin.y, x.origin.z);
        }
        for p in &set.not_auto_paths {
            info!("XIVSIM_FX level effect {p}: not IsAutoPlay, not started");
        }
        // every instance, not only the default ones: a timeline may switch any of them on
        for e in &set.all {
            self.eff(&e.path);
        }
        let set = Arc::new(set);
        self.level_sets.insert(phase.to_string(), set.clone());
        Some(set)
    }

    fn prime_action(&mut self, aid: u32) {
        let ix = self.index.clone();
        let Some(entry) = ix.actions.get(&aid) else { return };
        if self.early_timelines.contains(&aid) {
            return;
        }
        for path in [&entry.tmb_end, &entry.tmb_hit].into_iter().flatten() {
            self.raw(path);
        }
        let rules = self.rules.clone();
        for path in &entry.cast {
            self.eff(rules.action_vfx_path(path));
        }
        if let Some(path) = &entry.omen {
            self.eff(path);
        }
        self.early_timelines.push(aid);
    }

    /// A checkpoint can land just before a cast resolves. Prime current casts and
    /// the first few snapshots even when the network view hasn't arrived yet.
    /// The HUD is just a preload hint, never a source of simulation events.
    fn prime_opening(&mut self, st: &Static, shown: &Shown) {
        use xivsim_sim_core::{ActionEffectKind, RunMode};
        let opening = if let Some(v) = &shown.view {
            for cast in v.npcs.iter().filter_map(|n| n.cast.as_ref()) {
                self.prime_action(cast.aid);
            }
            st.defs.phases.get(v.phase as usize).map(|p| (p, v.phase_tick as f64 / f64::from(xivsim_sim_core::TICK_HZ)))
        } else {
            st.opening()
        };
        if let Some((phase, t)) = opening {
            if let Some(files) = st.pack.phase(&phase.id) {
                for row in &files.hud_timeline {
                    if (t - CAST_END_GRACE..=t + LATE_DROP_S).contains(&row.t) {
                        self.prime_action(row.aid);
                        for &alt in &row.alt {
                            self.prime_action(alt);
                        }
                    }
                }
            }
        }
        // A player action comes from the party loadout, so scanning the phase scripts alone can miss it.
        for action in &st.defs.actions {
            let (phase, ground) = match action.effect {
                ActionEffectKind::GroundLimitBreak { phase, .. } => (phase, true),
                ActionEffectKind::TankLimitBreak { phase, .. } => (phase, false),
                _ => continue,
            };
            if (!matches!(st.req.mode, RunMode::FullPull) && opening.is_some_and(|(p, _)| p.index != phase))
                || !xivsim_sim_core::Slot::ALL.into_iter().any(|s| st.defs.actions_for(s, &st.personal_jobs).is_some_and(|keys| keys.contains(&action.key)))
            {
                continue;
            }
            if ground {
                self.eff(GROUND_CURSOR);
                self.eff(GROUND_ALLY);
            }
            self.prime_action(action.id);
        }
    }

    fn prime_hits(&mut self) {
        let mut pending = std::mem::take(&mut self.early_timelines);
        pending.retain(|&aid| self.timeline_hits(HitSource::Action(aid)).is_none());
        self.early_timelines = pending;
    }

    /// Starts loading everything the index names (effects, action timelines, actor skeletons and EID tables).
    /// `scope`: the ids the selected phase's scripts name; the actions of other phases are then left to
    /// the on-demand path (`eff` / `raw` on first use) instead of being downloaded up front.
    fn preload(&mut self, scope: Option<&std::collections::HashSet<i64>>) {
        let ix = self.index.clone();
        let rules = self.rules.clone();
        let wanted = |id: &u32| scope.is_none_or(|s| s.contains(&(*id as i64)));
        if scope.is_none() {
            for p in &ix.effects {
                self.eff(p);
            }
        } else {
            for (id, a) in &ix.actions {
                if wanted(id) {
                    for p in a.cast.iter().chain(&a.hit) {
                        self.eff(rules.action_vfx_path(p));
                    }
                    if let Some(p) = &a.omen {
                        self.eff(p);
                    }
                }
            }
            let others: Vec<String> = ix
                .statuses
                .values()
                .flat_map(|e| e.hit.iter().chain(e.loops.iter()).chain(e.loops_by_param.values().flatten()))
                .chain(ix.tethers.values())
                .chain(ix.lockons.values())
                .chain(ix.markers.values())
                .chain(ix.extra_effects.iter())
                .cloned()
                .chain(ix.npcs.values().flat_map(|n| n.effects.iter().map(|e| e.path.clone())))
                .collect();
            for p in &others {
                self.eff(p);
            }
        }
        for a in ix.actions.iter().filter(|(id, _)| wanted(id)).map(|(_, a)| a) {
            if scope.is_none() {
                for p in a.cast.iter().chain(&a.hit) {
                    let replacement = rules.action_vfx_path(p);
                    if replacement != p.as_str() {
                        self.eff(replacement);
                    }
                }
            }
            for t in [&a.tmb_start, &a.tmb_end, &a.tmb_hit].into_iter().flatten() {
                self.raw(t);
            }
        }
        for cue in ix.npc_timelines.values() {
            for p in [&cue.tmb_end, &cue.clip_timeline].into_iter().flatten() {
                self.raw(p);
            }
        }
        for n in ix.npcs.values() {
            for f in [&n.skeleton, &n.eid].into_iter().flatten() {
                self.raw(f);
            }
        }
        for r in ix.races.values() {
            for f in [&r.skeleton, &r.eid].into_iter().flatten() {
                self.raw(f);
            }
        }
    }

    /// Indexed models are shared across every spawn of an OID (or party seat).
    /// The live pose still supplies each actor's own stature and animated bones.
    fn model_of(&mut self, st: &Static, source: BindSource) -> ActorModel {
        if let Some(model) = self.models.get(&source) {
            return model.clone();
        }
        let index = self.index.clone();
        let (eid, skel, scale) = match source {
            BindSource::Npc(oid) => {
                let n = index.npcs.get(&oid);
                (n.and_then(|n| n.eid.as_deref()), n.and_then(|n| n.skeleton.as_deref()), n.map_or(1.0, |n| n.scale))
            }
            BindSource::Player(s) => {
                let folder = st.pack.party_roles.get(s.key()).and_then(|r| r.player.as_deref()).unwrap_or_default();
                let race = index.player_race.get(folder).and_then(|name| index.races.get(name));
                (race.and_then(|r| r.eid.as_deref()), race.and_then(|r| r.skeleton.as_deref()), 1.0)
            }
        };
        // Loading is different from an absent or failed file. In particular the EID
        // can arrive before the rest skeleton, which must not freeze a partial model.
        let mut pending = false;
        let mut read = |path: &str| match self.raw_state(path) {
            level::Raw::Ready(b) => Some(b),
            level::Raw::Loading => { pending = true; None }
            level::Raw::Failed => None,
        };
        let records = eid.and_then(&mut read);
        let skeleton = skel.and_then(&mut read);
        let records = records.and_then(|b| match actors::eid_records(&b) {
            Ok(r) => Some(Arc::new(r)),
            Err(err) => {
                self.warn_once(format!("eid {source:?}: {err}"));
                None
            }
        });
        let skeleton = skeleton.and_then(|b| match actors::RestSkeleton::parse(&b) {
            Ok(s) => Some(Arc::new(s)),
            Err(err) => {
                self.warn_once(format!("skeleton {source:?}: {err}"));
                None
            }
        });
        let model = ActorModel { records, skeleton, scale };
        if !pending {
            self.models.insert(source, model.clone());
        }
        model
    }

    /// The hit records of an action from its end / hit timelines (`None` while a timeline is loading).
    fn timeline_hits(&mut self, source: HitSource) -> Option<Vec<HitRec>> {
        if let Some(h) = self.hits.get(&source) {
            return Some(h.clone());
        }
        let a = match source {
            HitSource::Action(id) => self.index.actions.get(&id),
            HitSource::Timeline { oid, row } => self.index.npc_timelines.get(&(oid, row)),
        }?.clone();
        let mut out = Vec::new();
        let mut any_tmb = false;
        let mut hit_start = 0.0;
        for (tl, on_hit, is_clip) in [(&a.tmb_end, false, false), (&a.tmb_hit, true, false), (&a.clip_timeline, false, true)] {
            let Some(path) = tl else { continue };
            let bytes = match self.bytes.get(&norm(path)) {
                Some(Some(b)) => b.clone(),
                Some(None) => continue,
                None => {
                    self.raw(path);
                    return None;
                }
            };
            // The collector only selects single-clip PAPs. Their TMLB runs
            // from the actor cue, independently of the action's hit frame.
            let mut clip_name = None;
            let parsed = if is_clip {
                let pap = match PapFile::parse_header(&bytes) {
                    Ok(pap) if pap.animations.len() == 1 => pap,
                    Ok(_) => {
                        self.warn_once(format!("npc timeline {path}: expected a single clip"));
                        continue;
                    }
                    Err(e) => {
                        self.warn_once(format!("npc timeline {path}: {e}"));
                        continue;
                    }
                };
                clip_name = Some(pap.animations[0].name.clone());
                TmbFile::parse(&pap.timelines)
            } else {
                TmbFile::parse(&bytes)
            };
            let tmb = match parsed {
                Ok(t) => t,
                Err(e) => {
                    self.warn_once(format!("tmb {path}: {e}"));
                    continue;
                }
            };
            any_tmb = true;
            // The game's rule (reverse-31/32, `ref/apricot_port/time/action_effect_apply_trigger_r31.md` §3): the end timeline plays
            // its entries at their own frames; the hit timeline of the action starts when the end timeline's first C011 fires.
            // (The sim's earlier rule H52 moved the END timeline's effects to C011 and left the hit timeline's at its own frames:
            // a second late for the end effects, whose AVFX put their burst at that very frame; the sounds followed them.)
            if !on_hit && !is_clip {
                hit_start = tmb.items.iter().find(|i| i.magic == "C011").map(|i| f64::from(i.time) / FPS).unwrap_or(0.0);
            }
            let offset = if on_hit { hit_start } else { 0.0 };
            // A loop already follows the active pose through Key::Clip.
            let loops = match (source, clip_name.as_deref()) {
                (HitSource::Timeline { oid, .. }, Some(name)) => self.index.npcs.get(&oid).and_then(|n| n.clip_vfx.get(name)),
                _ => None,
            };
            for it in &tmb.items {
                let TmbData::Vfx(e) = &it.data else { continue };
                if e.path.is_empty() {
                    continue;
                }
                let model = a.caster_model.clone().unwrap_or_default();
                let p = norm(&e.path.replace("[SKL_ID]", &model));
                if loops.is_some_and(|paths| paths.iter().any(|path| norm(path) == p)) {
                    continue;
                }
                let delay = offset + f64::from(it.time) / FPS;
                let sc = e.scale;
                let mean = f64::from(sc[0] + sc[1] + sc[2]) / 3.0;
                out.push(HitRec {
                    path: self.rules.action_vfx_path(&p).to_owned(),
                    on_target: on_hit || e.bind_origin1 == 2,
                    delay,
                    pos: e.position,
                    scale: if mean > 0.001 { mean } else { 1.0 },
                    tl_len: offset + f64::from(tmb.length) / FPS,
                    release_at_end: e.visibility & 1 != 0,
                });
            }
        }
        if !any_tmb {
            // no timeline: the index's hit files on the caster at the event (declared fallback)
            for h in &a.hit {
                let path = norm(h);
                out.push(HitRec { path: self.rules.action_vfx_path(&path).to_owned(), on_target: false, delay: 0.0, pos: [0.0; 3], scale: 1.0, tl_len: 0.0, release_at_end: false });
            }
        }
        for h in &out {
            self.eff(&h.path);
        }
        self.hits.insert(source, out.clone());
        Some(out)
    }
}

#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq)]
enum BindSource {
    Npc(u32),
    Player(xivsim_sim_core::Slot),
}

/// Entities of the current view only. Keep the two tables and the scratch
/// space for EID points across frames. No stale key can survive a seek.
#[derive(Default)]
pub(crate) struct Frames {
    spare: Vec<ActorFrame>,
    missing: Vec<String>,
    map: HashMap<EntityRef, (ActorFrame, f64, f64)>,
    /// (entity, model set, off hand) -> held host with the requested element frames.
    held: HashMap<(EntityRef, u32, bool), ActorFrame>,
}

impl Frames {
    fn held(&self, e: &EntityRef, set: u32, off_hand: bool) -> Option<&ActorFrame> {
        self.held.get(&(*e, set, off_hand))
    }
    fn get(&self, e: &EntityRef) -> Option<&ActorFrame> {
        self.map.get(e).map(|x| &x.0)
    }
    /// (model scale for bTSc, hitbox radius)
    fn scale(&self, e: &EntityRef) -> f64 {
        self.map.get(e).map(|x| x.1).unwrap_or(1.0)
    }
    fn radius(&self, e: &EntityRef) -> f64 {
        self.map.get(e).map(|x| x.2).unwrap_or(0.5)
    }

    fn rebuild(&mut self, fx: &mut FxState, st: &Static, v: &WorldView, poses: &ActorPoses) {
        self.spare.extend(self.map.drain().map(|(_, (f, _, _))| f));
        self.held.clear();
        // One walk in view order. Looking each actor back up by id for its root,
        // model and radius used to scan the entire NPC list three times.
        let players = v.players.iter().map(|p| (
            EntityRef::Player(p.slot), BindSource::Player(p.slot),
            actors::root_frame(p.pos, p.y, p.face.unwrap_or(0.0)), 0.5,
        ));
        let npcs = v.npcs.iter().map(|n| (
            EntityRef::Npc(n.id), n.body_of.map_or(BindSource::Npc(n.oid), BindSource::Player),
            actors::root_frame(n.pos, n.y, n.face), n.hitbox,
        ));
        for (e, source, root, radius) in players.chain(npcs) {
            let m = fx.model_of(st, source);
            self.missing.clear();
            let pose = actor_pose(poses, &e);
            let mut frame = self.spare.pop().unwrap_or_default();
            m.frame(root, pose, &mut self.missing, &mut frame);
            if !self.missing.is_empty() {
                self.missing.sort();
                self.missing.dedup();
                fx.warn_once(format!("bind points of {e:?}: bones {:?} not in the skeleton, those records sit at the actor root", self.missing));
            }
            if let Some(pose) = pose {
                for h in pose.held.iter() {
                    let ids = pose.gear.iter().find(|g| g.weapon == Some((h.set, h.off_hand)))
                        .and_then(|g| fx.bind_ids.get(&g.path)).map_or(&[][..], Vec::as_slice);
                    if let Some(host) = m.held_frame(pose, h, ids) {
                        self.held.insert((e, h.set, h.off_hand), host);
                    }
                }
            }
            let scale = pose.map_or(m.scale, |p| f64::from(p.scale));
            self.map.insert(e, (frame, scale, radius));
        }
    }
}

/// A running effect owns a snapshot. Reuse its points without sharing a live
/// buffer with a frozen actor or a released effect playing its tail.
fn refresh_host(slot: &mut Option<ActorFrame>, frame: Option<&ActorFrame>) {
    if let Some(f) = frame {
        let saved = slot.get_or_insert_with(ActorFrame::default);
        saved.root = f.root;
        saved.points.clone_from(&f.points);
    } else {
        *slot = None;
    }
}

/// Identify cone omens (ring decal fan, RF < 1) and target, linear and spline binders.
fn eff_info(def: &xivsim_xvfx::def::EffectDef, idx: usize) -> EffInfo {
    use xivsim_xivformats::avfx::chunk::ChunkList;
    let cone = def.particles.iter().any(|p| {
        matches!(p.kind, prvt::DECAL_RING | prvt::DISC)
            && p.src.raw.child("Data").and_then(|d| xivsim_xvfx::def::raw_f(d, "RF")).is_some_and(|rf| rf < 0.999)
    });
    let mut target_bound = false;
    let mut root_binder = None;
    let mut all_root_points = true;
    for (ti, tl) in def.file.timelines.iter().enumerate() {
        for ii in 0..tl.items.len() {
            if let Some(b) = def.item_binder(ti, ii) {
                if b.is_target() || matches!(b.kind, 1 | 2 | 4) {
                    target_bound = true;
                }
                let origin = if b.is_target() { RootBinder::Target } else { RootBinder::Caster };
                all_root_points &= b.is_point() && matches!(b.target_point, 0..=2)
                    && root_binder.is_none_or(|other| other == origin);
                root_binder = Some(origin);
            }
        }
    }
    // no binder AND emitters written in world coordinates (an emitter at the arena's centre): see [`hosted`]
    let c = xivsim_sim_core::geom::CENTER;
    let world_placed = def.binders.is_empty()
        && def.emitters.iter().any(|e| {
            let first = |a: usize| e.pos.k[a].v.first().copied();
            matches!((first(0), first(2)), (Some(x), Some(z)) if (x - c.x).abs() < 1.0 && (z - c.z).abs() < 1.0)
        });
    EffInfo { idx, cone, target_bound, root_binder: root_binder.filter(|_| all_root_points), unbound: world_placed }
}

/// Where an effect started on an actor plays. An effect WITHOUT any binder (`BdCn` = 0) whose emitters are written in
/// the world's coordinates is not bound to its actor. Seen on `m0598_cst1_c0c` (cast effect of Temporal Prison 18583):
/// its eight emitters sit at (100, y, 100) = the arena's centre and its domes are 40 to 90 wide (file values).
/// Binder-less effects whose emitters sit at the local origin (the ground effects of event objects such as the
/// Plasmasphere zone `b0993yuka1_o`, hit effects) are NOT world-placed: they play on their actor, as before this rule
/// (it had moved every binder-less effect to the arena centre, so the Heavy zones of Inception drew under the boss).
/// [Inferred] for the rule itself (the client code that hosts a binder-less effect was not read). The host is the world frame seen as every other host of this layer is (`level::engine_host`:
/// local X flipped so the basis stays proper), with the flip taken about the arena's centre line so the emitters keep
/// their place.
fn hosted(info: EffInfo, attach: Attach) -> Attach {
    if info.unbound && matches!(attach, Attach::Actor(..)) {
        let c = xivsim_sim_core::geom::CENTER;
        // column-major identity translated by (2 cx, 0, 0)
        let mut m = [0.0f32; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        m[12] = 2.0 * c.x as f32;
        return Attach::World(level::engine_host(&m));
    }
    attach
}

fn ground_preview_layer(point: crate::ui::fight::ground::GroundPoint) -> Option<(&'static str, [f64; 3])> {
    let r = f64::from(point.radius);
    if !point.at.is_finite() || !r.is_finite() || r <= 0.0 {
        return None;
    }
    if point.confirmed {
        // Omen 1 PathAlly. RestrictYScale is set and LargeScale is clear.
        return Some((GROUND_ALLY, omen::load_scale(r, 0.0, r, true, 0)));
    }
    // At unit scale gl_target1 measures one yalm from centre to rim.
    // Show the actual footprint under the cursor, without stretching it vertically.
    point.valid.then_some((GROUND_CURSOR, [r, 1.0, r]))
}

fn set_ground_preview_ready(ground: Option<&mut crate::ui::fight::ground::GroundPreview>, ready: bool) {
    if let Some(ground) = ground {
        if ground.native_ready != ready {
            ground.native_ready = ready;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn sync(
    mut fx: ResMut<FxState>,
    mut scene: ResMut<VfxScene>,
    mut covered: ResMut<FxCovered>,
    mut bodies: ResMut<FxBodies>,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    opts: Res<super::Opts>,
    real: Res<Time<Real>>,
    poses: Res<ActorPoses>,
    switch: Option<Res<crate::game::arena::LevelSwitch>>,
    (decor, arena, mut ground, selection, hold): (
        Option<Res<crate::game::arena::Decor>>,
        Option<Res<crate::game::arena::ArenaState>>,
        Option<ResMut<crate::ui::fight::ground::GroundPreview>>,
        Option<Res<crate::ui::fight::target_ring::Selection>>,
        Res<super::LoadHold>,
    ),
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
    mut cams: Query<(Entity, &Transform, &mut Camera3d, Option<&GamePostCamera>, &Camera, Has<bevy::core_pipeline::prepass::DepthPrepass>), With<GameCamera>>,
    mut commands: Commands,
    mut quantum: Local<f64>,
    mut frames: Local<Frames>,
) {
    covered.target_ring = false;
    let fx = &mut *fx;
    if let Some(s) = fx.muted.take() {
        // the frame that rebuilt the effects is over: sounds are heard again
        fx.snd = s;
    }
    let scene: &mut VfxScene = &mut scene;
    fx.density = quality.as_deref().map_or(1.0, |q| q.vfx_density);
    // --- the game camera renders through the game post chain (encode -> vfx -> adapt -> tone map) -----------------
    let mut cam_xf = None;
    for (e, tf, mut c3, gp, _, _) in cams.iter_mut() {
        if gp.is_none() {
            c3.depth_texture_usages = GamePostCamera::depth_usages().into();
            commands.entity(e).insert((Hdr, Tonemapping::None, bevy::core_pipeline::tonemapping::DebandDither::Disabled, Msaa::Off, GamePostCamera));
        }
        cam_xf = Some(*tf);
    }
    let Some(st) = st else {
        set_ground_preview_ready(ground.as_deref_mut(), false);
        return;
    };
    // --- boot: the index of both layers, the loader, the preload ------------------------------------------------------
    if !fx.started {
        fx.started = true;
        fx.envb_done = false;
        fx.sky_for = None;
        fx.cloud_for = None;
        fx.weather_override = std::env::var("XIVSIM_WEATHER").ok().and_then(|v| v.trim().parse().ok());
        frame::EnvTone::install(None);
        fx.disabled = std::env::var("XIVSIM_FX").map(|v| v == "0").unwrap_or(false);
        fx.trace = std::env::var("XIVSIM_FX_TRACE").is_ok_and(|v| v == "1");
        let mut ix = FxIndex::default();
        for (layer, files) in &st.pack.layer_files {
            let Some(p) = xivsim_pack::source::PackPath::new("game/index.toml") else { continue };
            if let Some(b) = files.get(&p) {
                if let Err(e) = ix.add_layer(std::str::from_utf8(&b[..]).unwrap_or("")) {
                    error!("XIVSIM_FX index of layer {layer}: {e}");
                }
            }
        }
        // `game/` folder (or virtual folder inside an .xpk) of each layer, fight first
        let dirs: Vec<String> = xivsim_pack::xpk::layer_roots(&opts.0.pack, st.pack.base_id.as_deref())
            .into_iter()
            .map(|r| format!("{r}/game"))
            .collect();
        info!(
            "XIVSIM_FX index: {} actions, {} statuses, {} tethers, {} lock-ons, {} actors ({} actor effects), {} races, {} effect files; layers {:?}",
            ix.actions.len(),
            ix.statuses.len(),
            ix.tethers.len(),
            ix.lockons.len(),
            ix.npcs.len(),
            ix.npc_effect_count(),
            ix.races.len(),
            ix.effects.len(),
            dirs
        );
        fx.index = Arc::new(ix);
        if let Some(f) = st.pack.file("fx.toml") {
            match rules::FxRules::parse(f.text()) {
                Ok(r) => {
                    info!("XIVSIM_FX fx.toml: {} level starts, {} NPCs with companions", r.level_start.len(), r.companions.len());
                    fx.rules = Arc::new(r);
                }
                Err(e) => error!("XIVSIM_FX fx.toml: {e} (rules ignored)"),
            }
        }
        fx.loader = Some(Loader::new(dirs));
        if !fx.disabled {
            fx.prime_opening(&st, &shown);
            // Web fetches concurrently. The native reader is FIFO, so give the
            // handful of early hit dependencies a place ahead of bulk preload.
            if cfg!(target_arch = "wasm32") || fx.early_timelines.is_empty() {
                fx.preload(phase_scope(&st).as_ref());
            }
        }
    }
    if fx.disabled {
        set_ground_preview_ready(ground.as_deref_mut(), false);
        return;
    }
    // --- loaded files ---------------------------------------------------------------------------------------------------
    // During play keep work bounded per frame. While the clock is held, cap by
    // CPU time instead: four files per frame used to take 185 frames even if
    // the reader had already finished all the work.
    let fast = !cfg!(target_arch = "wasm32") && hold.0;
    let start = bevy::platform::time::Instant::now();
    let batch = if cfg!(target_arch = "wasm32") { 3 } else { 4 };
    loop {
        let arrived = fx.loader.as_mut().map(|l| l.drain_some(batch)).unwrap_or_default();
        let full = arrived.len() == batch;
        for l in arrived {
            match l.result {
                Ok(Payload::Avfx(file, tex)) => {
                    let idx = scene.world.add(&l.path, *file, tex);
                    if let Some(&distance) = fx.rules.camera_fade_vfx.get(&l.path) {
                        scene.world.effects[idx].camera_fade = distance;
                    }
                    let info = eff_info(&scene.world.effects[idx].def, idx);
                    let ids: Vec<i32> = scene.world.effects[idx].def.binders.iter().filter(|b| b.bind_point == 0 && b.target_point == 3).map(|b| b.bind_id).collect();
                    if !ids.is_empty() {
                        fx.bind_ids.insert(l.path.clone(), ids);
                    }
                    fx.effects.insert(l.path, Eff::Ready(info));
                }
                Ok(Payload::Bytes(b)) => {
                    fx.bytes.insert(l.path, Some(Arc::new(b)));
                }
                Err(e) => {
                    warn!("XIVSIM_FX load {}: {e}", l.path);
                    if fx.effects.contains_key(&l.path) {
                        fx.effects.insert(l.path.clone(), Eff::Failed);
                    }
                    fx.bytes.insert(l.path, None);
                }
            }
        }
        if !fast || !full || start.elapsed().as_millis() >= 4 {
            break;
        }
    }
    if !fx.early_timelines.is_empty() {
        fx.prime_hits();
        if !cfg!(target_arch = "wasm32") && fx.early_timelines.is_empty() {
            fx.preload(phase_scope(&st).as_ref());
        }
    }
    for (t, why) in std::mem::take(&mut scene.world.texture_errors) {
        fx.warn_once(format!("texture {t}: {why}"));
    }
    fx.prepare_death_clips();
    // borrowed, not cloned: the view holds every NPC, status and the last seconds of actions, and was copied whole each frame
    let Some(v) = shown.view.as_ref() else {
        set_ground_preview_ready(ground.as_deref_mut(), false);
        return;
    };
    let cam = cam_xf.map(|t| frame::engine_camera(t.translation, *t.right(), *t.up(), *t.forward()));
    scene.world.rt.camera = cam;

    // --- sim clock, seeks, phase change ---------------------------------------------------------------------------------
    let tick = shown.tick;
    let joining = fx.last_tick.is_none() && opts.0.isolate.is_none();
    if joining {
        // A direct practice start can land in the middle of an entrance.
        // The live event stream may also contain the current tick.
        fx.queue.extend(v.recent_actions.iter().filter(|e| {
            (e.is_death() || e.ev.npc_timeline().is_some()) && !shown.events.contains(e)
        }).cloned());
    }
    let mut dt_ticks = fx.last_tick.map(|l| tick - l).unwrap_or(0.0);
    let epoch = shown.seek_epoch;
    // the client's play clock settles back by a fraction of a tick while the host is held (load gate): not a seek
    // (a seek or a retry changes the epoch or goes back by far more than a tick)
    if (-BACK_DRIFT_TICKS..0.0).contains(&dt_ticks) {
        dt_ticks = 0.0;
    }
    let rebuild = fx.last_tick.is_some() && (epoch != fx.last_epoch || dt_ticks < 0.0 || dt_ticks > SEEK_TICKS);
    let mut replay_frame = false;
    if rebuild {
        info!("XIVSIM_FX rebuild (seek / restart): tick {:?} -> {tick:.1}, epoch {} -> {epoch}; {} effects dropped", fx.last_tick, fx.last_epoch, fx.live.len());
        for l in fx.live.drain(..) {
            stop_live(scene, &l);
        }
        fx.pending.clear();
        fx.waiting_hit_timelines.clear();
        fx.done.clear();
        fx.casts.clear();
        fx.effect_seen.clear();
        fx.lock_seen.clear();
        // events of the abandoned branch (the client drops its unread ones too, 04 §4.2)
        if epoch != fx.last_epoch {
            fx.queue.clear();
            fx.death_ticks.clear();
            fx.helper_roots.clear();
            // the state handed over with the jump carries the actions of its last seconds: the hits that still play are built
            // again at their age (`PendingHit::replay`)
            fx.queue.extend(v.recent_actions.iter().cloned());
            replay_frame = true;
        }
        // nothing the rebuild starts is heard: the sounds that were going are stopped by the audio layer at the jump, and the
        // ones of effects advanced to their age would start at their beginning
        fx.muted = Some(std::mem::take(&mut fx.snd));
        dt_ticks = 0.0;
    }
    fx.last_tick = Some(tick);
    fx.last_epoch = epoch;
    if fx.last_phase.is_some_and(|p| p != v.phase) {
        // Finite one-shot hits keep playing across a phase change.
        let (keep, drop): (Vec<Live>, Vec<Live>) = fx.live.drain(..).partition(|l| matches!(l.key, Key::Once(_)) && l.finite && l.kind == "hit");
        for l in drop {
            stop_live(scene, &l);
        }
        fx.live = keep;
        fx.pending.clear();
        fx.waiting_hit_timelines.clear();
        fx.done.clear();
        fx.casts.clear();
        fx.effect_seen.clear();
        fx.death_ticks.clear();
        fx.helper_roots.clear();
    }
    fx.last_phase = Some(v.phase);
    let now = v.phase_tick as f64 + tick.fract();
    let now_s = now / 60.0;
    fx.now_s = now_s;

    // --- weather: the entry of the territory's environment file the sim's weather names (weather.rs) --------------------
    if !fx.envb_done {
        let path = st.pack.manifest.pack.territory.and_then(|t| fx.index.territories.get(&t.to_string())).and_then(|t| t.envb.clone());
        match path.as_deref().map(|p| (p, fx.raw_state(p))) {
            None => fx.envb_done = true,
            Some((p, level::Raw::Ready(b))) => {
                match xivsim_xivformats::envb::EnvbFile::parse(&b) {
                    Ok(f) => {
                        info!("XIVSIM_FX environment file {p}: entries {:?}", f.entries.keys().collect::<Vec<_>>());
                        frame::EnvTone::install(Some(f));
                    }
                    Err(e) => fx.warn_once(format!("environment file {p}: {e}")),
                }
                fx.envb_done = true;
            }
            Some((p, level::Raw::Failed)) => {
                fx.warn_once(format!("environment file {p} is not in the pack: built-in entries"));
                fx.envb_done = true;
            }
            Some((_, level::Raw::Loading)) => {}
        }
    }
    if let Some(env) = v.weather.as_ref().filter(|_| fx.weather_override.is_none()).and_then(|w| weather::env_at(w, v.run_tick as f64 + tick.fract())) {
        if scene.env != env || !scene.color_filter {
            if scene.env.id != env.id {
                info!("XIVSIM_FX weather {} -> {} at phase {now_s:.2} s", scene.env.id, env.id);
            }
            scene.env = env;
            scene.color_filter = true;
        }
    }

    if let Some(env) = fx.weather_override.filter(|_| fx.envb_done).and_then(frame::EnvTone::of) {
        if scene.env != env || !scene.color_filter {
            scene.env = env;
            scene.color_filter = true;
        }
    }
    // --- sky: the volume the pack index names for the active weather (`[territory.<id>.weather.sky]`), drawn behind the level
    if fx.envb_done && fx.sky_for != Some(scene.env.id) {
        let wid = scene.env.id;
        // Old pack indexes guessed sky_NNN from the weather number. The ENVB carries a
        // different sky index. Keep a custom path or manually pinned hour authoritative.
        let territory = st.pack.manifest.pack.territory.and_then(|t| fx.index.territories.get(&t.to_string()));
        let hour = territory.and_then(|t| t.sky_hour.get(&wid).copied());
        let path = territory.and_then(|t| t.sky.get(&wid)).filter(|_| std::env::var_os("XIVSIM_NOSKY").is_none());
        let plan = path.map(|path| weather::sky_plan(wid, scene.env.sky_id(), hour, path));
        let volume = plan.map(|(id, path, fallback)| {
            let raw = fx.raw_state(&path);
            if let (level::Raw::Failed, Some(original)) = (&raw, fallback) {
                let raw = fx.raw_state(&original);
                return (wid, original, raw);
            }
            (id, path, raw)
        });
        match volume {
            None => {
                scene.sky = None;
                fx.sky_for = Some(wid);
            }
            Some((id, _, level::Raw::Ready(bytes))) => {
                info!("XIVSIM_SKY weather {wid}, volume {id}");
                scene.sky = Some(frame::SkySource { id, bytes, hour });
                fx.sky_for = Some(wid);
            }
            Some((_, p, level::Raw::Failed)) => {
                fx.warn_once(format!("sky volume {p} of weather {wid} is not in the pack: no sky"));
                scene.sky = None;
                fx.sky_for = Some(wid);
            }
            Some((_, _, level::Raw::Loading)) => {}
        }
    }

    // --- clouds (ENVB kind 2 of the active weather): the textures `cloud_<alt>` / `cloudside_<main>` the pack holds. A zone whose
    // entry has no kind 2, or whose files are not in the pack (TEA: none collected), draws nothing and says nothing.
    {
        let want = scene.env.cloud.filter(|_| fx.envb_done).map(|c| (c.alt, c.main)).filter(|(a, m)| *a != 0 || *m != 0);
        if want.is_none() {
            if scene.cloud.is_some() {
                scene.cloud = None;
            }
            fx.cloud_for = None;
        } else if fx.cloud_for != want {
            let (alt, main) = want.unwrap_or((0, 0));
            let mut pending = false;
            let mut get = |fx: &mut FxState, n: u32, path: String| -> Option<(u32, Arc<Vec<u8>>)> {
                if n == 0 {
                    return None;
                }
                match fx.raw_state(&path) {
                    level::Raw::Ready(b) => Some((n, b)),
                    level::Raw::Loading => {
                        pending = true;
                        None
                    }
                    level::Raw::Failed => None,
                }
            };
            let top = get(fx, alt, xivsim_render::bg::cloud::top_path(alt));
            let side = get(fx, main, xivsim_render::bg::cloud::side_path(main));
            if !pending {
                info!("XIVSIM_FX clouds of weather {}: sheet {alt} {}, band {main} {}", scene.env.id, if top.is_some() { "in the pack" } else { "not drawn" }, if side.is_some() { "in the pack" } else { "not drawn" });
                scene.cloud = (top.is_some() || side.is_some()).then_some(frame::CloudSource { top, side });
                fx.cloud_for = want;
            }
        }
    }

    // --- the level's distance fog pass: only on the weathers the pack index names (`[territory.<id>.weather.screen_fog]`)
    let screen_fog = st.pack.manifest.pack.territory.and_then(|t| fx.index.territories.get(&t.to_string())).is_some_and(|t| t.screen_fog.contains(&scene.env.id));
    if scene.screen_fog != screen_fog {
        scene.screen_fog = screen_fog;
    }

    frames.rebuild(fx, &st, &v, &poses);

    // --- events -> one-shots ------------------------------------------------------------------------------------------
    // The events arrive at the session head; the view is drawn `interp_delay` behind it. An event is played when the
    // VIEW reaches its tick, so the actors' positions / facings read for it are those of the event time (not 100 ms
    // before). A rebuild / phase change above dropped the queue; events of another phase than the view's are dropped
    // when the view moves past them.
    // `--isolate` (capture aid): no action or status event plays (the level, sky and clouds stay: the exposure is measured on them)
    if opts.0.isolate.is_none() {
        fx.queue.extend(shown.events.iter().cloned());
    }
    let mut due_events = Vec::new();
    let mut later = Vec::new();
    for e in std::mem::take(&mut fx.queue) {
        let same_phase = (e.pull_offset - v.pull_offset).abs() < 1e-6;
        if same_phase && e.phase_tick as f64 <= now {
            due_events.push(e);
        } else if same_phase || e.pull_offset > v.pull_offset {
            // not yet due, or of a phase the view has not reached yet
            later.push(e);
        }
        // an event of a phase the view already left is dropped
    }
    fx.queue = later;
    fx.replaying = replay_frame;
    // A client may join mid-cast. Remember the last observed pose of any
    // directional helper before processing this frame's removals.
    if !fx.rules.oriented_helpers.is_empty() {
        for n in &v.npcs {
            if fx.rules.oriented_helpers.contains(&n.oid) {
                fx.helper_roots.insert(n.id, actors::root_frame(n.pos, n.y, n.face));
            }
        }
    }
    for e in due_events.iter() {
        let et = e.phase_tick as f64;
        match &e.ev {
            SimEvent::NpcSpawned { id, oid, pos, y, face, .. } if fx.rules.oriented_helpers.contains(oid) => {
                fx.helper_roots.insert(*id, actors::root_frame(*pos, *y, *face));
            }
            SimEvent::ActionEffect { src, aid, targets, pos } => {
                if !fx.rules.action_effects_only {
                    fx.effect_seen.insert((*src, *aid), e.phase_tick);
                    // A late event can still replace inferred hits waiting for their timeline frame.
                    fx.replace_fallback_hits(*src, *aid);
                }
                schedule_hits(fx, &v, &frames, et, *src, *aid, targets.clone(), *pos, false);
            }
            SimEvent::StatusAdded { tgt, sid, .. } => {
                if let Some(h) = fx.index.statuses.get(sid).and_then(|s| s.hit.clone()) {
                    // the apply effect plays its own run on the target
                    one_shot(fx, scene, &frames, "status", &h, Attach::Actor(*tgt, Xform::IDENTITY), None, 1.0, None);
                }
            }
            SimEvent::NpcFx { id, fx: name, .. } if name == "die" => {
                if v.npcs.iter().any(|n| n.id == *id && fx.rules.death_clip_pap.contains_key(&n.oid)) {
                    fx.death_ticks.entry(*id).or_insert(e.phase_tick);
                }
            }
            SimEvent::NpcFx { .. } => {
                let Some((id, row)) = e.ev.npc_timeline() else { continue };
                let Some(npc) = v.npcs.iter().find(|n| n.id == id) else { continue };
                let oid = npc.oid;
                let Some(entry) = fx.index.npc_timelines.get(&(oid, row)) else {
                    fx.warn_once(format!("npc {oid}: missing timeline {row}"));
                    continue;
                };
                let src = EntityRef::Npc(id);
                let replay = fx.replaying || (joining && e.phase_tick < v.phase_tick && !shown.events.contains(e));
                if !replay {
                    for tmb in [&entry.tmb_end, &entry.clip_timeline].into_iter().flatten() {
                        fx.snd.timeline(tmb, "actor", row, et, Some(src));
                    }
                }
                // There is no combat target list or telegraph for a direct timeline.
                // Caster- and target-bound records both refer to the actor itself.
                let snapshot = HitSnapshot {
                    source: HitSource::Timeline { oid, row }, src,
                    targets: Arc::new(HitTargets { ids: vec![src], ..Default::default() }),
                    pos: None, src_root: fx.caster_root(&frames, src), cones: vec![], event_at: et,
                    cones_open: false, fallback: false, replay,
                };
                schedule_timeline(fx, snapshot);
            }
            SimEvent::NpcRemoved { id } => {
                fx.death_ticks.remove(id);
                // Pending hits have already copied the transform in event order.
                fx.helper_roots.remove(id);
            }
            SimEvent::VfxSpawned { tgt, path } => {
                let stem = stem(path);
                if fx.lock_seen.get(&(*tgt, stem.clone())).is_some_and(|t| now_s - t < LOCKON_DUP_S) {
                    continue;
                }
                fx.lock_seen.insert((*tgt, stem), now_s);
                let target = fx.eff(path).filter(|i| i.target_bound).map(|_| *tgt);
                one_shot(fx, scene, &frames, "lockon", path, Attach::Actor(*tgt, Xform::IDENTITY), target, 1.0, None);
            }
            _ => {}
        }
    }
    fx.replaying = false;
    if replay_frame {
        // Full states include hidden spawns for past hits, but no removal events.
        fx.helper_roots.retain(|id, _| frames.get(&EntityRef::Npc(*id)).is_some());
    }

    // --- state effects ------------------------------------------------------------------------------------------------
    let mut want: Vec<(Key, &'static str, String, Attach, Option<EntityRef>, [f64; 3], bool, f64, Option<f64>)> = Vec::new();
    let ring = selection.as_ref().and_then(|s| s.0.as_ref());
    let ring_keys = ring.and_then(|r| {
        // Both assets must be ready before spawning either one. Otherwise async
        // completion order would decide which layer gets drawn on top.
        let layers = r.paths().map(|path| fx.eff(path));
        if !layers.iter().all(|layer| layer.is_some_and(|info| {
            scene.world.effects[info.idx].def.file.textures.iter().all(|t| scene.world.texture_id(t).is_some())
        })) {
            return None;
        }
        let attach = Attach::World(actors::root_frame(r.pos, r.y, r.angle));
        // Spawn the translucent backing before the bright line at the same depth.
        let [line, glow] = r.paths();
        Some([glow, line].map(|path| {
            let key = Key::TargetRing(r.target, path);
            want.push((key.clone(), "target ring", path.to_owned(), attach, None,
                r.scale(), true, 0.0, None));
            key
        }))
    });
    let ground_key = ground.as_ref().and_then(|state| state.aim).and_then(|point| {
        let (path, scale) = ground_preview_layer(point)?;
        let key = Key::GroundPreview { confirmed: point.confirmed };
        let attach = Attach::World(actors::root_frame(point.at, 0.0, 0.0));
        // Give the emitter its first particles even if the simulator clock is paused.
        want.push((key.clone(), "ground preview", path.to_owned(), attach, None, scale, true, 2.0 / FPS, None));
        Some(key)
    });
    covered.telegraphs.clear();
    covered.tethers.clear();
    let ix = fx.index.clone();
    let rules = fx.rules.clone();
    let arena_only = matches!(decor.as_deref(), Some(crate::game::arena::Decor::ArenaOnly));
    let camera_y = cam_xf.map_or(0.0, |t| f64::from(t.translation.y));
    let phase_id = st.defs.phases.get(v.phase as usize).map(|p| p.id.as_str()).unwrap_or("");
    // effects to start by a trigger record right after their spawn (fx.toml [[level_start]])
    // (trigger records to fire at the spawn, how many of the timelines' fired records they hold)
    // (the records' ages: seconds after the effect's start each was fired at, same order; empty = all at its start)
    let mut fire: HashMap<Key, (Vec<i64>, usize, Vec<f64>)> = HashMap::new();
    // the running level effects the timelines may fire records on: (state key, instance key, layout order)
    let mut level_vfx: Vec<(Key, crate::game::arena::VfxKey, usize)> = Vec::new();
    covered.deathwall = false;
    let mut border_keys: Vec<Key> = Vec::new();
    // Age of the effects that live as long as an actor (model, companion): the view has no spawn time, so an actor
    // new in the view starts its effect at age 0, and on a rebuild (seek) every such effect is advanced to the cap
    // (MAX_FF_FRAMES, the loops' steady state) instead of replaying its build-up. Level effects and waymarks started
    // with the phase: their age is the phase time (capped the same way).
    let actor_age = if rebuild { f64::from(MAX_FF_FRAMES) / FPS } else { 0.0 };
    let phase_age = now_s.max(0.0);
    let mut casts_now: HashMap<(NpcId, u32, u64), f64> = HashMap::new();
    fx.omen_owners.reset(v.telegraphs.len());
    // running count of the worn pieces' effects of the view, for the video setting "share of the decorative effects"
    let mut gear_count = 0u64;
    for n in &v.npcs {
        let me = EntityRef::Npc(n.id);
        if let Some(c) = &n.cast {
            casts_now.insert((n.id, c.aid, c.start_tick), c.cast_s);
            if rules.model_vfx.iter().any(|m| m.npc == n.oid && m.action == Some(c.aid)) {
                fx.model_casts.insert((n.id, c.aid), c.start_tick);
            }
            let age = (now - c.start_tick as f64).max(0.0) / 60.0;
            if let Some(a) = ix.actions.get(&c.aid) {
                // the cast glow loops for the whole cast, on the caster
                for (k, p) in a.cast.iter().enumerate() {
                    let path = rules.action_vfx_path(p);
                    want.push((Key::Cast(n.id, c.aid, c.start_tick, k), "cast", path.to_owned(), Attach::Actor(me, Xform::IDENTITY), c.target, [1.0; 3], true, age, None));
                }
                // The action sets the size. The omen window ends 0.2 s before the cast does.
                if let Some(op) = &a.omen {
                    let window = omen::Window::new(c.start_tick, c.cast_s, rules.omen_window.get(&c.aid).copied());
                    if let Some(age) = window.age(now) {
                        let end = window.end;
                        if let Some(info) = fx.eff(op) {
                            let here = n.pos;
                            let mut mine = v.telegraphs.iter().enumerate().filter(|(_, t)| window.covers(a, info.cone, here, t)).peekable();
                            // Never invent a ground target at the caster's feet, or a
                            // cone orientation when the script hasn't supplied one.
                            if info.cone || (a.target_area && !omen::dash(a)) || mine.peek().is_some() {
                                for (i, t) in mine {
                                    let length = match t.shape { Shape::Rect { length, .. } => length, _ => 0.0 };
                                    let Some(scale) = omen::host_scale(a, frames.radius(&me), length, 0.0) else { continue };
                                    let Some(slot) = fx.omen_owners.claim(i, t, &window, (n.id, here, n.face), want.len()) else { continue };
                                    let x = actors::root_frame(t.origin, 0.0, omen::bearing(a, n.face, t));
                                    let item = (Key::Omen(n.id, c.aid, c.start_tick, t.seq), "omen", op.clone(), Attach::World(x), None, scale, false, age, Some(end));
                                    if slot == want.len() { want.push(item) } else { want[slot] = item }
                                }
                            } else if omen::dash(a) {
                                // When the pack supplies only a target, the line follows its XZ position.
                                // A missing endpoint cannot be inferred from EffectRange.
                                if let Some(target) = c.target.and_then(|id| frames.get(&id)) {
                                    let origin = actors::root_frame(here, n.y, 0.0);
                                    let d = target.root.origin - origin.origin;
                                    let length = f64::from(d.x.hypot(d.z));
                                    if let Some(scale) = omen::host_scale(a, frames.radius(&me), length, 0.0).filter(|_| length > 0.0) {
                                        let x = origin.mul(&rot_y(yaw_to(&origin, target.root.origin)));
                                        want.push((Key::Omen(n.id, c.aid, c.start_tick, u64::MAX), "omen", op.clone(), Attach::World(x), None, scale, false, age, Some(end)));
                                    }
                                }
                            } else if let Some(scale) = omen::host_scale(a, frames.radius(&me), 0.0, 0.0) {
                                want.push((Key::Omen(n.id, c.aid, c.start_tick, u64::MAX), "omen", op.clone(), Attach::Actor(me, Xform::IDENTITY), None, scale, false, age, Some(end)));
                            }
                        }
                    }
                }
            }
        }
        // model / event-object effects: looped for as long as the visible actor exists
        if n.visible {
            if let Some(ne) = ix.npcs.get(&n.oid) {
                // fx.toml [[model_vfx]]: a gated NPC's model effect is not played at creation (R20), only in the window
                // after the start of its declared cast: (start, end) ticks, `Some(None)` = gated and not in a window
                let window = if rules.model_gated(n.oid) {
                    let open = rules.model_vfx.iter().filter(|m| m.npc == n.oid).find_map(|m| {
                        let start = *fx.model_casts.get(&(n.id, m.action?))? as f64 + m.after * 60.0;
                        let end = start + m.for_s * 60.0;
                        (now >= start && now < end).then_some((start, end))
                    });
                    Some(open)
                } else {
                    None
                };
                if window != Some(None) {
                    for (k, effect) in ne.effects.iter().enumerate() {
                        if rules.obscures_floor(&effect.path, arena_only, n.y + f64::from(effect.local.origin.y), camera_y) {
                            continue;
                        }
                        let (age, stop) = match window {
                            Some(Some((start, end))) => ((now - start) / 60.0, Some(end)),
                            _ => (actor_age, None),
                        };
                        want.push((Key::Model(n.id, k), "model", effect.path.clone(), Attach::Actor(me, effect.local), None, [effect.scale; 3], true, age, stop));
                    }
                }
            }
            // effects carried by the timeline of the clip the actor plays now (`.pap` TMLB section, collected for the NPCs
            // whose ids.toml entry says `clip_vfx`): looped on the actor for as long as that clip is the current one
            if let Some(clip) = actor_pose(&poses, &me).and_then(|p| p.clips.0.as_deref()) {
                if let Some(ne) = ix.npcs.get(&n.oid) {
                    for p in ne.clip_vfx.get(clip).into_iter().flatten() {
                        want.push((Key::Clip(n.id, p.clone()), "clip", p.clone(), Attach::Actor(me, Xform::IDENTITY), None, [1.0; 3], true, actor_age, None));
                    }
                }
            }
            if let (Some(&death_tick), Some(Some(clip))) = (fx.death_ticks.get(&n.id), fx.death_clips.get(&n.oid)) {
                for (i, cue) in clip.cues.iter().enumerate() {
                    let Some((age, end)) = clip.playing(cue, death_tick, now) else { continue };
                    let attach = Attach::Actor(me, Xform::new(Basis::IDENTITY, Vec3::from_arr(cue.position)));
                    want.push((Key::DeathClip(n.id, death_tick, i), "death", cue.path.clone(), attach, None, cue.scale, false, age, Some(end)));
                }
            }
            // event objects the game spawns with this NPC (fx.toml [companions]): their SGB effects at
            // its feet, with the SGB instance scale
            for eobj in rules.companions_of(n.oid, phase_id) {
                match ix.npcs.get(eobj) {
                    Some(ce) if !ce.effects.is_empty() => {
                        for (k, effect) in ce.effects.iter().enumerate() {
                            want.push((Key::Companion(n.id, *eobj, k), "companion", effect.path.clone(), Attach::Feet(me, effect.local), None, [effect.scale; 3], true, actor_age, None));
                        }
                    }
                    _ => fx.warn_once(format!("companion {eobj} of npc {}: no effect in the index ([npc.\"{eobj}\"] vfx)", n.oid)),
                }
            }
        }
        if n.visible {
            gear_loops(&poses, me, actor_age, fx.density, &mut gear_count, &mut want);
        }
        status_loops(&ix, me, &n.statuses, now, &mut want);
    }
    for p in &v.players {
        gear_loops(&poses, EntityRef::Player(p.slot), actor_age, fx.density, &mut gear_count, &mut want);
        status_loops(&ix, EntityRef::Player(p.slot), &p.statuses, now, &mut want);
    }
    // waymarks: the game's field-marker effect of each (FieldMarker row = position in the game's preset order
    // A B C D 1 2 3 4, load.rs WM_KEYS), on the ground at the marker, for as long as it is placed
    covered.waymarks.clear();
    for (i, w) in st.waymarks(v.phase).iter().enumerate() {
        let row = w.index as u32 + 1;
        match ix.markers.get(&row) {
            Some(p) => {
                if fx.live.iter().any(|l| l.key == Key::Waymark(i)) {
                    covered.waymarks.insert(i);
                }
                want.push((Key::Waymark(i), "waymark", p.clone(), Attach::World(actors::root_frame(w.pos, 0.0, 0.0)), None, [1.0; 3], true, phase_age, None));
            }
            None => fx.warn_once(format!("no field-marker effect for waymark {} (index [marker.\"{row}\"])", w.label)),
        }
    }
    // The room can change mid-phase. Its layers, filters, sky and instance keys must change together.
    let room = level_phase(&st.defs.phases, v.phase, arena.as_deref().and_then(|a| a.decor_phase()));
    if let (Some(tid), Some(room)) = (st.pack.manifest.pack.territory, room) {
        let pid = room.id.as_str();
        if let Some(set) = fx.level_set(&tid.to_string(), pid) {
            // default (IsAutoPlay, not ObSetEnable 0) overridden by what the group timelines switched (C058/C059/C140)
            let sw = switch.as_deref();
            let fired_of = |k: &crate::game::arena::VfxKey| sw.and_then(|s| s.fired.get(k)).cloned().unwrap_or_default();
            // When a timeline started an effect, and what it fired on it, counted from that start: an effect built again at this
            // instant (a seek) is as old as it would be had the run played through, its records fired at their age. An effect no
            // timeline started (or one on by default that a record merely reached) began with the phase.
            let start_of = |k: &crate::game::arena::VfxKey, default_on: bool| sw.and_then(|s| s.since.get(k)).copied().filter(|s| s.restart || !default_on);
            let offs_of = |k: &crate::game::arena::VfxKey, s: Option<crate::game::arena::Since>| -> Vec<f64> {
                let base = s.map_or(0.0, |s| s.at);
                sw.and_then(|w| w.fired_at.get(k)).map(|a| a.iter().map(|t| (t - base).max(0.0)).collect()).unwrap_or_default()
            };
            // the video setting "level effects" off drops the layers' looped effects and the borrowed sky; the `[[level_start]]`
            // ones below (the arena border) are what a fight reads its edge from: they stay
            let level_fx_on = quality.as_deref().is_none_or(|q| q.level_fx);
            let seconds = scene.env.fog.map_or(0.0, |fog| fog.time);
            // Weather switches are discrete. The colour grade can still be
            // blending from the previous entry when a new room appears.
            let weather = v.weather.filter(|_| fx.weather_override.is_none());
            let current = fx.weather_override.or_else(|| weather.map(|w| w.id)).unwrap_or(scene.env.id);
            let visibility = |key: &crate::game::arena::VfxKey| set.enabled_at(key, current, seconds);
            // Weather packets can precede the layout change. Keep the old room's
            // nominal border until the new set of placements can take over.
            let use_weather = rules.level_obsets && set.weather_matches_room(&rules, pid, &visibility);
            let obset = |key: &crate::game::arena::VfxKey| if use_weather { visibility(key) } else { None };
            let age_of = |key: &crate::game::arena::VfxKey, since: Option<crate::game::arena::Since>| {
                // A sky just switched on starts at its first frame, even on a
                // seek. Placements shared across the switch keep their age.
                let activated = weather.filter(|w| since.is_none() && obset(key) == Some(true)
                    && w.from.is_some_and(|prev| set.enabled_at(key, prev, seconds) == Some(false)));
                let age = activated.map_or(phase_age, |w| {
                    ((v.run_tick as f64 + tick.fract() - w.at_run_tick as f64) / 60.0).clamp(0.0, phase_age)
                });
                level_age(since, v.held_clock(now_s), now_s, age)
            };
            for (k, e) in set.live(sw).filter(|_| level_fx_on) {
                let enabled = obset(&e.key);
                if enabled == Some(false) || !rules.level_in_phase(&e.path, pid) {
                    continue;
                }
                // the arena border is driven by its `[[level_start]]` below (its avfx needs the trigger record, which a
                // plain looped play does not fire): an order's start / stop of its group does not add a second copy
                if !e.auto_play && rules.level_start(&e.path, pid, e.key.2, enabled).is_some() {
                    continue;
                }
                let key = Key::Level(room.index, k);
                // C059 with an argument N >= 2 fires record N - 1 of the effect (sgb-anim.md section 9)
                let list = fired_of(&e.key);
                let since = start_of(&e.key, e.default_on());
                if !list.is_empty() {
                    fire.insert(key.clone(), (list.clone(), list.len(), offs_of(&e.key, since)));
                }
                level_vfx.push((key.clone(), e.key.clone(), k));
                want.push((key, "level", e.path.clone(), Attach::World(e.host), None, [1.0; 3], true, age_of(&e.key, since), None));
            }
            // the sky this phase borrows from another one under `Decor::ArenaOnly` (`[arena_only_sky]` of its decor.toml):
            // the effects of that phase's sky group, in the steady state the pack's order mask gives, none of its models
            let borrowed = match (decor.as_deref(), arena.as_deref()) {
                // (a sky taken from the phase itself is not borrowed: its group runs as the level's own, `hide_level_fx`
                // keeps it)
                (Some(crate::game::arena::Decor::ArenaOnly), Some(a)) if level_fx_on => a.borrowed_sky(pid).filter(|(from, _, _)| from != pid),
                _ => None,
            };
            if let Some((from, group, flag)) = borrowed {
                if let Some(bset) = fx.level_set(&tid.to_string(), &from) {
                    let file = bset.all.iter().find(|e| e.key.1.last() == Some(&group)).map(|e| e.group.clone());
                    if let Some(steady) = file.and_then(|f| fx.sky_steady(&f, flag)) {
                        for (k, e) in bset.all.iter().enumerate() {
                            let Some((true, records)) = (e.key.1.last() == Some(&group)).then(|| steady.get(&e.key.2)).flatten() else { continue };
                            let key = Key::Sky(room.index, k);
                            if !records.is_empty() {
                                fire.insert(key.clone(), (records.clone(), records.len(), Vec::new()));
                            }
                            want.push((key, "level", e.path.clone(), Attach::World(e.host), None, [1.0; 3], true, phase_age, None));
                        }
                    }
                }
            }
            // Instances without IsAutoPlay can start their own scheduler or require a
            // specific trigger record. Do not send a release trigger to scheduler-only effects.
            // The rule is the state before any order: once a timeline of the group stopped the effect it is gone, and the records
            // the timelines fired since its start replace the rule's.
            for (slot, placement @ (p, x, vk)) in set.manual.iter().enumerate() {
                if let Some(ls) = rules.level_start(p, pid, vk.2, obset(vk)) {
                    if (!level_fx_on && !ls.hides_deathwall) || sw.is_some_and(|s| !s.enabled(vk, true, ls.hides_deathwall)) {
                        continue;
                    }
                    // The shared border still runs during a change of room. Its
                    // particles, order history and audio must not start over.
                    let key = manual_key(v.phase, &mut fx.manual_placements, placement);
                    let list = fired_of(vk);
                    let touched = sw.is_some_and(|s| s.on.contains_key(vk));
                    let n = list.len();
                    // not on by default: a start by a timeline dates it; the rule's own start is the phase's
                    let since = start_of(vk, false);
                    let offs = if n > 0 { offs_of(vk, since) } else { Vec::new() };
                    let triggers = if n > 0 || touched { list } else { ls.trigger.into_iter().collect() };
                    fire.insert(key.clone(), (triggers, n, offs));
                    level_vfx.push((key.clone(), vk.clone(), slot));
                    if ls.hides_deathwall {
                        border_keys.push(key.clone());
                    }
                    let host = if ls.layout_axes { level::layout_host(*x) } else { *x };
                    want.push((key, "level", p.clone(), Attach::World(host), None, [1.0; 3], false, age_of(vk, since), None));
                }
            }
            // The arena already prepares the phase's own room during an
            // opening in the previous decor. Resolve its nested groups now
            // as well, but keep the visible set, order flags and clock above.
            let next_room = arena.as_deref().and_then(|a| a.upcoming_room(v.phase, v.phase_tick));
            let own = st.defs.phases.get(v.phase as usize).map(|p| p.id.as_str());
            for next in next_room.into_iter().chain(own) {
                if next != pid && !fx.level_sets.contains_key(next) {
                    let _ = fx.level_set(&tid.to_string(), next);
                }
            }
        }
    }
    // the Channeling effect, a Linear binder from the source to the target
    for t in &v.tethers {
        match ix.tethers.get(&t.tether) {
            Some(p) => want.push((Key::Tether(t.src, t.tgt, t.tether), "tether", p.clone(), Attach::Actor(t.src, Xform::IDENTITY), Some(t.tgt), [1.0; 3], true, 0.0, None)),
            None => fx.warn_once(format!("no effect for tether id {} (index [tether])", t.tether)),
        }
    }
    // the lock-on of a head marker, its own run on the target
    for h in &v.headmarkers {
        let Some(icon) = h.icon else { continue };
        match ix.lockons.get(&icon) {
            Some(p) => {
                let tb = fx.eff(p).is_some_and(|i| i.target_bound);
                // its age is the time since it was put (`Headmarker::tick`): a lock-on of the past is over, one rebuilt by a seek
                // starts at its own age
                let age = ((v.run_tick as f64 + tick.fract()) - h.tick as f64).max(0.0) / 60.0;
                want.push((Key::Marker(h.tgt, icon), "lockon", p.clone(), Attach::Actor(h.tgt, Xform::IDENTITY), tb.then_some(h.tgt), [1.0; 3], false, age, None));
            }
            None => fx.warn_once(format!("no effect for head marker icon {icon} (index [lockon])")),
        }
    }
    // cast end without an effect event: the action's hits at the end of the cast
    if !rules.action_effects_only {
        let ended: Vec<((NpcId, u32, u64), f64)> = fx.casts.iter().filter(|(k, _)| !casts_now.contains_key(k)).map(|(k, s)| (*k, *s)).collect();
        for ((id, aid, start), cast_s) in ended {
            let full = now >= start as f64 + cast_s * 60.0 - 1.0;
            let src = EntityRef::Npc(id);
            let had_effect = fx.effect_seen.get(&(src, aid)).is_some_and(|t| *t >= start);
            if full && !had_effect && cast_s > 0.0 && frames.get(&src).is_some() {
                schedule_hits(fx, &v, &frames, now + CAST_END_GRACE * 60.0, src, aid, Vec::new(), None, true);
            }
        }
    }
    // the sounds of the cast's start timeline (C063): a cast new in the view, from its start, on the caster
    if fx.snd.on() {
        for (id, aid, start) in casts_now.keys().filter(|k| !fx.casts.contains_key(*k)).copied().collect::<Vec<_>>() {
            if let Some(p) = fx.index.actions.get(&aid).and_then(|a| a.tmb_start.clone()) {
                fx.snd.timeline(&p, "start", aid, start as f64, Some(EntityRef::Npc(id)));
            }
        }
    }
    fx.casts = casts_now;

    // reconcile: stop what left the view, start what is new
    let wanted: HashSet<Key> = want.iter().map(|w| w.0.clone()).collect();
    fx.done.retain(|k| wanted.contains(k));
    let mut i = 0;
    while i < fx.live.len() {
        let l = &fx.live[i];
        if !matches!(l.key, Key::Once(_)) && !wanted.contains(&l.key) {
            let l = fx.live.remove(i);
            fx.level_sent.remove(&l.key);
            // statuses and lock-ons end with FireTrigger(1) when the effect has one
            if matches!(l.key, Key::StatusLoop(..) | Key::Marker(..)) {
                release(scene, l.id);
            } else {
                stop_live(scene, &l);
            }
            continue;
        }
        i += 1;
    }
    let live_keys: HashSet<Key> = fx.live.iter().map(|l| l.key.clone()).collect();
    for (key, kind, path, attach, target, scale, looping, age, stop) in want {
        if live_keys.contains(&key) {
            if let (Key::GroundPreview { .. } | Key::TargetRing(..), Attach::World(x)) = (&key, attach) {
                if let Some(live) = fx.live.iter_mut().find(|l| l.key == key) {
                    if let Some(effect) = scene.world.rt.effect_mut(live.id) {
                        live.attach = attach;
                        effect.params.host = x;
                        if let (Key::TargetRing(_, path), Some(r)) = (&key, ring) {
                            r.apply(effect, path, false);
                        }
                        if effect.params.scale != scale {
                            effect.params.scale = scale;
                            let d = &effect.def;
                            effect.root = Xform::from_engine(&xivsim_xvfx::math::root_matrix_r(d.rvs, d.rvp, d.rvr, scale));
                        }
                    }
                }
            }
            // UpdateOmenScale (14090e540): an existing dash changes length without
            // restarting the AVFX timeline. Leave unrelated static effects alone.
            if let (Key::Omen(npc, aid, ..), Attach::World(x)) = (&key, attach) {
                if ix.actions.get(aid).is_some_and(omen::dash)
                    && !v.npcs.iter().find(|n| n.id == *npc).is_some_and(|n| v.is_held(Some(&n.key)))
                {
                    if let Some(l) = fx.live.iter_mut().find(|l| l.key == key) {
                        if let Some(e) = scene.world.rt.effect_mut(l.id) {
                            l.attach = attach;
                            e.params.host = x;
                            e.params.scale = scale;
                            let d = &e.def;
                            e.root = Xform::from_engine(&xivsim_xvfx::math::root_matrix_r(d.rvs, d.rvp, d.rvr, scale));
                        }
                    }
                }
            }
            continue;
        }
        if fx.done.contains(&key) {
            continue;
        }
        let Some(info) = fx.eff(&path) else {
            if fx.failed(&path) {
                fx.warn_once(format!("{kind} effect {path} failed to load: not shown"));
            }
            continue;
        };
        if matches!(key, Key::GroundPreview { .. })
            && scene.world.effects[info.idx].def.file.textures.iter().any(|tex| scene.world.texture_id(tex).is_none())
        {
            continue;
        }
        let attach = hosted(info, attach);
        let Some(id) = spawn(fx, scene, &frames, info, attach, target, scale, looping, -1.0, (kind, &path), false, HitTiming::default()) else { continue };
        // The layout registers its placements together, even those which are
        // initially off. Using a fresh ID after a weather switch would draw a
        // coincident flare over the chain, and give seeks a different result.
        if rules.level_obsets && matches!(key, Key::LevelStart(..)) {
            if let Some((_, _, slot)) = level_vfx.iter().find(|(k, ..)| k == &key) {
                if let Some(effect) = scene.world.rt.effect_mut(id) {
                    effect.owner_serial = *slot as u64;
                }
            }
        }
        if let (Key::TargetRing(_, path), Some(r)) = (&key, ring) {
            if let Some(effect) = scene.world.rt.effect_mut(id) {
                r.apply(effect, path, true);
                // A paused simulation has no regular step to emit the first frame.
                if dt_ticks == 0.0 {
                    scene.world.rt.step_only(id, 1.0 / FPS);
                }
            }
        }
        // The trigger records of a level effect (fx.toml or a group timeline's C059), each with its age: the ones due at the start
        // fire now, the others while the effect is advanced to its age (an effect rebuilt by a seek gets them where they were)
        let mut records: Vec<(i64, f64)> = Vec::new();
        if let Some((list, sent, offs)) = fire.get(&key) {
            records = list.iter().enumerate().map(|(i, tr)| (*tr, offs.get(i).copied().unwrap_or(0.0))).collect();
            fx.level_sent.insert(key.clone(), *sent);
        }
        let send = |fx: &mut FxState, scene: &mut VfxScene, records: &mut Vec<(i64, f64)>, up_to: f64| {
            while let Some(i) = records.iter().position(|(_, at)| *at <= up_to) {
                let (tr, _) = records.remove(i);
                if !scene.world.rt.effect_mut(id).is_some_and(|e| e.fire_trigger(tr)) {
                    fx.warn_once(format!("{path}: trigger record {tr} (fx.toml or a group timeline's C059) does not exist or names no timeline"));
                }
            }
        };
        send(fx, scene, &mut records, 0.0);
        if age > 1.0 / FPS {
            // A loop (or an effect a timeline holds for ever) has a steady state: advanced to it, no further. A finite run is
            // advanced to its true age: one that was over before this instant (a head marker's lock-on put 40 s ago) is over, it
            // does not start again from its first frame because the effects were rebuilt (a seek).
            let steady = looping || scene.world.rt.effect(id).is_some_and(|e| e.run_length >= ENDLESS && !e.ends_by_itself());
            let n = advance_frames(age, steady);
            // the frames skipped by the cap are before the records' window
            let skipped = age - f64::from(n) / FPS;
            for f in 0..n {
                send(fx, scene, &mut records, f64::from(f) / FPS + skipped);
                scene.world.rt.step_only(id, 1.0 / FPS);
                if scene.world.rt.effect(id).is_none() {
                    break;
                }
            }
            if scene.world.rt.effect(id).is_some() {
                send(fx, scene, &mut records, f64::INFINITY);
            }
            if scene.world.rt.effect(id).is_none() {
                super::audio::note_kill(id);
                fx.done.insert(key);
                continue;
            }
        }
        let finite = finite_of(scene, id);
        // As with action timelines, finite AVFX play their own tail after the clip ends.
        let stop_at = stop.filter(|_| !(matches!(key, Key::DeathClip(..)) && finite)).map(|s| (s, false));
        fx.live.push(Live { id, key, kind, path, attach, target, stop_at, finite });
    }
    // trigger records the group timelines fired on a level effect that is already running (a C059 with N >= 2)
    if let Some(sw) = switch.as_deref() {
        for (key, vk, _) in &level_vfx {
            let (Some(list), Some(id)) = (sw.fired.get(vk), fx.live.iter().find(|l| l.key == *key).map(|l| l.id)) else { continue };
            let sent = fx.level_sent.get(key).copied().unwrap_or(0).min(list.len());
            for tr in &list[sent..] {
                if !scene.world.rt.effect_mut(id).is_some_and(|e| e.fire_trigger(*tr)) {
                    fx.warn_once(format!("level effect {vk:?}: trigger record {tr} of a group timeline's C059 does not exist or names no timeline"));
                }
            }
            fx.level_sent.insert(key.clone(), list.len());
        }
    }

    // entities whose model effect plays: that effect is their body (FxBodies)
    bodies.0.clear();
    for l in &fx.live {
        if let Key::Model(id, _) = l.key {
            bodies.0.insert(EntityRef::Npc(id));
        }
    }
    // Hide the training ring while the level's border effect plays.
    covered.deathwall = fx.live.iter().any(|l| border_keys.contains(&l.key));
    // tethers whose Channeling effect plays: their placeholder line is hidden
    for (i, t) in v.tethers.iter().enumerate() {
        if fx.live.iter().any(|l| l.key == Key::Tether(t.src, t.tgt, t.tether)) {
            covered.tethers.insert(i);
        }
    }

    // --- due hits ---------------------------------------------------------------------------------------------------
    for waiting in &mut fx.waiting_hit_timelines {
        waiting.snapshot.observe_next_tick(&v, &frames, now, &rules);
    }
    fx.poll_hit_timelines(now);
    let mut pend = std::mem::take(&mut fx.pending);
    for h in &mut pend {
        h.snapshot.observe_next_tick(&v, &frames, now, &rules);
    }
    pend.sort_by(|a, b| a.due.total_cmp(&b.due));
    let mut keep = Vec::new();
    for mut h in pend {
        if h.due > now {
            keep.push(h);
            continue;
        }
        match fx.eff(&h.rec.path) {
            Some(info) => {
                // Seek and late loads both put the hit at its age on the original timeline.
                let age = h.age(now);
                if !(h.snapshot.replay && h.rec.tl_len > 0.0 && age > h.rec.tl_len + 1.0) {
                    play_hit(fx, scene, &frames, &h, info, now, phase_id);
                }
            }
            None => {
                if fx.failed(&h.rec.path) {
                    fx.warn_once(format!("hit effect {} of {} failed to load: not shown", h.rec.path, h.snapshot.source));
                } else if now - h.due < LATE_DROP_S * 60.0 {
                    h.catch_up = true;
                    keep.push(h);
                }
            }
        }
    }
    fx.pending = keep;

    // --- time stop (R18): what the stop holds keeps its image, the exempt actors' effects go on ------------------------
    let stop = v.held().cloned();
    let free_level: HashSet<Key> = match switch.as_deref() {
        Some(sw) => level_vfx.iter().filter(|(_, vk, _)| sw.free.contains(vk)).map(|(k, ..)| k.clone()).collect(),
        None => HashSet::new(),
    };
    let exempt = |e: EntityRef| match (&stop, e) {
        (Some(s), EntityRef::Npc(id)) => v.npcs.iter().any(|n| n.id == id && s.exempt.contains(&n.key)),
        _ => false,
    };
    let is_held = |l: &Live| stop.is_some() && held_by(l, &free_level, &exempt);

    // --- refresh the hosts, timeline ends, ended effects ---------------------------------------------------------------
    let mut i = 0;
    while i < fx.live.len() {
        let alive = scene.world.rt.effect(fx.live[i].id).is_some();
        if !alive {
            let l = fx.live.remove(i);
            if !matches!(l.key, Key::Once(_)) {
                fx.done.insert(l.key);
            }
            continue;
        }
        if let Some((at, rel)) = fx.live[i].stop_at {
            if now >= at {
                let l = fx.live.remove(i);
                if rel {
                    release(scene, l.id);
                    // a released effect plays its tail: keep it tracked as a one-shot
                    fx.serial += 1;
                    fx.live.push(Live { key: Key::Once(fx.serial), stop_at: None, ..l });
                } else {
                    kill(scene, l.id);
                    if !matches!(l.key, Key::Once(_)) {
                        fx.done.insert(l.key);
                    }
                }
                continue;
            }
        }
        let hold = is_held(&fx.live[i]);
        let l = &mut fx.live[i];
        if let Attach::Feet(ent, local) = l.attach {
            match frames.get(&ent) {
                Some(f) => {
                    if let (Some(e), false) = (scene.world.rt.effect_mut(l.id), hold) {
                        e.params.host = f.root.mul(&local);
                    }
                }
                None => {
                    let l = fx.live.remove(i);
                    kill(scene, l.id);
                    continue;
                }
            }
        }
        let l = &mut fx.live[i];
        if let Attach::Held(ent, set, off) = l.attach {
            match frames.held(&ent, set, off) {
                Some(f) => {
                    if let (Some(e), false) = (scene.world.rt.effect_mut(l.id), hold) {
                        e.params.host = f.root;
                        refresh_host(&mut e.params.caster, Some(f));
                    }
                }
                None => {
                    // the weapon (or its actor) left the view: the effect ends with it
                    let l = fx.live.remove(i);
                    kill(scene, l.id);
                    continue;
                }
            }
        }
        let l = &mut fx.live[i];
        if let Attach::Actor(ent, local) = l.attach {
            match frames.get(&ent) {
                Some(f) => {
                    if let (Some(e), false) = (scene.world.rt.effect_mut(l.id), hold) {
                        e.params.host = f.root.mul(&local);
                        e.params.actor_scale = frames.scale(&ent);
                        refresh_host(&mut e.params.caster, Some(f));
                    }
                }
                None => {
                    // the actor left the view: a hit is a world object of its timeline and finishes where it is
                    // Other effects end with their actor.
                    if l.kind == "hit" {
                        if let Some(e) = scene.world.rt.effect_mut(l.id) {
                            l.attach = Attach::World(e.params.host);
                            e.params.caster = None;
                        }
                    } else if l.kind == "lockon" {
                        // a despawned actor releases its lock-ons, detached
                        if let Some(e) = scene.world.rt.effect_mut(l.id) {
                            e.params.caster = None;
                            e.params.target = None;
                        }
                        l.attach = Attach::World(scene.world.rt.effect(l.id).map(|e| e.params.host).unwrap_or(Xform::IDENTITY));
                        release(scene, l.id);
                    } else {
                        let l = fx.live.remove(i);
                        kill(scene, l.id);
                        continue;
                    }
                }
            }
        }
        // A hit can outlive its casting helper. Only the caster freezes at that
        // point. Target binders still sample the player up to their own cutoff.
        let l = &fx.live[i];
        if let Some(t) = l.target {
            let frame = frames.get(&t);
            if frame.is_none() || (!hold && (matches!(l.attach, Attach::Actor(..)) || l.kind == "hit")) {
                if let Some(e) = scene.world.rt.effect_mut(l.id) {
                    refresh_host(&mut e.params.target, frame);
                }
            }
        }
        i += 1;
    }

    // --- bound on live effects ----------------------------------------------------------------------------------------
    if fx.live.len() > MAX_LIVE {
        let over = fx.live.len() - MAX_LIVE;
        warn!("XIVSIM_FX {} live effects, cap {MAX_LIVE}: the {over} oldest one-shots are stopped", fx.live.len());
        let mut n = 0;
        let mut i = 0;
        while i < fx.live.len() && n < over {
            if matches!(fx.live[i].key, Key::Once(_)) {
                let l = fx.live.remove(i);
                kill(scene, l.id);
                n += 1;
                continue;
            }
            i += 1;
        }
    }

    // --- step on sim time ---------------------------------------------------------------------------------------------
    let dt = (dt_ticks / 60.0).max(0.0);
    let t0 = bevy::platform::time::Instant::now();
    if opts.0.isolate.is_some() {
        // `--isolate`: fixed steps of one AVFX frame on the sim clock, so two runs reach the same effect state at the same instant
        // whatever their frame rate (the matte of `tools/player_board.py` compares them)
        *quantum += f64::from(dt);
        let held: Vec<u64> = fx.live.iter().filter(|l| is_held(l)).map(|l| l.id).collect();
        while *quantum >= 1.0 / FPS {
            scene.world.step_except(1.0 / FPS, &held);
            *quantum -= 1.0 / FPS;
        }
    } else if dt > 0.0 {
        // at most 1/30 s per runtime step (AVFX frame); fast speeds take several
        let n = (dt * FPS).ceil().clamp(1.0, 16.0);
        // inside a time stop the held effects are not stepped (they keep the image they had)
        let held: Vec<u64> = fx.live.iter().filter(|l| is_held(l)).map(|l| l.id).collect();
        for _ in 0..n as u32 {
            scene.world.step_except(dt / n, &held);
        }
    }
    scene.step_us = t0.elapsed().as_micros() as u32;
    scene.dt = dt as f32;
    let visible = |key: Key| {
        fx.live.iter().find(|l| l.key == key)
            .and_then(|l| scene.world.rt.effect(l.id))
            .is_some_and(|effect| effect.stats.particles > 0)
    };
    // Check after spawning this frame's effects so new projections are filtered immediately.
    for (e, _, _, _, cam, has_prepass) in &cams {
        // The level is drawn into the depth first (bg_prepass.wesl) so its lighting runs once per pixel. That is a saving where the GPU
        // bounds the frame (4K: -2.3 ms of GPU) and a cost where the CPU does (1080p: one more phase to queue, -4 % fps): on from
        // 5.5 million pixels, off below 4.5 (hysteresis). `XIVSIM_DEPTH_PREPASS=0|1` forces it (A/B).
        let px = cam.physical_target_size().map_or(0, |s| u64::from(s.x) * u64::from(s.y));
        let want = match std::env::var("XIVSIM_DEPTH_PREPASS").ok().as_deref() {
            Some("1") => true,
            Some("0") => false,
            // A filtered decal needs the level depth even below the performance threshold.
            _ if scene.world.rt.effects.iter().any(|effect| effect.def.needs_level_depth) => true,
            _ => px >= if has_prepass { 4_500_000 } else { 5_500_000 },
        };
        if want && !has_prepass {
            commands.entity(e).insert(bevy::core_pipeline::prepass::DepthPrepass);
        } else if !want && has_prepass {
            commands.entity(e).remove::<bevy::core_pipeline::prepass::DepthPrepass>();
        }
    }
    covered.target_ring = ring_keys.is_some_and(|keys| keys.into_iter().any(visible));
    set_ground_preview_ready(ground.as_deref_mut(), ground_key.is_some_and(visible));
    // Keep the readable fallback while an effect is loading, skipped or already over.
    for l in &fx.live {
        if let Key::Omen(_, _, _, seq) = l.key {
            if seq != u64::MAX && scene.world.rt.effect(l.id).is_some() {
                covered.telegraphs.insert(seq);
            }
        }
    }

    // --- report --------------------------------------------------------------------------------------------------------
    fx.stats.window += real.delta_secs_f64();
    if fx.stats.window >= 1.0 {
        fx.stats.window = 0.0;
        let s = scene.last_stats;
        if fx.trace {
            for l in &fx.live {
                if let Some(e) = scene.world.rt.effect(l.id) {
                    info!("XIVSIM_FX_LIVE t={:.2} {} id {} born frame {} frame now {} nodes {:?}", fx.now_s, stem(&l.path), l.id, e.born, scene.world.rt.frame, e.stats);
                }
            }
        }
        let loading = fx.loader.as_ref().map(|l| l.sent.saturating_sub(l.received)).unwrap_or(0);
        let mut by_kind: std::collections::BTreeMap<&str, u32> = Default::default();
        for l in &fx.live {
            *by_kind.entry(l.kind).or_default() += 1;
        }
        info!(
            "XIVSIM_FX t={now_s:.2} live {} {:?} pending hits {} spawned/s {} | draws {} items {} vertices {} step {:.3} ms build {:.3} ms | files loading {loading} | pipelines {}",
            fx.live.len(),
            by_kind,
            fx.pending.len(),
            fx.stats.spawned,
            s.draws,
            s.items,
            s.vertices,
            scene.step_us as f64 / 1000.0,
            s.build_us as f64 / 1000.0,
            if scene.pipelines_ready() { "ready" } else { "compiling" }
        );
        fx.stats.spawned = 0;
    }
}

/// Whether an effect is held still by the time stop holding now (R18). Held: the level's effects (but the ones the stop's own
/// timelines are acting on, `free_level`), the tethers, the waymarks, and what an actor carries (players, and every NPC
/// the stop does not exempt: `exempt`). Never held: the hits and the world-placed effects of the exempt actors' actions, the
/// effects the exempt NPCs carry.
fn held_by(l: &Live, free_level: &HashSet<Key>, exempt: &dyn Fn(EntityRef) -> bool) -> bool {
    match l.kind {
        "hit" => false,
        "level" => !free_level.contains(&l.key),
        "tether" | "waymark" => true,
        _ => match l.attach {
            Attach::Actor(e, _) | Attach::Feet(e, _) | Attach::Held(e, ..) => !exempt(e),
            Attach::World(_) | Attach::GroundTarget { .. } => false,
        },
    }
}

fn manual_key(
    phase: u8,
    known: &mut Vec<(String, Xform, crate::game::arena::VfxKey)>,
    placement: &(String, Xform, crate::game::arena::VfxKey),
) -> Key {
    let slot = known.iter().position(|p| p == placement).unwrap_or_else(|| {
        known.push(placement.clone());
        known.len() - 1
    });
    Key::LevelStart(phase, slot)
}

fn level_phase<'a>(
    phases: &'a [xivsim_sim_core::defs::PhaseDef],
    current: u8,
    shown: Option<&str>,
) -> Option<&'a xivsim_sim_core::defs::PhaseDef> {
    match shown {
        Some(id) => phases.iter().find(|p| p.id == id),
        None => phases.get(current as usize),
    }
}

fn stem(path: &str) -> String {
    let f = path.rsplit('/').next().unwrap_or(path);
    f.split('.').next().unwrap_or(f).to_ascii_lowercase()
}

/// The looped effects of the pieces an entity wears (`.imc` `VfxId`, docs/tech/chara-import.md section 32): played for as long as the
/// entity is shown with its model. A weapon's effect follows the weapon; a piece of the body is on the actor (its bind points).
/// The video setting "share of the decorative effects" thins them evenly (no chance involved).
#[allow(clippy::type_complexity)]
fn gear_loops(
    poses: &ActorPoses,
    who: EntityRef,
    age: f64,
    density: f32,
    count: &mut u64,
    want: &mut Vec<(Key, &'static str, String, Attach, Option<EntityRef>, [f64; 3], bool, f64, Option<f64>)>,
) {
    let Some(pose) = actor_pose(poses, &who) else { return };
    for (k, g) in pose.gear.iter().enumerate() {
        let n = *count;
        *count += 1;
        // an actor whose model is hidden (`--isolate` of another seat) carries no effect of its gear, which comes back with the model
        // (counted all the same: the thinning of the others does not depend on who is hidden)
        if !pose.drawn {
            continue;
        }
        if !crate::ui::video::keeps_nth(density, n) {
            continue;
        }
        // a weapon the attach state hides (scale 0 in the race's table) shows no effect either
        if let Some((set, off)) = g.weapon {
            if pose.held.iter().any(|h| h.set == set && h.off_hand == off && h.hidden) {
                continue;
            }
        }
        let attach = match g.weapon {
            Some((set, off)) => Attach::Held(who, set, off),
            None => Attach::Actor(who, Xform::IDENTITY),
        };
        want.push((Key::Gear(who, k), "gear", g.path.clone(), attach, None, [1.0; 3], true, age, None));
    }
}

#[allow(clippy::type_complexity)]
fn status_loops(
    ix: &FxIndex,
    who: EntityRef,
    statuses: &[xivsim_sim_core::Status],
    now: f64,
    want: &mut Vec<(Key, &'static str, String, Attach, Option<EntityRef>, [f64; 3], bool, f64, Option<f64>)>,
) {
    for s in statuses {
        let Some(e) = ix.statuses.get(&s.sid) else { continue };
        // the status' own loops, then the loops its param names (ParamEffect 28, `loops_by_param`); the param is part of
        // the key, so a status put again with another param (Temporal Prison: cage 134, then 149) swaps its loop
        let by_param = s.param.and_then(|p| e.loops_by_param.get(&p).map(|l| (p, l)));
        let own = e.loops.iter().enumerate().map(|(k, p)| (k, p));
        let named = by_param.into_iter().flat_map(|(param, l)| l.iter().enumerate().map(move |(k, p)| ((param as usize + 1) << 8 | k, p)));
        for (k, p) in own.chain(named) {
            // looped for the status' duration, ended by its removal
            let age = (now - s.applied_tick as f64).max(0.0) / 60.0;
            want.push((Key::StatusLoop(who, s.sid, k), "status", p.clone(), Attach::Actor(who, Xform::IDENTITY), None, [1.0; 3], true, age, None));
        }
    }
}

/// AVFX frames an effect rebuilt at `age` seconds is advanced by: all of them for a finite run (one that ended before the
/// instant is then over, see the spawn loop), at most [`MAX_FF_FRAMES`] for a `steady` one (a loop, or an effect a timeline holds).
fn advance_frames(age: f64, steady: bool) -> u32 {
    let n = (age * FPS) as u32;
    if steady {
        n.min(MAX_FF_FRAMES)
    } else {
        n
    }
}

/// Age (s) of a level effect a timeline started at `since` (on the held clock, `held_s` now, or on the sim's, `sim_s`, when the
/// start is free of the time stop); an effect no timeline started began with the phase, `phase_age`.
fn level_age(since: Option<crate::game::arena::Since>, held_s: f64, sim_s: f64, phase_age: f64) -> f64 {
    since.map_or(phase_age, |s| ((if s.free { sim_s } else { held_s }) - s.at).max(0.0))
}

fn finite_of(scene: &VfxScene, id: u64) -> bool {
    scene.world.rt.effect(id).is_some_and(|e| e.run_length < ENDLESS || e.ends_by_itself())
}

fn kill(scene: &mut VfxScene, id: u64) {
    super::audio::note_kill(id);
    if let Some(e) = scene.world.rt.effect_mut(id) {
        e.queued = true;
    }
}

fn stop_live(scene: &mut VfxScene, live: &Live) {
    kill(scene, live.id);
    if matches!(live.key, Key::GroundPreview { .. } | Key::TargetRing(..)) {
        // Cancel or confirm can happen without a simulation step. Remove the
        // old UI layer now, including already emitted particles.
        scene.world.rt.effects.retain(|effect| effect.id != live.id);
        scene.world.playing.remove(&live.id);
    }
}

/// Host release = FireTrigger(1) (trigger record 0); an effect without one is freed (xvfx `release`).
fn release(scene: &mut VfxScene, id: u64) {
    if let Some(e) = scene.world.rt.effect_mut(id) {
        e.release();
    }
}

/// Host placement of an attach point now.
fn host_of(frames: &Frames, a: &Attach) -> Option<(Xform, Option<ActorFrame>, f64)> {
    match a {
        Attach::World(x) => Some((*x, None, 1.0)),
        Attach::GroundTarget { root, local } => Some((root.mul(local), None, 1.0)),
        Attach::Feet(e, local) => frames.get(e).map(|f| (f.root.mul(local), None, 1.0)),
        Attach::Actor(e, local) => frames.get(e).map(|f| (f.root.mul(local), Some(f.clone()), frames.scale(e))),
        // The held host, unlike an actor's unscaled root, already carries the full draw scale.
        Attach::Held(e, set, off) => frames.held(e, *set, *off).map(|f| (f.root, Some(f.clone()), 1.0)),
    }
}

/// Pass the live bind points and bTSc scale with the host. A held model already
/// carries the full scale in its transform. The bVSc height factor remains 1.
#[allow(clippy::too_many_arguments)]
fn spawn(
    fx: &mut FxState,
    scene: &mut VfxScene,
    frames: &Frames,
    info: EffInfo,
    attach: Attach,
    target: Option<EntityRef>,
    scale: [f64; 3],
    looping: bool,
    duration: f64,
    what: (&str, &str),
    follow_target: bool,
    timing: HitTiming,
) -> Option<u64> {
    let (host, caster, actor_scale) = host_of(frames, &attach)?;
    // debug aid: `XIVSIM_FX_SKIP=a,b` does not start the effects whose file path contains one of the words
    static SKIP: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let skip = SKIP.get_or_init(|| std::env::var("XIVSIM_FX_SKIP").map(|v| v.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()).unwrap_or_default());
    if skip.iter().any(|w| what.1.contains(w.as_str())) {
        return None;
    }
    if fx.trace {
        let at = match &attach {
            Attach::World(x) | Attach::GroundTarget { root: x, .. } => format!("world ({:.1}, {:.1}, {:.1})", x.origin.x, x.origin.y, x.origin.z),
            Attach::Actor(e, _) => format!("{e:?}"),
            Attach::Feet(e, _) => format!("feet of {e:?}"),
            Attach::Held(e, set, off) => format!("weapon w{set:04}{} of {e:?}", if *off { " (off hand)" } else { "" }),
        };
        info!("XIVSIM_FX_SPAWN t={:.2} {} {} ({}) on {at}{} scale {:?} age={:.2}", fx.now_s, what.0, stem(what.1), what.1, target.map(|t| format!(" -> {t:?}")).unwrap_or_default(), scale, timing.age);
    }
    let params = SpawnParams {
        host,
        scale,
        actor_scale,
        height_factor: 1.0,
        looping,
        duration,
        caster,
        target: if let Attach::GroundTarget { root, .. } = attach {
            Some(ActorFrame { root, points: Vec::new() })
        } else {
            target.and_then(|t| frames.get(&t).cloned())
        },
        // FitGround particles land on the floor; the level collision is not read: the fight floor is the plane y = 0
        // (actors stand on it, shapes::to_world). OPEN: a level with floors at other heights needs its collision.
        ground_y: 0.0,
    };
    fx.stats.spawned += 1;
    let at = params.host.origin;
    let id = scene.world.spawn(info.idx, params);
    if follow_target && target.is_some() {
        if let Some(effect) = scene.world.rt.effect_mut(id) {
            effect.set_target_point_follow_through_cutoff(true);
            if fx.trace {
                info!("XIVSIM_FX_FOLLOW t={:.2} {} -> {target:?}", fx.now_s, what.1);
            }
        }
    }
    // Advance a late hit on the authored clock. In particular, a timeline-held
    // effect may already be gone, or part way through its release tail.
    let mut stop_after = None;
    if let Some((at, release_tail)) = timing.stop.filter(|(at, _)| timing.age >= *at) {
        if !finite_of(scene, id) {
            if !release_tail {
                kill(scene, id);
                return None;
            }
            stop_after = Some(advance_frames(at, false));
        }
    }
    let age_frames = advance_frames(timing.age, false);
    if age_frames > 0 || stop_after.is_some() {
        for frame in 0..=age_frames {
            if stop_after == Some(frame) {
                release(scene, id);
            }
            if frame == age_frames {
                break;
            }
            scene.world.rt.step_only(id, 1.0 / FPS);
            if scene.world.rt.effect(id).is_none() {
                break;
            }
        }
        if scene.world.rt.effect(id).is_none() {
            super::audio::note_kill(id);
            return None;
        }
    }
    // the sounds of the effect's emitters (engine position, phase ticks), only with an audio pack
    if fx.snd.on() && age_frames == 0 {
        if let Some(e) = scene.world.effects.get(info.idx) {
            fx.snd.effect(id, &e.path, &e.def.file, [at.x, at.y, at.z], fx.now_s * 60.0);
        }
    }
    Some(id)
}

/// A one-shot effect (its own run).
#[allow(clippy::too_many_arguments)]
fn one_shot(
    fx: &mut FxState,
    scene: &mut VfxScene,
    frames: &Frames,
    kind: &'static str,
    path: &str,
    attach: Attach,
    target: Option<EntityRef>,
    scale: f64,
    stop_at: Option<(f64, bool)>,
) -> Option<u64> {
    let info = match fx.eff(path) {
        Some(i) => i,
        None => {
            fx.warn_once(format!("{kind} effect {path} not loaded yet at its event: skipped"));
            return None;
        }
    };
    let attach = hosted(info, attach);
    let id = spawn(fx, scene, frames, info, attach, target, [scale; 3], false, -1.0, (kind, path), false, HitTiming::default())?;
    let finite = finite_of(scene, id);
    fx.serial += 1;
    let key = Key::Once(fx.serial);
    fx.live.push(Live { id, key, kind, path: path.to_string(), attach, target, stop_at, finite });
    Some(id)
}

/// The hits of an action event, each at its timeline time.
#[allow(clippy::too_many_arguments)]
fn schedule_hits(fx: &mut FxState, v: &WorldView, frames: &Frames, at: f64, src: EntityRef, aid: u32, targets: Vec<EntityRef>, pos: Option<GVec2>, fallback: bool) {
    // the sounds of the action's end / hit timelines (C063): from the event, on the caster, a hit timeline on its first target
    if fx.snd.on() {
        if let Some(a) = fx.index.actions.get(&aid).cloned() {
            if let Some(p) = &a.tmb_end {
                fx.snd.timeline(p, "end", aid, at, Some(src));
            }
            if let Some(p) = &a.tmb_hit {
                fx.snd.timeline_after(p, "hit", aid, at, Some(targets.first().copied().unwrap_or(src)), a.tmb_end.as_deref());
            }
        }
    }
    let Some(a) = fx.index.actions.get(&aid) else {
        fx.warn_once(format!("action {aid}: not in the game index (no effect)"));
        return;
    };
    let src_root = fx.caster_root(frames, src);
    let inferred = targets.is_empty() && !fx.rules.action_effects_only;
    let ids = if inferred { actors_in_shape(v, a, src, pos) } else { targets };
    let main = aoe_main_target(v, a, &ids, pos);
    let roots = ids.iter().filter_map(|t| frames.get(t).map(|f| (*t, f.root))).collect();
    let targets = Arc::new(HitTargets { ids, inferred, main, roots });
    let bearings = cones_at(v, src, at, &fx.rules);
    let cones_open = bearings.is_none();
    let cones = bearings.unwrap_or_default();
    let snapshot = HitSnapshot { source: HitSource::Action(aid), src, targets, pos, src_root, cones, event_at: at, cones_open, fallback, replay: fx.replaying };
    schedule_timeline(fx, snapshot);
}

fn schedule_timeline(fx: &mut FxState, snapshot: HitSnapshot) {
    if let Some(recs) = fx.timeline_hits(snapshot.source) {
        fx.enqueue_timeline_hits(snapshot, recs, false);
    } else if fx.waiting_hit_timelines.len() < MAX_WAITING_ACTIONS {
        fx.waiting_hit_timelines.push(WaitingHitTimeline {
            snapshot,
            deadline: fx.now_s * 60.0 + LATE_DROP_S * 60.0,
        });
    } else {
        fx.warn_once("hit timeline queue is full".to_string());
    }
}

fn detached_caster_root(src_root: Option<Xform>, pos: Option<GVec2>, cast_type: i64) -> Option<Xform> {
    src_root.or_else(|| {
        // A ground helper can emit its hit and despawn before the renderer sees its transform.
        // Circles and donuts can use the impact position without a caster bearing.
        if matches!(cast_type, 2 | 10) {
            pos.map(|p| actors::root_frame(p, 0.0, 0.0))
        } else {
            None
        }
    })
}

/// Ground bursts are cast-end AVFX at the origin of a local area attack.
/// An explicit packet position is authoritative, even if its actor moved
/// before C012 or the player jumped past the event in the timeline.
fn ground_placements(h: &PendingHit, info: EffInfo, a: &index::ActionEntry, follow: bool, local: Xform) -> Option<Vec<(Attach, Option<EntityRef>)>> {
    if h.rec.on_target || follow || !matches!(a.cast_type, 2 | 7 | 10) || !(a.range > 0.0 && a.range < 40.0) {
        return None;
    }
    let impact = h.snapshot.pos.map(|p| actors::root_frame(p, 0.0, 0.0));
    let anchors = match info.root_binder? {
        RootBinder::Caster => {
            let mut root = impact.or(h.snapshot.src_root)?;
            root.origin.y = 0.0;
            vec![(Attach::World(root.mul(&local)), None)]
        }
        RootBinder::Target => {
            let ground = |mut root: Xform| {
                root.origin.y = 0.0;
                (Attach::GroundTarget { root, local }, None)
            };
            if let Some(root) = impact {
                vec![ground(root)]
            } else {
                h.snapshot.targets.destinations().iter()
                    .filter_map(|target| h.snapshot.targets.roots.iter().find(|(id, _)| id == target))
                    .map(|(_, root)| ground(*root))
                    .collect()
            }
        }
    };
    (!anchors.is_empty()).then_some(anchors)
}

/// One timed hit, placement rules in their order:
/// 1. on the caster (bind 0): a ground position with no target -> at that position;
///    an effect bound to its target -> once per target (or the main target of one area attack, H71), on the caster;
///    else on the caster, turned to its single target (cast type 1) or along the cones drawn at its feet (one per cone
///    when there are several, H59; H37 otherwise); a removed caster -> where it stood, or the impact position
///    for a circle or donut when its transform is unavailable.
/// 2. on the targets (bind 1): each target (removed ones where they stood), none -> the ground position.
fn hit_placements(
    frames: &Frames,
    h: &PendingHit,
    info: EffInfo,
    action: Option<&index::ActionEntry>,
    follow: bool,
    target_point_on_ground: bool,
) -> Vec<(Attach, Option<EntityRef>)> {
    let cast_type = action.map_or(0, |a| a.cast_type);
    let off = Xform::new(Basis::IDENTITY, Vec3::from_arr(h.rec.pos));
    if target_point_on_ground && !h.rec.on_target {
        if info.root_binder == Some(RootBinder::Target) {
            return h.snapshot.pos.into_iter().map(|pos| {
                let root = actors::root_frame(pos, 0.0, 0.0);
                (Attach::GroundTarget { root, local: off }, None)
            }).collect();
        }
        if frames.get(&h.snapshot.src).is_some() {
            return vec![(Attach::Actor(h.snapshot.src, off), None)];
        }
        return h.snapshot.src_root.into_iter().map(|root| (Attach::World(root.mul(&off)), None)).collect();
    }
    if let Some(anchors) = action.and_then(|a| ground_placements(h, info, a, follow, off)) {
        return anchors;
    }
    // targets, main target and cones are those of the event (PendingHit doc)
    let targets: &[EntityRef] = if h.snapshot.targets.inferred && !h.rec.on_target && !info.target_bound { &[] } else { &h.snapshot.targets.ids };
    let cones = &h.snapshot.cones;
    let mut placed: Vec<(Attach, Option<EntityRef>)> = Vec::new();
    if !h.rec.on_target {
        // R24: an event that names a ground position away from its caster (Tetrashatter of each Judgment Crystal puddle: caster
        // Alexander, the 4 roles as targets, `pos` = the puddle) plays at that position, not on the caster.
        let away = h.snapshot.pos.is_some_and(|p| {
            let at = actors::root_frame(p, 0.0, 0.0).origin;
            h.snapshot.src_root.is_some_and(|root| {
                let (dx, dz) = (f64::from(at.x - root.origin.x), f64::from(at.z - root.origin.z));
                dx.hypot(dz) > 1.0
            })
        });
        if (h.snapshot.targets.inferred || (away && !info.target_bound)) && h.snapshot.pos.is_some() && cast_type != 1 {
            let p = h.snapshot.pos.unwrap();
            placed.push((Attach::World(actors::root_frame(p, 0.0, 0.0).mul(&off)), None));
        } else if frames.get(&h.snapshot.src).is_some() {
            if info.target_bound && !targets.is_empty() {
                for t in h.snapshot.targets.destinations() {
                    placed.push((Attach::Actor(h.snapshot.src, off), Some(*t)));
                }
            } else {
                // directions are taken against the caster's facing AT THE EVENT, then the effect follows the caster
                // (Caster binder): a caster that turns after the snapshot turns the effect with it, as in the game
                // R24: the caster's facing of THIS frame, not of the event's: a script that turns its NPC and fires the action in
                // the same tick (CC's Alpha cones of Inception) reaches the view one tick later, so the snapshot of the event
                // still held the old facing, and the effect, which then follows the caster's new facing, turned twice.
                let src_root = frames.get(&h.snapshot.src).map(|f| f.root).or(h.snapshot.src_root).unwrap();
                if cast_type == 1 && !targets.is_empty() && targets[0] != h.snapshot.src {
                    let at = h.snapshot.targets.roots.iter().find(|(e, _)| *e == targets[0]).map(|(_, r)| r.origin).or_else(|| frames.get(&targets[0]).map(|t| t.root.origin));
                    let yaw = at.map(|p| yaw_to(&src_root, p)).unwrap_or(0.0);
                    placed.push((Attach::Actor(h.snapshot.src, rot_y(yaw).mul(&off)), None));
                } else if cones.len() >= 2 && matches!(cast_type, 3 | 13) {
                    for b in cones.iter() {
                        placed.push((Attach::Actor(h.snapshot.src, rot_y(rel_yaw(&src_root, *b)).mul(&off)), None));
                    }
                } else if let Some(b) = cones.first() {
                    placed.push((Attach::Actor(h.snapshot.src, rot_y(rel_yaw(&src_root, *b)).mul(&off)), None));
                } else {
                    placed.push((Attach::Actor(h.snapshot.src, off), None));
                }
            }
        } else if let Some(r) = detached_caster_root(h.snapshot.src_root, h.snapshot.pos, cast_type) {
            placed.push((Attach::World(r.mul(&off)), None));
        }
    } else {
        for t in targets {
            if frames.get(t).is_some() {
                placed.push((Attach::Actor(*t, off), None));
            } else if let Some((_, r)) = h.snapshot.targets.roots.iter().find(|(e, _)| e == t) {
                placed.push((Attach::World(r.mul(&off)), None));
            }
        }
        if placed.is_empty() {
            if let Some(p) = h.snapshot.pos {
                placed.push((Attach::World(actors::root_frame(p, 0.0, 0.0).mul(&off)), None));
            }
        }
    }
    placed
}

fn play_hit(fx: &mut FxState, scene: &mut VfxScene, frames: &Frames, h: &PendingHit, info: EffInfo, now: f64, phase_id: &str) {
    let aid = h.snapshot.source.action();
    let action = aid.and_then(|id| fx.index.actions.get(&id));
    let cast_type = action.map_or(0, |a| a.cast_type);
    let timing = h.timing(now);
    // An effect that never ends by itself stops with its timeline.
    let tl_end = timing.stop.filter(|(at, _)| *at > timing.age).map(|(at, release)| (now + (at - timing.age) * 60.0, release));
    let what = if fx.trace { format!("hit of {}", h.snapshot.source) } else { String::new() };
    let follow = aid.is_some_and(|id| fx.rules.follows_target(phase_id, id, &h.rec.path));
    let target_point_on_ground = aid.is_some_and(|id| fx.rules.target_point_on_ground.contains(&id));
    let placed = hit_placements(frames, h, info, action, follow, target_point_on_ground);
    for (attach, target) in placed {
        let Some(id) = spawn(fx, scene, frames, info, attach, target, [h.rec.scale; 3], false, -1.0, (&what, &h.rec.path), follow, timing) else { continue };
        let endless = scene.world.rt.effect(id).is_some_and(|e| e.run_length >= ENDLESS && !e.ends_by_itself());
        let finite = finite_of(scene, id);
        // video setting "share of the decorative effects": a finite hit effect (played after its damage was resolved: it tells
        // nothing of a mechanic to come) is dropped when the running count of them is not one of the share kept. Endless
        // ones (held by a timeline) are never dropped. No chance involved: the same fight drops the same ones.
        if finite {
            let n = fx.hit_count;
            fx.hit_count += 1;
            if !crate::ui::video::keeps_nth(fx.density, n) {
                if let Some(e) = scene.world.rt.effect_mut(id) {
                    e.queued = true;
                }
                continue;
            }
        }
        if fx.trace && matches!(cast_type, 3 | 13) {
            if let (Some(aid), Some(e)) = (aid, scene.world.rt.effect(id)) {
                let f = e.params.host.basis.column(2);
                let bearing = f64::from(f.x).atan2(f64::from(f.z)).to_degrees().rem_euclid(360.0);
                info!("XIVSIM_FX_CONE t={:.3} action={aid} src={:?} bearing={bearing:.4} id={id} replay={}", fx.now_s, h.snapshot.src, h.snapshot.replay);
            }
        }
        fx.serial += 1;
        fx.live.push(Live {
            id,
            key: Key::Once(fx.serial),
            kind: "hit",
            path: h.rec.path.clone(),
            attach,
            target,
            stop_at: if endless { tl_end } else { None },
            finite,
        });
    }
}

fn rot_y(yaw: f64) -> Xform {
    Xform::new(Basis::from_axis_angle(Vec3::UP, yaw), Vec3::ZERO)
}

/// Yaw (about +Y, engine space) from `root`'s facing to the direction of `to`.
fn yaw_to(root: &Xform, to: Vec3) -> f64 {
    let d = to - root.origin;
    let world = f64::from(d.x).atan2(f64::from(d.z));
    let f = root.basis.xform(Vec3::new(0.0, 0.0, 1.0));
    world - f64::from(f.x).atan2(f64::from(f.z))
}

/// Yaw relative to `root` of a compass bearing (degrees).
fn rel_yaw(root: &Xform, bearing: f64) -> f64 {
    let f = root.basis.xform(Vec3::new(0.0, 0.0, 1.0));
    bearing.to_radians() - f64::from(f.x).atan2(f64::from(f.z))
}

/// None requests the following tick's view. A helper created on the same tick
/// as the hit may only appear then. An explicit emitter always supplies its own
/// bearing, even if three other emitters have just fired from the same origin.
fn cones_at(v: &WorldView, who: EntityRef, now: f64, rules: &rules::FxRules) -> Option<Vec<f64>> {
    let at = match who {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == s)?.pos,
        EntityRef::Npc(id) => {
            let n = v.npcs.iter().find(|n| n.id == id)?;
            if rules.oriented_helpers.contains(&n.oid) {
                return Some(Vec::new());
            }
            n.pos
        }
    };
    // Only the newest group (within 0.3 s) of cone warnings at the actor's feet.
    let cones = v.telegraphs.iter().filter(|t| matches!(t.shape, Shape::Cone { .. })
        && t.origin.distance(at) < 1.0 && now - (t.spawned_tick as f64) <= 60.0);
    let newest = cones.clone().map(|t| t.spawned_tick).max()?;
    Some(cones.filter(|t| t.spawned_tick + 18 >= newest).map(|t| t.bearing).collect())
}

/// ONE area attack (cast type 2, radius below 20, every target inside it, one on
/// the effect position) plays one effect, on that main target.
fn aoe_main_target(v: &WorldView, a: &index::ActionEntry, targets: &[EntityRef], pos: Option<GVec2>) -> Option<EntityRef> {
    if targets.len() < 2 || a.cast_type != 2 || a.range <= 0.0 || a.range >= 20.0 {
        return None;
    }
    let p = pos?;
    let mut main = None;
    for t in targets {
        let tp = match t {
            EntityRef::Player(s) => v.players.iter().find(|x| x.slot == *s).map(|x| x.pos),
            EntityRef::Npc(id) => v.npcs.iter().find(|x| x.id == *id).map(|x| x.pos),
        }?;
        let d = tp.distance(p);
        if d > a.range + 0.5 {
            return None;
        }
        if d < 1.0 && main.is_none() {
            main = Some(*t);
        }
    }
    main
}

/// the players inside the action's range around the effect position (ground circles,
/// cast type 2 / 7) or the caster; a range of 0 or 40+ (the arena) takes everyone.
fn actors_in_shape(v: &WorldView, a: &index::ActionEntry, src: EntityRef, pos: Option<GVec2>) -> Vec<EntityRef> {
    let centre = match (pos, a.cast_type) {
        (Some(p), 2 | 7) => Some(p),
        _ => match src {
            EntityRef::Player(s) => v.players.iter().find(|p| p.slot == s).map(|p| p.pos),
            EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == id).map(|n| n.pos),
        },
    };
    v.players
        .iter()
        .filter(|p| EntityRef::Player(p.slot) != src)
        .filter(|p| a.range <= 0.0 || a.range >= 40.0 || centre.is_some_and(|c| p.pos.distance(c) <= a.range + 1.0))
        .map(|p| EntityRef::Player(p.slot))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn co_located_helpers_keep_their_own_bearing_after_removal() {
        let pos = GVec2::new(100.0, 93.0);
        let a = NpcId { index: 4, gen: 0 };
        let b = NpcId { index: 5, gen: 0 };
        let mut fx = FxState::default();
        let mut frames = Frames::default();
        let first = actors::root_frame(pos, 0.0, 27.0);
        let second = actors::root_frame(pos, 0.0, 167.5);
        fx.helper_roots.insert(a, first);
        fx.helper_roots.insert(b, second);
        let saved = fx.caster_root(&frames, EntityRef::Npc(a));
        fx.helper_roots.remove(&a);
        assert_eq!(detached_caster_root(saved, Some(pos), 13), Some(first));
        assert_eq!(fx.caster_root(&frames, EntityRef::Npc(b)), Some(second));
        assert_eq!(fx.caster_root(&frames, EntityRef::Npc(a)), None);
        assert_eq!(fx.caster_root(&frames, EntityRef::Npc(NpcId { index: 5, gen: 1 })), None);
        // The current view wins if the caster has moved.
        frames.map.insert(EntityRef::Npc(b), (ActorFrame { root: first, points: vec![] }, 1.0, 0.5));
        assert_eq!(fx.caster_root(&frames, EntityRef::Npc(b)), Some(first));
    }

    #[test]
    fn detached_ground_helper_uses_impact_position_for_circles_and_donuts() {
        // A Heavy Impact centre is one of Guerrique's positions 7 yalms from the arena centre.
        let pos = GVec2::new(100.0, 93.0);
        let impact = Xform::new(Basis::IDENTITY, Vec3::new(0.0, 0.0, 7.0));
        for cast_type in [2, 10] {
            assert_eq!(detached_caster_root(None, Some(pos), cast_type), Some(impact));
            assert_eq!(detached_caster_root(Some(Xform::IDENTITY), Some(pos), cast_type), Some(Xform::IDENTITY));
            assert_eq!(detached_caster_root(None, None, cast_type), None);
        }
        assert_eq!(detached_caster_root(None, Some(pos), 13), None);
    }

    #[test]
    fn updating_a_binder_keeps_storage_but_never_a_stale_target_or_point() {
        let mut host = None;
        let mut f = ActorFrame { root: Xform::IDENTITY, points: vec![(3, Xform::IDENTITY), (46, Xform::IDENTITY)] };
        refresh_host(&mut host, Some(&f));
        let storage = host.as_ref().unwrap().points.as_ptr();
        f.points.pop();
        f.root.origin = Vec3::new(1.0, 0.0, 1.0);
        refresh_host(&mut host, Some(&f));
        let copy = host.as_ref().unwrap();
        assert_eq!(copy, &f);
        assert_eq!(copy.points.as_ptr(), storage);
        assert_eq!(copy.point(46), None);
        refresh_host(&mut host, None);
        assert!(host.is_none());
    }

    #[test]
    fn manual_effects_only_survive_an_identical_placement_in_the_same_phase() {
        let mut known = Vec::new();
        let mut a = ("border.avfx".to_owned(), Xform::IDENTITY, ("wall".to_owned(), vec![5], 7));
        let key = manual_key(1, &mut known, &a);
        assert_eq!(manual_key(1, &mut known, &a), key);
        assert_ne!(manual_key(2, &mut known, &a), key);
        assert_eq!(known.len(), 1);
        a.1.origin.x += 1.0;
        assert_ne!(manual_key(1, &mut known, &a), key);
        a.1 = Xform::IDENTITY;
        a.2.2 = 8;
        assert_ne!(manual_key(1, &mut known, &a), key);
        a.2.2 = 7;
        a.0 = "other.avfx".to_owned();
        assert_ne!(manual_key(1, &mut known, &a), key);
    }

    #[test]
    fn limit_cut_uses_the_shown_room_until_j_kick() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea");
        let pack = xivsim_pack::mount_dir(dir).unwrap();
        let defs = pack.run_defs("lpdu").unwrap();
        let before = level_phase(&defs.phases, 1, Some("p1")).unwrap();
        let after = level_phase(&defs.phases, 1, Some("p2")).unwrap();
        assert_eq!(before.index, 0);
        assert_ne!(Key::Level(before.index, 0), Key::Level(after.index, 0));
        assert_eq!(level_phase(&defs.phases, 1, None), Some(after));
        assert!(level_phase(&defs.phases, 1, Some("unknown")).is_none());
    }
    use xivsim_sim_core::Slot;

    fn live(kind: &'static str, key: Key, attach: Attach) -> Live {
        Live { id: 1, key, kind, path: String::new(), attach, target: None, stop_at: None, finite: false }
    }

    fn pending(src: EntityRef, aid: u32, fallback: bool) -> PendingHit {
        let rec = HitRec { path: String::new(), on_target: false, delay: 0.5, pos: [0.0; 3], scale: 1.0, tl_len: 0.0, release_at_end: false };
        PendingHit {
            due: 10.0,
            rec,
            catch_up: false,
            snapshot: HitSnapshot {
                source: HitSource::Action(aid),
                src,
                targets: Arc::default(),
                pos: None,
                src_root: None,
                cones: Vec::new(),
                event_at: 0.0,
                cones_open: true,
                fallback,
                replay: false,
            },
        }
    }

    #[test]
    fn moving_stack_keeps_a_single_destination_across_delayed_hits() {
        let ids = Slot::ALL.map(EntityRef::Player).to_vec();
        let main = ids[3];
        let stack = HitTargets { ids: ids.clone(), main: Some(main), ..Default::default() };
        assert_eq!(stack.destinations(), &[main]);
        assert_eq!(stack.ids.len(), 8);
        let spread = HitTargets { ids: ids.clone(), ..Default::default() };
        assert_eq!(spread.destinations(), ids);
    }

    #[test]
    fn distant_target_point_bursts_use_one_packet_position_when_played_or_rebuilt() {
        let src = EntityRef::Npc(NpcId { index: 0, gen: 0 });
        let [first, second, ..] = Slot::ALL.map(EntityRef::Player);
        let impact = GVec2::new(95.0, 110.0);
        let moved = actors::root_frame(GVec2::new(93.0, 104.0), 0.0, 90.0);
        let mut frames = Frames::default();
        for id in [src, first, second] {
            frames.map.insert(id, (ActorFrame { root: moved, points: vec![] }, 1.0, 0.5));
        }
        let info = EffInfo { idx: 0, cone: false, target_bound: true, root_binder: Some(RootBinder::Target), unbound: false };
        // DSR Heavensflame and TEA Optical Sight both start their end AVFX
        // on a Target Point. Their packets can name several impacted actors.
        for (aid, range) in [(25311, 10.0), (18573, 6.0)] {
            let action = index::ActionEntry { cast_type: 2, range, ..Default::default() };
            let mut h = pending(src, aid, false);
            h.snapshot.pos = Some(impact);
            h.snapshot.targets = Arc::new(HitTargets { ids: vec![first, second], ..Default::default() });
            for replay in [false, true] {
                h.snapshot.replay = replay;
                let placed = hit_placements(&frames, &h, info, Some(&action), false, false);
                let [(Attach::GroundTarget { root, .. }, None)] = placed.as_slice() else {
                    panic!("expected exactly one fixed impact, got {placed:?}");
                };
                assert_eq!(*root, actors::root_frame(impact, 0.0, 0.0));
            }
            // Explicit tracking and hits on the target's body keep their own bindings.
            let tracking = hit_placements(&frames, &h, info, Some(&action), true, false);
            assert!(matches!(tracking[0], (Attach::Actor(id, _), Some(t)) if id == src && t == first));
            h.rec.on_target = true;
            let body = hit_placements(&frames, &h, info, Some(&action), false, false);
            assert!(matches!(body[0], (Attach::Actor(id, _), None) if id == first));
        }
    }

    #[test]
    fn a_local_caster_burst_uses_the_caster_snapshot_but_a_cone_keeps_its_binding() {
        let src = EntityRef::Npc(NpcId { index: 0, gen: 0 });
        let root = actors::root_frame(GVec2::new(93.0, 100.0), 0.0, 90.0);
        let mut h = pending(src, 25558, false);
        h.snapshot.src_root = Some(root);
        let moved = actors::root_frame(GVec2::new(90.0, 105.0), 0.0, 120.0);
        let mut frames = Frames::default();
        frames.map.insert(src, (ActorFrame { root: moved, points: vec![] }, 1.0, 0.5));
        let info = EffInfo { idx: 0, cone: false, target_bound: false, root_binder: Some(RootBinder::Caster), unbound: false };
        let mut action = index::ActionEntry { cast_type: 2, range: 6.0, ..Default::default() };
        let circle = hit_placements(&frames, &h, info, Some(&action), false, false);
        assert!(matches!(circle.as_slice(), [(Attach::World(at), None)] if *at == root));
        action.cast_type = 13;
        let cone = hit_placements(&frames, &h, info, Some(&action), false, false);
        assert!(matches!(cone.as_slice(), [(Attach::Actor(id, _), None)] if *id == src));
    }

    #[test]
    fn starstorm_ground_layers_use_the_chosen_point_even_without_a_living_victim() {
        let src = EntityRef::Player(Slot::ALL[0]);
        let root = actors::root_frame(GVec2::new(100.0, 100.0), 0.0, 0.0);
        let point = GVec2::new(117.0, 92.0);
        let mut frames = Frames::default();
        frames.map.insert(src, (ActorFrame { root, points: vec![] }, 1.0, 0.5));
        let mut h = pending(src, 204, false);
        h.snapshot.pos = Some(point);
        h.snapshot.src_root = Some(root);
        let action = index::ActionEntry { cast_type: 2, range: 10.0, target_area: true, ..Default::default() };
        let target_point = EffInfo { idx: 0, cone: false, target_bound: true, root_binder: Some(RootBinder::Target), unbound: false };
        for ids in [vec![], vec![EntityRef::Npc(NpcId { index: 1, gen: 0 }), EntityRef::Npc(NpcId { index: 2, gen: 0 })]] {
            h.snapshot.targets = Arc::new(HitTargets { ids, ..Default::default() });
            let impacts = hit_placements(&frames, &h, target_point, Some(&action), false, true);
            assert!(matches!(impacts.as_slice(), [(Attach::GroundTarget { root, .. }, None)]
                if *root == actors::root_frame(point, 0.0, 0.0)));
            // The action's other records include a Caster Point, a bone binder and camera AVFX.
            for root_binder in [Some(RootBinder::Caster), None] {
                let caster_point = EffInfo { target_bound: false, root_binder, ..target_point };
                let launch = hit_placements(&frames, &h, caster_point, Some(&action), false, true);
                assert!(matches!(launch.as_slice(), [(Attach::Actor(id, _), None)] if *id == src));
            }
        }
        h.snapshot.pos = None;
        assert!(hit_placements(&frames, &h, target_point, Some(&action), false, true).is_empty());
    }

    #[test]
    fn missing_party_timeline_uses_the_index_and_releases_bulk_preload() {
        let mut fx = FxState::default();
        Arc::make_mut(&mut fx.index).actions.insert(204, index::ActionEntry {
            tmb_end: Some("example.tmb".into()),
            hit: vec!["fallback.avfx".into()],
            ..default()
        });
        fx.prime_action(204);
        fx.prime_action(204);
        fx.prime_action(99999);
        fx.prime_hits();
        assert_eq!(fx.early_timelines, [204]);
        fx.bytes.insert("example.tmb".into(), None);
        fx.prime_hits();
        assert!(fx.early_timelines.is_empty());
        assert_eq!(fx.hits[&HitSource::Action(204)][0].path, "fallback.avfx");
    }

    #[test]
    fn starstorm_preview_keeps_the_same_ground_radius_after_confirmation() {
        let mut point = crate::ui::fight::ground::GroundPoint {
            at: GVec2::new(117.0, 92.0),
            radius: 10.0,
            valid: true,
            confirmed: false,
        };
        assert_eq!(ground_preview_layer(point), Some(("vfx/common/eff/gl_target1.avfx", [10.0, 1.0, 10.0])));
        assert!(ground_preview_layer(crate::ui::fight::ground::GroundPoint { radius: f32::NAN, ..point }).is_none());
        point.valid = false;
        assert!(ground_preview_layer(point).is_none());
        point.confirmed = true;
        assert_eq!(ground_preview_layer(point), Some(("vfx/omen/eff/general_1bpf.avfx", [10.0, 7.2, 10.0])));
        point.radius = 0.0;
        assert!(ground_preview_layer(point).is_none());
    }

    #[test]
    fn stopping_the_ground_cursor_removes_its_instance_on_a_paused_frame() {
        let mut scene = VfxScene::default();
        let avfx = xivsim_xivformats::avfx::AvfxFile::parse(b"XFVA\0\0\0\0").unwrap();
        let asset = scene.world.add("cursor.avfx", avfx, Vec::new());
        let id = scene.world.spawn(asset, SpawnParams::default());
        let mut cursor = live("ground preview", Key::GroundPreview { confirmed: false }, Attach::World(Xform::IDENTITY));
        cursor.id = id;
        let frame = scene.world.rt.frame;
        stop_live(&mut scene, &cursor);
        assert!(scene.world.rt.effect(id).is_none());
        assert!(!scene.world.playing.contains_key(&id));
        assert_eq!(scene.world.rt.frame, frame);
        assert_ne!(cursor.key, Key::GroundPreview { confirmed: true });
    }

    /// DSR Holiest of Holy: the cast-end hits (grace 0.25 s) and the effect event (0.26 s after the bar) are one hit. The
    /// event drops the waiting cast-end hits of its own action and caster only; hits of the event itself stay.
    #[test]
    fn an_effect_event_replaces_the_waiting_cast_end_hits_of_its_action() {
        let a = EntityRef::Npc(NpcId { index: 0, gen: 0 });
        let b = EntityRef::Npc(NpcId { index: 1, gen: 0 });
        let mut fx = FxState::default();
        fx.pending = vec![pending(a, 25300, true), pending(a, 25300, true), pending(a, 25300, false), pending(a, 25301, true), pending(b, 25300, true)];
        fx.waiting_hit_timelines = fx.pending.iter().map(|p| WaitingHitTimeline { snapshot: p.snapshot.clone(), deadline: 120.0 }).collect();
        fx.replace_fallback_hits(a, 25300);
        let key = |p: &HitSnapshot| (p.src == a, p.source.action().unwrap(), p.fallback);
        let left: Vec<_> = fx.pending.iter().map(|p| key(&p.snapshot)).collect();
        assert_eq!(left, fx.waiting_hit_timelines.iter().map(|p| key(&p.snapshot)).collect::<Vec<_>>());
        assert_eq!(left, vec![(true, 25300, false), (true, 25301, true), (false, 25300, true)]);
    }

    #[test]
    fn a_timeline_loaded_late_keeps_the_impact_snapshot_and_only_queues_each_record_once() {
        let src = EntityRef::Npc(NpcId { index: 0, gen: 0 });
        let impact = GVec2::new(95.0, 110.0);
        let mut fx = FxState::default();
        let PendingHit { mut snapshot, mut rec, .. } = pending(src, 1, false);
        snapshot.event_at = 60.0;
        snapshot.pos = Some(impact);
        snapshot.cones = vec![28.0];
        snapshot.cones_open = false;
        rec.tl_len = 2.0;
        Arc::make_mut(&mut fx.index).actions.insert(1, index::ActionEntry { tmb_end: Some("loading.tmb".into()), ..Default::default() });
        fx.waiting_hit_timelines.push(WaitingHitTimeline { snapshot: snapshot.clone(), deadline: 180.0 });
        fx.waiting_hit_timelines.push(WaitingHitTimeline { snapshot, deadline: 125.0 });
        fx.poll_hit_timelines(120.0);
        assert_eq!(fx.waiting_hit_timelines.len(), 2);
        assert!(fx.pending.is_empty());

        fx.hits.insert(HitSource::Action(1), vec![rec]);
        fx.poll_hit_timelines(126.0);
        fx.poll_hit_timelines(127.0);
        assert!(fx.waiting_hit_timelines.is_empty());
        let [hit] = fx.pending.as_slice() else {
            panic!("only the waiting event inside its deadline should be scheduled");
        };
        assert_eq!(hit.due, 90.0);
        assert_eq!(hit.snapshot.pos, Some(impact));
        assert_eq!(hit.snapshot.cones, vec![28.0]);
        assert_eq!(hit.timing(126.0).age, 0.6);
        assert_eq!(hit.timing(126.0).stop, Some((1.5, false)));
    }

    /// A telegraph shape stays visible unless a game omen effect stands for it (the regression of 03/12: shapes without
    /// a game omen were hidden for good); it comes back when the omen is gone.
    #[test]
    fn a_telegraph_shape_is_hidden_only_while_an_omen_covers_it() {
        let mut app = App::new();
        app.init_resource::<FxCovered>().add_systems(Update, hide_covered);
        let covered = app.world_mut().spawn((TelegraphShape(1), Visibility::Inherited)).id();
        let bare = app.world_mut().spawn((TelegraphShape(2), Visibility::Inherited)).id();
        app.world_mut().resource_mut::<FxCovered>().telegraphs.insert(1);
        app.update();
        assert_eq!(*app.world().get::<Visibility>(covered).unwrap(), Visibility::Hidden);
        assert_eq!(*app.world().get::<Visibility>(bare).unwrap(), Visibility::Inherited);
        app.world_mut().resource_mut::<FxCovered>().telegraphs.clear();
        app.update();
        assert_eq!(*app.world().get::<Visibility>(covered).unwrap(), Visibility::Inherited);
        let line = app.world_mut().spawn((TetherShape(0), Visibility::Inherited)).id();
        let mut settings = crate::ui::settings::UiSettings::default();
        settings.telegraph_preset = crate::ui::settings::NATIVE_TELEGRAPHS_ONLY;
        app.insert_resource(settings);
        app.update();
        assert_eq!(*app.world().get::<Visibility>(bare).unwrap(), Visibility::Hidden);
        assert_eq!(*app.world().get::<Visibility>(line).unwrap(), Visibility::Inherited);
        app.world_mut().resource_mut::<crate::ui::settings::UiSettings>().telegraph_preset = 2;
        app.update();
        assert_eq!(*app.world().get::<Visibility>(bare).unwrap(), Visibility::Inherited);
    }

    /// The effects of a worn weapon are drawn with the model that carries it: an actor whose model is hidden (`--isolate` of another
    /// seat) has none, and the shown one keeps its own (the isolated view of H1 shows no weapon effect of MT).
    #[test]
    fn a_hidden_actor_carries_no_gear_effect_and_gets_it_back_with_its_model() {
        use crate::game::actors::pose::{ActorPose, BoneNames, GearFx};
        let pose = |drawn: bool| ActorPose {
            model_to_world: Mat4::IDENTITY,
            scale: 1.0,
            names: Arc::new(BoneNames::default()),
            bones: Vec::new(),
            attach: Arc::default(),
            gear: Arc::new(vec![GearFx { path: "chara/weapon/w0401/obj/body/b0096/vfx/eff/vw0001.avfx".into(), slot: "main_hand".into(), weapon: Some((401, false)) }]),
            held: Arc::default(),
            drawn,
            clips: (None, None),
        };
        let (mt, h1) = (EntityRef::Player(Slot::T1), EntityRef::Player(Slot::H1));
        let wanted = |mt_drawn: bool, h1_drawn: bool, density: f32| {
            let mut poses = ActorPoses::default();
            poses.0.insert(mt, pose(mt_drawn));
            poses.0.insert(h1, pose(h1_drawn));
            let (mut count, mut want) = (0u64, Vec::new());
            for who in [mt, h1] {
                gear_loops(&poses, who, 0.0, density, &mut count, &mut want);
            }
            want.iter().map(|w| w.0.clone()).collect::<Vec<_>>()
        };
        assert_eq!(wanted(true, true, 1.0), vec![Key::Gear(mt, 0), Key::Gear(h1, 0)]);
        assert_eq!(wanted(false, true, 1.0), vec![Key::Gear(h1, 0)], "MT is hidden: its weapon effect is not drawn on the isolated H1 view");
        assert_eq!(wanted(true, false, 1.0), vec![Key::Gear(mt, 0)]);
        assert!(wanted(false, false, 1.0).is_empty());
        assert_eq!(wanted(false, true, 0.5), wanted(true, true, 0.5).into_iter().filter(|k| *k == Key::Gear(h1, 0)).collect::<Vec<_>>(), "the thinning does not depend on who is hidden");
    }

    /// An effect rebuilt by a seek is advanced to its true age when its run is finite (so a run over before the instant is
    /// over, as it is in a play that went through it), and only to the steady state when it loops or is held.
    #[test]
    fn a_rebuilt_effect_is_advanced_to_its_true_age_unless_it_loops() {
        assert_eq!(advance_frames(40.0, false), (40.0 * FPS) as u32, "a finite run is advanced to its age, past the loops' cap");
        assert!(advance_frames(40.0, false) > MAX_FF_FRAMES);
        assert_eq!(advance_frames(40.0, true), MAX_FF_FRAMES);
        assert_eq!(advance_frames(2.0, true), (2.0 * FPS) as u32);
        assert_eq!(advance_frames(0.0, false), 0);
    }

    /// A level effect a timeline started is as old as the clock of that timeline says, wherever it is built (a seek builds it at
    /// any instant); one no timeline started began with the phase; a start free of a time stop counts on the sim's clock.
    #[test]
    fn a_level_effect_started_by_a_timeline_has_its_own_age() {
        use crate::game::arena::Since;
        let since = Some(Since { at: 140.5, free: false, restart: false });
        // the held clock (a time stop of 10 s before it: held = sim - 10) gives the age
        assert!((level_age(since, 150.0, 160.0, 160.0) - 9.5).abs() < 1e-9);
        assert_eq!(level_age(since, 140.0, 150.0, 150.0), 0.0, "not started yet at that instant: age 0");
        let free = Some(Since { at: 152.0, free: true, restart: false });
        assert!((level_age(free, 150.0, 160.0, 160.0) - 8.0).abs() < 1e-9);
        assert_eq!(level_age(None, 150.0, 160.0, 160.0), 160.0, "the phase's age");
    }

    /// Inside a time stop: the level, the tethers and what the players and the non-exempt actors carry are held; the exempt
    /// NPCs' effects, the hits of their actions and the level effects the stop's own timelines act on are not.
    #[test]
    fn a_time_stop_holds_the_level_the_tethers_and_the_players_effects() {
        let alex = NpcId { index: 1, gen: 0 };
        let adds = NpcId { index: 2, gen: 0 };
        let exempt = |e: EntityRef| e == EntityRef::Npc(alex);
        let free: HashSet<Key> = [Key::Level(2, 7)].into_iter().collect();
        let me = EntityRef::Player(Slot::R1);
        let held = |l: Live| held_by(&l, &free, &exempt);
        assert!(held(live("level", Key::Level(2, 3), Attach::World(Xform::IDENTITY))));
        assert!(!held(live("level", Key::Level(2, 7), Attach::World(Xform::IDENTITY))));
        assert!(held(live("tether", Key::Tether(me, me, 1), Attach::Actor(me, Xform::IDENTITY))));
        assert!(held(live("status", Key::StatusLoop(me, 5, 0), Attach::Actor(me, Xform::IDENTITY))));
        assert!(held(live("model", Key::Model(adds, 0), Attach::Actor(EntityRef::Npc(adds), Xform::IDENTITY))));
        assert!(!held(live("model", Key::Model(alex, 0), Attach::Actor(EntityRef::Npc(alex), Xform::IDENTITY))));
        assert!(!held(live("cast", Key::Cast(alex, 1, 0, 0), Attach::Actor(EntityRef::Npc(alex), Xform::IDENTITY))));
        assert!(!held(live("hit", Key::Once(9), Attach::Actor(me, Xform::IDENTITY))));
    }
}
