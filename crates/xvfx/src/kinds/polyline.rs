//! Polyline (PrVT 6): the ribbon of the tethers (Channeling effects) and of a few boss effects.
//!
//! Port of the strict path of the Godot sim (`xiv_vfx_engine.gd` STAGE H16: `polyline_blockers` :1762,
//! `polyline_new` :1816, `polyline_frame` :1872, `polyline_points` :1432, `polyline_geometry` :1521, `polyline_arc_table`
//! :1337, `polyline_hermite` :1349, `polyline_width_scale` :1375, `polyline_strip_indices` / `polyline_edge_indices`
//! :1730-1747, `uvset_eval` :1787), itself transcribing the units `REF/apricot_port/polyline/` (1403f79d0 ctor and
//! submit, 1403f8588 PB fill, 1403f52b0 points, 1403f1de0 / 1403f0720 geometry, 140407870 arc table, 14040c310 Hermite).
//!
//! Split between the core's two hooks: everything that draws from the global stream or keeps history (curves with
//! their rolls, the point array with its jitter, the trail shift) runs in `post_chain` (the sim builds the polyline in
//! the particle's per-frame `_apply`); the camera-dependent part (the ribbon's side axis) is built at draw time from the
//! stored frame, without side effects. Everything is in particle-node space, drawn with the node matrix.
//!
//! Adaptations (named): the vertex UV is the raw strip coordinate (x, t) and each layer applies its own UvSt set (the sim bakes up to 4 sets, int16-packed; no packing here), the end-distortion
//! alpha word (uv_word byte 2) is not handed to the renderer, the parent-local branch (bLcl) and the weapon points
//! (BdWp) are blockers (hidden, as in the sim).

use super::{data_curve1, data_key, rec_mode};
use crate::curve::{ColorDef, Curve1Def, KeyCurve};
use crate::def::{raw_color_modes, raw_int, EffectDef, ParticleDef};
use crate::draw::Geometry;
use crate::math::{Vec3, Xform};
use crate::particle::{ptcl_base, ptcl_curve_eval, BaseRolls, ChainOut, GeomIn, KindFrame, ParticleKind, ParticleState, Space};
use crate::rng::{i8_of, Rng};
use xivsim_xivformats::avfx::chunk::ChunkList;
use xivsim_xivformats::avfx::CurveColor;

const N: usize = 64;
type Pts = [[f32; 4]; N];

/// Inputs of a Polyline the units do not give (engine.gd:1762 `polyline_blockers`); empty = drawable.
pub fn blockers(def: &ParticleDef) -> Vec<&'static str> {
    let raw = &def.src.raw;
    let Some(d) = raw.child("Data") else { return vec!["no Data"] };
    let mut out = Vec::new();
    if raw_int(d, "BdWp").unwrap_or(0) != 0 {
        out.push("BdWp (weapon points = host interface)");
    }
    if raw_int(d, "bLcl").unwrap_or(0) != 0 {
        out.push("bLcl (parent-local branch needs 14037b3b0)");
    }
    if raw_int(raw, "RBDT").unwrap_or(0) > 2 {
        out.push("RBDT > 2 (spawn direction of the instance)");
    }
    if raw_int(raw, "UVPT").unwrap_or(0) & 3 == 3 {
        out.push("UVPT 3 (pack scale 0)");
    }
    let nuv = raw_int(raw, "UvSN").unwrap_or(0);
    if nuv > 4 || (def.uv_sets.len() as i64) < nuv {
        out.push("UvSt sets (more than 4 / not in the file)");
    }
    let pnc = raw_int(d, "PnC").unwrap_or(0);
    if !(2..=64).contains(&pnc) {
        out.push("PnC outside 2..64");
    }
    out
}

pub struct PolylineKind;

