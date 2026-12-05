//! Curve evaluation: key curves, RGB curves, the 1-axis / 3-axis / colour evaluators with their random records.
//!
//! Port of the strict path of the Godot sim (Waju-Sims, `scenes/tea/visuals/xiv_vfx/xiv_vfx_engine.gd`, "STAGE H2" and
//! "R15" sections) and of its bit-identical C++ twin (`native/xiv_vfx_native/src/curve.cpp`, `curve.hpp`). Units:
//! `REF/apricot_port/curve/1403966c0_curve_key_eval.md` (key evaluator), curve/140397260 (random record),
//! 14039a850 (RGB keys), tables 1428b82c8 / 1428b82f0 / 1428b8300 (1-axis / 3-axis evaluators, AxisConnect layouts).
//!
//! Numbers follow the GDScript exactly: scalars are `f64` (GDScript `float`), integer steps are `i64` (GDScript `int`,
//! truncating `/`), the constant `_C15` is the double 0.0666667. Results land in `f32` only where the Godot code stores
//! them in a `Vector3` (see [`Curve3Def::eval_plain`]).

use crate::rng::Rng;
use xivsim_xivformats::avfx::{Curve, Curve3, CurveColor};

/// `_C15` (engine.gd:830, curve.cpp:13): the tangent scale of the s8 weights (float32 0x3d888889 read as this double).
pub const C15: f64 = 0.0666667;

/// A decoded key curve (`_ckc_build` engine.gd:983, C++ K record curve.hpp:6): times `T = int(time) & 0x3fff`,
/// modes `M = int(kind) & 3`, weights `A/B = roundi(x * 15) / roundi(y * 15)`, values `V = z`.
/// `pre` / `post` are `BvPr & 3` / `BvPo & 3`; `random` is `RanT & 7` (the record mode, engine.gd:2954 `rec_mode`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyCurve {
    pub pre: i64,
    pub post: i64,
    pub mode: i32,
    pub t: Vec<i64>,
    pub m: Vec<i64>,
    pub a: Vec<i64>,
    pub b: Vec<i64>,
    pub v: Vec<f64>,
}

/// GDScript `roundi`: round half away from zero.
fn roundi(x: f64) -> i64 {
    x.round() as i64
}

impl KeyCurve {
    /// Decodes a file curve; `None` = the absent curve (evaluates to the default, mode 0).
    pub fn new(c: Option<&Curve>) -> KeyCurve {
        let Some(c) = c else { return KeyCurve::default() };
        let mut k = KeyCurve {
            pre: i64::from(c.pre) & 3,
            post: i64::from(c.post) & 3,
            mode: c.random & 7,
            ..KeyCurve::default()
        };
        for key in &c.keys {
            k.t.push(i64::from(key.time) & 0x3fff);
            k.m.push(i64::from(key.kind) & 3);
            k.a.push(roundi(f64::from(key.data[0]) * 15.0));
            k.b.push(roundi(f64::from(key.data[1]) * 15.0));
            k.v.push(f64::from(key.data[2]));
        }
        k
    }

