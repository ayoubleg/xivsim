//! The runtime steps effects in creation order on a single RNG stream. Each effect walks its
//! live emitter tree as described by [`EffectInstance::process_tree`].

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
    /// Current frame index, starting at 1.
    pub frame: u64,
    /// The view camera (engine space) the emitter billboards turn to during [`Runtime::step`]; `None` = identity frame.
    pub camera: Option<Camera>,
    next_id: u64,
    /// Counts the changes of the effects seen by [`Runtime::revision`] (a spawn, a step, a change of what the host gave).
    rev: u64,
    /// What the host gave each effect at the last [`Runtime::revision`] (id, hand-started timelines, freed flag, placement).
    seen: Vec<(u64, u64, bool, SpawnParams)>,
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
        Runtime { rng: Rng::new(), kinds, effects: Vec::new(), frame: 1, camera: None, next_id: 1, rev: 0, seen: Vec::new() }
    }

    /// Changes whenever the draw list of a given camera may change: a spawn, a step, a trigger fired by hand, a freed effect, or a
    /// placement / actor given by the host that differs from the one of the last call (a host that writes the same values every
    /// frame, as the fight does for the attached effects, changes nothing). A caller that built a draw list at one revision and one
    /// camera can keep it while both stay.
    pub fn revision(&mut self) -> u64 {
        let same = self.seen.len() == self.effects.len()
            && self.seen.iter().zip(&self.effects).all(|(s, e)| s.0 == e.id && s.1 == e.edits() && s.2 == e.queued && s.3 == e.params);
        if !same {
            self.seen = self.effects.iter().map(|e| (e.id, e.edits(), e.queued, e.params.clone())).collect();
            self.rev += 1;
        }
        self.rev
    }

    /// A runtime with only [`BaseKind`] (the core alone: 17 base rolls for every type). For tests of the core.
    pub fn new_base_only() -> Runtime {
        Runtime { rng: Rng::new(), kinds: Kinds::default(), effects: Vec::new(), frame: 1, camera: None, next_id: 1, rev: 0, seen: Vec::new() }
    }

    /// Starts an effect (instance.gd:52 `spawn`). Returns its id. It is first processed by the next [`Runtime::step`]
    /// call (the one that draws the effect's first frame).
    pub fn spawn(&mut self, def: Arc<EffectDef>, params: SpawnParams) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.rev += 1;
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
    /// The frame counter advances as in [`Runtime::step`].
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
        self.rev += 1;
        let mut cx = Ctx { rng: &mut self.rng, kinds: &self.kinds, delta, cam: self.camera };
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
            e.advance(&mut cx);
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
        self.draw_into_cam(cam, &mut out);
        out
    }

    /// Replace the previous frame, reusing its list capacity.
    pub fn draw_into_cam(&self, cam: &Camera, out: &mut DrawList) {
        out.items.clear();
        for e in &self.effects {
            e.draw(out, Some(cam));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_revision_moves_with_a_step_and_stays_while_nothing_changes() {
        let mut rt = Runtime::new_base_only();
        let r0 = rt.revision();
        assert_eq!(rt.revision(), r0, "no step, no change: the same revision");
        rt.step(1.0 / 30.0);
        let r1 = rt.revision();
        assert_ne!(r1, r0, "a step changes it");
        assert_eq!(rt.revision(), r1);
    }
}
