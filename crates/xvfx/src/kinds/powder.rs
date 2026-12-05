//! Powder (type 1) and Line (type 3): a pool of items created from the `Smpl` block on the global stream, simulated
//! on the CPU in 0.1-frame sub-steps, drawn as camera-facing quads (Powder) or a 1 px line list (Line).
//!
//! Item creation: `powder_items` / `powder_fill_models` / `powder_cone_dir` / `powder_pos_pack` (engine.gd:2747-2937;
//! units powder/1403e4ae0, 1403e4460, 1403e4270, 1403e4b2d). Line: `line_smpl` :2636, `line_respawn` :2674, `line_sim`
//! :2701, `line_item_segment` :713 (units line/1403ebd30, 1403ec090, 1403ec550). Powder: `powder_new` :4748,
//! `powder_smpl` :4592, `powder_blockers` :4611, `powder_basis_rows` :4644, `powder_sim_ref` :4821 (x2 passes per frame,
//! POWDER_SIM_PASSES :4588), `powder_build_ref` :4863 (units powder/1403f8ca0, 1403f92f0, 1403fbcc0, 1403f90e0,
//! 1403f99b0, vs_1). Wiring: mesh_particle.gd:345-368 (setup), :1501-1559 (Line frame), :1681-1759 (Powder frame).
//!
//! Numbers: GDScript doubles stay `f64`; values the GDScript stores in a `Vector3` / `Color` / `Vector2` are rounded to
//! `f32` at the same place (`Vec3` arithmetic is float32, `Vector3 * float` casts the double first).

use super::{bits_f, hidden_untextured, plain_curves, ri};
use crate::curve::ColorDef;
use crate::def::{EffectDef, ParticleDef};
use crate::draw::Geometry;
use crate::math::{Vec3, Xform};
use crate::particle::{ptcl_base, ptcl_curve_eval, BaseRolls, ChainOut, GeomIn, KindFrame, ParticleKind, ParticleState, Space};
use crate::rng::{i16_of, i8_of, Rng};
use std::f64::consts::PI;
use xivsim_xivformats::avfx::chunk::{Chunk, ChunkList};
use xivsim_xivformats::avfx::CurveColor;

/// Sim passes per frame (engine.gd:4588 `POWDER_SIM_PASSES`: slot 29 in place + the draw's sim_update).
pub const POWDER_SIM_PASSES: usize = 2;

/// `_f32` (engine.gd:2663): a double rounded to float32.
fn f32r(x: f64) -> f64 {
    f64::from(x as f32)
}

/// The item-creation block (engine.gd:2610 `smpl_from_raw`, keys = engine offsets).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemsS {
    pub f00: f64,
    pub f04: f64,
    pub f08: f64,
    pub f38: f64,
    pub f3c: f64,
    pub f40: f64,
    pub f44: f64,
    /// f48..f5c roll bases, f60..f74 roll half ranges.
    pub bases: [f64; 6],
    pub rngs: [f64; 6],
    pub f78: f64,
    pub f7c: f64,
    pub f80: f64,
    pub f84: f64,
    pub n: i64,
    pub dirmode: i64,
    pub posmode: i64,
    pub tcols: i64,
    pub trows: i64,
    pub texrand: i64,
    pub pos_model: i64,
    pub bind_model: i64,
    pub flip: i64,
    pub indep: i64,
    pub div: i64,
    pub g: i64,
    pub life_g: i64,
    pub life_r: i64,
}

impl ItemsS {
    pub fn from_raw(sm: Option<&Chunk>) -> ItemsS {
        let f = |t: &str| bits_f(ri(sm, t, 0));
        let i = |t: &str| ri(sm, t, 0);
        ItemsS {
            f00: f("CrAX"),
            f04: f("CrAY"),
            f08: f("CrAZ"),
            f38: f("SRX0"),
            f3c: f("SRX1"),
            f40: f("SRY0"),
            f44: f("SRY1"),
            bases: [f("RIX"), f("RIY"), f("RIZ"), f("RAX"), f("RAY"), f("RAZ")],
            rngs: [f("RBX"), f("RBY"), f("RBZ"), f("RVX"), f("RVY"), f("RVZ")],
            f78: f("VMin"),
            f7c: f("VMax"),
            f80: f("IRD0"),
            f84: f("IRD1"),
            n: i("CCnt"),
            dirmode: i("SIDT"),
            posmode: i("SIPT"),
            tcols: i("UvCU"),
            trows: i("UvCV"),
            texrand: i("UvNR"),
            pos_model: i("IJMN"),
            bind_model: i("VBMN"),
            flip: i64::from(i("bRUV") != 0),
            indep: i64::from(i("bSRL") != 0),
            div: i64::from(i16_of(ri(sm, "CrIC", 1))),
            g: i64::from(i8_of(ri(sm, "BlkN", 1))),
            life_g: i64::from(i8_of(ri(sm, "CrI", 0))),
            life_r: i64::from(i8_of(ri(sm, "CrIR", 0))),
        }
    }
}

/// The sim / builder block (engine.gd:2636 `line_smpl` + :4592 `powder_smpl`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SimS {
    pub ca: Vec3,
    pub cg: Vec3,
    pub ird0: f64,
    pub ird1: f64,
    pub llin: f64,
    pub llax: f64,
    pub cril: i64,
    pub crlr: i64,
    pub bcrn: bool,
    pub bbnp: bool,
    pub bsnp: bool,
    pub sipt: i64,
    pub vbmn: i64,
    /// Frms: unsigned for the Line, signed i16 for the Powder.
    pub t: [f64; 4],
    /// Cols bytes as float32 colours in 0..255 (255 when the block is short).
    pub c: [[f32; 4]; 4],
    pub pvt: [f32; 2],
    pub sb: [f32; 2],
    pub se: [f32; 2],
    pub sc: f64,
    pub ucu: i64,
    pub ucv: i64,
    pub uiv: i64,
    pub uvlc: i64,
}

