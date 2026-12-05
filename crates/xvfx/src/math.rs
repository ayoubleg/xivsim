//! Matrix and vector types with the Godot sim's float32 arithmetic, and the engine's transform pieces.
//!
//! CONVENTION. The game uses 3x4 row-vector matrices (`v' = v * R + t`, row i = image of axis i;
//! `xiv_vfx_engine.gd:6-9`, `xiv_vfx_chain.gd:6-8`). The Godot sim stores the same linear map as a column-vector
//! `Transform3D` whose basis COLUMNS are the engine rows (`to_t3d`, engine.gd:2571). [`Basis`] / [`Xform`] here are
//! that Godot form (`rows` = Godot `Basis::rows`, columns = engine rows), so the GDScript expressions port operator
//! for operator; [`Xform::to_engine`] gives the engine's 12-float layout. Space: engine space (yalm, left-handed
//! +X right, +Y up, +Z forward). The Godot handedness mirror and YALM scale of `xiv_vfx_instance.gd:81-86` are a Godot
//! scene concern and are NOT applied here.
//!
//! Arithmetic: `Vector3` / `Basis` / `Transform3D` components are float32 in the Godot sim (single-precision build);
//! the products below follow Godot 4.7's operator definitions (`core/math/basis.cpp`, `transform_3d.h`) term by term.
//! `sin` / `cos` are Rust's (the sim links MinGW's): results agree to a few ULP, not bit for bit (`core.hpp:7-9`).

