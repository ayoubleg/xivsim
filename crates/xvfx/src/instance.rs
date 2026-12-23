//! One playing effect: scheduler, timeline items, clips, binders, the emitter / particle tree and its per-frame step.
//!
//! Port of `xiv_vfx_instance.gd` (strict path: `setup`, `_length`, `ends_by_itself`, `_emitter_holds`, `_init_spawns`,
//! `_spawn_by_trigger`, `release`, `_kill_all`, `_do_clip`, `_respawn_trigger`, `_step_fades`, `_process_body`,
//! `_update_bound`, `_apply_bind_point_n`, `_restart`, `_root_scale`) and of the tree-driving parts of
//! `xiv_vfx_emitter.gd` (`setup` -> `_d1_init`, `_process_legacy`, `_d1_tick`, `_d1_timers_step`, `_d1_wrapper`,
//! `_d1_shape`, `_d1_spawn`, `_spawn_particle`, `_spawn_child`, `_end_step`). Units: time/1403bb3f0 (timeline spawns),
//! time/1403be1e0 (clips), time/1403ae820 (fade API), time/1408ccf00 (scheduler life), binder/1403c19d0 (Point binder
//! N * A), binder/1403bf020 (root scale), spawn/D1..D3.
//!
//! The active roots are fixed at the start of each timeline step. Each root then walks the live
//! child list in creation order, including children appended in that pass (1403ae820, slot 13).
//! This order determines global RNG consumption. Deletions wait for [`EffectInstance::end_frame`].

use crate::def::{BinderDef, EffectDef};
use crate::draw::{DrawItem, DrawList, UvState};
use crate::emitter::{bump_counter, child_life, spawn_shape, ChildSpawn, EmitterInst, ShapeSample, TopLevel, CHILD_CAP, FOREVER};
use crate::kinds::{geom, prvt, Camera};
use crate::math::{engine_mode, root_matrix_r, Basis, Vec3, Xform};
use crate::particle::{GeomIn, ParentFrame, ParticleInst, ParticleKind, Space};
use crate::rng::{rtrg_index, Rng};
use crate::FPS;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Frames standing for "never ends by itself" (instance.gd:330 `ENDLESS`).
pub const ENDLESS: f64 = 1.0e9;

/// What the host gives when it starts an effect (instance.gd:7 `opts`).
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnParams {
    /// Placement of the effect in the world, engine space (the holder node of the sim: position + orientation).
    pub host: Xform,
    /// Host matrix diagonal `M` of the root (`opts.scale3`, else the uniform `opts.scale`; instance.gd:78).
    pub scale: [f64; 3],
    /// `opts.actor_scale` (binder bTSc) and `opts.height_factor` (bVSc), 1 by default (instance.gd:187-189).
    pub actor_scale: f64,
    pub height_factor: f64,
    /// `opts.loop`: restart the run at its end.
    pub looping: bool,
    /// `opts.duration` in seconds, -1 = the end of one run.
    pub duration: f64,
    /// The actor the effect belongs to (`opts.bind_pts` of the caster, xiv_vfx_player.gd:1541 `_host_opts`): its bind
    /// points feed the Caster ByName binders (BPTP 3) and the start frame of Linear binders. The host refreshes it every
    /// frame (animated bones). `None` = no actor: ByName binders stay where the host put the effect.
    pub caster: Option<ActorFrame>,
    /// `opts.target` + `opts.target_bind_pts` (xiv_vfx_player.gd:1781): Target binders (BPT 1) follow it, Linear binders
    /// end on it. Refreshed by the host every frame.
    pub target: Option<ActorFrame>,
    /// World height (engine space) of the floor a FitGround particle (PICd raw 4/5/6/7/9) is put on. The game casts a
    /// ray against the level collision (particle/1403e7180); the host gives the floor height instead (collision not
    /// read). 0 by default.
    pub ground_y: f32,
}

impl Default for SpawnParams {
    fn default() -> Self {
        SpawnParams {
            host: Xform::IDENTITY,
            scale: [1.0; 3],
            actor_scale: 1.0,
            height_factor: 1.0,
            looping: false,
            duration: -1.0,
            caster: None,
            target: None,
            ground_y: 0.0,
        }
    }
}

/// A host actor as the binders read it, in engine space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActorFrame {
    /// The actor's feet on the floor, its forward along +Z, no scale (xiv_vfx_player.gd:1478 `_ground_of`: "root" is the
    /// actor's feet on the ground whatever the node's own origin).
    pub root: Xform,
    /// EID bind points resolved by the host (unit binder/bind_point_by_id_eid): record id -> world frame of the record
    /// (bone frame x record offset). A record whose bone the host cannot give is the root frame.
    pub points: Vec<(i32, Xform)>,
}

impl ActorFrame {
    /// Record `id`, else record 0x2e (46), the engine's fallback (xiv_vfx_player.gd:1724), else `None`.
    pub fn point(&self, id: i32) -> Option<Xform> {
        self.points
            .iter()
            .find(|(i, _)| *i == id)
            .or_else(|| self.points.iter().find(|(i, _)| *i == 46))
            .map(|(_, x)| *x)
    }
}

/// A node of the tree.
#[derive(Debug)]
pub enum Node {
    Emitter(EmitterInst),
    Particle(ParticleInst),
}

#[derive(Debug)]
pub struct Slot {
    pub node: Node,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// `queue_free` called: deleted at the end of the frame.
    pub queued: bool,
    /// Creation serial (registration order).
    pub serial: u64,
    /// The top-level emitter above (itself for a top-level emitter): its node transform is the binder matrix.
    pub top: usize,
}

/// A timeline spawn (instance.gd:346): one per enabled Scheduler item (kind 0) plus the trigger spawns (kind 1).
#[derive(Clone, Debug)]
pub struct TlSpawn {
    pub kind: i32,
    pub idx: i64,
    pub tl: i64,
    pub start: f64,
    pub ems: Vec<usize>,
    pub dead: bool,
    /// Per timeline item: already started.
    pub started: Vec<bool>,
}

#[derive(Clone, Debug)]
struct Fade {
    sp: usize,
    timer: f64,
    dur: f64,
    mode: i32,
}

#[derive(Clone, Debug)]
struct ClipEnd {
    at: f64,
    kill: bool,
}

#[derive(Clone, Debug)]
struct Bound {
    em: usize,
    binder: usize,
    t0: f64,
}

/// Particle types by `PrVT` (the hook the type stage fills). Unknown types use [`crate::particle::BaseKind`].
pub trait KindRegistry {
    fn kind(&self, prvt: i32) -> &dyn ParticleKind;
}

/// One playing effect.
#[derive(Debug)]
pub struct EffectInstance {
    pub id: u64,
    /// Registration order for the owner sort. A level placement can be registered
    /// before the weather starts its scheduler. The runtime handle stays unique.
    pub owner_serial: u64,
    pub def: Arc<EffectDef>,
    pub params: SpawnParams,
    /// Host RGB multiplier (14038f910). Particle curves still control the base colour.
    pub color_multiplier: [f32; 3],
    /// Frames of the current run.
    pub t: f64,
    pub speed: f64,
    elapsed: f64,
    pub run_length: f64,
    /// Storage addresses are valid only until the node is freed at end of frame.
    /// Use Slot::serial for the identity of a node across successive frames.
    pub slots: Vec<Option<Slot>>,
    free: Vec<usize>,
    pending_free: Vec<usize>,
    /// Stable registration order even when slot addresses are recycled.
    particles: Vec<usize>,
    pub roots: Vec<usize>,
    pub spawns: Vec<TlSpawn>,
    fades: Vec<Fade>,
    clip_ends: Vec<ClipEnd>,
    bound: Vec<Bound>,
    target_point_follow_through_cutoff: bool,
    /// Emitters detached by a closed binder (CoUF over): their node world matrix is kept (instance.gd:757-761).
    frozen: BTreeMap<usize, Xform>,
    /// Top-level emitters placed in WORLD space this frame by a Target binder (instance.gd:787 `_follow_target`: the
    /// emitter is top level and ignores the instance transform).
    placed: BTreeMap<usize, Xform>,
    /// Linear binder end points of a top-level emitter this frame, engine world space (instance.gd:864 `xvfx_linear`:
    /// start with its PrpS offset, final matrix translation), read by the Polyline connect-target path.
    pub linear_pts: BTreeMap<usize, (Vec3, Vec3)>,
    /// PrpG goal latched when its CoUF is over (instance.gd:844-848), per emitter.
    goal_latch: BTreeMap<usize, Vec3>,
    /// Binder of each top-level emitter (the Polyline reads its raw bTSc as `anchor`, mesh_particle.gd:1577).
    top_binder: BTreeMap<usize, usize>,
    /// A ULLP clip ended the loops of the whole subtree (instance.gd:441-445).
    pub loops_ended: bool,
    /// The instance itself was freed (queue_free).
    pub queued: bool,
    pub born: u64,
    /// Host calls that start a timeline outside a step (`fire_trigger`, `release`): [`crate::Runtime::revision`] reads it.
    edits: u64,
    next_serial: u64,
    /// Root matrix (time/1403b1350) and the header root scale |RvS| (instance.gd:79-90).
    pub root: Xform,
    rvs_abs: [f64; 3],
    /// Draw-list diagnostics of the last frame: nodes in the tree.
    pub stats: Stats,
    /// Per particle definition: particle nodes created so far, and how many of them `setup` hid (diagnostics).
    pub created: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub emitters: usize,
    pub particles: usize,
}

