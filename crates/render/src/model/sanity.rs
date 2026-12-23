//! Checks of a CPU model built from files that may come from another player (a shared appearance: docs/tech/skin-share.md sections 17
//! and 18). The readers of `xivformats` and the load check of `skinshare` bound the FILE; this bounds what the builders made of it:
//! a file that is valid for its format can still carry values that make the meshes inconsistent (an attribute with another count than
//! the positions, an index past the last vertex, a joint index past the skin, NaN or absurd positions, a texture of 0 x 0 or a
//! billion texels) and those must never reach a GPU buffer or an indexing `[]` of the draw code. Nothing here needs a GPU.
//!
//! The model is repaired when that is cheap and honest (a missing attribute is the default one, a triangle that points past the vertices
//! is dropped) and the mesh is dropped when it cannot be trusted (absurd coordinates, too many vertices); every change is a note of the
//! model, never silent. A model that ends up with no mesh at all is an error, so the caller keeps the role's character.

use super::cpu::{CpuMesh, CpuModel};

/// Vertices of one mesh (the load check of a converted skin allows 250 000 in all; 8 Mio of `.mdl` cannot hold more than ~300 000).
pub const MAX_MESH_VERTICES: usize = 400_000;
/// Vertices of the whole model.
pub const MAX_MODEL_VERTICES: usize = 1_000_000;
/// Meshes of one model (a dressed human has a few dozen; a converted skin up to ~100).
pub const MAX_MESHES: usize = 1024;
/// Joints of one model (a race's skeleton has ~210; a skin and its weapons a few hundred).
pub const MAX_JOINTS: usize = 2048;
/// Absolute value of a position component, in the model's own units (a character is about 2 long).
pub const MAX_COORD: f32 = 10_000.0;
/// Side of a texture, in texels (`skinshare` bounds the PNGs of a skin at 8192 a side, the game's own textures at 4096).
pub const MAX_TEXTURE_SIDE: u32 = 8192;
/// Texels of one texture.
pub const MAX_TEXTURE_TEXELS: u64 = 4096 * 4096;
/// Materials of one model.
pub const MAX_MATERIALS: usize = 1024;

/// Checks and repairs `m` in place. `Err` = nothing in it can be drawn. `Ok` carries the notes of what was repaired or dropped.
pub fn sanitize(m: &mut CpuModel) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if m.joints.len() > MAX_JOINTS {
        return Err(format!("{} joints (at most {MAX_JOINTS})", m.joints.len()));
    }
    if m.materials.len() > MAX_MATERIALS {
        return Err(format!("{} materials (at most {MAX_MATERIALS})", m.materials.len()));
    }
    if m.meshes.len() > MAX_MESHES {
        notes.push(format!("{} meshes: only the first {MAX_MESHES} are kept", m.meshes.len()));
        m.meshes.truncate(MAX_MESHES);
    }
    // textures: a degenerate or huge one is dropped from the table (kept in place so that indices stay valid) and its users lose it
    let mut bad_tex = Vec::new();
    for (i, t) in m.textures.iter_mut().enumerate() {
        let texels = t.width as u64 * t.height as u64;
        let level0 = t.mips.first().map_or(0, |l| l.len() as u64);
        if t.width == 0 || t.height == 0 || t.width > MAX_TEXTURE_SIDE || t.height > MAX_TEXTURE_SIDE || texels > MAX_TEXTURE_TEXELS || level0 != texels * 4 {
            notes.push(format!("texture {}: {} x {} with {} bytes of texels is not usable: dropped", t.path, t.width, t.height, level0));
            t.mips.clear();
            t.width = 1;
            t.height = 1;
            t.mips.push(vec![255; 4]);
            bad_tex.push(i);
        }
    }
    let _ = bad_tex; // the replacement texel is white, opaque: a material that used the texture draws plain
    let mut total = 0usize;
    let mut kept = Vec::with_capacity(m.meshes.len());
    for mut mesh in std::mem::take(&mut m.meshes) {
        match check_mesh(&mut mesh, m.joints.len(), m.materials.len(), &mut notes) {
            Ok(()) => {
                total += mesh.positions.len();
                if total > MAX_MODEL_VERTICES {
                    notes.push(format!("{}: the model has more than {MAX_MODEL_VERTICES} vertices: this mesh and the next are dropped", mesh.name));
                    break;
                }
                kept.push(mesh);
            }
            Err(why) => notes.push(format!("{}: dropped ({why})", mesh.name)),
        }
    }
    m.meshes = kept;
    if m.meshes.is_empty() {
        return Err("no mesh of this model can be drawn".to_string());
    }
    Ok(notes)
}

