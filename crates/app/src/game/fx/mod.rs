//! The game's VFX in the fight: the pack's game index says which effect goes with which event or state of the
//! client's view; `xivsim-xvfx` plays them on SIM time; `xivsim-render` draws them in the game's frame order.
//! docs/tech/vfx-in-fight.md (French) is the user documentation; the rules below cite the Godot sim's player
//! (`Waju-Sims/waju-sim/scenes/tea/visuals/xiv_vfx/xiv_vfx_player.gd`, PLAYER:<line>) they transcribe.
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
pub mod index;
mod level;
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

/// Live effects beyond this are evicted, oldest one-shot first, with a warning (PLAYER:31 `MAX_LIVE_STRICT`: a
/// declared safety cap of the sim, not a game rule).
const MAX_LIVE: usize = 400;
/// A tick jump larger than this (60 Hz ticks) is a seek: the effects are rebuilt.
const SEEK_TICKS: f64 = 90.0;
/// Backward steps of the shown tick under this many ticks are the play clock settling, not a rewind.
const BACK_DRIFT_TICKS: f64 = 1.0;
/// Longest advance of a state effect rebuilt late (AVFX frames at 30 / s).
const MAX_FF_FRAMES: u32 = 300;
/// AVFX clock: 30 frames per second (xvfx `FPS`); TMB frames are 30 per second too (exporter `TmbFps`).
const FPS: f64 = 30.0;
/// PLAYER:765 `CAST_END_GRACE`: a cast whose action reported no effect plays its hits this long after its end.
const CAST_END_GRACE: f64 = 0.25;
/// PLAYER:504-508 (unit time/14090d530 s.11 A): a BattleNpc's omen is cleared 0.2 s before the cast ends.
const OMEN_EARLY_END: f64 = 0.2;
/// Lock-on reported twice (head marker + `VfxSpawned`) within this window is one lock-on (PLAYER:1278 H33).
const LOCKON_DUP_S: f64 = 0.5;
/// A pending hit whose effect file is still loading is dropped this long after its due time.
const LATE_DROP_S: f64 = 2.0;

/// Waymark labels (load.rs `WM_KEYS`) in the game's preset order: FieldMarker row = index + 1.
const WAYMARK_ORDER: [&str; 8] = ["A", "B", "C", "D", "1", "2", "3", "4"];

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
        scene.color_filter = false;
    }
}

