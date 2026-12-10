//! Control renders without GPU or window: an orthographic software rasteriser (z-buffer, textured, flat-lit) with the
//! race's skeleton drawn over the mesh. Front / side / back at rest, and two test poses (the fitted mesh skinned with
//! the race's bones, exactly what the simulator will do with a clip).

use crate::fit::FitMesh;
use crate::math::*;
use crate::model::*;
use crate::refskel::RefSkel;
use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Front,
    Side,
    Back,
}

/// A test pose: (game bone, rotation axis in model space, degrees), each about the bone head, children follow.
pub type Pose<'a> = &'a [(&'a str, V3, f64)];

pub const POSE_ARMS_UP: Pose = &[("j_ude_a_l", [0.0, 0.0, 1.0], 55.0), ("j_ude_a_r", [0.0, 0.0, 1.0], -55.0), ("j_asi_a_l", [0.0, 0.0, 1.0], 20.0), ("j_asi_a_r", [0.0, 0.0, 1.0], -20.0), ("j_ude_b_l", [0.0, 1.0, 0.0], 35.0)];
pub const POSE_STEP: Pose = &[("j_asi_a_r", [1.0, 0.0, 0.0], -50.0), ("j_asi_b_r", [1.0, 0.0, 0.0], 70.0), ("j_ude_a_l", [1.0, 0.0, 0.0], -35.0), ("j_ude_b_l", [1.0, 0.0, 0.0], -50.0), ("j_sebo_b", [1.0, 0.0, 0.0], -10.0), ("j_kubi", [0.0, 1.0, 0.0], 25.0)];

/// Joint matrices of a pose: total rotation of each bone (parent total x own rotation about its head).
pub fn pose_matrices(rf: &RefSkel, pose: Pose) -> Vec<M4> {
    let mut tot: Vec<M4> = Vec::with_capacity(rf.bones.len());
    for (i, b) in rf.bones.iter().enumerate() {
        let own = pose.iter().find(|p| p.0 == b.name).map(|p| about(rf.head(i), &rot_axis(p.1, p.2.to_radians()))).unwrap_or(IDENT);
        // parents come first in glTF skins in practice; fall back to identity when not
        let par = b.parent.filter(|&p| p < i).map(|p| tot[p]).unwrap_or(IDENT);
        tot.push(mul(&par, &own));
    }
    tot
}

pub fn skinned(m: &FitMesh, joints: &[M4]) -> Vec<V3> {
    (0..m.positions.len())
        .map(|i| {
            let mut p = [0.0; 3];
            for k in 0..4 {
                let w = m.weights[i][k] as f64;
                if w > 0.0 {
                    p = add(p, scale(point(&joints[m.joints[i][k] as usize], m.positions[i]), w));
                }
            }
            p
        })
        .collect()
}

/// Silhouette comparison of two placements of the same meshes (`a` red = the source model, `b` blue = the converted skin at
/// rest, both grey where they coincide). Same framing as `render`. Returns the intersection over union of the two
/// silhouettes (1 = identical) and the heights of both.
pub fn overlay(path: &std::path::Path, view: View, meshes: &[FitMesh], a: &[Vec<V3>], b: &[Vec<V3>], rf: &RefSkel, size: (usize, usize)) -> Result<(f64, f64, f64), String> {
    let (w, h) = size;
    let top = rf.bones.iter().map(|b| translation(&b.world)[1]).fold(0.0f64, f64::max) + 0.35;
    let sc = (h as f64 * 0.94) / top;
    let cx = w as f64 / 2.0;
    let to_px = |p: V3| -> (f64, f64) {
        let (sx, sy, _) = project(view, p);
        (cx + sx * sc, h as f64 * 0.97 - sy * sc)
    };
    let fill = |pos: &[Vec<V3>]| -> Vec<bool> {
        let mut mask = vec![false; w * h];
        for (mi, m) in meshes.iter().enumerate() {
            let Some(p) = pos.get(mi) else { continue };
            for t in m.indices.chunks_exact(3) {
                if t.iter().any(|&i| i as usize >= p.len()) {
                    continue;
                }
                let v = [to_px(p[t[0] as usize]), to_px(p[t[1] as usize]), to_px(p[t[2] as usize])];
                let (x0, x1) = (v.iter().map(|q| q.0).fold(f64::MAX, f64::min).floor().max(0.0), v.iter().map(|q| q.0).fold(f64::MIN, f64::max).ceil().min(w as f64 - 1.0));
                let (y0, y1) = (v.iter().map(|q| q.1).fold(f64::MAX, f64::min).floor().max(0.0), v.iter().map(|q| q.1).fold(f64::MIN, f64::max).ceil().min(h as f64 - 1.0));
                let den = (v[1].1 - v[2].1) * (v[0].0 - v[2].0) + (v[2].0 - v[1].0) * (v[0].1 - v[2].1);
                if den.abs() < 1e-12 {
                    continue;
                }
                let mut y = y0;
                while y <= y1 {
                    let mut x = x0;
                    while x <= x1 {
                        let (px, py) = (x + 0.5, y + 0.5);
                        let l0 = ((v[1].1 - v[2].1) * (px - v[2].0) + (v[2].0 - v[1].0) * (py - v[2].1)) / den;
                        let l1 = ((v[2].1 - v[0].1) * (px - v[2].0) + (v[0].0 - v[2].0) * (py - v[2].1)) / den;
                        if l0 >= -1e-9 && l1 >= -1e-9 && 1.0 - l0 - l1 >= -1e-9 {
                            mask[y as usize * w + x as usize] = true;
                        }
                        x += 1.0;
                    }
                    y += 1.0;
                }
            }
        }
        mask
    };
    let (ma, mb) = (fill(a), fill(b));
    let mut img = RgbaImage::new(w as u32, h as u32);
    let (mut inter, mut uni) = (0usize, 0usize);
    for i in 0..w * h {
        let c = match (ma[i], mb[i]) {
            (true, true) => {
                inter += 1;
                uni += 1;
                [150, 150, 150, 255]
            }
            (true, false) => {
                uni += 1;
                [220, 60, 60, 255]
            }
            (false, true) => {
                uni += 1;
                [60, 90, 220, 255]
            }
            _ => [236, 238, 242, 255],
        };
        img.put_pixel((i % w) as u32, (i / w) as u32, Rgba(c));
    }
    img.save(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let height = |p: &[Vec<V3>]| {
        let ys = p.iter().flatten().map(|q| q[1]);
        ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min)
    };
    Ok((inter as f64 / uni.max(1) as f64, height(a), height(b)))
}

fn project(v: View, p: V3) -> (f64, f64, f64) {
    match v {
        View::Front => (p[0], p[1], p[2]),
        View::Back => (-p[0], p[1], -p[2]),
        View::Side => (-p[2], p[1], p[0]),
    }
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
    z: Vec<f64>,
}

impl Canvas {
    fn dot(&mut self, x: i64, y: i64, r: i64, c: [u8; 4]) {
        for dy in -r..=r {
            for dx in -r..=r {
                self.put(x + dx, y + dy, c);
            }
        }
    }
    fn put(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }
    fn line(&mut self, a: (f64, f64), b: (f64, f64), c: [u8; 4]) {
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) as usize).max(1);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            self.put((a.0 + (b.0 - a.0) * t).round() as i64, (a.1 + (b.1 - a.1) * t).round() as i64, c);
        }
    }
}