use std::ops::{Add, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };
    pub const RIGHT: Vec3 = Vec3 { x: 1.0, y: 0.0, z: 0.0 };
    pub const UP: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
    /// Godot `Vector3.BACK` = +Z.
    pub const BACK: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 1.0 };

    pub const fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    pub fn from_f64(a: [f64; 3]) -> Vec3 {
        Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32)
    }
    pub fn from_arr(a: [f32; 3]) -> Vec3 {
        Vec3::new(a[0], a[1], a[2])
    }
    pub fn to_arr(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
    /// Godot `Vector3::dot`: x*x' + y*y' + z*z'.
    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    /// Godot `Vector3::length` (sqrt of the float32 squared length).
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    /// Component product (`Vector3 * Vector3`).
    pub fn mul(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    /// `Vector3 * float` (GDScript double cast to float32 first, core.hpp:6).
    pub fn scale(self, d: f64) -> Vec3 {
        let f = d as f32;
        Vec3::new(self.x * f, self.y * f, self.z * f)
    }
    /// Godot `Vector3::normalized` (zero stays zero).
    pub fn normalized(self) -> Vec3 {
        let l = self.x * self.x + self.y * self.y + self.z * self.z;
        if l == 0.0 {
            Vec3::ZERO
        } else {
            let l = l.sqrt();
            Vec3::new(self.x / l, self.y / l, self.z / l)
        }
    }
    pub fn is_zero(self) -> bool {
        self.x == 0.0 && self.y == 0.0 && self.z == 0.0
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

/// Godot `Basis` (float32 `rows`). Column i = engine row i.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basis {
    pub rows: [[f32; 3]; 3],
}

impl Default for Basis {
    fn default() -> Self {
        Basis::IDENTITY
    }
}

impl Basis {
    pub const IDENTITY: Basis = Basis { rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };

    /// Godot `Basis(x_axis, y_axis, z_axis)`: the three vectors are COLUMNS.
    pub fn from_columns(x: Vec3, y: Vec3, z: Vec3) -> Basis {
        Basis { rows: [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]] }
    }
    /// Godot `Basis.from_scale`.
    pub fn from_scale(s: Vec3) -> Basis {
        Basis { rows: [[s.x, 0.0, 0.0], [0.0, s.y, 0.0], [0.0, 0.0, s.z]] }
    }
    pub fn column(&self, i: usize) -> Vec3 {
        Vec3::new(self.rows[0][i], self.rows[1][i], self.rows[2][i])
    }
    /// Godot `Basis(axis, angle)` = `set_axis_angle` (basis.cpp): angle converted to float32, `cosf` / `sinf`.
    pub fn from_axis_angle(axis: Vec3, angle: f64) -> Basis {
        let a = angle as f32;
        let sq = Vec3::new(axis.x * axis.x, axis.y * axis.y, axis.z * axis.z);
        let cosine = a.cos();
        let mut r = [[0.0f32; 3]; 3];
        r[0][0] = sq.x + cosine * (1.0 - sq.x);
        r[1][1] = sq.y + cosine * (1.0 - sq.y);
        r[2][2] = sq.z + cosine * (1.0 - sq.z);
        let sine = a.sin();
        let t = 1.0 - cosine;
        let mut xyzt = axis.x * axis.y * t;
        let mut zyxs = axis.z * sine;
        r[0][1] = xyzt - zyxs;
        r[1][0] = xyzt + zyxs;
        xyzt = axis.x * axis.z * t;
        zyxs = axis.y * sine;
        r[0][2] = xyzt + zyxs;
        r[2][0] = xyzt - zyxs;
        xyzt = axis.y * axis.z * t;
        zyxs = axis.x * sine;
        r[1][2] = xyzt - zyxs;
        r[2][1] = xyzt + zyxs;
        Basis { rows: r }
    }
    /// Godot `Basis::xform` (`Basis * Vector3`): (row0 . v, row1 . v, row2 . v).
    pub fn xform(&self, v: Vec3) -> Vec3 {
        let r = &self.rows;
        Vec3::new(
            r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z,
            r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z,
            r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z,
        )
    }
    /// Godot `Basis * Basis` (basis.h: `p_matrix.tdotx(rows[i])` ...): (a*b)[i][j] = b[0][j] a[i][0] + b[1][j] a[i][1] + b[2][j] a[i][2].
    pub fn mul(&self, b: &Basis) -> Basis {
        let a = &self.rows;
        let b = &b.rows;
        let mut r = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] = b[0][j] * a[i][0] + b[1][j] * a[i][1] + b[2][j] * a[i][2];
            }
        }
        Basis { rows: r }
    }
    /// Godot `Basis::determinant`.
    pub fn determinant(&self) -> f32 {
        let r = &self.rows;
        r[0][0] * (r[1][1] * r[2][2] - r[2][1] * r[1][2]) - r[1][0] * (r[0][1] * r[2][2] - r[2][1] * r[0][2])
            + r[2][0] * (r[0][1] * r[1][2] - r[1][1] * r[0][2])
    }
    /// Godot `Basis::inverse` (cofactor form).
    pub fn inverse(&self) -> Basis {
        let r = &self.rows;
        let co = [
            r[1][1] * r[2][2] - r[1][2] * r[2][1],
            r[1][2] * r[2][0] - r[1][0] * r[2][2],
            r[1][0] * r[2][1] - r[1][1] * r[2][0],
        ];
        let det = r[0][0] * co[0] + r[0][1] * co[1] + r[0][2] * co[2];
        let s = 1.0 / det;
        Basis {
            rows: [
                [co[0] * s, (r[0][2] * r[2][1] - r[0][1] * r[2][2]) * s, (r[0][1] * r[1][2] - r[0][2] * r[1][1]) * s],
                [co[1] * s, (r[0][0] * r[2][2] - r[0][2] * r[2][0]) * s, (r[0][2] * r[1][0] - r[0][0] * r[1][2]) * s],
                [co[2] * s, (r[0][1] * r[2][0] - r[0][0] * r[2][1]) * s, (r[0][0] * r[1][1] - r[0][1] * r[1][0]) * s],
            ],
        }
    }
    /// Godot `Basis::orthonormalized` (Gram-Schmidt on the columns).
    pub fn orthonormalized(&self) -> Basis {
        let x = self.column(0).normalized();
        let mut y = self.column(1);
        y = (y - x.scale(f64::from(x.dot(y)))).normalized();
        let mut z = self.column(2);
        z = (z - x.scale(f64::from(x.dot(z))) - y.scale(f64::from(y.dot(z)))).normalized();
        Basis::from_columns(x, y, z)
    }
}