/// The PB block of one frame (engine.gd:1847 `pb`), filled by `post_chain`.
#[derive(Clone, Debug, Default)]
struct Pb {
    flags: u32,
    len: f64,
    wd: f64,
    wdb: f64,
    wdc: f64,
    wde: f64,
    colb: [f64; 4],
    colc: [f64; 4],
    cole: [f64; 4],
    coeb: [f64; 4],
    coec: [f64; 4],
    coee: [f64; 4],
    root_scale: Vec3,
    colour: [f64; 4],
    w: Xform,
    anchor: i32,
}

#[derive(Debug)]
pub struct PolylineState {
    hidden: bool,
    rolls: BaseRolls,
    flags0: u32,
    pnc: usize,
    pncc: usize,
    pned: usize,
    rbdt: i32,
    nuv: usize,
    cols: Box<[(ColorDef, [i32; 5]); 6]>,
    len: Curve1Def,
    cf: Curve1Def,
    sft: Curve1Def,
    wd: Curve1Def,
    wdb: Curve1Def,
    wdc: Curve1Def,
    wde: Curve1Def,
    pnds: KeyCurve,
    /// CFR, WdR, WdBR, WdCR, WdER, LenR, SftR.
    r7: [i32; 7],
    uv_rolls: Vec<[i32; 5]>,
    a0: Box<Pts>,
    a1: Box<Pts>,
    reset: bool,
    lod_count: i32,
    col: [f64; 4],
    pb: Option<Pb>,
}

const COLS: [&str; 6] = ["ColB", "ColC", "ColE", "CoEB", "CoEC", "CoEE"];

impl ParticleKind for PolylineKind {
    /// `polyline_new` (engine.gd:1816, unit 1403f79d0): particle base draws, the 6 x 5 colour rolls, the 7 curve rolls,
    /// 5 `rand_roll(0)` per UvSt set, the PB flags. A blocked Polyline is hidden before any draw (mesh_particle.gd:336).
    fn construct(&self, _eff: &EffectDef, def: &ParticleDef, rng: &mut Rng) -> Box<dyn ParticleState> {
        let raw = &def.src.raw;
        let d = raw.child("Data");
        let gi = |t: &str| d.and_then(|d| raw_int(d, t)).unwrap_or(0);
        let cols: [(ColorDef, [i32; 5]); 6] = COLS.map(|n| (ColorDef::new(CurveColor::from(d, n).as_ref()), [0; 5]));
        let mut st = PolylineState {
            hidden: !blockers(def).is_empty(),
            rolls: BaseRolls::default(),
            flags0: 0,
            pnc: gi("PnC").clamp(2, 64) as usize,
            pncc: gi("PnCC").max(0) as usize,
            pned: gi("PnED").max(0) as usize,
            rbdt: raw_int(raw, "RBDT").unwrap_or(0) as i32,
            nuv: raw_int(raw, "UvSN").unwrap_or(0).clamp(0, 4) as usize,
            cols: Box::new(cols),
            len: data_curve1(d, "Len", "LenR"),
            cf: data_curve1(d, "CF", "CFR"),
            sft: data_curve1(d, "Sft", "SftR"),
            wd: data_curve1(d, "Wd", "WdR"),
            wdb: data_curve1(d, "WdB", "WdBR"),
            wdc: data_curve1(d, "WdC", "WdCR"),
            wde: data_curve1(d, "WdE", "WdER"),
            pnds: data_key(d, "PnDs"),
            r7: [0; 7],
            uv_rolls: Vec::new(),
            a0: Box::new([[0.0; 4]; N]),
            a1: Box::new([[0.0; 4]; N]),
            reset: true,
            lod_count: 0,
            col: [1.0; 4],
            pb: None,
        };
        if st.hidden {
            return Box::new(st);
        }
        let (rolls, _) = ptcl_base(def, rng);
        st.rolls = rolls;
        if let Some(dd) = d {
            for (i, n) in COLS.iter().enumerate() {
                let modes = raw_color_modes(dd, n);
                let mut r = [0; 5];
                for k in 0..5 {
                    r[k] = rng.roll_of(modes[k]);
                }
                st.cols[i].1 = r;
            }
        } else {
            for c in st.cols.iter_mut() {
                for k in 0..5 {
                    c.1[k] = rng.roll_of(0);
                }
            }
        }
        for (i, n) in ["CFR", "WdR", "WdBR", "WdCR", "WdER", "LenR", "SftR"].iter().enumerate() {
            st.r7[i] = rng.roll_of(rec_mode(d, n));
        }
        for _ in 0..st.nuv {
            let mut five = [0; 5];
            for v in five.iter_mut() {
                *v = i8_of(i64::from(rng.rand_roll(0)));
            }
            st.uv_rolls.push(five);
        }
        let (pnc, pncc, pned) = (st.pnc, st.pncc, st.pned);
        let mut f = 0u32;
        if pncc > 0 && pnc > pncc {
            f |= 1;
        }
        if pned > 0 && (pnc >> 1) > pned {
            f |= 2;
        }
        let b = |t: &str| gi(t) != 0;
        f |= if b("bNtB") { 16 } else { 0 } | if b("bEdg") { 32 } else { 0 } | if b("bCtg") { 64 } else { 0 } | if b("bCtr") { 128 } else { 0 };
        f |= ((gi("LnCT") & 0xf) as u32) << 8;
        f |= ((gi("NBBA") & 0xf) as u32) << 12;
        f |= ((raw_int(raw, "PICd").unwrap_or(0) & 0xf) as u32) << 16;
        f |= ((raw_int(raw, "UVPT").unwrap_or(0) & 3) as u32) << 20;
        st.flags0 = f;
        Box::new(st)
    }
}

