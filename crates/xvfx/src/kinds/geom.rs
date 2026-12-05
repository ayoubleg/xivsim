//! Geometry builders shared by the particle types: billboard matrices, quad corners, Disc grid, Laser ribbon, Windmill
//! blades, decal sizing. All in engine space with the Godot-form matrices of [`crate::math`] (basis columns = engine
//! rows, `P = x * row0 + y * row1 + z * row2 + t` = `Xform::xform`).

use super::{cross, Camera};
use crate::def::ParticleDef;
use crate::math::{compose, rot_matrix, Basis, Vec3, Xform};
use crate::particle::{is_billboard, ParticleInst};

/// FUN_14037cd80 look_at_lh (unit math/14037cd80, engine.gd:249): forward = normalize(target - origin), right =
/// normalize(up x forward), up' = forward x right; `None` when |target - origin|^2 < 1e-4 or |up . forward| > 0.99.
/// Returned in Godot form (columns = engine rows right, up', forward), translation = origin.
pub fn look_at_lh(origin: Vec3, target: Vec3, up: Vec3) -> Option<Xform> {
    let d = target - origin;
    let l2 = d.y * d.y + d.x * d.x + d.z * d.z;
    // 0x14211ed5c = 0x38d1b717, the float32 nearest to 1e-4
    if l2 < 1.0e-4_f32 {
        return None;
    }
    let inv = 1.0 / l2.sqrt();
    let f = Vec3::new(inv * d.x, inv * d.y, inv * d.z);
    let ul = (up.x * up.x + up.y * up.y + up.z * up.z).sqrt();
    let iu = 1.0 / ul;
    if (up.y * iu * f.y + up.x * iu * f.x + up.z * iu * f.z).abs() > 0.99 {
        return None;
    }
    let x5 = f.z * up.y - f.y * up.z;
    let x7 = f.x * up.z - f.z * up.x;
    let x8 = f.y * up.x - f.x * up.y;
    let n = 1.0 / (x7 * x7 + x5 * x5 + x8 * x8).sqrt();
    let r = Vec3::new(n * x5, n * x7, n * x8);
    let u = Vec3::new(r.z * f.y - r.y * f.z, r.x * f.z - r.z * f.x, r.y * f.x - r.x * f.y);
    Some(Xform::new(Basis::from_columns(r, u, f), origin))
}

/// The camera in particle-node space: eye through the affine inverse of the node matrix, axes through the inverse
/// basis then normalised (mesh_particle.gd:1475-1476 `to_local` / `ibp * axis`, :1702-1703).
pub fn camera_to_local(c: &Camera, node: &Xform) -> Camera {
    let inv = node.affine_inverse();
    let ib = node.basis.inverse();
    Camera {
        eye: inv.xform(c.eye),
        right: ib.xform(c.right).normalized(),
        up: ib.xform(c.up).normalized(),
        forward: ib.xform(c.forward).normalized(),
    }
}

/// The camera orientation block as a Godot basis (columns = rows right, up, forward).
pub fn camera_basis(c: &Camera) -> Basis {
    Basis::from_columns(c.right, c.up, c.forward)
}

