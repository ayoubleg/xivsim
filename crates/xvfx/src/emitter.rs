//! Emitter instance state and the pure pieces of its step: ctor rolls, matrix chain, spawn driver D1, shape generators
//! D2, child preamble D3.
//!
//! Port of `xiv_vfx_emitter.gd` (strict engine-chain path with `_d1`: `_d1_init`, `_d1_tick`, `_d1_timers_step`,
//! `_d1_wrapper`, `_eng_matrix`, `_eng_child`, `_end_step`, `_loop_wrap`) and of `xiv_vfx_engine.gd` `emit_step`,
//! `emit_pass`, `spawn_shape`, `vertex_pos`, `child_life`, `rand_range_life`, `emitter_ctor_rolls`, `spawn_fin`,
//! `spawn_offset`. Native twin of the per-frame part: `native/xiv_vfx_native/src/frame_emit.cpp`. Units:
//! `REF/apricot_port/spawn/D1_emitter_emit_driver.md`, `D2_emitter_shapes.md`, `D3_child_spawn.md`, emitter/1403ccd80.
//!
//! The node tree, creation of children and the per-frame driving live in [`crate::instance`]; this module holds what an
//! emitter IS and the computations that do not need the tree.

use crate::curve::KeyCurve;
use crate::def::{EmitterDef, ItemDef, LifeRec, ShapeDef};
use crate::math::{engine_mode, rot_matrix, rotation_order, Basis, Vec3, Xform};
use crate::rng::{i16_of, spawn_idx, Rng};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

/// Endless life / no stop (emitter.gd:24 `FOREVER`).
pub const FOREVER: f64 = 1.0e9;
/// Live children per emitter: a performance cap only in strict (emitter.gd:1039 `_cap`).
pub const CHILD_CAP: usize = 512;

/// How a child inherits from its parent emitter (`eng`, emitter.gd:622 `_eng_child`).
#[derive(Clone, Debug, PartialEq)]
pub struct EngLink {
    /// Engine PICd mode (0, 1, 2, 3, 8).
    pub mode: i32,
    pub fs: bool,
    pub fr: bool,
    pub fp: bool,
    /// The parent emitter's node id in its instance arena; `None` once the parent is freed (`is_instance_valid` false).
    pub parent: Option<usize>,
    pub snap_m: Xform,
    pub snap_s: Vec3,
    pub snap_e: Vec3,
    pub spawn_off: Vec3,
    pub spawn_world: Vec3,
    /// Vertex index stored at spawn (`+0x1bc`), -1 = none.
    pub vtx: i64,
    pub bia_e: Vec3,
    /// PICd raw 4/5/6/7/9 (the 0x100 variant: stuck to the floor).
    pub snap: bool,
}

/// What `_eng_child` hands to a new child (emitter or particle).
#[derive(Clone, Debug, PartialEq)]
pub struct ChildSpawn {
    pub eng: EngLink,
    pub vel: Vec3,
    pub root_scale: Vec3,
    /// Remaining frames of the parent's timeline item (`stop_at - t`), [`FOREVER`] when none.
    pub stop: f64,
    /// D3 frame ratio (child emitters only).
    pub ratio: f64,
}

/// Result of a D2 shape generator (engine.gd:4357 `res`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapeSample {
    pub pos: Vec3,
    pub vel: Vec3,
    pub dir: Vec3,
    pub vtx: i64,
}

/// An item timer (D1 "Item timers", emitter.gd:802).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemTimer {
    pub idx: usize,
    pub emitted: i64,
    pub age: f64,
}

/// The unit's emitter instance state `_E` (emitter.gd:856).
#[derive(Clone, Debug, PartialEq)]
pub struct EmitState {
    pub age: f64,
    /// The file life (-1 allowed), used as the second time of the curves and as the D3 parent life.
    pub life: f64,
    pub dt: f64,
    pub f24c: f64,
    pub f250: f64,
    pub roll_crc: i32,
    pub roll_cri: i32,
    /// Per-item spawn counters (int16 wrap).
    pub counters: Vec<i64>,
    /// Class cursor of the ordered shape generators.
    pub cursor: i64,
}