    pub fn len(&self) -> usize {
        self.v.len()
    }

    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }

    /// `rec_present` (engine.gd:2950): a curve with at least one key.
    pub fn present(&self) -> bool {
        !self.v.is_empty()
    }

    /// `curve_bsearch_p` (engine.gd:1005): Tc = int(ceilf(t)); last key whose time < Tc, clamped at 0.
    fn bsearch(&self, t: f64) -> usize {
        let tc = t.ceil() as i64;
        let mut lo: i64 = 0;
        let mut hi: i64 = self.v.len() as i64 - 1;
        loop {
            let mid = (lo + hi) >> 1;
            if self.t[mid as usize] - tc < 0 {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
            if lo > hi {
                break;
            }
        }
        (lo - 1).max(0) as usize
    }

    /// `curve_interp_p` (engine.gd:1021, curve.cpp:46): INTERP table 14215de68 indexed by the mode of key i+1:
    /// 0 Hermite, 1 linear, 2 step, 3 the default.
    fn interp(&self, t: f64, i: usize, dflt: f64) -> f64 {
        let n = self.v.len();
        if i + 1 >= n {
            // Only reachable when every key has the same time and a repeat behaviour divides by int(span) = 0: a
            // GDScript runtime error, an out-of-record read in C++ (curve.cpp:78). Undefined in the oracle: default.
            return dflt;
        }
        let (tt, v) = (&self.t, &self.v);
        let t0 = tt[i] as f64;
        let t1 = tt[i + 1] as f64;
        match self.m[i + 1] {
            0 => {
                let span = (tt[i + 1] - tt[i]) as f64;
                let s = (t - t0) / span;
                let dv = v[i + 1] - v[i];
                let mut m1 = (self.b[i + 1] as f64 * C15) * dv;
                if i + 2 < n {
                    m1 = ((self.a[i + 1] as f64 * C15) * (v[i + 2] - v[i + 1]) + m1) * (span / (tt[i + 2] - tt[i]) as f64);
                }
                let mut m0 = self.a[i] as f64 * C15;
                if i > 0 {
                    m0 = ((self.b[i] as f64 * C15) * (v[i] - v[i - 1]) + dv * m0) * (span / (tt[i + 1] - tt[i - 1]) as f64);
                } else {
                    m0 *= dv;
                    // GDScript writes `dv * m0`; IEEE multiplication is commutative, the value is identical.
                }
                let s2 = s * s;
                let s3 = s2 * s;
                (((s3 + s3) - s2 * 3.0) + 1.0) * v[i] + (s2 * 3.0 - (s3 + s3)) * v[i + 1] + ((s3 - (s2 + s2)) + s) * m0 + (s3 - s2) * m1
            }
            1 => ((t - t0) / (tt[i + 1] - tt[i]) as f64) * (v[i + 1] - v[i]) + v[i],
            2 => {
                if t1 <= t {
                    v[i + 1]
                } else {
                    v[i]
                }
            }
            _ => dflt,
        }
    }

    /// `curve_key_eval` (engine.gd:913, curve.cpp:182, unit curve/1403966c0). `a2` / `a3` = the pair (+0x1c8, +0x1cc):
    /// the time used is `a2` when `post < 2`, else `a3`. No key -> `dflt`; one key -> its value; outside the keys the
    /// PRE / POST tables: 0 constant, 1 repeat, 2 repeat with offset (integer division, truncating), 3 constant.
    /// A zero span with repeat divides by zero in GDScript (runtime error) and gives 0 in C++ (`idiv`): 0 here as well.
    pub fn eval(&self, a2: f64, a3: f64, dflt: f64) -> f64 {
        let n = self.v.len();
        if n == 0 {
            return dflt;
        }
        if n == 1 {
            return self.v[0];
        }
        let t = if self.post < 2 { a2 } else { a3 };
        let tf = self.t[0] as f64;
        let tl = self.t[n - 1] as f64;
        let v0 = self.v[0];
        let vn = self.v[n - 1];
        if tf <= t {
            if t <= tl {
                return self.interp(t, self.bsearch(t), dflt);
            }
            let span = tl - tf;
            if self.post == 1 || self.post == 2 {
                let q = idiv((t - tl) as i64, span as i64);
                let tp = t - (q + 1) as f64 * span;
                let r = self.interp(tp, self.bsearch(tp), dflt);
                return if self.post == 1 { r } else { r + (vn - v0) * (q + 1) as f64 };
            }
            return vn;
        }
        let span2 = tl - tf;
        if self.pre == 1 || self.pre == 2 {
            let q2 = idiv((tf - t) as i64, span2 as i64);
            let tp2 = t + (q2 + 1) as f64 * span2;
            let r2 = self.interp(tp2, self.bsearch(tp2), dflt);
            return if self.pre == 1 { r2 } else { r2 - (vn - v0) * (q2 + 1) as f64 };
        }
        v0
    }

    /// The common one-time call `eval(t, t, dflt)` (CV.eval1 in strict mode, xiv_curve.gd:47-51).
    pub fn at(&self, t: f64, dflt: f64) -> f64 {
        self.eval(t, t, dflt)
    }
}

