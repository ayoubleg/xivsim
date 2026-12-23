//! The "1:1 particle base" types of the strict sim (`_bi`, mesh_particle.gd:408-423): Quad, Decal, DecalRing, Disc,
//! Laser, Windmill. Each ctor = `ptcl_base` + the type's own rolls + the second curve evaluation; each frame = the
//! curves (`ptcl_curve_eval(_bi, tf, tf)`, mesh_particle.gd:1223-1231) and the type's own evaluations.

use super::geom::{self, DiscS};
use super::{data_curve1, hidden_before_ctor, hidden_untextured, rec_mode, ri};
use crate::curve::{ColorDef, Curve1Def};
use crate::def::{raw_color_modes, EffectDef, ParticleDef};
use crate::draw::{Geometry, RingParams};
use crate::math::{Basis, Vec3, Xform};
use crate::particle::{ptcl_base, ptcl_curve_eval, BaseRolls, ChainOut, GeomIn, KindFrame, ParticleKind, ParticleState, Space};
use crate::rng::Rng;
use xivsim_xivformats::avfx::chunk::ChunkList;

fn uvsn(def: &ParticleDef) -> usize {
    ri(Some(&def.src.raw), "UvSN", 0).max(0) as usize
}

/// `float(p.data.<tag>)` with a default (the exporter's `data` floats).
fn dataf(def: &ParticleDef, tag: &str, dflt: f64) -> f64 {
    def.src.data.get(tag).map(|v| f64::from(*v)).unwrap_or(dflt)
}

// ------------------------------------------------------------------------------------------------ Quad / Decal

pub struct QuadKind {
    pub decal: bool,
}

#[derive(Debug)]
pub struct QuadState {
    pub decal: bool,
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub ss: f64,
}

impl ParticleKind for QuadKind {
    /// `quad_ctor_legacy` (engine.gd:3981; units quad/1403fd6e0, decal/1403e83d0): base, 5 x UvSN discarded draws
    /// (init_tex_rolls), curve eval. The untextured hide comes after the draws (mesh_particle.gd:576).
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let mut st = QuadState { decal: self.decal, hidden: false, rolls: BaseRolls::default(), ss: dataf(def, "SS", 1.0) };
        if hidden_before_ctor(eff, def) {
            st.hidden = true;
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        rng.burn0(uvsn(def) * 5);
        let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
        st.hidden = hidden_untextured(eff, def);
        Box::new(st)
    }
}

impl ParticleState for QuadState {
    fn palette_roll(&self) -> i32 {
        self.rolls.tp
    }

    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        KindFrame { base: Some(ptcl_curve_eval(def, &self.rolls, age, age, rng)), visible: true }
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    /// Quad: the four corners of `quad_vertex_fill` in the plane of its RBDT (the SS < 1 rescale of that unit goes
    /// through FUN_14037bf80, UNRESOLVED: not applied). Decal: the projected box, `diag(s, 1, s) x M` when SS < 1
    /// (unit decal/1403e85e0; mesh_particle.gd:791 `_decal_fix` uses the node basis rows 0 / 2).
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        if !self.decal {
            let plane = if g.billboard.is_some() || crate::particle::is_billboard(g.def.src.billboard) { 2 } else { g.def.src.billboard };
            return (geom::quad_mesh(plane), Space::Particle);
        }
        // 1403e85e0 reads the complete instance axes, including the host scale.
        let full = g.billboard.unwrap_or_else(|| g.node.mul(&g.world));
        let b = &full.basis;
        let f = geom::decal_scale_factor(self.ss, f64::from(b.column(0).length()), f64::from(b.column(2).length())) as f32;
        let w = if f != 1.0 { Xform::new(full.basis.mul(&Basis::from_scale(Vec3::new(f, 1.0, f))), full.origin) } else { full };
        (Geometry::DecalBox { ring: None }, Space::Explicit(w))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ DecalRing

pub struct DecalRingKind;

#[derive(Debug)]
pub struct DecalRingState {
    pub rolls: BaseRolls,
    pub wid_def: Curve1Def,
    pub roll_wid: i32,
    pub wid: f64,
    pub ss: f64,
    pub rf: f64,
}

impl ParticleKind for DecalRingKind {
    /// `decalring_ctor` (engine.gd:4059, unit decalring/140404d30 ctor 140404b00): base, WIDR roll, 5 x UvSN, curve eval.
    fn construct(&self, _eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let d = def.src.raw.child("Data");
        let (rolls, _) = ptcl_base(def, rng);
        let roll_wid = rng.roll_of(rec_mode(d, "WIDR"));
        rng.burn0(uvsn(def) * 5);
        let _ = ptcl_curve_eval(def, &rolls, 0.0, 0.0, rng);
        Box::new(DecalRingState { rolls, wid_def: data_curve1(d, "WID", "WIDR"), roll_wid, wid: 0.0, ss: dataf(def, "SS", 1.0), rf: dataf(def, "RF", 1.0) })
    }
}

impl ParticleState for DecalRingState {
    fn palette_roll(&self) -> i32 {
        self.rolls.tp
    }