/// One live emitter.
#[derive(Clone, Debug)]
pub struct EmitterInst {
    pub def: usize,
    /// Emitter clock in frames.
    pub t: f64,
    pub ratio: f64,
    /// `Life` or [`FOREVER`].
    pub life: f64,
    pub stop_at: f64,
    /// `None` = top-level emitter (created by a timeline item).
    pub eng: Option<EngLink>,
    pub root_scale: Vec3,
    pub root_rotp: i32,
    pub world_axes: bool,
    /// `eng_M`, `eng_S`, `eng_E`: world matrix in the emitter-node space, inherited scale and euler chains.
    pub m: Xform,
    pub s: Vec3,
    pub e: Vec3,
    pub ipbv: Vec3,
    pub ran: bool,
    pub evel: Vec3,
    pub evel_acc: Vec3,
    pub st: EmitState,
    pub stepped: i64,
    pub stopped: bool,
    pub timers: Vec<ItemTimer>,
    /// BIA spawn counters keyed like `_ctr` (emitter.gd:619): (is particle item, target, CrTm, GenD).
    pub ctr: BTreeMap<(bool, i64, i64, i64), i64>,
    /// Transform of the emitter NODE (binder matrix for a top-level emitter, identity below).
    pub node: Xform,
    /// `xvfx_fade` meta (KILL / FADI clips), 1 when none.
    pub fade: f64,
}

impl EmitterInst {
    /// `setup` up to (excluded) `_d1_init` (emitter.gd:96-126). `inh` = the child spawn data, `None` for a top-level
    /// emitter whose binder values are given by the caller.
    pub fn new(def: &EmitterDef, inh: Option<&ChildSpawn>, top: TopLevel) -> EmitterInst {
        let life = if def.life >= 0.0 { def.life } else { FOREVER };
        let (eng, root_scale, stop_at, evel, ratio) = match inh {
            Some(c) => (Some(c.eng.clone()), c.root_scale, c.stop, c.vel, c.ratio),
            None => (None, top.root_scale, top.stop, Vec3::ZERO, 1.0),
        };
        EmitterInst {
            def: def.index,
            t: 0.0,
            ratio,
            life,
            stop_at,
            eng,
            root_scale,
            root_rotp: top.root_rotp,
            world_axes: top.world_axes,
            m: Xform::IDENTITY,
            s: Vec3::ONE,
            e: Vec3::ZERO,
            ipbv: Vec3::ZERO,
            ran: false,
            evel,
            evel_acc: Vec3::ZERO,
            st: EmitState {
                age: 0.0,
                life: def.life,
                dt: 1.0,
                f24c: 0.0,
                f250: 0.0,
                roll_crc: 0,
                roll_cri: 0,
                counters: vec![0; def.items.len().max(1)],
                cursor: 0,
            },
            stepped: 0,
            stopped: false,
            timers: Vec::new(),
            ctr: BTreeMap::new(),
            node: Xform::IDENTITY,
            fade: 1.0,
        }
    }

    /// `_loops` (emitter.gd:135): loopEnd > 0 and loopEnd > loopStart.
    pub fn loops(def: &EmitterDef) -> bool {
        def.loop_end > 0.0 && def.loop_end > def.loop_start
    }

    /// `_loop_wrap` (emitter.gd:143) body, once the caller checked that no ULLP clip ended the loops.
    pub fn loop_wrap(&mut self, def: &EmitterDef) {
        let (le, ls) = (def.loop_end, def.loop_start);
        if self.t < le {
            return;
        }
        while le <= self.t {
            self.t -= le - ls;
            self.stepped = (self.stepped - (le - ls).round() as i64).max(0);
        }
    }

    /// `emitter_ctor_rolls` (engine.gd:4297, emitter base ctor 1403cb860): colour R, G, B, A, bri; scale / rot / pos
    /// xyz; CrC; CrI; IAX / IAY / IAZ; then the shape class rolls (Cone 7, ConeModel 6, SphereModel 5, CylinderModel 6,
    /// Model 3). Absent records are mode 0 = one draw.
    pub fn ctor_rolls(&mut self, def: &EmitterDef, rng: &mut Rng) {
        for m in def.color_modes {
            rng.roll_of(m);
        }
        for g in [&def.scale, &def.rot, &def.pos] {
            for m in g.rand_modes() {
                rng.roll_of(m);
            }
        }
        self.st.roll_crc = rng.roll_of(0);
        self.st.roll_cri = rng.roll_of(0);
        for _ in 0..3 {
            rng.roll_of(0);
        }
        let n = match def.kind {
            1 => 7,
            2 => 6,
            3 => 5,
            4 => 6,
            5 => 3,
            _ => 0,
        };
        for _ in 0..n {
            rng.roll_of(0);
        }
    }

