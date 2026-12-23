//! The room's moving parts and what the game shows or hides of it (docs/tech/decor-re/sgb-anim.md sections 6 to 8,
//! docs/tech/decor.md section 4.4).
//!
//! Applied at load (proven by the game's code, sgb-anim.md section 8; nothing else is played):
//! - objects listed with `enable 0` in an `ObSetEnable` table start hidden (BG and shared-group nodes here; the VFX
//!   ones are left out of the level effects by `fx/level.rs`);
//! - the initial controller state of every shared-group instance: `initial_rotation_state` 1 puts the group's rotation
//!   controller in "turns" (state 4), 2 in "stopped" (state 5); the controller is the `.sgb` rotation record (BG instance,
//!   axis, period in frames, ramp in frames: [`xivsim_xivformats::sgb::Rotation`]). It is a state of the CONTROLLER, not an
//!   index of a timeline. The door, transform and colour initial states pick other controllers that are not drawn.
//! Objects never named are visible.
//!
//! Played when a timeline runs (`ArenaState::set_state`, or `XIVSIM_BG_TMB_AUTOPLAY=1` at load): `C013` + `TMFC` transform
//! curves and `C018` fixed poses (the object's transform in its group, part by part; a part no timeline drives keeps the
//! instance's placement), `C019` (show / hide the actor's object, no fade), `C104` (fade: shown / hidden at its first frame),
//! `C058` / `C059` / `C140` (start / stop a VFX of the group: written to [`LevelSwitch`]), `C138` (controller states),
//! `C082` (start a timeline of a nested group, by the id of its record: how a P4 clock hides its dial until the enrage,
//! starts and stops its hands and shows its ring; docs/tech/decor-re/p4-clocks.md).
//! `C056` / `C057` (sound) are ignored. The creator starts the timelines marked for automatic playback in the SGB.
//! The arena uses its combat orders and initial poses. `XIVSIM_BG_TMB_AUTOPLAY=1` enables the old diagnostic behavior.
//!
//! The instance tree of a phase is rebuilt here in the order `xivsim_render::bg::cpu` builds it (same stack walk) to know
//! which node places which `.sgb`; a mismatch with the render tree (count, parent, instance id) turns the animation off.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use xivsim_render::bg::cpu::{CpuArena, GameFiles, MAX_SGB_DEPTH};
use xivsim_render::bg::{BgNode, BgPlace};
use xivsim_sim_core::TimeStop;
use xivsim_xivformats::layer::{InstanceKind, Layer};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::sgb::{disabled_instances, Clip, CtrlState, Rotation, SgbFile, Slide, TimelinePlayback, TlItem};

use super::decor::Decor;
use super::ArenaState;

/// TMB frames per second [I]: the unit of `TMDH` and of the key times (30 in every FFXIV timeline reader); the rotation
/// controller counts its period in the same frames (`angle += 2 pi / period * dt * 30`, sgb-anim.md section 8).
pub const FRAMES_PER_SECOND: f64 = 30.0;

/// Which VFX instance of the level: the layer name, the instance ids of the nested shared groups from the layer down to
/// the one that holds it (empty = placed by the layer itself), the VFX instance id.
pub type VfxKey = (String, Vec<u32>, u32);

/// Effects addressed by the layout's ordinary C058 start command.
pub(in crate::game) fn preview_vfx_targets(clips: &[Clip]) -> BTreeSet<u32> {
    clips.iter().flat_map(|clip| &clip.actors).filter_map(|actor| {
        actor.target.filter(|_| actor.items.iter().any(|item| matches!(item.item, TlItem::VfxStart { arg: 0, flag: 0 })))
    }).collect()
}

/// Start / stop of level effects by group timelines (`C058` / `C059` / `C140`): written here, to be read by the effect sync
/// (`fx/level.rs`, `LevelSet::live`). A VFX without an entry follows its default (`IsAutoPlay` and not
/// `ObSetEnable` 0); an entry overrides it.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct LevelSwitch {
    pub on: BTreeMap<VfxKey, bool>,
    /// Arena-only culling is independent of timeline orders. A border can
    /// extend beyond the floor even when the rest of the room is hidden.
    pub off_platform: BTreeSet<VfxKey>,
    /// Trigger records the timelines fired on each effect since it was last started, in order (`C059` with argument N >= 2
    /// fires record N - 1, see `sgb-anim.md` section 9). Emptied by a stop.
    pub fired: BTreeMap<VfxKey, Vec<i64>>,
    /// When each effect of `on` was started by a timeline: seconds of the clock its timeline runs on (the held clock, the sim's
    /// when `free`), whether that clock is the sim's, and whether it restarts an effect that was stopped before (or is not on
    /// by default: the caller knows). The age of the effect at any instant, so one rebuilt by a seek is where it would be.
    pub since: BTreeMap<VfxKey, Since>,
    /// The same instants for the records of `fired` (same order, same length).
    pub fired_at: BTreeMap<VfxKey, Vec<f64>>,
    /// Effects a time stop does not hold: the ones the stop's own timelines are acting on (see `AnimRun::free_vfx`). The
    /// effect sync holds every other level effect still inside a window.
    pub free: BTreeSet<VfxKey>,
}

impl LevelSwitch {
    pub fn enabled(&self, key: &VfxKey, default_on: bool, border: bool) -> bool {
        self.on.get(key).copied().unwrap_or(default_on) && (border || !self.off_platform.contains(key))
    }
}

/// The start of a level effect by a timeline ([`LevelSwitch::since`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Since {
    /// seconds of the phase, on the clock of the timeline that started it
    pub at: f64,
    /// that clock is the sim's (a time stop does not hold it)
    pub free: bool,
    /// the start follows a stop of the same effect: it starts again, whatever its default
    pub restart: bool,
}

/// On a model node a timeline hid (`C019`): `decor::apply` keeps it hidden whatever the decor mode says.
#[derive(Component)]
pub struct NodeHidden;

/// A shared group placed in the tree.
#[derive(Clone)]
pub struct SgInfo {
    pub clips: Arc<Vec<Clip>>,
    /// per bit of an order's mask, the clip it runs (`SgbFile::slots`, the file's own table; the identity over the clips when
    /// the file has none)
    pub slots: [Option<usize>; 16],
    /// the clip marked in the slot table (`SgbFile::default_timeline`, the "off" state), posed at load before any order
    pub default_clip: Option<usize>,
    /// The SGB's authored playback flags in the creator.
    preview_playback: Option<Arc<Vec<TimelinePlayback>>>,
    /// rotation controller records of the `.sgb`
    pub rotations: Arc<Vec<Rotation>>,
    /// transform (translation) controller records of the `.sgb` (type 5)
    pub slides: Arc<Vec<Slide>>,
    /// `initial_transform_state`: 0 starts the transform controllers at load (state 0xc), else they wait (0xd)
    pub transform_state: i32,
    /// instance ids of the VFX instances of the group (targets of `C058`...)
    pub vfx_ids: Arc<BTreeSet<u32>>,
    /// root layer name and the ids of the groups from it down to this one (this one included): the [`VfxKey`] prefix
    pub layer: Arc<str>,
    pub path: Vec<u32>,
    pub rot_state: i32,
    pub auto_play: bool,
    pub looping: bool,
}

#[derive(Clone)]
pub struct AnimNode {
    pub parent: Option<usize>,
    pub instance_id: u32,
    /// not listed with enable 0 in the `ObSetEnable` of its layer
    pub enabled: bool,
    pub sg: Option<SgInfo>,
}

/// Per node of the render tree (same indices), what it places.
#[derive(Clone, Default)]
pub struct AnimPlan {
    /// the render tree's nodes (same indices), then the groups of the territory's common layers (`vfx.lgb:VFX_002`: the
    /// arena border), which hold no model: they have no entity, only timelines that start / stop level effects
    pub nodes: Vec<AnimNode>,
    /// how many of `nodes` are in the render tree
    pub render: usize,
    /// the extent of every level effect of the phase (levelfx.rs)
    pub level_fx: Arc<Vec<super::levelfx::LevelReach>>,
    /// (group node, instance id) -> the first child node with that instance id, built on the first lookup ([`AnimRun::child_of`])
    children: std::sync::OnceLock<std::collections::HashMap<(usize, u32), usize>>,
}

/// The timeline `XIVSIM_BG_TMB_AUTOPLAY=1` plays: `initial_rotation_state` read as a 1-based index into the group's
/// timelines (0 = none). [I], from the names only (`cgea1_loop`, `h1_low`, `p4_sky_on`, `gear0_show`...): the game's code
/// reads `initial_rotation_state` as a controller state, so this is a guess kept for comparison (sgb-anim.md section 8).
pub fn autoplay_clip(sg: &SgInfo) -> Option<usize> {
    let i = usize::try_from(sg.rot_state.checked_sub(1)?).ok()?;
    (i < sg.clips.len()).then_some(i)
}

/// The level effects of a group in the steady state an order's mask leaves them in: every timeline the mask runs played to
/// its end (items by time, ties in slot order), with the same reading of the items as [`AnimRun`] (`C058` starts, `C059(1)` /
/// `C140` stop, `C059(N >= 2)` fires record N - 1 on a started effect). Per VFX instance id: running or not, and the records
/// fired since its start. An effect no item touches is absent (it keeps its default). No time stop, no transition.
pub fn steady_vfx(clips: &[Clip], slots: &[Option<usize>; 16], flag: u16) -> BTreeMap<u32, (bool, Vec<i64>)> {
    let mut events: Vec<(i16, usize, u32, &TlItem)> = Vec::new();
    for k in (0..16).filter(|k| flag >> k & 1 == 1) {
        let Some(c) = slots[k].and_then(|c| clips.get(c)) else { continue };
        for a in &c.actors {
            let Some(id) = a.target else { continue };
            events.extend(a.items.iter().map(|t| (t.time, k, id, &t.item)));
        }
    }
    events.sort_by_key(|e| (e.0, e.1));
    let mut out: BTreeMap<u32, (bool, Vec<i64>)> = BTreeMap::new();
    for (_, _, id, item) in events {
        match item {
            TlItem::VfxStart { .. } => {
                out.insert(id, (true, Vec::new()));
            }
            TlItem::VfxStop { arg: 0 } => {}
            TlItem::VfxStop { arg: 1 } | TlItem::VfxCut => {
                out.insert(id, (false, Vec::new()));
            }
            TlItem::VfxStop { arg } => {
                let e = out.entry(id).or_default();
                e.0 = true;
                e.1.push(i64::from(*arg) - 1);
            }
            TlItem::Show { visible, .. } => {
                if *visible {
                    out.remove(&id);
                } else {
                    out.insert(id, (false, Vec::new()));
                }
            }
            // the timelines of nested groups (`C082`) are not followed here: this is the state of the group's own effects
            TlItem::Controllers(_) | TlItem::Play { .. } | TlItem::Stop { .. } | TlItem::Fade { .. } => {}
        }
    }
    out
}

struct Loaded {
    clips: Arc<Vec<Clip>>,
    slots: [Option<usize>; 16],
    default_clip: Option<usize>,
    preview_playback: Option<Arc<Vec<TimelinePlayback>>>,
    rotations: Arc<Vec<Rotation>>,
    slides: Arc<Vec<Slide>>,
    vfx_ids: Arc<BTreeSet<u32>>,
    layers: Vec<Layer>,
}

/// Rebuilds the node list the way `cpu::Walker::walk` does and reads each placed `.sgb`'s clips and controllers. Empty plan
/// when the result does not match `cpu.nodes`. `hide` = the lower-case model paths of the phase's `hide_models`: the walker of
/// `cpu` leaves those instances out of the tree, so they are no node here either.
pub async fn build(files: &dyn GameFiles, layers: &[(String, String)], common: &[(String, String)], hide: &[String], cpu: &CpuArena) -> AnimPlan {
    let (nodes, render) = build_nodes(files, layers, common, hide, true).await;
    let same = render == cpu.nodes.len() && nodes.iter().zip(&cpu.nodes).all(|(a, b)| a.parent == b.parent && a.instance_id == b.instance_id && a.sg.is_none() == b.model.is_some());
    // where each level effect draws (`Decor::ArenaOnly` drops the ones beyond the platform)
    let all: Vec<(String, String)> = layers.iter().chain(common.iter().filter(|c| !layers.contains(c))).cloned().collect();
    let level_fx = Arc::new(super::levelfx::collect(files, &all).await);
    if same {
        AnimPlan { nodes, render, level_fx, ..AnimPlan::default() }
    } else {
        AnimPlan { level_fx, ..AnimPlan::default() }
    }
}

/// Layout timelines and controllers for the creator. Terrain plates follow the other layout objects.
pub(in crate::game) async fn build_preview(files: &dyn GameFiles, layers: &[(String, String)], cpu: &CpuArena, plate_count: usize) -> Option<Arc<AnimPlan>> {
    let (mut nodes, render) = build_nodes(files, layers, &[], &[], false).await;
    let plate_start = cpu.nodes.len().checked_sub(plate_count)?;
    if render != plate_start || !nodes.iter().zip(&cpu.nodes).all(|(a, b)| a.parent == b.parent && a.instance_id == b.instance_id) {
        warn!("XIVSIM_CREATOR {}: the object controllers could not be matched with the layout tree", cpu.label);
        return None;
    }
    if !nodes.iter().any(|a| a.sg.as_ref().is_some_and(|s| {
        (s.rot_state == 1 && !s.rotations.is_empty())
            || (s.transform_state == 0 && !s.slides.is_empty())
            || s.preview_playback.as_ref().is_some_and(|flags| flags.iter().any(|f| f.auto_play))
    })) {
        return None;
    }
    nodes.extend(cpu.nodes[plate_start..].iter().map(|n| AnimNode { parent: n.parent, instance_id: n.instance_id, enabled: true, sg: None }));
    Some(Arc::new(AnimPlan { render: nodes.len(), nodes, ..AnimPlan::default() }))
}