/// Repairs one mesh; `Err` = it cannot be trusted.
fn check_mesh(mesh: &mut CpuMesh, joints: usize, materials: usize, notes: &mut Vec<String>) -> Result<(), String> {
    let n = mesh.positions.len();
    if n == 0 {
        return Err("no vertices".into());
    }
    if n > MAX_MESH_VERTICES {
        return Err(format!("{n} vertices (at most {MAX_MESH_VERTICES})"));
    }
    if mesh.positions.iter().any(|p| p.iter().any(|c| !c.is_finite() || c.abs() > MAX_COORD)) {
        return Err(format!("positions that are not finite or beyond {MAX_COORD}"));
    }
    // the attributes are per vertex: the same count as the positions, else the defaults of a missing attribute
    fn fit<T: Clone>(v: &mut Vec<T>, n: usize, default: T, what: &str, name: &str, notes: &mut Vec<String>) {
        if v.len() != n {
            notes.push(format!("{name}: {what} has {} entries for {n} vertices: replaced by the default", v.len()));
            *v = vec![default; n];
        }
    }
    let name = mesh.name.clone();
    fit(&mut mesh.normals, n, [0.0, 1.0, 0.0], "normals", &name, notes);
    fit(&mut mesh.uv0, n, [0.0; 2], "uv0", &name, notes);
    fit(&mut mesh.uv1, n, [0.0; 2], "uv1", &name, notes);
    fit(&mut mesh.tangents, n, [0.0; 4], "tangents", &name, notes);
    fit(&mut mesh.colors, n, [1.0; 4], "colours", &name, notes);
    // non-finite values of the other attributes are zeroed (they only shade, they cannot index)
    for v in mesh.normals.iter_mut() {
        if v.iter().any(|c| !c.is_finite()) {
            *v = [0.0, 1.0, 0.0];
        }
    }
    for v in mesh.uv0.iter_mut().chain(mesh.uv1.iter_mut()) {
        if v.iter().any(|c| !c.is_finite()) {
            *v = [0.0; 2];
        }
    }
    for v in mesh.tangents.iter_mut().chain(mesh.colors.iter_mut()) {
        if v.iter().any(|c| !c.is_finite()) {
            *v = [0.0; 4];
        }
    }
    // skinning: the joint indices point into the mesh's own list, which points into the model's joints; both must hold, else the mesh
    // is drawn unskinned at its bind pose (what `meddle` already does for a mismatch it detects)
    let skinned = !mesh.skin.is_empty();
    let sound = skinned
        && mesh.joints.len() == n
        && mesh.weights.len() == n
        && mesh.joints.iter().all(|j| j.iter().all(|&x| (x as usize) < mesh.skin.len()))
        && mesh.skin.iter().all(|(j, _)| *j < joints)
        && mesh.weights.iter().all(|w| w.iter().all(|x| x.is_finite()));
    if !sound {
        if skinned {
            notes.push(format!("{name}: joints / weights unusable: drawn unskinned at bind"));
        }
        mesh.skin.clear();
        mesh.joints.clear();
        mesh.weights.clear();
    }
    // triangles: whole triangles only, every index inside the vertices
    let before = mesh.indices.len();
    let tris = mesh.indices.len() / 3;
    let mut kept = Vec::with_capacity(tris * 3);
    for t in mesh.indices.chunks_exact(3) {
        if t.iter().all(|&i| (i as usize) < n) {
            kept.extend_from_slice(t);
        }
    }
    if kept.len() != before {
        notes.push(format!("{name}: {} of {before} indices dropped (not whole triangles, or past the {n} vertices)", before - kept.len()));
    }
    mesh.indices = kept;
    if mesh.indices.is_empty() {
        return Err("no triangle".into());
    }
    // the material: an index past the table is the model's flat material, as `meddle` does for a primitive without one
    if mesh.material >= materials {
        return Err(format!("material {} of {materials}", mesh.material));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::cpu::{CpuJoint, CpuMaterial, CpuTexture};
    use crate::model::material::{AlphaKind, ShaderKind, XivMaterialUniform};
    use bevy::math::Mat4;

    fn mesh(n: usize) -> CpuMesh {
        CpuMesh {
            name: "m".into(),
            positions: (0..n).map(|i| [i as f32 * 0.01, 0.0, 0.0]).collect(),
            normals: vec![[0.0, 1.0, 0.0]; n],
            uv0: vec![[0.0; 2]; n],
            uv1: vec![[0.0; 2]; n],
            tangents: vec![[0.0; 4]; n],
            colors: vec![[1.0; 4]; n],
            indices: (0..n as u32).collect(),
            ..Default::default()
        }
    }

    fn model(meshes: Vec<CpuMesh>) -> CpuModel {
        let mut m = CpuModel::default();
        m.meshes = meshes;
        m.materials.push(CpuMaterial {
            name: "flat".into(),
            kind: ShaderKind::Flat,
            params: XivMaterialUniform::default(),
            textures: [None; 7],
            cull_back: false,
            alpha: AlphaKind::Opaque,
            hidden: false,
        });
        m
    }

    #[test]
    fn a_sound_model_is_left_alone() {
        let mut m = model(vec![mesh(9)]);
        let notes = sanitize(&mut m).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(m.meshes[0].indices.len(), 9);
    }

    #[test]
    fn indices_past_the_vertices_and_partial_triangles_are_dropped() {
        let mut a = mesh(6);
        a.indices = vec![0, 1, 2, 3, 4, 99, 4, 5, 0, 1]; // one bad triangle, one stray index
        let mut m = model(vec![a]);
        let notes = sanitize(&mut m).unwrap();
        assert_eq!(m.meshes[0].indices, vec![0, 1, 2, 4, 5, 0]);
        assert!(notes.iter().any(|n| n.contains("indices dropped")));
        let mut only_bad = mesh(3);
        only_bad.indices = vec![0, 1, u32::MAX];
        assert!(sanitize(&mut model(vec![only_bad])).is_err(), "nothing left to draw");
    }

    #[test]
    fn attributes_with_another_count_than_the_positions_become_defaults() {
        let mut a = mesh(6);
        a.normals.truncate(2);
        a.uv0 = vec![[0.5; 2]; 100];
        a.colors.clear();
        let mut m = model(vec![a]);
        let notes = sanitize(&mut m).unwrap();
        let a = &m.meshes[0];
        assert!([a.normals.len(), a.uv0.len(), a.uv1.len(), a.tangents.len(), a.colors.len()].iter().all(|&l| l == 6));
        assert_eq!(notes.len(), 3);
    }

    #[test]
    fn non_finite_or_absurd_positions_drop_the_mesh_not_the_model() {
        let mut nan = mesh(4);
        nan.positions[1][2] = f32::NAN;
        let mut far = mesh(4);
        far.positions[0][0] = 1e30;
        let mut m = model(vec![nan, far, mesh(6)]);
        let notes = sanitize(&mut m).unwrap();
        assert_eq!(m.meshes.len(), 1);
        assert_eq!(notes.iter().filter(|n| n.contains("dropped")).count(), 2);
        assert!(sanitize(&mut model(vec![{
            let mut x = mesh(3);
            x.positions[0][0] = f32::INFINITY;
            x
        }]))
        .is_err());
    }

    #[test]
    fn skinning_that_does_not_hold_is_dropped_to_the_bind_pose() {
        let mut a = mesh(3);
        a.skin = vec![(0, Mat4::IDENTITY)];
        a.joints = vec![[0, 0, 0, 0], [0, 0, 0, 0], [5, 0, 0, 0]]; // a joint past the list
        a.weights = vec![[1.0, 0.0, 0.0, 0.0]; 3];
        let mut b = mesh(3);
        b.skin = vec![(9, Mat4::IDENTITY)]; // a joint past the model's joints
        b.joints = vec![[0; 4]; 3];
        b.weights = vec![[1.0, 0.0, 0.0, 0.0]; 3];
        let mut ok = mesh(3);
        ok.skin = vec![(0, Mat4::IDENTITY)];
        ok.joints = vec![[0; 4]; 3];
        ok.weights = vec![[1.0, 0.0, 0.0, 0.0]; 3];
        let mut m = model(vec![a, b, ok]);
        m.joints.push(CpuJoint { name: "root".into(), rest: Mat4::IDENTITY, ancestors: Vec::new(), weapon: None });
        let notes = sanitize(&mut m).unwrap();
        assert!(m.meshes[0].skin.is_empty() && m.meshes[0].joints.is_empty());
        assert!(m.meshes[1].skin.is_empty());
        assert_eq!(m.meshes[2].skin.len(), 1, "a sound skin stays");
        assert_eq!(notes.iter().filter(|n| n.contains("unskinned")).count(), 2);
    }

    #[test]
    fn empty_arrays_and_counts_over_the_bounds_are_refused_cleanly() {
        assert!(sanitize(&mut CpuModel::default()).is_err(), "no mesh");
        assert!(sanitize(&mut model(vec![CpuMesh::default()])).is_err(), "an empty mesh");
        let mut big = mesh(3);
        big.positions = vec![[0.0; 3]; MAX_MESH_VERTICES + 1];
        assert!(sanitize(&mut model(vec![big])).is_err());
        // too many meshes: the first ones are kept
        let mut m = model((0..MAX_MESHES + 5).map(|_| mesh(3)).collect());
        let notes = sanitize(&mut m).unwrap();
        assert_eq!(m.meshes.len(), MAX_MESHES);
        assert!(notes[0].contains("only the first"));
        // too many vertices in all
        let mut m = model((0..4).map(|_| mesh(MAX_MESH_VERTICES)).collect());
        sanitize(&mut m).unwrap();
        assert_eq!(m.meshes.len(), 2);
        let mut j = model(vec![mesh(3)]);
        j.joints = (0..MAX_JOINTS + 1).map(|_| CpuJoint { name: String::new(), rest: Mat4::IDENTITY, ancestors: Vec::new(), weapon: None }).collect();
        assert!(sanitize(&mut j).is_err());
    }

    #[test]
    fn a_mesh_whose_material_is_past_the_table_is_dropped() {
        let mut a = mesh(3);
        a.material = 7;
        assert!(sanitize(&mut model(vec![a])).is_err());
    }

    #[test]
    fn degenerate_or_huge_textures_become_one_white_texel() {
        let mut m = model(vec![mesh(3)]);
        let tex = |w: u32, h: u32, bytes: usize| CpuTexture { path: "t".into(), width: w, height: h, mips: vec![vec![0; bytes]].into(), nearest: false };
        m.textures = vec![tex(0, 0, 0), tex(2, 2, 16), tex(2, 2, 3), tex(100_000, 1, 400_000), tex(8192, 8192, 4)];
        let notes = sanitize(&mut m).unwrap();
        assert_eq!(notes.len(), 4);
        assert_eq!((m.textures[1].width, m.textures[1].mips[0].len()), (2, 16), "a good one is left alone");
        for i in [0, 2, 3, 4] {
            assert_eq!((m.textures[i].width, m.textures[i].height, m.textures[i].mips.len(), m.textures[i].mips[0].len()), (1, 1, 1, 4));
        }
    }
}
