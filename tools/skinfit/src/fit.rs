//! The fit: match source bones to the race's bones, normalise (facing, height), deform the mesh from the source pose
//! to the race's rest pose, and re-bind it to the race's bones.
//!
//! Alignment is a skinning deformation: every matched bone gets a matrix `D = T(ref head) . swing . stretch . T(-source
//! head)` that puts its head on the race bone's head, turns the source direction towards the next matched joint onto the
//! race direction and stretches it to the race's segment length. Vertices are blended by their own source weights, so
//! joints stay closed and A-pose / T-pose differences are absorbed. The weights are then moved to the race bones:
//! a source bone without an equivalent goes to its nearest matched ancestor (nearest matched bone by position as a
//! last resort).

use crate::math::*;
use crate::model::*;
use crate::names::{self, Cand};
use crate::overrides::Overrides;
use crate::refskel::RefSkel;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

pub struct FitMesh {
    pub name: String,
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub uvs: Vec<[f64; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: usize,
}

pub struct FitOut {
    pub meshes: Vec<FitMesh>,
    pub report: Value,
    pub warnings: Vec<String>,
    /// race bones that received a source bone (for the control renders)
    pub matched_ref: Vec<usize>,
    /// proportion-preserving mode: the skeleton to write (None: the race's own, `fit_to_race` mode)
    pub skeleton: Option<Skel>,
    /// the source mesh positions after unit / facing / placement only (what the converted mesh must look like)
    pub source_positions: Vec<Vec<V3>>,
}

/// The race's skeleton adapted to the model: same names, hierarchy and local axes (rotations) as the race, bone lengths of
/// the model. `ibm` carry the pose correction (source pose -> race rest pose) as bind rotations.
pub struct Skel {
    /// local transform of each race bone: translation, rotation (x, y, z, w), scale
    pub local: Vec<(V3, [f64; 4], V3)>,
    pub world: Vec<M4>,
    pub ibm: Vec<M4>,
    /// skin matrix of each bone at rest (`world . ibm`): puts the source mesh in the race's rest pose
    pub rest: Vec<M4>,
}

/// Metres per MMD unit (the community convention: a unit is about 8 cm).
pub const MMD_UNIT_M: f64 = 0.08;

fn slot_of_ref_name(name: &str) -> Option<String> {
    names::all_slots().into_iter().find(|s| names::target_name(s).as_deref() == Some(name))
}

pub fn fit(model: &SrcModel, rf: &RefSkel, ov: &Overrides) -> Result<FitOut, String> {
    rf.require(&["j_kosi", "j_kao"])?;
    let mut warnings: Vec<String> = model.warnings.clone();
    let nb = model.bones.len();

    // slot -> race bone
    let mut slot_ref: BTreeMap<String, usize> = BTreeMap::new();
    for s in names::all_slots() {
        // the shin: the game's rigs carry two leg bones under the knee, `j_asi_b` (the knee, 6 cm long) and `j_asi_c` (the shin proper,
        // the ankle hangs from it); the clips bend the leg there and the game's own shin vertices are weighted to `j_asi_c`
        // (measured on the default players: 645 against 19). Binding the shin to the knee bone tore the foot away from it in motion.
        let shin = s.ends_with("lower_leg").then(|| names::target_name(&s).map(|n| n.replacen("j_asi_b", "j_asi_c", 1))).flatten().and_then(|n| rf.index(&n));
        if let Some(i) = shin.or_else(|| names::target_name(&s).and_then(|n| rf.index(&n))) {
            slot_ref.insert(s, i);
        }
    }

    // 1. matching by name
    let cands: Vec<Cand> = names::match_bones(&model.bones);
    let prim = names::primaries(&cands);
    let mut src_to_ref: Vec<Option<usize>> = vec![None; nb];
    let mut conf = vec![0.0f64; nb];
    let mut how: Vec<String> = vec![String::new(); nb];
    let mut slot_of_src: Vec<Option<String>> = vec![None; nb];
    for c in &cands {
        if let Some(&r) = slot_ref.get(&c.slot) {
            src_to_ref[c.src] = Some(r);
            conf[c.src] = c.score;
            how[c.src] = if prim.get(&c.slot).map(|p| p.src) == Some(c.src) { c.how.to_string() } else { "alias".to_string() };
            slot_of_src[c.src] = Some(c.slot.clone());
        }
    }
    let mut ref_primary: BTreeMap<usize, usize> = BTreeMap::new();
    for (slot, c) in &prim {
        if let Some(&r) = slot_ref.get(slot) {
            ref_primary.insert(r, c.src);
        }
    }
    // overrides
    for (sname, target) in &ov.map {
        let Some(si) = model.bone_index(sname) else {
            warnings.push(format!("corrections: source bone {sname:?} does not exist"));
            continue;
        };
        match target {
            None => {
                if let Some(r) = src_to_ref[si].take() {
                    if ref_primary.get(&r) == Some(&si) {
                        ref_primary.remove(&r);
                        // promote an alias of the same game bone
                        if let Some(alt) = (0..nb).find(|&k| src_to_ref[k] == Some(r)) {
                            ref_primary.insert(r, alt);
                        }
                    }
                }
                how[si] = "override-none".into();
                conf[si] = 0.0;
            }
            Some(t) => {
                let Some(r) = rf.index(t) else {
                    warnings.push(format!("corrections: game bone {t:?} is not in the reference skeleton"));
                    continue;
                };
                src_to_ref[si] = Some(r);
                ref_primary.insert(r, si);
                conf[si] = 1.0;
                how[si] = "override".into();
            }
        }
    }

    // 2. facing, scale, placement
    let live_meshes: Vec<&SrcMesh> = model.meshes.iter().filter(|m| !ov.exclude_meshes.contains(&m.name)).collect();
    if live_meshes.is_empty() {
        return Err("no mesh left to fit".into());
    }
    let src_of_slot = |s: &str, ref_primary: &BTreeMap<usize, usize>| -> Option<usize> {
        let r = *slot_ref.get(s)?;
        ref_primary.get(&r).copied()
    };
    let head_of = |i: usize| model.bones[i].head;
    let lateral = ["upper_arm", "upper_leg", "shoulder", "hand", "foot"].iter().find_map(|b| {
        let l = src_of_slot(&format!("l_{b}"), &ref_primary)?;
        let r = src_of_slot(&format!("r_{b}"), &ref_primary)?;
        Some(sub(head_of(l), head_of(r)))
    });
    let facing = match (ov.facing_deg, lateral) {
        (Some(f), _) => f,
        (None, Some(l)) if l[0].hypot(l[2]) > 1e-6 => l[2].atan2(l[0]).to_degrees(),
        _ => {
            warnings.push("facing: no left / right pair of limb bones matched, assuming the model already faces +Z with its left on +X (use facing_deg)".into());
            0.0
        }
    };
    let rot = rot_y(facing);
    let hips_s = src_of_slot("hips", &ref_primary);
    let head_s = src_of_slot("head", &ref_primary);
    let mut lo_y = f64::MAX;
    let mut hi_y = f64::MIN;
    let (mut cx, mut cz, mut cn) = (0.0, 0.0, 0.0);
    for m in &live_meshes {
        for p in &m.positions {
            lo_y = lo_y.min(p[1]);
            hi_y = hi_y.max(p[1]);
            let q = point(&rot, *p);
            cx += q[0];
            cz += q[2];
            cn += 1.0;
        }
    }
    let ref_hips = rf.head(rf.index("j_kosi").unwrap_or(0));
    let ref_head = rf.head(rf.index("j_kao").unwrap_or(0));
    let mut s = if !ov.fit_to_race {
        // the model keeps its own size: one uniform unit conversion (MMD: 1 unit = 8 cm; glTF / VRM are already metres)
        if model.kind.starts_with("PMX") {
            MMD_UNIT_M
        } else {
            1.0
        }
    } else {
        match head_s {
            Some(h) if point(&rot, head_of(h))[1] - lo_y > 1e-6 => (ref_head[1]) / (point(&rot, head_of(h))[1] - lo_y),
            _ => {
                warnings.push("scale: no head bone matched, scaling the mesh height to 1.1 x the game's head height".into());
                ref_head[1] * 1.1 / (hi_y - lo_y).max(1e-6)
            }
        }
    };
    s *= ov.scale.unwrap_or(1.0);
    let (hx, hz) = match hips_s {
        Some(h) => {
            let q = point(&rot, head_of(h));
            (q[0], q[2])
        }
        None => {
            warnings.push("placement: no hips bone matched, centring the mesh on the origin".into());
            (cx / cn, cz / cn)
        }
    };
    let off = ov.offset.unwrap_or([0.0; 3]);
    let tvec = [ref_hips[0] - s * hx + off[0], -s * lo_y + off[1], ref_hips[2] - s * hz + off[2]];
    let norm_m = mul(&translate(tvec), &mul(&uniform(s), &rot));
    let nh: Vec<V3> = model.bones.iter().map(|b| point(&norm_m, b.head)).collect();

    // 3. position fallback for body slots with no name match. It compares the source's joints with the race's, so the source
    // joints are put at the race's size for this step only (about the hips; the model itself keeps its size)
    let nh_match: Vec<V3> = match (ov.fit_to_race, hips_s, head_s) {
        (false, Some(h), Some(k)) if (nh[k][1] - nh[h][1]).abs() > 1e-6 => {
            let ratio = (ref_head[1] - ref_hips[1]) / (nh[k][1] - nh[h][1]);
            nh.iter().map(|p| add(ref_hips, scale(sub(*p, nh[h]), ratio))).collect()
        }
        _ => nh.clone(),
    };
    for slot in names::all_slots() {
        let Some(&r) = slot_ref.get(&slot) else { continue };
        if ref_primary.contains_key(&r) || is_finger_slot(&slot) || slot.ends_with("toe") {
            continue;
        }
        let want = rf.head(r);
        let reach = 0.05 * ref_head[1];
        let sign = if slot.starts_with("l_") { 1.0 } else if slot.starts_with("r_") { -1.0 } else { 0.0 };
        let best = (0..nb)
            .filter(|&i| src_to_ref[i].is_none() && how[i] != "override-none")
            .filter(|&i| sign == 0.0 || nh_match[i][0] * sign > -0.01)
            .map(|i| (i, dist(nh_match[i], want)))
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some((i, d)) = best {
            src_to_ref[i] = Some(r);
            ref_primary.insert(r, i);
            conf[i] = (0.6 * (1.0 - d / reach)).max(0.05);
            how[i] = "position".into();
            slot_of_src[i] = Some(slot.clone());
            warnings.push(format!("slot {slot}: matched by position to source bone {:?} ({:.0} mm from the game bone)", model.bones[i].name, d * 1000.0));
        }
    }

    // 4. per race bone deformation matrices
    let slot_for_ref: HashMap<usize, String> = slot_ref.iter().map(|(s, r)| (*r, s.clone())).collect();
    let mut dmap: Vec<Option<M4>> = vec![None; rf.bones.len()];
    let mut k_used: HashMap<usize, f64> = HashMap::new();
    let mut qmap: Vec<M4> = vec![IDENT; rf.bones.len()];
    if !ov.fit_to_race && (!ov.length_scale.is_empty() || !ov.thickness_scale.is_empty() || !ov.bone_offset.is_empty()) {
        warnings.push("length_scale / thickness_scale / bone_offset only apply with fit_to_race (the mesh is not deformed otherwise)".into());
    }
    let ref_to_src = |r: usize| ref_primary.get(&r).copied();
    for (&r, &si) in &ref_primary {
        let bone_name = &rf.bones[r].name;
        let hs = nh[si];
        let hr = rf.head(r);
        let slot = slot_for_ref.get(&r).cloned().or_else(|| slot_of_ref_name(bone_name));
        let mut axis_s = [0.0; 3];
        let mut dir_r = [0.0; 3];
        let mut stretch = 1.0;
        let mut found = false;
        if let Some(sl) = &slot {
            for nxt in names::aim_of(sl) {
                if let Some(&r2) = slot_ref.get(&nxt) {
                    if let Some(s2) = ref_to_src(r2) {
                        let (ds, dr) = (sub(nh[s2], hs), sub(rf.head(r2), hr));
                        if len(ds) > 0.01 && len(dr) > 0.01 {
                            axis_s = norm(ds);
                            dir_r = norm(dr);
                            stretch = (len(dr) / len(ds)).clamp(0.5, 2.0);
                            found = true;
                            break;
                        }
                    }
                }
            }
            if !found {
                if let Some(ps) = names::parent_slot(sl) {
                    if let Some(&rp) = slot_ref.get(&ps) {
                        if let Some(sp) = ref_to_src(rp) {
                            let (ds, dr) = (sub(hs, nh[sp]), sub(hr, rf.head(rp)));
                            if len(ds) > 0.01 && len(dr) > 0.01 {
                                axis_s = norm(ds);
                                dir_r = norm(dr);
                                found = true;
                            }
                        }
                    }
                }
            }
        }
        if !ov.fit_to_race {
            // proportion-preserving: no vertex moves; the pose difference becomes a bind rotation (swing of the race's
            // direction onto the source's), applied in the inverse bind matrices below
            // Only the arms are turned onto the race's directions (A / T pose is a pose, and the clips swing the arms from the
            // race's A-pose). Trunk, neck, head, legs and feet keep the model's own orientation: their difference from the race is
            // posture or footwear (a heel's foot angle, a straighter spine), not pose, and turning them tilted heads and feet.
            qmap[r] = if found && slot.as_deref().is_some_and(pose_corrected) { swing(dir_r, axis_s) } else { IDENT };
            dmap[r] = Some(IDENT);
            continue;
        }
        let k = stretch * ov.length_scale.get(bone_name).copied().unwrap_or(1.0);
        let t = ov.thickness_scale.get(bone_name).copied().unwrap_or(1.0);
        let mut body = IDENT;
        let mut rotm = IDENT;
        if found {
            rotm = swing(axis_s, dir_r);
            for i in 0..3 {
                for j in 0..3 {
                    body[i][j] = if i == j { t } else { 0.0 } + (k - t) * axis_s[i] * axis_s[j];
                }
            }
        } else if (k - 1.0).abs() > 1e-9 || (t - 1.0).abs() > 1e-9 {
            warnings.push(format!("{bone_name}: length_scale / thickness_scale ignored (no direction to scale along)"));
        }
        k_used.insert(r, k);
        let off = ov.bone_offset.get(bone_name).copied().unwrap_or([0.0; 3]);
        let d = mul(&translate(add(hr, off)), &mul(&rotm, &mul(&body, &translate(scale(hs, -1.0)))));
        dmap[r] = Some(d);
    }
    // race bones named by an override but with no slot of their own take the matrix of their nearest ancestor
    for (&r, &si) in &ref_primary {
        if slot_for_ref.contains_key(&r) || slot_of_ref_name(&rf.bones[r].name).is_some() {
            continue;
        }
        let mut p = rf.bones[r].parent;
        let mut d = None;
        while let Some(pi) = p {
            if slot_for_ref.contains_key(&pi) {
                d = dmap[pi];
                break;
            }
            p = rf.bones[pi].parent;
        }
        dmap[r] = Some(d.unwrap_or_else(|| translate(sub(rf.head(r), nh[si]))));
    }
    let matched_ref: Vec<usize> = ref_primary.keys().copied().collect();
    if matched_ref.is_empty() {
        return Err("no source bone could be matched to a game bone: write a corrections file with \"map\" (see README)".into());
    }

    // 5. every source bone -> the race bone that receives its weights
    let mut target: Vec<usize> = vec![usize::MAX; nb];
    let mut attached: Vec<Option<String>> = vec![None; nb];
    for i in 0..nb {
        if let Some(r) = src_to_ref[i].filter(|r| dmap[*r].is_some()) {
            target[i] = r;
            continue;
        }
        let mut p = model.bones[i].parent;
        let mut hops = 0;
        while let Some(pi) = p {
            if let Some(r) = src_to_ref[pi].filter(|r| dmap[*r].is_some()) {
                target[i] = r;
                break;
            }
            p = model.bones[pi].parent;
            hops += 1;
            if hops > nb {
                break;
            }
        }
        if target[i] == usize::MAX {
            let best = ref_primary.iter().map(|(&r, &s)| (r, dist(nh[s], nh[i]))).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((r, _)) = best {
                target[i] = r;
            }
        }
        if target[i] != usize::MAX {
            attached[i] = Some(rf.bones[target[i]].name.clone());
        }
    }

    // 5b. proportion-preserving mode: the race's skeleton (names, hierarchy, rotations = the axes the game's clips are made
    // for) with the model's bone lengths. A matched bone sits where the model's own joint is relative to its nearest matched
    // ancestor, along the race's direction; the other bones keep the race's offsets scaled like their nearest matched ancestor.
    let skeleton = if ov.fit_to_race {
        None
    } else {
        let nbr = rf.bones.len();
        let hr = |b: usize| rf.head(b);
        let up = |b: usize| -> Option<usize> {
            let mut p = rf.bones[b].parent;
            while let Some(pi) = p {
                if ref_primary.contains_key(&pi) {
                    return Some(pi);
                }
                p = rf.bones[pi].parent;
            }
            None
        };
        let g = match (src_of_slot("hips", &ref_primary), src_of_slot("head", &ref_primary)) {
            (Some(h), Some(k)) if dist(ref_head, ref_hips) > 1e-6 && dist(nh[h], nh[k]) > 1e-6 => dist(nh[h], nh[k]) / dist(ref_head, ref_hips),
            _ => 1.0,
        };
        let depth = |mut b: usize| {
            let mut d = 0;
            while let Some(p) = rf.bones[b].parent {
                d += 1;
                b = p;
                if d > 1000 {
                    break;
                }
            }
            d
        };
        let mut order: Vec<usize> = (0..nbr).collect();
        order.sort_by_key(|&b| depth(b));
        let mut pos = vec![[0.0; 3]; nbr];
        let mut kk = vec![g; nbr];
        for &b in &order {
            if let Some(&sb) = ref_primary.get(&b) {
                match up(b) {
                    Some(a) => {
                        let (dr, ds) = (dist(hr(b), hr(a)), dist(nh[sb], nh[ref_primary[&a]]));
                        let k = if dr > 1e-6 && ds > 1e-6 { (ds / dr).clamp(0.2, 5.0) } else { kk[a] };
                        kk[b] = k;
                        // the model's own offset from its ancestor, carried by the ancestor's pose correction (the same turn the
                        // mesh of that ancestor gets): the joint stays where the turned mesh's joint is, whatever the model's
                        // lean, hip width or foot position (a position along the race's direction put it up to 5 cm off)
                        pos[b] = add(pos[a], dir(&inv_affine(&qmap[a]), sub(nh[sb], nh[ref_primary[&a]])));
                    }
                    None => {
                        kk[b] = g;
                        pos[b] = nh[sb];
                    }
                }
            } else if let Some(p) = rf.bones[b].parent {
                kk[b] = kk[p];
                pos[b] = add(pos[p], scale(sub(hr(b), hr(p)), kk[p]));
            } else {
                pos[b] = hr(b);
            }
        }
        if std::env::var_os("SKINFIT_DEBUG").is_some() {
            for (&b, &sb) in &ref_primary {
                let ang = ((qmap[b][0][0] + qmap[b][1][1] + qmap[b][2][2] - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
                eprintln!("{:14} src {:?} -> pos {:?} race {:?} k {:.3} q {:.1} deg", rf.bones[b].name, nh[sb].map(|x| (x * 1000.0).round() / 1000.0), pos[b].map(|x| (x * 1000.0).round() / 1000.0), hr(b).map(|x| (x * 1000.0).round() / 1000.0), kk[b], ang);
            }
        }
        let world: Vec<M4> = (0..nbr)
            .map(|b| {
                let mut w = rf.bones[b].world;
                for i in 0..3 {
                    w[i][3] = pos[b][i];
                }
                w
            })
            .collect();
        let local: Vec<(V3, [f64; 4], V3)> = (0..nbr)
            .map(|b| match rf.bones[b].parent {
                Some(p) => (dir(&inv_affine(&world[p]), sub(pos[b], pos[p])), rf.bones[b].q, rf.bones[b].s),
                None => (pos[b], rf.bones[b].q, rf.bones[b].s),
            })
            .collect();
        let ibm: Vec<M4> = (0..nbr)
            .map(|b| match ref_primary.get(&b) {
                Some(&sb) => {
                    // bound at the MODEL's own joint (its true pivot: knee, ankle... where the vertices bend), in the model's
                    // bone orientation (the pose correction `qmap` on the race's axes). The rig joint sits at `pos[b]`: at rest the
                    // part is turned about its true joint and carried to the rig's joint, so the rig, the mesh and every
                    // clip rotation share one pivot per joint (a pivot a few cm off made feet sweep and scuff the floor).
                    let mut m3 = rf.bones[b].world;
                    for row in m3.iter_mut().take(3) {
                        row[3] = 0.0;
                    }
                    inv_affine(&mul(&translate(nh[sb]), &mul(&qmap[b], &m3)))
                }
                None => inv_affine(&world[b]),
            })
            .collect();
        let rest: Vec<M4> = (0..nbr).map(|b| mul(&world[b], &ibm[b])).collect();
        Some(Skel { local, world, ibm, rest })
    };

    // 6. deform + re-bind the meshes
    let mut source_positions: Vec<Vec<V3>> = Vec::new();
    let prim_list: Vec<(usize, usize)> = ref_primary.iter().map(|(&r, &s)| (r, s)).collect();
    let mut weighted_count = vec![0usize; nb];
    let mut out_meshes = Vec::new();
    let mut mesh_stats = Vec::new();
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for m in &live_meshes {
        let n = m.positions.len();
        let mut fm = FitMesh { name: m.name.clone(), positions: Vec::with_capacity(n), normals: Vec::with_capacity(n), uvs: m.uvs.clone(), joints: Vec::with_capacity(n), weights: Vec::with_capacity(n), indices: m.indices.clone(), material: m.material };
        let (mut unweighted, mut over4) = (0usize, 0usize);
        let mut sp: Vec<V3> = Vec::with_capacity(n);
        for i in 0..n {
            let pn = point(&norm_m, m.positions[i]);
            sp.push(pn);
            let nn = m.normals.get(i).map(|v| norm(dir(&norm_m, *v))).unwrap_or([0.0, 1.0, 0.0]);
            let mut inf: Vec<(usize, f64)> = Vec::new();
            for k in 0..4 {
                let (b, w) = (m.joints[i][k], m.weights[i][k]);
                if w > 1e-9 && b < nb && target[b] != usize::MAX {
                    weighted_count[b] += 1;
                    inf.push((target[b], w));
                }
            }
            let mut sum: f64 = inf.iter().map(|x| x.1).sum();
            if sum < 1e-8 {
                unweighted += 1;
                let best = prim_list.iter().map(|&(r, s)| (r, dist(nh[s], pn))).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                inf = vec![(best.map(|b| b.0).unwrap_or(matched_ref[0]), 1.0)];
                sum = 1.0;
            }
            // merge influences that land on the same game bone
            let mut merged: Vec<(usize, f64)> = Vec::new();
            for (r, w) in inf {
                match merged.iter_mut().find(|x| x.0 == r) {
                    Some(x) => x.1 += w / sum,
                    None => merged.push((r, w / sum)),
                }
            }
            let (mut pa, mut na) = ([0.0; 3], [0.0; 3]);
            for &(r, w) in &merged {
                let d = if ov.fit_to_race { dmap[r].unwrap_or(IDENT) } else { IDENT };
                pa = add(pa, scale(point(&d, pn), w));
                na = add(na, scale(dir(&d, nn), w));
            }
            merged.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            if merged.len() > 4 {
                over4 += 1;
                merged.truncate(4);
            }
            let tot: f64 = merged.iter().map(|x| x.1).sum();
            let mut j = [0u16; 4];
            let mut w = [0f32; 4];
            for (k, (r, ww)) in merged.iter().enumerate() {
                j[k] = *r as u16;
                w[k] = (*ww / tot) as f32;
            }
            for k in 0..3 {
                lo[k] = lo[k].min(pa[k]);
                hi[k] = hi[k].max(pa[k]);
            }
            fm.positions.push(pa);
            fm.normals.push(norm(na));
            fm.joints.push(j);
            fm.weights.push(w);
        }
        if m.normals.len() != n {
            fm.normals = smooth_normals(&fm.positions, &fm.indices);
        }
        mesh_stats.push(json!({"name": m.name, "vertices": n, "triangles": m.indices.len() / 3, "unweighted_vertices": unweighted, "vertices_over_4_influences": over4, "material": model.materials.get(m.material).map(|x| x.name.clone())}));
        if unweighted > 0 {
            warnings.push(format!("mesh {:?}: {unweighted} vertices had no weight, bound to the nearest matched game bone", m.name));
        }
        out_meshes.push(fm);
        source_positions.push(sp);
    }

    // 6b. feet check: angle of the foot (ankle -> toe), sole height and ankle gap, source against converted (at the rig's rest)
    let feet = {
        let pitch_heading = |d: V3| json!({"pitch_down_deg": round3((-d[1]).atan2(d[0].hypot(d[2])).to_degrees()), "heading_deg": round3(d[0].atan2(d[2]).to_degrees())});
        let mut rep = serde_json::Map::new();
        let mut ankles: Vec<(V3, V3)> = Vec::new();
        for side in ["l", "r"] {
            let (Some(&ra), Some(&rt)) = (slot_ref.get(&format!("{side}_foot")), slot_ref.get(&format!("{side}_toe"))) else { continue };
            let Some(sa) = ref_to_src(ra) else { continue };
            let src_toe = ref_to_src(rt).map(|t| nh[t]);
            let mut e = serde_json::Map::new();
            let rig_a = skeleton.as_ref().map(|k| translation(&k.world[ra])).unwrap_or_else(|| rf.head(ra));
            ankles.push((nh[sa], rig_a));
            e.insert("source_ankle_height_m".into(), json!(round3(nh[sa][1])));
            e.insert("rig_ankle_height_m".into(), json!(round3(rig_a[1])));
            if let Some(t) = src_toe {
                let d = sub(t, nh[sa]);
                e.insert("source_foot".into(), pitch_heading(d));
                // the mesh's foot direction at the rig's rest = the source's turned by the foot's bind rotation (identity: the model's own)
                let conv = dir(&inv_affine(&qmap[ra]), d);
                e.insert("converted_foot".into(), pitch_heading(conv));
                e.insert("angle_change_deg".into(), json!(round3((dot(norm(d), norm(conv))).clamp(-1.0, 1.0).acos().to_degrees())));
            }
            e.insert("race_foot".into(), pitch_heading(sub(rf.head(rt), rf.head(ra))));
            // sole: lowest vertex among those the foot and toe bones carry (strongest influence), source against converted at rest
            let carried = |r: usize| r == ra || r == rt;
            let (mut lo_src, mut lo_conv) = (f64::MAX, f64::MAX);
            for (m, sp) in out_meshes.iter().zip(&source_positions) {
                for (i, j) in m.joints.iter().enumerate() {
                    if m.weights[i][0] > 0.0 && carried(j[0] as usize) {
                        lo_src = lo_src.min(sp[i][1]);
                        let rest = skeleton.as_ref().map_or(IDENT, |k| k.rest[j[0] as usize]);
                        lo_conv = lo_conv.min(point(&rest, sp[i])[1]);
                    }
                }
            }
            if lo_src < f64::MAX {
                e.insert("sole_height_source_m".into(), json!(round3(lo_src)));
                e.insert("sole_height_converted_m".into(), json!(round3(lo_conv)));
            }
            rep.insert(side.to_string(), Value::Object(e));
        }
        if let [(sl, rl), (sr, rr)] = ankles.as_slice() {
            rep.insert("ankle_gap_source_m".into(), json!(round3(dist(*sl, *sr))));
            rep.insert("ankle_gap_rig_m".into(), json!(round3(dist(*rl, *rr))));
        }
        Value::Object(rep)
    };

    // 7. report
    let mut matched = Vec::new();
    for i in 0..nb {
        if let Some(r) = src_to_ref[i] {
            matched.push(json!({"source": model.bones[i].name, "game": rf.bones[r].name, "slot": slot_of_src[i], "confidence": (conf[i] * 100.0).round() / 100.0, "how": how[i], "primary": ref_primary.get(&r) == Some(&i)}));
        }
    }
    let unmatched: Vec<Value> = (0..nb).filter(|&i| src_to_ref[i].is_none()).map(|i| json!({"source": model.bones[i].name, "weighted_vertices": weighted_count[i], "attached_to": attached[i]})).collect();
    let missing: Vec<String> = names::all_slots().into_iter().filter(|s| slot_ref.contains_key(s) && !ref_primary.contains_key(&slot_ref[s])).collect();
    let mut props = Vec::new();
    for side in ["l", "r"] {
        for (a, b) in [("shoulder", "upper_arm"), ("upper_arm", "lower_arm"), ("lower_arm", "hand"), ("upper_leg", "lower_leg"), ("lower_leg", "foot"), ("foot", "toe")] {
            let (sa, sb) = (format!("{side}_{a}"), format!("{side}_{b}"));
            if let (Some(&ra), Some(&rb)) = (slot_ref.get(&sa), slot_ref.get(&sb)) {
                if let (Some(xa), Some(xb)) = (ref_to_src(ra), ref_to_src(rb)) {
                    let (ls, lr) = (dist(nh[xa], nh[xb]), dist(rf.head(ra), rf.head(rb)));
                    if lr > 1e-6 {
                        props.push(json!({"segment": format!("{} -> {}", rf.bones[ra].name, rf.bones[rb].name), "source_length": round3(ls), "game_length": round3(lr), "ratio": round3(ls / lr), "applied_stretch": round3(k_used.get(&ra).copied().unwrap_or(1.0))}));
                    }
                }
            }
        }
    }
    for (a, b) in [("hips", "chest"), ("chest", "neck"), ("neck", "head")] {
        if let (Some(&ra), Some(&rb)) = (slot_ref.get(a), slot_ref.get(b)) {
            if let (Some(xa), Some(xb)) = (ref_to_src(ra), ref_to_src(rb)) {
                let (ls, lr) = (dist(nh[xa], nh[xb]), dist(rf.head(ra), rf.head(rb)));
                if lr > 1e-6 {
                    props.push(json!({"segment": format!("{} -> {}", rf.bones[ra].name, rf.bones[rb].name), "source_length": round3(ls), "game_length": round3(lr), "ratio": round3(ls / lr), "applied_stretch": round3(k_used.get(&ra).copied().unwrap_or(1.0))}));
                }
            }
        }
    }
    let unweighted_total: usize = mesh_stats.iter().map(|m| m["unweighted_vertices"].as_u64().unwrap_or(0) as usize).sum();
    let report = json!({
        "tool": "skinfit",
        "source": {"name": model.name, "format": model.kind, "bones": nb, "meshes": model.meshes.len(), "materials": model.materials.len()},
        "mode": if ov.fit_to_race { "fit_to_race" } else { "keep_proportions" },
        "normalisation": {"facing_deg": round3(facing), "scale": round3(s * 1000.0) / 1000.0, "scale_note": if ov.fit_to_race { "head height of the model onto the race's" } else { "one uniform unit conversion (MMD unit = 8 cm; glTF / VRM metres), times the corrections' scale" }, "offset": [round3(tvec[0]), round3(tvec[1]), round3(tvec[2])], "source_height": round3(hi_y - lo_y), "source_height_m": round3((hi_y - lo_y) * s)},
        "result": {"min": [round3(lo[0]), round3(lo[1]), round3(lo[2])], "max": [round3(hi[0]), round3(hi[1]), round3(hi[2])], "height": round3(hi[1] - lo[1]), "game_head_height": round3(ref_head[1])},
        "matched": matched,
        "unmatched_source": unmatched,
        "missing_game_slots": missing,
        "proportions": props,
        "feet": feet,
        "meshes": mesh_stats,
        "unweighted_vertices": unweighted_total,
        "warnings": warnings,
    });
    Ok(FitOut { meshes: out_meshes, report, warnings, matched_ref, skeleton, source_positions })
}

/// Slots whose bind rotation corrects the pose (arms, hands, fingers); the rest keeps the model's own orientation.
pub fn pose_corrected(slot: &str) -> bool {
    let base = slot.split_once('_').filter(|(s, _)| *s == "l" || *s == "r").map_or(slot, |(_, b)| b);
    matches!(base, "shoulder" | "upper_arm" | "lower_arm" | "hand") || is_finger_slot(slot)
}

fn is_finger_slot(s: &str) -> bool {
    names::FINGERS.iter().any(|f| s.contains(f))
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

pub fn smooth_normals(p: &[V3], idx: &[u32]) -> Vec<V3> {
    let mut n = vec![[0.0; 3]; p.len()];
    for t in idx.chunks_exact(3) {
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        if a >= p.len() || b >= p.len() || c >= p.len() {
            continue;
        }
        let f = cross(sub(p[b], p[a]), sub(p[c], p[a]));
        for &i in &[a, b, c] {
            n[i] = add(n[i], f);
        }
    }
    n.into_iter().map(|v| if len(v) < 1e-12 { [0.0, 1.0, 0.0] } else { norm(v) }).collect()
}