/// The step context shared by every node of one frame.
pub struct Ctx<'a> {
    pub rng: &'a mut Rng,
    pub kinds: &'a dyn KindRegistry,
    /// Frame time in seconds.
    pub delta: f64,
    /// The view camera in engine world space (emitter billboards RBDT 4/5/6/8/9 and RoTp, xiv_vfx_emitter.gd:662
    /// `_camera_frame`); `None` = the identity frame (no camera given to the runtime).
    pub cam: Option<Camera>,
}

impl EffectInstance {
    /// `setup` (instance.gd:62-106), strict: no per-effect override, root matrix from the header and the host scale.
    pub fn new(id: u64, def: Arc<EffectDef>, params: SpawnParams, frame: u64) -> EffectInstance {
        let m = root_matrix_r(def.rvs, def.rvp, def.rvr, params.scale);
        let root = Xform::from_engine(&m);
        let rvs_abs = [def.rvs[0].abs(), def.rvs[1].abs(), def.rvs[2].abs()];
        let created = vec![(0, 0); def.particles.len()];
        let mut inst = EffectInstance {
            created,
            id,
            owner_serial: id,
            def,
            params,
            color_multiplier: [1.0; 3],
            t: 0.0,
            speed: 1.0,
            elapsed: 0.0,
            run_length: 0.0,
            slots: Vec::new(),
            free: Vec::new(),
            pending_free: Vec::new(),
            particles: Vec::new(),
            roots: Vec::new(),
            spawns: Vec::new(),
            fades: Vec::new(),
            clip_ends: Vec::new(),
            bound: Vec::new(),
            target_point_follow_through_cutoff: false,
            frozen: BTreeMap::new(),
            placed: BTreeMap::new(),
            linear_pts: BTreeMap::new(),
            goal_latch: BTreeMap::new(),
            top_binder: BTreeMap::new(),
            loops_ended: false,
            queued: false,
            born: frame,
            edits: 0,
            next_serial: 0,
            root,
            rvs_abs,
            stats: Stats::default(),
        };
        inst.run_length = inst.length();
        inst.init_spawns();
        inst
    }

    /// Keep Target Point emitters following their actor past the authored CoUF cutoff.
    /// The override is off by default. Set it before stepping the effect.
    pub fn set_target_point_follow_through_cutoff(&mut self, enabled: bool) {
        self.target_point_follow_through_cutoff = enabled;
    }

