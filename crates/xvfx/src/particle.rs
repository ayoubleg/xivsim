//! Particle instance: the base every particle type shares (ctor rolls, Scale / Rotation / Position / Colour curves,
//! clock, life, loops, the PICd matrix chain) and the hook through which particle types add their own ctor draws,
//! per-frame evaluation and geometry.
//!
//! Port of `xiv_vfx_engine.gd` `ptcl_base_legacy` / `_ptcl_modes` / `ptcl_curve_eval` (unit 1403e1010 steps 3 / 7 / 9 +
//! 1403e1db0) and of the type-independent parts of `xiv_vfx_mesh_particle.gd` (`setup` life rule :304-307, `_process`
//! :1092-1099, `_loop_wrap` :1076, `_apply` matrix chain :1236-1420 for a particle that is not camera-facing).
//! The per-type parts (Model / LightModel / Quad / Decal / DecalRing / Disc / Laser / Line / Powder / Windmill ctors,
//! their extra draws and geometry) are the [`ParticleKind`] implementations of [`crate::kinds`].

use crate::def::{EffectDef, ParticleDef};
use crate::draw::Geometry;
use crate::emitter::EngLink;
use crate::kinds::Camera;
use crate::math::{compose, rot_matrix, Basis, Vec3, Xform};
use crate::rng::Rng;

/// The 17 base rolls (engine.gd:3337 `_ctor_head` layout).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BaseRolls {
    pub tc1: i32,
    pub tp: i32,
    pub ars: i32,
    pub col: [i32; 5],
    pub scale: [i32; 3],
    pub rot: [i32; 3],
    pub pos: [i32; 3],
}

/// Result of one `ptcl_curve_eval`: scale, rotation (euler), position (3 doubles each), colour RGBA.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BaseFrame {
    pub scale: [f64; 3],
    pub rot: [f64; 3],
    pub pos: [f64; 3],
    pub col: [f64; 4],
}

/// `ptcl_base` (engine.gd:3356 `ptcl_base_legacy`): the 17 rolls in draw order (TC1.TxNR, TP.POfR, ARsR when ARs or
/// ARsR is present, Col RanR..RanA, RBri, rx ry rz of scale / rot / pos; an absent record is mode 0 = one draw), then the
/// first curve evaluation at (0, 0).
pub fn ptcl_base(def: &ParticleDef, rng: &mut Rng) -> (BaseRolls, BaseFrame) {
    let m = &def.base_modes;
    let mut r = BaseRolls { tc1: rng.roll_of(m[0]), tp: rng.roll_of(m[1]), ..BaseRolls::default() };
    r.ars = if m[2] >= 0 { rng.roll_of(m[2]) } else { 0 };
    for i in 0..5 {
        r.col[i] = rng.roll_of(m[3 + i]);
    }
    for i in 0..3 {
        r.scale[i] = rng.roll_of(m[8 + i]);
    }
    for i in 0..3 {
        r.rot[i] = rng.roll_of(m[11 + i]);
    }
    for i in 0..3 {
        r.pos[i] = rng.roll_of(m[14 + i]);
    }
    let f = ptcl_curve_eval(def, &r, 0.0, 0.0, rng);
    (r, f)
}

/// `ptcl_curve_eval` (engine.gd:3398, unit 1403e1db0; native `ptcl_eval` curve.cpp:350): Scale (default 1), Rotation
/// (0), Position (0), Colour, with the instance's rolls; draws of random records of modes 3..5 happen here.
pub fn ptcl_curve_eval(def: &ParticleDef, r: &BaseRolls, age: f64, life: f64, rng: &mut Rng) -> BaseFrame {
    BaseFrame {
        scale: def.scale.eval(age, life, 1.0, r.scale, rng),
        rot: def.rot.eval(age, life, 0.0, r.rot, rng),
        pos: def.pos.eval(age, life, 0.0, r.pos, rng),
        col: def.color.eval(age, life, r.col, rng),
    }
}

/// Inputs a particle type needs from the tree to build its world matrix this frame.
#[derive(Clone, Copy, Debug)]
pub struct ParentFrame {
    /// Parent emitter's (M, S, E) when it is alive.
    pub live: Option<(Xform, Vec3, Vec3)>,
    /// `_mode1_offset` (mesh_particle.gd:1151): spawn position, or the parent's live vertex when ICbP is set.
    pub mode1_offset: Vec3,
    /// Connect-target points of the top-level emitter's Linear binder, in particle-node space (Polyline, unit
    /// polyline/1403f8588 `host.ctg`); `None` = no Linear binder (the unit's (0,0,0) fallback).
    pub ctg: Option<(Vec3, Vec3)>,
    /// The top-level binder's raw bTSc (`inst+0x46c`, the Polyline anchor).
    pub anchor: i32,
}