impl SimS {
    pub fn from_raw(sm: Option<&Chunk>, powder: bool) -> SimS {
        let f = |t: &str| bits_f(ri(sm, t, 0));
        let v3 = |a: &str, b: &str, c: &str| Vec3::new(f(a) as f32, f(b) as f32, f(c) as f32);
        let bytes = |t: &str| sm.and_then(|s| s.child(t)).filter(|c| c.is_leaf()).map(|c| c.raw().to_vec()).unwrap_or_default();
        let fb = bytes("Frms");
        let cb = bytes("Cols");
        let mut t = [0.0f64; 4];
        let mut c = [[255.0f32; 4]; 4];
        for i in 0..4 {
            if fb.len() >= 8 {
                let u = u16::from_le_bytes([fb[i * 2], fb[i * 2 + 1]]);
                t[i] = if powder { f64::from(u as i16) } else { f64::from(u) };
            }
            if cb.len() >= 16 {
                c[i] = [f32::from(cb[i * 4]), f32::from(cb[i * 4 + 1]), f32::from(cb[i * 4 + 2]), f32::from(cb[i * 4 + 3])];
            }
        }
        SimS {
            ca: v3("CAX", "CAY", "CAZ"),
            cg: v3("CGX", "CGY", "CGZ"),
            ird0: f("FltR"),
            ird1: f("FltS"),
            llin: f("LLin"),
            llax: f("LLax"),
            cril: i64::from(i16_of(ri(sm, "CrIL", 0))),
            crlr: i64::from(i16_of(ri(sm, "CrLR", 0))),
            bcrn: ri(sm, "bCrN", 0) != 0,
            bbnp: ri(sm, "bBnP", 0) != 0,
            bsnp: ri(sm, "bSnP", 0) != 0,
            sipt: i64::from(i8_of(ri(sm, "SIPT", 0))),
            vbmn: i64::from(i8_of(ri(sm, "VBMN", -1))),
            t,
            c,
            pvt: [f("PvtX") as f32, f("PvtY") as f32],
            sb: [f("SBX") as f32, f("SBY") as f32],
            se: [f("SEX") as f32, f("SEY") as f32],
            sc: f("SC"),
            ucu: i64::from(i8_of(ri(sm, "UvCU", 1))),
            ucv: i64::from(i8_of(ri(sm, "UvCV", 1))),
            uiv: i64::from(i8_of(ri(sm, "UvIv", 0))),
            uvlc: i64::from(i8_of(ri(sm, "UvLC", 0))),
        }
    }
}

/// One pool item: the creation fields of `_new_item` (engine.gd:2770) and the run state of the sims.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub age: f64,
    pub vdir: Vec3,
    pub dir_len: f64,
    pub pos_len: f64,
    pub bind_len: f64,
    pub life: i64,
    pub tex: i64,
    pub flip: i64,
    pub roll: [i64; 6],
    pub pos: [i64; 3],
    pub bind: [i64; 3],
    pub dir: [i64; 3],
    pub b4d: i64,
    pub b4e: i64,
    /// -1 = no run state yet (the sims create it on first contact: state 0).
    pub state: i32,
    pub p: Vec3,
    pub prev: Vec3,
    pub vel: Vec3,
    /// Line: the previous direction of the item (frozen frames reuse it).
    pub pv: Vec3,
}

/// One model of `powder_models` (engine.gd:4658): index list = VNum, vertex = VEmt position + normal.
#[derive(Clone, Debug, Default)]
pub struct PModel {
    pub idx: Vec<i64>,
    pub v: Vec<(Vec3, Vec3)>,
}

/// `powder_models` (engine.gd:4658): every model of the effect, filled only for the two the Smpl names.
pub fn powder_models(eff: &EffectDef, sm: Option<&Chunk>) -> Vec<PModel> {
    let need = [i64::from(i8_of(ri(sm, "IJMN", -1))), i64::from(i8_of(ri(sm, "VBMN", -1)))];
    eff.file
        .models
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if !need.contains(&(i as i64)) {
                return PModel::default();
            }
            PModel {
                idx: m.emit_order.iter().map(|e| i64::from(*e)).collect(),
                v: m.emit_vertices.iter().map(|e| (Vec3::from_arr(e.position), Vec3::from_arr(e.normal))).collect(),
            }
        })
        .collect()
}

fn pu(rng: &mut Rng) -> f64 {
    f64::from(rng.next() & 0xffff)
}

/// The unit's lerp(a, b) with one draw: `((b - a) * u) / 65535 + a`.
fn plerp(a: f64, b: f64, rng: &mut Rng) -> f64 {
    ((b - a) * pu(rng)) / 65535.0 + a
}

/// FUN_14040e820 / FUN_14040e8f0 (engine.gd:2747 `powder_pos_pack`).
fn pos_pack(p: Vec3, k: f64, wide: bool) -> (f64, [i64; 3]) {
    let (x, y, z) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
    let mut ln = (x * x + y * y + z * z).sqrt();
    let mut c = [0i64; 3];
    if ln > 0.0 {
        for (i, v) in [x, y, z].iter().enumerate() {
            c[i] = (v / ln * k) as i64;
        }
    } else {
        ln = 0.0;
    }
    for v in c.iter_mut() {
        *v = i64::from(if wide { i16_of(*v) } else { i8_of(*v) });
    }
    (ln, c)
}

/// FUN_140404980 cone_dir (engine.gd:2761): two draws (y then phi).
fn cone_dir(a1: f64, a2: f64, rng: &mut Rng) -> Vec3 {
    let c1 = a1.cos();
    let c2 = a2.cos();
    let y = c1 - (c1 - c2) * (pu(rng) / 65535.0 + 0.0);
    let s = y.acos().sin();
    let phi = (pu(rng) * 2.0 * PI) / 65535.0 + 0.0;
    Vec3::new((phi.sin() * s) as f32, y as f32, (phi.cos() * s) as f32)
}