fn sample(img: &RgbaImage, uv: [f64; 2]) -> [f64; 4] {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let u = uv[0] - uv[0].floor();
    let v = uv[1] - uv[1].floor();
    let p = img.get_pixel(((u * w) as u32).min(img.width() - 1), ((v * h) as u32).min(img.height() - 1)).0;
    [p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0, p[3] as f64 / 255.0]
}

/// Render one view. `positions[k]` are the (possibly posed) vertices of `meshes[k]`.
#[allow(clippy::too_many_arguments)]
pub fn render(path: &std::path::Path, view: View, meshes: &[FitMesh], positions: &[Vec<V3>], model: &SrcModel, rf: &RefSkel, joints: &[M4], matched: &[usize], size: (usize, usize)) -> Result<(), String> {
    let (w, h) = size;
    let mut cv = Canvas { w, h, px: vec![[236, 238, 242, 255]; w * h], z: vec![f64::MIN; w * h] };
    // framing from the game skeleton (fixed scale so every view and pose is comparable)
    let top = rf.bones.iter().map(|b| translation(&b.world)[1]).fold(0.0f64, f64::max) + 0.35;
    let sc = (h as f64 * 0.94) / top;
    let cx = w as f64 / 2.0;
    let to_px = |p: V3| -> (f64, f64, f64) {
        let (sx, sy, d) = project(view, p);
        (cx + sx * sc, h as f64 * 0.97 - sy * sc, d)
    };
    let toward_viewer = match view {
        View::Front => [0.0, 0.0, 1.0],
        View::Back => [0.0, 0.0, -1.0],
        View::Side => [1.0, 0.0, 0.0],
    };
    let light = norm(add(scale(toward_viewer, 0.8), [0.25, 0.6, 0.0]));
    for (mi, m) in meshes.iter().enumerate() {
        let mat = model.materials.get(m.material);
        let tex = mat.and_then(|x| x.base_image).map(|i| &model.images[i]);
        let base = mat.map(|x| x.base_color).unwrap_or([0.7, 0.7, 0.7, 1.0]);
        let (alpha_mode, cutoff) = mat.map(|x| (x.alpha, x.cutoff)).unwrap_or((AlphaMode::Opaque, 0.5));
        let pos = &positions[mi];
        // normals follow the pose only roughly: use the rest normals (flat shading by face normal below instead)
        for t in m.indices.chunks_exact(3) {
            let ids = [t[0] as usize, t[1] as usize, t[2] as usize];
            if ids.iter().any(|&i| i >= pos.len()) {
                continue;
            }
            let pv = [pos[ids[0]], pos[ids[1]], pos[ids[2]]];
            let fnorm = norm(cross(sub(pv[1], pv[0]), sub(pv[2], pv[0])));
            let q = [to_px(pv[0]), to_px(pv[1]), to_px(pv[2])];
            let (minx, maxx) = (q.iter().map(|a| a.0).fold(f64::MAX, f64::min).floor().max(0.0), q.iter().map(|a| a.0).fold(f64::MIN, f64::max).ceil().min(w as f64 - 1.0));
            let (miny, maxy) = (q.iter().map(|a| a.1).fold(f64::MAX, f64::min).floor().max(0.0), q.iter().map(|a| a.1).fold(f64::MIN, f64::max).ceil().min(h as f64 - 1.0));
            let den = (q[1].1 - q[2].1) * (q[0].0 - q[2].0) + (q[2].0 - q[1].0) * (q[0].1 - q[2].1);
            if den.abs() < 1e-9 {
                continue;
            }
            let facing = dot(fnorm, toward_viewer);
            let shade = 0.45 + 0.55 * dot(if facing >= 0.0 { fnorm } else { scale(fnorm, -1.0) }, light).max(0.0);
            let mut y = miny as i64;
            while y as f64 <= maxy {
                let mut x = minx as i64;
                while x as f64 <= maxx {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let l0 = ((q[1].1 - q[2].1) * (px - q[2].0) + (q[2].0 - q[1].0) * (py - q[2].1)) / den;
                    let l1 = ((q[2].1 - q[0].1) * (px - q[2].0) + (q[0].0 - q[2].0) * (py - q[2].1)) / den;
                    let l2 = 1.0 - l0 - l1;
                    if l0 >= -1e-6 && l1 >= -1e-6 && l2 >= -1e-6 {
                        let d = l0 * q[0].2 + l1 * q[1].2 + l2 * q[2].2;
                        let zi = y as usize * w + x as usize;
                        if d > cv.z[zi] {
                            let mut col = [base[0], base[1], base[2]];
                            let mut a = base[3];
                            if let Some(img) = tex {
                                let uv = [l0 * m.uvs[ids[0]][0] + l1 * m.uvs[ids[1]][0] + l2 * m.uvs[ids[2]][0], l0 * m.uvs[ids[0]][1] + l1 * m.uvs[ids[1]][1] + l2 * m.uvs[ids[2]][1]];
                                let s = sample(img, uv);
                                col = [col[0] * s[0], col[1] * s[1], col[2] * s[2]];
                                a *= s[3];
                            }
                            let keep = match alpha_mode {
                                AlphaMode::Opaque => true,
                                AlphaMode::Mask => a >= cutoff,
                                AlphaMode::Blend => a > 0.1,
                            };
                            if keep {
                                cv.z[zi] = d;
                                cv.px[zi] = [(col[0] * shade * 255.0).min(255.0) as u8, (col[1] * shade * 255.0).min(255.0) as u8, (col[2] * shade * 255.0).min(255.0) as u8, 255];
                            }
                        }
                    }
                    x += 1;
                }
                y += 1;
            }
        }
    }
    // skeleton over the mesh: matched bones green, other body bones blue, face / twist helpers skipped
    let posed: Vec<V3> = (0..rf.bones.len()).map(|i| point(&joints[i], rf.head(i))).collect();
    for (i, b) in rf.bones.iter().enumerate() {
        if b.name.starts_with("j_f_") || (b.name.starts_with("n_") && b.name != "n_hara") || b.name.starts_with("j_ex_") {
            continue;
        }
        let m = matched.contains(&i);
        let col = if m { [0, 170, 60, 255] } else { [40, 90, 220, 255] };
        let a = to_px(posed[i]);
        if let Some(p) = b.parent {
            if !rf.bones[p].name.starts_with("n_") || rf.bones[p].name == "n_hara" {
                let pp = to_px(posed[p]);
                cv.line((pp.0, pp.1), (a.0, a.1), col);
            }
        }
        cv.dot(a.0.round() as i64, a.1.round() as i64, if m { 2 } else { 1 }, col);
    }
    let mut img = RgbaImage::new(w as u32, h as u32);
    for (i, p) in cv.px.iter().enumerate() {
        img.put_pixel((i % w) as u32, (i / w) as u32, Rgba(*p));
    }
    img.save(path).map_err(|e| format!("{}: {e}", path.display()))
}