/// GDScript `int / int` (truncation); a zero divisor gives 0 (curve.cpp:79 `idiv`).
fn idiv(a: i64, b: i64) -> i64 {
    if b == 0 {
        0
    } else {
        a.wrapping_div(b)
    }
}

/// Random contribution of one record (engine.gd:2964 `curve_rv`, unit curve/140397260): modes 0..2 scale the stored
/// roll (no draw), 3..5 draw ONE value now, above 5 give 0.
pub fn curve_rv(r: f64, roll: i32, mode: i32, rng: &mut Rng) -> f64 {
    if mode <= 2 {
        return f64::from(roll) * 0.01 * r;
    }
    if mode > 5 {
        return 0.0;
    }
    let u = f64::from(rng.next() & 0xffff);
    let nr = -r;
    match mode {
        3 => ((r - nr) * u) / 65535.0 + nr,
        4 => (u * (r - 0.0)) / 65535.0 + 0.0,
        _ => (u * (0.0 - nr)) / 65535.0 + nr,
    }
}

/// A value curve with its random record (`curve1_eval`, engine.gd:3118, table 1428b82c8).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve1Def {
    pub key: KeyCurve,
    pub rand: KeyCurve,
}

impl Curve1Def {
    pub fn new(key: Option<&Curve>, rand: Option<&Curve>) -> Curve1Def {
        Curve1Def { key: KeyCurve::new(key), rand: KeyCurve::new(rand) }
    }

    /// key (default 0) + the random record when present.
    pub fn eval(&self, a2: f64, a3: f64, roll: i32, rng: &mut Rng) -> f64 {
        let k = self.key.eval(a2, a3, 0.0);
        if !self.rand.present() {
            return k;
        }
        let r = self.rand.eval(a2, a3, 0.0);
        k + curve_rv(r, roll, self.rand.mode, rng)
    }
}

/// AxisConnect3 layouts L0..L9 (engine.gd:3126, unit table 1428b8300).
pub const L3: [[usize; 3]; 10] = [[0, 1, 2], [0, 0, 0], [0, 0, 2], [0, 1, 0], [1, 1, 1], [1, 1, 2], [0, 1, 1], [2, 2, 2], [2, 1, 2], [0, 2, 2]];

/// A three-axis group (`Pos`, `Rot`, `Scl`, ...) with its random records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve3Def {
    /// false = the group itself is absent (`g is Dictionary` false in GDScript).
    pub present: bool,
    pub axis_connect: i64,
    pub axis_connect_random: i64,
    pub k: [KeyCurve; 3],
    pub r: [KeyCurve; 3],
}

impl Curve3Def {
    pub fn new(g: Option<&Curve3>) -> Curve3Def {
        let Some(g) = g else { return Curve3Def::default() };
        Curve3Def {
            present: true,
            axis_connect: i64::from(g.axis_connect),
            axis_connect_random: i64::from(g.axis_connect_random),
            k: [KeyCurve::new(g.x.as_ref()), KeyCurve::new(g.y.as_ref()), KeyCurve::new(g.z.as_ref())],
            r: [KeyCurve::new(g.rx.as_ref()), KeyCurve::new(g.ry.as_ref()), KeyCurve::new(g.rz.as_ref())],
        }
    }

    /// Record modes of the three random records (x, y, z), for the ctor rolls (`_ptcl_modes`, engine.gd:3255-3258).
    pub fn rand_modes(&self) -> [i32; 3] {
        [self.r[0].mode, self.r[1].mode, self.r[2].mode]
    }