/// 1403e4460 item_fill_models (engine.gd:2777).
fn fill_models(s: &ItemsS, items: &mut [Item], models: &[PModel], rng: &mut Rng) {
    let n = s.n.max(0) as usize;
    let g = s.g.max(1) as usize;
    let wide = s.bind_model == -1;
    let m = s.pos_model;
    let usable = |m: i64| m >= 0 && (m as usize) < models.len() && !models[m as usize].idx.is_empty();
    let vtx = |mm: &PModel, k: usize| mm.v.get(mm.idx[k].max(0) as usize).copied().unwrap_or((Vec3::ZERO, Vec3::ZERO));
    if (s.posmode == 1 || s.dirmode == 5) && usable(m) {
        let mm = &models[m as usize];
        let mut k = 0usize;
        for i in 0..n {
            let vv = vtx(mm, k);
            if i % g < 1 {
                if s.posmode == 1 {
                    let pz = plerp(-s.f08, s.f08, rng) + f64::from(vv.0.z);
                    let py = plerp(-s.f04, s.f04, rng) + f64::from(vv.0.y);
                    let px = plerp(-s.f00, s.f00, rng) + f64::from(vv.0.x);
                    let (l, c) = pos_pack(Vec3::new(px as f32, py as f32, pz as f32), if wide { 32000.0 } else { 100.0 }, wide);
                    items[i].pos_len = l;
                    items[i].pos = c;
                }
                if s.dirmode == 5 {
                    items[i].vdir = vv.1;
                }
                k = (k + 1) % mm.idx.len();
            } else {
                let h = items[i - i % g].clone();
                items[i].vdir = h.vdir;
                items[i].pos = h.pos;
                items[i].pos_len = h.pos_len;
            }
        }
    }
    let mb = s.bind_model;
    if usable(mb) {
        let mm = &models[mb as usize];
        let mut kb = 0usize;
        for i in 0..n {
            let vv = vtx(mm, kb);
            if i % g < 1 {
                let pz = plerp(-s.f08, s.f08, rng) + f64::from(vv.0.z);
                let py = plerp(-s.f04, s.f04, rng) + f64::from(vv.0.y);
                let px = plerp(-s.f00, s.f00, rng) + f64::from(vv.0.x);
                let ln = (px * px + py * py + pz * pz).sqrt();
                if ln <= 0.0 {
                    items[i].bind = [0, 0, 0];
                    items[i].bind_len = 0.0;
                } else {
                    items[i].bind = [px, py, pz].map(|v| i64::from(i8_of((v / ln * 100.0) as i64)));
                    items[i].bind_len = ln;
                }
                kb = (kb + 1) % mm.idx.len();
            } else {
                let h = items[i - i % g].clone();
                items[i].bind = h.bind;
                items[i].bind_len = h.bind_len;
            }
        }
    }
}

/// 1403e4ae0 item_fill_random + 1403e4270 item_pool_create (engine.gd:2832 `powder_items`): the n items, drawing from
/// the global stream in the unit's order. Divisions by zero of the unit (G, CrIC, texture grid) are taken as 1 / 0.
pub fn powder_items(s0: &ItemsS, models: &[PModel], rng: &mut Rng) -> Vec<Item> {
    let mut s = s0.clone();
    s.g = s.g.max(1);
    let n = s.n.max(0) as usize;
    let mut items: Vec<Item> = (0..n).map(|_| Item { state: -1, ..Item::default() }).collect();
    if s.posmode != 2 {
        fill_models(&s, &mut items, models, rng);
    }
    let g = s.g as usize;
    let gc = s.trows * s.tcols;
    let wide = s.bind_model == -1;
    let dv = s.div.max(1);
    let tau = 2.0 * PI;
    for i in 0..n {
        items[i].age = 0.0;
        let mut vec = Vec3::ZERO;
        if s.dirmode == 1 {
            vec = cone_dir(s.f80, s.f84, rng);
        }
        let j = i % g;
        let h = items[i - j].clone();
        if s.posmode == 0 {
            if j < 1 {
                let p = if s.dirmode == 1 {
                    let ux = pu(rng);
                    let uy = pu(rng);
                    let uz = pu(rng);
                    Vec3::new(
                        ((s.f00 * ux / 65535.0) * f64::from(vec.x)) as f32,
                        ((s.f04 * uy / 65535.0) * f64::from(vec.y)) as f32,
                        ((s.f08 * uz / 65535.0) * f64::from(vec.z)) as f32,
                    )
                } else {
                    let px = plerp(-s.f00, s.f00, rng);
                    let py = plerp(-s.f04, s.f04, rng);
                    let pz = plerp(-s.f08, s.f08, rng);
                    Vec3::new(px as f32, py as f32, pz as f32)
                };
                let (l, c) = pos_pack(p, if wide { 32000.0 } else { 100.0 }, wide);
                items[i].pos_len = l;
                items[i].pos = c;
            } else {
                items[i].pos = h.pos;
                items[i].pos_len = h.pos_len;
            }
        }
        let mut d = match s.dirmode {
            0 => {
                let y = 1.0 - ((2.0 * pu(rng)) / 65535.0 + 0.0);
                let sn = y.acos().sin();
                let phi = (pu(rng) * tau) / 65535.0 + 0.0;
                Vec3::new((phi.sin() * sn) as f32, y as f32, (phi.cos() * sn) as f32)
            }
            1 => vec,
            2 => Vec3::new(1.0, 0.0, 0.0),
            3 => Vec3::new(0.0, 1.0, 0.0),
            4 => Vec3::new(0.0, 0.0, 1.0),
            _ => items[i].vdir,
        };
        let dd = f64::from(d.x) * f64::from(d.x) + f64::from(d.y) * f64::from(d.y) + f64::from(d.z) * f64::from(d.z);
        if dd > 1.0e-5 {
            let l = dd.sqrt() as f32;
            d = Vec3::new(d.x / l, d.y / l, d.z / l);
        }
        let mut tex = 0i64;
        if s.texrand != 0 {
            let mm = (pu(rng) as i64) * (s.texrand + 1);
            if gc > 0 {
                tex = ((mm + ((mm >> 31) & 0xffff)) >> 16) % gc;
            }
        }
        items[i].tex = tex & 0x7fff;
        let b;
        if s.indep == 0 {
            items[i].b4d = i64::from(i8_of((plerp(s.f38, s.f3c, rng) * 50.0) as i64));
            b = i64::from(i8_of((plerp(s.f40, s.f44, rng) * 50.0) as i64));
        } else {
            b = i64::from(i8_of((plerp(s.f38, s.f3c, rng) * 50.0) as i64));
            items[i].b4d = b;
        }
        items[i].b4e = b;
        if j < 1 {
            let gi = (i / g) as i64;
            let speed = plerp(s.f78, s.f7c, rng);
            d = d.scale(speed);
            let mut rolls = [0i64; 6];
            for q in 0..6 {
                let r = s.rngs[q];
                rolls[q] = i64::from(i16_of((((plerp(-r, r, rng) + s.bases[q]) * 1024.0) / tau) as i64));
            }
            items[i].roll = rolls;
            let (x, y, z) = (f64::from(d.x), f64::from(d.y), f64::from(d.z));
            let ln = (x * x + y * y + z * z).sqrt();
            if ln <= 0.0 {
                items[i].dir_len = 0.0;
                items[i].dir = [0, 0, 0];
            } else {
                items[i].dir_len = ln;
                items[i].dir = [x, y, z].map(|v| i64::from(i8_of((v / ln * 100.0) as i64)));
            }
            items[i].life = i64::from(i16_of(i64::from(i8_of(s.life_g)) * (gi / dv)));
            if s.life_r != 0 {
                items[i].life = i64::from(i16_of(items[i].life + (((pu(rng) as i64) * (s.life_r + 1)) >> 16)));
            }
            items[i].flip = if s.flip != 0 { ((pu(rng) as i64) * 2) >> 16 } else { 0 };
        } else {
            items[i].dir = h.dir;
            items[i].dir_len = h.dir_len;
            let mut rl = h.roll;
            rl[2] = i64::from(i16_of(h.roll[2] - (((j as f64) / (g as f64)) * -1024.0) as i64));
            items[i].roll = rl;
            items[i].life = h.life;
            items[i].flip = h.flip;
        }
    }
    items
}