    /// `_d1_make_timers(kind)` (emitter.gd:792).
    pub fn make_timers(&mut self, def: &EmitterDef, kind: i64) {
        for (idx, it) in def.items.iter().enumerate() {
            if !it.active || it.kind != kind || it.gend == 0 {
                continue;
            }
            if kind == 1 && !(it.cnt > 1 || it.bgd == 0) {
                continue;
            }
            if kind == 2 && it.cnt <= 1 {
                continue;
            }
            self.timers.push(ItemTimer { idx, emitted: 0, age: 0.0 });
        }
    }

    /// `_eng_update` + `_eng_matrix` (emitter.gd:499-577; frame_emit.cpp:177 `matrix`). `parent` = the parent emitter's
    /// (M, S, E) when it is alive; `m1off` = the mode-1 spawn offset (`EN.spawn_offset`), computed by the caller from the
    /// parent's live vertex; `cam` = the camera frame for an emitter billboard (identity when the caller has none).
    pub fn update_matrix(&mut self, def: &EmitterDef, parent: Option<(Xform, Vec3, Vec3)>, m1off: Vec3, cam: Option<Basis>, world_inv: Option<Basis>) {
        let prev_o = self.m.origin;
        let had = self.ran;
        let t = self.t;
        let os = Vec3::from_arr(def.scale.eval_plain(t, [1.0, 1.0, 1.0]));
        let oe = Vec3::from_arr(def.rot.eval_plain(t, [0.0, 0.0, 0.0]));
        let op = Vec3::from_arr(def.pos.eval_plain(t, [0.0, 0.0, 0.0])) + self.evel_acc;
        let mode = self.eng.as_ref().map(|e| e.mode).unwrap_or(-1);
        let (fs, fr) = self.eng.as_ref().map(|e| (e.fs, e.fr)).unwrap_or((false, false));
        let bia_e = self.eng.as_ref().map(|e| e.bia_e).unwrap_or(Vec3::ZERO);
        let mut s_eff = os;
        let e_eff;
        if mode == 1 {
            if let (Some(p), true) = (parent, fs) {
                s_eff = os.mul(p.1);
            }
            e_eff = oe + bia_e + if let (Some(p), true) = (parent, fr) { p.2 } else { Vec3::ZERO };
        } else {
            e_eff = oe + bia_e;
        }
        let mut r = rot_matrix(e_eff, def.rot_order);
        let mut bbm = def.billboard;
        if mode == -1 && self.root_rotp > 0 {
            bbm = if self.root_rotp == 2 { 4 } else { 5 };
        }
        if matches!(bbm, 4 | 5 | 6 | 8 | 9) {
            if mode != -1 {
                let mut e_bb = oe + bia_e;
                if fr {
                    if let Some(p) = parent {
                        let z = if mode == 3 { self.eng.as_ref().map(|e| e.snap_e.z).unwrap_or(0.0) } else { p.2.z };
                        e_bb.z = (f64::from(e_bb.z) + f64::from(z)) as f32;
                    }
                }
                r = rot_matrix(e_bb, def.rot_order);
            }
            // case 9: the euler is computed but never used, the base is the cross basis alone (reverse-32 Q4)
            if bbm == 9 {
                r = Basis::IDENTITY;
            }
            r = cam.unwrap_or(Basis::IDENTITY).mul(&r);
        }
        let local = crate::math::compose(s_eff, &r, op, def.coord_order);
        let root_t = Xform::new(Basis::from_scale(self.root_scale), Vec3::ZERO);
        let link = self.eng.clone();
        match (mode, link) {
            (0, Some(l)) => {
                let mut x = root_t.mul(&local);
                x.origin = x.origin + l.spawn_world;
                self.m = x;
                self.s = os;
                self.e = oe;
            }
            (1, Some(_)) => {
                let mut x = root_t.mul(&local);
                x.origin = x.origin + m1off;
                self.m = x;
                self.s = s_eff;
                self.e = e_eff;
            }
            (2 | 8, Some(l)) => {
                let mut lo = local;
                lo.origin = lo.origin + l.spawn_off;
                match parent {
                    Some(p) => {
                        self.m = p.0.mul(&lo);
                        self.s = os.mul(p.1);
                        self.e = oe + p.2;
                    }
                    None => {
                        self.m = l.snap_m.mul(&lo);
                        self.s = os.mul(l.snap_s);
                        self.e = oe + l.snap_e;
                    }
                }
            }
            (3, Some(l)) => {
                let mut lo = local;
                lo.origin = lo.origin + l.spawn_off;
                self.m = l.snap_m.mul(&lo);
                self.s = os.mul(l.snap_s);
                self.e = oe + l.snap_e;
            }
            _ => {
                let mut x = root_t.mul(&local);
                if self.world_axes {
                    if let Some(w) = world_inv {
                        x = Xform::new(w, Vec3::ZERO).mul(&x);
                    }
                }
                self.m = x;
                self.s = os.mul(self.root_scale);
                self.e = oe;
            }
        }
        self.ran = true;
        self.ipbv = if had { self.m.origin - prev_o } else { Vec3::ZERO };
    }