    fn scheduler_items(&self) -> Vec<(i64, f64, i64)> {
        // instance.gd:333: enabled items of scheduler 0 as (timeline, start, item index)
        let Some(s) = self.def.file.schedulers.first() else { return Vec::new() };
        s.items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.enabled)
            .map(|(k, it)| (i64::from(it.timeline), f64::from(it.start), k as i64))
            .collect()
    }

    /// `_emitter_holds` (instance.gd:161): the emitter or a child emitter creates a particle with Life -1.
    fn emitter_holds(&self, ei: i64, depth: i32) -> bool {
        let d = &self.def;
        if ei < 0 || ei as usize >= d.emitters.len() || depth > 6 {
            return false;
        }
        let ed = &d.emitters[ei as usize];
        for it in ed.items.iter().filter(|i| !i.is_emitter) {
            if it.target >= 0 && (it.target as usize) < d.particles.len() && d.particles[it.target as usize].life < 0.0 && it.active {
                return true;
            }
        }
        ed.items.iter().filter(|i| i.is_emitter).any(|it| self.emitter_holds(it.target, depth + 1))
    }

    /// A trigger, an unbounded timeline item or an infinite particle can keep an effect alive.
    /// EdTm is relative to the timeline, like StTm, and is not an extra duration after StTm.
    fn length(&self) -> f64 {
        let d = &self.def;
        if let Some(s) = d.file.schedulers.first() {
            if s.triggers.iter().any(|tr| tr.timeline != -1) {
                return ENDLESS;
            }
        }
        let mut longest: f64 = 0.0;
        for (tl, start, _) in self.scheduler_items() {
            if tl < 0 || tl as usize >= d.file.timelines.len() {
                continue;
            }
            for it in d.file.timelines[tl as usize].items.iter().filter(|it| it.enabled) {
                let e = i64::from(it.emitter);
                if it.end < 0 || (e >= 0 && self.emitter_holds(e, 0)) {
                    return ENDLESS;
                }
                longest = longest.max(start + f64::from(it.end.max(it.start)));
            }
        }
        longest
    }

    /// `ends_by_itself` (instance.gd:142, H63): a scheduler-started timeline holds an END clip, or a KILL clip whose
    /// float +0x10 is negative.
    pub fn ends_by_itself(&self) -> bool {
        let d = &self.def;
        for (tl, _, _) in self.scheduler_items() {
            if tl < 0 || tl as usize >= d.file.timelines.len() {
                continue;
            }
            let t = &d.file.timelines[tl as usize];
            for it in &t.items {
                let cn = it.clip;
                if !it.enabled || it.emitter >= 0 || it.effector >= 0 || cn < 0 || cn as usize >= t.clips.len() {
                    continue;
                }
                let c = &t.clips[cn as usize];
                let fl = c.floats();
                if c.tag == "END " || (c.tag == "KILL" && fl.len() > 4 && fl[4] < 0.0) {
                    return true;
                }
            }
        }
        false
    }

    fn new_spawn(&self, kind: i32, idx: i64, tl: i64, start: f64) -> TlSpawn {
        let n = if tl >= 0 { self.def.file.timelines.get(tl as usize).map(|t| t.items.len()).unwrap_or(0) } else { 0 };
        TlSpawn { kind, idx, tl, start, ems: Vec::new(), dead: false, started: vec![false; n] }
    }

    /// `_init_spawns` (instance.gd:348).
    fn init_spawns(&mut self) {
        self.spawns.clear();
        self.fades.clear();
        for (tl, start, idx) in self.scheduler_items() {
            let s = self.new_spawn(0, idx, tl, start);
            self.spawns.push(s);
        }
    }

    /// `_spawn_by_trigger` (instance.gd:357): a spawn of the timeline of trigger record `trig`, starting now.
    fn spawn_by_trigger(&mut self, trig: i64) {
        let Some(s) = self.def.file.schedulers.first() else { return };
        if trig < 0 || trig as usize >= s.triggers.len() {
            return;
        }
        let tl = i64::from(s.triggers[trig as usize].timeline);
        if tl < 0 {
            return;
        }
        let sp = self.new_spawn(1, trig, tl, self.t);
        self.spawns.push(sp);
    }

    /// How many times the host started a timeline by hand (`fire_trigger`, `release`).
    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// Host `FireTrigger(n + 1)` = trigger record `n` (time/1408ccf00, xiv_vfx_decor.gd `_spawn_by_trigger`): starts that
    /// record's timeline now. Used by hosts that start an effect whose scheduler has no item (a level effect driven by
    /// its shared group's timeline). Returns false when the record does not exist or names no timeline.
    pub fn fire_trigger(&mut self, record: i64) -> bool {
        let ok = self.def.file.schedulers.first().and_then(|s| s.triggers.get(usize::try_from(record).ok()?)).is_some_and(|t| t.timeline >= 0);
        self.edits += 1;
        if ok {
            self.spawn_by_trigger(record);
        }
        ok
    }

    /// `release` (instance.gd:374): host release = fire trigger record 0; an effect without trigger records is freed.
    /// Returns true when the trigger fired.
    pub fn release(&mut self) -> bool {
        let fires = self.def.file.schedulers.first().map(|s| s.triggers.first().map(|t| t.timeline >= 0).unwrap_or(false)).unwrap_or(false);
        self.edits += 1;
        if !fires {
            self.queued = true;
            return false;
        }
        self.params.looping = false;
        self.params.duration = -1.0;
        self.run_length = ENDLESS;
        self.spawn_by_trigger(0);
        true
    }

    // ---------------------------------------------------------------- tree helpers

    fn add_slot(&mut self, parent: Option<usize>, node: Node) -> usize {
        let id = self.free.pop().unwrap_or_else(|| {
            self.slots.push(None);
            self.slots.len() - 1
        });
        let top = match (&node, parent) {
            (Node::Emitter(_), None) => id,
            (_, Some(p)) => self.slots[p].as_ref().map(|s| s.top).unwrap_or(id),
            (_, None) => id,
        };
        self.next_serial += 1;
        match node {
            Node::Emitter(_) => self.stats.emitters += 1,
            Node::Particle(_) => {
                self.stats.particles += 1;
                self.particles.push(id);
            }
        }
        self.slots[id] = Some(Slot { node, parent, children: Vec::new(), queued: false, serial: self.next_serial, top });
        match parent {
            Some(p) => {
                if let Some(s) = self.slots[p].as_mut() {
                    s.children.push(id);
                }
            }
            None => self.roots.push(id),
        }
        id
    }

    fn em(&mut self, id: usize) -> &mut EmitterInst {
        match self.slots[id].as_mut().map(|s| &mut s.node) {
            Some(Node::Emitter(e)) => e,
            _ => panic!("node {id} is not a live emitter"),
        }
    }

    fn em_ref(&self, id: usize) -> Option<&EmitterInst> {
        match self.slots.get(id)?.as_ref().map(|s| &s.node) {
            Some(Node::Emitter(e)) => Some(e),
            _ => None,
        }
    }

    fn child_count(&self, id: usize) -> usize {
        self.slots[id].as_ref().map(|s| s.children.len()).unwrap_or(0)
    }

    /// `queue_free` of a node (its subtree goes with it at the end of the frame).
    fn queue_free(&mut self, id: usize) {
        if let Some(s) = self.slots[id].as_mut() {
            if !s.queued {
                s.queued = true;
                self.pending_free.push(id);
            }
        }
    }

    /// The tree pass of one frame, the game's order (time/1403ae820 slot 13 `1403b0520`): a node advances, THEN walks its
    /// child list from the head, reading `next` as it goes, so a child its own advance just appended (an emitter's new
    /// particle or sub-emitter) is advanced in this same pass. `roots` = the top-level emitters that existed before the
    /// instance's timeline step: the timeline creates its emitters in slot 14, after slot 13, so they are first advanced
    /// on the next tick.
    pub fn process_tree(&mut self, roots: &[usize], cx: &mut Ctx) {
        for &r in roots {
            self.process_subtree(r, cx);
        }
    }

    /// Timeline updates only append roots. Deletion waits for end_frame, so
    /// the original prefix is a snapshot without cloning a Vec per effect.
    pub(crate) fn advance(&mut self, cx: &mut Ctx) {
        let n = self.roots.len();
        self.process(cx);
        for i in 0..n {
            self.process_subtree(self.roots[i], cx);
        }
    }

    fn process_subtree(&mut self, id: usize, cx: &mut Ctx) {
        let is_emitter = match self.slots.get(id).and_then(|s| s.as_ref()).map(|s| &s.node) {
            Some(Node::Emitter(_)) => true,
            Some(Node::Particle(_)) => false,
            None => return,
        };
        if is_emitter {
            self.process_emitter(id, cx);
        } else {
            self.process_particle(id, cx);
        }
        let mut i = 0;
        while let Some(c) = self.slots.get(id).and_then(|s| s.as_ref()).and_then(|s| s.children.get(i).copied()) {
            self.process_subtree(c, cx);
            i += 1;
        }
    }

    /// Release queued subtrees after the live traversal.
    pub fn end_frame(&mut self) {
        if self.pending_free.is_empty() {
            return;
        }
        let root_count = self.roots.len();
        while let Some(id) = self.pending_free.pop() {
            self.delete_subtree(id);
        }
        // No allocation is possible during deletion. Purge every surviving
        // reference now, before the next timeline can claim a freed slot.
        self.particles.retain(|&id| self.slots[id].is_some());
        if self.roots.len() != root_count {
            self.bound.retain(|b| self.slots[b.em].is_some());
            for spawn in &mut self.spawns {
                spawn.ems.retain(|&id| self.slots[id].is_some());
            }
        }
        debug_assert_eq!(self.stats.particles, self.particles.len());
    }

    fn delete_subtree(&mut self, id: usize) {
        let Some(s) = self.slots[id].take() else { return };
        self.free.push(id);
        match s.node {
            Node::Particle(_) => self.stats.particles -= 1,
            Node::Emitter(_) => self.stats.emitters -= 1,
        }
        match s.parent {
            Some(p) => {
                if let Some(ps) = self.slots[p].as_mut() {
                    ps.children.retain(|c| *c != id);
                }
            }
            None => self.roots.retain(|c| *c != id),
        }
        for c in s.children {
            self.delete_subtree(c);
        }
        self.frozen.remove(&id);
        self.placed.remove(&id);
        self.linear_pts.remove(&id);
        self.goal_latch.remove(&id);
        self.top_binder.remove(&id);
    }

    /// True when no node is left (`get_child_count() == 0` of the instance).
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    // ---------------------------------------------------------------- instance step

    /// `_kill_all` (instance.gd:391): every child and the instance itself freed, no fade.
    fn kill_all(&mut self) {
        for r in self.roots.clone() {
            self.queue_free(r);
        }
        self.queued = true;
    }

    /// `_restart` (instance.gd:896).
    fn restart(&mut self) {
        self.t = 0.0;
        self.clip_ends.clear();
        self.init_spawns();
        for r in self.roots.clone() {
            self.queue_free(r);
        }
    }

    /// `_root_scale` (instance.gd:185, strict) = `binder_effect_scale` (engine.gd:334, unit binder/1403bf020) with the
    /// actor scale as the row lengths and flag40 false.
    fn root_scale(&self, b: &BinderDef) -> Vec3 {
        let a = self.params.actor_scale as f32;
        binder_effect_scale(Vec3::new(a, a, a), b.b_tsc, b.b_vsc, b.b_vsd, f64::from(b.b_vsb), false, self.params.height_factor)
    }

    /// `_pos_world` (instance.gd:245): the binder Pos offset is in yalm, the root carries RvS: divide it back out.
    fn pos_world(&self, p: [f64; 3]) -> Vec3 {
        Vec3::new(
            p[0] as f32 / (self.rvs_abs[0] as f32).max(1e-6),
            p[1] as f32 / (self.rvs_abs[1] as f32).max(1e-6),
            p[2] as f32 / (self.rvs_abs[2] as f32).max(1e-6),
        )
    }

    /// The instance's world frame: host x root, the host without its
    /// rotation for an emitter on world axes (instance.gd:622-625).
    fn instance_frame(&self, world_axes: bool) -> Xform {
        let host = if world_axes { Xform::new(Basis::IDENTITY, self.params.host.origin) } else { self.params.host };
        host.mul(&self.root)
    }

    /// `_apply_bind_point_n` (instance.gd:252, unit binder/1403c19d0 N * A and binder/bind_point_by_id_eid).
    /// - A Point binder (Caster, or Target with no target actor) whose bind-point type is not ByName sets the emitter node
    ///   translation to its PrpS Pos curve (N * A with A = the effect frame).
    /// - A Caster ByName binder (BPTP 3) sits at the caster's bind-point record (host [`ActorFrame`]): node = instance
    ///   frame^-1 x record frame, its rotation kept only with bFTO, plus the Pos curve turned by that rotation. Without a
    ///   caster actor (or a record) the node is left as is (instance.gd:270-272).
    fn apply_bind_point(&mut self, em: usize, b: usize, age: f64, with_pos: bool, rng: &mut Rng) {
        let bd = self.def.binders[b].clone();
        let caster = bd.bind_point == 0;
        let tgt_pt = bd.is_target() && self.params.target.is_none();
        if (bd.target_point != 3 || !caster) && with_pos && bd.is_point() && (caster || tgt_pt) {
            let po = bd.pos_s.eval(age, age, 0.0, [0, 0, 0], rng);
            let p = self.pos_world(po);
            let e = self.em(em);
            e.node = Xform::new(e.node.basis, p);
            return;
        }
        if bd.target_point != 3 || !caster {
            return;
        }
        let Some(wt) = self.params.caster.as_ref().and_then(|c| c.point(bd.bind_id)) else { return };
        let world_axes = self.em_ref(em).map(|e| e.world_axes).unwrap_or(false);
        let lt = self.instance_frame(world_axes).affine_inverse().mul(&wt);
        let rot = if bd.b_fto { lt.basis.orthonormalized() } else { Basis::IDENTITY };
        let mut org = lt.origin;
        if with_pos && bd.is_point() {
            let po = bd.pos_s.eval(age, age, 0.0, [0, 0, 0], rng);
            org = org + rot.xform(self.pos_world(po));
        }
        self.em(em).node = Xform::new(rot, org);
    }

    /// `_follow_target` (instance.gd:787) for one emitter bound to a Target Point binder while a target exists: world
    /// frame = diag(|instance scale|) at the target's feet, or at its bind-point record (BPTP 3), plus the Pos curve in
    /// the instance's scale (H29, unit binder/1403c19d0).
    fn follow_target(&mut self, em: usize, b: usize, age: f64, rng: &mut Rng) {
        let bd = self.def.binders[b].clone();
        let Some(tg) = self.params.target.clone() else { return };
        let inst = self.instance_frame(false);
        let gs = Vec3::new(inst.basis.column(0).length(), inst.basis.column(1).length(), inst.basis.column(2).length());
        let mut org = Vec3::new(tg.root.origin.x, tg.root.origin.y, tg.root.origin.z);
        if bd.target_point == 3 {
            if let Some(p) = tg.point(bd.bind_id) {
                org = p.origin;
            }
        }
        if bd.is_point() {
            let po = bd.pos_s.eval(age, age, 0.0, [0, 0, 0], rng);
            org = org + Basis::from_scale(gs).xform(self.pos_world(po));
        }
        self.placed.insert(em, Xform::new(Basis::from_scale(gs), org));
    }

    /// `_follow_linear_eng` (instance.gd:819, unit binder/1403c2d40) for one emitter on a Linear / LinearAdjust binder:
    /// start frame = the caster's binder frame (`apply_bind_point` without Pos), goal = the target's feet or its PrpG
    /// record (BPTP 3), latched once PrpG CoUF is over; t = COF(age); `linear_matrix` gives the node frame (instance
    /// space). The two connect-target points go to [`EffectInstance::linear_pts`] in world space.
    fn follow_linear(&mut self, em: usize, b: usize, age: f64, rng: &mut Rng) {
        let bd = self.def.binders[b].clone();
        let Some(tg) = self.params.target.clone() else { return };
        self.em(em).node = Xform::IDENTITY;
        self.apply_bind_point(em, b, 0.0, false, rng);
        let st = self.em_ref(em).map(|e| e.node).unwrap_or(Xform::IDENTITY);
        let world_axes = self.em_ref(em).map(|e| e.world_axes).unwrap_or(false);
        let inst = self.instance_frame(world_axes);
        let mut gpos = tg.root.origin;
        if bd.goal_point == 3 {
            if let Some(p) = tg.point(bd.goal_id) {
                gpos = p.origin;
            }
        }
        if bd.couf_g >= 0.0 && age > bd.couf_g {
            if let Some(l) = self.goal_latch.get(&em) {
                gpos = *l;
            }
        } else {
            self.goal_latch.insert(em, gpos);
        }
        let gl = inst.affine_inverse().xform(gpos);
        let tc = bd.cof.eval(age, age, 0, rng);
        let ps = bd.pos_s.eval(age, age, 0.0, [0, 0, 0], rng);
        let pg = bd.pos_g.eval(age, age, 0.0, [0, 0, 0], rng);
        let s12 = st.to_engine().map(f64::from);
        let mut g12 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        g12[9] = f64::from(gl.x);
        g12[10] = f64::from(gl.y);
        g12[11] = f64::from(gl.z);
        let Some(m) = linear_matrix(&s12, &g12, tc, ps, pg, bd.b_stg, bd.kind == 4) else { return };
        let node = Xform::from_engine(&m);
        self.em(em).node = node;
        let start = Vec3::new(
            (s12[9] + s12[0] * ps[0] + s12[3] * ps[1] + s12[6] * ps[2]) as f32,
            (s12[10] + s12[1] * ps[0] + s12[4] * ps[1] + s12[7] * ps[2]) as f32,
            (s12[11] + s12[2] * ps[0] + s12[5] * ps[1] + s12[8] * ps[2]) as f32,
        );
        self.linear_pts.insert(em, (inst.xform(start), inst.xform(node.origin)));
    }

    /// `_process_body` (instance.gd:541, strict, `fast` false). Returns false when the instance ended this frame.
    pub fn process(&mut self, cx: &mut Ctx) {
        let df = cx.delta * FPS * self.speed;
        if self.params.duration >= 0.0 {
            self.elapsed += cx.delta;
            if self.elapsed > self.params.duration {
                self.queued = true;
                return;
            }
        }
        self.t += df;
        // fades
        self.step_fades(df);
        // clip terminate hooks
        let mut i = 0;
        while i < self.clip_ends.len() {
            if self.t >= self.clip_ends[i].at {
                let ce = self.clip_ends.remove(i);
                if ce.kill {
                    self.kill_all();
                    return;
                }
                continue;
            }
            i += 1;
        }
        // timeline spawns (spawns added during the scan run from the next frame)
        let n_spawns = self.spawns.len();
        for si in 0..n_spawns {
            let (tl, dead, sstart) = (self.spawns[si].tl, self.spawns[si].dead, self.spawns[si].start);
            if dead || tl < 0 || tl as usize >= self.def.file.timelines.len() {
                continue;
            }
            let def = self.def.clone();
            let tld = &def.file.timelines[tl as usize];
            for (i, it) in tld.items.iter().enumerate() {
                if self.spawns[si].started[i] || !it.enabled {
                    continue;
                }
                let start = sstart + f64::from(it.start);
                if self.t < start {
                    continue;
                }
                self.spawns[si].started[i] = true;
                let e = it.emitter;
                let cn = it.clip;
                if e < 0 && it.effector < 0 && cn >= 0 {
                    if (cn as usize) < tld.clips.len() {
                        let dur = (f64::from(it.end) - f64::from(it.start)).max(0.0);
                        self.do_clip(&tld.clips[cn as usize], dur, cx.rng);
                        if self.queued {
                            return;
                        }
                    }
                    continue;
                }
                if e >= 0 && (e as usize) < def.emitters.len() {
                    let mut top = TopLevel::default();
                    if it.end >= 0 {
                        top.stop = (f64::from(it.end) - f64::from(it.start)).max(1.0);
                    }
                    let bnd = def.item_binder(tl as usize, i).map(|b| b.index);
                    if let Some(bi) = bnd {
                        let b = &def.binders[bi];
                        top.root_scale = self.root_scale(b);
                        if matches!(b.rot_type, 1..=3) {
                            top.root_rotp = b.rot_type;
                        }
                        if (b.target_point == 1 && !b.b_fto) || !b.b_fto {
                            top.world_axes = true;
                        }
                    }
                    let em = EmitterInst::new(&def.emitters[e as usize], None, top);
                    let id = self.add_slot(None, Node::Emitter(em));
                    self.spawns[si].ems.push(id);
                    self.emitter_setup(id, cx);
                    // EFX.spawn_for (RadialBlur effectors): renderer-side, not in the core
                    if let Some(bi) = bnd {
                        self.apply_bind_point(id, bi, 0.0, true, cx.rng);
                        self.bound.push(Bound { em: id, binder: bi, t0: start });
                        self.top_binder.insert(id, bi);
                    }
                }
            }
        }
        self.update_bound(cx.rng);
        if self.run_length < ENDLESS && self.t >= self.run_length {
            if !self.roots.is_empty() {
                return;
            }
            if self.params.looping {
                self.restart();
            } else if self.params.duration < 0.0 {
                self.queued = true;
            }
        }
    }

    /// `_step_fades` (instance.gd:460), fade factor `EN.fade_factor` (engine.gd:5386, unit time/1403ae820).
    fn step_fades(&mut self, df: f64) {
        let mut keep = Vec::new();
        for mut fd in std::mem::take(&mut self.fades) {
            fd.timer += df;
            let fac = fade_factor(fd.timer, fd.dur, fd.mode);
            for e in self.spawns[fd.sp].ems.clone() {
                if let Some(Some(Slot { node: Node::Emitter(em), .. })) = self.slots.get_mut(e) {
                    em.fade = fac;
                }
            }
            if fd.mode >= 2 && fd.timer > fd.dur {
                self.spawns[fd.sp].dead = true;
                for e in self.spawns[fd.sp].ems.clone() {
                    if self.slots.get(e).map(|s| s.is_some()).unwrap_or(false) {
                        self.queue_free(e);
                    }
                }
                continue;
            }
            keep.push(fd);
        }
        self.fades = keep;
    }

    /// Clip OnAttach (instance.gd:400 `_do_clip`, unit time/1403be1e0).
    fn do_clip(&mut self, clip: &xivsim_xivformats::avfx::Clip, dur: f64, rng: &mut Rng) {
        let ints = &clip.ints;
        if ints.len() < 7 {
            return;
        }
        let fl = clip.floats();
        match clip.tag.as_str() {
            "END " => self.kill_all(),
            "KILL" | "FADI" => {
                let fade_frames = f64::from(ints[0]);
                let mut mode = 1;
                if clip.tag == "KILL" {
                    mode = if fl[5] >= 0.0 { 3 } else { 2 };
                }
                for k in 1..=3 {
                    let v = i64::from(ints[k]);
                    if v == 0 {
                        continue;
                    }
                    let want_kind = if v < 0 { 1 } else { 0 };
                    for si in 0..self.spawns.len() {
                        if self.spawns[si].kind == want_kind && self.spawns[si].idx == v.abs() - 1 {
                            self.fades.push(Fade { sp: si, timer: 0.0, dur: fade_frames, mode });
                        }
                    }
                }
                if clip.tag == "KILL" && fl[4] < 0.0 {
                    self.clip_ends.push(ClipEnd { at: self.t + dur, kill: true });
                }
            }
            "TRG " => self.spawn_by_trigger(i64::from(ints[0])),
            "RTRG" => {
                let r = rng.next();
                self.spawn_by_trigger(rtrg_index(i64::from(ints[0]), i64::from(ints[1]), r));
            }
            "REST" => {
                if fl[4] < 0.0 {
                    for k in 1..=3 {
                        let v = i64::from(ints[k]);
                        if v - 1 >= 0 {
                            self.respawn_trigger(v - 1);
                        }
                    }
                } else {
                    self.restart();
                }
            }
            "ULLP" => self.loops_ended = true,
            _ => {}
        }
    }

    /// `_respawn_trigger` (instance.gd:449, unit 1403bc6e0).
    fn respawn_trigger(&mut self, trig: i64) {
        for si in 0..self.spawns.len() {
            if self.spawns[si].kind == 1 && self.spawns[si].idx == trig && !self.spawns[si].dead {
                self.spawns[si].dead = true;
                for e in self.spawns[si].ems.clone() {
                    if self.slots.get(e).map(|s| s.is_some()).unwrap_or(false) {
                        self.queue_free(e);
                    }
                }
            }
        }
        self.spawn_by_trigger(trig);
    }

    /// `_update_bound` (instance.gd:745, H26): while `CoUF < 0 || age <= CoUF` the binder matrix is recomputed; then
    /// the emitter keeps its last world placement.
    ///
    /// With a target actor (instance.gd:656-665, run before `_update_bound`): Target Point binders place their emitter
    /// in world space (`_follow_target`) and Linear binders rebuild their frame (`_follow_linear_eng`) every frame until
    /// frozen; the Caster path below skips them (instance.gd:754).
    fn update_bound(&mut self, rng: &mut Rng) {
        let has_target = self.params.target.is_some();
        // _follow_target, then _follow_linear_eng (instance.gd:656-661): every live bound emitter, not frozen
        for k in 0..self.bound.len() {
            let b = self.bound[k].clone();
            if self.em_ref(b.em).is_none() || self.frozen.contains_key(&b.em) || !has_target {
                continue;
            }
            let bd = &self.def.binders[b.binder];
            let age = self.t - b.t0;
            if bd.is_target() && bd.is_point() {
                self.follow_target(b.em, b.binder, age, rng);
            } else if matches!(bd.kind, 1 | 4) {
                self.follow_linear(b.em, b.binder, age, rng);
            }
        }
        let mut i = self.bound.len();
        while i > 0 {
            i -= 1;
            let b = self.bound[i].clone();
            if self.em_ref(b.em).is_none() {
                self.bound.remove(i);
                continue;
            }
            let bd = &self.def.binders[b.binder];
            let kind_target = has_target && bd.is_target();
            let linear = has_target && matches!(bd.kind, 1 | 4);
            let couf = bd.couf_s;
            let keep_following = self.target_point_follow_through_cutoff && kind_target && bd.is_point();
            if keep_following || couf < 0.0 || (self.t - b.t0) <= couf {
                if !kind_target && !linear && !self.frozen.contains_key(&b.em) {
                    self.apply_bind_point(b.em, b.binder, self.t - b.t0, true, rng);
                }
            } else {
                let w = self.node_world(b.em);
                self.frozen.insert(b.em, w);
                self.bound.remove(i);
            }
        }
    }

    /// World matrix of a top-level emitter NODE: host x root x binder (or the frozen placement, or the world placement
    /// of a Target binder).
    pub fn node_world(&self, top: usize) -> Xform {
        if let Some(f) = self.frozen.get(&top) {
            return *f;
        }
        if let Some(p) = self.placed.get(&top) {
            return *p;
        }
        let node = self.em_ref(top).map(|e| e.node).unwrap_or(Xform::IDENTITY);
        let world_axes = self.em_ref(top).map(|e| e.world_axes).unwrap_or(false);
        // world axes (binder without bFTO): the root does not take the host's rotation (instance.gd:622-625)
        let host = if world_axes { Xform::new(Basis::IDENTITY, self.params.host.origin) } else { self.params.host };
        host.mul(&self.root).mul(&node)
    }

    /// Two owner-local AVFX point lights for lit models, in shader order. Each
    /// pair is world position in engine space, followed by linear RGB and reach.
    pub fn owner_point_lights(&self) -> [[f32; 4]; 4] {
        self.def.owner_lights.gather(self)
    }

    // ---------------------------------------------------------------- emitters

    fn parent_frame(&self, link: Option<&crate::emitter::EngLink>) -> (Option<(Xform, Vec3, Vec3)>, Vec3) {
        let Some(l) = link else { return (None, Vec3::ZERO) };
        let parent = l.parent.and_then(|p| self.em_ref(p).map(|e| (p, e)));
        let live = parent.map(|(_, e)| (e.m, e.s, e.e));
        // `EN.spawn_offset` (engine.gd:4570): ICbP clear -> spawn position; set -> the parent's live vertex
        let m1 = match parent {
            Some((_, e)) if l.fp => {
                let ed = &self.def.emitters[e.def];
                e.vertex(ed, &self.def.file.models, l.vtx)
            }
            _ => l.spawn_world,
        };
        (live, m1)
    }

    fn emitter_matrix(&mut self, id: usize, cam: Option<&Camera>) {
        let link = self.em_ref(id).and_then(|e| e.eng.clone());
        let (live, m1) = self.parent_frame(link.as_ref());
        let def = self.def.clone();
        let cam_b = cam.and_then(|c| self.emitter_camera_frame(id, c));
        let e = self.em(id);
        let ed = &def.emitters[e.def];
        e.update_matrix(ed, live, m1, cam_b, None);
    }

    /// The billboard base of an emitter whose RBDT (or root RoTp) is a billboard: the same final switch as a particle
    /// (`emitter/1403ccd80` = the structure of `particle/1403e1f00`, apricot_engine.md "Emitter RBDT"): 4 look-at along
    /// the horizontal heading `Cb+0x30` with up Y; 5 the camera orientation; 6 look-at toward the eye with the camera
    /// up; 8 look-at toward `(eye.x, t.y, eye.z)` with up Y; 9 the cross basis of the emitter's own Y row and `t - eye`.
    /// Built in world space ([`crate::kinds::geom::billboard_matrix`] with unit size and no euler: the caller applies
    /// `compose(S, R(E))` in front), then expressed in the space the emitter matrix lives in (the node of its top-level
    /// emitter, orthonormalised). `None` for an emitter that is not a billboard.
    /// ADAPTATION: `t` and the RBDT 9 row are those of the emitter's previous matrix (the switch runs inside the
    /// matrix update here); a child emitter reads its top-level node frame. Before this, cases 6 / 9 were the Godot sim's
    /// `_camera_frame` (6 = 5, 9 = 8) and case 4 looked along the 3-D forward (tilted with the camera pitch).
    fn emitter_camera_frame(&self, id: usize, cam: &Camera) -> Option<Basis> {
        let e = self.em_ref(id)?;
        let ed = &self.def.emitters[e.def];
        let mode = e.eng.as_ref().map(|l| l.mode).unwrap_or(-1);
        let mut bbm = ed.billboard;
        if mode == -1 && e.root_rotp > 0 {
            bbm = if e.root_rotp == 2 { 4 } else { 5 };
        }
        if !matches!(bbm, 4 | 5 | 6 | 8 | 9) {
            return None;
        }
        let top = self.slots[id].as_ref().map(|s| s.top).unwrap_or(id);
        let node = self.node_world(top);
        let to_local = node.basis.orthonormalized().inverse();
        let t = node.xform(e.m.origin);
        let row1 = node.basis.mul(&e.m.basis).column(1);
        let row1 = if row1.length() < 1.0e-6 { Vec3::UP } else { row1 };
        let l = crate::kinds::geom::billboard_matrix(bbm as i32, t, Vec3::ONE, Vec3::ZERO, ed.rot_order, 0, row1, cam);
        Some(to_local.mul(&l.basis).orthonormalized())
    }

    /// `setup` (emitter.gd:96): `_eng_update`, then `_d1_init` (ctor rolls, item timers of kind 1, EMIT(1), EMIT(0)).
    fn emitter_setup(&mut self, id: usize, cx: &mut Ctx) {
        self.emitter_matrix(id, cx.cam.as_ref());
        let def = self.def.clone();
        let ed_i = self.em(id).def;
        let ed = &def.emitters[ed_i];
        let e = self.em(id);
        e.ctor_rolls(ed, cx.rng);
        e.make_timers(ed, 1);
        self.emit_pass(id, 1, cx);
        self.emit_pass(id, 0, cx);
    }

    /// `emit_pass` (engine.gd:4201): EMIT(kind) creation loop with one CrPr draw per attempt.
    fn emit_pass(&mut self, id: usize, kind: i64, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let (age, life, roll_crc) = {
            let e = self.em(id);
            (e.st.age, e.st.life, e.st.roll_crc)
        };
        let crc = ed.crc.eval(age, life, roll_crc, cx.rng);
        for (idx, it) in ed.items.iter().enumerate() {
            if !(it.active && it.kind == kind && (kind == 0 || it.cnt < 1 || it.gend < 1)) {
                continue;
            }
            let n = if kind == 0 { crc as i64 } else { it.cnt };
            for _ in 0..n.max(0) {
                if cx.rng.chance(it.pr as i32) {
                    self.spawn_item(id, idx, cx);
                }
            }
        }
        let e = self.em(id);
        let (age, life, roll_cri) = (e.st.age, e.st.life, e.st.roll_cri);
        let v = ed.cri.eval(age, life, roll_cri, cx.rng);
        let e = self.em(id);
        e.st.f24c = v + e.st.f250;
    }

    /// `emit_step` (engine.gd:4183, D1 per-frame step 1403cb7a0).
    fn emit_step(&mut self, id: usize, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let e = self.em(id);
        if e.st.f24c <= 0.0 {
            let (age, life, roll) = (e.st.age, e.st.life, e.st.roll_cri);
            let v = ed.cri.eval(age, life, roll, cx.rng);
            let e = self.em(id);
            e.st.f24c = v;
            if v > 0.0 {
                e.st.f250 = 0.0;
                self.emit_pass(id, 0, cx);
            }
        } else {
            e.st.f24c -= e.st.dt;
            if e.st.f24c <= 0.0 {
                e.st.f250 = e.st.f24c;
                self.emit_pass(id, 0, cx);
            }
        }
    }

    /// `_d1_shape` (emitter.gd:873): the D2 helper of the emitter's class (none for a Point emitter).
    fn shape(&mut self, id: usize, idx: usize, rng: &mut Rng) -> Option<ShapeSample> {
        let def = self.def.clone();
        let e = self.em(id);
        let ed = &def.emitters[e.def];
        if ed.shape.cls == 0 {
            return None;
        }
        let m = e.m;
        let mode = engine_mode(ed.items[idx].pic);
        Some(spawn_shape(&ed.shape, &mut e.st, &m, mode, &def.file.models, rng))
    }

    /// D1 EMIT and timer wrappers advance E+0x264[idx] once per successful CrPr roll, before D2
    /// and the child cap. Separate ItPr / ItEm records can point at the same target.
    fn spawn_item(&mut self, id: usize, idx: usize, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let counter = bump_counter(&mut self.em(id).st, idx);
        let sh = self.shape(id, idx, cx.rng);
        let cs = self.em(id).eng_child(id, &ed.items[idx], sh.as_ref(), counter);
        if idx >= ed.n_pr {
            self.spawn_child(id, idx, cs, cx);
        } else {
            self.spawn_particle(id, idx, cs, cx);
        }
    }

    /// D3 (1403ce620) passes both the nominal life and the computed speed to the particle ctor.
    fn spawn_particle(&mut self, id: usize, idx: usize, cs: ChildSpawn, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let it = &ed.items[idx];
        let pi = it.target;
        if pi < 0 || pi as usize >= def.particles.len() || self.child_count(id) >= CHILD_CAP {
            return;
        }
        if ed.child_limit > 0 && self.child_count(id) as i64 >= ed.child_limit {
            return;
        }
        let pd = &def.particles[pi as usize];
        let parent_life = self.em(id).st.life;
        let (_, ratio) = child_life(&pd.life_rec, it, parent_life, cx.rng);
        let state = cx.kinds.kind(pd.kind).construct(&def, pd, cx.rng);
        // `_hide` in `setup` (mesh_particle.gd:917): the node exists (it counts as a child of the emitter until the end of
        // the frame) but is never applied nor drawn
        let hidden = state.hidden_at_setup();
        if let Some(c) = self.created.get_mut(pi as usize) {
            c.0 += 1;
            c.1 += u32::from(hidden);
        }
        let p = ParticleInst {
            def: pi as usize,
            t: 0.0,
            ratio,
            life: if pd.life >= 0.0 { pd.life } else { -1.0 },
            eng: cs.eng,
            wvel: cs.vel,
            eff_scale: cs.root_scale,
            state,
            frame: Default::default(),
            world: Xform::IDENTITY,
            bb_size: Vec3::ONE,
            bb_euler: Vec3::ZERO,
            chain: Default::default(),
            cam_facing: false,
            dead: hidden,
            visible: !hidden,
        };
        let pid = self.add_slot(Some(id), Node::Particle(p));
        if hidden {
            self.queue_free(pid);
            return;
        }
        self.particle_apply(pid, cx.rng);
    }

    /// `_spawn_child` (emitter.gd:1043), D1 path: cap, ClCn, the D3 ratio, then the child emitter's setup.
    fn spawn_child(&mut self, id: usize, idx: usize, mut cs: ChildSpawn, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let it = &ed.items[idx];
        if self.child_count(id) >= CHILD_CAP {
            return;
        }
        if ed.child_limit > 0 && self.child_count(id) as i64 >= ed.child_limit {
            return;
        }
        let ei = it.target;
        if ei < 0 || ei as usize >= def.emitters.len() {
            return; // (the sim creates an empty emitter node here: nothing it does draws or spawns)
        }
        let parent_life = self.em(id).st.life;
        cs.ratio = child_life(&def.emitters[ei as usize].life_rec, it, parent_life, cx.rng).1;
        let child = EmitterInst::new(&def.emitters[ei as usize], Some(&cs), TopLevel::default());
        let cid = self.add_slot(Some(id), Node::Emitter(child));
        self.emitter_setup(cid, cx);
    }

    /// `_d1_wrapper` (emitter.gd:827): standalone spawn of a timer (own CrPr draw, counter, shape, spawn).
    fn wrapper(&mut self, id: usize, idx: usize, cx: &mut Ctx) {
        let edi = self.em(id).def;
        let pr = self.def.emitters[edi].items[idx].pr;
        if cx.rng.chance(pr as i32) {
            self.spawn_item(id, idx, cx);
        }
    }

    /// `_d1_timers_step` (emitter.gd:805).
    fn timers_step(&mut self, id: usize, cx: &mut Ctx) {
        let def = self.def.clone();
        let ed = &def.emitters[self.em(id).def];
        let timers = std::mem::take(&mut self.em(id).timers);
        let mut keep = Vec::new();
        for mut tm in timers {
            tm.age += 1.0;
            let it = &ed.items[tm.idx];
            let done;
            if it.bgd == 0 {
                if tm.age >= it.gend as f64 {
                    for _ in 0..it.cnt.max(0) {
                        self.wrapper(id, tm.idx, cx);
                    }
                    done = true;
                } else {
                    done = false;
                }
            } else if tm.age >= (it.gend * tm.emitted) as f64 {
                self.wrapper(id, tm.idx, cx);
                tm.emitted += 1;
                done = tm.emitted == it.cnt;
            } else {
                done = false;
            }
            if !done {
                keep.push(tm);
            }
        }
        let e = self.em(id);
        keep.append(&mut e.timers);
        e.timers = keep;
    }

    /// `_d1_tick` (emitter.gd:891): one engine step per elapsed frame.
    fn d1_tick(&mut self, id: usize, cx: &mut Ctx) {
        loop {
            let e = self.em(id);
            if ((e.stepped + 1) as f64) > e.t {
                break;
            }
            e.stepped += 1;
            let age = e.stepped as f64;
            if age > e.life {
                e.timers.clear();
                break;
            }
            e.st.age = age;
            if !e.stopped {
                if age >= e.stop_at {
                    e.stopped = true;
                    let def = self.def.clone();
                    let edi = self.em(id).def;
                    self.em(id).make_timers(&def.emitters[edi], 2);
                    self.emit_pass(id, 2, cx);
                } else {
                    self.emit_step(id, cx);
                }
            }
            self.timers_step(id, cx);
        }
    }

    /// `_process_legacy` (emitter.gd:308): clock, loops, injection velocity, matrix, D1 tick, end of life.
    pub fn process_emitter(&mut self, id: usize, cx: &mut Ctx) {
        let def = self.def.clone();
        let loops_ended = self.loops_ended;
        {
            let e = self.em(id);
            let ed = &def.emitters[e.def];
            let frames = cx.delta * FPS * 1.0 * e.ratio;
            e.t += frames;
            if EmitterInst::loops(ed) && !loops_ended {
                e.loop_wrap(ed);
            }
            if !e.evel.is_zero() {
                e.evel_acc = e.evel_acc + e.evel.scale(frames);
            }
        }
        self.emitter_matrix(id, cx.cam.as_ref());
        self.d1_tick(id, cx);
        // `_end_step` (emitter.gd:336)
        let n = self.child_count(id);
        let e = self.em(id);
        let item_over = e.stopped && e.stop_at < FOREVER;
        if (e.t > e.life || item_over) && e.timers.is_empty() && n == 0 {
            self.queue_free(id);
        }
    }

    // ---------------------------------------------------------------- particles

    fn particle_apply(&mut self, pid: usize, rng: &mut Rng) {
        let def = self.def.clone();
        let link = match self.slots[pid].as_ref().map(|s| &s.node) {
            Some(Node::Particle(p)) => p.eng.clone(),
            _ => return,
        };
        let (live, m1) = self.parent_frame(Some(&link));
        // Polyline host inputs (mesh_particle.gd:1566-1577): the Linear binder's two connect-target points brought into
        // the particle-node space, and the binder's raw bTSc as the anchor
        let top = self.slots[pid].as_ref().map(|s| s.top).unwrap_or(pid);
        let ctg = self.linear_pts.get(&top).map(|(a, b)| {
            let inv = self.node_world(top).affine_inverse();
            (inv.xform(*a), inv.xform(*b))
        });
        let anchor = self.top_binder.get(&top).and_then(|b| crate::def::raw_int(&self.def.binders[*b].src.raw, "bTSc")).unwrap_or(0) as i32;
        let pf = ParentFrame { live, mode1_offset: m1, ctg, anchor };
        if let Some(Some(Slot { node: Node::Particle(p), .. })) = self.slots.get_mut(pid) {
            let pd = &def.particles[p.def];
            p.apply(pd, &pf, rng);
        }
    }

    /// `_process` of a particle (mesh_particle.gd:1092).
    pub fn process_particle(&mut self, pid: usize, cx: &mut Ctx) {
        let def = self.def.clone();
        let loops_ended = self.loops_ended;
        let alive = match self.slots[pid].as_mut().map(|s| &mut s.node) {
            Some(Node::Particle(p)) => {
                if p.dead {
                    return;
                }
                p.tick_clock(&def.particles[p.def], cx.delta * FPS, loops_ended)
            }
            _ => return,
        };
        if !alive {
            self.queue_free(pid);
            return;
        }
        self.particle_apply(pid, cx.rng);
    }

    // ---------------------------------------------------------------- draw list

    /// Appends this effect's visible particles to `out`. With a camera (engine world space) the camera-facing matrices
    /// and the camera-dependent geometry (Powder, Windmill, Laser, camera-facing Disc, DecalRing mode) are resolved;
    /// without one, camera-facing items keep `diag(size)` + translation and those geometries are left `Default`.
    pub fn draw(&self, out: &mut DrawList, cam: Option<&Camera>) {
        let owner_origin = self.params.host.xform(self.root.origin);
        // Consecutive particles of a top-level emitter share its node and its local camera.
        let mut last_top = None;
        let mut node = Xform::IDENTITY;
        let mut cam_local = None;
        for &id in &self.particles {
            let Some(s) = &self.slots[id] else { continue };
            let Node::Particle(p) = &s.node else { continue };
            if p.dead || !p.visible || s.queued {
                continue;
            }
            let pd = &self.def.particles[p.def];
            let mut fade = 1.0f64;
            let mut a = s.parent;
            while let Some(pi) = a {
                if let Some(e) = self.em_ref(pi) {
                    fade *= e.fade;
                }
                a = self.slots[pi].as_ref().and_then(|x| x.parent);
            }
            if last_top != Some(s.top) {
                last_top = Some(s.top);
                node = self.node_world(s.top);
                cam_local = cam.map(|c| geom::camera_to_local(c, &node));
            }
            // FitGround (particle/1403e7180): the world translation goes down (or up) to the floor; expressed back in
            // node space so that every later step (billboard, local world) uses it
            let pworld = if p.eng.snap {
                let w = node.xform(p.world.origin);
                Xform::new(p.world.basis, node.affine_inverse().xform(Vec3::new(w.x, self.params.ground_y, w.z)))
            } else {
                p.world
            };
            let local_world = node.mul(&pworld);
            let billboard = match (cam, p.cam_facing) {
                (Some(c), true) => geom::billboard_at(pd, p, pworld.origin, &node, c),
                _ => None,
            };
            let gin = GeomIn {
                eff: &self.def,
                def: pd,
                world: pworld,
                chain: &p.chain,
                node,
                cam,
                cam_local,
                billboard,
            };
            let (geometry, space) = p.state.geometry(&gin);
            let world = match space {
                Space::Particle => billboard.unwrap_or(local_world),
                Space::Node => node,
                Space::World => Xform::IDENTITY,
                Space::Explicit(x) => x,
            };
            let uv = pd
                .uv_sets
                .iter()
                .map(|u| {
                    let sc = u.scale.eval_plain(p.t, [1.0, 1.0, 1.0]);
                    let sr = u.scroll.eval_plain(p.t, [0.0, 0.0, 0.0]);
                    UvState { scale: [sc[0], sc[1]], scroll: [sr[0], sr[1]], rot: u.rot.at(p.t, 0.0) as f32 }
                })
                .collect();
            let c = p.frame.col;
            let mut color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
            for (channel, factor) in color.iter_mut().zip(self.color_multiplier) {
                *channel *= factor;
            }
            let distortion = match &pd.dpow {
                None => 0.0,
                // model-like classes: CV.eval1(DPow, tf, 0) (mesh_particle.gd:1983, :2434)
                Some(k) if matches!(pd.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DECAL | prvt::DECAL_RING) => k.at(p.t, 0.0),
                // shape classes: curve_key_eval(DPow, age, life, 0) (engine.gd:1904, :2531)
                Some(k) => k.eval(p.t, p.life, 0.0),
            } as f32;
            out.items.push(DrawItem {
                effect: self.id,
                owner_serial: self.owner_serial,
                owner_origin,
                particle: p.def,
                kind: pd.kind,
                serial: s.serial,
                world,
                billboard_euler: p.bb_euler,
                billboard_rot_order: pd.rot_order,
                color,
                fade: fade as f32,
                age: p.t as f32,
                life: p.life as f32,
                uv,
                textures: Arc::clone(&pd.textures),
                state: pd.render_state,
                geometry,
                billboard_resolved: billboard.is_some(),
                items: p.state.live_items(),
                distortion,
                palette_offset: pd.palette_offset.eval_stored(p.t, p.life, p.state.palette_roll()) as f32,
                distortion_uv_sets: pd.td_uv_sets,
            });
        }
    }
}

