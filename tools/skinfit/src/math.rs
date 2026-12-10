//! Tiny f64 vector / matrix helpers (row-major 4x4, column vectors: `p' = M p`).

pub type V3 = [f64; 3];
pub type M4 = [[f64; 4]; 4];

pub const IDENT: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}
pub fn norm(a: V3) -> V3 {
    let l = len(a);
    if l < 1e-12 {
        [0.0; 3]
    } else {
        scale(a, 1.0 / l)
    }
}

pub fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [[0.0; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}
pub fn point(m: &M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}
pub fn dir(m: &M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2],
    ]
}
pub fn translation(m: &M4) -> V3 {
    [m[0][3], m[1][3], m[2][3]]
}
pub fn translate(t: V3) -> M4 {
    let mut m = IDENT;
    m[0][3] = t[0];
    m[1][3] = t[1];
    m[2][3] = t[2];
    m
}
pub fn uniform(s: f64) -> M4 {
    let mut m = IDENT;
    m[0][0] = s;
    m[1][1] = s;
    m[2][2] = s;
    m
}
/// Rotation of `deg` degrees about +Y (x' = x cos + z sin, z' = -x sin + z cos).
pub fn rot_y(deg: f64) -> M4 {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = IDENT;
    m[0][0] = c;
    m[0][2] = s;
    m[2][0] = -s;
    m[2][2] = c;
    m
}
/// Rotation about a unit axis (Rodrigues).
pub fn rot_axis(axis: V3, rad: f64) -> M4 {
    let a = norm(axis);
    let (s, c) = rad.sin_cos();
    let t = 1.0 - c;
    [
        [t * a[0] * a[0] + c, t * a[0] * a[1] - s * a[2], t * a[0] * a[2] + s * a[1], 0.0],
        [t * a[0] * a[1] + s * a[2], t * a[1] * a[1] + c, t * a[1] * a[2] - s * a[0], 0.0],
        [t * a[0] * a[2] - s * a[1], t * a[1] * a[2] + s * a[0], t * a[2] * a[2] + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
/// Smallest rotation taking direction `a` to direction `b` (both unit; identity when either is degenerate).
pub fn swing(a: V3, b: V3) -> M4 {
    let (a, b) = (norm(a), norm(b));
    if len(a) < 0.5 || len(b) < 0.5 {
        return IDENT;
    }
    let d = dot(a, b).clamp(-1.0, 1.0);
    let c = cross(a, b);
    if len(c) < 1e-9 {
        if d > 0.0 {
            return IDENT;
        }
        // opposite: half turn about any axis perpendicular to `a`
        let p = if a[0].abs() < 0.9 { cross(a, [1.0, 0.0, 0.0]) } else { cross(a, [0.0, 1.0, 0.0]) };
        return rot_axis(p, std::f64::consts::PI);
    }
    rot_axis(c, d.acos())
}
/// `M` restricted to rotation about `h` (the bone head): `T(h) R T(-h)`.
pub fn about(h: V3, r: &M4) -> M4 {
    mul(&translate(h), &mul(r, &translate(scale(h, -1.0))))
}

/// Inverse of an affine matrix (general 3x3 part, so non-uniform scales are fine).
pub fn inv_affine(m: &M4) -> M4 {
    let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0]) + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-18 {
        return IDENT;
    }
    let id = 1.0 / det;
    let mut r = IDENT;
    r[0][0] = (a[1][1] * a[2][2] - a[1][2] * a[2][1]) * id;
    r[0][1] = (a[0][2] * a[2][1] - a[0][1] * a[2][2]) * id;
    r[0][2] = (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * id;
    r[1][0] = (a[1][2] * a[2][0] - a[1][0] * a[2][2]) * id;
    r[1][1] = (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * id;
    r[1][2] = (a[0][2] * a[1][0] - a[0][0] * a[1][2]) * id;
    r[2][0] = (a[1][0] * a[2][1] - a[1][1] * a[2][0]) * id;
    r[2][1] = (a[0][1] * a[2][0] - a[0][0] * a[2][1]) * id;
    r[2][2] = (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * id;
    let t = [m[0][3], m[1][3], m[2][3]];
    let it = dir(&r, t);
    r[0][3] = -it[0];
    r[1][3] = -it[1];
    r[2][3] = -it[2];
    r
}

/// Matrix from translation, quaternion (x, y, z, w) and scale (glTF node TRS).
pub fn trs(t: V3, q: [f64; 4], s: V3) -> M4 {
    let [x, y, z, w] = q;
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let mut m = IDENT;
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = r[i][j] * s[j];
        }
        m[i][3] = t[i];
    }
    m
}

/// Split an affine matrix into translation, quaternion (x, y, z, w) and scale.
pub fn decompose(m: &M4) -> (V3, [f64; 4], V3) {
    let t = translation(m);
    let col = |j: usize| [m[0][j], m[1][j], m[2][j]];
    let s = [len(col(0)), len(col(1)), len(col(2))];
    let mut r = [[0.0; 3]; 3];
    for j in 0..3 {
        let c = col(j);
        let sj = if s[j] < 1e-12 { 1.0 } else { s[j] };
        for i in 0..3 {
            r[i][j] = c[i] / sj;
        }
    }
    let tr = r[0][0] + r[1][1] + r[2][2];
    let q = if tr > 0.0 {
        let k = (tr + 1.0).sqrt() * 2.0;
        [(r[2][1] - r[1][2]) / k, (r[0][2] - r[2][0]) / k, (r[1][0] - r[0][1]) / k, 0.25 * k]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let k = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [0.25 * k, (r[0][1] + r[1][0]) / k, (r[0][2] + r[2][0]) / k, (r[2][1] - r[1][2]) / k]
    } else if r[1][1] > r[2][2] {
        let k = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [(r[0][1] + r[1][0]) / k, 0.25 * k, (r[1][2] + r[2][1]) / k, (r[0][2] - r[2][0]) / k]
    } else {
        let k = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [(r[0][2] + r[2][0]) / k, (r[1][2] + r[2][1]) / k, 0.25 * k, (r[1][0] - r[0][1]) / k]
    };
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt().max(1e-12);
    (t, [q[0] / n, q[1] / n, q[2] / n, q[3] / n], s)
}

/// Column-major flat array (glTF accessor layout) of a row-major matrix.
pub fn to_gltf(m: &M4) -> [f32; 16] {
    let mut o = [0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = m[r][c] as f32;
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_and_decompose_round_trip() {
        let qn = (0.1f64 * 0.1 + 0.5 * 0.5 + 0.3 * 0.3 + 0.8 * 0.8).sqrt();
        let m = trs([1.0, 2.0, 3.0], [0.1 / qn, 0.5 / qn, -0.3 / qn, 0.8 / qn], [1.0, 2.0, 0.5]);
        let p = mul(&m, &inv_affine(&m));
        for i in 0..4 {
            for j in 0..4 {
                assert!((p[i][j] - IDENT[i][j]).abs() < 1e-9);
            }
        }
        let (t, q, s) = decompose(&m);
        let n = (q.iter().map(|x| x * x).sum::<f64>()).sqrt();
        let m2 = trs(t, [q[0] / n, q[1] / n, q[2] / n, q[3] / n], s);
        for i in 0..3 {
            for j in 0..4 {
                assert!((m[i][j] - m2[i][j]).abs() < 1e-6, "{i}{j}");
            }
        }
    }

    #[test]
    fn swing_maps_direction() {
        let r = swing([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let v = dir(&r, [1.0, 0.0, 0.0]);
        assert!(dist(v, [0.0, 1.0, 0.0]) < 1e-9);
        let r = swing([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]);
        assert!(dist(dir(&r, [0.0, 1.0, 0.0]), [0.0, -1.0, 0.0]) < 1e-9);
    }

    #[test]
    fn rot_y_aligns_lateral_axis() {
        let lat: V3 = [0.3, 0.0, 0.7];
        let th = lat[2].atan2(lat[0]).to_degrees();
        let v = dir(&rot_y(th), lat);
        assert!(v[2].abs() < 1e-9 && v[0] > 0.0);
    }
}