    /// `_eng_child` (emitter.gd:581-630) in the D1 form (`sample_shape` false, `d1_shape` = the D2 result or none).
    pub fn eng_child(&mut self, self_id: usize, it: &ItemDef, sh: Option<&ShapeSample>) -> ChildSpawn {
        let mode = engine_mode(it.pic);
        let (mut fs, mut fr, mut fp) = (it.inf_scale, it.inf_rot, it.inf_pos);
        if matches!(mode, 2 | 3 | 8) {
            fs = true;
            fr = true;
            fp = true;
        } else if mode == 0 {
            fs = false;
            fr = false;
            fp = false;
        }
        let mut v = Vec3::ZERO;
        let mut vel = Vec3::ZERO;
        let mut spawn_w = self.m.xform(v);
        if let Some(d) = sh {
            if matches!(mode, 2 | 3 | 8) {
                v = d.pos;
                vel = self.m.basis.xform(d.vel);
            } else {
                v = Vec3::ZERO;
                spawn_w = d.pos;
                vel = d.vel;
            }
        }
        if it.ipbv != 0 {
            vel = vel + self.ipbv;
        }
        // strict: BIA x (per-item spawn counter before this spawn)
        let key = (!it.is_emitter, it.target, it.kind, it.gend);
        let c = *self.ctr.get(&key).unwrap_or(&0);
        let bia_e = Vec3::from_arr(it.bia).scale(c as f64);
        self.ctr.insert(key, c + 1);
        let link = EngLink {
            mode,
            fs,
            fr,
            fp,
            parent: Some(self_id),
            snap_m: self.m,
            snap_s: self.s,
            snap_e: self.e,
            spawn_off: if matches!(mode, 2 | 3 | 8) { v } else { Vec3::ZERO },
            spawn_world: if matches!(mode, 0 | 1) { spawn_w } else { Vec3::ZERO },
            vtx: sh.map(|d| d.vtx).unwrap_or(-1),
            bia_e,
            snap: matches!(it.pic, 4 | 5 | 6 | 7 | 9),
        };
        ChildSpawn {
            eng: link,
            vel,
            root_scale: self.root_scale,
            stop: if self.stop_at < FOREVER { self.stop_at - self.t } else { FOREVER },
            ratio: 1.0,
        }
    }

    /// `eng_vertex` (emitter.gd:634, vslot +0xc8): live position of vertex `idx` of this emitter's shape.
    pub fn vertex(&self, def: &EmitterDef, models: &[xivsim_xivformats::avfx::Model], idx: i64) -> Vec3 {
        if def.shape.cls == 0 {
            return self.m.origin;
        }
        vertex_pos(&def.shape, &self.st, &self.m, idx, models)
    }
}

/// Values given to a top-level emitter by its timeline item and binder (instance.gd:611-626).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopLevel {
    pub root_scale: Vec3,
    pub root_rotp: i32,
    pub world_axes: bool,
    pub stop: f64,
}