/// World matrix of a camera-facing particle (unit particle/1403e1f00, final RBDT switch; reverse-15 item 5 and
/// reverse-32 Q4), computed in world space with the world camera:
/// - 4: `compose(S, R(E), CCOT) x lookAt(t, t + Cb+0x30, (0,1,0))`, `Cb+0x30` = the horizontal view direction
///   ([`Camera::forward_flat`], renderstate/1403b7f30): the plane is vertical, perpendicular to the view's heading
/// - 5: `compose(S, R(E), CCOT) x Cb` (translation kept)
/// - 6: `compose(S, R(E), CCOT) x lookAt(t, eye, Cb.up)`
/// - 8: `compose(S, R(E), CCOT) x lookAt(t, (eye.x, t.y, eye.z), (0,1,0))`
/// - 9: rows = (normalize((t - eye) x Y), normalize(Y), normalize(((t - eye) x Y) x Y)) with Y = row 1 of the chain
///   matrix, then `compose(S, rows, t, CCOT)`; the euler is NOT used (reverse-32 Q4).
/// - a simple Powder sprite (bSCt 0, any RBDT): the camera rows after `Rz(e2) Rx(e0) Ry(e1)` of the corner
///   (unit powder_orientation_and_scale_order sections 1-2 + 4 as the sim reads it, mesh_particle.gd:1308-1313).
///
/// S = the sim's billboard size (own scale x the parent scale chain, mesh_particle.gd:1847) times the node matrix
/// column lengths; E = own euler + BIA + the parent Z the core inherits. A degenerate lookAt falls back to the identity
/// rotation (the unit's static matrix 0x142aa4d50; its first fallback target `t + (0, 0, fVar20)` is not traced).
/// The camera roll offset `camObj+0xf8` of cases 5 / 6 is not applied (meaning INFERRED, value 0 expected at rest).
pub fn billboard(pd: &ParticleDef, p: &ParticleInst, node: &Xform, cam: &Camera) -> Option<Xform> {
    billboard_at(pd, p, p.world.origin, node, cam)
}

/// [`billboard`] with the particle's node-space translation given (a FitGround particle put on the floor).
pub fn billboard_at(pd: &ParticleDef, p: &ParticleInst, origin: Vec3, node: &Xform, cam: &Camera) -> Option<Xform> {
    let t = node.xform(origin);
    let ns = Vec3::new(node.basis.column(0).length(), node.basis.column(1).length(), node.basis.column(2).length());
    let row1 = node.basis.mul(&p.chain.w_rot).column(1);
    Some(billboard_matrix(pd.src.billboard, t, p.bb_size.mul(ns), p.bb_euler, pd.rot_order, pd.coord_order, row1, cam))
}

/// The matrix part of [`billboard`]: world translation `t`, size `s`, euler `e` (RoOT `order`, CCOT `ccot`), row 1 of
/// the chain matrix `row1` (RBDT 9), world camera.
#[allow(clippy::too_many_arguments)]
pub fn billboard_matrix(rbdt: i32, t: Vec3, s: Vec3, e: Vec3, order: i64, ccot: i64, row1: Vec3, cam: &Camera) -> Xform {
    if !is_billboard(rbdt) {
        // simple Powder sprite
        let r = camera_basis(cam)
            .mul(&Basis::from_axis_angle(Vec3::UP, f64::from(e.y)))
            .mul(&Basis::from_axis_angle(Vec3::RIGHT, f64::from(e.x)))
            .mul(&Basis::from_axis_angle(Vec3::BACK, f64::from(e.z)));
        return Xform::new(r.mul(&Basis::from_scale(s)), t);
    }
    let own = compose(s, &rot_matrix(e, order), Vec3::ZERO, ccot).basis;
    let lb = match rbdt {
        // Cb+0x30 = the horizontal view direction (renderstate/1403b7f30): upright whatever the pitch
        4 => look_at_lh(t, t + cam.forward_flat(), Vec3::UP).map(|l| l.basis),
        5 => Some(camera_basis(cam)),
        6 => look_at_lh(t, cam.eye, cam.up).map(|l| l.basis),
        8 => look_at_lh(t, Vec3::new(t.x - (t.x - cam.eye.x), t.y - 0.0, t.z - (t.z - cam.eye.z)), Vec3::UP).map(|l| l.basis),
        _ => {
            // 9
            let y = row1;
            let d = t - cam.eye;
            let a = cross(d, y);
            let b = cross(a, y);
            let n = |v: Vec3| {
                let l = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
                Vec3::new(v.x / l, v.y / l, v.z / l)
            };
            let rows = Basis::from_columns(n(a), n(y), n(b));
            return compose(s, &rows, t, ccot);
        }
    };
    let l = lb.unwrap_or(Basis::IDENTITY);
    Xform::new(l.mul(&own), t)
}

