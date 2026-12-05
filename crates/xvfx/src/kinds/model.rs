//! Model (type 5) and LightModel (type 13): an embedded AVFX model drawn with the particle matrix.
//!
//! Model: unit model/1403ed910 (ctor), 1403ef6e0 (slots 29 / 30), 1403ef920 (per-frame model choice), 1403ee040
//! (fresnel vectors); GDScript `EN.model_ctor_legacy` (engine.gd:3506), `model_frame` (:3820), `model_choose` (:3593),
//! `model_frame_dead` (:3090); mesh_particle.gd:374-389 (setup), :1184-1210 (frame), :1935-1951 (fresnel uniforms).
//! LightModel: unit model/1403eb450; `EN.lightmodel_ctor_legacy` (:3962), `lightmodel_frame` (:4117), `lightmodel_mno`
//! (:4134); mesh_particle.gd:390-399.

use super::{data_curve1, data_key, hidden_before_ctor, mesh_ok, owner_tint, rec_mode, ri};
use crate::curve::{ColorDef, Curve1Def, KeyCurve};
use crate::def::{raw_color_modes, EffectDef, ParticleDef};
use crate::draw::{Fresnel, Geometry};
use crate::particle::{ptcl_base, ptcl_curve_eval, BaseFrame, BaseRolls, GeomIn, KindFrame, ParticleKind, ParticleState, Space};
use crate::rng::Rng;
use xivsim_xivformats::avfx::chunk::ChunkList;

/// The Model data the ctor and the frame read, prepared from the raw `Data` node.
#[derive(Clone, Debug)]
pub struct ModelData {
    pub uvsn: usize,
    /// `model_list` (engine.gd:3581): the signed bytes of `MdNo`, or `[MdNo & 0xff]` (0) when the list is empty.
    pub list: Vec<i32>,
    pub mnrv: i64,
    pub mnrt: i64,
    pub mnri: i64,
    pub bshp: i64,
    pub moph: KeyCurve,
    pub noan: KeyCurve,
    /// `FrsT` int (the data float's bits, mesh_particle.gd:372).
    pub frs_t: i64,
    pub frc: Curve1Def,
    pub frcr_mode: i32,
    pub colb: ColorDef,
    pub cole: ColorDef,
    pub colb_modes: [i32; 5],
    pub cole_modes: [i32; 5],
    /// `model_frame_dead` (R4b): FrC / ColB / ColE / FrRt are never read and never draw.
    pub dead_extra: bool,
    pub tint: Option<[f64; 3]>,
    /// `Data/FrRt`: the fresnel axis euler (3-axis group, keys `X` / `Y` / `Z`, random records `XR` / `YR` / `ZR`), unit
    /// model/1403ed910 (`MD+0x28`, rolls `MD+0x48/+0x50/+0x58`) and slot 30 (1403ef730). The Godot sim looked for keys
    /// `rx` / `RX` that the dump never has: its FrRt was always 0 and its three ctor rolls mode 0.
    pub frrt: crate::curve::Curve3Def,
}

/// `Data/FrRt` read as a 3-axis group (same tags as every Curve3 group of the file).
fn frrt_group(d: Option<&xivsim_xivformats::avfx::chunk::Chunk>) -> crate::curve::Curve3Def {
    use crate::def::raw_curve;
    let g = d.and_then(|d| d.child("FrRt")).map(|g| xivsim_xivformats::avfx::Curve3 {
        tag: "FrRt".into(),
        axis_connect: crate::def::raw_int(g, "ACT").unwrap_or(0) as i32,
        axis_connect_random: crate::def::raw_int(g, "ACTR").unwrap_or(0) as i32,
        x: raw_curve(g, "X"),
        y: raw_curve(g, "Y"),
        z: raw_curve(g, "Z"),
        rx: raw_curve(g, "XR"),
        ry: raw_curve(g, "YR"),
        rz: raw_curve(g, "ZR"),
    });
    crate::curve::Curve3Def::new(g.as_ref())
}