/// Godot `Transform3D`: `p' = basis * p + origin`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xform {
    pub basis: Basis,
    pub origin: Vec3,
}

impl Xform {
    pub const IDENTITY: Xform = Xform { basis: Basis::IDENTITY, origin: Vec3::ZERO };

    pub fn new(basis: Basis, origin: Vec3) -> Xform {
        Xform { basis, origin }
    }
    /// Godot `Transform3D * Vector3`: basis.xform(v) + origin.
    pub fn xform(&self, v: Vec3) -> Vec3 {
        self.basis.xform(v) + self.origin
    }
    /// Godot `Transform3D * Transform3D`: origin = xform(b.origin), basis = basis * b.basis.
    pub fn mul(&self, b: &Xform) -> Xform {
        Xform { origin: self.xform(b.origin), basis: self.basis.mul(&b.basis) }
    }
    /// Godot `Transform3D::affine_inverse`.
    pub fn affine_inverse(&self) -> Xform {
        let inv = self.basis.inverse();
        Xform { basis: inv, origin: inv.xform(-self.origin) }
    }
    /// The engine's 12 floats (rows 0-2 of the 3x3 = Godot columns, then the translation), engine.gd:2575 `from_t3d`.
    pub fn to_engine(&self) -> [f32; 12] {
        let b = &self.basis;
        let (x, y, z) = (b.column(0), b.column(1), b.column(2));
        [x.x, x.y, x.z, y.x, y.y, y.z, z.x, z.y, z.z, self.origin.x, self.origin.y, self.origin.z]
    }
    /// engine.gd:2571 `to_t3d` (12 engine floats -> Godot form, each value rounded to float32).
    pub fn from_engine(a: &[f64; 12]) -> Xform {
        Xform {
            basis: Basis::from_columns(
                Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32),
                Vec3::new(a[3] as f32, a[4] as f32, a[5] as f32),
                Vec3::new(a[6] as f32, a[7] as f32, a[8] as f32),
            ),
            origin: Vec3::new(a[9] as f32, a[10] as f32, a[11] as f32),
        }
    }
}

/// `CH.rot_matrix` (xiv_vfx_chain.gd:46-63; frame_emit.cpp:83 `rot_m`): rotation of an euler triple in the ROT / RoOT
/// order, leftmost applied first: 0 XYZ, 1 YZX, 2 ZXY, 3 XZY, 4 YXZ, 5 ZYX (reverse-32 Q3, unit math/14040bbb0).
/// Unknown orders take the order-2 product, as the GDScript `return` after the match.
pub fn rot_matrix(e: Vec3, order: i64) -> Basis {
    let rx = Basis::from_axis_angle(Vec3::RIGHT, f64::from(e.x));
    let ry = Basis::from_axis_angle(Vec3::UP, f64::from(e.y));
    let rz = Basis::from_axis_angle(Vec3::BACK, f64::from(e.z));
    match order {
        0 => rz.mul(&ry).mul(&rx),
        1 => rx.mul(&rz).mul(&ry),
        3 => ry.mul(&rz).mul(&rx),
        4 => rz.mul(&rx).mul(&ry),
        5 => rx.mul(&ry).mul(&rz),
        _ => ry.mul(&rx).mul(&rz),
    }
}