/// Quad vertex fill (unit quad/1403fef00 `1403fd950`, bMP clear, SS >= 1): corners `T +- .5 r_a +- .5 r_b` in the
/// plane chosen by RBDT (0 = YZ, 1 = XZ, else XY), as local points of the particle matrix; base UV c0..c3 = (0,0)
/// (1,0) (0,1) (1,1) (quad_uvcorners with no animation); indices `b+3, b+1, b, b, b+2, b+3`.
pub fn quad_mesh(rbdt: i32) -> crate::draw::Geometry {
    let pos = match rbdt {
        0 => [[0.0, -0.5, 0.5], [0.0, 0.5, 0.5], [0.0, -0.5, -0.5], [0.0, 0.5, -0.5]],
        1 => [[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5], [-0.5, 0.0, 0.5], [0.5, 0.0, 0.5]],
        _ => [[-0.5, 0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, -0.5, 0.0], [0.5, -0.5, 0.0]],
    };
    crate::draw::Geometry::Mesh {
        pos: pos.to_vec(),
        uv: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        col: vec![[1.0; 4]; 4],
        idx: vec![3, 1, 0, 0, 2, 3],
    }
}

/// Disc grid inputs (engine.gd:1769 `dS`): curve values and the data ints / floats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiscS {
    pub r0: f64,
    pub r1: f64,
    pub w0: f64,
    pub w1: f64,
    pub hin0: f64,
    pub hin1: f64,
    pub hout0: f64,
    pub hout1: f64,
    pub ang: f64,
    pub pifu: f64,
    pub ss: f64,
    pub rows: i64,
    pub cols: i64,
    pub parts: i64,
}

/// FUN_1403e8e50 + the index loop of FUN_1403e9ee0 (engine.gd:551 `disc_mesh`, unit disc/1403e8e50): per part, per row
/// i (t = i / (rows - 1)) the two edge points in the matrix's local XZ plane, per column j (u = j / (cols - 1)) the
/// eased point `ue = (u^4 - u) PIFU + u`, colour lerp(cEI, cEO, u), UV (u, t); quads (i0, i0+1, i2, i2, i0+1, i2+1).
pub fn disc_mesh(m: &Xform, s: &DiscS, cei: [f64; 4], ceo: [f64; 4]) -> crate::draw::Geometry {
    let (rows, cols, parts) = (s.rows, s.cols, s.parts);
    let mut pos = Vec::new();
    let mut col = Vec::new();
    let mut uvt = Vec::new();
    let mut idx = Vec::new();
    let len0 = f64::from(m.basis.column(0).length());
    let len2 = f64::from(m.basis.column(2).length());
    let mean = (len0 + len2) * 0.5;
    let tau = std::f64::consts::TAU;
    for part in 0..parts.max(0) {
        let base = pos.len() as u32;
        let phase = part as f64 * tau / parts as f64;
        for i in 0..rows.max(0) {
            let t = if rows > 1 { i as f64 / (rows - 1) as f64 } else { f64::NAN };
            let r = (s.r1 - s.r0) * t + s.r0;
            let w = (s.w1 - s.w0) * t + s.w0;
            let h_in = (s.hin1 - s.hin0) * t + s.hin0;
            let h_out = (s.hout1 - s.hout0) * t + s.hout0;
            let th = t * s.ang + phase;
            let (c, sn) = (th.cos(), th.sin());
            let v = |a: f64, h: f64, b: f64| Vec3::new(a as f32, h as f32, b as f32);
            let (p1, p2) = if s.ss >= 1.0 {
                (m.xform(v(c * (r - w), h_in, -sn * (r - w))), m.xform(v(c * (r + w), h_out, -sn * (r + w))))
            } else {
                let mut w1 = w / mean;
                w1 = (w - w1) * s.ss + w1;
                (m.xform(v(c * (r + w1), h_in, -sn * (r + w1))), m.xform(v(c * (r - w1), h_out, -sn * (r - w1))))
            };
            for j in 0..cols.max(0) {
                let u = if cols > 1 { j as f64 / (cols - 1) as f64 } else { f64::NAN };
                let ue = (u * u * u * u - u) * s.pifu + u;
                let p = (p2 - p1).scale(ue) + p1;
                pos.push(p.to_arr());
                let lc = |k: usize| ((ceo[k] - cei[k]) * u + cei[k]) as f32;
                col.push([lc(0), lc(1), lc(2), lc(3)]);
                uvt.push([u as f32, t as f32]);
            }
        }
        for r in 0..(rows - 1).max(0) {
            for c2 in 0..(cols - 1).max(0) {
                let i0 = base + (r * cols + c2) as u32;
                let i2 = base + ((r + 1) * cols + c2) as u32;
                idx.extend_from_slice(&[i0, i0 + 1, i2, i2, i0 + 1, i2 + 1]);
            }
        }
    }
    crate::draw::Geometry::Mesh { pos, uv: uvt, col, idx }
}