impl Default for TopLevel {
    fn default() -> Self {
        TopLevel { root_scale: Vec3::ONE, root_rotp: 0, world_axes: false, stop: FOREVER }
    }
}

/// `rand_range_life` (engine.gd:4257, unit 14039d6d0): range 0 -> base, no draw.
pub fn rand_range_life(base: f64, range: f64, mode: i64, rng: &mut Rng) -> f64 {
    if range == 0.0 {
        return base;
    }
    let u = f64::from(rng.next() & 0xffff);
    match mode {
        0 | 3 => ((range - (-range)) * u) / 65535.0 + (-range) + base,
        1 | 4 => ((u * range) / 65535.0 + 0.0) + base,
        2 | 5 => ((u * (0.0 - (-range))) / 65535.0 + (-range)) + base,
        _ => base,
    }
}

/// D3 preamble `child_life` (engine.gd:4274): the child's life L and frame ratio. IPbL -> the parent's life; else bOvr
/// -> one draw; else `rand_range_life` of the child's Life record. ratio = base / L when both > 0.
pub fn child_life(life: &LifeRec, item: &ItemDef, parent_life: f64, rng: &mut Rng) -> (f64, f64) {
    let base = life.val;
    let l = if item.ipbl != 0 {
        parent_life
    } else if item.bovr != 0 {
        let r = i64::from(rng.next() & 0xffff);
        let p = ((((2 * item.ovrr + 1) * r) & 0xffff_ffff) as u32) as i32 as i64;
        (((p + ((p >> 31) & 0xffff)) >> 16) + item.ovrv - item.ovrr) as f64
    } else {
        rand_range_life(base, life.val_r, life.kind, rng)
    };
    let ratio = if base > 0.0 && l > 0.0 { base / l } else { 1.0 };
    (l, ratio)
}

/// `emit_pass` up to the spawn calls: which items create how many children this pass. The caller performs, for each
/// creation attempt in order, the CrPr draw ([`Rng::chance`]), the counter update, the shape helper and the spawn
/// (engine.gd:4201-4227); this returns the (item index, attempts) list. `crc` = `curve1_eval(CrC)` at the current age.
pub fn pass_plan(def: &EmitterDef, kind: i64, crc: f64) -> Vec<(usize, i64)> {
    let mut out = Vec::new();
    for (idx, it) in def.items.iter().enumerate() {
        if !(it.active && it.kind == kind && (kind == 0 || it.cnt < 1 || it.gend < 1)) {
            continue;
        }
        let n = if kind == 0 { crc as i64 } else { it.cnt };
        if n > 0 {
            out.push((idx, n));
        }
    }
    out
}

/// The counter value before an increment (`_i16(cnt[idx])`, engine.gd:4218) and the increment itself.
pub fn bump_counter(st: &mut EmitState, idx: usize) -> i64 {
    let c = i64::from(i16_of(st.counters[idx]));
    st.counters[idx] = (st.counters[idx] + 1) & 0xffff;
    c
}

/// `_sc` (engine.gd:4342): a shape curve read with `curve1_eval(D[name], null, age, life, 0)`.
fn sc(k: &KeyCurve, st: &EmitState) -> f64 {
    k.eval(st.age, st.life, 0.0)
}

/// D2 NORM (engine.gd:4247): v * (1 / |v|) (zero vector -> inf / NaN, no guard).
fn spawn_norm(v: Vec3) -> Vec3 {
    let l = v.length();
    v.scale(1.0 / f64::from(l))
}

/// FIN of every D2 helper (engine.gd:4329 `spawn_fin`): modes 2 / 3 / 8 express the result in the emitter's space.
fn spawn_fin(res: &mut ShapeSample, m: &Xform) {
    let det = m.basis.determinant();
    let inv = if det.abs() < 1.175_494_4e-38 { Xform::new(Basis::IDENTITY, -m.origin) } else { m.affine_inverse() };
    res.pos = inv.xform(res.pos);
    res.vel = inv.basis.xform(res.vel);
    res.dir = inv.basis.xform(res.dir);
}

fn emit_vec(models: &[xivsim_xivformats::avfx::Model], mi: i64) -> Option<&xivsim_xivformats::avfx::Model> {
    if mi >= 0 {
        models.get(mi as usize)
    } else {
        None
    }
}