fn c4(c: [f64; 4]) -> [f64; 4] {
    // Godot `Color` stores float32
    c.map(|v| f64::from(v as f32))
}

fn mulc(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}

fn lerpc(b: [f64; 4], e: [f64; 4], u: f64) -> [f64; 4] {
    [(e[0] - b[0]) * u + b[0], (e[1] - b[1]) * u + b[1], (e[2] - b[2]) * u + b[2], (e[3] - b[3]) * u + b[3]]
}

/// Unit math/1403af330 `color_pack` then the sim's `/ 1000` (engine.gd:1254, mesh_particle.gd:1623).
fn color_unpack(c: [f64; 4]) -> [f32; 4] {
    c.map(|k| {
        let mut v = k * 1000.0;
        if v.is_nan() {
            return 0.0;
        }
        if v >= 10000.0 {
            v = 10000.0;
        }
        if v <= 0.0 {
            v = 0.0;
        }
        ((v as i64) & 0xffff) as f32 / 1000.0
    })
}

fn v3(p: [f32; 4]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn with3(p: [f32; 4], v: Vec3) -> [f32; 4] {
    [v.x, v.y, v.z, p[3]]
}

/// 140407870 arc table (engine.gd:1337): w = cumulative length, each step at least 1e-4. Returns the total.
fn arc_table(p: &mut Pts, n: usize) -> f64 {
    for q in p.iter_mut() {
        q[3] = 0.0;
    }
    let mut total = 0.0f64;
    for k in 1..n {
        let d = f64::from((v3(p[k]) - v3(p[k - 1])).length());
        total += d.max(1e-4);
        p[k][3] = total as f32;
    }
    total
}

/// 14040c310 Hermite sample (engine.gd:1349): Catmull-Rom with the arc length as parameter.
fn hermite(p: &Pts, n: usize, s: f64, seg: usize) -> Vec3 {
    let seg = seg.min(N - 2);
    let p0 = v3(p[seg]);
    let p1 = v3(p[seg + 1]);
    let t0 = f64::from(p[seg][3]);
    let t1 = f64::from(p[seg + 1][3]);
    let u = (s - t0) / (t1 - t0);
    let mut m_next = p1 - p0;
    if seg + 2 < n && seg + 2 < N {
        let p2 = v3(p[seg + 2]);
        m_next = ((p2 - p1) + (p1 - p0)).scale((t1 - t0) / (f64::from(p[seg + 2][3]) - t0));
    }
    let mut m_prev = p1 - p0;
    if seg > 0 {
        let pm = v3(p[seg - 1]);
        m_prev = ((p0 - pm) + (p1 - p0)).scale((t1 - t0) / (t1 - f64::from(p[seg - 1][3])));
    }
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = ((u3 + u3) - u2 * 3.0) + 1.0;
    let h01 = u2 * 3.0 - (u3 + u3);
    let h10 = (u3 - (u2 + u2)) + u;
    let h11 = u3 - u2;
    p1.scale(h01) + p0.scale(h00) + m_prev.scale(h10) + m_next.scale(h11)
}

impl PolylineState {
    /// 1403f52b0 `polyline_points` (engine.gd:1432) for the sim's owner flags (owner_skip false, no local parent).
    fn points(&mut self, pb: &Pb, p104: Vec3, p110: Vec3, cf: f64, sft: f64, pnds: f64, rng: &mut Rng) {
        let flags = pb.flags;
        let n = self.pnc;
        let ctg = flags & 0x40 != 0;
        let mut sft_on = false;
        let mut tmp: Box<Pts> = Box::new([[0.0; 4]; N]);
        if flags & 8 == 0 && sft != 0.0 {
            sft_on = true;
            tmp[..n].copy_from_slice(&self.a0[..n]);
            if ctg {
                self.a1[..n].copy_from_slice(&self.a0[..n]);
            }
        } else if ctg {
            tmp[..n].copy_from_slice(&self.a0[..n]);
            self.a1[..n].copy_from_slice(&self.a0[..n]);
        }
        let w = pb.w;
        let jitter = |rng: &mut Rng| (rng.float(-pnds, pnds - (-pnds))) as f32;
        if flags & 0xf00 != 0x100 {
            let (p0, p1) = if !ctg {
                let p0 = w.origin;
                let dir = if self.rbdt <= 2 { w.basis.column(self.rbdt.max(0) as usize) } else { Vec3::ZERO };
                (p0, p0 + dir.scale(pb.len))
            } else {
                (p104, p110)
            };
            let nf = (n - 1) as f32;
            for k in 0..n {
                let kf = k as f32;
                self.a0[k] = with3(
                    self.a0[k],
                    Vec3::new(((p1.x - p0.x) * kf) / nf + p0.x, ((p1.y - p0.y) * kf) / nf + p0.y, ((p1.z - p0.z) * kf) / nf + p0.z),
                );
            }
            if pnds != 0.0 && n > 2 {
                for k in 1..n - 1 {
                    let mut q = v3(self.a0[k]);
                    q.x += jitter(rng);
                    q.y += jitter(rng);
                    q.z += jitter(rng);
                    self.a0[k] = with3(self.a0[k], q);
                }
            }
        } else {
            // LnCT 1: a trail of the particle's own positions (lodClass fixed to 1, engine.gd:1755)
            if self.lod_count > 1 && 1.0 < pb.len {
                self.lod_count -= 1;
                return;
            }
            self.lod_count = 1;
            for k in n..N {
                self.a0[k] = self.a0[n - 1];
            }
            if flags & 8 == 0 {
                for k in (0..n - 1).rev() {
                    self.a0[k + 1] = with3(self.a0[k + 1], v3(self.a0[k]));
                }
                self.a0[0] = with3(self.a0[0], w.origin);
                if pnds != 0.0 {
                    let mut q = v3(self.a0[0]);
                    q.x += jitter(rng);
                    q.y += jitter(rng);
                    q.z += jitter(rng);
                    self.a0[0] = with3(self.a0[0], q);
                }
            } else {
                for k in 0..N {
                    self.a0[k] = with3(self.a0[k], w.origin);
                }
            }
        }
        if flags & 0xf0000 == 0x20000 && cf != 0.0 {
            for k in 0..n {
                let d = v3(self.a0[k]) - w.origin;
                let ln = f64::from(d.length());
                self.a0[k] = with3(self.a0[k], v3(self.a0[k]) + d.scale(((1.0 / ln) * k as f64) / n as f64 * cf));
            }
        }
        if sft_on {
            for k in 0..n {
                let f = (k as f64 * sft) / (n - 1) as f64;
                self.a0[k] = with3(self.a0[k], (v3(tmp[k]) - v3(self.a0[k])).scale(f) + v3(self.a0[k]));
            }
        }
    }
}

impl ParticleState for PolylineState {
    fn frame(&mut self, def: &ParticleDef, age: f64, rng: &mut Rng) -> KindFrame {
        if self.hidden {
            return KindFrame { base: None, visible: false };
        }
        let b = ptcl_curve_eval(def, &self.rolls, age, age, rng);
        // `I["colour"]` (engine.gd:1879): the particle colour of this evaluation, multiplied into the PB colours
        self.col = b.col;
        KindFrame { base: Some(b), visible: true }
    }

    /// `polyline_frame` (engine.gd:1872) up to the geometry: PB fill (UV sets, colours, Len / CF / Sft / PnDs / Wd*),
    /// then the points (1403f52b0) with their jitter draws. Age and life are both the particle clock (the sim passes
    /// `tf, tf`, mesh_particle.gd:1590).
    fn post_chain(&mut self, def: &ParticleDef, c: &ChainOut, rng: &mut Rng) {
        if self.hidden {
            return;
        }
        let (age, life) = (c.tf, c.tf);
        let flags = self.flags0 | if self.reset { 8 } else { 0 };
        let edge = flags & 0x20 != 0;
        let centre = flags & 1 != 0;
        // uvset_eval (engine.gd:1787)
        // (the values themselves are applied per layer by the renderer from the draw item's UV state; the evaluations
        // stay here for their draws from the global random stream)
        for k in 0..self.nuv {
            let u = &def.uv_sets[k];
            let r = self.uv_rolls[k];
            let _ = u.scale.eval(age, life, 1.0, [r[0], r[1], 0], rng);
            let _ = u.scroll.eval(age, life, 0.0, [r[2], r[3], 0], rng);
            let _ = u.rot.eval(age, life, 0.0);
        }
        let ce = |i: usize, rng: &mut Rng| c4(self.cols[i].0.eval(age, life, self.cols[i].1, rng));
        let colb = ce(0, rng);
        let cole = ce(2, rng);
        let (mut coeb, mut coee, mut colc, mut coec) = ([1.0; 4], [1.0; 4], [1.0; 4], [1.0; 4]);
        if edge {
            coeb = ce(3, rng);
            coee = ce(5, rng);
        }
        if centre {
            colc = ce(1, rng);
            if edge {
                coec = ce(4, rng);
            }
        }
        let len = self.len.eval(age, life, self.r7[5], rng);
        let cf = self.cf.eval(age, life, self.r7[0], rng);
        let sft = self.sft.eval(age, life, self.r7[6], rng);
        let pnds = self.pnds.eval(age, life, 0.0);
        let (p104, p110) = if flags & 0x40 != 0 { c.ctg.unwrap_or((Vec3::ZERO, Vec3::ZERO)) } else { (Vec3::ZERO, Vec3::ZERO) };
        let wd = self.wd.eval(age, life, self.r7[1], rng);
        let wdb = self.wdb.eval(age, life, self.r7[2], rng);
        let wde = self.wde.eval(age, life, self.r7[4], rng);
        let wdc = if centre { self.wdc.eval(age, life, self.r7[3], rng) } else { 0.0 };
        let base = c4(self.col);
        let pb = Pb {
            flags,
            len,
            wd,
            wdb,
            wdc,
            wde,
            colb,
            colc,
            cole,
            coeb,
            coec,
            coee,
            root_scale: c.eff_scale,
            colour: base,
            w: c.w,
            anchor: c.anchor,
        };
        self.points(&pb, p104, p110, cf, sft, pnds, rng);
        self.pb = Some(pb);
        self.reset = false;
    }

    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }

    /// `polyline_geometry` (engine.gd:1521, units 1403f1de0 / 1403f0720) from the stored frame, side axis from the
    /// camera in particle-node space; nothing for a zero length or without a frame.
    fn geometry(&self, g: &GeomIn) -> (Geometry, Space) {
        let Some(pb) = &self.pb else { return (Geometry::Default, Space::Node) };
        let flags = pb.flags;
        let n = self.pnc;
        let edge = flags & 0x20 != 0;
        let per = if edge { 3 } else { 2 };
        // 1403f7820 width scale (by RBDT)
        let rs = pb.root_scale;
        let wsf = match self.rbdt {
            0 => (f64::from(rs.z) + f64::from(rs.y)) * 0.5,
            1 => (f64::from(rs.z) + f64::from(rs.x)) * 0.5,
            2 => (f64::from(rs.y) + f64::from(rs.x)) * 0.5,
            _ => 1.0,
        };
        let wd = pb.wd * wsf;
        let mut scale = 1.0f64;
        if flags & 0xf00 == 0 && pb.anchor == 3 {
            scale = (f64::from(rs.y) + f64::from(rs.x) + f64::from(rs.z)) / 3.0;
        }
        let mut a0 = *self.a0;
        let total = arc_table(&mut a0, n);
        let mut length = total;
        if flags & 0x40 == 0 {
            length = total.min(pb.len) * scale;
        }
        if length < 1e-4 {
            return (Geometry::Default, Space::Node);
        }
        let lmax = f64::from(a0[n - 1][3]).min(length);
        let mut pts: Pts = [[0.0; 4]; N];
        let mut seg = 0usize;
        for k in 0..n {
            let s = (k as f64 / (n - 1) as f64) * lmax;
            if f64::from(a0[(seg + 1).min(N - 1)][3]) < s {
                loop {
                    if n < seg {
                        break;
                    }
                    seg += 1;
                    if f64::from(a0[(seg + 1).min(N - 1)][3]) >= s {
                        break;
                    }
                }
            }
            pts[k] = with3(pts[k], hermite(&a0, n, s, seg));
        }
        let col = pb.colour;
        let centre = flags & 1 != 0;
        let wdb = pb.wdb * wd;
        let wde = pb.wde * wd;
        let colb = mulc(pb.colb, col);
        let cole = mulc(pb.cole, col);
        let (mut coeb, mut coee) = (pb.coeb, pb.coee);
        if edge {
            coeb = mulc(coeb, col);
            coee = mulc(coee, col);
        }
        let (mut wdc, mut colc, mut coec) = (pb.wdc, pb.colc, pb.coec);
        if centre {
            wdc *= wd;
            colc = mulc(colc, col);
            if edge {
                coec = mulc(coec, col);
            }
        }
        let step = 1.0 / (n - 1) as f64;
        let mut first: i64 = 0;
        let mut dir: i64 = 1;
        let mut t_step = step;
        if flags & 0x40 != 0 {
            t_step = (step * length) / pb.len;
            if flags & 0x80 != 0 {
                t_step = -t_step;
                first = (per * n) as i64 - 1;
                dir = -1;
            }
        }
        let vc = n * per;
        // The vertex UV is the UNTRANSFORMED strip coordinate: (x, t) + 0.5 with x across = -0.5 / 0 / +0.5, t along =
        // -0.5 + k * step (engine.gd:1625-1643; the shader's uv_xf takes uv - 0.5). Each texture layer applies ITS OWN UvSt set (`TCn` -> set `slot.uv_set`: scale, rotation,
        // scroll) as the layer's UV matrix in the renderer (render `frame.rs`); the sim bakes the 4 sets into 4 vertex UVs,
        // which is the same affine map. (Earlier, only set 0 was baked and every layer read it: layers meant to be
        // stretched along the link by a small scale were crushed by set 0's large one.)
        let mut uv = vec![[0.0f32; 2]; vc];
        let mut t = -0.5f64;
        let mut v = first;
        for _ in 0..n {
            let vi = |o: i64| (v + o * dir) as usize;
            if !edge {
                uv[vi(0)] = [0.0, (t + 0.5) as f32];
                uv[vi(1)] = [1.0, (t + 0.5) as f32];
            } else {
                uv[vi(0)] = [0.0, (t + 0.5) as f32];
                uv[vi(1)] = [0.5, (t + 0.5) as f32];
                uv[vi(2)] = [1.0, (t + 0.5) as f32];
            }
            v += per as i64 * dir;
            t += t_step;
        }
        let mut vcol = vec![[0.0f32; 4]; vc];
        let mut set_vcol = |k: usize, cc: [f32; 4], ce: [f32; 4]| {
            if edge {
                vcol[3 * k] = ce;
                vcol[3 * k + 1] = cc;
                vcol[3 * k + 2] = ce;
            } else {
                vcol[2 * k] = cc;
                vcol[2 * k + 1] = cc;
            }
        };
        let pncc = self.pncc;
        if !centre {
            let mut u = 0.0;
            for k in 0..n {
                let cc = color_unpack(lerpc(colb, cole, u));
                let ce = if edge { color_unpack(lerpc(coeb, coee, u)) } else { cc };
                set_vcol(k, cc, ce);
                pts[k][3] = (u * (wde - wdb) + wdb) as f32;
                u += step;
            }
        } else {
            let mut u2 = 0.0;
            for k in 0..pncc.min(n) {
                let cc = color_unpack(lerpc(colb, colc, u2));
                let ce = if edge { color_unpack(lerpc(coeb, coec, u2)) } else { cc };
                set_vcol(k, cc, ce);
                pts[k][3] = (u2 * (wdc - wdb) + wdb) as f32;
                u2 += 1.0 / pncc as f64;
            }
            let mut u3 = 0.0;
            for k in pncc..n {
                let cc = color_unpack(lerpc(colc, cole, u3));
                let ce = if edge { color_unpack(lerpc(coec, coee, u3)) } else { cc };
                set_vcol(k, cc, ce);
                pts[k][3] = (u3 * (wde - wdc) + wdc) as f32;
                u3 += 1.0 / (n - pncc - 1).max(1) as f64;
            }
        }
        let axis_sel = (flags >> 12) & 0xf;
        let mut a = Vec3::ZERO;
        if axis_sel <= 2 {
            a = pb.w.basis.column(axis_sel as usize).normalized();
        }
        let cam = g.cam_local.map(|c| c.eye).unwrap_or(Vec3::ZERO);
        let mut pos = vec![[0.0f32; 3]; vc];
        for k in 0..n {
            if flags & 0x10 == 0 {
                let im = k.saturating_sub(1);
                let ip = (k + 1).min(n - 1);
                let v = v3(pts[k]) - cam;
                let t = v3(pts[im]) - v3(pts[ip]);
                let c = Vec3::new(v.z * t.y - v.y * t.z, v.x * t.z - v.z * t.x, v.y * t.x - v.x * t.y);
                let l = c.length();
                a = if l >= 1e-5 { c.scale(1.0 / f64::from(l)) } else { Vec3::ZERO };
            }
            let hw = f64::from(pts[k][3]);
            let pk = v3(pts[k]);
            if edge {
                pos[3 * k] = (pk - a.scale(hw)).to_arr();
                pos[3 * k + 1] = pk.to_arr();
                pos[3 * k + 2] = (pk + a.scale(hw)).to_arr();
            } else {
                pos[2 * k] = (pk - a.scale(hw)).to_arr();
                pos[2 * k + 1] = (pk + a.scale(hw)).to_arr();
            }
        }
        let mut idx = Vec::new();
        if edge {
            for k in 0..n - 1 {
                let b = (3 * k) as u32;
                for o in [0, 1, 4, 4, 3, 0, 1, 2, 4, 2, 5, 4] {
                    idx.push(b + o);
                }
            }
        } else {
            for j in 0..n - 1 {
                let b = (2 * j) as u32;
                idx.extend_from_slice(&[b, b + 1, b + 3, b + 3, b + 2, b]);
            }
        }
        (Geometry::Mesh { pos, uv, col: vcol, idx }, Space::Node)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