/// `CH.compose` (xiv_vfx_chain.gd:67-80; frame_emit.cpp:98): ComposeSRT (FUN_14040c700) by CCOT, "applied to a point":
/// 0 S,R,T | 1 T,S,R | 2 R,T,S | 3 T,R,S | 4 S,T,R | 5 R,S,T.
pub fn compose(s: Vec3, r: &Basis, t: Vec3, ccot: i64) -> Xform {
    let sb = Basis::from_scale(s);
    match ccot {
        1 => Xform::new(r.mul(&sb), r.xform(sb.xform(t))),
        2 => Xform::new(sb.mul(r), sb.xform(t)),
        3 => Xform::new(sb.mul(r), sb.xform(r.xform(t))),
        4 => Xform::new(r.mul(&sb), r.xform(t)),
        5 => Xform::new(sb.mul(r), t),
        _ => Xform::new(r.mul(&sb), t),
    }
}

/// `CH.engine_mode` (xiv_vfx_chain.gd:23-35, FUN_14039f4b8): PICd raw -> engine mode: 4->2, 5->3, 6->0, 7->1, 9->8.
pub fn engine_mode(pic: i32) -> i32 {
    match pic {
        4 => 2,
        5 => 3,
        6 => 0,
        7 => 1,
        9 => 8,
        p => p,
    }
}

// ---- engine-layout (12 doubles, row-vector) helpers used by the D2 shapes and the root matrix ----

/// engine.gd:18 `identity`.
pub fn m34_identity() -> [f64; 12] {
    [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]
}

/// FUN_14037c6a0 (engine.gd:23 `mat34_mul`, unit math/14037c6a0): out = p2 * p3 (p2 applied first), operand order kept.
pub fn mat34_mul(p2: &[f64; 12], p3: &[f64; 12]) -> [f64; 12] {
    let (f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11, f12, f13) =
        (p2[10], p2[11], p3[4], p2[0], p2[2], p3[1], p3[7], p3[5], p3[2], p3[8], p3[3], p3[0], p3[6]);
    let (f14, f15, f16, f17, f18, f19, f20, f21, f22, f23, f24) =
        (p2[1], p2[4], p2[3], p2[5], p2[7], p2[6], p2[8], p2[9], p3[9], p3[10], p3[11]);
    let mut o = [0.0; 12];
    o[0] = f12 * f4 + f11 * f14 + f13 * f5;
    o[1] = f14 * f3 + f6 * f4 + f7 * f5;
    o[10] = f21 * f6 + f1 * f3 + f2 * f7 + f23;
    o[2] = f8 * f14 + f9 * f4 + f5 * f10;
    o[3] = f15 * f11 + f16 * f12 + f17 * f13;
    o[4] = f15 * f3 + f16 * f6 + f7 * f17;
    o[9] = f21 * f12 + f1 * f11 + f2 * f13 + f22;
    o[6] = f11 * f18 + f12 * f19 + f13 * f20;
    o[5] = f8 * f15 + f9 * f16 + f10 * f17;
    o[11] = f21 * f9 + f1 * f8 + f2 * f10 + f24;
    o[7] = f3 * f18 + f6 * f19 + f7 * f20;
    o[8] = f8 * f18 + f9 * f19 + f10 * f20;
    o
}

/// engine.gd:66 `_mul33`: 3x3 product with the translations zeroed.
fn mul33(a: &[f64; 12], b: &[f64; 12]) -> [f64; 12] {
    let mut z = *a;
    let mut w = *b;
    for i in 9..12 {
        z[i] = 0.0;
        w[i] = 0.0;
    }
    mat34_mul(&z, &w)
}

/// engine.gd:76 `_axis`: D3DX-style single-axis matrix (0 X, 1 Y, 2 Z).
fn axis34(axis: usize, c: f64, s: f64) -> [f64; 12] {
    let mut m = m34_identity();
    match axis {
        0 => {
            m[4] = c;
            m[5] = s;
            m[7] = -s;
            m[8] = c;
        }
        1 => {
            m[0] = c;
            m[2] = -s;
            m[6] = s;
            m[8] = c;
        }
        _ => {
            m[0] = c;
            m[1] = s;
            m[3] = -s;
            m[4] = c;
        }
    }
    m
}