    /// The 3-axis evaluator of the engine (`curve3_eval_n`, engine.gd:2989; curve.cpp:248): the three keys, the
    /// layout ACT, then (when any random record is present) one `curve_rv` per present axis in x, y, z order and the
    /// random layout ACTR. Draws happen only for present records of modes 3..5.
    pub fn eval(&self, a2: f64, a3: f64, dflt: f64, rolls: [i32; 3], rng: &mut Rng) -> [f64; 3] {
        let k = [self.k[0].eval(a2, a3, dflt), self.k[1].eval(a2, a3, dflt), self.k[2].eval(a2, a3, dflt)];
        let lay = L3[self.axis_connect.clamp(0, 9) as usize];
        let o = [k[lay[0]], k[lay[1]], k[lay[2]]];
        if !(self.r[0].present() || self.r[1].present() || self.r[2].present()) {
            return o;
        }
        let mut v = [0.0; 3];
        for a in 0..3 {
            if self.r[a].present() {
                v[a] = curve_rv(self.r[a].eval(a2, a3, 0.0), rolls[a], self.r[a].mode, rng);
            }
        }
        let rl = L3[self.axis_connect_random.clamp(0, 9) as usize];
        [o[0] + v[rl[0]], o[1] + v[rl[1]], o[2] + v[rl[2]]]
    }

    /// The plain three-axis value used by emitters and binders (`CV.eval3` in strict mode, xiv_curve.gd:91-127, native
    /// twin `g3` in frame_emit.cpp:124): `key_eval(t, t, def)` per axis rounded to float32 (a `Vector3`), then the axis
    /// connection by a `match` with no clamp (values outside 1..9 leave the vector unchanged). No random record, no draw.
    /// An absent group gives `def`.
    pub fn eval_plain(&self, t: f64, def: [f32; 3]) -> [f32; 3] {
        if !self.present {
            return def;
        }
        let mut v = [
            self.k[0].at(t, f64::from(def[0])) as f32,
            self.k[1].at(t, f64::from(def[1])) as f32,
            self.k[2].at(t, f64::from(def[2])) as f32,
        ];
        match self.axis_connect {
            1 => {
                v[1] = v[0];
                v[2] = v[0];
            }
            2 => v[1] = v[0],
            3 => v[2] = v[0],
            4 => {
                v[0] = v[1];
                v[2] = v[1];
            }
            5 => v[0] = v[1],
            6 => v[2] = v[1],
            7 => {
                v[0] = v[2];
                v[1] = v[2];
            }
            8 => v[0] = v[2],
            9 => v[1] = v[2],
            _ => {}
        }
        v
    }

    /// The engine 3-axis evaluator with all rolls 0 and no random draw possible (binder `Pos` curves are read with
    /// `EN.curve3_eval(..., [0, 0, 0])`, instance.gd:265): random records of modes 0..2 add 0, modes 3..5 still draw.
    pub fn eval_zero_rolls(&self, a2: f64, a3: f64, dflt: f64, rng: &mut Rng) -> [f64; 3] {
        self.eval(a2, a3, dflt, [0, 0, 0], rng)
    }
}

/// RGB key curve (`rgb_key_eval_n`, engine.gd:3027; C++ RGB record curve.hpp:8): times `int(time) & 0xfffffff`,
/// modes `int(kind) & 15`, the three values xyz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RgbCurve {
    pub pre: i64,
    pub post: i64,
    pub t: Vec<f64>,
    pub m: Vec<i64>,
    pub v: Vec<[f64; 3]>,
}