/// FUN_1403ea6f0 laser ribbon + the index list of FUN_1403eb048 (engine.gd:501 `laser_ribbon`, units laser/1403ea6f0,
/// 1403eb048): S = start, axis = the matrix row chosen by RBDT (scale included), E = S + axis * len, half width `w`,
/// `cam` = eye, `k` = camera forward (camera+0x60..0x68, PROVEN renderstate/1403b7f30), `uv_k` = the constant at
/// 0x1428b8e90 (value UNRESOLVED; the sim passes 1.0).
pub fn laser_ribbon(s: Vec3, axis: Vec3, len: f64, w: f64, cam: Vec3, k: Vec3, uv_k: f32) -> crate::draw::Geometry {
    let e = s + axis.scale(len);
    let d = e - s;
    let c0 = s - cam;
    let t1 = cross(c0, d);
    let u0 = cross(t1, k);
    let p0 = s - u0.normalized().scale(w);
    let c1 = e - cam;
    let t2 = cross(c1, d);
    let u3 = cross(t2, k);
    let p3 = e + u3.normalized().scale(w);
    let pts = [p0, s, e, p3];
    let mut pos = Vec::with_capacity(8);
    for kk in 0..4usize {
        let prev = pts[kk.saturating_sub(1)];
        let nxt = pts[(kk + 1).min(3)];
        let side = -(cross(prev - cam, prev - nxt).normalized().scale(w));
        pos.push((pts[kk] - side).to_arr());
        pos.push((pts[kk] + side).to_arr());
    }
    let kq = uv_k;
    let uv = vec![[0.0, 0.0], [kq, 0.0], [0.0, kq * 0.5], [kq, kq * 0.5], [0.0, kq * 0.5], [kq, kq * 0.5], [0.0, kq], [kq, kq]];
    let idx = vec![0, 1, 3, 3, 2, 0, 2, 3, 5, 5, 4, 2, 4, 5, 7, 7, 6, 4];
    crate::draw::Geometry::Mesh { pos, uv, col: vec![[1.0; 4]; 8], idx }
}

/// engine.gd:4021 `_WM_V`: kx, ky, UV code for WUvT 0, UV code for WUvT 1 (unit windmill/1403ffcd0 vertex fill 1403ff420).
const WM_V: [[i32; 4]; 16] = [
    [-1, 1, 0, 0],
    [0, 1, 1, 1],
    [-1, 0, 2, 2],
    [0, 0, 3, 3],
    [0, 1, 2, 1],
    [1, 1, 0, 0],
    [0, 0, 3, 3],
    [1, 0, 1, 2],
    [-1, 0, 1, 2],
    [0, 0, 3, 3],
    [-1, -1, 0, 0],
    [0, -1, 2, 1],
    [0, 0, 3, 3],
    [1, 0, 2, 2],
    [0, -1, 1, 1],
    [1, -1, 0, 0],
];
const WM_UV: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];