/// Unit 1403ec090 line_item_respawn / powder sprite_start 1403fbcc0 (engine.gd:2674 `line_respawn`). `a` = local kept
/// (BindParent or SIPT 2), `b` = the 32000 position scale (SIPT 2 or VBMN -1).
fn respawn(it: &mut Item, w: &Xform, a: bool, b: bool, emitting: bool) {
    if !emitting {
        it.state = 0;
        return;
    }
    it.state = 1;
    it.age = 0.0;
    let r = it.pos_len;
    let k = if b { 32000.0 } else { 100.0 };
    let pa = Vec3::new((it.pos[0] as f64 / k * r) as f32, (it.pos[1] as f64 / k * r) as f32, (it.pos[2] as f64 / k * r) as f32);
    let v = it.dir_len;
    let vv = Vec3::new((it.dir[0] as f64 / 100.0 * v) as f32, (it.dir[1] as f64 / 100.0 * v) as f32, (it.dir[2] as f64 / 100.0 * v) as f32);
    if a {
        it.p = pa;
        it.prev = pa;
        it.vel = vv;
    } else {
        it.p = w.xform(pa);
        it.prev = it.p;
        it.vel = w.basis.xform(vv);
    }
}

fn ensure_state(it: &mut Item) {
    if it.state < 0 {
        it.state = 0;
        it.p = Vec3::ZERO;
        it.prev = Vec3::ZERO;
        it.vel = Vec3::ZERO;
    }
}

/// Unit 1403ebd30 line_sim (engine.gd:2701): sub-steps of 0.1 (float32) for min(dt, 10); the CrIL jitter draws one
/// value per alive item and sub-step when CrIL > 0.
pub fn line_sim(items: &mut [Item], s: &SimS, w: &Xform, dt: f64, emitting: bool, rng: &mut Rng) {
    let mut t = f32r(dt.min(10.0));
    let a = s.bbnp || s.sipt == 2;
    let b = s.sipt == 2 || s.vbmn == -1;
    while 0.0 < t {
        for it in items.iter_mut() {
            if it.state < 0 {
                ensure_state(it);
                it.age = 0.0;
            }
            it.age = f32r(it.age + 0.1);
            if it.state == 0 {
                if f64::from(i16_of(it.life)) <= it.age {
                    respawn(it, w, a, b, emitting);
                }
            } else if it.state == 1 {
                it.vel = it.vel.mul(s.ca);
                if s.vbmn == -1 || 0.0 < it.age * s.ird1 + s.ird0 {
                    it.p = it.p + it.vel.scale(0.1);
                }
                if s.cril > 0 {
                    let r = i64::from(rng.next() & 0xffff);
                    let mut k = (s.crlr * 2 + 1) * r;
                    if k < 0 {
                        k += 0xffff;
                    }
                    if ((s.cril + ((k >> 16) - s.crlr)) as f64) <= it.age {
                        if s.bcrn {
                            respawn(it, w, a, b, emitting);
                        } else {
                            it.state = 2;
                        }
                    }
                }
            }
        }
        t = f32r(t + f32r(-0.1));
    }
}

/// One Line segment: END-colour vertex, BEGIN-colour vertex (p0 + d), their colours.
pub type Segment = ([f32; 3], [f32; 3], [f32; 4], [f32; 4]);

/// A Line segment (engine.gd:713 `line_item_segment`, unit line/1403ec550 loop body). Returns (p0, p1, col0, col1) or
/// `None` for an item not alive; updates the item's `prev` / `pv`. `3.14159274` is the unit's float constant and
/// `minf(maxf(x, 0), 1)` keeps the GDScript NaN behaviour (NaN -> 0), hence the two clippy allowances.
#[allow(clippy::too_many_arguments, clippy::approx_constant, clippy::manual_clamp)]
pub fn line_segment(it: &mut Item, s: &SimS, w: &Xform, cb: [f32; 4], ce: [f32; 4], root: Vec3, frame_delta: f64) -> Option<Segment> {
    let avg = (f64::from(root.y) + f64::from(root.x) + f64::from(root.z)) / 3.0;
    let mut min_len = avg * s.llin;
    let mut max_len = avg * s.llax;
    let mut k = 1.0f64;
    if s.bsnp {
        k = (f64::from(w.basis.column(0).length()) + f64::from(w.basis.column(1).length()) + f64::from(w.basis.column(2).length())) / 3.0;
        min_len *= k;
        max_len *= k;
    }
    if it.state != 1 {
        return None;
    }
    let t = it.age;
    let t2 = t * t;
    let cg = s.cg;
    let mut p = it.p + Vec3::new((t2 * f64::from(cg.x) * 0.5) as f32, (t2 * f64::from(cg.y) * 0.5) as f32, (t2 * f64::from(cg.z) * 0.5) as f32);
    if s.sipt != 2 {
        let bind = s.bbnp;
        if s.vbmn != -1 {
            let ww = (t * s.ird1 + s.ird0).max(0.0).min(1.0);
            let blend = 0.5 - (ww * 3.14159274).cos() * 0.5;
            let bs = it.bind_len;
            let bv = Vec3::new(it.bind[0] as f32, it.bind[1] as f32, it.bind[2] as f32);
            let mut l = Vec3::new(bv.x / 100.0, bv.y / 100.0, bv.z / 100.0).scale(bs);
            if !bind {
                l = w.xform(l);
            }
            p = p + (l - p).scale(blend);
        }
        if bind {
            p = w.xform(p);
        }
    }
    let c = colour_at(t, &s.t, &s.c);
    let v_end = [(f64::from(c[0]) / 255.0 * f64::from(ce[0])) as f32, (f64::from(c[1]) / 255.0 * f64::from(ce[1])) as f32, (f64::from(c[2]) / 255.0 * f64::from(ce[2])) as f32, (f64::from(c[3]) / 255.0 * f64::from(ce[3])) as f32];
    let v_beg = [(f64::from(c[0]) / 255.0 * f64::from(cb[0])) as f32, (f64::from(c[1]) / 255.0 * f64::from(cb[1])) as f32, (f64::from(c[2]) / 255.0 * f64::from(cb[2])) as f32, (f64::from(c[3]) / 255.0 * f64::from(cb[3])) as f32];
    let mut d;
    if frame_delta <= 0.0 {
        d = it.pv;
    } else {
        d = p - it.prev;
        it.pv = d;
    }
    let ln = f64::from(d.length());
    if ln > 0.0 {
        let m = min_len.max(ln).min(max_len) * k;
        d = d.scale(1.0 / ln).scale(m);
    }
    it.prev = p;
    Some((p.to_arr(), (p + d).to_arr(), v_end, v_beg))
}

