//! Weapon mode: a rigid object (no humanoid skeleton) becomes one weapon of a skin. All its triangles are weighted to a single
//! joint, `n_root_1` (the root joint name of the game's own weapon skins), hung under the race's sheath bone `j_buki_sebo_r`;
//! the mesh is named `w<set 4 digits>b0001_<n>`, which is how the simulator recognises a weapon skin (`meddle.rs`). The
//! simulator then draws the weapon on the hand bone the game's attach table gives for the type of that set (state 0, drawn),
//! like a weapon of the game.
//!
//! The model is brought into the weapon-local frame of the game's weapons (measured on the machinist's gun of the default
//! party: the length runs along +Y, the flat side faces +Z, the origin sits near the grip): the longest side of the bounding
//! box goes to +Y, the second to +X, the shortest to +Z, centred; then `--weapon-rot` (degrees, X then Y then Z), the length
//! (`--weapon-length`, weapon-local units), the grip position along the length and `--weapon-offset` are applied. Everything
//! is written in `report.json` under `weapon`, so that an iterating AI can correct it.

use crate::fit::FitMesh;
use crate::math::V3;
use crate::model::SrcModel;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct WeaponOpts {
    pub path: PathBuf,
    /// weapon model set id (default: the class's)
    pub set: Option<u32>,
    /// longest side in weapon-local units (default: the class's)
    pub length: Option<f64>,
    /// extra multiplier on the length
    pub scale: f64,
    pub rot_deg: [f64; 3],
    pub offset: V3,
    /// 0 = origin at the bottom end of the weapon, 1 = at the top end (default: the class's)
    pub grip: Option<f64>,
}

impl WeaponOpts {
    pub fn new(path: PathBuf) -> WeaponOpts {
        WeaponOpts { path, set: None, length: None, scale: 1.0, rot_deg: [0.0; 3], offset: [0.0; 3], grip: None }
    }
}

pub struct WeaponPart {
    pub meshes: Vec<FitMesh>,
    pub set: u32,
    pub report: Value,
}

type M3 = [[f64; 3]; 3];

fn rot3(deg: [f64; 3]) -> M3 {
    let (sx, cx) = deg[0].to_radians().sin_cos();
    let (sy, cy) = deg[1].to_radians().sin_cos();
    let (sz, cz) = deg[2].to_radians().sin_cos();
    let rx: M3 = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    let ry: M3 = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let rz: M3 = [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]];
    mul3(&rz, &mul3(&ry, &rx))
}