/// FUN_14040bbb0 (engine.gd:100 `rotation_order`, unit math/14040bbb0): the engine's rotation matrix of an euler triple,
/// one branch per zero / non-zero angle pattern. Euler components come from a float32 `Vector3`; cos / sin in double.
pub fn rotation_order(e: Vec3, order: i64) -> [f64; 12] {
    let (f1, f2, f3) = (f64::from(e.x), f64::from(e.y), f64::from(e.z));
    let rx = axis34(0, f1.cos(), f1.sin());
    let ry = axis34(1, f2.cos(), f2.sin());
    let rz = axis34(2, f3.cos(), f3.sin());
    let b4 = f3 != 0.0;
    if f1 == 0.0 {
        if f2 == 0.0 {
            return if b4 { rz } else { m34_identity() };
        }
        if !b4 {
            return ry;
        }
        return match order {
            0 | 1 | 4 => mul33(&ry, &rz),
            2 | 3 | 5 => mul33(&rz, &ry),
            _ => m34_identity(),
        };
    }
    if f2 == 0.0 {
        if !b4 {
            return rx;
        }
        return match order {
            0 | 3 | 4 => mul33(&rx, &rz),
            1 | 2 | 5 => mul33(&rz, &rx),
            _ => m34_identity(),
        };
    }
    if !b4 {
        return match order {
            0 | 2 | 3 => mul33(&rx, &ry),
            1 | 4 | 5 => mul33(&ry, &rx),
            _ => m34_identity(),
        };
    }
    match order {
        0 => mat34_mul(&mul33(&rx, &ry), &rz),
        1 => mat34_mul(&mul33(&ry, &rz), &rx),
        2 => mat34_mul(&mul33(&rz, &rx), &ry),
        3 => mat34_mul(&mul33(&rx, &rz), &ry),
        4 => mat34_mul(&mul33(&ry, &rx), &rz),
        5 => mat34_mul(&mul33(&rz, &ry), &rx),
        _ => m34_identity(),
    }
}

/// Unit time/1403b1350 section 2b, 14037b800 `rot_from_euler` (engine.gd:1111): angles in radians, halved, quaternion
/// `qx = cy sx cz - sy cx sz`, `qy = sy cx cz + cy sx sz`, `qz = cy cx sz - sy sx cz`, `qw = sy sx sz + cy cx cz`, matrix
/// rows as the unit lists them (9 floats, engine row form). Double precision like the GDScript transcription.
pub fn rot_from_euler(rx: f64, ry: f64, rz: f64) -> [f64; 9] {
    let h = |a: f64| (a * 0.5).sin_cos();
    let (sx, cx) = h(rx);
    let (sy, cy) = h(ry);
    let (sz, cz) = h(rz);
    let qx = cy * sx * cz - sy * cx * sz;
    let qy = sy * cx * cz + cy * sx * sz;
    let qz = cy * cx * sz - sy * sx * cz;
    let qw = sy * sx * sz + cy * cx * cz;
    let m = [
        1.0 - 2.0 * (qy * qy + qz * qz),
        2.0 * (qx * qy - qw * qz),
        2.0 * (qx * qz + qw * qy),
        2.0 * (qx * qy + qw * qz),
        1.0 - 2.0 * (qx * qx + qz * qz),
        2.0 * (qy * qz - qw * qx),
        2.0 * (qx * qz - qw * qy),
        2.0 * (qy * qz + qw * qx),
        1.0 - 2.0 * (qx * qx + qy * qy),
    ];
    m
}

/// Unit time/1403b1350 section 2 (engine.gd:1130 `root_matrix`): root = S(RvS) x R(-RvR) with t = RvP, then x the host
/// matrix diag(host scale). [`root_matrix_r`] with RvR = 0.
pub fn root_matrix(rvs: [f64; 3], rvp: [f64; 3], host_scale: [f64; 3]) -> [f64; 12] {
    root_matrix_r(rvs, rvp, [0.0; 3], host_scale)
}