/// The Line Frms / Cols colour gradient (line_item_segment, engine.gd:740-756): before the first key time the first
/// colour, after the last the last one, between them a linear blend (255 white when no segment matches).
fn colour_at(age: f64, tk: &[f64; 4], ck: &[[f32; 4]; 4]) -> [f32; 4] {
    let lerp = |c0: [f32; 4], c1: [f32; 4], a: f64| {
        let l = |i: usize| (f64::from(c0[i]) + (f64::from(c1[i]) - f64::from(c0[i])) * a) as f32;
        [l(0), l(1), l(2), l(3)]
    };
    if tk[0] < age {
        if age < tk[3] {
            for j in 1..4 {
                if age < tk[j] {
                    return lerp(ck[j - 1], ck[j], (age - tk[j - 1]) / (tk[j] - tk[j - 1]));
                }
            }
            return [255.0; 4];
        }
        return ck[3];
    }
    ck[0]
}

/// Powder colour gradient (powder_build_ref :4906-4920): key times `int(Frms[k]) + jitter` after the first.
fn powder_colour(age: f64, tk: &[f64; 4], ck: &[[f32; 4]; 4], rnd: i64) -> [f32; 4] {
    let tki = |k: usize| (tk[k] as i64 + rnd) as f64;
    let mut cc = ck[0];
    if age > f64::from(tk[0] as i32) {
        if age < tki(3) {
            for k in 1..4 {
                if age < tki(k) {
                    let t0 = tki(k - 1);
                    let a = (age - t0) / (tki(k) - t0);
                    let (c0, c1) = (ck[k - 1], ck[k]);
                    let l = |i: usize| (f64::from(c0[i]) + (f64::from(c1[i]) - f64::from(c0[i])) * a) as f32;
                    cc = [l(0), l(1), l(2), l(3)];
                    break;
                }
            }
        } else {
            cc = ck[3];
        }
    }
    cc
}

/// Unit 1403f92f0 sim_update (engine.gd:4821 `powder_sim_ref`, one pass), dst == src.
pub fn powder_sim(items: &mut [Item], s: &SimS, jit: &[i64], w: &Xform, dt: f64) {
    let mut t = f32r(dt.min(10.0));
    let local = s.bbnp || s.sipt == 2;
    let short_mode = s.sipt == 2 || s.vbmn == -1;
    let cells = (s.ucv * s.ucu) & 0xffff;
    let end = |it: &mut Item| {
        if !s.bcrn {
            it.state = 2;
        } else {
            respawn(it, w, local, short_mode, true);
        }
    };
    while 0.0 < t {
        for (idx, it) in items.iter_mut().enumerate() {
            ensure_state(it);
            it.age = f32r(it.age + 0.1);
            let age = it.age;
            match it.state {
                0 => {
                    if f64::from(i16_of(it.life)) <= age {
                        respawn(it, w, local, short_mode, true);
                    }
                }
                1 => {
                    it.vel = it.vel.mul(s.ca);
                    if s.vbmn == -1 || 0.0 < age * s.ird1 + s.ird0 {
                        it.p = it.p + it.vel.scale(0.1);
                    }
                    if s.cril > 0 && ((jit[idx] + s.cril) as f64) <= age {
                        end(it);
                    }
                    if s.uvlc > 0 {
                        let a2 = it.age;
                        let q = if s.uiv != 0 { cvt_i32(a2 / s.uiv as f64) & 0xffff } else { 0 };
                        if cells * s.uvlc <= q + (it.tex & 0x7fff) {
                            end(it);
                        }
                    }
                }
                _ => {}
            }
        }
        t = f32r(t + f32r(-0.1));
    }
}

/// GDScript `int(x)` of a double (truncation; inf / nan -> the cvttss2si 0x80000000 result the comment cites).
fn cvt_i32(x: f64) -> i64 {
    if x.is_finite() {
        x as i64
    } else {
        i64::from(i32::MIN)
    }
}

/// `powder_basis_rows` (engine.gd:4644): SBDT 1..4 = rows of the parent matrix (unit powder_orientation_and_scale_order
/// section 3), every other value the camera rows.
pub fn powder_basis_rows(sbdt: i64, p: [Vec3; 3], es: Vec3, cam: [Vec3; 3]) -> [Vec3; 3] {
    let div = |v: Vec3, d: f32| Vec3::new(v.x / d, v.y / d, v.z / d);
    match sbdt {
        1 => [p[0], -p[2], p[1]],
        2 => [p[0], p[1], p[2]],
        3 => [div(p[0], es.x), -div(p[2], es.z), div(p[1], es.y)],
        4 => [div(p[0], es.x), div(p[1], es.y), div(p[2], es.z)],
        _ => cam,
    }
}