async fn build_nodes(files: &dyn GameFiles, layers: &[(String, String)], common: &[(String, String)], hide: &[String], combat: bool) -> (Vec<AnimNode>, usize) {
    let mut lgbs: BTreeMap<String, Option<LgbFile>> = BTreeMap::new();
    let mut sgbs: BTreeMap<String, Option<Loaded>> = BTreeMap::new();
    let mut nodes: Vec<AnimNode> = Vec::new();
    let mut render = None;
    let tail: Vec<&(String, String)> = common.iter().filter(|c| !layers.contains(c)).collect();
    for (i, (lgb_path, layer_name)) in layers.iter().chain(tail).enumerate() {
        if i == layers.len() {
            render = Some(nodes.len());
        }
        if !lgbs.contains_key(lgb_path) {
            let f = files.read(lgb_path).await.ok().and_then(|b| LgbFile::parse(&b).ok());
            lgbs.insert(lgb_path.clone(), f);
        }
        let Some(Some(lgb)) = lgbs.get(lgb_path) else { continue };
        let Some(root) = lgb.layer(layer_name) else { continue };
        let root_name: Arc<str> = Arc::from(root.name.as_str());
        let mut stack: Vec<(Layer, Option<usize>, usize, Vec<u32>)> = vec![(root.clone(), None, 0, Vec::new())];
        while let Some((layer, parent, depth, path)) = stack.pop() {
            let off = disabled_instances(&layer);
            for o in &layer.instances {
                let enabled = !off.contains(&o.instance_id);
                match &o.kind {
                    InstanceKind::Bg(b) if !b.asset_path.is_empty() && hide.contains(&b.asset_path.to_ascii_lowercase()) => {}
                    InstanceKind::Bg(b) if !b.asset_path.is_empty() => nodes.push(AnimNode { parent, instance_id: o.instance_id, enabled, sg: None }),
                    InstanceKind::SharedGroup(g) if !g.asset_path.is_empty() && depth < MAX_SGB_DEPTH => {
                        let id = nodes.len();
                        let sg_path = g.asset_path.to_ascii_lowercase();
                        if !sgbs.contains_key(&sg_path) {
                            let s = files.read(&sg_path).await.ok().and_then(|b| SgbFile::parse(&b).ok()).map(|s| {
                                let layers: Vec<Layer> = s.layers().cloned().collect();
                                let clips = s.clips();
                                let (vfx_ids, slots, default_clip, preview_playback) = if combat {
                                    let vfx_ids = layers.iter().flat_map(|l| l.instances.iter()).filter(|i| matches!(&i.kind, InstanceKind::Vfx(v) if !v.asset_path.is_empty())).map(|i| i.instance_id).collect();
                                    let slots = s.slots().unwrap_or_else(|| std::array::from_fn(|k| (k < clips.len()).then_some(k)));
                                    (vfx_ids, slots, s.default_timeline(), None)
                                } else {
                                    let flags = s.timeline_playback().filter(|f| f.len() == clips.len()).unwrap_or_default();
                                    (preview_vfx_targets(&clips), [None; 16], None, Some(Arc::new(flags)))
                                };
                                let mut rotations = s.rotations();
                                if !combat {
                                    rotations.retain(|r| r.axis < 3 && r.period.is_finite() && r.period != 0.0 && r.ramp.is_finite());
                                }
                                Loaded { clips: Arc::new(clips), slots, default_clip, preview_playback, rotations: Arc::new(rotations), slides: Arc::new(s.slides()), vfx_ids: Arc::new(vfx_ids), layers }
                            });
                            sgbs.insert(sg_path.clone(), s);
                        }
                        let loaded = sgbs.get(&sg_path).and_then(|s| s.as_ref());
                        let mut child_path = path.clone();
                        child_path.push(o.instance_id);
                        nodes.push(AnimNode {
                            parent,
                            instance_id: o.instance_id,
                            enabled,
                            sg: loaded.map(|l| SgInfo {
                                clips: l.clips.clone(),
                                slots: l.slots,
                                default_clip: l.default_clip,
                                preview_playback: l.preview_playback.clone(),
                                rotations: l.rotations.clone(),
                                slides: l.slides.clone(),
                                transform_state: g.initial_transform_state,
                                vfx_ids: l.vfx_ids.clone(),
                                layer: root_name.clone(),
                                path: child_path.clone(),
                                rot_state: g.initial_rotation_state,
                                auto_play: g.random_timeline_auto_play != 0,
                                looping: g.random_timeline_loop_playback != 0,
                            }),
                        });
                        if let Some(l) = loaded {
                            for ly in &l.layers {
                                stack.push((ly.clone(), Some(id), depth + 1, child_path.clone()));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let render = render.unwrap_or(nodes.len());
    (nodes, render)
}

/// One timeline playing on a group node.
#[derive(Clone, Debug)]
struct Play {
    node: usize,
    clip: Option<usize>,
    /// seconds (virtual clock) at which the clip started
    t0: f64,
    /// timeline frames (counted from `t0`, cycles of a loop added) whose items have fired; -1 = none yet
    done: f64,
    /// plays once and stays on its last frame, whatever the group's loop flag (an immediate pose)
    once: bool,
    /// the order slot (bit of the mask) this timeline was launched by; `None` = the load-time / by-name play of the node
    slot: Option<usize>,
    /// stopped by an order: the virtual time it stopped at (it no longer advances, its effects are kept; what the client's
    /// stop `140705fa0` undoes is not documented)
    frozen: Option<f64>,
    /// started by an order that came inside a time stop (`xivsim_sim_core::TimeStop`): the game's own reaction to the stop,
    /// it plays on the sim clock while the rest of the decor holds (`t0` and `frozen` are then sim time, not [`Clocks::held`])
    free: bool,
    /// started by a `C082` item of a timeline of the group that places this one (`t0` = that timeline's start plus the
    /// item's time, on its clock: a late start resumes it where it is)
    sub: bool,
}

/// The two clocks of the decor, seconds of the shown phase: the sim's, and the one a time stop holds still (what the
/// level's controllers and timelines run on). They are equal outside the windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clocks {
    pub sim: f64,
    pub held: f64,
}

impl Clocks {
    /// The clock a timeline runs on.
    fn of(self, free: bool) -> f64 {
        if free {
            self.sim
        } else {
            self.held
        }
    }
}

/// The creator uses the clip's own loop flag. Ordered combat clips keep the existing spin test and placed group flag.
fn repeats(sg: &SgInfo, clip: &Clip) -> bool {
    match &sg.preview_playback {
        Some(flags) => flags.get(clip.index).is_some_and(|f| f.looping),
        None => sg.looping && clip.is_cycle(),
    }
}

/// A rotation controller (sgb-anim.md section 8, `1407588e0`): the child `target` of the group turns about the record's axis.
#[derive(Clone, Debug)]
struct Spin {
    group: usize,
    target: usize,
    rec: Rotation,
    /// state 4 (turns) or 5 (stopped)
    running: bool,
    /// 0..1, the share of full speed (rises while running, falls otherwise, over `rec.ramp` frames)
    ramp: f32,
    /// radians
    angle: f32,
}

impl Spin {
    /// A `C138` rotation state: 1 = turns, 2 = stopped; flag = ramp, otherwise immediate (the immediate stop resets the angle).
    fn set(&mut self, c: CtrlState) {
        match c.value {
            1 => {
                self.running = true;
                if !c.ramp {
                    self.ramp = 1.0;
                }
            }
            2 => {
                self.running = false;
                if !c.ramp {
                    self.ramp = 0.0;
                    self.angle = 0.0;
                }
            }
            _ => {}
        }
    }

    /// `angle += 2 pi / period * frames * ramp`, modulo 2 pi; the ramp moves over `rec.ramp` frames.
    fn step(&mut self, frames: f32) {
        let r = self.rec.ramp;
        self.ramp = match (self.running, r > 0.0) {
            (true, true) => (self.ramp + frames / r).min(1.0),
            (true, false) => 1.0,
            (false, true) => (self.ramp - frames / r).max(0.0),
            (false, false) => 0.0,
        };
        if self.rec.period != 0.0 {
            self.angle = (self.angle + std::f32::consts::TAU / self.rec.period * frames * self.ramp) % std::f32::consts::TAU;
        }
    }

    fn delta(&self) -> Transform {
        let mut rot = [0.0f32; 3];
        rot[usize::from(self.rec.axis).min(2)] = self.angle;
        transform_of(&xivsim_xivformats::layer::Transform { translation: [0.0; 3], rotation: rot, scale: [1.0; 3] })
    }
}

/// A transform controller (sgb-anim.md section 8, `14075af70`): the child `target` of the group is displaced by the track's
/// translation, in the group's frame (`position + offset`).
#[derive(Clone, Debug)]
struct SlideRun {
    target: usize,
    track: xivsim_xivformats::sgb::SlideTrack,
    looping: bool,
}

/// The animation of the spawned tree of the shown phase.
pub struct AnimRun {
    /// transform controllers started at load (`initial_transform_state` 0); they run from `slide_t0`, a held-clock time
    slides: Vec<SlideRun>,
    slide_t0: f64,
    plan: Arc<AnimPlan>,
    /// entity per node, bound once the tree is spawned
    ents: Vec<Entity>,
    root: Entity,
    base: Vec<Transform>,
    plays: Vec<Play>,
    spins: Vec<Spin>,
    /// per node: hidden by `ObSetEnable` at load, then by `C019`
    hidden: Vec<bool>,
    /// per node: what is applied to the entity
    pub(super) shown_hidden: Vec<bool>,
    /// C019 may target a light. Lights have no mesh entity, and the same
    /// shared group can be placed many times in one room.
    pub(super) object_visibility: BTreeMap<(usize, u32), bool>,
    /// level VFX started / stopped by the timelines
    pub(super) vfx: BTreeMap<VfxKey, bool>,
    /// trigger records fired on them (see [`LevelSwitch::fired`])
    vfx_fired: BTreeMap<VfxKey, Vec<i64>>,
    /// when the timelines started each effect of `vfx` / fired its records ([`LevelSwitch::since`])
    vfx_since: BTreeMap<VfxKey, Since>,
    vfx_fired_at: BTreeMap<VfxKey, Vec<f64>>,
    vfx_dirty: bool,
    /// The latest C058 applied to each creator instance since the last frame.
    preview_vfx_starts: BTreeMap<VfxKey, f64>,
    /// the held clock at the last [`AnimRun::advance`]
    last_now: Option<f64>,
    /// the time stops of the shown phase (`WorldView::time_stops`), set by `tick` before it syncs the orders
    stops: Vec<TimeStop>,
    tried: bool,
    /// orders (`orders::Orders`) applied so far, and whether the orders already due at creation were posed
    applied: usize,
    seeded: bool,
}

/// What [`AnimRun::sync_orders`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    Ok,
    /// time went back before orders already applied: the tree must be rebuilt
    Rewound,
}

fn transform_of(t: &xivsim_xivformats::layer::Transform) -> Transform {
    let q = t.quaternion();
    Transform { translation: Vec3::from(t.translation), rotation: Quat::from_xyzw(q[0], q[1], q[2], q[3]), scale: Vec3::from(t.scale) }
}

fn autoplay_env() -> bool {
    std::env::var("XIVSIM_BG_TMB_AUTOPLAY").is_ok_and(|v| v == "1")
}

impl AnimRun {
    pub fn new(root: Entity, tree: &CpuArena, plan: Arc<AnimPlan>) -> AnimRun {
        let base: Vec<Transform> = tree.nodes.iter().map(|n| transform_of(&n.transform)).collect();
        Self::from_parts(root, plan, base, autoplay_env())
    }

    pub(in crate::game) fn preview(root: Entity, tree: &CpuArena, plan: Arc<AnimPlan>, now: f64) -> Self {
        let base = tree.nodes.iter().map(|n| transform_of(&n.transform)).collect();
        let mut run = Self::from_parts(root, plan, base, false);
        run.last_now = Some(now);
        run.slide_t0 = now;
        run.start_preview_timelines(now);
        run
    }

    fn start_preview_timelines(&mut self, now: f64) {
        for (node, a) in self.plan.nodes.iter().enumerate() {
            let Some(flags) = a.sg.as_ref().and_then(|sg| sg.preview_playback.as_ref()) else { continue };
            for (ci, flag) in flags.iter().enumerate() {
                if flag.auto_play {
                    self.plays.push(Play { node, clip: Some(ci), t0: now, done: -1.0, once: false, slot: None, frozen: None, free: false, sub: true });
                }
            }
        }
    }

    /// The lighting switch respawns the same room. Keep the controller clock and bind the replacement entities.
    pub(in crate::game) fn rebind_preview(&mut self, root: Entity) {
        self.root = root;
        self.ents.clear();
        self.tried = false;
    }

    pub(in crate::game) fn advance_preview(&mut self, now: f64, children: &Query<&Children>, moving: &mut Query<&mut Transform, With<BgNode>>, enabled: bool) {
        let clocks = Clocks { sim: now, held: now };
        self.advance_in(clocks);
        if !self.tried {
            self.tried = true;
            if !self.bind(children, &moving.as_readonly()) {
                warn!("XIVSIM_CREATOR: the object controllers could not be bound to the scene");
                return;
            }
        }
        if self.ents.is_empty() {
            return;
        }
        if enabled {
            self.write_transforms(clocks, moving);
        }
    }

    pub(in crate::game) fn take_preview_vfx_starts(&mut self) -> BTreeMap<VfxKey, f64> {
        std::mem::take(&mut self.preview_vfx_starts)
    }

    /// The load-time state: `ObSetEnable` 0 hidden, rotation controllers in the state `initial_rotation_state` names, no
    /// timeline unless `autoplay`.
    fn from_parts(root: Entity, plan: Arc<AnimPlan>, base: Vec<Transform>, autoplay: bool) -> AnimRun {
        let n = plan.nodes.len();
        let plays = plan
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(node, a)| a.sg.as_ref().map(|sg| Play { node, clip: if autoplay && sg.auto_play { autoplay_clip(sg) } else { None }, t0: 0.0, done: -1.0, once: false, slot: None, frozen: None, free: false, sub: false }))
            .collect();
        let mut spins = Vec::new();
        for (g, a) in plan.nodes.iter().enumerate() {
            let Some(sg) = &a.sg else { continue };
            for rec in sg.rotations.iter() {
                let Some(target) = plan.nodes.iter().position(|c| c.parent == Some(g) && c.instance_id == rec.instance) else { continue };
                let running = sg.rot_state == 1;
                spins.push(Spin { group: g, target, rec: *rec, running, ramp: if running { 1.0 } else { 0.0 }, angle: 0.0 });
            }
        }
        // transform controllers (type 5): state 0xc (running) when `initial_transform_state` is 0, else 0xd (not started)
        let mut slides = Vec::new();
        for (g, a) in plan.nodes.iter().enumerate() {
            let Some(sg) = &a.sg else { continue };
            if sg.transform_state != 0 {
                continue;
            }
            for s in sg.slides.iter() {
                let Some(track) = s.translation else { continue };
                for id in &s.instances {
                    if let Some(target) = plan.nodes.iter().position(|c| c.parent == Some(g) && c.instance_id == *id) {
                        slides.push(SlideRun { target, track, looping: s.looping });
                    }
                }
            }
        }
        let hidden: Vec<bool> = plan.nodes.iter().map(|a| !a.enabled).collect();
        AnimRun { slides, slide_t0: 0.0, plan, ents: Vec::new(), root, base, plays, spins, shown_hidden: vec![false; n], hidden, object_visibility: BTreeMap::new(), vfx: BTreeMap::new(), vfx_fired: BTreeMap::new(), vfx_since: BTreeMap::new(), vfx_fired_at: BTreeMap::new(), vfx_dirty: false, preview_vfx_starts: BTreeMap::new(), last_now: None, stops: Vec::new(), tried: false, applied: 0, seeded: false }
    }

    /// Entities of the nodes in node order: node `i` is the `k`-th `BgNode` child (insertion order) of its parent's
    /// entity (the root for a top-level node). Checked against the base transforms; `false` when it does not fit.
    fn bind(&mut self, children: &Query<&Children>, nodes: &Query<&Transform, With<BgNode>>) -> bool {
        let n = self.plan.render;
        if n != self.base.len() {
            return false;
        }
        let mut ents: Vec<Entity> = Vec::with_capacity(n);
        let mut taken: BTreeMap<Option<usize>, usize> = BTreeMap::new();
        for (i, an) in self.plan.nodes[..n].iter().enumerate() {
            let parent_e = match an.parent {
                Some(p) => ents[p],
                None => self.root,
            };
            let Ok(ch) = children.get(parent_e) else { return false };
            let k = taken.entry(an.parent).or_default();
            let Some(e) = ch.iter().filter(|c| nodes.contains(*c)).nth(*k) else { return false };
            *k += 1;
            let Ok(t) = nodes.get(e) else { return false };
            if t.translation.distance(self.base[i].translation) > 1e-3 {
                return false;
            }
            ents.push(e);
        }
        self.ents = ents;
        true
    }

    /// The clip named `name` of every group instance `instance` (instance ids repeat between files: all of them), restarted
    /// at `now`; its items fire on the next [`AnimRun::advance`]. Returns how many nodes switched. Nothing in the data tells
    /// when the game changes a state.
    #[allow(dead_code)] // by name: debugging and tests; the server's orders go through `set_order`
    pub fn set_state(&mut self, instance: u32, name: &str, now: f64) -> usize {
        let mut n = 0;
        for p in self.plays.iter_mut().filter(|p| p.slot.is_none() && !p.sub) {
            let an = &self.plan.nodes[p.node];
            let Some(sg) = &an.sg else { continue };
            if an.instance_id != instance {
                continue;
            }
            if let Some(i) = sg.clips.iter().position(|c| c.name.as_deref() == Some(name)) {
                p.clip = Some(i);
                p.t0 = now;
                p.done = -1.0;
                p.once = false;
                p.frozen = None;
                n += 1;
            }
        }
        n
    }

    /// A server order on every group instance `instance` (client `PlayMapEffectTimeline`, mapeffect-index.md): `flag` is a
    /// mask over the timeline slots, bit k runs the timeline the `.sgb`'s own slot table gives (`SgInfo::slots`). Bit k set and slot not running: the
    /// timeline starts (restarted at `now`); bit k clear and slot running: it is stopped, i.e. it no longer advances and its
    /// effects stay (what the client's stop undoes is open). The order's `state` is not applied by that path, so it is not
    /// an argument. `age`: how long ago the order came (seconds of the sim clock; `Some(0.0)` = now): a started timeline
    /// resumes at that point, so one that began before the phase did is already under way and one that is over is on its last
    /// frame with its items fired; `None` = of an earlier phase, posed at its last frame. Returns how many group nodes had a
    /// slot started or stopped.
    #[cfg(test)]
    pub fn set_order(&mut self, instance: u32, flag: u16, now: f64, age: Option<f64>) -> usize {
        self.set_order_in(instance, flag, Clocks { sim: now, held: now }, age, false)
    }

    /// [`AnimRun::set_order`] with the two clocks: a timeline it starts runs on the sim clock when `free` (the order came
    /// inside a time stop), else on the held one; `age` is in the clock of the timelines it starts. A timeline it stops is
    /// stopped on its own clock.
    fn set_order_in(&mut self, instance: u32, flag: u16, clocks: Clocks, age: Option<f64>, free: bool) -> usize {
        let plan = self.plan.clone();
        let mut n = 0;
        for (node, an) in plan.nodes.iter().enumerate() {
            let Some(sg) = &an.sg else { continue };
            if an.instance_id != instance {
                continue;
            }
            let mut hit = false;
            for k in 0..16 {
                let Some(ci) = sg.slots[k].filter(|&c| c < sg.clips.len()) else { continue };
                let want = flag >> k & 1 == 1;
                let at = self.plays.iter().position(|p| p.node == node && p.slot == Some(k));
                let active = at.is_some_and(|i| self.plays[i].frozen.is_none() && self.plays[i].clip.is_some());
                if want && !active {
                    // an order supersedes the posed default: its transforms must not compound with the new timeline's
                    for d in self.plays.iter_mut().filter(|p| p.node == node && p.slot.is_none() && p.once && !p.sub) {
                        d.clip = None;
                    }
                    let len_s = f64::from(sg.clips[ci].length) / FRAMES_PER_SECOND;
                    let age = age.map(|a| a.max(0.0));
                    let t0 = clocks.of(free) - age.unwrap_or(len_s + 1.0);
                    // a timeline of an earlier phase is posed, whatever its kind; a one-shot already holds its last frame
                    let p = Play { node, clip: Some(ci), t0, done: -1.0, once: age.is_none(), slot: Some(k), frozen: None, free, sub: false };
                    match at {
                        Some(i) => self.plays[i] = p,
                        None => self.plays.push(p),
                    }
                    hit = true;
                } else if !want && active {
                    if let Some(i) = at {
                        self.plays[i].frozen = Some(clocks.of(self.plays[i].free));
                    }
                    hit = true;
                }
            }
            n += usize::from(hit);
        }
        n
    }

    /// The load-time state of a driven group: the timeline its slot table marks (the "off" state) posed at its last frame,
    /// before any order. A reading of the data backed by the in-game observation (the far Alexander is absent before its
    /// order); the client code that consumes the mark is not read. Groups without a mark are left alone. Returns how many
    /// group nodes got one.
    fn pose_defaults(&mut self, instance: u32, now: f64) -> usize {
        let plan = self.plan.clone();
        let mut n = 0;
        for (node, an) in plan.nodes.iter().enumerate() {
            let Some(sg) = &an.sg else { continue };
            let Some(ci) = sg.default_clip.filter(|&c| an.instance_id == instance && c < sg.clips.len()) else { continue };
            let Some(p) = self.plays.iter_mut().find(|p| p.node == node && p.slot.is_none() && !p.sub) else { continue };
            p.clip = Some(ci);
            p.t0 = now - f64::from(sg.clips[ci].length) / FRAMES_PER_SECOND - 1.0;
            p.done = -1.0;
            p.once = true;
            p.frozen = None;
            n += 1;
        }
        n
    }

    /// Hides or shows the group nodes placed with instance id `inst` (the pack's `[[hidden_until]]`).
    fn set_group_hidden(&mut self, inst: u32, hidden: bool) {
        for (node, an) in self.plan.clone().nodes.iter().enumerate() {
            if an.sg.is_some() && an.instance_id == inst {
                self.hidden[node] = hidden;
            }
        }
    }

    /// An order with mask `flag` reached `inst`: shows it when a `[[hidden_until]]` names it with a bit of that mask.
    fn reveal(&mut self, orders: &super::orders::Orders, inst: u32, flag: u16) {
        if orders.hidden_until.iter().any(|h| h.flag & flag != 0 && h.targets.contains(&inst)) {
            self.set_group_hidden(inst, false);
        }
    }

    /// Brings the level up to the orders due at `phase` / `tick`. The first call poses the last mask of each index already
    /// due; later ones play the orders that came due since. An order of the shown phase resumes its timeline where the clock
    /// says it is: `now` is the phase clock, the order's tick may be negative (it came before the phase began), so a
    /// timeline that began before the phase is already under way and a finished one is posed. An order of an earlier phase
    /// is posed. `Rewound` when fewer orders are due than were applied (a retry, a seek back).
    pub fn sync_orders(&mut self, orders: &super::orders::Orders, phase: u8, tick: u64, now: f64) -> Synced {
        let hz = xivsim_sim_core::TICK_HZ as f64;
        let stops = self.stops.clone();
        let held = |t: f64| xivsim_sim_core::world::held_clock(&stops, phase, t);
        let due = orders.due(phase, tick);
        let todo: Vec<&super::orders::Scheduled> = if !self.seeded {
            self.seeded = true;
            for inst in orders.driven() {
                let n = self.pose_defaults(inst, held(0.0));
                if n > 0 {
                    info!("XIVSIM_ARENA group instance {inst}: marked default timeline posed on {n} node(s) before the orders");
                }
            }
            for h in &orders.hidden_until {
                for &inst in &h.targets {
                    self.set_group_hidden(inst, true);
                }
            }
            // What a run has at the first frame of the phase (the first call of a tree that was not built by a jump): the last
            // mask of each target among the orders due by then (the earlier phases', the ones that came before the phase),
            // posed. Every order after that is played in order, each at its own instant (the replay below): a jump leaves what
            // playing through the orders leaves, not the last mask alone.
            let base = orders.due(phase, 0).min(due);
            let mut last: BTreeMap<super::orders::Target, &super::orders::Scheduled> = BTreeMap::new();
            for s in &orders.list[..base] {
                // a group hidden until an order is shown by any of the orders already due, not only the last one
                if let Some(inst) = orders.resolve(s.order.target) {
                    self.reveal(orders, inst, s.order.flag);
                }
                last.insert(s.order.target, s);
            }
            let mut todo: Vec<&super::orders::Scheduled> = last.into_values().collect();
            todo.extend(&orders.list[base..due]);
            todo
        } else if due < self.applied {
            return Synced::Rewound;
        } else {
            orders.list[self.applied..due].iter().collect()
        };
        for s in todo {
            let o = &s.order;
            let Some(inst) = orders.resolve(o.target) else { continue };
            self.reveal(orders, inst, o.flag);
            // an order that came inside a time stop is the game's reaction to it: its timelines run on the sim clock
            // (the stop's own transitions, `line_stop_a` / `p3_stg_stop_a`); every other one on the clock the stop holds
            let free = s.phase == phase && stops.iter().any(|w| w.phase == phase && u64::try_from(s.tick).is_ok_and(|t| w.contains(t)));
            let at = s.tick as f64 / hz;
            // The order is played at its own instant (the phase's first when it came before it): what the timelines started
            // earlier did up to then is done first, so a jump over several orders leaves what playing through them leaves.
            let cl = if s.phase == phase {
                let t = at.max(0.0).min(now);
                Clocks { sim: t, held: held(t) }
            } else {
                // an order of an earlier phase is posed at the phase's first instant
                Clocks { sim: 0.0, held: held(0.0) }
            };
            if s.phase == phase && self.last_now.is_none_or(|l| cl.held > l) {
                self.advance_in(cl);
            }
            let age = (s.phase == phase).then(|| if free { cl.sim - at } else { cl.held - held(at) });
            let n = self.set_order_in(inst, o.flag, cl, age, free);
            if n > 0 {
                let how = match age {
                    None => " (posed)".to_string(),
                    Some(a) => format!(" ({a:.2} s ago)"),
                };
                info!("XIVSIM_ARENA order {:?} (instance {inst}) flag {:#06x} applied{how} to {n} group node(s) (the packet's state word {:#06x} is carried, not read by the client's timeline path)", o.target, o.flag, o.state);
            } else {
                debug!("XIVSIM_ARENA order {:?} (instance {inst}): nothing to start or stop (no such group node in the shown tree, or the mask changes nothing)", o.target);
            }
        }
        self.applied = due;
        Synced::Ok
    }

    /// The child of group `group` placed with instance id `id`.
    fn child_of(&self, group: usize, id: u32) -> Option<usize> {
        let children = self.plan.children.get_or_init(|| {
            let mut m = std::collections::HashMap::new();
            for (i, c) in self.plan.nodes.iter().enumerate() {
                if let Some(p) = c.parent {
                    // the first one, like the scan this replaces
                    m.entry((p, c.instance_id)).or_insert(i);
                }
            }
            m
        });
        children.get(&(group, id)).copied()
    }

    /// Moves the controllers on to `now` and fires the timeline items that came due.
    #[cfg(test)]
    fn advance(&mut self, now: f64) {
        self.advance_in(Clocks { sim: now, held: now });
    }

    fn advance_in(&mut self, clocks: Clocks) {
        // the controllers turn on the held clock: they stand still inside a time stop
        let dt = self.last_now.map_or(0.0, |l| (clocks.held - l).max(0.0));
        self.last_now = Some(clocks.held);
        let frames = (dt * FRAMES_PER_SECOND) as f32;
        for s in &mut self.spins {
            s.step(frames);
        }
        let plan = self.plan.clone();
        // nested timelines started again since the last pass
        self.plays.retain(|p| !(p.sub && p.clip.is_none()));
        // by index: an item may start the timeline of a nested group (`C082`), pushed at the end and run in the same pass
        // (its own items that are already due fire now: a late start poses the whole chain)
        let mut i = 0;
        while i < self.plays.len() {
            let p = &mut self.plays[i];
            i += 1;
            let (Some(sg), Some(ci)) = (&plan.nodes[p.node].sg, p.clip) else { continue };
            let clip = &sg.clips[ci];
            let len = f64::from(clip.length);
            let looping = repeats(sg, clip) && len > 0.0 && !p.once;
            // a stopped timeline goes no further than its stop (its items due before it still fire: a late start poses
            // a timeline begun and stopped in the past)
            let raw = (p.frozen.unwrap_or(clocks.of(p.free)).min(clocks.of(p.free)) - p.t0).max(0.0) * FRAMES_PER_SECOND;
            let end = if looping { raw } else { raw.min(len) };
            if end <= p.done {
                continue;
            }
            // (frame, order in the file, target, item): by time, the file's order within a frame
            let mut fired: Vec<(f64, Option<u32>, &TlItem)> = Vec::new();
            let mut cycle = if looping { (p.done.max(0.0) / len).floor() } else { 0.0 };
            loop {
                let at = cycle * len;
                for a in &clip.actors {
                    for t in &a.items {
                        let abs = at + f64::from(t.time);
                        if abs > p.done && abs <= end {
                            fired.push((abs, a.target, &t.item));
                        }
                    }
                }
                if !looping || at + len > end {
                    break;
                }
                cycle += 1.0;
            }
            p.done = end;
            fired.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (node, t0, free) = (p.node, p.t0, p.free);
            for (frame, target, item) in fired {
                self.apply(node, target, item, t0 + frame / FRAMES_PER_SECOND, free);
            }
        }
    }

    /// The group node a `C082` of group `group` names: the child `instance`, or the child `instance` of the child `parent`
    /// (`02 01 04 00` in `cka0` = `shaf1` (1) in `shaf0` (4)), or with `nested` one group further down: `instance` in a group
    /// that `parent` places (`05 02 01 01` = `hand1` (2) in `cka2`, the group `cka1` (1) places). [I] for `nested`: the item
    /// names no id for the middle group; the first group of `parent` that places `instance` is taken (`cka1` places one).
    fn play_target(&self, group: usize, instance: u8, parent: u8, nested: bool) -> Option<usize> {
        let id = u32::from(instance);
        if parent == 0 {
            return self.child_of(group, id);
        }
        let p = self.child_of(group, u32::from(parent))?;
        if !nested {
            return self.child_of(p, id);
        }
        (0..self.plan.nodes.len()).filter(|&m| self.plan.nodes[m].parent == Some(p) && self.plan.nodes[m].sg.is_some()).find_map(|m| self.child_of(m, id))
    }

    /// `C082`: the timeline of record id `timeline` starts on the nested group node `node` at `at` (seconds, on the sim clock
    /// when `free`, else the held one). The node's other timelines go on (`al_alx00` runs the two arms' timelines of `alx01`
    /// side by side); the same timeline already playing there starts again. Where two timelines place the same object the
    /// one started last wins, part by part (`deltas_in`).
    fn play_nested(&mut self, node: usize, timeline: u8, at: f64, free: bool) {
        let plan = self.plan.clone();
        let Some(sg) = &plan.nodes[node].sg else { return };
        let Some(ci) = sg.clips.iter().position(|c| c.id == Some(i32::from(timeline))) else { return };
        // A self-group timeline may form a cycle of C082 items at one frame.
        if sg.preview_playback.is_some() && self.plays.iter().any(|p| p.node == node && p.clip == Some(ci) && p.t0 >= at) {
            return;
        }
        for p in self.plays.iter_mut().filter(|p| p.node == node && p.sub && p.clip == Some(ci)) {
            p.clip = None;
        }
        self.plays.push(Play { node, clip: Some(ci), t0: at, done: -1.0, once: false, slot: None, frozen: None, free, sub: true });
    }

    /// `C133`: the timeline of record id `timeline` of group node `node` stops at `at`: it no longer advances and what it did
    /// stays (the hands of a stopped clock keep their hour; same open point as an order's stop, `140705fa0`).
    fn stop_timeline(&mut self, node: usize, timeline: u8, at: f64) {
        let plan = self.plan.clone();
        let Some(sg) = &plan.nodes[node].sg else { return };
        let Some(ci) = sg.clips.iter().position(|c| c.id == Some(i32::from(timeline))) else { return };
        for p in self.plays.iter_mut().filter(|p| p.node == node && p.clip == Some(ci) && p.frozen.is_none()) {
            p.frozen = Some(at);
        }
    }

    /// One timeline item on the object `target` of group `group` (`None` = the group itself), due at `at` (seconds of the
    /// clock of its timeline, the sim's when `free`).
    fn apply(&mut self, group: usize, target: Option<u32>, item: &TlItem, at: f64, free: bool) {
        let plan = self.plan.clone();
        let Some(sg) = &plan.nodes[group].sg else { return };
        let node = match target {
            None => Some(group),
            Some(id) => self.child_of(group, id),
        };
        let vfx = target.filter(|id| sg.vfx_ids.contains(id)).map(|id| (sg.layer.to_string(), sg.path.clone(), id));
        // `implicit`: a trigger record started the effect, which did not run (its earlier state is not known to be "off")
        let set_vfx = |this: &mut Self, on: Option<bool>, implicit: bool| {
            if let Some(k) = &vfx {
                let before = match on {
                    Some(v) => this.vfx.insert(k.clone(), v),
                    None => this.vfx.remove(k),
                };
                if on == Some(true) && before != Some(true) {
                    // (an implicit start of an effect with no entry yet: its age stays the phase's, the caller's default)
                    if before.is_some() || !implicit {
                        this.vfx_since.insert(k.clone(), Since { at, free, restart: before == Some(false) });
                    }
                }
                if on != Some(true) {
                    // stopped (or back to its default): the records fired since its start no longer apply
                    this.vfx_fired.remove(k);
                    this.vfx_fired_at.remove(k);
                    this.vfx_since.remove(k);
                }
                this.vfx_dirty = true;
            }
        };
        match item {
            TlItem::Show { visible, .. } => match (node, &vfx) {
                (Some(n), _) => self.hidden[n] = !*visible,
                // visible again: back to the default of the effect (an `ObSetEnable` 0 one still waits for its `C058`)
                (None, Some(_)) => set_vfx(self, if *visible { None } else { Some(false) }, false),
                (None, None) => {
                    if let Some(id) = target { self.object_visibility.insert((group, id), *visible); }
                }
            },
            TlItem::VfxStart { arg, flag } if sg.preview_playback.is_some() => {
                if (*arg, *flag) == (0, 0) {
                    if let Some(key) = vfx {
                        let start = self.preview_vfx_starts.entry(key).or_insert(at);
                        *start = start.max(at);
                    }
                }
            }
            TlItem::VfxStart { .. } => set_vfx(self, Some(true), false),
            // C059 argument N = FireTrigger(N), i.e. trigger record N - 1 of the effect: 1 is the end record (the client
            // clears the started bit and stops, `sgb-anim.md` section 7), N >= 2 a record that plays a timeline of the effect,
            // started first when it does not run (every argument of the 7 groups is in the range of its target's records,
            // section 9). C140: stop.
            TlItem::VfxStop { arg } => match *arg {
                0 => {}
                1 => set_vfx(self, Some(false), false),
                n => {
                    set_vfx(self, Some(true), true);
                    if let Some(k) = &vfx {
                        self.vfx_fired.entry(k.clone()).or_default().push(i64::from(n) - 1);
                        self.vfx_fired_at.entry(k.clone()).or_default().push(at);
                    }
                }
            },
            TlItem::VfxCut => set_vfx(self, Some(false), false),
            TlItem::Play { timeline, instance, parent, nested } => {
                // R32 0x14192e280 case 0x47: instance 0 dispatches to the current group.
                let n = if *instance == 0 && sg.preview_playback.is_some() { Some(group) } else { self.play_target(group, *instance, *parent, *nested) };
                if let Some(n) = n {
                    self.play_nested(n, *timeline, at, free);
                }
            }
            TlItem::Stop { timeline, instance, parent, nested } => {
                let n = if *instance == 0 { Some(group) } else { self.play_target(group, *instance, *parent, *nested) };
                if let Some(n) = n {
                    self.stop_timeline(n, *timeline, at);
                }
            }
            // C104: the object is shown from the first frame of a fade in and hidden from the first frame of a fade out
            // ([I]: the ramp itself, `frames` long, is not drawn; the level's materials have no fade)
            TlItem::Fade { show, .. } => self.apply(group, target, &TlItem::Show { visible: *show, children: true }, at, free),
            TlItem::Controllers(c) => {
                if let Some(r) = c.rotation {
                    for s in self.spins.iter_mut().filter(|s| s.group == group) {
                        s.set(r);
                    }
                }
            }
        }
    }

    /// The deltas of the playing clips and the turning controllers at `now`, per node.
    #[cfg(test)]
    fn deltas(&self, now: f64) -> BTreeMap<usize, Transform> {
        self.deltas_in(Clocks { sim: now, held: now })
    }

    fn deltas_in(&self, clocks: Clocks) -> BTreeMap<usize, Transform> {
        // The curves (`C013`) and poses (`C018`) hold the object's transform in its group, not a change of its placement
        // ([P], `ActorClip::pose`; R24, the big Alexander leaned 74 deg instead of 37 when the two were multiplied): per
        // node and per part (translation, rotation, scale), the value of the timeline started last; a part no timeline
        // drives keeps the placement. Written below as the delta `tick` multiplies the placement by.
        let mut posed: BTreeMap<usize, [Option<[f32; 3]>; 3]> = BTreeMap::new();
        let mut order: Vec<&Play> = self.plays.iter().collect();
        order.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        for p in order {
            let (Some(sg), Some(ci)) = (&self.plan.nodes[p.node].sg, p.clip) else { continue };
            let clip = &sg.clips[ci];
            let len = clip.length as f64;
            let now = clocks.of(p.free);
            let mut frame = (p.frozen.unwrap_or(now).min(now) - p.t0).max(0.0) * FRAMES_PER_SECOND;
            frame = if repeats(sg, clip) && !p.once && len > 0.0 { frame % len } else { frame.min(len) };
            for a in &clip.actors {
                if a.sets.is_empty() {
                    continue;
                }
                let target = match a.target {
                    None => Some(p.node),
                    Some(id) => self.child_of(p.node, id),
                };
                let Some(t) = target else { continue };
                let e = posed.entry(t).or_default();
                for (part, v) in a.pose(frame as f32).into_iter().enumerate() {
                    if v.is_some() {
                        e[part] = v;
                    }
                }
            }
        }
        let mut out: BTreeMap<usize, Transform> = BTreeMap::new();
        for (t, [tr, rot, scale]) in posed {
            let Some(base) = self.base.get(t) else { continue };
            let inv = base.rotation.inverse();
            let mut d = Transform::IDENTITY;
            if let Some(v) = tr {
                d.translation = inv * (Vec3::from(v) - base.translation) / base.scale;
            }
            if let Some(v) = rot {
                let q = transform_of(&xivsim_xivformats::layer::Transform { translation: [0.0; 3], rotation: v.map(f32::to_radians), scale: [1.0; 3] }).rotation;
                d.rotation = inv * q;
            }
            if let Some(v) = scale {
                d.scale = Vec3::from(v) / base.scale;
            }
            out.insert(t, d);
        }
        for s in &self.spins {
            let e = out.entry(s.target).or_insert(Transform::IDENTITY);
            *e = e.mul_transform(s.delta());
        }
        let elapsed = (clocks.held - self.slide_t0).max(0.0) as f32;
        for s in &self.slides {
            let Some(base) = self.base.get(s.target) else { continue };
            // the client adds the offset to the instance's position in the group's frame; `base * delta` rotates and scales
            // the delta's translation, so it is expressed in the node's own frame
            let off = Vec3::from(s.track.offset(elapsed, s.looping));
            let local = (base.rotation.inverse() * off) / base.scale;
            let e = out.entry(s.target).or_insert(Transform::IDENTITY);
            *e = e.mul_transform(Transform::from_translation(local));
        }
        out
    }

    fn write_transforms(&self, clocks: Clocks, moving: &mut Query<&mut Transform, With<BgNode>>) {
        for (node, delta) in self.deltas_in(clocks) {
            let Some(&entity) = self.ents.get(node) else { continue };
            if let Ok(mut transform) = moving.get_mut(entity) {
                let want = self.base[node].mul_transform(delta);
                if *transform != want {
                    *transform = want;
                }
            }
        }
    }
}

impl AnimRun {
    /// The level effects a timeline of the time stop's own reaction (a `free` play still running) acts on: they keep playing
    /// while the rest of the level's effects are held. A play over, its effects are held with the others.
    fn free_vfx(&self, sim_now: f64) -> BTreeSet<VfxKey> {
        let mut out = BTreeSet::new();
        for p in self.plays.iter().filter(|p| p.free && p.frozen.is_none()) {
            let (Some(sg), Some(ci)) = (&self.plan.nodes[p.node].sg, p.clip) else { continue };
            let clip = &sg.clips[ci];
            if sim_now > p.t0 + f64::from(clip.length) / FRAMES_PER_SECOND {
                continue;
            }
            for a in &clip.actors {
                if let Some(id) = a.target.filter(|id| sg.vfx_ids.contains(id) && !a.items.is_empty()) {
                    out.insert((sg.layer.to_string(), sg.path.clone(), id));
                }
            }
        }
        out
    }
}

impl AnimRun {
    /// The decor's state as lines of text, sorted (the check `XIVSIM_FX_DUMP`, `fx/seektest.rs`): the level effects the
    /// timelines switched, the timelines playing and the controllers' angles.
    pub fn dump(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (k, on) in &self.vfx {
            let since = self.vfx_since.get(k).map_or("-".to_string(), |s| format!("{:.2}{}", s.at, if s.free { " free" } else { "" }));
            let fired = self.vfx_fired.get(k).map_or(String::new(), |f| format!(" fired {f:?}"));
            out.push(format!("decor effect {}/{:?}/{} on={on} since={since}{fired}", k.0, k.1, k.2));
        }
        for p in &self.plays {
            let (Some(sg), Some(ci)) = (&self.plan.nodes[p.node].sg, p.clip) else { continue };
            let name = sg.clips.get(ci).and_then(|c| c.name.clone()).unwrap_or_default();
            out.push(format!("decor play instance {} clip {name:?} slot {:?} t0 {:.2} frozen {:?} once {} sub {}", self.plan.nodes[p.node].instance_id, p.slot, p.t0, p.frozen.map(|f| (f * 100.0).round() / 100.0), p.once, p.sub));
        }
        for s in &self.spins {
            out.push(format!("decor spin instance {} running {} ramp {:.2} angle {:.2}", self.plan.nodes[s.target].instance_id, s.running, s.ramp, s.angle));
        }
        out.push(format!("decor hidden nodes {}", self.hidden.iter().filter(|h| **h).count()));
        out.sort();
        out
    }
}

impl ArenaState {
    /// [`AnimRun::dump`] of the shown tree.
    pub fn dump_anim(&self) -> Vec<String> {
        self.anim.as_ref().map(|a| a.dump()).unwrap_or_default()
    }

    /// Puts the group instance `instance` into the named state (`p4_sky_on`, `cgea1_loop`...), timeline restarted now: its
    /// transform curves play, its `C019` / `C058` / `C059` / `C140` / `C138` items fire at their time.
    /// Named state, for tests and debugging; the server's orders reach the groups through `AnimRun::sync_orders`.
    #[allow(dead_code)] // see AnimRun::set_state
    pub fn set_state(&mut self, instance: u32, name: &str, now: f64) -> usize {
        self.anim.as_mut().map_or(0, |a| a.set_state(instance, name, now))
    }
}

/// The clock the decor runs on, seconds of the shown phase: the phase tick plus the fraction of the interpolated host tick
/// (`actors::animate`, `fx::sync`). It stands still while the sim is paused, runs at the sim's speed and jumps with a seek.
pub fn sim_clock(phase_tick: u64, shown_tick: f64) -> f64 {
    (phase_tick as f64 + shown_tick.fract()) / xivsim_sim_core::TICK_HZ as f64
}

/// The clock of the `bguvscroll` materials (docs/tech/decor-re/uvscroll.md): the decor's held clock, so it stands still
/// with the rest of the level in a pause and a time stop; the video setting "level animations" off holds it too.
pub fn scroll_clock(
    decor: Res<Decor>,
    shown: Res<super::super::Shown>,
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
    mut assets: ResMut<xivsim_render::bg::BgAssets>,
    mut scene: ResMut<xivsim_render::VfxScene>,
    mut buffers: ResMut<Assets<bevy::render::storage::ShaderBuffer>>,
) {
    let Some(v) = &shown.view else { return };
    if *decor == Decor::ArenaOnly || quality.as_deref().is_some_and(|q| !q.level_anim) {
        return;
    }
    scene.decor_clock = v.held_clock(sim_clock(v.phase_tick, shown.tick));
    assets.animate(&mut buffers, scene.decor_clock, scene.env.wind);
}

/// Binds the spawned tree on the first frame it exists, then runs the controllers and timelines, applies visibility and
/// writes `base * delta` on every animated node.
#[allow(clippy::too_many_arguments)]
pub fn tick(
    decor: Res<Decor>,
    shown: Res<super::super::Shown>,
    mut arena: ResMut<ArenaState>,
    mut switch: ResMut<LevelSwitch>,
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
    children: Query<&Children>,
    mut moving: Query<&mut Transform, With<BgNode>>,
    mut groups: Query<&mut Visibility, (With<BgNode>, Without<BgPlace>)>,
    mut commands: Commands,
) {
    // the sim's clock, like the actors and the effects (pause, speed, seeks): never the wall clock
    let Some(v) = &shown.view else { return };
    let now = sim_clock(v.phase_tick, shown.tick);
    // the level's clock stands still inside a time stop (a function of the sim's time: pause, speed and seeks follow)
    let clocks = Clocks { sim: now, held: v.held_clock(now) };
    let arena = &mut *arena;
    let orders = arena.orders.clone();
    let switches = arena.shown_phase.as_ref().and_then(|p| arena.trees.get(p)).map(|tree| &tree.switches);
    let Some(run) = arena.anim.as_mut() else {
        if !switch.on.is_empty() || !switch.fired.is_empty() || !switch.free.is_empty() {
            switch.on.clear();
            switch.fired.clear();
            switch.since.clear();
            switch.fired_at.clear();
            switch.free.clear();
        }
        return;
    };
    if run.stops != v.time_stops {
        run.stops.clone_from(&v.time_stops);
    }
    if !run.tried {
        // the tree was spawned by `update` before this system (commands applied in between)
        run.tried = true;
        if run.plan.nodes.is_empty() || !run.bind(&children, &moving.as_readonly()) {
            warn!("XIVSIM_ARENA anim: the instance tree could not be matched with its entities, the decor stays still");
            return;
        }
        // the controllers and the autoplayed timelines began with the phase, wherever the tree is built (a seek back builds
        // it again at the new instant; a run that starts late has them under way): the clock of the phase starts at 0
        for p in &mut run.plays {
            p.t0 = 0.0;
        }
        run.last_now = Some(0.0);
        run.slide_t0 = 0.0;
        switch.on.clear();
        switch.fired.clear();
        switch.since.clear();
        switch.fired_at.clear();
        switch.free.clear();
        let playing = run.plays.iter().filter(|p| p.clip.is_some()).count();
        info!(
            "XIVSIM_ARENA anim: {} group nodes, {} rotation controllers ({} turning at load), {} nodes hidden by ObSetEnable, {playing} timelines autoplayed (XIVSIM_BG_TMB_AUTOPLAY)",
            run.plays.len(),
            run.spins.len(),
            run.spins.iter().filter(|s| s.running).count(),
            run.hidden.iter().filter(|h| **h).count(),
        );
    }
    if run.ents.is_empty() {
        return;
    }
    if let Some(o) = &orders {
        // the orders the scripts sent at run time (a choice's slot) join the pack's own
        let merged;
        let o: &super::orders::Orders = if v.map_orders.is_empty() {
            o
        } else {
            merged = o.with_runtime(&v.map_orders);
            &merged
        };
        if run.sync_orders(o, v.phase, v.phase_tick, now) == Synced::Rewound {
            // time went back before an applied order (retry, seek): the tree is rebuilt, its orders posed again
            info!("XIVSIM_ARENA orders: time went back, level rebuilt");
            if let Some(r) = arena.root.take() {
                commands.entity(r).despawn();
            }
            arena.anim = None;
            return;
        }
    }
    run.advance_in(clocks);
    // visibility: group nodes carry it themselves, model nodes through `NodeHidden` (decor::apply owns their `Visibility`)
    for i in 0..run.ents.len() {
        // A weather change cannot undo a timeline hide, nor can a group
        // order make geometry visible in a different room.
        let hidden = run.hidden[i] || switches.is_some_and(|s| s.hidden(i));
        if hidden == run.shown_hidden[i] {
            continue;
        }
        run.shown_hidden[i] = hidden;
        let e = run.ents[i];
        if run.plan.nodes[i].sg.is_none() {
            if hidden {
                commands.entity(e).insert(NodeHidden);
            } else {
                commands.entity(e).remove::<NodeHidden>();
            }
        } else if let Ok(mut v) = groups.get_mut(e) {
            *v = if hidden { Visibility::Hidden } else { Visibility::Inherited };
        }
    }
    if run.vfx_dirty {
        run.vfx_dirty = false;
        switch.on = run.vfx.clone();
        switch.fired = run.vfx_fired.clone();
        switch.since = run.vfx_since.clone();
        switch.fired_at = run.vfx_fired_at.clone();
    }
    let free = run.free_vfx(now);
    if switch.free != free {
        switch.free = free;
    }
    // the video setting "level animations" off holds the level still, like `ArenaOnly` does
    if *decor != Decor::ArenaOnly && quality.as_deref().is_none_or(|q| q.level_anim) {
        run.write_transforms(clocks, &mut moving);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::sgb::{ActorClip, ControllerSet, CurveSet, FCurve, FKey, TimedItem};

    fn clip_with(name: &str, len: u16, curves: Vec<FCurve>, items: Vec<(Option<u32>, i16, TlItem)>) -> Clip {
        let sets = if curves.is_empty() { vec![] } else { vec![CurveSet { start: 0, length: u32::from(len), curves: curves.clone() }] };
        let mut actors = vec![ActorClip { slot: 100, target: None, curves, sets, items: vec![] }];
        for (t, time, item) in items {
            actors.push(ActorClip { slot: 101, target: t, curves: vec![], sets: vec![], items: vec![TimedItem { time, item }] });
        }
        Clip { index: 0, id: None, name: Some(name.into()), length: len, actors }
    }

    fn clip(len: u16, curves: Vec<FCurve>) -> Clip {
        clip_with("loop", len, curves, vec![])
    }

    #[test]
    fn preview_starts_the_authored_timeline_and_loops_its_self_group_target() {
        let slide = FCurve { channel: 0x41, keys: vec![
            FKey { time: 0.0, value: 0.0, tan_in: 0.0, tan_out: 0.0 },
            FKey { time: 60.0, value: 30.0, tan_in: 0.0, tan_out: 0.0 },
        ] };
        let mut motion = clip_with("motion", 60, vec![slide], vec![
            (Some(27), 30, TlItem::VfxStart { arg: 0, flag: 0 }),
        ]);
        motion.id = Some(13);
        motion.actors[0].target = Some(2);
        let mut start = clip_with("start", 60, vec![], vec![
            (None, 0, TlItem::Play { timeline: 13, instance: 0, parent: 0, nested: false }),
        ]);
        start.index = 1;
        start.id = Some(28);
        let mut layout = group(7, vec![motion, start], vec![], 0, &[27]);
        layout.sg.as_mut().unwrap().preview_playback = Some(Arc::new(vec![
            TimelinePlayback { auto_play: false, looping: true },
            TimelinePlayback { auto_play: true, looping: false },
        ]));
        let mut run = run_of(vec![layout, child(0, 2, true)], false);
        run.start_preview_timelines(10.0);
        assert_eq!(run.plays.iter().filter_map(|p| p.clip).collect::<Vec<_>>(), [1]);
        run.advance(10.0);
        assert_eq!(run.plays.iter().filter_map(|p| p.clip).collect::<Vec<_>>(), [1, 0]);
        assert!((run.deltas(13.0)[&1].translation.y - 15.0).abs() < 1e-3);
        run.advance(10.99);
        assert!(run.take_preview_vfx_starts().is_empty());
        run.advance(11.0);
        let key = ("boss".to_owned(), vec![7], 27);
        assert_eq!(run.take_preview_vfx_starts().get(&key), Some(&11.0));
        run.advance(13.0);
        assert_eq!(run.take_preview_vfx_starts().get(&key), Some(&13.0));
    }

    fn spin_curve() -> FCurve {
        FCurve { channel: 0x45, keys: vec![FKey { time: 0.0, value: 360.0, tan_in: 0.0, tan_out: 0.0 }, FKey { time: 60.0, value: 0.0, tan_in: 0.0, tan_out: 0.0 }] }
    }

    fn group(id: u32, clips: Vec<Clip>, rotations: Vec<Rotation>, rot_state: i32, vfx: &[u32]) -> AnimNode {
        AnimNode {
            parent: None,
            instance_id: id,
            enabled: true,
            sg: Some(SgInfo {
                slots: std::array::from_fn(|k| (k < clips.len()).then_some(k)),
                default_clip: None,
                preview_playback: None,
                clips: Arc::new(clips),
                rotations: Arc::new(rotations),
                slides: Arc::new(Vec::new()),
                transform_state: 0,
                vfx_ids: Arc::new(vfx.iter().copied().collect()),
                layer: Arc::from("boss"),
                path: vec![id],
                rot_state,
                auto_play: true,
                looping: true,
            }),
        }
    }

    fn child(parent: usize, id: u32, enabled: bool) -> AnimNode {
        AnimNode { parent: Some(parent), instance_id: id, enabled, sg: None }
    }

    fn run_of(nodes: Vec<AnimNode>, autoplay: bool) -> AnimRun {
        let n = nodes.len();
        AnimRun::from_parts(Entity::PLACEHOLDER, Arc::new(AnimPlan { render: n, nodes, ..Default::default() }), vec![Transform::IDENTITY; n], autoplay)
    }

    #[test]
    fn light_visibility_is_local_to_each_copy_of_the_group() {
        let mut r = run_of(vec![group(3, vec![], vec![], 2, &[]), group(4, vec![], vec![], 2, &[])], false);
        for (i, visible) in [(0, true), (1, true), (1, false)] {
            r.apply(i, Some(2), &TlItem::Show { visible, children: true }, 0.0, false);
        }
        assert_eq!(r.object_visibility.get(&(0, 2)), Some(&true));
        assert_eq!(r.object_visibility.get(&(1, 2)), Some(&false));
        assert_eq!(r.hidden, [false, false]);
        assert!(r.vfx.is_empty());
    }

    fn rot(period: f32, ramp: f32) -> Rotation {
        Rotation { instance: 6, axis: 1, period, ramp }
    }

    #[test]
    fn autoplay_clip_is_the_one_based_rotation_state() {
        let sg = |r| match group(1, vec![clip(1, vec![]), clip(1, vec![])], vec![], r, &[]).sg {
            Some(s) => s,
            None => unreachable!(),
        };
        assert_eq!(autoplay_clip(&sg(1)), Some(0));
        assert_eq!(autoplay_clip(&sg(2)), Some(1));
        assert_eq!(autoplay_clip(&sg(0)), None);
        assert_eq!(autoplay_clip(&sg(3)), None);
    }

    /// 360 degrees in 60 frames = one turn in 2 s, looping: a quarter turn after 0.5 s, back to the start after 2 s.
    #[test]
    fn the_loop_turns_at_the_curve_rate_and_wraps() {
        let mut r = run_of(vec![group(7, vec![clip(60, vec![spin_curve()])], vec![], 1, &[])], true);
        r.plays[0].t0 = 0.0;
        let q = |now: f64| r.deltas(now)[&0].rotation;
        let (a, b) = (q(0.5), q(2.0));
        assert!((a.angle_between(q(0.0)) - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{a:?}");
        assert!(b.angle_between(q(0.0)) < 1e-3);
    }

    /// The decor runs on the sim clock: while the sim is paused (same phase tick, same tick fraction, whatever the wall clock
    /// does) a turning gear and a playing timeline do not advance; they go on when it resumes, at the sim's pace.
    #[test]
    fn a_paused_sim_does_not_advance_the_decor() {
        let mut r = run_of(vec![group(3, vec![clip(60, vec![spin_curve()])], vec![rot(720.0, 0.0)], 1, &[]), child(0, 6, true)], true);
        r.plays[0].t0 = 0.0;
        let clock = |tick: u64| sim_clock(tick, 100.0 + 0.25);
        assert_eq!(sim_clock(180, 5.0) - sim_clock(120, 5.0), 1.0);
        r.advance(clock(120));
        r.advance(clock(150));
        let (angle, pose) = (r.spins[0].angle, r.deltas(clock(150))[&0].rotation);
        assert!(angle > 0.0);
        // paused: the sim shows the same tick for many frames
        for _ in 0..600 {
            r.advance(clock(150));
        }
        assert_eq!(r.spins[0].angle, angle);
        assert!(r.deltas(clock(150))[&0].rotation.angle_between(pose) < 1e-6);
        // resumed: half a second on, 15 frames of 720 on the gear
        r.advance(clock(180));
        assert!(r.spins[0].angle > angle);
        assert!(r.deltas(clock(180))[&0].rotation.angle_between(pose) > 0.1);
    }

    fn stop(from: u64, to: u64) -> TimeStop {
        TimeStop { phase: 1, from, to, exempt: vec!["alex".into()] }
    }

    /// A time stop holds the gears and the timelines of the level still, as a function of the sim's time: before it they
    /// run, inside it they do not move whatever the frames in between, after it they go on from where they were. A seek into
    /// the window (a fresh run advanced once at that time) shows the same image as running up to it.
    #[test]
    fn a_time_stop_holds_the_gears_and_the_timelines() {
        let stops = vec![stop(600, 1200)]; // 10 s .. 20 s
        let clocks = |t: f64| Clocks { sim: t, held: xivsim_sim_core::world::held_clock(&stops, 1, t) };
        let mk = || {
            let mut r = run_of(vec![group(3, vec![clip(60, vec![spin_curve()])], vec![rot(720.0, 0.0)], 1, &[]), child(0, 6, true)], true);
            r.plays[0].t0 = 0.0;
            r.stops = stops.clone();
            r
        };
        let mut r = mk();
        let at = |r: &mut AnimRun, t: f64| {
            r.advance_in(clocks(t));
            (r.spins[0].angle, r.deltas_in(clocks(t))[&0].rotation)
        };
        let (a0, _) = at(&mut r, 0.0);
        let (a9, p9) = at(&mut r, 9.0);
        let (a10, p10) = at(&mut r, 10.0);
        assert!(a9 > a0 && a10 > a9 && p9.angle_between(p10) > 0.0);
        // inside the window: nothing moves, however many frames pass
        for t in [10.5, 12.0, 15.0, 19.9] {
            let (a, p) = at(&mut r, t);
            assert_eq!(a, a10, "gear at {t}");
            assert!(p.angle_between(p10) < 1e-6, "timeline at {t}");
        }
        // after: it goes on from the window's start (1 s of play after 1 s of sim time)
        let (a21, _) = at(&mut r, 21.0);
        let mut b = mk();
        b.advance_in(clocks(0.0));
        let (a5, _) = at(&mut b, 5.0);
        let (a6, _) = at(&mut b, 6.0);
        assert!(a21 > a10 && (a21 - a10 - (a6 - a5)).abs() < 1e-3, "{a21} {a10} {a6} {a5}");
        // seek: a run that first sees the window at 16 s (time went on without it) shows the image of 10 s
        let mut s = mk();
        s.last_now = Some(clocks(16.0).held);
        s.advance_in(clocks(16.0));
        assert!(s.deltas_in(clocks(16.0))[&0].rotation.angle_between(p10) < 1e-6);
    }

    /// An order that comes inside the stop (the game's own reaction to it) plays on the sim clock; the one that ends it and
    /// every other order run on the held clock. The effects the free timeline acts on are the free ones, until it is over.
    #[test]
    fn the_stops_own_timelines_run_through_it() {
        use super::super::orders::{MapOrder, Orders, Scheduled, Target};
        let go = || clip_with("go", 60, vec![spin_curve()], vec![(Some(1), 0, TlItem::VfxStart { arg: 0, flag: 0 })]);
        let mut r = run_of(vec![group(9, vec![go(), go()], vec![], 1, &[1]), child(0, 1, true)], false);
        let stops = vec![stop(600, 1200)];
        r.stops = stops.clone();
        let sched =|tick, flag| Scheduled { phase: 1, tick, order: MapOrder { target: Target::Index(1), state: 0, flag } };
        let o = Orders { managed: [(1u8, 9u32)].into_iter().collect(), list: vec![sched(600, 0b01), sched(1200, 0b10)], ..Default::default() };
        let held = |t: f64| xivsim_sim_core::world::held_clock(&stops, 1, t);
        // the stop order has come due; 1 s after it (sim time 11): free, 1 s into its timeline
        assert_eq!(r.sync_orders(&o, 1, 660, 11.0), Synced::Ok);
        let p = &r.plays[1];
        assert!(p.free && p.slot == Some(0) && (p.t0 - 10.0).abs() < 1e-9, "{p:?}");
        let c = |t: f64| Clocks { sim: t, held: held(t) };
        assert!(r.deltas_in(c(11.0))[&0].rotation.angle_between(r.deltas_in(c(10.5))[&0].rotation) > 0.1);
        assert_eq!(r.free_vfx(11.0).len(), 1);
        // over after 2 s of play: held with the others
        assert!(r.free_vfx(12.5).is_empty());
        // the order that ends the window (bit 0 off, bit 1 on) stops the free timeline on its clock, and starts the next on
        // the held one: at sim 25 s the held clock says 15 s, the new play has run for 5 s
        assert_eq!(r.sync_orders(&o, 1, 1500, 25.0), Synced::Ok);
        let (stopped, next) = (&r.plays[1], &r.plays[2]);
        // (the order is played at its own instant, 20 s, however late the sync that reaches it: as a run that played through)
        assert_eq!(stopped.frozen, Some(20.0));
        assert!(!next.free && (next.t0 - 10.0).abs() < 1e-9, "{next:?}");
    }

    /// Orders the scripts send at run time (`map_order`, the slot of a choice) merge with the pack's: the one on slot 1 starts
    /// the group of slot 1 when it comes due and nothing on another slot's group; records that disappear (retry, seek back)
    /// give `Rewound`.
    #[test]
    fn runtime_orders_drive_the_group_of_their_slot() {
        use super::super::orders::Orders;
        use xivsim_sim_core::MapOrderRec;
        let go = || clip_with("go", 60, vec![spin_curve()], vec![(Some(1), 0, TlItem::VfxStart { arg: 0, flag: 0 })]);
        let mut r = run_of(vec![group(9, vec![go(), go()], vec![], 1, &[1]), child(0, 1, true)], false);
        let base = Orders { managed: [(1u8, 9u32), (2u8, 77u32)].into_iter().collect(), ..Default::default() };
        let rec = |tick, index, flag| MapOrderRec { phase: 1, tick, index, state: 1, flag };
        // slot 2 has no group in the tree: no effect; slot 1 at tick 600 starts timeline slot 0
        let o = base.with_runtime(&[rec(900, 2, 0b01), rec(600, 1, 0b01)]);
        assert_eq!(o.list.iter().map(|s| s.tick).collect::<Vec<_>>(), vec![600, 900]);
        assert_eq!(r.sync_orders(&o, 1, 0, 0.0), Synced::Ok);
        assert!(r.plays.iter().all(|p| p.slot.is_none()), "not due yet");
        assert_eq!(r.sync_orders(&o, 1, 660, 11.0), Synced::Ok);
        assert!(r.plays.iter().any(|p| p.slot == Some(0)), "{:?}", r.plays);
        // the run went back before the record: it is no longer in the view, fewer orders are due than applied
        let none = base.with_runtime(&[]);
        assert_eq!(r.sync_orders(&none, 1, 10, 0.2), Synced::Rewound);
    }

    /// A timeline that slides something (Alexander's `alx_on_a`) plays once and holds its last frame even in a group whose
    /// loop flag is set; a spin of the same length repeats.
    #[test]
    fn a_slide_plays_once_and_holds_a_spin_repeats() {
        let slide = FCurve { channel: 0x41, keys: vec![FKey { time: 0.0, value: 0.0, tan_in: 0.0, tan_out: 0.0 }, FKey { time: 60.0, value: -145.0, tan_in: 0.0, tan_out: 0.0 }] };
        let mut r = run_of(vec![group(7, vec![clip(60, vec![slide]), clip(60, vec![spin_curve()])], vec![], 1, &[])], false);
        assert!(r.plan.nodes[0].sg.as_ref().unwrap().looping);
        r.set_order(7, 0b01, 0.0, Some(0.0));
        let y = |r: &AnimRun, now: f64| r.deltas(now)[&0].translation.y;
        assert!((y(&r, 1.0) + 72.5).abs() < 1e-3);
        // after its length (2 s), 3 s and 30 s: still at the last frame
        assert!((y(&r, 3.0) + 145.0).abs() < 1e-3 && (y(&r, 30.0) + 145.0).abs() < 1e-3);
        // its items fire once only: no second cycle
        r.advance(0.0);
        r.advance(5.0);
        assert!(r.plays[0].done <= 60.0);
        // the spin wraps
        let mut s = run_of(vec![group(7, vec![clip(60, vec![spin_curve()])], vec![], 1, &[])], false);
        s.set_order(7, 0b01, 0.0, Some(0.0));
        assert!(s.deltas(4.0)[&0].rotation.angle_between(s.deltas(0.0)[&0].rotation) < 1e-3);
    }

    /// An order that came before the phase began (negative tick) starts its timeline with the time already elapsed: under way
    /// when it is still running, posed when over; an order of an earlier phase is posed. Same on a later start (a jump).
    #[test]
    fn an_order_before_the_phase_resumes_its_timeline_in_progress() {
        use super::super::orders::{MapOrder, Orders, Scheduled, Target};
        let slide = FCurve { channel: 0x41, keys: vec![FKey { time: 0.0, value: 0.0, tan_in: 0.0, tan_out: 0.0 }, FKey { time: 600.0, value: -200.0, tan_in: 0.0, tan_out: 0.0 }] };
        let run = || run_of(vec![group(7, vec![clip(600, vec![slide.clone()])], vec![], 1, &[])], false);
        let s = |phase, tick| Scheduled { phase, tick, order: MapOrder { target: Target::Index(1), state: 0, flag: 1 } };
        let y = |r: &AnimRun, now: f64| r.deltas(now)[&0].translation.y;
        // 20 s long, begun 5 s before the phase (tick -300): at tick 0 it is a quarter through, at 3 s a 40 % through
        let o = Orders { managed: [(1, 7)].into(), list: vec![s(1, -300)], ..Default::default() };
        let mut r = run();
        assert_eq!(r.sync_orders(&o, 1, 0, 0.0), Synced::Ok);
        r.advance(0.0);
        assert!((y(&r, 0.0) + 50.0).abs() < 1e-3, "{}", y(&r, 0.0));
        assert!((y(&r, 3.0) + 80.0).abs() < 1e-3);
        // begun 30 s before: over, held on its last frame
        let o = Orders { managed: [(1, 7)].into(), list: vec![s(1, -1800)], ..Default::default() };
        let mut r = run();
        r.sync_orders(&o, 1, 0, 0.0);
        assert!((y(&r, 0.0) + 200.0).abs() < 1e-3);
        // a jump into the middle of the phase (tick 900 = 15 s, order at tick 300): 10 s in
        let o = Orders { managed: [(1, 7)].into(), list: vec![s(1, 300)], ..Default::default() };
        let mut r = run();
        r.sync_orders(&o, 1, 900, 15.0);
        assert!((y(&r, 15.0) + 100.0).abs() < 1e-3);
        // of the previous phase: posed
        let o = Orders { managed: [(1, 7)].into(), list: vec![s(0, 100)], ..Default::default() };
        let mut r = run();
        r.sync_orders(&o, 1, 0, 0.0);
        assert!((y(&r, 0.0) + 200.0).abs() < 1e-3);
    }

    /// Without the autoplay switch no timeline plays at load (which one the game plays is not proven).
    #[test]
    fn no_timeline_plays_at_load_by_default() {
        let r = run_of(vec![group(7, vec![clip(60, vec![spin_curve()])], vec![], 1, &[])], false);
        assert_eq!(r.plays[0].clip, None);
        assert!(r.deltas(1.0).is_empty());
    }

    #[test]
    fn set_state_switches_by_name_and_only_on_that_instance() {
        let mut r = run_of(vec![group(7, vec![clip(60, vec![spin_curve()])], vec![], 1, &[])], false);
        assert_eq!(r.set_state(7, "loop", 5.0), 1);
        assert_eq!(r.set_state(8, "loop", 5.0), 0);
        assert_eq!(r.set_state(7, "nope", 5.0), 0);
        assert_eq!(r.plays[0].t0, 5.0);
    }

    /// Load state: `initial_rotation_state` 1 = turns at once at full speed, 2 = stopped; 720 frames per turn = 24 s.
    #[test]
    fn rotation_controller_starts_in_the_state_the_instance_names() {
        let nodes = |state| vec![group(3, vec![], vec![rot(720.0, 15.0)], state, &[]), child(0, 6, true)];
        let mut on = run_of(nodes(1), false);
        let mut off = run_of(nodes(2), false);
        assert_eq!((on.spins.len(), on.spins[0].target), (1, 1));
        assert!(on.spins[0].running && !off.spins[0].running);
        on.advance(0.0);
        off.advance(0.0);
        on.advance(6.0); // 180 frames of 720: a quarter turn
        off.advance(6.0);
        assert!((on.spins[0].angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{}", on.spins[0].angle);
        assert_eq!(off.spins[0].angle, 0.0);
        // the delta is a turn about Y on the child, none on the group
        let d = on.deltas(6.0);
        assert!((d[&1].rotation.angle_between(Quat::IDENTITY) - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
        assert!(!d.contains_key(&0));
    }

    /// The ramp: `g1_stop_ani_` slows over 15 frames, `g1_loop_ani` speeds up over 15 frames, the immediate states jump.
    #[test]
    fn rotation_ramps_and_jumps() {
        let mut r = run_of(vec![group(3, vec![], vec![rot(720.0, 15.0)], 2, &[]), child(0, 6, true)], false);
        r.advance(0.0);
        r.apply(0, None, &TlItem::Controllers(ControllerSet { door: None, rotation: Some(CtrlState { value: 1, ramp: true }), color: None }), 0.0, false);
        r.advance(0.25); // 7.5 frames: half way up
        assert!((r.spins[0].ramp - 0.5).abs() < 1e-4);
        r.advance(1.0); // full
        assert_eq!(r.spins[0].ramp, 1.0);
        let turned = r.spins[0].angle;
        r.apply(0, None, &TlItem::Controllers(ControllerSet { door: None, rotation: Some(CtrlState { value: 2, ramp: true }), color: None }), 0.0, false);
        r.advance(1.25);
        assert!((r.spins[0].ramp - 0.5).abs() < 1e-4 && r.spins[0].angle > turned);
        r.apply(0, None, &TlItem::Controllers(ControllerSet { door: None, rotation: Some(CtrlState { value: 2, ramp: false }), color: None }), 0.0, false);
        assert_eq!((r.spins[0].ramp, r.spins[0].angle), (0.0, 0.0));
        // a negative period turns the other way
        let mut n = run_of(vec![group(3, vec![], vec![rot(-720.0, 0.0)], 1, &[]), child(0, 6, true)], false);
        n.advance(0.0);
        n.advance(1.0);
        assert!(n.spins[0].angle < 0.0);
    }

    /// Three timelines: 0 hides the wheel (child 1), 1 is a one-second transition, 2 shows the wheel.
    fn order_run() -> AnimRun {
        let hide = clip_with("off", 30, vec![], vec![(Some(1), 0, TlItem::Show { visible: false, children: true })]);
        let go = clip_with("go", 30, vec![spin_curve()], vec![]);
        let show = clip_with("on", 30, vec![], vec![(Some(1), 0, TlItem::Show { visible: true, children: true })]);
        run_of(vec![group(9, vec![hide, go, show], vec![], 1, &[]), child(0, 1, true)], false)
    }

    /// The flag is a mask over the timeline slots: a set bit on an idle slot starts it, a clear bit on a running slot stops
    /// it (frozen, effects kept); the state is not an argument. Bits without a timeline and other instances are ignored.
    #[test]
    fn an_order_is_a_mask_of_running_timelines() {
        let mut r = order_run();
        r.advance(0.0);
        let running = |r: &AnimRun| r.plays.iter().filter(|p| p.slot.is_some() && p.frozen.is_none()).map(|p| p.slot.unwrap()).collect::<Vec<_>>();
        assert_eq!(r.set_order(9, 0b110, 1.0, Some(0.0)), 1);
        assert_eq!(running(&r), vec![1, 2]);
        r.hidden[1] = true;
        r.advance(1.1);
        assert!(!r.hidden[1], "slot 2's item fired");
        // the same mask again changes nothing
        assert_eq!(r.set_order(9, 0b110, 2.0, Some(0.0)), 0);
        // slot 1 leaves the mask: stopped, no longer advances, its pose is kept
        let before = r.deltas(1.2)[&0].rotation;
        assert_eq!(r.set_order(9, 0b100, 1.2, Some(0.0)), 1);
        assert_eq!(running(&r), vec![2]);
        assert!(r.deltas(5.0)[&0].rotation.angle_between(before) < 1e-3);
        // unknown bits and other instances: nothing happens
        assert_eq!(r.set_order(9, 0x0100 | 0b100, 3.0, Some(0.0)), 0);
        assert_eq!(r.set_order(8, 0b001, 3.0, Some(0.0)), 0);
        // restarted
        assert_eq!(r.set_order(9, 0b110, 4.0, Some(0.0)), 1);
        assert_eq!(running(&r), vec![1, 2]);
    }

    /// Immediate: the started timelines are posed at their last frame at once, nothing plays; a looping group's pose does
    /// not wrap to the first frame.
    #[test]
    fn an_immediate_order_poses_the_masked_timelines() {
        let mut r = order_run();
        r.advance(5.0);
        assert_eq!(r.set_order(9, 0b100, 5.0, None), 1);
        r.hidden[1] = true;
        r.advance(5.0);
        assert!(!r.hidden[1], "the posed timeline's items fired");
        let mut r = order_run();
        r.advance(1.0);
        r.set_order(9, 0b010, 1.0, None);
        let a = r.deltas(1.0)[&0].rotation;
        let b = r.deltas(1.5)[&0].rotation;
        assert!(a.angle_between(b) < 1e-5);
    }

    /// A run that starts late poses the last mask of each index, then plays the next ones; going back before an applied
    /// order asks for a rebuild.
    #[test]
    fn orders_are_replayed_on_a_later_start() {
        use super::super::orders::{MapOrder, Orders, Scheduled, Target};
        let s = |phase, tick, flag| Scheduled { phase, tick, order: MapOrder { target: Target::Index(1), state: 0, flag } };
        let o = Orders { managed: [(1, 9)].into(), list: vec![s(0, 10, 0b010), s(1, 0, 0b100), s(1, 600, 0b001)], ..Default::default() };
        let mut r = order_run();
        r.advance(0.0);
        assert_eq!(r.sync_orders(&o, 1, 0, 0.0), Synced::Ok);
        // only the last due mask (slot 2) is posed, not the older one (slot 1)
        let slots: Vec<_> = r.plays.iter().filter_map(|p| p.slot).collect();
        assert_eq!((r.applied, slots), (2, vec![2]));
        r.advance(0.0);
        assert!(!r.hidden[1]);
        // the next one comes due: slot 0 starts, slot 2 stops
        assert_eq!(r.sync_orders(&o, 1, 600, 3.0), Synced::Ok);
        assert_eq!(r.applied, 3);
        r.advance(3.0);
        assert!(r.hidden[1]);
        assert_eq!(r.sync_orders(&o, 1, 10, 4.0), Synced::Rewound);
        // an index the pack does not manage is skipped
        let none = Orders { managed: Default::default(), list: o.list.clone(), ..Default::default() };
        let mut r = order_run();
        assert_eq!(r.sync_orders(&none, 1, 600, 0.0), Synced::Ok);
        assert!(r.plays.iter().all(|p| p.slot.is_none()));
    }

    /// `[[hidden_until]]`: the group is absent from the load, shown by the first order that carries a bit of the mask (an order
    /// of another mask leaves it hidden), also when that order was sent before the run began and others followed it.
    #[test]
    fn a_group_hidden_until_an_order_appears_with_it() {
        use super::super::orders::{HiddenUntil, MapOrder, Orders, Scheduled, Target};
        let s = |tick, flag| Scheduled { phase: 1, tick, order: MapOrder { target: Target::Layout(9), state: 0, flag } };
        let o = Orders { hidden_until: vec![HiddenUntil { targets: vec![9], flag: 0b0100 }], list: vec![s(100, 0b0001), s(600, 0b0100), s(900, 0b0001)], ..Default::default() };
        let mut r = order_run();
        r.sync_orders(&o, 1, 0, 0.0);
        assert!(r.hidden[0], "hidden at load");
        r.sync_orders(&o, 1, 100, 1.0);
        assert!(r.hidden[0], "another mask does not show it");
        r.sync_orders(&o, 1, 600, 2.0);
        assert!(!r.hidden[0], "its mask shows it");
        // a run that starts after the later orders: the revealing one is not the last, it still counts
        let mut r = order_run();
        r.sync_orders(&o, 1, 1000, 3.0);
        assert!(!r.hidden[0]);
        // before any order of its mask a late start keeps it hidden
        let mut r = order_run();
        r.sync_orders(&o, 1, 200, 3.0);
        assert!(r.hidden[0]);
    }

    /// The marked timeline is posed before any order of a driven group (the wheel starts hidden), an order then overrides
    /// it; a group without a mark, or not driven, is left alone.
    #[test]
    fn the_marked_timeline_is_posed_before_the_orders() {
        use super::super::orders::{MapOrder, Orders, Scheduled, Target};
        let marked = || {
            let mut r = order_run();
            let mut nodes = r.plan.nodes.clone();
            nodes[0].sg.as_mut().unwrap().default_clip = Some(0);
            r.plan = Arc::new(AnimPlan { render: nodes.len(), nodes, ..Default::default() });
            r
        };
        let s = |phase, tick, flag| Scheduled { phase, tick, order: MapOrder { target: Target::Index(1), state: 0, flag } };
        let o = Orders { managed: [(1, 9)].into(), list: vec![s(1, 600, 0b100)], ..Default::default() };
        let mut r = marked();
        assert_eq!(r.sync_orders(&o, 1, 0, 0.0), Synced::Ok);
        r.advance(0.0);
        assert!(r.hidden[1], "off posed at load");
        assert_eq!(r.sync_orders(&o, 1, 600, 2.0), Synced::Ok);
        r.advance(3.5);
        assert!(!r.hidden[1], "the order rallumes it");
        // replayed order on a later start: the order wins over the default
        let late = Orders { managed: [(1, 9)].into(), list: vec![s(0, 10, 0b100)], ..Default::default() };
        let mut r = marked();
        r.sync_orders(&late, 1, 0, 0.0);
        r.advance(0.0);
        assert!(!r.hidden[1]);
        // not driven: nothing posed
        let none = Orders { managed: Default::default(), list: vec![], ..Default::default() };
        let mut r = marked();
        r.sync_orders(&none, 1, 0, 0.0);
        r.advance(0.0);
        assert!(!r.hidden[1]);
    }

    #[test]
    fn objects_with_enable_zero_start_hidden() {
        let r = run_of(vec![group(1, vec![], vec![], 1, &[]), child(0, 2, false), child(0, 3, true)], false);
        assert_eq!(r.hidden, vec![false, true, false]);
    }

    /// `C059` argument N: 1 stops (and forgets the fired records), N >= 2 starts the effect if needed and fires record N - 1;
    /// `C058` starts without a record, `C140` stops.
    #[test]
    fn c059_fires_the_trigger_record_n_minus_one() {
        let on = clip_with("line_on", 30, vec![], vec![(Some(9), 0, TlItem::VfxStart { arg: 0, flag: 0 }), (Some(9), 0, TlItem::VfxStop { arg: 4 })]);
        let fast = clip_with("line_fast", 30, vec![], vec![(Some(9), 0, TlItem::VfxStop { arg: 3 })]);
        let off = clip_with("line_off_a", 30, vec![], vec![(Some(9), 0, TlItem::VfxStop { arg: 1 })]);
        let cut = clip_with("cut", 30, vec![], vec![(Some(9), 0, TlItem::VfxCut)]);
        let mut r = run_of(vec![group(7, vec![on, fast, off, cut], vec![], 1, &[9])], false);
        let key: VfxKey = ("boss".into(), vec![7], 9);
        r.advance(0.0);
        r.set_state(7, "line_on", 1.0);
        r.advance(1.0);
        assert_eq!((r.vfx.get(&key), r.vfx_fired.get(&key)), (Some(&true), Some(&vec![3])));
        // a C059 alone starts the effect and appends its record
        r.set_state(7, "line_fast", 2.0);
        r.advance(2.0);
        assert_eq!(r.vfx_fired.get(&key), Some(&vec![3, 2]));
        // N = 1 and C140 stop it and drop what was fired
        r.set_state(7, "line_off_a", 3.0);
        r.advance(3.0);
        assert_eq!((r.vfx.get(&key), r.vfx_fired.get(&key)), (Some(&false), None));
        r.set_state(7, "line_fast", 4.0);
        r.advance(4.0);
        assert_eq!((r.vfx.get(&key), r.vfx_fired.get(&key)), (Some(&true), Some(&vec![2])));
        r.set_state(7, "cut", 5.0);
        r.advance(5.0);
        assert_eq!((r.vfx.get(&key), r.vfx_fired.get(&key)), (Some(&false), None));
    }

    /// `gear0_show` / `gear0_hide`: C019 on the wheel (instance 1), C058 / C059 on the VFX (instance 5), at their time.
    #[test]
    fn show_and_hide_items_fire_on_their_object_and_their_time() {
        let show = clip_with("gear0_show", 30, vec![], vec![(Some(1), 0, TlItem::Show { visible: true, children: true }), (Some(5), 0, TlItem::VfxStart { arg: 0, flag: 0 })]);
        let hide = clip_with("gear0_hide", 30, vec![], vec![(Some(1), 10, TlItem::Show { visible: false, children: true }), (Some(5), 10, TlItem::VfxStop { arg: 1 })]);
        let mut r = run_of(vec![group(9, vec![show, hide], vec![], 1, &[5]), child(0, 1, false)], false);
        assert_eq!(r.hidden, vec![false, true]);
        r.advance(0.0);
        assert_eq!(r.set_state(9, "gear0_show", 1.0), 1);
        r.advance(1.0);
        assert_eq!(r.hidden, vec![false, false]);
        let key: VfxKey = ("boss".into(), vec![9], 5);
        assert_eq!(r.vfx.get(&key), Some(&true));
        assert!(r.vfx_dirty);
        assert_eq!(r.set_state(9, "gear0_hide", 2.0), 1);
        r.advance(2.1); // 3 frames: not yet
        assert_eq!(r.hidden, vec![false, false]);
        r.advance(2.5); // 15 frames
        assert_eq!(r.hidden, vec![false, true]);
        assert_eq!(r.vfx.get(&key), Some(&false));
        // C019 on a VFX object only hides / un-overrides it
        r.apply(0, Some(5), &TlItem::Show { visible: true, children: false }, 0.0, false);
        assert_eq!(r.vfx.get(&key), None);
    }

    /// A clock in small (`cka0` -> `cka1` -> `cka2` -> `hand1`): node 0 the clock (instance 9), 1 its dial group (1), 2 the
    /// group the dial group places (1), 3 the hands group (2) in it, 4 the ring group (5), 5 the ring's model (1).
    fn clock_run() -> AnimRun {
        let play = |time: i16, timeline: u8, instance: u8, parent: u8, nested: bool| (None, time, TlItem::Play { timeline, instance, parent, nested });
        let with_id = |id: i32, mut c: Clip| {
            c.id = Some(id);
            c
        };
        let off = clip_with("off", 0, vec![], vec![play(0, 7, 1, 0, false), play(0, 3, 5, 0, false)]);
        let on = clip_with("on", 100, vec![], vec![play(0, 8, 1, 0, false), play(60, 5, 2, 1, true)]);
        let stop = clip_with("stop", 0, vec![], vec![play(0, 6, 2, 1, true)]);
        let mut ring = clip_with("ring", 250, vec![], vec![play(0, 2, 5, 0, false)]);
        let key = |time: f32, value: f32| FKey { time, value, tan_in: 0.0, tan_out: 0.0 };
        // the ring (instance 5 of the clock, placed at z 12): Y 20 -> 0 over 240 frames, z 12 throughout
        let curves = vec![FCurve { channel: 0x41, keys: vec![key(0.0, 20.0), key(240.0, 0.0)] }, FCurve { channel: 0x42, keys: vec![key(0.0, 12.0)] }];
        ring.actors.push(ActorClip { slot: 102, target: Some(5), curves: curves.clone(), sets: vec![CurveSet { start: 0, length: 241, curves }], items: vec![] });
        let mut clock = group(9, vec![off, on, stop, ring], vec![], 0, &[]);
        clock.sg.as_mut().unwrap().default_clip = Some(0);
        let sub = |parent: usize, id: u32, clips: Vec<Clip>| {
            let mut g = group(id, clips, vec![], 0, &[]);
            g.parent = Some(parent);
            g
        };
        let dial = sub(
            0,
            1,
            vec![
                with_id(7, clip_with("clock0_hide", 0, vec![], vec![(Some(1), 0, TlItem::Show { visible: false, children: true })])),
                with_id(8, clip_with("clock0_ani_s", 0, vec![], vec![(Some(1), 0, TlItem::Show { visible: false, children: true }), (Some(1), 0, TlItem::Fade { frames: 60, show: true })])),
            ],
        );
        let hands = sub(2, 2, vec![with_id(5, clip_with("hand1_loop", 60, vec![spin_curve()], vec![])), with_id(6, clip_with("hand1_stop", 0, vec![], vec![(None, 0, TlItem::Stop { timeline: 5, instance: 0, parent: 0, nested: false })]))]);
        let gear = sub(
            0,
            5,
            vec![
                with_id(2, clip_with("gear0_show", 0, vec![], vec![(Some(1), 0, TlItem::Show { visible: true, children: true })])),
                with_id(3, clip_with("gear0_hide", 0, vec![], vec![(Some(1), 0, TlItem::Show { visible: false, children: true })])),
            ],
        );
        let mut r = run_of(vec![clock, dial, sub(1, 1, vec![]), hands, gear, child(4, 1, true)], false);
        r.base[4] = Transform::from_xyz(0.0, 0.0, 12.0);
        r
    }

    /// `C082`: the clock's default timeline hides the dial and the ring through their own timelines; the order that starts
    /// the clock shows the dial at once and the hands 2 s later; the stop leaves the hands where they are.
    #[test]
    fn a_timeline_plays_the_timelines_of_nested_groups() {
        let mut r = clock_run();
        assert_eq!(r.pose_defaults(9, 0.0), 1);
        r.advance(0.0);
        assert!(r.hidden[2] && r.hidden[5], "dial and ring hidden by the default timeline: {:?}", r.hidden);
        assert_eq!(r.set_order(9, 0b010, 10.0, Some(0.0)), 1);
        r.advance(10.0);
        assert!(!r.hidden[2], "clock0_ani_s: hidden then faded in");
        assert!(!r.deltas(11.0).contains_key(&3), "the hands wait for frame 60");
        r.advance(12.5);
        // 0.5 s into the hands' loop (begun at 12.0, the item's own time): a quarter turn from its first frame
        let q = |r: &AnimRun, now: f64| r.deltas(now)[&3].rotation;
        assert!((q(&r, 12.5).angle_between(q(&r, 12.0)) - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
        // stopped at 12.5: the pose stays
        assert_eq!(r.set_order(9, 0b100, 12.5, Some(0.0)), 1);
        r.advance(12.5);
        assert!(q(&r, 20.0).angle_between(q(&r, 12.5)) < 1e-3);
    }

    /// The ring's curves are its transform in the clock (z 12 is its own placement, not 12 more), and the timeline that
    /// lowers it shows it; a late start finds it where the sim clock says.
    #[test]
    fn the_ring_is_shown_and_lowered_in_its_group_frame() {
        let mut r = clock_run();
        r.pose_defaults(9, 0.0);
        r.advance(0.0);
        assert!(r.hidden[5]);
        // the order came 4 s ago (a seek, a late start)
        assert_eq!(r.set_order(9, 0b1000, 100.0, Some(4.0)), 1);
        r.advance(100.0);
        assert!(!r.hidden[5], "gear0_show fired");
        let at = |r: &AnimRun, now: f64| r.base[4].mul_transform(r.deltas(now)[&4]).translation;
        assert!(at(&r, 100.0).distance(Vec3::new(0.0, 10.0, 12.0)) < 1e-3, "{:?}", at(&r, 100.0));
        assert!(at(&r, 104.0).distance(Vec3::new(0.0, 0.0, 12.0)) < 1e-3);
        assert!(at(&r, 200.0).distance(Vec3::new(0.0, 0.0, 12.0)) < 1e-3, "held on its last frame");
    }

    /// The rule of docs/tech/vfx-in-fight.md section 4: the decor after a jump (forward over several orders, or back to a run
    /// built again at that instant) is the decor of the run that played through to the same instant: the level effects the
    /// timelines switched with their start and the records fired on them, the timelines playing, the controllers' angle, the
    /// transforms. An order of an earlier phase is posed in all three; a time stop in the middle is crossed.
    #[test]
    fn a_jump_leaves_the_decor_as_playing_through_does() {
        use super::super::orders::{MapOrder, Orders, Scheduled, Target};
        let build = || {
            // group 9, child 1 = the effect, child 6 = the turning object
            let start = clip_with("start", 90, vec![spin_curve()], vec![(Some(1), 0, TlItem::VfxStart { arg: 0, flag: 0 })]);
            let fire = clip_with("fire", 60, vec![], vec![(Some(1), 30, TlItem::VfxStop { arg: 2 })]);
            let end = clip_with("end", 30, vec![], vec![(Some(1), 15, TlItem::VfxStop { arg: 1 })]);
            let mut r = run_of(vec![group(9, vec![start, fire, end], vec![rot(120.0, 0.0)], 1, &[1]), child(0, 1, true), child(0, 6, true)], false);
            r.last_now = Some(0.0);
            r
        };
        let sched = |phase, tick, flag| Scheduled { phase, tick, order: MapOrder { target: Target::Index(1), state: 0, flag } };
        let o = Orders {
            managed: [(1u8, 9u32)].into_iter().collect(),
            // phase 0: bit 2 posed; phase 1: the effect starts (tick 100), a record is fired on it (400), it stops (1100), starts again (1300)
            list: vec![sched(0, 10, 0b100), sched(1, 100, 0b001), sched(1, 400, 0b011), sched(1, 1100, 0b110), sched(1, 1300, 0b001)],
            ..Default::default()
        };
        let stops = vec![stop(700, 800)];
        let held = |t: f64| xivsim_sim_core::world::held_clock(&stops, 1, t);
        let clocks = |tick: u64| {
            let t = tick as f64 / 60.0;
            Clocks { sim: t, held: held(t) }
        };
        let step = |r: &mut AnimRun, tick: u64| {
            r.stops = stops.clone();
            let c = clocks(tick);
            assert_eq!(r.sync_orders(&o, 1, tick, c.sim), Synced::Ok);
            r.advance_in(c);
        };
        for target in [450_u64, 1000, 1250, 1500, 2400] {
            // played through, one tick at a time
            let mut played = build();
            for tick in 0..=target {
                step(&mut played, tick);
            }
            // forward jump: a run that was at 200, then lands on the target
            let mut forward = build();
            for tick in (0..=200).step_by(7) {
                step(&mut forward, tick);
            }
            step(&mut forward, target);
            // a run built again at the target (a jump back)
            let mut back = build();
            step(&mut back, target);
            let c = clocks(target);
            for (what, r) in [("forward", &forward), ("back", &back)] {
                assert_eq!(r.dump(), played.dump(), "{what} jump to tick {target}");
                assert_eq!(r.vfx, played.vfx, "{what} {target}");
                assert_eq!(r.vfx_since, played.vfx_since, "{what} {target}");
                assert_eq!(r.vfx_fired, played.vfx_fired, "{what} {target}");
                assert_eq!(r.vfx_fired_at, played.vfx_fired_at, "{what} {target}");
                let (a, b) = (r.deltas_in(c), played.deltas_in(c));
                assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>(), "{what} {target}");
                for (k, t) in &a {
                    assert!(t.rotation.angle_between(b[k].rotation) < 1e-3 && t.translation.distance(b[k].translation) < 1e-3, "{what} {target}: node {k}");
                }
            }
        }
        // the data the check stands on: the effect started at 100 / 1300 (timeline frame 0), the record fired at 400 + frame 30
        let mut r = build();
        step(&mut r, 1250);
        let key: VfxKey = ("boss".to_string(), vec![9], 1);
        assert_eq!(r.vfx.get(&key), Some(&false), "stopped at 1100 + frame 15");
        step(&mut r, 1500);
        assert_eq!(r.vfx.get(&key), Some(&true));
        // (dated on the clock the timeline runs on: the held one, 100 ticks behind after the stop)
        assert!((r.vfx_since[&key].at - held(1300.0 / 60.0)).abs() < 1e-6 && r.vfx_since[&key].restart, "{:?}", r.vfx_since);
    }
}
