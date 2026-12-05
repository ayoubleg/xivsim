//! The runtime: owns the ONE global RNG stream and every playing effect, steps them in the Godot tree order and builds
//! the frame's draw list.
//!
//! Order across effects: the sim parents each effect under some scene node; effects are processed here in creation
//! order (effect, then its tree), which is the order of siblings under one holder. Hosts that need another order
//! (several holders) must create effects in that order.

use crate::def::EffectDef;
use crate::draw::DrawList;
use crate::instance::{Ctx, EffectInstance, KindRegistry, SpawnParams};
use crate::kinds::Camera;
use crate::particle::{BaseKind, ParticleKind};
use crate::rng::Rng;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Kind registry with per-`PrVT` implementations and [`BaseKind`] for the rest.
#[derive(Default)]
pub struct Kinds {
    pub by_type: BTreeMap<i32, Box<dyn ParticleKind>>,
    base: BaseKind,
}

impl KindRegistry for Kinds {
    fn kind(&self, prvt: i32) -> &dyn ParticleKind {
        self.by_type.get(&prvt).map(|b| b.as_ref()).unwrap_or(&self.base)
    }
}

/// Everything that plays.
pub struct Runtime {
    pub rng: Rng,
    pub kinds: Kinds,
    pub effects: Vec<EffectInstance>,
    /// Frames stepped so far (a node created during frame f is first processed at f + 1).
    pub frame: u64,
    /// The view camera (engine space) the emitter billboards turn to during [`Runtime::step`]; `None` = identity frame.
    pub camera: Option<Camera>,
    next_id: u64,
}

impl Default for Runtime {
    fn default() -> Self {
        Runtime::new()
    }
}

impl Runtime {
    /// A runtime with every particle type of [`crate::kinds`] registered.
    pub fn new() -> Runtime {
        let mut kinds = Kinds::default();
        crate::kinds::register_all(&mut kinds);
        Runtime { rng: Rng::new(), kinds, effects: Vec::new(), frame: 1, camera: None, next_id: 1 }
    }

    /// A runtime with only [`BaseKind`] (the core alone: 17 base rolls for every type). For tests of the core.
    pub fn new_base_only() -> Runtime {
        Runtime { rng: Rng::new(), kinds: Kinds::default(), effects: Vec::new(), frame: 1, camera: None, next_id: 1 }
    }

    /// Starts an effect (instance.gd:52 `spawn`). Returns its id. It is first processed by the next [`Runtime::step`]
    /// call (the one that draws the effect's first frame).
    pub fn spawn(&mut self, def: Arc<EffectDef>, params: SpawnParams) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.effects.push(EffectInstance::new(id, def, params, self.frame));
        id
    }

    pub fn effect(&self, id: u64) -> Option<&EffectInstance> {
        self.effects.iter().find(|e| e.id == id)
    }

    pub fn effect_mut(&mut self, id: u64) -> Option<&mut EffectInstance> {
        self.effects.iter_mut().find(|e| e.id == id)
    }

    /// One frame of `delta` seconds: every effect, then every node of its tree, in tree order; then the deferred
    /// deletions; returns nothing (see [`Runtime::draw_list`]).
    pub fn step(&mut self, delta: f64) {
        self.step_filtered(delta, None, &[]);
    }

    /// One frame of ONE effect (`id`), the others untouched: a host that starts an effect late (a rewind rebuilding
    /// what plays at the new time, an effect whose files arrived after its event) advances it to its age with this.
    /// The frame counter advances as in [`Runtime::step`], so nodes created here are processed by the next call.
    pub fn step_only(&mut self, id: u64, delta: f64) {
        self.step_filtered(delta, Some(id), &[]);
    }

    /// One frame like [`Runtime::step`] where the effects in `held` do not move: no tree step, no end of frame, so they
    /// keep their last image (a host holding part of the scene still, e.g. a stopped clock).
    pub fn step_except(&mut self, delta: f64, held: &[u64]) {
        self.step_filtered(delta, None, held);
    }

    fn step_filtered(&mut self, delta: f64, only: Option<u64>, held: &[u64]) {
        let frame = self.frame;
        let mut cx = Ctx { rng: &mut self.rng, kinds: &self.kinds, frame, delta, cam: self.camera };
        for e in self.effects.iter_mut() {
            if only.is_some_and(|o| o != e.id) || held.contains(&e.id) {
                continue;
            }
            // An effect spawned before this step (between two steps: `spawn` takes `&mut self`, it cannot run inside
            // a step) is processed by it. The game does the same: the manager Update moves the pending effects to the
            // active list and ticks them in the same call (time/140379078 "Per-tick order" steps 2 and 4), so the
            // first displayed frame already has the items of StTm 0. Skipping that step (the earlier `born >= frame`
            // test) made every effect start one frame late and draw nothing on its first frame (phase-0 m0354 f1).
            // Per-effect RNG order is unchanged: the whole effect is shifted by one step.
            debug_assert!(e.born <= frame);
            // the top-level list is taken before the effect's own (timeline) step: the emitters the timeline creates this
            // frame are first advanced on the next one; below them, a node created during the pass is advanced in it
            // (EffectInstance::process_tree, the game's slot 13 order)
            let roots = e.roots.clone();
            e.process(&mut cx);
            e.process_tree(&roots, &mut cx);
        }
        for e in self.effects.iter_mut() {
            if only.is_some_and(|o| o != e.id) || held.contains(&e.id) {
                continue;
            }
            e.end_frame();
        }
        self.effects.retain(|e| !e.queued);
        self.frame += 1;
    }

    /// The frame's draw list without a camera (unsorted; see [`DrawList::sort`]): camera-facing items keep
    /// `diag(size)` + translation and camera-dependent geometry is [`crate::draw::Geometry::Default`].
    pub fn draw_list(&self) -> DrawList {
        let mut out = DrawList::default();
        for e in &self.effects {
            e.draw(&mut out, None);
        }
        out
    }

    /// The frame's draw list for a camera in engine world space (unsorted): billboards resolved, every geometry built.
    pub fn draw_list_cam(&self, cam: &Camera) -> DrawList {
        let mut out = DrawList::default();
        for e in &self.effects {
            e.draw(&mut out, Some(cam));
        }
        out
    }
}