/// Unit 1403f99b0 powder_build + vs_1 (engine.gd:4863 `powder_build_ref`): per alive item four corners in the basis B,
/// rotated by the roll angles, colour `c/255 x inst_col`, texture cell UVs, indices `b+3, b+1, b, b, b+2, b+3`.
/// (`3.1415927` = the GDScript / unit constant, not `PI`.)
#[allow(clippy::approx_constant)]
pub fn powder_build(items: &[Item], s: &SimS, jit: &[i64], w: &Xform, eff: Vec3, b: [Vec3; 3]) -> Geometry {
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut cols = Vec::new();
    let mut ind = Vec::new();
    let cg = s.cg;
    let (mut sx, mut sy) = (1.0f64, 1.0f64);
    if s.bsnp {
        sx = f64::from(w.basis.column(0).length());
        sy = f64::from(w.basis.column(1).length());
    }
    let ucu = s.ucu.max(1);
    let ucv = s.ucv.max(1);
    let cells = (s.ucu * s.ucv) & 0xffff;
    let step_u = 0x7fff / ucu;
    let step_v = 0x7fff / ucv;
    let tau_k = 6.2831855f64 * 0.0009765625;
    for (idx, it) in items.iter().enumerate() {
        if it.state != 1 {
            continue;
        }
        let age = it.age;
        // 1. centre (1403f90e0)
        let a2 = age * age;
        let p = it.p;
        let mut c = Vec3::new((a2 * f64::from(cg.x) * 0.5 + f64::from(p.x)) as f32, (a2 * f64::from(cg.y) * 0.5 + f64::from(p.y)) as f32, (a2 * f64::from(cg.z) * 0.5 + f64::from(p.z)) as f32);
        if s.sipt != 2 {
            if s.vbmn != -1 {
                let mut wt = (age * s.ird1 + s.ird0).clamp(0.0, 1.0);
                wt = 0.5 - (wt * 3.1415927).cos() * 0.5;
                let bl = it.bind_len;
                let mut bp = Vec3::new((it.bind[0] as f64 / 100.0 * bl) as f32, (it.bind[1] as f64 / 100.0 * bl) as f32, (it.bind[2] as f64 / 100.0 * bl) as f32);
                if !s.bbnp {
                    bp = w.xform(bp);
                }
                c = (bp - c).scale(wt) + c;
            }
            if s.bbnp {
                c = w.xform(c);
            }
        }
        // 2. colour
        let cc = powder_colour(age, &s.t, &s.c, jit[idx]);
        let col = [(f64::from(cc[0]) / 255.0) as f32, (f64::from(cc[1]) / 255.0) as f32, (f64::from(cc[2]) / 255.0) as f32, (f64::from(cc[3]) / 255.0) as f32];
        // 3. texture cell
        let mut tex = it.tex & 0x7fff;
        if s.uiv > 0 {
            let cur = cvt_i32(age / s.uiv as f64) + tex;
            if s.uvlc < 0 && -s.uvlc * cells <= cur {
                tex = cells - 1;
            } else {
                tex = if cells > 0 { cur % cells } else { 0 };
            }
        }
        let u0 = i64::from(i16_of((step_u & 0xffff) * (tex % ucu)));
        let v0 = i64::from(i16_of((step_v & 0xffff) * (tex / ucu)));
        let u1 = i64::from(i16_of(u0 + step_u));
        let v1 = i64::from(i16_of(v0 + step_v));
        let flip = (it.flip & 1) != 0;
        // 4. size over the life
        let tt = if s.cril > 0 { (age / s.cril as f64).powf(s.sc) } else { 0.0 };
        let ww = (((f64::from(s.se[0]) - f64::from(s.sb[0])) * tt + f64::from(s.sb[0])) * f64::from(i8_of(it.b4d)) / 50.0) * sx;
        let hh = (((f64::from(s.se[1]) - f64::from(s.sb[1])) * tt + f64::from(s.sb[1])) * f64::from(i8_of(it.b4e)) / 50.0) * sy;
        // 5. roll angles
        let rl = it.roll;
        let ang = |r: i64, v: i64| ((((v as f64) * age) as i64 + r) & 0x3ff) as f64 * tau_k;
        let (e0, e1, e2) = (ang(rl[0], rl[3]), ang(rl[1], rl[4]), ang(rl[2], rl[5]));
        // 6. corners
        let (pvx, pvy) = (f64::from(s.pvt[0]), f64::from(s.pvt[1]));
        let mut x1 = ww * pvx + ww;
        let mut x0 = ww * pvx - ww;
        let mut y1 = hh * pvy + hh;
        let mut y0 = hh * pvy - hh;
        if !s.bsnp {
            x0 *= f64::from(eff.x);
            x1 *= f64::from(eff.x);
            y0 *= f64::from(eff.y);
            y1 *= f64::from(eff.y);
        }
        // 7. vs_1
        let (sxa, sya, sza) = (e0.sin(), e1.sin(), e2.sin());
        let (cxa, cya, cza) = (e0.cos(), e1.cos(), e2.cos());
        let base = pos.len() as u32;
        for (x, y) in [(x0, y1), (x1, y1), (x0, y0), (x1, y0)] {
            let pp = x * cza - y * sza;
            let qq = y * cza + x * sza;
            let o = b[0].scale(pp * cya + sxa * qq * sya) + b[1].scale(cxa * qq) + b[2].scale(sxa * qq * cya - pp * sya);
            pos.push((c + o).to_arr());
            cols.push(col);
        }
        let (ua, ub) = if flip { (u1, u0) } else { (u0, u1) };
        let k32 = 32767.0f64;
        let uvf = |a: i64, b: i64| [(a as f64 / k32) as f32, (b as f64 / k32) as f32];
        uvs.extend_from_slice(&[uvf(ua, v0), uvf(ub, v0), uvf(ua, v1), uvf(ub, v1)]);
        ind.extend_from_slice(&[base + 3, base + 1, base, base, base + 2, base + 3]);
    }
    if ind.is_empty() {
        return Geometry::Default;
    }
    Geometry::Mesh { pos, uv: uvs, col: cols, idx: ind }
}

/// `powder_blockers` (engine.gd:4611): the inputs the 1:1 pool cannot take (empty = the pool path).
pub fn powder_blockers(eff: &EffectDef, p: &ParticleDef) -> Vec<&'static str> {
    let raw = &p.src.raw;
    let mut out = Vec::new();
    let Some(sm) = raw.child("Smpl") else {
        out.push("no raw Smpl");
        return out;
    };
    if ri(Some(raw), "bSCt", 1) != 1 {
        out.push("bSCt 0 (single sprite)");
    }
    let dat = raw.child("Data");
    if ri(dat, "bLgt", 0) != 0 {
        out.push("lightning draw 1403fcd30");
    }
    if ri(dat, "bMV", 0) != 0 || ri(dat, "bLoc", 0) != 0 {
        out.push("distance emission / follow parent");
    }
    let sm = Some(sm);
    let sipt = i64::from(i8_of(ri(sm, "SIPT", 0)));
    let sidt = i64::from(i8_of(ri(sm, "SIDT", 0)));
    let mi = i64::from(i8_of(ri(sm, "IJMN", -1)));
    let vb = i64::from(i8_of(ri(sm, "VBMN", -1)));
    if sipt == 2 {
        out.push("SIPT 2");
    }
    let md = &eff.file.models;
    let has_order = |m: i64| m >= 0 && (m as usize) < md.len() && !md[m as usize].emit_order.is_empty();
    if (sipt == 1 || sidt == 5) && !has_order(mi) {
        out.push("emitter-vertex model IJMN missing");
    }
    if vb >= 0 && !has_order(vb) {
        out.push("bind model VBMN missing");
    }
    out
}