impl RgbCurve {
    pub fn new(c: Option<&Curve>) -> RgbCurve {
        let Some(c) = c else { return RgbCurve::default() };
        RgbCurve {
            pre: i64::from(c.pre) & 3,
            post: i64::from(c.post) & 3,
            t: c.keys.iter().map(|k| (i64::from(k.time) & 0xfff_ffff) as f64).collect(),
            m: c.keys.iter().map(|k| i64::from(k.kind) & 15).collect(),
            v: c.keys.iter().map(|k| [f64::from(k.data[0]), f64::from(k.data[1]), f64::from(k.data[2])]).collect(),
        }
    }

    pub fn present(&self) -> bool {
        !self.v.is_empty()
    }

    /// `_rgb_find` (engine.gd:3152): first segment [t_i, t_i+1] holding t, else 0.
    fn find(&self, t: f64) -> usize {
        for i in 0..self.v.len().saturating_sub(1) {
            if self.t[i] <= t && t <= self.t[i + 1] {
                return i;
            }
        }
        0
    }

    /// `_rgb_interp` (engine.gd:3160, RGBINTERP table 14215f128): mode of key i+1: 0 / 1 linear, 2 step, 3.. white.
    fn interp(&self, t: f64, i: usize) -> [f64; 3] {
        let m = self.m[i + 1];
        let (t0, t1) = (self.t[i], self.t[i + 1]);
        let (k0, k1) = (self.v[i], self.v[i + 1]);
        match m {
            0 | 1 => {
                let f = (t - t0) / (t1 - t0);
                [k0[0] + (k1[0] - k0[0]) * f, k0[1] + (k1[1] - k0[1]) * f, k0[2] + (k1[2] - k0[2]) * f]
            }
            2 => {
                if t1 <= t {
                    k1
                } else {
                    k0
                }
            }
            _ => [1.0, 1.0, 1.0],
        }
    }

    /// 14039a850 RGB key evaluator (engine.gd:3027): absent -> white, one key -> key 0, else PRE / POST with the repeat
    /// paths (span divisor `max(int(span), 1)`).
    pub fn eval(&self, t: f64) -> [f64; 3] {
        let n = self.v.len();
        if n == 0 {
            return [1.0, 1.0, 1.0];
        }
        if n == 1 {
            return self.v[0];
        }
        let t0 = self.t[0];
        let tl = self.t[n - 1];
        let span = tl - t0;
        let isp = (span as i64).max(1);
        if t0 < t {
            if t < tl {
                return self.interp(t, self.find(t));
            }
            if self.post == 1 || self.post == 2 {
                let q = idiv((t - tl) as i64, isp);
                let t2 = t - (q + 1) as f64 * span;
                return self.interp(t2, self.find(t2));
            }
            return self.v[n - 1];
        }
        if self.pre == 1 || self.pre == 2 {
            let q2 = idiv((t0 - t) as i64, isp);
            let t3 = t + (q2 + 1) as f64 * span;
            return self.interp(t3, self.find(t3));
        }
        self.v[0]
    }
}

/// A colour group (`Col`, `ColB`, `ColE`, `CEI`, `CEO`): RGB, A, RanR..RanA, SclR..SclA, Bri, RBri.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorDef {
    /// false = the group is absent (white, no draw).
    pub present: bool,
    pub rgb: RgbCurve,
    pub a: KeyCurve,
    pub ran: [KeyCurve; 4],
    pub scl: [KeyCurve; 4],
    pub bri: KeyCurve,
    pub rbri: KeyCurve,
}

impl ColorDef {
    pub fn new(c: Option<&CurveColor>) -> ColorDef {
        let Some(c) = c else { return ColorDef::default() };
        let k = |x: &Option<Curve>| KeyCurve::new(x.as_ref());
        ColorDef {
            present: true,
            rgb: RgbCurve::new(c.rgb.as_ref()),
            a: k(&c.a),
            ran: [k(&c.ran_r), k(&c.ran_g), k(&c.ran_b), k(&c.ran_a)],
            scl: [k(&c.scl_r), k(&c.scl_g), k(&c.scl_b), k(&c.scl_a)],
            bri: k(&c.bri),
            rbri: k(&c.ran_bri),
        }
    }