/// engine.gd:4026 `windmill_build` (unit windmill/1403ffcd0 + 1403ff420 + apricot_powder vs_1 / vs_7): 4 blades x 4
/// vertices, corner (kx w, ky h) with w, h = half the size, rotated as the Powder vertex shader with euler = rotEuler,
/// centre = world position, `b` = camera rows (right, up, forward). WUvT other than 0 / 1 writes nothing.
pub fn windmill_build(size: [f32; 2], wuvt: i64, centre: Vec3, euler: Vec3, b: [Vec3; 3]) -> crate::draw::Geometry {
    if wuvt != 0 && wuvt != 1 {
        return crate::draw::Geometry::Default;
    }
    let hw = f64::from(size[0]) * 0.5;
    let hh = f64::from(size[1]) * 0.5;
    let (sx, sy, sz) = (f64::from(euler.x).sin(), f64::from(euler.y).sin(), f64::from(euler.z).sin());
    let (cx, cy, cz) = (f64::from(euler.x).cos(), f64::from(euler.y).cos(), f64::from(euler.z).cos());
    let mut pos = Vec::with_capacity(16);
    let mut uv = Vec::with_capacity(16);
    for e in WM_V.iter() {
        let x = f64::from(e[0]) * hw;
        let y = f64::from(e[1]) * hh;
        let pp = x * cz - y * sz;
        let qq = y * cz + x * sz;
        let o = b[0].scale(pp * cy + sx * qq * sy) + b[1].scale(cx * qq) + b[2].scale(sx * qq * cy - pp * sy);
        pos.push((centre + o).to_arr());
        uv.push(WM_UV[e[(2 + wuvt) as usize] as usize]);
    }
    let mut idx = Vec::with_capacity(24);
    for blade in 0..4u32 {
        let b4 = 4 * blade;
        idx.extend_from_slice(&[b4 + 3, b4 + 1, b4, b4, b4 + 2, b4 + 3]);
    }
    crate::draw::Geometry::Mesh { pos, uv, col: vec![[1.0; 4]; 16], idx }
}

/// FUN_1403e85e0 decal_draw (engine.gd:374 `decal_scale_factor`): SS < 1 -> `diag(s, 1, s) x M`,
/// s = lerp(1 / avg(|row0|, |row2|), 1, SS); 1.0 for SS >= 1.
pub fn decal_scale_factor(ss: f64, row0: f64, row2: f64) -> f64 {
    if ss >= 1.0 {
        return 1.0;
    }
    let s = 1.0 / ((row0 + row2) * 0.5);
    (1.0 - s) * ss + s
}

/// FUN_140404d30 + FUN_14037fef0 sizing (engine.gd:358 `decalring_params`): (wid_eff, box = 2 WID + 1).
pub fn decalring_params(wid: f64, ss: f64, row0: f64, row2: f64) -> (f64, f64) {
    let mut f12 = wid;
    if ss < 1.0 {
        let f11 = wid / ((row0 + row2) * 0.5);
        f12 = (wid - f11) * ss + f11;
    }
    (f12, wid + 0.5 + wid + 0.5)
}

/// FUN_14037fef0 mode selection (engine.gd:383 `decalring_mode`): 0 box (camera inside the enlarged column), 1 box +
/// stencil volume, 2 ring mesh. `cam` / `t` = camera position and matrix translation in the same space.
#[allow(clippy::too_many_arguments)]
pub fn decalring_mode(rf: f64, wid: f64, wid_eff: f64, ax: f64, ay: f64, az: f64, cam: Vec3, t: Vec3) -> i32 {
    let big = wid_eff.max(wid);
    if (rf >= 1.0 && big > 0.4) || (ax + az) * 0.5 <= 2.0 {
        let mx = ax.max(az);
        let dx = f64::from(cam.z) - f64::from(t.z);
        let dz = f64::from(cam.x) - f64::from(t.x);
        let lim = mx * 1.5;
        if dx * dx + dz * dz < lim * lim && f64::from(cam.y) - f64::from(t.y) < ay {
            return 0;
        }
        return 1;
    }
    2
}