// ------------------------------------------------------------------------------------------------ Powder

pub struct PowderKind;

#[derive(Debug)]
pub struct PowderState {
    /// The 1:1 pool (`_pw_eng`); false = the simple camera-facing sprite (`_pw_simple`, no ctor draw).
    pub pool: bool,
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub items: Vec<Item>,
    pub s: Box<SimS>,
    pub jit: Vec<i64>,
    pub sbdt: i64,
    pub last_t: f64,
    pub chain: ChainOut,
}

impl ParticleKind for PowderKind {
    /// Pool (`powder_new`, engine.gd:4748, unit powder/1403f8ca0): base, items (`powder_items` with the emitter / bind
    /// models), the second curve eval, then one life-jitter draw per item `((2 CrLR + 1) (R & 0xffff) >> 16) - CrLR`.
    /// Blocked (no Smpl, bSCt 0, ...): no ctor at all in the sim (the curves are the draw-free `CV` forms).
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let sm = def.src.raw.child("Smpl");
        let pool = powder_blockers(eff, def).is_empty();
        let mut st = PowderState {
            pool,
            hidden: false,
            rolls: BaseRolls::default(),
            items: Vec::new(),
            s: Box::new(SimS::from_raw(sm, true)),
            jit: Vec::new(),
            sbdt: i64::from(i8_of(ri(sm, "SBDT", 0))),
            last_t: 0.0,
            chain: ChainOut::default(),
        };
        if pool {
            let (rolls, _) = ptcl_base(def, rng);
            st.rolls = rolls;
            st.items = powder_items(&ItemsS::from_raw(sm), &powder_models(eff, sm), rng);
            let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
            let r = st.s.crlr;
            st.jit = (0..st.items.len()).map(|_| (((r * 2 + 1) * i64::from(rng.next() & 0xffff)) >> 16) - r).collect();
        }
        st.hidden = hidden_untextured(eff, def);
        Box::new(st)
    }
}