/// `mat34_mul_b` (engine.gd:1092): a x b in the engine's row form (12 floats, rows 0..8, translation 9..11).
fn mat34_mul_b(a: &[f64; 12], b: &[f64; 12]) -> [f64; 12] {
    [
        a[0] * b[0] + b[3] * a[1] + b[6] * a[2],
        b[4] * a[1] + b[1] * a[0] + b[7] * a[2],
        b[5] * a[1] + b[2] * a[0] + b[8] * a[2],
        a[3] * b[0] + a[4] * b[3] + a[5] * b[6],
        a[4] * b[4] + a[3] * b[1] + a[5] * b[7],
        a[4] * b[5] + a[3] * b[2] + a[5] * b[8],
        b[3] * a[7] + b[0] * a[6] + b[6] * a[8],
        b[4] * a[7] + b[1] * a[6] + b[7] * a[8],
        b[5] * a[7] + b[2] * a[6] + b[8] * a[8],
        a[9] * b[0] + a[10] * b[3] + a[11] * b[6] + b[9],
        a[10] * b[4] + a[9] * b[1] + a[11] * b[7] + b[10],
        a[10] * b[5] + a[9] * b[2] + a[11] * b[8] + b[11],
    ]
}

/// Unit binder/1403c2d40 `linear_matrix` (engine.gd:3897): `start` / `goal` = 12 engine floats, `t` = COF value,
/// `pos_s` / `pos_g` = PrpS / PrpG Pos offsets, `b_stg` = bStG, `adjust` = LinearAdjust (goal height = start height).
/// bStG set: rows = look_at_lh(start, goal, start row 1) (else the start rows), translation = lerp(start, goal, t),
/// then the Pos lerp in front (1403bed30). bStG clear: the rows are an `nlerp` with no unit: `None` (named blocker).
pub fn linear_matrix(start: &[f64; 12], goal: &[f64; 12], t: f64, pos_s: [f64; 3], pos_g: [f64; 3], b_stg: bool, adjust: bool) -> Option<[f64; 12]> {
    let mut g = *goal;
    if adjust {
        g[10] = start[10];
    }
    if !b_stg {
        return None;
    }
    let mut this = [0.0f64; 12];
    let v = |a: f64, b: f64, c: f64| Vec3::new(a as f32, b as f32, c as f32);
    match crate::kinds::geom::look_at_lh(v(start[9], start[10], start[11]), v(g[9], g[10], g[11]), v(start[3], start[4], start[5])) {
        Some(l) => {
            let e = l.to_engine();
            for i in 0..9 {
                this[i] = f64::from(e[i]);
            }
        }
        None => this[..9].copy_from_slice(&start[..9]),
    }
    this[9] = (g[9] - start[9]) * t + start[9];
    this[10] = (g[10] - start[10]) * t + start[10];
    this[11] = (g[11] - start[11]) * t + start[11];
    let m = [
        1.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        1.0,
        (pos_g[0] - pos_s[0]) * t + pos_s[0],
        (pos_g[1] - pos_s[1]) * t + pos_s[1],
        (pos_g[2] - pos_s[2]) * t + pos_s[2],
    ];
    Some(mat34_mul_b(&m, &this))
}