/// What a particle type produces for one frame (consumed by [`crate::draw`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KindFrame {
    /// Override of the base curves (types with their own ctor run `ptcl_curve_eval` on their own rolls).
    pub base: Option<BaseFrame>,
    /// false = nothing is submitted this frame (model number out of range, untextured sprite...).
    pub visible: bool,
}

/// A particle type's own ctor and per-frame logic (implementations: [`crate::kinds`]). The core calls `construct` once
/// at spawn (after the D3 preamble), then `frame` and `post_chain` once per processed frame, in the Godot tree order.
pub trait ParticleKind: Send + Sync {
    /// The type's ctor: every draw of the unit's ctor in its order (the base rolls included, so a type decides where
    /// they go). Returns the per-instance state.
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState>;
}

/// What the matrix chain of `_apply` computed this frame (mesh_particle.gd:1377-1420), for the parts of a type that
/// run after it (Laser width / length, Line sim, Disc curves, Powder sim) and for the geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainOut {
    /// `w`: the chain matrix (particle-node space) before the injection velocity and the floor snap.
    pub w: Xform,
    /// The chain matrix built with the particle's own rotation even when it faces the camera (the engine's `inst+8`
    /// before the RBDT switch; RBDT 9 reads its row 1, unit particle/1403e1f00 case 9).
    pub w_rot: Basis,
    /// `_pm_cache`: the parent-matrix term of the PICd mode (Powder SBDT 1..4 rows).
    pub pm: Xform,
    pub eff_scale: Vec3,
    /// The euler after BIA and the PICd inheritance (`rot`).
    pub euler: Vec3,
    /// Particle clock and life (frames, -1 = infinite).
    pub tf: f64,
    pub life: f64,
    /// [`ParentFrame::ctg`] / [`ParentFrame::anchor`] of this frame.
    pub ctg: Option<(Vec3, Vec3)>,
    pub anchor: i32,
}

/// What the geometry builders get at draw time.
pub struct GeomIn<'a> {
    pub eff: &'a EffectDef,
    pub def: &'a ParticleDef,
    /// The particle matrix in particle-node space (the core's `world`).
    pub world: Xform,
    pub chain: &'a ChainOut,
    /// Host x root x binder matrix of the particle's top-level emitter node.
    pub node: Xform,
    /// The camera in engine world space and in particle-node space (eye through the affine inverse, axes through the
    /// inverse basis then normalised, as the sim's `to_local` / `ibp * axis`, mesh_particle.gd:1475-1476, :1702-1703).
    pub cam: Option<&'a Camera>,
    pub cam_local: Option<Camera>,
    /// The billboard world matrix (RBDT 4/5/6/8/9 with a camera), see [`crate::kinds::geom::billboard`].
    pub billboard: Option<Xform>,
}

/// Space of the geometry a type returns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Space {
    /// Local to the particle: draw with the particle's world matrix (billboard or node x particle).
    #[default]
    Particle,
    /// Already in particle-node space: draw with the node matrix.
    Node,
    /// Already in world space: draw with the identity.
    World,
    /// Draw with this world matrix (a type that rescales the particle matrix, e.g. the Decal SS factor).
    Explicit(Xform),
}

