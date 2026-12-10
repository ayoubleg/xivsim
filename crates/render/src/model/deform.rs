//! Body deformation of a dressed human (docs/tech/render-models.md "Humains"): a model made for body `from` (the body or
//! garment file the game holds, usually `c0101`) worn by body `to` is moved by `human.pbd` (`xivsim_xivformats::pbd`), per
//! bone, and each vertex takes the blend of the moves of the bones it is weighted to, which is the same blend the skinning
//! does (rule read in XIViewer's `deform.rs`, MIT; written again here, not copied).

use std::collections::BTreeMap;

use xivsim_xivformats::pbd::Affine;

fn apply(m: &Affine, p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

/// The linear part only (directions).
fn dir(m: &Affine, v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Inverse transpose of the linear part (surface normals); `None` when it is singular.
fn normal_matrix(m: &Affine) -> Option<[[f32; 3]; 3]> {
    let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    let c = |i: usize, j: usize| {
        let (r0, r1, c0, c1) = ((i + 1) % 3, (i + 2) % 3, (j + 1) % 3, (j + 2) % 3);
        a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0]
    };
    let det = a[0][0] * c(0, 0) + a[0][1] * c(0, 1) + a[0][2] * c(0, 2);
    if det.abs() < 1e-8 {
        return None;
    }
    // inverse transpose = cofactor matrix / det
    let mut o = [[0.0; 3]; 3];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = c(i, j) / det;
        }
    }
    Some(o)
}

fn norm(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        fallback
    }
}

/// Moves a mesh by `moved` (bone name -> transform). `bones` are the model's bone names (joint indices of the mesh);
/// `tangents` hold the unpacked frame (xyz in -1..1, w the sign). Returns how many vertices moved.
pub fn deform_mesh(
    moved: &BTreeMap<String, Affine>,
    bones: &[String],
    positions: &mut [[f32; 3]],
    normals: &mut [[f32; 3]],
    tangents: &mut [[f32; 4]],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
) -> usize {
    let per_bone: Vec<Option<(Affine, Option<[[f32; 3]; 3]>)>> =
        bones.iter().map(|b| moved.get(b).map(|m| (*m, normal_matrix(m)))).collect();
    if per_bone.iter().all(Option::is_none) {
        return 0;
    }
    let mut n = 0;
    for i in 0..positions.len().min(joints.len()).min(weights.len()) {
        let (p, nrm) = (positions[i], normals[i]);
        let tan = tangents.get(i).map(|t| [t[0], t[1], t[2]]);
        let (mut sp, mut sn, mut st, mut total) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3], 0.0f32);
        for k in 0..4 {
            let w = weights[i][k];
            if w <= 0.0 {
                continue;
            }
            total += w;
            let (mp, mn, mt) = match per_bone.get(joints[i][k] as usize).and_then(|x| x.as_ref()) {
                Some((m, nm)) => (
                    apply(m, p),
                    match nm {
                        Some(nm) => [
                            nm[0][0] * nrm[0] + nm[0][1] * nrm[1] + nm[0][2] * nrm[2],
                            nm[1][0] * nrm[0] + nm[1][1] * nrm[1] + nm[1][2] * nrm[2],
                            nm[2][0] * nrm[0] + nm[2][1] * nrm[1] + nm[2][2] * nrm[2],
                        ],
                        None => nrm,
                    },
                    tan.map(|t| dir(m, t)).unwrap_or([0.0; 3]),
                ),
                None => (p, nrm, tan.unwrap_or([0.0; 3])),
            };
            for a in 0..3 {
                sp[a] += w * mp[a];
                sn[a] += w * mn[a];
                st[a] += w * mt[a];
            }
        }
        if total <= 0.0 {
            continue;
        }
        positions[i] = [sp[0] / total, sp[1] / total, sp[2] / total];
        normals[i] = norm(sn, nrm);
        if let (Some(t), Some(old)) = (tangents.get_mut(i), tan) {
            let v = norm(st, old);
            *t = [v[0], v[1], v[2], t[3]];
        }
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::pbd::IDENTITY;

    #[test]
    fn blends_the_moves_of_the_weighted_bones() {
        let mut m = IDENTITY;
        m[0][0] = 3.0; // x scaled by 3 on bone "a"; bone "b" does not move
        let moved = BTreeMap::from([("a".to_string(), m)]);
        let bones = vec!["a".to_string(), "b".to_string()];
        let mut p = vec![[1.0, 0.0, 0.0]];
        let mut n = vec![[1.0, 0.0, 0.0]];
        let mut t = vec![[0.0, 1.0, 0.0, 1.0]];
        let moved_n = deform_mesh(&moved, &bones, &mut p, &mut n, &mut t, &[[0, 1, 0, 0]], &[[0.5, 0.5, 0.0, 0.0]]);
        assert_eq!(moved_n, 1);
        assert!((p[0][0] - 2.0).abs() < 1e-6); // half 3, half 1
        assert!((n[0][0] - 1.0).abs() < 1e-5); // normal stays a unit vector along x
        assert_eq!(t[0][3], 1.0);
    }

    #[test]
    fn a_mesh_with_no_moved_bone_is_left_alone() {
        let moved = BTreeMap::from([("zzz".to_string(), IDENTITY)]);
        let mut p = vec![[1.0, 2.0, 3.0]];
        let mut n = vec![[0.0, 1.0, 0.0]];
        let mut t: Vec<[f32; 4]> = Vec::new();
        assert_eq!(deform_mesh(&moved, &["a".to_string()], &mut p, &mut n, &mut t, &[[0; 4]], &[[1.0, 0.0, 0.0, 0.0]]), 0);
        assert_eq!(p[0], [1.0, 2.0, 3.0]);
    }
}