fn mul3(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn apply(m: &M3, v: V3) -> V3 {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// Permutation matrix sending the longest source axis to +Y, the middle one to +X and the shortest to +Z (a proper rotation:
/// one axis is negated when the permutation would mirror the model).
fn axis_matrix(ext: V3) -> (M3, [usize; 3]) {
    let mut order = [0usize, 1, 2];
    order.sort_by(|&a, &b| ext[b].partial_cmp(&ext[a]).unwrap_or(std::cmp::Ordering::Equal));
    let (long, mid, short) = (order[0], order[1], order[2]);
    let mut m: M3 = [[0.0; 3]; 3];
    m[0][mid] = 1.0;
    m[1][long] = 1.0;
    m[2][short] = 1.0;
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det < 0.0 {
        for c in &mut m[2] {
            *c = -*c;
        }
    }
    (m, [mid, long, short])
}

/// Brings `weapon` into the weapon-local frame and appends its materials / images to `target`; the returned meshes point at the
/// merged material list.
pub fn prepare(target: &mut SrcModel, weapon: SrcModel, o: &WeaponOpts, set: u32, default_len: f64, default_grip: f64) -> Result<WeaponPart, String> {
    let (lo, hi) = weapon.bounds().ok_or("the weapon model has no triangles")?;
    let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let (axes, src_axes) = axis_matrix(ext);
    let user = rot3(o.rot_deg);
    let long = ext[src_axes[1]].max(1e-9);
    let length = o.length.unwrap_or(default_len);
    let s = length * o.scale / long;
    let grip = o.grip.unwrap_or(default_grip).clamp(0.0, 1.0);
    // y of the grip in the centred frame: the origin sits at `grip` of the length from the bottom end
    let shift = [0.0, (0.5 - grip) * length * o.scale, 0.0];
    let place = |p: V3| -> V3 {
        let q = apply(&user, apply(&axes, [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]]));
        [q[0] * s + shift[0] + o.offset[0], q[1] * s + shift[1] + o.offset[1], q[2] * s + shift[2] + o.offset[2]]
    };
    let mat_base = target.materials.len();
    let img_base = target.images.len();
    target.images.extend(weapon.images.iter().cloned());
    for m in &weapon.materials {
        let mut m = m.clone();
        m.base_image = m.base_image.map(|i| i + img_base);
        m.normal_image = m.normal_image.map(|i| i + img_base);
        target.materials.push(m);
    }
    target.warnings.extend(weapon.warnings.iter().map(|w| format!("weapon: {w}")));
    let mut meshes = Vec::new();
    for (n, m) in weapon.meshes.iter().enumerate() {
        let nrm = |v: V3| -> V3 {
            let q = apply(&user, apply(&axes, v));
            let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt().max(1e-12);
            [q[0] / l, q[1] / l, q[2] / l]
        };
        meshes.push(FitMesh {
            name: format!("w{set:04}b0001_{n}"),
            positions: m.positions.iter().map(|&p| place(p)).collect(),
            normals: m.normals.iter().map(|&v| nrm(v)).collect(),
            uvs: m.uvs.clone(),
            joints: vec![[0; 4]; m.positions.len()],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; m.positions.len()],
            indices: m.indices.clone(),
            material: m.material + mat_base,
        });
    }
    let report = json!({
        "set": set,
        "source": o.path.file_name().map(|n| n.to_string_lossy().into_owned()),
        "source_extent": ext,
        "axis_map": {"x_from_source_axis": src_axes[0], "y_from_source_axis": src_axes[1], "z_from_source_axis": src_axes[2]},
        "length": length,
        "scale": o.scale,
        "rot_deg": o.rot_deg,
        "offset": o.offset,
        "grip": grip,
        "triangles": meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>(),
        "joint": "n_root_1",
    });
    Ok(WeaponPart { meshes, set, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AlphaMode, SrcMat, SrcMesh};

    fn bar() -> SrcModel {
        // a 1 x 6 x 2 box along source Y, off-centre
        let mut m = SrcMesh { name: "bar".into(), ..Default::default() };
        for &(x, y, z) in &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 6.0, 0.0), (0.0, 6.0, 2.0)] {
            m.positions.push([x + 10.0, y, z]);
            m.normals.push([0.0, 0.0, 1.0]);
            m.uvs.push([0.0, 0.0]);
            m.joints.push([0; 4]);
            m.weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        m.indices = vec![0, 1, 2, 0, 2, 3];
        SrcModel {
            meshes: vec![m],
            materials: vec![SrcMat { name: "m".into(), base_color: [1.0; 4], base_image: None, normal_image: None, alpha: AlphaMode::Opaque, cutoff: 0.5, double_sided: false }],
            ..Default::default()
        }
    }

    #[test]
    fn longest_side_goes_to_y_with_the_requested_length_and_grip() {
        let mut t = SrcModel::default();
        let w = prepare(&mut t, bar(), &WeaponOpts::new("a.pmx".into()), 2001, 1.25, 0.2).unwrap();
        let ys: Vec<f64> = w.meshes[0].positions.iter().map(|p| p[1]).collect();
        let (lo, hi) = (ys.iter().cloned().fold(f64::MAX, f64::min), ys.iter().cloned().fold(f64::MIN, f64::max));
        assert!((hi - lo - 1.25).abs() < 1e-9);
        assert!((lo + 0.2 * 1.25).abs() < 1e-9, "origin 20 % from the bottom end: {lo}");
        assert_eq!(w.meshes[0].name, "w2001b0001_0");
        assert_eq!(t.materials.len(), 1);
        assert_eq!(w.meshes[0].material, 0);
    }

    #[test]
    fn user_rotation_and_offset_apply_after_the_auto_alignment() {
        let mut t = SrcModel::default();
        let mut o = WeaponOpts::new("a.pmx".into());
        o.rot_deg = [0.0, 0.0, 180.0];
        o.offset = [0.0, 0.5, 0.0];
        o.grip = Some(0.5);
        let a = prepare(&mut t, bar(), &WeaponOpts { grip: Some(0.5), ..WeaponOpts::new("a.pmx".into()) }, 601, 1.0, 0.5).unwrap();
        let b = prepare(&mut t, bar(), &o, 601, 1.0, 0.5).unwrap();
        // a half turn about Z mirrors x and y of the centred shape; the offset then moves y by 0.5
        for (p, q) in a.meshes[0].positions.iter().zip(&b.meshes[0].positions) {
            assert!((p[0] + q[0]).abs() < 1e-9 && (p[1] + q[1] - 0.5).abs() < 1e-9 && (p[2] - q[2]).abs() < 1e-9);
        }
        assert_eq!(t.materials.len(), 2);
        assert_eq!(b.meshes[0].material, 1);
    }

    #[test]
    fn axis_matrix_is_a_proper_rotation() {
        for ext in [[1.0, 2.0, 3.0], [3.0, 1.0, 2.0], [2.0, 3.0, 1.0], [1.0, 3.0, 2.0]] {
            let (m, _) = axis_matrix(ext);
            let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
            assert!((det - 1.0).abs() < 1e-12);
        }
    }
}