impl ParticleState for PowderState {
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        if self.pool {
            KindFrame { base: Some(ptcl_curve_eval(def, &self.rolls, age, age, rng)), visible: true }
        } else {
            KindFrame { base: Some(plain_curves(def, age)), visible: true }
        }
    }
    /// The pool sim (mesh_particle.gd:1684-1697): `pdt = max(tf - last, 0)`, two passes when `tf >= 0` and `pdt > 0`.
    fn post_chain(&mut self, _def: &ParticleDef, c: &ChainOut, _rng: &mut Rng) {
        self.chain = *c;
        if !self.pool || self.hidden {
            return;
        }
        let pdt = (c.tf - self.last_t).max(0.0);
        self.last_t = c.tf.max(self.last_t);
        if c.tf >= 0.0 && pdt > 0.0 {
            for _ in 0..POWDER_SIM_PASSES {
                powder_sim(&mut self.items, &self.s, &self.jit, &c.w, pdt);
            }
        }
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    fn cam_facing(&self, _rbdt: i32) -> bool {
        !self.pool
    }
    fn mode1_z_only(&self) -> bool {
        !self.pool
    }
    /// Pool: the quads in particle-node space with the local camera rows (SBDT 0 and > 4) or the parent rows (SBDT 1..4).
    /// Simple sprite: one quad in the camera plane (the billboard matrix carries the orientation).
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        if !self.pool {
            return (super::geom::quad_mesh(2), Space::Particle);
        }
        let Some(cam) = g.cam_local else { return (Geometry::Default, Space::Node) };
        let mut rows = [cam.right, cam.up, cam.forward];
        if (1..=4).contains(&self.sbdt) {
            let pm = &self.chain.pm.basis;
            rows = powder_basis_rows(self.sbdt, [pm.column(0), pm.column(1), pm.column(2)], self.chain.eff_scale, rows);
        }
        (powder_build(&self.items, &self.s, &self.jit, &self.chain.w, self.chain.eff_scale, rows), Space::Node)
    }
    fn live_items(&self) -> usize {
        if self.pool {
            self.items.iter().filter(|i| i.state == 1).count()
        } else {
            1
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ Line

pub struct LineKind;

#[derive(Debug)]
pub struct LineState {
    pub hidden: bool,
    pub items: Vec<Item>,
    pub s: Box<SimS>,
    pub colb: Box<ColorDef>,
    pub cole: Box<ColorDef>,
    pub last_t: f64,
    pub seg_pos: Vec<[f32; 3]>,
    pub seg_col: Vec<[f32; 4]>,
}

/// `_line_blockers` (mesh_particle.gd:858): bSCt 1, no model-vertex fill, a Smpl block.
pub fn line_blockers(p: &ParticleDef) -> Vec<&'static str> {
    let raw = &p.src.raw;
    let sm = raw.child("Smpl");
    let mut out = Vec::new();
    if ri(Some(raw), "bSCt", 1) != 1 {
        out.push("bSCt 0");
    }
    if ri(sm, "SIPT", 0) == 1 || ri(sm, "SIDT", 0) >= 5 || ri(sm, "VBMN", -1) >= 0 {
        out.push("model-vertex fills");
    }
    if sm.is_none() {
        out.push("no Smpl block");
    }
    out
}

impl ParticleKind for LineKind {
    /// Line (mesh_particle.gd:345-350): the item creation only (`powder_items(smpl_from_raw(Smpl), [])`); no particle
    /// base (the sim gives the Line no `_bi`). A blocked Line is hidden before any draw (mesh_particle.gd:336).
    fn construct(&self, _eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let sm = def.src.raw.child("Smpl");
        let data = def.src.raw.child("Data");
        let mut st = LineState {
            hidden: false,
            items: Vec::new(),
            s: Box::new(SimS::from_raw(sm, false)),
            colb: Box::new(ColorDef::new(CurveColor::from(data, "ColB").as_ref())),
            cole: Box::new(ColorDef::new(CurveColor::from(data, "ColE").as_ref())),
            last_t: 0.0,
            seg_pos: Vec::new(),
            seg_col: Vec::new(),
        };
        if !line_blockers(def).is_empty() {
            st.hidden = true;
            return Box::new(st);
        }
        st.items = powder_items(&ItemsS::from_raw(sm), &[], rng);
        Box::new(st)
    }
}

impl ParticleState for LineState {
    fn frame(&mut self, def: &ParticleDef, age: f64, _rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        KindFrame { base: Some(plain_curves(def, age)), visible: true }
    }
    /// mesh_particle.gd:1501-1560: `line_sim` on the chain matrix, ColB / ColE (colour evaluator, rolls 0), then one
    /// segment per alive item.
    fn post_chain(&mut self, _def: &ParticleDef, c: &ChainOut, rng: &mut Rng) {
        if self.hidden {
            return;
        }
        let tf = c.tf;
        let ldt = (tf - self.last_t).max(0.0);
        self.last_t = tf.max(self.last_t);
        line_sim(&mut self.items, &self.s, &c.w, ldt, tf >= 0.0, rng);
        let cbv = self.colb.eval(tf, tf, [0; 5], rng);
        let cev = self.cole.eval(tf, tf, [0; 5], rng);
        let f4 = |c: [f64; 4]| c.map(|x| x as f32);
        let (cb, ce) = (f4(cbv), f4(cev));
        self.seg_pos.clear();
        self.seg_col.clear();
        for it in self.items.iter_mut() {
            if it.state != 1 {
                continue;
            }
            if let Some((p0, p1, c0, c1)) = line_segment(it, &self.s, &c.w, cb, ce, c.eff_scale, ldt) {
                self.seg_pos.push(p0);
                self.seg_pos.push(p1);
                self.seg_col.push(c0);
                self.seg_col.push(c1);
            }
        }
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    fn geometry(&self, _g: &GeomIn) -> (Geometry, Space) {
        if self.seg_pos.is_empty() {
            return (Geometry::Default, Space::Node);
        }
        (Geometry::Lines { pos: self.seg_pos.clone(), col: self.seg_col.clone() }, Space::Node)
    }
    fn live_items(&self) -> usize {
        self.items.iter().filter(|i| i.state == 1).count()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_s() -> SimS {
        SimS { ca: Vec3::ONE, vbmn: -1, llin: 1.0, llax: 2.0, t: [0.0, 10.0, 20.0, 30.0], c: [[10.0, 20.0, 30.0, 255.0]; 4], ..SimS::default() }
    }

    /// `line_sim` (engine.gd:2701) by hand: life 0 -> the first 0.1 sub-step respawns the item (state 1, age 0, position
    /// = W x (pos / 32000 x pos_len) since VBMN = -1), the remaining sub-steps move it by vel x 0.1 and, with CrIL > 0,
    /// draw ONE value each; CrLR 0 -> the end threshold is CrIL exactly.
    #[test]
    fn line_sim_by_hand() {
        let mut s = line_s();
        s.cril = 5;
        let mut it = Item { state: -1, life: 0, pos: [32000, 0, 0], pos_len: 2.0, dir: [0, 100, 0], dir_len: 0.5, ..Item::default() };
        let w = Xform::new(crate::math::Basis::IDENTITY, Vec3::new(1.0, 0.0, 0.0));
        let mut rng = Rng::new();
        let before = rng;
        line_sim(std::slice::from_mut(&mut it), &s, &w, 1.0, true, &mut rng);
        // sub-steps of 1 frame: t = 1.0, 0.9, ... while t > 0 in float32
        let mut n = 0;
        let mut t = f32r(1.0);
        while 0.0 < t {
            n += 1;
            t = f32r(t + f32r(-0.1));
        }
        let mut draws = 0;
        let mut r = before;
        while r != rng {
            r.next();
            draws += 1;
        }
        assert_eq!(draws, n - 1, "one CrIL draw per alive sub-step after the respawn");
        assert_eq!(it.state, 1);
        assert_eq!(it.prev, Vec3::new(3.0, 0.0, 0.0), "respawn position = W x (1 x 2, 0, 0)");
        let mut p = Vec3::new(3.0, 0.0, 0.0);
        let mut age = 0.0;
        for _ in 0..n - 1 {
            age = f32r(age + 0.1);
            p = p + Vec3::new(0.0, 0.5, 0.0).scale(0.1);
        }
        assert_eq!(it.p, p);
        assert_eq!(it.age, age);
        // CrIL reached: state 2 (bCrN clear)
        for _ in 0..5 {
            line_sim(std::slice::from_mut(&mut it), &s, &w, 1.0, true, &mut rng);
        }
        assert_eq!(it.state, 2);
    }

    /// `line_item_segment` (engine.gd:713): direction = p - prev clamped to [LLin, LLax] x mean root scale, colours =
    /// Cols / 255 x ColE (END vertex) / ColB (BEGIN vertex).
    #[test]
    fn line_segment_by_hand() {
        let s = line_s();
        let mut it = Item { state: 1, age: 0.0, p: Vec3::ZERO, prev: Vec3::new(-5.0, 0.0, 0.0), ..Item::default() };
        let (p0, p1, c0, c1) = line_segment(&mut it, &s, &Xform::IDENTITY, [1.0, 1.0, 1.0, 1.0], [0.5, 0.5, 0.5, 0.5], Vec3::ONE, 1.0).unwrap();
        assert_eq!(p0, [0.0, 0.0, 0.0]);
        assert_eq!(p1, [2.0, 0.0, 0.0], "length 5 clamped to LLax 2");
        assert_eq!(c0, [(10.0 / 255.0 * 0.5) as f32, (20.0 / 255.0 * 0.5) as f32, (30.0 / 255.0 * 0.5) as f32, 0.5]);
        assert_eq!(c1[3], 1.0);
        assert_eq!(it.prev, Vec3::ZERO);
        assert_eq!(it.pv, Vec3::new(5.0, 0.0, 0.0));
        // frozen frame (delta 0): the previous direction is reused
        it.p = Vec3::new(0.0, 0.1, 0.0);
        let (_, p1, _, _) = line_segment(&mut it, &s, &Xform::IDENTITY, [1.0; 4], [1.0; 4], Vec3::ONE, 0.0).unwrap();
        assert_eq!(p1, [2.0, 0.1, 0.0]);
        // not alive -> no segment
        it.state = 2;
        assert!(line_segment(&mut it, &s, &Xform::IDENTITY, [1.0; 4], [1.0; 4], Vec3::ONE, 1.0).is_none());
    }
}