/// Per-instance state of a particle type.
pub trait ParticleState: Send + Sync + std::fmt::Debug {
    /// The frame evaluation before the chain (`_apply` curve part). `age` = the particle clock.
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame;
    /// The parts of `_apply` that run after the chain, in their order (draws included).
    fn post_chain(&mut self, _def: &ParticleDef, _c: &ChainOut, _rng: &mut Rng) {}
    /// `_hide` was called in `setup`: the node is freed at the end of the frame, never applied, never drawn.
    fn hidden_at_setup(&self) -> bool {
        false
    }
    /// `cam_facing` of `_apply` (mesh_particle.gd:1318): the RBDT billboards, or the simple Powder sprite, never the
    /// Powder pool.
    fn cam_facing(&self, rbdt: i32) -> bool {
        is_billboard(rbdt)
    }
    /// Mode-1 euler inheritance of only the ancestors' Z (simple Powder sprite and Windmill, mesh_particle.gd:1245).
    fn mode1_z_only(&self) -> bool {
        false
    }
    /// The geometry of this frame (draw time).
    fn geometry(&self, _g: &GeomIn) -> (Geometry, Space) {
        (Geometry::Default, Space::Particle)
    }
    /// Live sub-instances (Powder / Line items alive), for diagnostics; 1 for a plain particle.
    fn live_items(&self) -> usize {
        1
    }
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The default type: the particle base only (`ptcl_base` + `ptcl_curve_eval(age, age)` per frame, the path of the
/// Quad / Decal / DecalRing / Disc / Laser constructors before their own extra draws, mesh_particle.gd:1223-1231).
/// Types whose unit adds draws MUST replace it, or the global stream drifts.
#[derive(Debug, Default)]
pub struct BaseKind;

#[derive(Debug, Clone, PartialEq)]
pub struct BaseState {
    pub rolls: BaseRolls,
    pub last: BaseFrame,
}

impl ParticleKind for BaseKind {
    fn construct(&self, _eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let (rolls, last) = ptcl_base(def, rng);
        Box::new(BaseState { rolls, last })
    }
}

impl ParticleState for BaseState {
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        self.last = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        KindFrame { base: Some(self.last), visible: true }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// One live particle.
#[derive(Debug)]
pub struct ParticleInst {
    pub def: usize,
    /// Particle clock in frames.
    pub t: f64,
    /// `Life` or -1 = infinite (mesh_particle.gd:307, strict).
    pub life: f64,
    pub eng: EngLink,
    /// Spawn velocity (`_wvel`): added as `vel * max(t, 0)` to the translation.
    pub wvel: Vec3,
    /// Binder effect scale of the emitter chain (`_eff_scale`).
    pub eff_scale: Vec3,
    pub state: Box<dyn ParticleState>,
    /// The last evaluated curves and the world matrix of the last frame (emitter-node space).
    pub frame: BaseFrame,
    pub visible: bool,
    pub world: Xform,
    /// Size of a camera-facing particle (own scale x the parent scale chain, mesh_particle.gd:1847) and its euler.
    pub bb_size: Vec3,
    pub bb_euler: Vec3,
    /// The chain of the last frame (see [`ChainOut`]).
    pub chain: ChainOut,
    /// Camera-facing this frame (the type's `cam_facing`).
    pub cam_facing: bool,
    pub dead: bool,
}

/// RBDT values of the camera-facing billboards (mesh_particle.gd:2793 `_billboard`: 4, 5, 6, 8, 9).
pub fn is_billboard(rbdt: i32) -> bool {
    matches!(rbdt, 4 | 5 | 6 | 8 | 9)
}

impl ParticleInst {
    /// `_process` clock (mesh_particle.gd:1095-1099): t += frames, loop wrap, end of life. Returns false when the
    /// particle dies this frame (queue_free: still in the tree until the end of the frame, not applied).
    pub fn tick_clock(&mut self, def: &ParticleDef, frames: f64, loops_ended: bool) -> bool {
        self.t += frames;
        // `_loop_wrap` (mesh_particle.gd:1076): loopEnd > loopStart and loopEnd > 0, unless a ULLP clip ended the loops
        let (le, ls) = (def.loop_end, def.loop_start);
        if le > ls && le > 0.0 && !loops_ended && self.t >= le {
            while le <= self.t {
                self.t -= le - ls;
            }
        }
        if self.life >= 0.0 && self.t >= self.life {
            self.dead = true;
            return false;
        }
        true
    }

    /// The per-frame `_apply` (type-independent part): the type's curve evaluation, then the PICd matrix chain
    /// (mesh_particle.gd:1236-1420 and :1844-1849). Camera-facing particles keep the translation of the chain and a
    /// size / euler for the billboard basis the renderer builds (see [`crate::draw`]).
    pub fn apply(&mut self, def: &ParticleDef, parent: &ParentFrame, rng: &mut Rng) {
        let kf = self.state.frame(def, self.t, rng);
        if let Some(b) = kf.base {
            self.frame = b;
        }
        self.visible = kf.visible;
        let tf = self.t;
        let sc = Vec3::from_f64(self.frame.scale);
        let mut rot = Vec3::from_f64(self.frame.rot);
        let pos = Vec3::from_f64(self.frame.pos);
        let mode = self.eng.mode;
        let rbdt = def.src.billboard;
        let cam_facing = self.state.cam_facing(rbdt);
        let live = parent.live;
        rot = rot + self.eng.bia_e;
        if is_billboard(rbdt) {
            // reverse-32 Q2 (particle/1403e1f00 cases 4/5/6/8/9): own + BIA, plus only the parent chain's Z while ICbR
            if let (Some(p), true) = (live, self.eng.fr) {
                let z = if mode == 3 { self.eng.snap_e.z } else { p.2.z };
                rot.z = (f64::from(rot.z) + f64::from(z)) as f32;
            }
        } else if mode == 1 && self.eng.fr {
            // mesh_particle.gd:1244-1245: a simple Powder sprite (bSCt 0) and a Windmill take only the ancestors' Z here
            // (slot 23 = 1403b0bf0), the others the full parent euler
            if let Some(p) = live {
                if self.state.mode1_z_only() {
                    rot.z = (f64::from(rot.z) + f64::from(p.2.z)) as f32;
                } else {
                    rot = rot + p.2;
                }
            }
        }
        let rot_m = rot_matrix(rot, def.rot_order);
        // strict: shape = _xf_rot * rot_m * _base, with _xf_rot = I in the engine chain; `_base` (flat shapes, Quad RBDT
        // 0/1 planes) is a per-type mesh-axis mapping: identity here, types apply theirs on their geometry.
        let shape = rot_m;
        let sz = sc;
        let (pm, s_chain) = match mode {
            2 | 8 => match live {
                Some(p) => (p.0, p.1),
                None => (self.eng.snap_m, self.eng.snap_s),
            },
            3 => (self.eng.snap_m, self.eng.snap_s),
            1 => (Xform::IDENTITY, if let (Some(p), true) = (live, self.eng.fs) { p.1 } else { Vec3::ONE }),
            _ => (Xform::IDENTITY, Vec3::ONE),
        };
        let sz_eff = if mode == 1 && !cam_facing { sz.mul(s_chain) } else { sz };
        let mut local = compose(sz_eff, if cam_facing { &Basis::IDENTITY } else { &shape }, pos, def.coord_order);
        if matches!(mode, 2 | 3 | 8) {
            local.origin = local.origin + self.eng.spawn_off;
        }
        let mut w = pm.mul(&local);
        let root_t = Xform::new(Basis::from_scale(self.eff_scale), Vec3::ZERO);
        match mode {
            0 => {
                w = root_t.mul(&local);
                w.origin = w.origin + self.eng.spawn_world;
            }
            1 => {
                w = root_t.mul(&local);
                w.origin = w.origin + parent.mode1_offset;
            }
            _ => {}
        }
        // PICd raw 4/5/6/7/9 (FitGround, bit 0x100): the particle is put on the floor by a ray cast from its WORLD
        // position (particle/1403e7180 snap_to_ground: ray from y + 1.5 down to y - 80, hit -> world y), so it is done
        // at draw time in world space (`EffectInstance::draw`), not here in emitter-node space. The Godot sim set y = 0
        // in node space (mesh_particle.gd:1450-1453): a FitGround particle of an effect bound above the floor (the Nisi
        // glow p0, bound at the head) stayed at the effect's height instead of the floor.
        let origin = w.origin + self.wvel.scale(tf.max(0.0));
        // the chain basis WITH the own rotation (what the engine's RBDT switch starts from)
        let w_rot = if cam_facing {
            let mut l = compose(sz_eff, &shape, pos, def.coord_order);
            if matches!(mode, 2 | 3 | 8) {
                l.origin = l.origin + self.eng.spawn_off;
            }
            match mode {
                0 | 1 => root_t.mul(&l).basis,
                _ => pm.mul(&l).basis,
            }
        } else {
            w.basis
        };
        self.bb_size = sz.mul(s_chain);
        self.bb_euler = rot;
        self.cam_facing = cam_facing;
        self.world = if cam_facing { Xform::new(Basis::from_scale(self.bb_size), origin) } else { Xform::new(w.basis, origin) };
        // The types build their geometry from the particle matrix (`inst+8`, particle/1403e1f00) whose translation carries
        // the spawn-velocity travel: the Godot sim built Laser / Line / Disc / Powder / Windmill from the chain matrix
        // WITHOUT it (09 xvfx-types n. 5), so a moving particle of those types stayed at its spawn point.
        let w = Xform::new(w.basis, origin);
        self.chain = ChainOut { w, w_rot, pm, eff_scale: self.eff_scale, euler: rot, tf, life: self.life, ctg: parent.ctg, anchor: parent.anchor };
        let chain = self.chain;
        self.state.post_chain(def, &chain, rng);
    }
}