/// [`root_matrix`] with the header rotation RvR (radians): R = `rot_from_euler(-RvRx, -RvRy, -RvRz)`, S first
/// (14037bde0 `mat33_mul(S, R)`), section 2b of the unit; engine.gd:1130-1140.
pub fn root_matrix_r(rvs: [f64; 3], rvp: [f64; 3], rvr: [f64; 3], host_scale: [f64; 3]) -> [f64; 12] {
    let s34 = [rvs[0], 0.0, 0.0, 0.0, rvs[1], 0.0, 0.0, 0.0, rvs[2], 0.0, 0.0, 0.0];
    let mut r34 = m34_identity();
    if rvr != [0.0; 3] {
        let r9 = rot_from_euler(-rvr[0], -rvr[1], -rvr[2]);
        r34[..9].copy_from_slice(&r9);
    }
    let sr = mat34_mul(&s34, &r34);
    let mut local = sr;
    local[9] = rvp[0];
    local[10] = rvp[1];
    local[11] = rvp[2];
    let host = [host_scale[0], 0.0, 0.0, 0.0, host_scale[1], 0.0, 0.0, 0.0, host_scale[2], 0.0, 0.0, 0.0];
    mat34_mul(&local, &host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-6
    }

    #[test]
    fn axis_angle_matches_engine_axes() {
        // Godot Basis(axis, +a) on a column vector == the engine's row-vector D3DX axis matrix (xiv_vfx_chain.gd:39-40).
        for (axis, ai) in [(Vec3::RIGHT, 0usize), (Vec3::UP, 1), (Vec3::BACK, 2)] {
            let a = 0.7f64;
            let b = Basis::from_axis_angle(axis, a);
            let e = axis34(ai, (a as f32).cos() as f64, (a as f32).sin() as f64);
            let g = Xform::new(b, Vec3::ZERO).to_engine();
            for k in 0..9 {
                assert!(close(g[k], e[k] as f32), "axis {ai} k {k}: {} vs {}", g[k], e[k]);
            }
        }
    }

    #[test]
    fn rot_matrix_equals_rotation_order() {
        // CH.rot_matrix (Godot form) and FUN_14040bbb0 (engine form) are the same rotation for every order.
        let e = Vec3::new(0.3, -1.1, 2.0);
        for order in 0..6 {
            let g = Xform::new(rot_matrix(e, order), Vec3::ZERO).to_engine();
            let r = rotation_order(e, order);
            for k in 0..9 {
                assert!((g[k] as f64 - r[k]).abs() < 1e-6, "order {order} k {k}: {} vs {}", g[k], r[k]);
            }
        }
    }

    #[test]
    fn compose_srt_point() {
        // CCOT 0: p' = R(S p) + T
        let r = rot_matrix(Vec3::new(0.0, 0.5, 0.0), 2);
        let x = compose(Vec3::new(2.0, 3.0, 4.0), &r, Vec3::new(1.0, 2.0, 3.0), 0);
        let p = x.xform(Vec3::new(1.0, 1.0, 1.0));
        let q = r.xform(Vec3::new(2.0, 3.0, 4.0)) + Vec3::new(1.0, 2.0, 3.0);
        assert!(close(p.x, q.x) && close(p.y, q.y) && close(p.z, q.z));
    }

    #[test]
    fn inverse_roundtrip() {
        let x = compose(Vec3::new(2.0, 3.0, 0.5), &rot_matrix(Vec3::new(0.2, 0.4, 0.6), 0), Vec3::new(1.0, -2.0, 3.0), 0);
        let i = x.affine_inverse();
        let p = i.xform(x.xform(Vec3::new(0.3, 0.7, -0.2)));
        assert!((p.x - 0.3).abs() < 1e-5 && (p.y - 0.7).abs() < 1e-5 && (p.z + 0.2).abs() < 1e-5);
    }
}