/// FUN_1403bf020 (engine.gd:334 `binder_effect_scale`, unit binder/1403bf020_binder_root_scale.md): effect scale vector
/// of a Point binder. `rows` = the actor draw scale, `tsc` / `vsc` / `vsd` = bTSc / bVSc / bVSd, `vsb` = bVSb,
/// `flag40` = data+0x2a bit 0x40 (not exported: false), `factor` = the provider size factor (Height).
pub fn binder_effect_scale(rows: Vec3, tsc: bool, vsc: bool, vsd: bool, vsb: f64, flag40: bool, factor: f64) -> Vec3 {
    let mut f8 = 1.0f64;
    if tsc || vsc {
        f8 = vsb;
    }
    let mut s = if tsc { rows } else { Vec3::ONE };
    let any = vsc || vsd;
    if flag40 {
        if !any || !vsc {
            return s;
        }
        f8 = (factor - 1.0) * f8 + 1.0;
        return s.scale(f8);
    }
    if any && vsc {
        s = s.scale(factor);
    }
    (s - Vec3::ONE).scale(f8) + Vec3::ONE
}

/// `fade_factor` (engine.gd:5386, unit time/1403ae820 "Fade API"): mode 1 (FADI) timer <= dur ? timer / dur : 1;
/// modes 2 / 3 (KILL) timer > dur ? 0 : 1 - timer / dur.
pub fn fade_factor(timer: f64, dur: f64, mode: i32) -> f64 {
    if mode == 1 {
        return if timer <= dur {
            if dur > 0.0 {
                timer / dur
            } else {
                1.0
            }
        } else {
            1.0
        };
    }
    if mode == 2 || mode == 3 {
        return if timer > dur {
            0.0
        } else if dur > 0.0 {
            1.0 - timer / dur
        } else {
            1.0
        };
    }
    1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::avfx::{chunk::Tag, AvfxFile};

    fn chunk(name: &str, content: &[u8]) -> Vec<u8> {
        let mut bytes = Tag::from_name(name).0.to_vec();
        bytes.extend_from_slice(&(content.len() as u32).to_le_bytes());
        bytes.extend_from_slice(content);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }

    #[test]
    fn target_point_follow_override_preserves_other_binder_cutoffs() {
        let int = |name, val: i32| chunk(name, &val.to_le_bytes());
        let node = |name, children: &[Vec<u8>]| chunk(name, &children.concat());
        let entry = |binder| [int("bEna", 1), int("EdTm", 60), int("EmNo", 0), int("BdNo", binder)];
        let bind = |point| node("Bind", &[int("BnVr", 0), node("PrpS", &[int("BPT", point), int("CoUF", 0)])]);
        let file = node("AVFX", &[
            int("Ver", 0x2014_0408),
            node("Schd", &[node("Item", &[int("bEna", 1), int("StTm", 0), int("TlNo", 0)])]),
            node("TmLn", &[node("Item", &[entry(0), entry(1)].concat())]),
            node("Emit", &[int("EVT", 0), node("Life", &[chunk("Val", &60.0_f32.to_le_bytes())])]),
            bind(1),
            bind(0),
        ]);
        let def = EffectDef::new(AvfxFile::parse(&file).unwrap());
        let mut rt = crate::Runtime::new_base_only();
        let params = SpawnParams {
            target: Some(ActorFrame { root: Xform::new(Basis::IDENTITY, Vec3::RIGHT), points: Vec::new() }),
            ..Default::default()
        };
        let default = rt.spawn(def.clone(), params.clone());
        let follows = rt.spawn(def, params);
        rt.effect_mut(follows).unwrap().set_target_point_follow_through_cutoff(true);
        for _ in 0..3 {
            rt.step(1.0 / 30.0);
        }

        let new_target = Vec3::new(3.0, 0.0, 0.0);
        for id in [default, follows] {
            let effect = rt.effect_mut(id).unwrap();
            effect.params.target.as_mut().unwrap().root.origin = new_target;
            effect.params.host.origin = Vec3::new(5.0, 0.0, 0.0);
        }
        rt.step(1.0 / 30.0);

        let origin = |id, binder| {
            let effect = rt.effect(id).unwrap();
            let emitter = effect.top_binder.iter()
                .find_map(|(&emitter, &index)| (index == binder).then_some(emitter))
                .unwrap();
            effect.node_world(emitter).origin
        };
        assert_eq!(origin(default, 0), Vec3::RIGHT);
        assert_eq!(origin(follows, 0), new_target);
        assert_eq!(origin(default, 1), Vec3::ZERO);
        assert_eq!(origin(follows, 1), Vec3::ZERO);
    }
}