    /// Record modes of RanR, RanG, RanB, RanA, RBri (the 5 colour rolls of every ctor, engine.gd:3253-3254).
    pub fn rand_modes(&self) -> [i32; 5] {
        [self.ran[0].mode, self.ran[1].mode, self.ran[2].mode, self.ran[3].mode, self.rbri.mode]
    }

    /// `color_eval_n` (engine.gd:3056, curve.cpp:294): RGB (a2), A, the 4 random records (R, G, B, A in order), the
    /// 4 scales, then brightness and its random record. Returns RGBA.
    pub fn eval(&self, a2: f64, a3: f64, rolls: [i32; 5], rng: &mut Rng) -> [f64; 4] {
        let mut out = [1.0f64; 4];
        if !self.present {
            return out;
        }
        if self.rgb.present() {
            let c = self.rgb.eval(a2);
            out[..3].copy_from_slice(&c);
        }
        if self.a.present() {
            out[3] = self.a.eval(a2, a3, 1.0);
        }
        for i in 0..4 {
            let rec = &self.ran[i];
            if rec.present() {
                out[i] += curve_rv(rec.eval(a2, a3, 0.0), rolls[i], rec.mode, rng);
            }
        }
        for i in 0..4 {
            if self.scl[i].present() {
                out[i] *= self.scl[i].eval(a2, a3, 0.0);
            }
        }
        let hb = self.bri.present();
        let hr = self.rbri.present();
        if hb || hr {
            let mut s = 1.0;
            if hb {
                s = self.bri.eval(a2, a3, 1.0);
            }
            if hr {
                s += curve_rv(self.rbri.eval(a2, a3, 0.0), rolls[4], self.rbri.mode, rng);
            }
            for c in out.iter_mut().take(3) {
                *c *= s;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::avfx::Key;

    fn curve(pre: i32, post: i32, keys: &[(i16, i16, f32, f32, f32)]) -> Curve {
        Curve {
            tag: "X".into(),
            pre,
            post,
            random: 0,
            keys: keys.iter().map(|k| Key { time: k.0, kind: k.1, data: [k.2, k.3, k.4] }).collect(),
        }
    }

    #[test]
    fn absent_single_linear_step() {
        let none = KeyCurve::new(None);
        assert_eq!(none.at(3.0, 7.5), 7.5);
        let one = KeyCurve::new(Some(&curve(0, 0, &[(5, 1, 0.0, 0.0, 2.5)])));
        assert_eq!(one.at(-100.0, 0.0), 2.5);
        // linear 0 -> 10 over frames 0..10: value = t
        let lin = KeyCurve::new(Some(&curve(0, 0, &[(0, 1, 0.0, 0.0, 0.0), (10, 1, 0.0, 0.0, 10.0)])));
        assert_eq!(lin.at(2.5, 0.0), 2.5);
        assert_eq!(lin.at(-3.0, 0.0), 0.0, "pre constant");
        assert_eq!(lin.at(14.0, 0.0), 10.0, "post constant");
        // step: key 1 mode 2 -> value of key 0 until t >= t1
        let st = KeyCurve::new(Some(&curve(0, 0, &[(0, 2, 0.0, 0.0, 1.0), (4, 2, 0.0, 0.0, 3.0)])));
        assert_eq!(st.at(3.9, 0.0), 1.0);
        assert_eq!(st.at(4.0, 0.0), 3.0);
        // mode 3 -> the default
        let m3 = KeyCurve::new(Some(&curve(0, 0, &[(0, 3, 0.0, 0.0, 1.0), (4, 3, 0.0, 0.0, 3.0)])));
        assert_eq!(m3.at(2.0, -9.0), -9.0);
    }

    #[test]
    fn repeat_and_add_behaviours() {
        // post 1 repeat on 0 -> 10 linear: t = 13 -> q = int(3) / 10 = 0 -> tp = 13 - 10 = 3
        let rep = KeyCurve::new(Some(&curve(1, 1, &[(0, 1, 0.0, 0.0, 0.0), (10, 1, 0.0, 0.0, 10.0)])));
        assert_eq!(rep.at(13.0, 0.0), 3.0);
        assert_eq!(rep.at(-3.0, 0.0), 7.0, "pre repeat: q2 = 0, tp2 = -3 + 10");
        // post 2 uses a3 as the time and adds (vn - v0) * (q + 1)
        let add = KeyCurve::new(Some(&curve(2, 2, &[(0, 1, 0.0, 0.0, 0.0), (10, 1, 0.0, 0.0, 10.0)])));
        assert_eq!(add.eval(0.0, 23.0, 0.0), 23.0, "q = 1, tp = 3, r = 3 + 10 * 2");
        assert_eq!(add.eval(-13.0, 0.0, 0.0), 0.0, "post 2 reads a3 even before the keys");
        // pre 2 with post 0 reads a2
        let pre_add = KeyCurve::new(Some(&curve(2, 0, &[(0, 1, 0.0, 0.0, 0.0), (10, 1, 0.0, 0.0, 10.0)])));
        assert_eq!(pre_add.at(-13.0, 0.0), -13.0, "q2 = 1, tp2 = 7, 7 - 10 * 2");
        // BvPr / BvPo -1 = 3 after the mask: constant
        let neg = KeyCurve::new(Some(&curve(-1, -1, &[(0, 1, 0.0, 0.0, 0.0), (10, 1, 0.0, 0.0, 10.0)])));
        assert_eq!(neg.at(25.0, 0.0), 10.0);
    }

    #[test]
    fn hermite_by_hand() {
        // two keys, weights x = y = 1 (A = B = 15 -> 15 * C15 = 1.0000005): t = 5 of 0..10, values 0 -> 10.
        let c = KeyCurve::new(Some(&curve(0, 0, &[(0, 0, 1.0, 1.0, 0.0), (10, 0, 1.0, 1.0, 10.0)])));
        let w = 15.0 * C15;
        let (s, dv) = (0.5f64, 10.0f64);
        let m0 = dv * w;
        let m1 = w * dv;
        let s2 = s * s;
        let s3 = s2 * s;
        let want = (((s3 + s3) - s2 * 3.0) + 1.0) * 0.0 + (s2 * 3.0 - (s3 + s3)) * 10.0 + ((s3 - (s2 + s2)) + s) * m0 + (s3 - s2) * m1;
        assert_eq!(c.at(5.0, 0.0), want);
    }

    #[test]
    fn rgb_curve() {
        let c = RgbCurve::new(Some(&curve(0, 0, &[(0, 1, 0.0, 0.5, 1.0), (10, 1, 1.0, 0.5, 0.0)])));
        assert_eq!(c.eval(5.0), [0.5, 0.5, 0.5]);
        assert_eq!(c.eval(0.0), [0.0, 0.5, 1.0], "t0 < t is false at t0: key 0");
        assert_eq!(c.eval(10.0), [1.0, 0.5, 0.0]);
        assert_eq!(RgbCurve::new(None).eval(3.0), [1.0, 1.0, 1.0]);
    }

    #[test]
    fn random_record_modes() {
        let mut rng = Rng::new();
        assert_eq!(curve_rv(2.0, 50, 1, &mut rng), 1.0);
        assert_eq!(rng, Rng::new(), "modes <= 2 draw nothing");
        let mut a = Rng::new();
        let u = f64::from(a.next() & 0xffff);
        let mut b = Rng::new();
        assert_eq!(curve_rv(2.0, 0, 4, &mut b), (u * 2.0) / 65535.0);
        assert_eq!(curve_rv(2.0, 0, 6, &mut b), 0.0);
    }
}