/// D2 shape generators (engine.gd:4351 `spawn_shape`). Draws happen here, in the unit's order. `item_mode` = the item's
/// engine PICd mode (2 / 3 / 8 -> FIN). Model class: `emit_pos` / `emit_normal` / `emit_order` = the AVFX `VEmt` / `VNum`.
pub fn spawn_shape(s: &ShapeDef, st: &mut EmitState, m: &Xform, item_mode: i32, models: &[xivsim_xivformats::avfx::Model], rng: &mut Rng) -> ShapeSample {
    let mut res = ShapeSample { vtx: -1, ..ShapeSample::default() };
    let ang = Vec3::new(sc(&s.an[0], st) as f32, sc(&s.an[1], st) as f32, sc(&s.an[2], st) as f32);
    let r = Xform::from_engine(&rotation_order(ang, s.order)).basis;
    let on = (s.gemt & 2) != 0;
    let ordered = (s.gemt & 1) != 0;
    let (divx, divy) = (s.divx, s.divy);
    let ijs = sc(&s.ijs, st);
    let fdiv = |a: i64, b: i64| if b == 0 { 0 } else { a.wrapping_div(b) };
    let fmod = |a: i64, b: i64| if b == 0 { 0 } else { a.wrapping_rem(b) };
    match s.cls {
        1 => {
            // Cone (1403d1a80): 3 draws A, beta, rho
            let a = f64::from(rng.u16()) * TAU / 65535.0 - PI;
            let ija = sc(&s.ija, st);
            let beta = ((ija - (-ija)) * f64::from(rng.u16())) / 65535.0 + (-ija);
            let d = Vec3::new((beta.sin() * a.sin()) as f32, (-beta.sin() * a.cos()) as f32, beta.cos() as f32);
            let dr = r.xform(d);
            let ins = sc(&s.ins, st);
            let ous = sc(&s.ous, st);
            let rho = ((ous - ins) * f64::from(rng.u16())) / 65535.0 + ins;
            res.pos = m.xform(dr.scale(rho));
            res.dir = spawn_norm(m.basis.xform(dr));
            res.vel = res.dir.scale(ijs);
        }
        5 => {
            // Model (1403da770 + daa50 / dadc0 / db0f0 / db620)
            let Some(md) = emit_vec(models, s.mdno) else { return res };
            let cnt = md.emit_vertices.len() as i64;
            if cnt == 0 {
                return res; // E+0x3c8 == 0: the dispatcher returns before FIN
            }
            let i = if ordered {
                let c = st.cursor;
                st.cursor = (st.cursor + 1) % cnt;
                c
            } else {
                spawn_idx(rng.u16(), cnt)
            };
            let ord = &md.emit_order;
            let vi = if ord.len() as i64 == cnt && i >= 0 && i < cnt && (0..cnt).contains(&i64::from(ord[i as usize])) {
                i64::from(ord[i as usize])
            } else {
                i
            };
            let ev = md.emit_vertices.get(vi.max(0) as usize).copied().unwrap_or(xivsim_xivformats::avfx::EmitVertex {
                position: [0.0; 3],
                normal: [0.0; 3],
                color: [0; 4],
            });
            let vp = Vec3::from_arr(ev.position);
            let vn = Vec3::from_arr(ev.normal);
            if on {
                res.vtx = vi;
                res.pos = m.xform(r.xform(vp));
                res.dir = spawn_norm(m.basis.xform(r.xform(vn)));
            } else {
                res.pos = m.origin;
                res.dir = spawn_norm(m.basis.xform(r.xform(vp)));
            }
            res.vel = res.dir.scale(ijs);
        }
        2 => {
            // ConeModel (1403d4150 + d4420 / d4990 / d4ea0 / d56f0)
            if divx == 0 {
                res.pos = m.origin;
            } else {
                let n = if ordered {
                    let mut n = st.cursor;
                    if n < divx - 1 || n >= (divy + 1) * divx {
                        n = divx - 1;
                    }
                    st.cursor = n + 1;
                    n
                } else {
                    spawn_idx(rng.u16(), divx * divy + 1) + (divx - 1)
                };
                let a = fmod(n, divx) as f64 * TAU / divx as f64;
                let th = (fdiv(n, divx) as f64 * sc(&s.ija, st)) / divy as f64;
                let dr2 = r.xform(Vec3::new((th.sin() * a.sin()) as f32, (-th.sin() * a.cos()) as f32, th.cos() as f32));
                if on {
                    res.vtx = n;
                    res.pos = m.xform(dr2.scale(sc(&s.rad, st)));
                } else {
                    res.pos = m.origin;
                }
                res.dir = spawn_norm(m.basis.xform(dr2));
                res.vel = res.dir.scale(ijs);
            }
        }
        4 => {
            // CylinderModel (1403d7d40 + d8010 / d8520 / d89f0 / d91b0)
            if divx == 0 {
                res.pos = m.origin;
            } else {
                let n2 = if ordered {
                    let n2 = st.cursor;
                    st.cursor = n2 + 1;
                    if st.cursor >= (divy + 1) * divx {
                        st.cursor = 0;
                    }
                    n2
                } else {
                    spawn_idx(rng.u16(), (divy + 1) * divx)
                };
                let phi = fmod(n2, divx) as f64 * TAU / divx as f64;
                let rad = sc(&s.rad, st);
                let hh = sc(&s.len, st);
                let h = if divy != 0 { (((fdiv(n2, divx) as f64 * hh) / divy as f64) - hh * 0.5) / rad } else { 0.0 };
                let loc = Vec3::new((phi.sin() * rad) as f32, ((h + 0.0) * rad) as f32, (phi.cos() * rad) as f32);
                if on {
                    res.vtx = n2;
                    res.pos = m.xform(r.xform(loc));
                    res.dir = spawn_norm(m.basis.xform(r.xform(Vec3::new(phi.sin() as f32, 0.0, phi.cos() as f32))));
                } else {
                    let p = m.xform(r.xform(loc));
                    res.dir = spawn_norm(p - m.origin);
                    res.pos = m.origin;
                }
                res.vel = res.dir.scale(ijs);
            }
        }
        3 => {
            // SphereModel (1403dd810 + 8 generators)
            if divx < 1 {
                res.pos = m.origin;
            } else {
                let n3;
                let mut cur = st.cursor;
                match s.gemt & 7 {
                    0 | 2 => n3 = spawn_idx(rng.u16(), divx * divy - (divx - 1) + 1) + (divx - 1),
                    4 => n3 = spawn_idx(rng.u16(), (divy - 1) * divx) + divx,
                    6 => n3 = spawn_idx(rng.u16(), (divy - 1) * divx + 1) + divx,
                    1 | 3 => {
                        n3 = cur;
                        if cur == 0 {
                            cur = divx;
                        } else {
                            cur += 1;
                            if cur >= divy * divx + 1 {
                                cur = 0;
                            }
                        }
                    }
                    _ => {
                        if divx <= cur {
                            cur += 1;
                            if cur < divy * divx {
                                n3 = cur;
                            } else {
                                cur = divx;
                                n3 = divx;
                            }
                        } else {
                            cur = divx;
                            n3 = divx;
                        }
                    }
                }
                st.cursor = cur;
                let lat = (fdiv(n3, divx) as f64 * PI) / divy as f64;
                let lon = (fmod(n3, divx) as f64 * TAU) / divx as f64;
                let vr = r.xform(Vec3::new((lat.sin() * lon.sin()) as f32, lat.cos() as f32, (lat.sin() * lon.cos()) as f32));
                if on {
                    res.vtx = n3;
                    res.pos = m.xform(vr.scale(sc(&s.rads, st)));
                } else {
                    res.pos = m.origin;
                }
                res.dir = spawn_norm(m.basis.xform(vr));
                res.vel = res.dir.scale(ijs);
            }
        }
        _ => return res,
    }
    if matches!(item_mode, 2 | 3 | 8) {
        spawn_fin(&mut res, m);
    }
    res
}