/// Telegraph sequences an omen effect stands for this frame (the placeholder shape can be hidden for them; it stays
/// the fallback when no omen plays and the debug overlay).
#[derive(Resource, Default)]
pub struct FxCovered {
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
    mut shapes: Query<(&TelegraphShape, &mut Visibility), (Without<TetherShape>, Without<WaymarkShape>, Without<DeathWallShape>)>,
    mut lines: Query<(&TetherShape, &mut Visibility), (Without<TelegraphShape>, Without<WaymarkShape>, Without<DeathWallShape>)>,
    mut marks: Query<(&WaymarkShape, &mut Visibility), (Without<TelegraphShape>, Without<TetherShape>, Without<DeathWallShape>)>,
    mut walls: Query<&mut Visibility, (With<DeathWallShape>, Without<TelegraphShape>, Without<TetherShape>, Without<WaymarkShape>)>,
    mut always: Local<Option<bool>>,
) {
    let always = *always.get_or_insert_with(|| std::env::var("XIVSIM_TELEGRAPHS").is_ok_and(|v| v == "1"));
    let pick = |hide: bool| if !always && hide { Visibility::Hidden } else { Visibility::Inherited };
    for (t, mut vis) in shapes.iter_mut() {
        let want = pick(covered.telegraphs.contains(&t.0));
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
    /// phase, index in the phase's level effects
    Level(u8, usize),
    /// phase shown, index in the level effects of the phase its sky is borrowed from (`Decor::ArenaOnly`)
    Sky(u8, usize),
    /// phase, index in the phase's manual level instances (fx.toml `[[level_start]]`)
    LevelStart(u8, usize),
    /// npc, companion event object id, index in its effects (fx.toml `[companions]`)
    Companion(NpcId, u32, usize),
    /// index in the strat's waymark list
    Waymark(usize),
    Once(u64),
}

#[derive(Clone, Copy, Debug)]
enum Attach {
    /// fixed in the world (engine space)
    World(Xform),
    /// follows an actor: host = actor root x `local`
    Actor(EntityRef, Xform),
    /// at an actor's feet (follows its root) without being one of its effects: no bind points, actor scale 1 (an
    /// event object spawned with it has its own scale, ref/model_port/11_liquid_rage_dome.md "bTSc = 1 [I]")
    Feet(EntityRef),
    /// follows a weapon held by an actor (its model set, off hand): host = the weapon's origin on its bone, no bind points (the
    /// weapon has no `.eid`, so the effect sits at the weapon's own origin)
    Held(EntityRef, u32, bool),
}

struct Live {
    id: u64,
    key: Key,
    kind: &'static str,
    path: String,
    attach: Attach,
    target: Option<EntityRef>,
    /// (phase tick, release) when the host stops it: the end of its action timeline (PLAYER:1756 `_timeline_end`)
    stop_at: Option<(f64, bool)>,
    /// ends by itself (finite run, or an END / KILL clip): kept over a phase change (PLAYER:292 H63)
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
    /// a ring decal fan (DecalRing / Disc with RF < 1): a cone omen (PLAYER:537 `_omen_is_cone`)
    cone: bool,
    /// some item is bound to a Target binder or stretched by a Linear / Spline binder (PLAYER:705 `target_bound`)
    target_bound: bool,
    /// the effect has no binder and its emitters sit in world coordinates: it is not bound to its actor ([`hosted`])
    unbound: bool,
}

/// One C012 record of an action timeline (exporter VfxExport.cs:210-238).
#[derive(Clone, Debug)]
struct HitRec {
    path: String,
    /// on each target (the hit timeline, or bind origin 2) instead of the caster
    on_target: bool,
    /// seconds after the action event: the end timeline's C011 frame (PLAYER:895 `_hit_delay`, H52), else the record's
    delay: f64,
    /// C012 position (yalm, actor frame) and mean scale
    pos: [f32; 3],
    scale: f64,
    /// TMDH length of its timeline (s) and C012 visibility bit 0 (PLAYER:1091-1093, 1756)
    tl_len: f64,
    release_at_end: bool,
}

struct PendingHit {
    due: f64,
    rec: HitRec,
    aid: u32,
    src: EntityRef,
    targets: Vec<EntityRef>,
    pos: Option<GVec2>,
    /// roots at the event (a caster / target removed before the hit keeps its place, PLAYER:860-873)
    src_root: Option<Xform>,
    target_roots: Vec<(EntityRef, Xform)>,
    /// What the placement reads, taken at the EVENT (the snapshot of the action), not when the hit is due: the players
    /// inside the action's shape when the event named none, the main target of one area attack, and the bearings of
    /// the cones drawn at the caster's feet. A hit due later (its C011 / C012 frame) stays where the snapshot was.
    area_targets: Vec<EntityRef>,
    main_target: Option<EntityRef>,
    cones: Vec<f64>,
    /// Phase tick of the event. A cone drawn by the same script step as the event (`show_cone` then `effect`) is only in
    /// the view from the NEXT tick: `cones` is empty at the event, and is read again one tick later (`cones_open`,
    /// well before a hit delayed by 40 ticks plays and the 0.4 s cone is gone), or the effect would follow the
    /// caster's facing instead of the cone.
    event_at: f64,
    cones_open: bool,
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
    bytes: HashMap<String, Option<Arc<Vec<u8>>>>,
    hits: HashMap<u32, Vec<HitRec>>,
    models: HashMap<String, ActorModel>,
    live: Vec<Live>,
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
}

fn norm(p: &str) -> String {
    p.to_ascii_lowercase().replace('\\', "/")
}

/// Web build: the ids (by name through `ids.toml`, or as a number) written in the scripts, timeline and params of the
/// phase of the run, so the preload can skip the actions of the other phases (`None`: everything, i.e. native and
/// full pulls). Actions not listed are still loaded on first use.
fn web_scope(st: &Static) -> Option<std::collections::HashSet<i64>> {
    if !cfg!(target_arch = "wasm32") {
        return None;
    }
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
        let set = {
            let mut raw = |p: &str| self.raw_state(p);
            level::collect(&layers, &mut raw)?
        };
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

    /// Starts loading everything the index names (effects, action timelines, actor skeletons and EID tables).
    /// `scope` (web build): the ids the selected phase's scripts name; the actions of other phases are then left to
    /// the on-demand path (`eff` / `raw` on first use) instead of being downloaded up front.
    fn preload(&mut self, scope: Option<&std::collections::HashSet<i64>>) {
        let ix = self.index.clone();
        let wanted = |id: &u32| scope.is_none_or(|s| s.contains(&(*id as i64)));
        if scope.is_none() {
            for p in &ix.effects {
                self.eff(p);
            }
        } else {
            for (id, a) in &ix.actions {
                if wanted(id) {
                    for p in a.cast.iter().chain(a.hit.iter()).chain(a.omen.iter()) {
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
                .cloned()
                .chain(ix.npcs.values().flat_map(|n| n.effects.iter().map(|(p, _)| p.clone())))
                .collect();
            for p in &others {
                self.eff(p);
            }
        }
        for a in ix.actions.iter().filter(|(id, _)| wanted(id)).map(|(_, a)| a) {
            for t in [&a.tmb_start, &a.tmb_end, &a.tmb_hit].into_iter().flatten() {
                self.raw(t);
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

    /// Model (EID table, rest skeleton, scale) of an entity: an NPC by its OID (or the player body it wears), a player
    /// by its party role -> export folder -> race (packs/common/game/index.toml).
    fn model_of(&mut self, st: &Static, v: &WorldView, e: &EntityRef) -> ActorModel {
        let (key, eid, skel, scale) = match e {
            EntityRef::Npc(_) => {
                let Some((oid, body, _)) = actors::npc_of(v, e) else { return ActorModel::default() };
                if let Some(s) = body {
                    return self.model_of(st, v, &EntityRef::Player(s));
                }
                let Some(n) = self.index.npcs.get(&oid).cloned() else { return ActorModel { scale: 1.0, ..Default::default() } };
                (format!("npc:{oid}"), n.eid, n.skeleton, n.scale)
            }
            EntityRef::Player(s) => {
                let folder = st.pack.party_roles.get(s.key()).and_then(|r| r.player.clone()).unwrap_or_default();
                let Some(race) = self.index.player_race.get(&folder).cloned() else { return ActorModel { scale: 1.0, ..Default::default() } };
                let r = self.index.races.get(&race).cloned().unwrap_or_default();
                (format!("race:{race}"), r.eid, r.skeleton, 1.0)
            }
        };
        if let Some(m) = self.models.get(&key) {
            if m.records.is_some() || eid.is_none() {
                return m.clone();
            }
        }
        let recs = eid.as_ref().and_then(|p| self.raw(p)).and_then(|b| match actors::eid_records(&b) {
            Ok(r) => Some(Arc::new(r)),
            Err(err) => {
                self.warn_once(format!("eid {key}: {err}"));
                None
            }
        });
        let sk = skel.as_ref().and_then(|p| self.raw(p)).and_then(|b| match actors::RestSkeleton::parse(&b) {
            Ok(s) => Some(Arc::new(s)),
            Err(err) => {
                self.warn_once(format!("skeleton {key}: {err}"));
                None
            }
        });
        let m = ActorModel { records: recs, skeleton: sk, scale };
        if m.records.is_some() {
            self.models.insert(key, m.clone());
        }
        m
    }

    /// The hit records of an action from its end / hit timelines (`None` while a timeline is loading).
    fn action_hits(&mut self, aid: u32) -> Option<Vec<HitRec>> {
        if let Some(h) = self.hits.get(&aid) {
            return Some(h.clone());
        }
        let a = self.index.actions.get(&aid)?.clone();
        let mut out = Vec::new();
        let mut any_tmb = false;
        for (tl, on_hit) in [(&a.tmb_end, false), (&a.tmb_hit, true)] {
            let Some(path) = tl else { continue };
            let bytes = match self.bytes.get(&norm(path)) {
                Some(Some(b)) => b.clone(),
                Some(None) => continue,
                None => {
                    self.raw(path);
                    return None;
                }
            };
            let tmb = match TmbFile::parse(&bytes) {
                Ok(t) => t,
                Err(e) => {
                    self.warn_once(format!("tmb {path}: {e}"));
                    continue;
                }
            };
            any_tmb = true;
            // H52: the end timeline's hits start at its first C011 frame
            let c011 = tmb.items.iter().find(|i| i.magic == "C011").map(|i| f64::from(i.time) / FPS);
            for it in &tmb.items {
                let TmbData::Vfx(e) = &it.data else { continue };
                if e.path.is_empty() {
                    continue;
                }
                let model = a.caster_model.clone().unwrap_or_default();
                let p = norm(&e.path.replace("[SKL_ID]", &model));
                let own = f64::from(it.time) / FPS;
                let delay = if on_hit { own } else { c011.unwrap_or(own) };
                let sc = e.scale;
                let mean = f64::from(sc[0] + sc[1] + sc[2]) / 3.0;
                out.push(HitRec {
                    path: p,
                    on_target: on_hit || e.bind_origin1 == 2,
                    delay,
                    pos: e.position,
                    scale: if mean > 0.001 { mean } else { 1.0 },
                    tl_len: f64::from(tmb.length) / FPS,
                    release_at_end: e.visibility & 1 != 0,
                });
            }
        }
        if !any_tmb {
            // no timeline: the index's hit files on the caster at the event (declared fallback)
            for h in &a.hit {
                out.push(HitRec { path: norm(h), on_target: false, delay: 0.0, pos: [0.0; 3], scale: 1.0, tl_len: 0.0, release_at_end: false });
            }
        }
        for h in &out {
            self.eff(&h.path);
        }
        self.hits.insert(aid, out.clone());
        Some(out)
    }
}

/// Entities of the view with their effect frames, built once per frame.
struct Frames {
    map: HashMap<EntityRef, (ActorFrame, f64, f64)>,
    /// the held weapons' frames: (entity, weapon set, off hand) -> the weapon's origin in engine space, no bind points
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
}

fn build_frames(fx: &mut FxState, st: &Static, v: &WorldView, poses: &ActorPoses) -> Frames {
    let mut map = HashMap::new();
    let mut held = HashMap::new();
    let mut missing = Vec::new();
    let ents: Vec<EntityRef> = v.players.iter().map(|p| EntityRef::Player(p.slot)).chain(v.npcs.iter().map(|n| EntityRef::Npc(n.id))).collect();
    for e in ents {
        let Some(root) = actors::entity_root(v, &e) else { continue };
        let m = fx.model_of(st, v, &e);
        missing.clear();
        // bind points on the animated bones of this frame (docs/tech/animation.md section 4), rest pose without one
        let f = m.frame(root, actor_pose(poses, &e), &mut missing);
        if !missing.is_empty() {
            missing.sort();
            missing.dedup();
            fx.warn_once(format!("bind points of {e:?}: bones {missing:?} not in the skeleton, those records sit at the actor root"));
        }
        let radius = match &e {
            EntityRef::Player(_) => 0.5,
            EntityRef::Npc(_) => actors::npc_of(v, &e).map(|x| x.2).unwrap_or(0.5),
        };
        // the held weapons: the bone of this frame x the offset the race's attach table gives the weapon, seen like a bind point
        if let Some(pose) = actor_pose(poses, &e) {
            let s = m.scale as f32;
            let scaled = root.mul(&Xform::new(Basis::from_scale(Vec3::new(s, s, s)), Vec3::ZERO));
            for h in pose.held.iter() {
                if let Some(b) = m.bone_frame(&h.bone, Some(pose)) {
                    let host = scaled.mul(&actors::mirror_x(&b.mul(&actors::mat_xform(&h.local.to_cols_array()))));
                    held.insert((e, h.set, h.off_hand), ActorFrame { root: host, points: Vec::new() });
                }
            }
        }
        map.insert(e, (f, m.scale, radius));
    }
    Frames { map, held }
}

/// Ring decal fan (RF < 1) in the effect (PLAYER:537): a cone omen. Target / Linear / Spline items (PLAYER:705).
fn eff_info(def: &xivsim_xvfx::def::EffectDef, idx: usize) -> EffInfo {
    use xivsim_xivformats::avfx::chunk::ChunkList;
    let cone = def.particles.iter().any(|p| {
        matches!(p.kind, prvt::DECAL_RING | prvt::DISC)
            && p.src.raw.child("Data").and_then(|d| xivsim_xvfx::def::raw_f(d, "RF")).is_some_and(|rf| rf < 0.999)
    });
    let mut target_bound = false;
    for (ti, tl) in def.file.timelines.iter().enumerate() {
        for ii in 0..tl.items.len() {
            if let Some(b) = def.item_binder(ti, ii) {
                if b.is_target() || matches!(b.kind, 1 | 2 | 4) {
                    target_bound = true;
                }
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
    EffInfo { idx, cone, target_bound, unbound: world_placed }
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
    (decor, arena): (Option<Res<crate::game::arena::Decor>>, Option<Res<crate::game::arena::ArenaState>>),
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
    mut cams: Query<(Entity, &Transform, &mut Camera3d, Option<&GamePostCamera>), With<GameCamera>>,
    mut commands: Commands,
    mut quantum: Local<f64>,
) {
    let fx = &mut *fx;
    let scene: &mut VfxScene = &mut scene;
    fx.density = quality.as_deref().map_or(1.0, |q| q.vfx_density);
    // --- the game camera renders through the game post chain (encode -> vfx -> adapt -> tone map) -----------------
    let mut cam_xf = None;
    for (e, tf, mut c3, gp) in cams.iter_mut() {
        if gp.is_none() {
            c3.depth_texture_usages = GamePostCamera::depth_usages().into();
            commands.entity(e).insert((Hdr, Tonemapping::None, bevy::core_pipeline::tonemapping::DebandDither::Disabled, Msaa::Off, GamePostCamera));
        }
        cam_xf = Some(*tf);
    }
    let Some(st) = st else { return };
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
            fx.preload(web_scope(&st).as_ref());
        }
    }
    if fx.disabled {
        return;
    }
    // --- loaded files ---------------------------------------------------------------------------------------------------
    let arrived = fx.loader.as_mut().map(|l| if cfg!(target_arch = "wasm32") { l.drain_some(3) } else { l.drain() }).unwrap_or_default();
    for l in arrived {
        match l.result {
            Ok(Payload::Avfx(file, tex)) => {
                let idx = scene.world.add(&l.path, *file, tex);
                let info = eff_info(&scene.world.effects[idx].def, idx);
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
    for (t, why) in std::mem::take(&mut scene.world.texture_errors) {
        fx.warn_once(format!("texture {t}: {why}"));
    }
    let Some(v) = shown.view.clone() else { return };
    let cam = cam_xf.map(|t| frame::engine_camera(t.translation, *t.right(), *t.up(), *t.forward()));
    scene.world.rt.camera = cam;

    // --- sim clock, seeks, phase change ---------------------------------------------------------------------------------
    let tick = shown.tick;
    let mut dt_ticks = fx.last_tick.map(|l| tick - l).unwrap_or(0.0);
    let epoch = shown.seek_epoch;
    // the client's play clock settles back by a fraction of a tick while the host is held (load gate): not a seek
    // (a seek or a retry changes the epoch or goes back by far more than a tick)
    if (-BACK_DRIFT_TICKS..0.0).contains(&dt_ticks) {
        dt_ticks = 0.0;
    }
    let rebuild = fx.last_tick.is_some() && (epoch != fx.last_epoch || dt_ticks < 0.0 || dt_ticks > SEEK_TICKS);
    if rebuild {
        info!("XIVSIM_FX rebuild (seek / restart): tick {:?} -> {tick:.1}, epoch {} -> {epoch}; {} effects dropped", fx.last_tick, fx.last_epoch, fx.live.len());
        for l in fx.live.drain(..) {
            kill(scene, l.id);
        }
        fx.pending.clear();
        fx.done.clear();
        fx.casts.clear();
        fx.lock_seen.clear();
        // events of the abandoned branch (the client drops its unread ones too, 04 §4.2)
        if epoch != fx.last_epoch {
            fx.queue.clear();
        }
        dt_ticks = 0.0;
    }
    fx.last_tick = Some(tick);
    fx.last_epoch = epoch;
    if fx.last_phase.is_some_and(|p| p != v.phase) {
        // PLAYER:292 H63: finite one-shot hits finish their run; everything else of the old phase is cleared
        let (keep, drop): (Vec<Live>, Vec<Live>) = fx.live.drain(..).partition(|l| matches!(l.key, Key::Once(_)) && l.finite && l.kind == "hit");
        for l in drop {
            kill(scene, l.id);
        }
        fx.live = keep;
        fx.pending.clear();
        fx.done.clear();
        fx.casts.clear();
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
        // `XIVSIM_NOSKY=1`: no sky volume (the black background of before; A/B checks)
        let path = st.pack.manifest.pack.territory.and_then(|t| fx.index.territories.get(&t.to_string())).and_then(|t| t.sky.get(&wid).cloned()).filter(|_| std::env::var_os("XIVSIM_NOSKY").is_none());
        match path.map(|p| (p.clone(), fx.raw_state(&p))) {
            None => {
                scene.sky = None;
                fx.sky_for = Some(wid);
            }
            Some((_, level::Raw::Ready(bytes))) => {
                let hour = st.pack.manifest.pack.territory.and_then(|t| fx.index.territories.get(&t.to_string())).and_then(|t| t.sky_hour.get(&wid).copied());
                scene.sky = Some(frame::SkySource { id: wid, bytes, hour });
                fx.sky_for = Some(wid);
            }
            Some((p, level::Raw::Failed)) => {
                fx.warn_once(format!("sky volume {p} of weather {wid} is not in the pack: no sky"));
                scene.sky = None;
                fx.sky_for = Some(wid);
            }
            Some((_, level::Raw::Loading)) => {}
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

    let frames = build_frames(fx, &st, &v, &poses);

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
    for e in due_events.iter() {
        let et = e.phase_tick as f64;
        match &e.ev {
            SimEvent::ActionEffect { src, aid, targets, pos } => {
                fx.effect_seen.insert((*src, *aid), e.phase_tick);
                schedule_hits(fx, &v, &frames, et, *src, *aid, targets.clone(), *pos);
            }
            SimEvent::StatusAdded { tgt, sid, .. } => {
                if let Some(h) = fx.index.statuses.get(sid).and_then(|s| s.hit.clone()) {
                    // PLAYER:1338-1340: the apply effect plays its own run on the target
                    one_shot(fx, scene, &frames, "status", &h, Attach::Actor(*tgt, Xform::IDENTITY), None, 1.0, None);
                }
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

    // --- state effects ------------------------------------------------------------------------------------------------
    let mut want: Vec<(Key, &'static str, String, Attach, Option<EntityRef>, [f64; 3], bool, f64, Option<f64>)> = Vec::new();
    covered.telegraphs.clear();
    covered.tethers.clear();
    let ix = fx.index.clone();
    let rules = fx.rules.clone();
    // effects to start by a trigger record right after their spawn (fx.toml [[level_start]])
    // (trigger records to fire at the spawn, how many of the timelines' fired records they hold)
    let mut fire: HashMap<Key, (Vec<i64>, usize)> = HashMap::new();
    // the running level effects the timelines may fire records on: (state key, instance key)
    let mut level_vfx: Vec<(Key, crate::game::arena::VfxKey)> = Vec::new();
    covered.deathwall = false;
    let mut border_keys: Vec<Key> = Vec::new();
    // Age of the effects that live as long as an actor (model, companion): the view has no spawn time, so an actor
    // new in the view starts its effect at age 0, and on a rebuild (seek) every such effect is advanced to the cap
    // (MAX_FF_FRAMES, the loops' steady state) instead of replaying its build-up. Level effects and waymarks started
    // with the phase: their age is the phase time (capped the same way).
    let actor_age = if rebuild { f64::from(MAX_FF_FRAMES) / FPS } else { 0.0 };
    let phase_age = now_s.max(0.0);
    let mut casts_now: HashMap<(NpcId, u32, u64), f64> = HashMap::new();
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
                // PLAYER:487-493: the cast glow loops for the whole cast, on the caster
                for (k, p) in a.cast.iter().enumerate() {
                    want.push((Key::Cast(n.id, c.aid, c.start_tick, k), "cast", p.clone(), Attach::Actor(me, Xform::IDENTITY), c.target, [1.0; 3], true, age, None));
                }
                // PLAYER:503-512 + 646-732: the omen, sized by the action (omen.rs), until 0.2 s before the cast end
                if let Some(op) = &a.omen {
                    let end = c.start_tick as f64 + (c.cast_s - OMEN_EARLY_END).max(0.0) * 60.0;
                    if now < end {
                        if let (Some(info), Some(scale)) = (fx.eff(op), omen::host_scale(a, frames.radius(&me), 0.0, 0.0)) {
                            let here = n.pos;
                            // telegraphs of this cast: drawn since its start, of the omen's family (cone / not cone)
                            let mine: Vec<_> = v
                                .telegraphs
                                .iter()
                                .filter(|t| t.spawned_tick + 1 >= c.start_tick && (matches!(t.shape, Shape::Cone { .. }) == info.cone))
                                .filter(|t| !info.cone || t.origin.distance(here) < 1.0)
                                .collect();
                            if info.cone || !mine.is_empty() {
                                for t in mine {
                                    covered.telegraphs.insert(t.seq);
                                    let x = actors::root_frame(t.origin, 0.0, t.bearing);
                                    want.push((Key::Omen(n.id, c.aid, c.start_tick, t.seq), "omen", op.clone(), Attach::World(x), None, scale, false, age, Some(end)));
                                }
                            } else {
                                want.push((Key::Omen(n.id, c.aid, c.start_tick, u64::MAX), "omen", op.clone(), Attach::Actor(me, Xform::IDENTITY), None, scale, false, age, Some(end)));
                            }
                        }
                    }
                }
            }
        }
        // model / event-object effects (PLAYER:563-595): looped for as long as the visible actor exists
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
                    for (k, (p, s)) in ne.effects.iter().enumerate() {
                        let (age, stop) = match window {
                            Some(Some((start, end))) => ((now - start) / 60.0, Some(end)),
                            _ => (actor_age, None),
                        };
                        want.push((Key::Model(n.id, k), "model", p.clone(), Attach::Actor(me, Xform::IDENTITY), None, [*s; 3], true, age, stop));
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
            // event objects the game spawns with this NPC (fx.toml [companions], PLAYER:565-568): their SGB effects at
            // its feet, with the SGB instance scale (PLAYER:589 H32)
            let phase_id = st.defs.phases.get(v.phase as usize).map(|p| p.id.as_str()).unwrap_or("");
            for eobj in rules.companions_of(n.oid, phase_id) {
                match ix.npcs.get(eobj) {
                    Some(ce) if !ce.effects.is_empty() => {
                        for (k, (p, s)) in ce.effects.iter().enumerate() {
                            want.push((Key::Companion(n.id, *eobj, k), "companion", p.clone(), Attach::Feet(me), None, [*s; 3], true, actor_age, None));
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
    for (i, w) in st.waymarks.iter().enumerate() {
        let Some(row) = WAYMARK_ORDER.iter().position(|l| *l == w.label).map(|i| i as u32 + 1) else { continue };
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
    // the level's own effects of this phase (level.rs): looped for as long as the phase is shown
    if let (Some(tid), Some(pid)) = (st.pack.manifest.pack.territory, st.defs.phases.get(v.phase as usize).map(|p| p.id.clone())) {
        if let Some(set) = fx.level_set(&tid.to_string(), &pid) {
            // default (IsAutoPlay, not ObSetEnable 0) overridden by what the group timelines switched (C058/C059/C140)
            let sw = switch.as_deref();
            let fired_of = |k: &crate::game::arena::VfxKey| sw.and_then(|s| s.fired.get(k)).cloned().unwrap_or_default();
            // the video setting "level effects" off drops the layers' looped effects and the borrowed sky; the `[[level_start]]`
            // ones below (the arena border) are what a fight reads its edge from: they stay
            let level_fx_on = quality.as_deref().is_none_or(|q| q.level_fx);
            for (k, e) in set.live(sw).filter(|_| level_fx_on) {
                if !rules.level_in_phase(&e.path, &pid) {
                    continue;
                }
                // the arena border is driven by its `[[level_start]]` below (its avfx needs the trigger record, which a
                // plain looped play does not fire): an order's start / stop of its group does not add a second copy
                if rules.level_start(&e.path).is_some() {
                    continue;
                }
                let key = Key::Level(v.phase, k);
                // C059 with an argument N >= 2 fires record N - 1 of the effect (sgb-anim.md section 9)
                let list = fired_of(&e.key);
                if !list.is_empty() {
                    fire.insert(key.clone(), (list.clone(), list.len()));
                }
                level_vfx.push((key.clone(), e.key.clone()));
                want.push((key, "level", e.path.clone(), Attach::World(e.host), None, [1.0; 3], true, phase_age, None));
            }
            // the sky this phase borrows from another one under `Decor::ArenaOnly` (`[arena_only_sky]` of its decor.toml):
            // the effects of that phase's sky group, in the steady state the pack's order mask gives, none of its models
            let borrowed = match (decor.as_deref(), arena.as_deref()) {
                // (a sky taken from the phase itself is not borrowed: its group runs as the level's own, `hide_level_fx`
                // keeps it)
                (Some(crate::game::arena::Decor::ArenaOnly), Some(a)) if level_fx_on => a.borrowed_sky(&pid).filter(|(from, _, _)| *from != pid),
                _ => None,
            };
            if let Some((from, group, flag)) = borrowed {
                if let Some(bset) = fx.level_set(&tid.to_string(), &from) {
                    let file = bset.all.iter().find(|e| e.key.1.last() == Some(&group)).map(|e| e.group.clone());
                    if let Some(steady) = file.and_then(|f| fx.sky_steady(&f, flag)) {
                        for (k, e) in bset.all.iter().enumerate() {
                            let Some((true, records)) = (e.key.1.last() == Some(&group)).then(|| steady.get(&e.key.2)).flatten() else { continue };
                            let key = Key::Sky(v.phase, k);
                            if !records.is_empty() {
                                fire.insert(key.clone(), (records.clone(), records.len()));
                            }
                            want.push((key, "level", e.path.clone(), Attach::World(e.host), None, [1.0; 3], true, phase_age, None));
                        }
                    }
                }
            }
            // instances without IsAutoPlay that the pack says how to start (fx.toml [[level_start]]): spawned, then
            // their trigger record fired (xiv_vfx_decor.gd `_spawn_by_trigger(LINE_ON)`); not looped, they hold. The rule
            // is the state before any order: once a timeline of the group stopped the effect it is gone, and the records
            // the timelines fired since its start replace the rule's.
            for (k, (p, x, vk)) in set.manual.iter().enumerate() {
                if let Some(ls) = rules.level_start(p) {
                    if sw.and_then(|s| s.on.get(vk)) == Some(&false) {
                        continue;
                    }
                    let key = Key::LevelStart(v.phase, k);
                    let list = fired_of(vk);
                    let touched = sw.is_some_and(|s| s.on.contains_key(vk));
                    let n = list.len();
                    fire.insert(key.clone(), (if n > 0 { list } else if touched { Vec::new() } else { vec![ls.trigger] }, n));
                    level_vfx.push((key.clone(), vk.clone()));
                    if ls.hides_deathwall {
                        border_keys.push(key.clone());
                    }
                    want.push((key, "level", p.clone(), Attach::World(*x), None, [1.0; 3], false, phase_age, None));
                }
            }
        }
    }
    // PLAYER:1387-1407: the Channeling effect, a Linear binder from the source to the target
    for t in &v.tethers {
        match ix.tethers.get(&t.tether) {
            Some(p) => want.push((Key::Tether(t.src, t.tgt, t.tether), "tether", p.clone(), Attach::Actor(t.src, Xform::IDENTITY), Some(t.tgt), [1.0; 3], true, 0.0, None)),
            None => fx.warn_once(format!("no effect for tether id {} (index [tether])", t.tether)),
        }
    }
    // PLAYER:1245-1258, 1294: the lock-on of a head marker, its own run on the target
    for h in &v.headmarkers {
        let Some(icon) = h.icon else { continue };
        match ix.lockons.get(&icon) {
            Some(p) => {
                let tb = fx.eff(p).is_some_and(|i| i.target_bound);
                want.push((Key::Marker(h.tgt, icon), "lockon", p.clone(), Attach::Actor(h.tgt, Xform::IDENTITY), tb.then_some(h.tgt), [1.0; 3], false, 0.0, None));
            }
            None => fx.warn_once(format!("no effect for head marker icon {icon} (index [lockon])")),
        }
    }
    // cast end without an effect event: the action's hits at the end of the cast (PLAYER:773 `_cast_end_hit`)
    let ended: Vec<((NpcId, u32, u64), f64)> = fx.casts.iter().filter(|(k, _)| !casts_now.contains_key(k)).map(|(k, s)| (*k, *s)).collect();
    for ((id, aid, start), cast_s) in ended {
        let full = now >= start as f64 + cast_s * 60.0 - 1.0;
        let src = EntityRef::Npc(id);
        let had_effect = fx.effect_seen.get(&(src, aid)).is_some_and(|t| *t >= start);
        if full && !had_effect && cast_s > 0.0 && frames.get(&src).is_some() {
            schedule_hits(fx, &v, &frames, now + CAST_END_GRACE * 60.0, src, aid, Vec::new(), None);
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
            // statuses and lock-ons end with FireTrigger(1) when the effect has one (PLAYER:1376-1381, 1321-1325)
            if matches!(l.key, Key::StatusLoop(..) | Key::Marker(..)) {
                release(scene, l.id);
            } else {
                kill(scene, l.id);
            }
            continue;
        }
        i += 1;
    }
    let live_keys: HashSet<Key> = fx.live.iter().map(|l| l.key.clone()).collect();
    for (key, kind, path, attach, target, scale, looping, age, stop) in want {
        if live_keys.contains(&key) || fx.done.contains(&key) {
            continue;
        }
        let Some(info) = fx.eff(&path) else {
            if fx.failed(&path) {
                fx.warn_once(format!("{kind} effect {path} failed to load: not shown"));
            }
            continue;
        };
        let attach = hosted(info, attach);
        let Some(id) = spawn(fx, scene, &frames, info, attach, target, scale, looping, -1.0, (kind, &path)) else { continue };
        if let Some((records, sent)) = fire.get(&key) {
            for tr in records {
                let ok = scene.world.rt.effect_mut(id).is_some_and(|e| e.fire_trigger(*tr));
                if !ok {
                    fx.warn_once(format!("{path}: trigger record {tr} (fx.toml or a group timeline's C059) does not exist or names no timeline"));
                }
            }
            fx.level_sent.insert(key.clone(), *sent);
        }
        if age > 1.0 / FPS {
            let n = ((age * FPS) as u32).min(MAX_FF_FRAMES);
            for _ in 0..n {
                scene.world.rt.step_only(id, 1.0 / FPS);
            }
        }
        let finite = finite_of(scene, id);
        fx.live.push(Live { id, key, kind, path, attach, target, stop_at: stop.map(|s| (s, false)), finite });
    }
    // trigger records the group timelines fired on a level effect that is already running (a C059 with N >= 2)
    if let Some(sw) = switch.as_deref() {
        for (key, vk) in &level_vfx {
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
    // the level's border effect plays: the placeholder death wall is hidden (xiv_vfx_decor.gd `_set_walls`)
    covered.deathwall = fx.live.iter().any(|l| border_keys.contains(&l.key));
    // tethers whose Channeling effect plays: their placeholder line is hidden
    for (i, t) in v.tethers.iter().enumerate() {
        if fx.live.iter().any(|l| l.key == Key::Tether(t.src, t.tgt, t.tether)) {
            covered.tethers.insert(i);
        }
    }

    // --- due hits ---------------------------------------------------------------------------------------------------
    let mut pend = std::mem::take(&mut fx.pending);
    for h in pend.iter_mut().filter(|h| h.cones_open && now >= h.event_at + 1.0) {
        // the cones drawn by the event's own script step are in the view from the tick after it (see `event_at`)
        h.cones = cones_at(&v, h.src, h.event_at);
        h.cones_open = false;
    }
    pend.sort_by(|a, b| a.due.total_cmp(&b.due));
    let mut keep = Vec::new();
    for h in pend {
        if h.due > now {
            keep.push(h);
            continue;
        }
        match fx.eff(&h.rec.path) {
            Some(info) => play_hit(fx, scene, &v, &frames, &h, info, now),
            None => {
                if fx.failed(&h.rec.path) {
                    fx.warn_once(format!("hit effect {} of action {} failed to load: not shown", h.rec.path, h.aid));
                } else if now - h.due < LATE_DROP_S * 60.0 {
                    keep.push(h);
                }
            }
        }
    }
    fx.pending = keep;

    // --- time stop (R18): what the stop holds keeps its image, the exempt actors' effects go on ------------------------
    let stop = v.held().cloned();
    let free_level: HashSet<Key> = match switch.as_deref() {
        Some(sw) => level_vfx.iter().filter(|(_, vk)| sw.free.contains(vk)).map(|(k, _)| k.clone()).collect(),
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
        if let Attach::Feet(ent) = l.attach {
            match frames.get(&ent) {
                Some(f) => {
                    if let (Some(e), false) = (scene.world.rt.effect_mut(l.id), hold) {
                        e.params.host = f.root;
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
                        e.params.caster = Some(f.clone());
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
                        e.params.caster = Some(f.clone());
                        e.params.target = l.target.and_then(|t| frames.get(&t).cloned());
                    }
                }
                None => {
                    // the actor left the view: a hit is a world object of its timeline and finishes where it is
                    // (PLAYER:339-351 H37); anything else ends with its actor
                    if l.kind == "hit" {
                        if let Some(e) = scene.world.rt.effect_mut(l.id) {
                            l.attach = Attach::World(e.params.host);
                            e.params.caster = None;
                        }
                    } else if l.kind == "lockon" {
                        // PLAYER:1315-1325 (H24): a despawned actor releases its lock-ons, detached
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
        if let Some(t) = fx.live[i].target {
            if frames.get(&t).is_none() {
                if let Some(e) = scene.world.rt.effect_mut(fx.live[i].id) {
                    e.params.target = None;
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
            Attach::Actor(e, _) | Attach::Feet(e) | Attach::Held(e, ..) => !exempt(e),
            Attach::World(_) => false,
        },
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
            // PLAYER:1344-1346: looped for the status' duration, ended by its removal
            let age = (now - s.applied_tick as f64).max(0.0) / 60.0;
            want.push((Key::StatusLoop(who, s.sid, k), "status", p.clone(), Attach::Actor(who, Xform::IDENTITY), None, [1.0; 3], true, age, None));
        }
    }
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
        Attach::Feet(e) => frames.get(e).map(|f| (f.root, None, 1.0)),
        Attach::Actor(e, local) => frames.get(e).map(|f| (f.root.mul(local), Some(f.clone()), frames.scale(e))),
        Attach::Held(e, set, off) => frames.held(e, *set, *off).map(|f| (f.root, Some(f.clone()), frames.scale(e))),
    }
}

/// Starts an effect: the host data every actor-bound effect needs (PLAYER:1541 `_host_opts`: bind points, the actor's
/// draw scale for bTSc; the Height factor bVSc is 1, see vfx-in-fight.md OPEN items).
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
            Attach::World(x) => format!("world ({:.1}, {:.1}, {:.1})", x.origin.x, x.origin.y, x.origin.z),
            Attach::Actor(e, _) => format!("{e:?}"),
            Attach::Feet(e) => format!("feet of {e:?}"),
            Attach::Held(e, set, off) => format!("weapon w{set:04}{} of {e:?}", if *off { " (off hand)" } else { "" }),
        };
        info!("XIVSIM_FX_SPAWN t={:.2} {} {} ({}) on {at}{} scale {:?}", fx.now_s, what.0, stem(what.1), what.1, target.map(|t| format!(" -> {t:?}")).unwrap_or_default(), scale);
    }
    let params = SpawnParams {
        host,
        scale,
        actor_scale,
        height_factor: 1.0,
        looping,
        duration,
        caster,
        target: target.and_then(|t| frames.get(&t).cloned()),
        // FitGround particles land on the floor; the level collision is not read: the fight floor is the plane y = 0
        // (actors stand on it, shapes::to_world). OPEN: a level with floors at other heights needs its collision.
        ground_y: 0.0,
    };
    fx.stats.spawned += 1;
    let at = params.host.origin;
    let id = scene.world.spawn(info.idx, params);
    // the sounds of the effect's emitters (engine position, phase ticks), only with an audio pack
    if fx.snd.on() {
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
    let id = spawn(fx, scene, frames, info, attach, target, [scale; 3], false, -1.0, (kind, path))?;
    let finite = finite_of(scene, id);
    fx.serial += 1;
    let key = Key::Once(fx.serial);
    fx.live.push(Live { id, key, kind, path: path.to_string(), attach, target, stop_at, finite });
    Some(id)
}

/// The hits of an action event, each at its timeline time (PLAYER:784-886 `_on_effect`).
#[allow(clippy::too_many_arguments)]
fn schedule_hits(fx: &mut FxState, v: &WorldView, frames: &Frames, at: f64, src: EntityRef, aid: u32, targets: Vec<EntityRef>, pos: Option<GVec2>) {
    // the sounds of the action's end / hit timelines (C063): from the event, on the caster, a hit timeline on its first target
    if fx.snd.on() {
        if let Some(a) = fx.index.actions.get(&aid).cloned() {
            if let Some(p) = &a.tmb_end {
                fx.snd.timeline(p, "end", aid, at, Some(src));
            }
            if let Some(p) = &a.tmb_hit {
                fx.snd.timeline(p, "hit", aid, at, Some(targets.first().copied().unwrap_or(src)));
            }
        }
    }
    let Some(recs) = fx.action_hits(aid) else {
        fx.warn_once(format!("action {aid}: timelines still loading at its first event, hits skipped"));
        return;
    };
    if recs.is_empty() {
        if !fx.index.actions.contains_key(&aid) {
            fx.warn_once(format!("action {aid}: not in the game index (no effect)"));
        }
        return;
    }
    let a = fx.index.actions.get(&aid).cloned().unwrap_or_default();
    let src_root = frames.get(&src).map(|f| f.root);
    let area_targets = if targets.is_empty() { actors_in_shape(v, &a, src, pos) } else { targets.clone() };
    let main_target = aoe_main_target(v, &a, &area_targets, pos);
    let cones = cones_at(v, src, at);
    let mut target_roots: Vec<(EntityRef, Xform)> = Vec::new();
    for t in targets.iter().chain(area_targets.iter()) {
        if let Some(f) = frames.get(t) {
            if !target_roots.iter().any(|(e, _)| e == t) {
                target_roots.push((*t, f.root));
            }
        }
    }
    for rec in recs {
        fx.pending.push(PendingHit {
            due: (at + rec.delay * 60.0).max(at + 1.0),
            event_at: at,
            cones_open: cones.is_empty(),
            rec,
            aid,
            src,
            targets: targets.clone(),
            pos,
            src_root,
            target_roots: target_roots.clone(),
            area_targets: area_targets.clone(),
            main_target,
            cones: cones.clone(),
        });
    }
}

/// One timed hit (PLAYER:1068 `_play_hit`), placement rules in their order:
/// 1. on the caster (bind 0): a ground position with no target -> at that position (PLAYER:1155-1159);
///    an effect bound to its target -> once per target (or the main target of one area attack, H71), on the caster;
///    else on the caster, turned to its single target (cast type 1) or along the cones drawn at its feet (one per cone
///    when there are several, H59; H37 otherwise); a removed caster -> where it stood (PLAYER:1210-1214).
/// 2. on the targets (bind 1): each target (removed ones where they stood), none -> the ground position.
fn play_hit(fx: &mut FxState, scene: &mut VfxScene, v: &WorldView, frames: &Frames, h: &PendingHit, info: EffInfo, now: f64) {
    let a = fx.index.actions.get(&h.aid).cloned().unwrap_or_default();
    let off = Xform::new(Basis::IDENTITY, Vec3::from_arr(h.rec.pos));
    // PLAYER:1088-1093 + 1803-1809: an effect that never ends by itself stops with its timeline
    let tl_end = (h.rec.tl_len > 0.0).then(|| (now + (h.rec.tl_len - h.rec.delay).max(0.0) * 60.0, h.rec.release_at_end));
    // targets, main target and cones are those of the event (PendingHit doc)
    let targets = if h.targets.is_empty() && (h.rec.on_target || info.target_bound) { h.area_targets.clone() } else { h.targets.clone() };
    let cones = &h.cones;
    let mut placed: Vec<(Attach, Option<EntityRef>)> = Vec::new();
    if !h.rec.on_target {
        // R24: an event that names a ground position away from its caster (Tetrashatter of each Judgment Crystal puddle: caster
        // Alexander, the 4 roles as targets, `pos` = the puddle) plays at that position, not on the caster.
        let away = h.pos.is_some_and(|p| {
            let at = actors::root_frame(p, 0.0, 0.0).origin;
            frames.get(&h.src).is_some_and(|f| {
                let (dx, dz) = (f64::from(at.x - f.root.origin.x), f64::from(at.z - f.root.origin.z));
                dx.hypot(dz) > 1.0
            })
        });
        if (h.targets.is_empty() || (away && !info.target_bound)) && h.pos.is_some() && a.cast_type != 1 {
            let p = h.pos.unwrap();
            placed.push((Attach::World(actors::root_frame(p, 0.0, 0.0).mul(&off)), None));
        } else if frames.get(&h.src).is_some() {
            if info.target_bound && !targets.is_empty() {
                let main = if h.targets.is_empty() { h.main_target } else { aoe_main_target(v, &a, &targets, h.pos) };
                for t in targets.iter().filter(|t| main.is_none_or(|m| m == **t)) {
                    placed.push((Attach::Actor(h.src, off), Some(*t)));
                }
            } else {
                // directions are taken against the caster's facing AT THE EVENT, then the effect follows the caster
                // (Caster binder): a caster that turns after the snapshot turns the effect with it, as in the game
                // R24: the caster's facing of THIS frame, not of the event's: a script that turns its NPC and fires the action in
                // the same tick (CC's Alpha cones of Inception) reaches the view one tick later, so the snapshot of the event
                // still held the old facing, and the effect, which then follows the caster's new facing, turned twice.
                let src_root = frames.get(&h.src).map(|f| f.root).or(h.src_root).unwrap();
                if a.cast_type == 1 && !targets.is_empty() && targets[0] != h.src {
                    let at = h.target_roots.iter().find(|(e, _)| *e == targets[0]).map(|(_, r)| r.origin).or_else(|| frames.get(&targets[0]).map(|t| t.root.origin));
                    let yaw = at.map(|p| yaw_to(&src_root, p)).unwrap_or(0.0);
                    placed.push((Attach::Actor(h.src, rot_y(yaw).mul(&off)), None));
                } else if cones.len() >= 2 && matches!(a.cast_type, 3 | 13) {
                    for b in cones.iter() {
                        placed.push((Attach::Actor(h.src, rot_y(rel_yaw(&src_root, *b)).mul(&off)), None));
                    }
                } else if let Some(b) = cones.first() {
                    placed.push((Attach::Actor(h.src, rot_y(rel_yaw(&src_root, *b)).mul(&off)), None));
                } else {
                    placed.push((Attach::Actor(h.src, off), None));
                }
            }
        } else if let Some(r) = h.src_root {
            placed.push((Attach::World(r.mul(&off)), None));
        }
    } else {
        for t in &targets {
            if frames.get(t).is_some() {
                placed.push((Attach::Actor(*t, off), None));
            } else if let Some((_, r)) = h.target_roots.iter().find(|(e, _)| e == t) {
                placed.push((Attach::World(r.mul(&off)), None));
            }
        }
        if placed.is_empty() {
            if let Some(p) = h.pos {
                placed.push((Attach::World(actors::root_frame(p, 0.0, 0.0).mul(&off)), None));
            }
        }
    }
    for (attach, target) in placed {
        let what = format!("hit of action {}", h.aid);
        let Some(id) = spawn(fx, scene, frames, info, attach, target, [h.rec.scale; 3], false, -1.0, (&what, &h.rec.path)) else { continue };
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

/// Bearings of the newest cone telegraphs drawn at an actor's feet (< 1 y) within the last second (PLAYER:1045
/// `_mech_cones_of`: one generation = drawn within 0.3 s of the newest).
fn cones_at(v: &WorldView, who: EntityRef, now: f64) -> Vec<f64> {
    let Some(at) = (match who {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == s).map(|p| p.pos),
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == id).map(|n| n.pos),
    }) else {
        return Vec::new();
    };
    let cones: Vec<_> = v.telegraphs.iter().filter(|t| matches!(t.shape, Shape::Cone { .. }) && t.origin.distance(at) < 1.0 && now - (t.spawned_tick as f64) <= 60.0).collect();
    let newest = cones.iter().map(|t| t.spawned_tick).max().unwrap_or(0);
    cones.iter().filter(|t| t.spawned_tick + 18 >= newest).map(|t| t.bearing).collect()
}

/// PLAYER:947 `_aoe_main_target` (H71): ONE area attack (cast type 2, radius below 20, every target inside it, one on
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

/// PLAYER:993 `_actors_in_shape`: the players inside the action's range around the effect position (ground circles,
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
    use xivsim_sim_core::Slot;

    fn live(kind: &'static str, key: Key, attach: Attach) -> Live {
        Live { id: 1, key, kind, path: String::new(), attach, target: None, stop_at: None, finite: false }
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