    /// Curves, then `decalring_wid` (engine.gd:4070) before the chain (mesh_particle.gd:1347).
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        let f = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        self.wid = self.wid_def.eval(age, age, self.roll_wid, rng);
        KindFrame { base: Some(f), visible: true }
    }
    /// The ring box (unit decalring/140404d30 + 14037fef0, mesh_particle.gd:805-839): world = the particle matrix, the
    /// VS box scale `2 WID + 1` and the PS band `wid_eff` as parameters; the submit mode needs the camera.
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        // 140404d30 and 14037fef0 use the same world matrix for width and camera distance.
        let full = g.billboard.unwrap_or_else(|| g.node.mul(&g.world));
        let b = &full.basis;
        let (ax, ay, az) = (f64::from(b.column(0).length()), f64::from(b.column(1).length()), f64::from(b.column(2).length()));
        let (wid_eff, box_scale) = geom::decalring_params(self.wid, self.ss, ax, az);
        let mode = match g.cam {
            Some(c) => geom::decalring_mode(self.rf, self.wid, wid_eff, ax, ay, az, c.eye, full.origin),
            None => -1,
        };
        let ring = RingParams { wid_eff: wid_eff as f32, box_scale: box_scale as f32, fan_half: geom::fan_half(self.rf) as f32, mode };
        (Geometry::DecalBox { ring: Some(ring) }, Space::Explicit(full))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ Disc

/// Disc data names in the ctor / frame order (engine.gd:4081, :4110).
pub const DISC_NAMES: [&str; 9] = ["Ang", "HBI", "HEI", "HBO", "HEO", "WB", "WE", "RB", "RE"];

pub struct DiscKind;

#[derive(Debug)]
pub struct DiscState {
    pub rolls: BaseRolls,
    pub curves: Box<[Curve1Def; 9]>,
    pub roll_d: [i32; 9],
    pub cei: Box<ColorDef>,
    pub ceo: Box<ColorDef>,
    pub roll_cei: [i32; 5],
    pub roll_ceo: [i32; 5],
    pub s: DiscS,
    pub col_in: [f64; 4],
    pub col_out: [f64; 4],
    pub w: Xform,
}

impl ParticleKind for DiscKind {
    /// `disc_ctor` (engine.gd:4077, unit disc/1403e89f0): base, nine rolls (AngR HBIR HEIR HBOR HEOR WBR WER RBR RER),
    /// 5 x UvSN, CEI rolls (R G B A RBri), CEO rolls, curve eval.
    fn construct(&self, _eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let d = def.src.raw.child("Data");
        let (rolls, _) = ptcl_base(def, rng);
        let mut roll_d = [0i32; 9];
        for (i, n) in DISC_NAMES.iter().enumerate() {
            roll_d[i] = rng.roll_of(rec_mode(d, &format!("{n}R")));
        }
        rng.burn0(uvsn(def) * 5);
        let cm = |k: &str| d.map(|d| raw_color_modes(d, k)).unwrap_or([0; 5]);
        let (mi, mo) = (cm("CEI"), cm("CEO"));
        let mut roll_cei = [0i32; 5];
        let mut roll_ceo = [0i32; 5];
        for i in 0..5 {
            roll_cei[i] = rng.roll_of(mi[i]);
        }
        for i in 0..5 {
            roll_ceo[i] = rng.roll_of(mo[i]);
        }
        let _ = ptcl_curve_eval(def, &rolls, 0.0, 0.0, rng);
        let curves = Box::new(DISC_NAMES.map(|n| data_curve1(d, n, &format!("{n}R"))));
        let di = |t: &str| def.src.data_int.get(t).map(|v| i64::from(*v)).unwrap_or(0);
        let s = DiscS { pifu: dataf(def, "PIFU", 0.0), ss: dataf(def, "SS", 1.0), rows: di("PCnV"), cols: di("PCnU"), parts: di("PrtC"), ..DiscS::default() };
        Box::new(DiscState {
            rolls,
            curves,
            roll_d,
            cei: Box::new(ColorDef::new(def.src.disc_edge_in.as_ref())),
            ceo: Box::new(ColorDef::new(def.src.disc_edge_out.as_ref())),
            roll_cei,
            roll_ceo,
            s,
            col_in: [1.0; 4],
            col_out: [1.0; 4],
            w: Xform::IDENTITY,
        })
    }
}

impl ParticleState for DiscState {
    fn palette_roll(&self) -> i32 {
        self.rolls.tp
    }

    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        KindFrame { base: Some(ptcl_curve_eval(def, &self.rolls, age, age, rng)), visible: true }
    }
    /// `disc_frame` (engine.gd:4095, unit disc/1403e9df0 slot 30) after the chain (mesh_particle.gd:1781-1797).
    fn post_chain(&mut self, _def: &ParticleDef, c: &ChainOut, rng: &mut Rng) {
        let (age, life) = (c.tf, c.tf);
        let mut v = [0.0f64; 9];
        for i in 0..9 {
            v[i] = self.curves[i].eval(age, life, self.roll_d[i], rng);
        }
        self.s.ang = v[0];
        self.s.hin0 = v[1];
        self.s.hin1 = v[2];
        self.s.hout0 = v[3];
        self.s.hout1 = v[4];
        self.s.w0 = v[5];
        self.s.w1 = v[6];
        self.s.r0 = v[7];
        self.s.r1 = v[8];
        self.col_in = self.cei.eval(age, life, self.roll_cei, rng);
        self.col_out = self.ceo.eval(age, life, self.roll_ceo, rng);
        self.w = c.w;
    }
    /// The grid of FUN_1403e8e50 built from the particle matrix. A camera-facing Disc takes the billboard matrix of the
    /// RBDT switch like every type (reverse-32 Q4 and "Session 2 - orientation des Disc", TRANCHE); the sim keeps it flat
    /// by default (`disc_bb` off, mesh_particle.gd:1400), which is what is drawn here without a camera.
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        let c32 = |c: [f64; 4]| c.map(|x| f64::from(x as f32));
        match g.billboard {
            Some(m) => (geom::disc_mesh(&m, &self.s, c32(self.col_in), c32(self.col_out)), Space::World),
            None => (geom::disc_mesh(&self.w, &self.s, c32(self.col_in), c32(self.col_out)), Space::Node),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ Laser

pub struct LaserKind;

#[derive(Debug)]
pub struct LaserState {
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub wdt: Curve1Def,
    pub len: Curve1Def,
    pub roll_w: i32,
    pub roll_l: i32,
    pub length: f64,
    pub half_w: f64,
    pub w: Xform,
}

impl ParticleKind for LaserKind {
    /// `laser_ctor` (engine.gd:3992, unit laser/1403ea610): base, WdtR roll, LenR roll, curve eval. A Laser whose RBDT
    /// is not a matrix row (> 2) is hidden before any draw (mesh_particle.gd:336).
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let d = def.src.raw.child("Data");
        let mut st = LaserState {
            hidden: false,
            rolls: BaseRolls::default(),
            wdt: data_curve1(d, "Wdt", "WdtR"),
            len: data_curve1(d, "Len", "LenR"),
            roll_w: 0,
            roll_l: 0,
            length: 0.0,
            half_w: 0.0,
            w: Xform::IDENTITY,
        };
        if hidden_before_ctor(eff, def) {
            st.hidden = true;
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        st.roll_w = rng.roll_of(rec_mode(d, "WdtR"));
        st.roll_l = rng.roll_of(rec_mode(d, "LenR"));
        let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
        Box::new(st)
    }
}

impl ParticleState for LaserState {
    fn palette_roll(&self) -> i32 {
        self.rolls.tp
    }

    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        KindFrame { base: Some(ptcl_curve_eval(def, &self.rolls, age, age, rng)), visible: true }
    }
    /// `laser_draw_params` (engine.gd:531, unit laser/1403eb048): Wdt / Len with their rolls at (age, LIFE) (the sim
    /// passes the particle life as the second time, mesh_particle.gd:1478), half width = Wdt x mean of the two effect
    /// scale components perpendicular to the RBDT axis.
    fn post_chain(&mut self, def: &ParticleDef, c: &ChainOut, rng: &mut Rng) {
        if self.hidden {
            return;
        }
        let wv = self.wdt.eval(c.tf, c.life, self.roll_w, rng);
        let lv = self.len.eval(c.tf, c.life, self.roll_l, rng);
        let e = c.eff_scale;
        let (ex, ey, ez) = (f64::from(e.x), f64::from(e.y), f64::from(e.z));
        self.half_w = match def.src.billboard {
            0 => (ez + ey) * 0.5 * wv,
            1 => (ez + ex) * 0.5 * wv,
            2 => (ey + ex) * 0.5 * wv,
            _ => wv,
        };
        self.length = lv;
        self.w = c.w;
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    /// The ribbon (engine.gd:501 `laser_ribbon`) in particle-node space with the local camera; nothing without a camera
    /// (strict: no fallback quad, mesh_particle.gd:1491-1493).
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        let Some(cam) = g.cam_local else { return (Geometry::Default, Space::Node) };
        let ax = g.def.src.billboard.clamp(0, 2) as usize;
        let axis = self.w.basis.column(ax);
        (geom::laser_ribbon(self.w.origin, axis, self.length, self.half_w, cam.eye, cam.forward, 1.0), Space::Node)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ Windmill

pub struct WindmillKind;

#[derive(Debug)]
pub struct WindmillState {
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub wuvt: i64,
    pub w: Xform,
    pub euler: Vec3,
}

impl ParticleKind for WindmillKind {
    /// `windmill_ctor` (engine.gd:4002, unit windmill/1403ffcd0 ctor 1403ff370): base, WUvT, curve eval (no UV burn).
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let mut st = WindmillState { hidden: false, rolls: BaseRolls::default(), wuvt: ri(def.src.raw.child("Data"), "WUvT", 0) & 0xff, w: Xform::IDENTITY, euler: Vec3::ZERO };
        if hidden_before_ctor(eff, def) {
            st.hidden = true;
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
        st.hidden = hidden_untextured(eff, def);
        Box::new(st)
    }
}

impl ParticleState for WindmillState {
    fn palette_roll(&self) -> i32 {
        self.rolls.tp
    }

    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        KindFrame { base: Some(ptcl_curve_eval(def, &self.rolls, age, age, rng)), visible: true }
    }
    fn post_chain(&mut self, _def: &ParticleDef, c: &ChainOut, _rng: &mut Rng) {
        self.w = c.w;
        self.euler = c.euler;
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    fn mode1_z_only(&self) -> bool {
        true
    }
    /// The 4 blades (engine.gd:4026) in particle-node space: size = the lengths of the chain matrix columns x / y,
    /// centre = its translation, euler = the particle euler, rows = the local camera axes (mesh_particle.gd:1662-1680).
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        let Some(cam) = g.cam_local else { return (Geometry::Default, Space::Node) };
        let size = [self.w.basis.column(0).length(), self.w.basis.column(1).length()];
        (geom::windmill_build(size, self.wuvt, self.w.origin, self.euler, [cam.right, cam.up, cam.forward]), Space::Node)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