impl ModelData {
    pub fn new(p: &ParticleDef) -> ModelData {
        let raw = &p.src.raw;
        let d = raw.child("Data");
        let mut list: Vec<i32> = p.src.model_list.iter().map(|b| i32::from(*b)).collect();
        if list.is_empty() {
            let md = ri(d, "MdNo", 0) & 0xff;
            list.push(if md > 127 { (md - 256) as i32 } else { md as i32 });
        }
        let frs_t = p.src.data_int.get("FrsT").map(|v| i64::from(*v)).unwrap_or(0);
        let colb_modes = d.map(|d| raw_color_modes(d, "ColB")).unwrap_or([0; 5]);
        let cole_modes = d.map(|d| raw_color_modes(d, "ColE")).unwrap_or([0; 5]);
        let frcr_mode = rec_mode(d, "FrCR");
        let colb = ColorDef::new(p.src.fres_color_b.as_ref());
        let cole = ColorDef::new(p.src.fres_color_e.as_ref());
        // R4b: fresnel off and no drawing record (present + mode 3..5) among FrCR, ColB / ColE Ran*, FrRt r*
        let frc = data_curve1(d, "FrC", "FrCR");
        let draws = |present: bool, mode: i32| present && (3..=5).contains(&mode);
        let frrt = frrt_group(d);
        let mut dead_extra = !matches!(frs_t, 1..=3) && !draws(frc.rand.present(), frc.rand.mode);
        for r in &frrt.r {
            dead_extra &= !draws(r.present(), r.mode);
        }
        for c in [&colb, &cole] {
            for r in &c.ran {
                dead_extra &= !draws(r.present(), r.mode);
            }
            dead_extra &= !draws(c.rbri.present(), c.rbri.mode);
        }
        ModelData {
            uvsn: ri(Some(raw), "UvSN", 0).max(0) as usize,
            list,
            mnrv: ri(d, "MNRv", 0),
            mnrt: ri(d, "MNRt", 0),
            mnri: ri(d, "MNRi", 0),
            bshp: ri(d, "bShp", 0),
            moph: data_key(d, "Moph"),
            noan: data_key(d, "NoAn"),
            frs_t,
            frc,
            frcr_mode,
            colb,
            cole,
            colb_modes,
            cole_modes,
            dead_extra,
            tint: owner_tint(raw),
            frrt,
        }
    }
}

/// engine.gd:3593 `model_choose` result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub a: i64,
    pub b: i64,
    pub frac: f64,
    pub morph: bool,
}

#[derive(Debug)]
pub struct ModelState {
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub md: Box<ModelData>,
    pub roll_frc: i32,
    pub roll_b: [i32; 5],
    pub roll_e: [i32; 5],
    pub rand_n: i64,
    pub last_iv: i64,
    pub mdl_idx: i64,
    /// The ctor's choice, reused by the first frame at age 0 (mesh_particle.gd:152 `_choose`, OPTIM4).
    pub first: Option<Choice>,
    pub choice: Choice,
    /// A chosen model number outside the list was met: nothing is submitted from then on (mesh_particle.gd:1197).
    pub gone: bool,
    /// Blocked Model (lit, `bLgt`): the sim's older path, no ctor draw, `CV` curves.
    pub plain: bool,
    /// `DB.mesh(desc, i) != null` per model of the effect.
    pub valid: Vec<bool>,
    pub frc: f64,
    pub col_b: [f64; 4],
    pub col_e: [f64; 4],
    /// FrRt ctor rolls and the last evaluated fresnel axis euler (`B+0xf0`).
    pub roll_fr: [i32; 3],
    pub fr_rot: [f64; 3],
}

impl ModelState {
    /// engine.gd:3593 `model_choose` (unit 1403ef920).
    fn choose(&mut self, age: f64, life: f64, rng: &mut Rng) -> Choice {
        let md = &self.md;
        let n = md.list.len() as i64;
        if n == 0 {
            return Choice { a: -1, b: -1, frac: 0.0, morph: false };
        }
        if md.bshp != 0 {
            let f = md.moph.eval(age, life, 0.0);
            let mut k = 0i64;
            let mut ca = i64::from(md.list[0]);
            let mut cb = ca;
            if n != 1 {
                k = if f >= 0.0 { f as i64 } else { 0 };
                if k > n - 2 {
                    k = n - 2;
                }
                cb = i64::from(md.list[(k + 1) as usize]);
                ca = i64::from(md.list[k as usize]);
            }
            return Choice { a: ca, b: cb, frac: f - k as f64, morph: true };
        }
        let interval = md.mnri;
        let mut idx = 0i64;
        let mut have = false;
        if interval > 0 {
            let q = (age as i64) / interval;
            if q != self.last_iv {
                self.last_iv = q;
                let r = i64::from(rng.next() & 0xffff);
                idx = ((n + 1) * r) >> 16;
                have = true;
            } else {
                idx = self.mdl_idx;
                have = idx >= 0;
            }
        }
        if !have {
            idx = md.noan.eval(age, life, 0.0) as i64 + self.rand_n;
        }
        idx = idx.abs();
        self.mdl_idx = idx;
        Choice { a: i64::from(md.list[(idx % n) as usize]), b: -1, frac: 0.0, morph: false }
    }