/// `vertex_pos` (engine.gd:4513, unit particle/1403b0ce0 section 2): live position of vertex `idx` of a shape.
pub fn vertex_pos(s: &ShapeDef, st: &EmitState, m: &Xform, idx: i64, models: &[xivsim_xivformats::avfx::Model]) -> Vec3 {
    let (divx, divy) = (s.divx, s.divy);
    let ang = Vec3::new(sc(&s.an[0], st) as f32, sc(&s.an[1], st) as f32, sc(&s.an[2], st) as f32);
    let r = Xform::from_engine(&rotation_order(ang, s.order)).basis;
    let fdiv = |a: i64, b: i64| if b == 0 { 0 } else { a.wrapping_div(b) };
    let fmod = |a: i64, b: i64| if b == 0 { 0 } else { a.wrapping_rem(b) };
    match s.cls {
        2 => {
            if divx == 0 {
                return m.origin;
            }
            let a = fmod(idx, divx) as f64 * TAU / divx as f64;
            let th = (fdiv(idx, divx) as f64 * sc(&s.ija, st)) / divy as f64;
            let dr = r.xform(Vec3::new((th.sin() * a.sin()) as f32, (-th.sin() * a.cos()) as f32, th.cos() as f32));
            m.xform(dr.scale(sc(&s.rad, st)))
        }
        4 => {
            if divx == 0 {
                return m.origin;
            }
            let phi = fmod(idx, divx) as f64 * TAU / divx as f64;
            let rad = sc(&s.rad, st);
            let hh = sc(&s.len, st);
            let h = if divy != 0 { (((fdiv(idx, divx) as f64 * hh) / divy as f64) - hh * 0.5) / rad } else { 0.0 };
            m.xform(r.xform(Vec3::new((phi.sin() * rad) as f32, ((h + 0.0) * rad) as f32, (phi.cos() * rad) as f32)))
        }
        5 => {
            let Some(md) = emit_vec(models, s.mdno) else { return m.origin };
            if idx < 0 || idx as usize >= md.emit_vertices.len() {
                return m.origin;
            }
            m.xform(r.xform(Vec3::from_arr(md.emit_vertices[idx as usize].position)))
        }
        3 => {
            if idx < 0 || divx < 1 {
                return m.origin;
            }
            let lat = (fdiv(idx, divx) as f64 * PI) / divy as f64;
            let lon = (fmod(idx, divx) as f64 * TAU) / divx as f64;
            let vr = r.xform(Vec3::new((lat.sin() * lon.sin()) as f32, lat.cos() as f32, (lat.sin() * lon.cos()) as f32));
            m.xform(vr.scale(sc(&s.rads, st)))
        }
        _ => m.origin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(cnt: i64, ipbl: i64, bovr: i64, ovrv: i64, ovrr: i64) -> ItemDef {
        ItemDef {
            is_emitter: false,
            active: true,
            target: 0,
            kind: 0,
            cnt,
            pr: 100,
            gend: 0,
            pic: 1,
            bia: [0.0; 3],
            inf_pos: true,
            inf_rot: false,
            inf_scale: false,
            bgd: 0,
            link: -1,
            ipbv: 0,
            ipbl,
            bovr,
            ovrv,
            ovrr,
        }
    }

    #[test]
    fn child_life_branches() {
        let life = LifeRec { val: 30.0, val_r: 0.0, kind: 0 };
        let mut rng = Rng::new();
        assert_eq!(child_life(&life, &item(1, 0, 0, 0, 0), 99.0, &mut rng), (30.0, 1.0));
        assert_eq!(rng, Rng::new(), "range 0: no draw");
        assert_eq!(child_life(&life, &item(1, 1, 0, 0, 0), 60.0, &mut rng), (60.0, 0.5), "IPbL: parent life");
        // bOvr: one draw, L = ((2R+1) u >> 16) + V - R
        let mut a = Rng::new();
        let u = i64::from(a.next() & 0xffff);
        let want = (((5 * u) >> 16) + 10 - 2) as f64;
        let mut b = Rng::new();
        assert_eq!(child_life(&life, &item(1, 0, 1, 10, 2), 0.0, &mut b).0, want);
    }

    #[test]
    fn rand_range_life_modes() {
        let mut a = Rng::new();
        let u = f64::from(a.next() & 0xffff);
        let mut b = Rng::new();
        assert_eq!(rand_range_life(10.0, 4.0, 1, &mut b), (u * 4.0) / 65535.0 + 0.0 + 10.0);
    }
}