/// mesh_particle.gd:844 `_fan_half` (strict): RF in (0, 1) -> acos(clamp(1 - 2 (RF + 1e-4))) (unit 14037fef0,
/// LightApplyRate.w = RF + 1e-4); else 0 = the full circle.
pub fn fan_half(rf: f64) -> f64 {
    if rf >= 0.999 || rf <= 0.0 {
        return 0.0;
    }
    (1.0 - 2.0 * (rf + 0.0001)).clamp(-1.0, 1.0).acos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Geometry;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5
    }

    fn dot(a: Vec3, b: Vec3) -> f32 {
        a.x * b.x + a.y * b.y + a.z * b.z
    }

    /// look_at_lh: rows right = up x forward, up' = forward x right, forward = to the target; degenerate cases -> None.
    #[test]
    fn look_at_rows() {
        let l = look_at_lh(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 2.0, 8.0), Vec3::UP).expect("look at");
        assert!(close(l.basis.column(0), Vec3::new(1.0, 0.0, 0.0)));
        assert!(close(l.basis.column(1), Vec3::new(0.0, 1.0, 0.0)));
        assert!(close(l.basis.column(2), Vec3::new(0.0, 0.0, 1.0)));
        assert_eq!(l.origin, Vec3::new(1.0, 2.0, 3.0));
        // looking along +X in a left-handed frame: right = up x forward = -Z
        let l = look_at_lh(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0), Vec3::UP).unwrap();
        assert!(close(l.basis.column(0), Vec3::new(0.0, 0.0, -1.0)));
        assert!(look_at_lh(Vec3::ZERO, Vec3::new(0.0, 0.001, 0.0), Vec3::UP).is_none(), "|d|^2 < 1e-4");
        assert!(look_at_lh(Vec3::ZERO, Vec3::new(0.0, 5.0, 0.0), Vec3::UP).is_none(), "up parallel to forward");
    }

    fn cam() -> Camera {
        Camera::look_at(Vec3::new(3.0, 8.0, -20.0), Vec3::new(0.0, 1.0, 0.0))
    }

    /// RBDT 5: the camera orientation times the own rotation; with euler 0 and size 2 the columns are the camera
    /// rows x 2, translation kept.
    #[test]
    fn billboard_case5() {
        let c = cam();
        let t = Vec3::new(1.0, 2.0, 3.0);
        let m = billboard_matrix(5, t, Vec3::new(2.0, 2.0, 2.0), Vec3::ZERO, 2, 0, Vec3::UP, &c);
        assert!(close(m.basis.column(0), c.right.scale(2.0)));
        assert!(close(m.basis.column(1), c.up.scale(2.0)));
        assert!(close(m.basis.column(2), c.forward.scale(2.0)));
        assert_eq!(m.origin, t);
    }

    /// RBDT 4: plane parallel to the image plane with world up; RBDT 8: yaw toward the eye, upright; RBDT 6: forward
    /// row toward the eye.
    #[test]
    fn billboard_cases_4_6_8() {
        let c = cam();
        let t = Vec3::new(1.0, 2.0, 3.0);
        let m4 = billboard_matrix(4, t, Vec3::ONE, Vec3::ZERO, 2, 0, Vec3::UP, &c);
        // Cb+0x30 is the horizontal heading (renderstate/1403b7f30): upright plane facing the view's heading
        assert!(close(m4.basis.column(2), c.forward_flat().normalized()));
        assert!(close(m4.basis.column(1), Vec3::UP), "upright whatever the pitch");
        assert!(dot(m4.basis.column(0), Vec3::UP).abs() < 1e-6, "right row horizontal");
        let m8 = billboard_matrix(8, t, Vec3::ONE, Vec3::ZERO, 2, 0, Vec3::UP, &c);
        assert!(close(m8.basis.column(1), Vec3::UP), "upright");
        let to_eye = Vec3::new(c.eye.x - t.x, 0.0, c.eye.z - t.z).normalized();
        assert!(close(m8.basis.column(2), to_eye));
        let m6 = billboard_matrix(6, t, Vec3::ONE, Vec3::ZERO, 2, 0, Vec3::UP, &c);
        assert!(close(m6.basis.column(2), (c.eye - t).normalized()));
        // the own euler is applied BEFORE the look-at (reverse-32 Q4): a Z turn of 90 degrees moves the X row onto Y
        let m = billboard_matrix(5, t, Vec3::ONE, Vec3::new(0.0, 0.0, std::f32::consts::FRAC_PI_2), 2, 0, Vec3::UP, &c);
        assert!(close(m.basis.column(0), c.up));
    }

    /// Waymark letter (fld_mark_*0f e2: RBDT 4 + a rotation-Y curve of +-0.4 rad): whatever the camera pitch (even looking
    /// straight down) the plane stays vertical and the matrix is the same for the same heading; the own Y rotation is a
    /// yaw about the vertical applied on top, so the up row stays exactly vertical.
    #[test]
    fn billboard_case4_waymark_yaw_only() {
        let t = Vec3::new(0.0, 5.5, 0.0);
        let side = Camera::look_at(Vec3::new(0.0, 5.5, -12.0), t);
        let high = Camera::look_at(Vec3::new(0.0, 12.0, -12.0), Vec3::ZERO);
        let down = Camera::look_at(Vec3::new(0.0, 12.0, -0.001), Vec3::ZERO);
        let yaw = Vec3::new(0.0, 0.4, 0.0);
        let a = billboard_matrix(4, t, Vec3::ONE, yaw, 2, 0, Vec3::UP, &side);
        let b = billboard_matrix(4, t, Vec3::ONE, yaw, 2, 0, Vec3::UP, &high);
        for k in 0..3 {
            assert!(close(a.basis.column(k), b.basis.column(k)), "column {k} independent of the pitch");
        }
        assert!(close(a.basis.column(1), Vec3::UP), "up row stays vertical with the yaw oscillation");
        assert!(dot(a.basis.column(2), Vec3::UP).abs() < 1e-6, "face normal horizontal");
        let angle = a.basis.column(2).x.asin();
        assert!((angle.abs() - 0.4).abs() < 1e-4, "own yaw of 0.4 rad on top of the heading: {angle}");
        // looking straight down: the heading is horizontal, the plane stays upright (seen edge-on)
        let d = billboard_matrix(4, t, Vec3::ONE, Vec3::ZERO, 2, 0, Vec3::UP, &down);
        assert!(close(d.basis.column(1), Vec3::UP));
        assert!(dot(d.basis.column(2), Vec3::UP).abs() < 1e-6);
    }

    /// RBDT 9: row 1 = the chain's own Y (normalised), row 0 perpendicular to it and to (t - eye); euler ignored.
    #[test]
    fn billboard_case9() {
        let c = cam();
        let t = Vec3::new(1.0, 2.0, 3.0);
        let y = Vec3::new(0.0, 3.0, 0.4);
        let m = billboard_matrix(9, t, Vec3::ONE, Vec3::new(1.0, 2.0, 3.0), 2, 0, y, &c);
        assert!(close(m.basis.column(1), y.normalized()));
        assert!(dot(m.basis.column(0), t - c.eye).abs() < 1e-4);
        assert!(dot(m.basis.column(0), m.basis.column(1)).abs() < 1e-6);
        assert!(dot(m.basis.column(2), m.basis.column(1)).abs() < 1e-6);
        assert_eq!(m.origin, t);
    }

    /// Quad corners per RBDT (unit quad/1403fef00 vertex fill): v0 = -r_a + r_b ... with the corner UVs (0,0) (1,0) (0,1) (1,1).
    #[test]
    fn quad_planes() {
        let Geometry::Mesh { pos, uv, idx, .. } = quad_mesh(1) else { panic!() };
        assert_eq!(pos, vec![[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5], [-0.5, 0.0, 0.5], [0.5, 0.0, 0.5]]);
        assert_eq!(uv[3], [1.0, 1.0]);
        assert_eq!(idx, vec![3, 1, 0, 0, 2, 3]);
        let Geometry::Mesh { pos, .. } = quad_mesh(0) else { panic!() };
        assert!(pos.iter().all(|p| p[0] == 0.0), "YZ plane");
    }

    /// Disc grid (engine.gd:551): 2 rows x 3 columns x 1 part, full circle, ring R 1..1, half width 0.5: the inner and
    /// outer points of row 0 at angle 0 are (0.5, 0, 0) and (1.5, 0, 0), u = 0.5 eases to the middle with PIFU 0.
    #[test]
    fn disc_grid() {
        let s = DiscS { r0: 1.0, r1: 1.0, w0: 0.5, w1: 0.5, ang: std::f64::consts::TAU, ss: 1.0, rows: 2, cols: 3, parts: 1, ..DiscS::default() };
        let Geometry::Mesh { pos, uv, col, idx } = disc_mesh(&Xform::IDENTITY, &s, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]) else { panic!() };
        assert_eq!(pos.len(), 6);
        assert_eq!(idx, vec![0, 1, 3, 3, 1, 4, 1, 2, 4, 4, 2, 5]);
        assert!(close(Vec3::from_arr(pos[0]), Vec3::new(0.5, 0.0, 0.0)));
        assert!(close(Vec3::from_arr(pos[1]), Vec3::new(1.0, 0.0, 0.0)));
        assert!(close(Vec3::from_arr(pos[2]), Vec3::new(1.5, 0.0, 0.0)));
        assert_eq!(uv[4], [0.5, 1.0]);
        assert_eq!(col[1], [0.5, 0.0, 0.5, 1.0]);
    }

    /// Windmill: WUvT outside 0 / 1 draws nothing; otherwise 16 vertices whose centre is the particle position.
    #[test]
    fn windmill_blades() {
        assert_eq!(windmill_build([1.0, 1.0], 2, Vec3::ZERO, Vec3::ZERO, [Vec3::RIGHT, Vec3::UP, Vec3::BACK]), Geometry::Default);
        let Geometry::Mesh { pos, idx, .. } = windmill_build([2.0, 4.0], 0, Vec3::new(1.0, 1.0, 1.0), Vec3::ZERO, [Vec3::RIGHT, Vec3::UP, Vec3::BACK]) else { panic!() };
        assert_eq!((pos.len(), idx.len()), (16, 24));
        // vertex 0 = corner (-w/2, +h/2) of blade 0
        assert_eq!(pos[0], [0.0, 3.0, 1.0]);
    }

    /// Laser ribbon: 8 vertices, the middle pairs straddle the start and the end of the axis.
    #[test]
    fn laser_ribbon_shape() {
        let Geometry::Mesh { pos, idx, .. } = laser_ribbon(Vec3::ZERO, Vec3::BACK, 10.0, 0.5, Vec3::new(0.0, 5.0, -20.0), Vec3::new(0.0, 0.0, 1.0), 1.0) else { panic!() };
        assert_eq!((pos.len(), idx.len()), (8, 18));
        let mid = |a: [f32; 3], b: [f32; 3]| Vec3::new((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5);
        assert!(close(mid(pos[2], pos[3]), Vec3::ZERO));
        assert!(close(mid(pos[4], pos[5]), Vec3::new(0.0, 0.0, 10.0)));
    }
}