    /// `model_frame` (engine.gd:3820): the particle curves twice (slot 29 then slot 30), the owner tint, then unless
    /// `dead_extra`: FrC (1-axis + FrCR), ColB, ColE (colour evaluator with the rolls), FrRt (raw group: no X/Y/Z keys
    /// under the dump names the GDScript reads, so 0 and no draw).
    fn frame_curves(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> BaseFrame {
        let _ = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        let mut f = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        if let Some(t) = self.md.tint {
            for i in 0..3 {
                f.col[i] *= t[i];
            }
        }
        if !self.md.dead_extra {
            self.frc = self.md.frc.eval(age, age, self.roll_frc, rng);
            self.col_b = self.md.colb.eval(age, age, self.roll_b, rng);
            self.col_e = self.md.cole.eval(age, age, self.roll_e, rng);
            // slot 30 (1403ef730): ColB, ColE, then FrRt with its rolls
            self.fr_rot = self.md.frrt.eval(age, age, 0.0, self.roll_fr, rng);
        }
        f
    }
}

pub struct ModelKind;

impl ParticleKind for ModelKind {
    /// `model_ctor_legacy` (engine.gd:3506, unit model/1403ed910): the base (17 rolls + first curve eval), init_tex_rolls
    /// (5 x UvSN discarded draws), FrCR, ColB x 5, ColE x 5, FrRt x 3, MNRv (one draw when MNRv > 0), the second curve
    /// eval; then `model_choose(0, 0)` (draw-free at age 0) and the hide when that model is not in the list.
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let md = Box::new(ModelData::new(def));
        let mut st = ModelState {
            hidden: false,
            rolls: BaseRolls::default(),
            md,
            roll_frc: 0,
            roll_b: [0; 5],
            roll_e: [0; 5],
            rand_n: 0,
            last_iv: 0,
            mdl_idx: -1,
            first: None,
            choice: Choice { a: -1, b: -1, frac: 0.0, morph: false },
            gone: false,
            plain: false,
            valid: (0..eff.file.models.len() as i64).map(|i| mesh_ok(eff, i)).collect(),
            frc: 0.0,
            col_b: [1.0; 4],
            col_e: [1.0; 4],
            roll_fr: [0; 3],
            fr_rot: [0.0; 3],
        };
        if hidden_before_ctor(eff, def) {
            st.hidden = true;
            return Box::new(st);
        }
        if ri(def.src.raw.child("Data"), "bLgt", 0) != 0 {
            // `model_blockers` (engine.gd:3562): a lit Model keeps the older path in the sim: no ctor, draw-free curves,
            // the exporter's single model number (mesh_particle.gd:374, :989)
            st.plain = true;
            let m = i64::from(def.src.model_index);
            st.choice = Choice { a: m, b: -1, frac: 0.0, morph: false };
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        rng.burn0(st.md.uvsn * 5);
        st.roll_frc = rng.roll_of(st.md.frcr_mode);
        for i in 0..5 {
            st.roll_b[i] = rng.roll_of(st.md.colb_modes[i]);
        }
        for i in 0..5 {
            st.roll_e[i] = rng.roll_of(st.md.cole_modes[i]);
        }
        // FrRt rolls (unit model/1403ed910: `roll[0x403..0x405] = rand_roll(MD+0x48 / +0x50 / +0x58)`), the modes of
        // the file's XR / YR / ZR records. The Godot sim drew three mode-0 rolls (it read keys `rx` / `RX` that the dump
        // never has): same number of draws, different values when a record's mode is not 0.
        let fm = st.md.frrt.rand_modes();
        for (i, m) in fm.into_iter().enumerate() {
            st.roll_fr[i] = rng.roll_of(m);
        }
        let n = st.md.mnrv;
        if n > 0 {
            let t = st.md.mnrt + 3;
            let r = i64::from(rng.next() & 0xffff);
            let mut v = 0i64;
            if t == 3 {
                v = (2 * n + 1) * r;
                v = ((v + ((v >> 31) & 0xffff)) >> 16) - n;
            } else if t == 4 {
                v = r * (n + 1);
                v = (v + ((v >> 31) & 0xffff)) >> 16;
            } else if t == 5 {
                v = (n + 1) * r;
                v = ((v + ((v >> 31) & 0xffff)) >> 16) - n;
            }
            st.rand_n = v;
        }
        let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
        let c = st.choose(0.0, 0.0, rng);
        st.first = Some(c);
        st.choice = c;
        if !mesh_ok(eff, c.a) {
            st.hidden = true;
        }
        Box::new(st)
    }
}

impl ParticleState for ModelState {
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        if self.plain {
            return KindFrame { base: Some(super::plain_curves(def, age)), visible: true };
        }
        let f = self.frame_curves(def, age, rng);
        let c = match self.first.take() {
            Some(c) if age == 0.0 => c,
            _ => self.choose(age, age, rng),
        };
        let key = |c: &Choice| (c.a, if c.morph { c.b } else { -1 });
        if key(&c) != key(&self.choice) {
            // a new model (pair): nothing is submitted when either number is outside the list (mesh_particle.gd:1193-1199;
            // the sim never sets the node visible again afterwards)
            let ok = |i: i64| i >= 0 && (i as usize) < self.valid.len() && self.valid[i as usize];
            if !ok(c.a) || (c.morph && !ok(c.b)) {
                self.gone = true;
            }
        }
        self.choice = c;
        KindFrame { base: Some(f), visible: !self.gone }
    }

    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }

    fn geometry(&self, _g: &GeomIn) -> (Geometry, Space) {
        let c = self.choice;
        let ok = |i: i64| i >= 0 && (i as usize) < self.valid.len() && self.valid[i as usize];
        if !ok(c.a) || (c.morph && !ok(c.b)) {
            return (Geometry::Default, Space::Particle);
        }
        let fresnel = if matches!(self.md.frs_t, 1..=3) {
            let f4 = |c: [f64; 4]| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
            Some(Fresnel { mode: self.md.frs_t as i32, power: self.frc.max(1.0e-4) as f32, col_b: f4(self.col_b), col_e: f4(self.col_e), rot: self.fr_rot.map(|x| x as f32) })
        } else {
            None
        };
        let morph = if c.morph { Some((c.b as usize, c.frac as f32)) } else { None };
        (Geometry::Model { index: c.a as usize, morph, fresnel }, Space::Particle)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub struct LightModelKind;

#[derive(Debug)]
pub struct LightModelState {
    pub hidden: bool,
    pub rolls: BaseRolls,
    pub mno: i64,
    pub tint: Option<[f64; 3]>,
}

/// engine.gd:4134 `lightmodel_mno`: the first byte of `MNO` (the list's first entry) as a signed byte.
pub fn lightmodel_mno(p: &ParticleDef) -> i64 {
    let c = match p.src.model_list.first() {
        Some(b) => i64::from(*b),
        None => ri(p.src.raw.child("Data"), "MNO", 0),
    } & 0xff;
    if c > 127 {
        c - 256
    } else {
        c
    }
}

impl ParticleKind for LightModelKind {
    /// `lightmodel_ctor_legacy` (engine.gd:3962, unit model/1403eb450): base, 5 x UvSN discarded draws, curve eval; the
    /// model number MNO out of the list hides the particle after the draws (mesh_particle.gd:397).
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let mut st = LightModelState { hidden: false, rolls: BaseRolls::default(), mno: lightmodel_mno(def), tint: owner_tint(&def.src.raw) };
        if hidden_before_ctor(eff, def) {
            st.hidden = true;
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        rng.burn0(ri(Some(&def.src.raw), "UvSN", 0).max(0) as usize * 5);
        let _ = ptcl_curve_eval(def, &st.rolls, 0.0, 0.0, rng);
        if !mesh_ok(eff, st.mno) {
            st.hidden = true;
        }
        Box::new(st)
    }
}

impl ParticleState for LightModelState {
    /// `lightmodel_frame` (engine.gd:4117): the curves once, then the owner tint.
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        let mut f = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        if let Some(t) = self.tint {
            for i in 0..3 {
                f.col[i] *= t[i];
            }
        }
        KindFrame { base: Some(f), visible: true }
    }

    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }

    fn geometry(&self, _g: &GeomIn) -> (Geometry, Space) {
        (Geometry::Model { index: self.mno as usize, morph: None, fresnel: None }, Space::Particle)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
