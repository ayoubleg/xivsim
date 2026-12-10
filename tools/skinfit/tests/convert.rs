//! End-to-end tests on procedural box-men: an MMD-named model (built in memory and as PMX bytes) and a VRM, fitted onto a
//! synthetic game-like skeleton. Nothing of the game and no third-party model is needed.

use serde_json::{json, Value};
use xivsim_skinfit::fit::fit;
use xivsim_skinfit::gltf_in::{from_gltf, Gltf};
use xivsim_skinfit::math::*;
use xivsim_skinfit::model::*;
use xivsim_skinfit::overrides::Overrides;
use xivsim_skinfit::refskel::RefSkel;

// ---------------------------------------------------------------- synthetic game skeleton

fn ref_bones() -> Vec<(String, Option<usize>, V3)> {
    let mut b: Vec<(String, Option<usize>, V3)> = Vec::new();
    let add = |n: &str, parent: Option<&str>, p: V3, b: &mut Vec<(String, Option<usize>, V3)>| {
        let pi = parent.map(|x| b.iter().position(|y| y.0 == x).unwrap());
        b.push((n.to_string(), pi, p));
    };
    add("n_root", None, [0.0, 0.0, 0.0], &mut b);
    add("n_hara", Some("n_root"), [0.0, 0.9, 0.0], &mut b);
    add("j_kosi", Some("n_hara"), [0.0, 0.9, 0.0], &mut b);
    add("j_sebo_a", Some("n_hara"), [0.0, 0.9, 0.0], &mut b);
    add("j_sebo_b", Some("j_sebo_a"), [0.0, 1.05, 0.0], &mut b);
    add("j_sebo_c", Some("j_sebo_b"), [0.0, 1.2, 0.0], &mut b);
    add("j_kubi", Some("j_sebo_c"), [0.0, 1.38, 0.0], &mut b);
    add("j_kao", Some("j_kubi"), [0.0, 1.5, 0.0], &mut b);
    add("j_kami_a", Some("j_kao"), [0.0, 1.58, -0.08], &mut b);
    for (s, x) in [("l", 1.0), ("r", -1.0)] {
        let n = |k: &str| format!("{k}_{s}");
        add(&n("j_asi_a"), Some("j_kosi"), [0.1 * x, 0.9, 0.0], &mut b);
        add(&n("j_asi_b"), Some(&n("j_asi_a")), [0.1 * x, 0.5, 0.0], &mut b);
        add(&n("j_asi_d"), Some(&n("j_asi_b")), [0.1 * x, 0.08, 0.0], &mut b);
        add(&n("j_asi_e"), Some(&n("j_asi_d")), [0.1 * x, 0.02, 0.12], &mut b);
        add(&n("j_sako"), Some("j_sebo_c"), [0.05 * x, 1.3, 0.0], &mut b);
        add(&n("j_ude_a"), Some(&n("j_sako")), [0.2 * x, 1.3, 0.0], &mut b);
        add(&n("j_ude_b"), Some(&n("j_ude_a")), [0.45 * x, 1.3, 0.0], &mut b);
        add(&n("j_te"), Some(&n("j_ude_b")), [0.7 * x, 1.3, 0.0], &mut b);
        add(&n("j_naka_a"), Some(&n("j_te")), [0.78 * x, 1.3, 0.0], &mut b);
        add(&n("j_naka_b"), Some(&n("j_naka_a")), [0.83 * x, 1.3, 0.0], &mut b);
    }
    b
}

fn ref_skel() -> RefSkel {
    let bones = ref_bones();
    let nodes: Vec<Value> = bones
        .iter()
        .enumerate()
        .map(|(i, (n, p, w))| {
            let pw = p.map(|p| bones[p].2).unwrap_or([0.0; 3]);
            let kids: Vec<usize> = bones.iter().enumerate().filter(|(_, b)| b.1 == Some(i)).map(|(k, _)| k).collect();
            let mut o = json!({"name": n, "translation": sub(*w, pw)});
            if !kids.is_empty() {
                o["children"] = json!(kids);
            }
            o
        })
        .collect();
    let joints: Vec<usize> = (0..bones.len()).collect();
    let j = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes, "skins": [{"joints": joints}]});
    let g = Gltf::parse(j.to_string().as_bytes(), None).unwrap();
    RefSkel::from_gltf(&g).unwrap()
}

// ---------------------------------------------------------------- the box-man

struct B {
    jp: String,
    en: String,
    vrm: Option<&'static str>,
    parent: Option<usize>,
    pos: V3,
}

/// Bones of an MMD-style model in A-pose, canonical frame (faces +Z, left on +X), smaller than the game skeleton.
fn spec() -> Vec<B> {
    let mut v: Vec<B> = Vec::new();
    let add = |jp: &str, en: &str, vrm: Option<&'static str>, parent: Option<&str>, pos: V3, v: &mut Vec<B>| {
        let pi = parent.map(|x| v.iter().position(|y| y.jp == x).unwrap());
        v.push(B { jp: jp.into(), en: en.into(), vrm, parent: pi, pos });
    };
    add("センター", "center", None, None, [0.0, 0.75, 0.0], &mut v);
    add("下半身", "lower body", Some("hips"), Some("センター"), [0.0, 0.75, 0.0], &mut v);
    add("上半身", "upper body", Some("spine"), Some("センター"), [0.0, 0.75, 0.0], &mut v);
    add("上半身2", "upper body2", Some("chest"), Some("上半身"), [0.0, 0.92, 0.0], &mut v);
    add("首", "neck", Some("neck"), Some("上半身2"), [0.0, 1.12, 0.0], &mut v);
    add("頭", "head", Some("head"), Some("首"), [0.0, 1.22, 0.0], &mut v);
    add("髪", "hair", None, Some("頭"), [0.0, 1.3, -0.05], &mut v);
    for (sd, x, vs) in [("左", 1.0, "left"), ("右", -1.0, "right")] {
        let n = |k: &str| format!("{sd}{k}");
        let (dx, dy) = (0.8, -0.6);
        let sh = [0.05 * x, 1.07, 0.0];
        let ua = [0.15 * x, 1.07, 0.0];
        let el = [ua[0] + dx * 0.27 * x, ua[1] + dy * 0.27, 0.0];
        let wr = [el[0] + dx * 0.25 * x, el[1] + dy * 0.25, 0.0];
        let fi = [wr[0] + dx * 0.07 * x, wr[1] + dy * 0.07, 0.0];
        add(&n("肩"), &format!("shoulder_{}", &vs[..1]), Some(["leftShoulder", "rightShoulder"][(x < 0.0) as usize]), Some("上半身2"), sh, &mut v);
        add(&n("腕"), &format!("arm_{}", &vs[..1]), Some(["leftUpperArm", "rightUpperArm"][(x < 0.0) as usize]), Some(&n("肩")), ua, &mut v);
        add(&n("ひじ"), &format!("elbow_{}", &vs[..1]), Some(["leftLowerArm", "rightLowerArm"][(x < 0.0) as usize]), Some(&n("腕")), el, &mut v);
        add(&n("手首"), &format!("wrist_{}", &vs[..1]), Some(["leftHand", "rightHand"][(x < 0.0) as usize]), Some(&n("ひじ")), wr, &mut v);
        add(&n("中指１"), &format!("middle1_{}", &vs[..1]), Some(["leftMiddleProximal", "rightMiddleProximal"][(x < 0.0) as usize]), Some(&n("手首")), fi, &mut v);
        add(&n("足"), &format!("leg_{}", &vs[..1]), Some(["leftUpperLeg", "rightUpperLeg"][(x < 0.0) as usize]), Some("下半身"), [0.08 * x, 0.75, 0.0], &mut v);
        add(&n("ひざ"), &format!("knee_{}", &vs[..1]), Some(["leftLowerLeg", "rightLowerLeg"][(x < 0.0) as usize]), Some(&n("足")), [0.08 * x, 0.42, 0.0], &mut v);
        add(&n("足首"), &format!("ankle_{}", &vs[..1]), Some(["leftFoot", "rightFoot"][(x < 0.0) as usize]), Some(&n("ひざ")), [0.08 * x, 0.07, 0.0], &mut v);
        add(&n("足先EX"), &format!("toe_{}", &vs[..1]), Some(["leftToes", "rightToes"][(x < 0.0) as usize]), Some(&n("足首")), [0.08 * x, 0.02, 0.1], &mut v);
    }
    v
}

/// One box per bone (towards its first child, or a small cube), weighted 100 % to that bone. Returns positions, bone, triangles.
fn boxes(s: &[B], rot180: bool) -> (Vec<V3>, Vec<usize>, Vec<u32>) {
    let (mut p, mut bone, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for (i, b) in s.iter().enumerate() {
        if b.jp == "センター" {
            continue;
        }
        let tail = s.iter().find(|c| c.parent == Some(i)).map(|c| c.pos).unwrap_or([b.pos[0], b.pos[1] + 0.08, b.pos[2]]);
        let (lo, hi) = ([b.pos[0].min(tail[0]) - 0.035, b.pos[1].min(tail[1]) - 0.035, b.pos[2].min(tail[2]) - 0.035], [b.pos[0].max(tail[0]) + 0.035, b.pos[1].max(tail[1]) + 0.035, b.pos[2].max(tail[2]) + 0.035]);
        let base = p.len() as u32;
        for k in 0..8 {
            let v = [if k & 1 == 0 { lo[0] } else { hi[0] }, if k & 2 == 0 { lo[1] } else { hi[1] }, if k & 4 == 0 { lo[2] } else { hi[2] }];
            p.push(if rot180 { [-v[0], v[1], -v[2]] } else { v });
            bone.push(i);
        }
        for t in [[0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6], [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3]] {
            idx.extend(t.iter().map(|x| base + x));
        }
    }
    (p, bone, idx)
}

fn model_direct(rot180: bool) -> SrcModel {
    let s = spec();
    let fl = |v: V3| if rot180 { [-v[0], v[1], -v[2]] } else { v };
    let (p, bone, idx) = boxes(&s, rot180);
    let mut m = SrcModel { name: "boxman".into(), kind: "test".into(), ..Default::default() };
    m.bones = s.iter().map(|b| SrcBone { name: b.jp.clone(), alt: Some(b.en.clone()), parent: b.parent, head: fl(b.pos), humanoid: None }).collect();
    m.materials.push(SrcMat { name: "skin".into(), base_color: [0.9, 0.7, 0.6, 1.0], base_image: None, normal_image: None, alpha: AlphaMode::Opaque, cutoff: 0.5, double_sided: false });
    let n = p.len();
    m.meshes.push(SrcMesh { name: "body".into(), uvs: vec![[0.0; 2]; n], joints: bone.iter().map(|b| [*b, 0, 0, 0]).collect(), weights: vec![[1.0, 0.0, 0.0, 0.0]; n], positions: p, normals: Vec::new(), indices: idx, material: 0 });
    m
}

// ---------------------------------------------------------------- PMX and VRM writers

fn pmx_bytes(s: &[B]) -> Vec<u8> {
    let mut o: Vec<u8> = b"PMX ".to_vec();
    o.extend(2.0f32.to_le_bytes());
    o.push(8);
    o.extend([0u8, 0, 4, 1, 1, 2, 1, 1]); // UTF-16, no extra UV, vertex 4, texture 1, material 1, bone 2, morph 1, rigid 1
    let text = |o: &mut Vec<u8>, t: &str| {
        let u: Vec<u8> = t.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        o.extend((u.len() as i32).to_le_bytes());
        o.extend(u);
    };
    for t in ["ボックスマン", "boxman", "", ""] {
        text(&mut o, t);
    }
    let (p, bone, idx) = boxes(s, false);
    o.extend((p.len() as i32).to_le_bytes());
    for (v, b) in p.iter().zip(&bone) {
        for x in [v[0], v[1], -v[2]] {
            o.extend((x as f32).to_le_bytes());
        }
        for x in [0.0f32, 0.0, 1.0, 0.0, 0.0] {
            o.extend(x.to_le_bytes());
        }
        o.push(0); // BDEF1
        o.extend((*b as i16).to_le_bytes());
        o.extend(1.0f32.to_le_bytes());
    }
    o.extend((idx.len() as i32).to_le_bytes());
    for t in idx.chunks(3) {
        for k in [t[0], t[2], t[1]] {
            o.extend(k.to_le_bytes());
        }
    }
    o.extend(0i32.to_le_bytes()); // textures
    o.extend(1i32.to_le_bytes()); // one material
    text(&mut o, "skin");
    text(&mut o, "skin");
    for x in [0.9f32, 0.7, 0.6, 1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5] {
        o.extend(x.to_le_bytes());
    }
    o.push(0); // flags
    o.extend([0u8; 20]); // edge
    o.push(0xFF); // texture -1
    o.push(0xFF); // sphere -1
    o.push(0); // sphere mode
    o.push(1); // shared toon
    o.push(0); // toon index
    text(&mut o, "");
    o.extend((idx.len() as i32).to_le_bytes());
    o.extend((s.len() as i32).to_le_bytes());
    for b in s {
        text(&mut o, &b.jp);
        text(&mut o, &b.en);
        for x in [b.pos[0], b.pos[1], -b.pos[2]] {
            o.extend((x as f32).to_le_bytes());
        }
        o.extend((b.parent.map(|p| p as i16).unwrap_or(-1)).to_le_bytes());
        o.extend(0i32.to_le_bytes());
        o.extend(0x0001u16.to_le_bytes());
        o.extend((0xFFFFu16).to_le_bytes()); // tail bone -1
    }
    o
}

fn b64(d: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// A VRM 1.0 style glTF: opaque bone names, the humanoid extension names the slots; faces -Z (VRM 0.x convention).
fn vrm_gltf() -> Gltf {
    let s = spec();
    let (p, bone, idx) = boxes(&s, true);
    let n = p.len();
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut push = |data: Vec<u8>, bin: &mut Vec<u8>| {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": data.len()}));
        bin.extend(data);
        views.len() - 1
    };
    let pos_v = push(p.iter().flat_map(|v| v.iter().flat_map(|x| (*x as f32).to_le_bytes())).collect(), &mut bin);
    let j_v = push(bone.iter().flat_map(|b| [*b as u16, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes)).collect(), &mut bin);
    let w_v = push((0..n).flat_map(|_| [1.0f32, 0.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes)).collect(), &mut bin);
    let i_v = push(idx.iter().flat_map(|i| i.to_le_bytes()).collect(), &mut bin);
    let nodes: Vec<Value> = s
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let w = [-b.pos[0], b.pos[1], -b.pos[2]];
            let pw = b.parent.map(|p| [-s[p].pos[0], s[p].pos[1], -s[p].pos[2]]).unwrap_or([0.0; 3]);
            let kids: Vec<usize> = s.iter().enumerate().filter(|(_, c)| c.parent == Some(i)).map(|(k, _)| k).collect();
            let mut o = json!({"name": format!("J_{i:03}"), "translation": sub(w, pw)});
            if !kids.is_empty() {
                o["children"] = json!(kids);
            }
            o
        })
        .collect();
    let mut nodes = nodes;
    nodes.push(json!({"name": "Body", "mesh": 0, "skin": 0}));
    let human: serde_json::Map<String, Value> = s.iter().enumerate().filter_map(|(i, b)| b.vrm.map(|v| (v.to_string(), json!({"node": i})))).collect();
    let j = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, s.len()]}],
        "extensionsUsed": ["VRMC_vrm"], "extensions": {"VRMC_vrm": {"humanoid": {"humanBones": human}}},
        "nodes": nodes, "skins": [{"joints": (0..s.len()).collect::<Vec<_>>()}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}, "indices": 3}]}],
        "accessors": [
            {"bufferView": pos_v, "componentType": 5126, "count": n, "type": "VEC3"},
            {"bufferView": j_v, "componentType": 5123, "count": n, "type": "VEC4"},
            {"bufferView": w_v, "componentType": 5126, "count": n, "type": "VEC4"},
            {"bufferView": i_v, "componentType": 5125, "count": idx.len(), "type": "SCALAR"}],
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len(), "uri": format!("data:application/octet-stream;base64,{}", b64(&bin))}],
    });
    let mut g = Gltf::parse(j.to_string().as_bytes(), None).unwrap();
    g.load_external().unwrap();
    g
}

// ---------------------------------------------------------------- checks

/// the old behaviour (mesh scaled and deformed to the race's proportions)
fn to_race() -> Overrides {
    Overrides { fit_to_race: true, ..Default::default() }
}

fn check(out: &xivsim_skinfit::fit::FitOut, rf: &RefSkel) {
    assert!(!out.meshes.is_empty());
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for m in &out.meshes {
        for i in 0..m.positions.len() {
            let sum: f32 = m.weights[i].iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "weights sum {sum}");
            for k in 0..4 {
                assert!((m.joints[i][k] as usize) < rf.bones.len());
            }
            lo = lo.min(m.positions[i][1]);
            hi = hi.max(m.positions[i][1]);
        }
    }
    assert!(lo.abs() < 0.06, "feet on the ground, got {lo}");
    let head = rf.head(rf.index("j_kao").unwrap())[1];
    assert!(hi > head && hi < head + 0.3, "top of the head near the game's head bone: {hi} vs {head}");
    // the left hand box sits on the game's left hand (+X), the right one on the right
    let hand_l = rf.head(rf.index("j_te_l").unwrap());
    let joint = rf.index("j_te_l").unwrap() as u16;
    let pts: Vec<V3> = out.meshes.iter().flat_map(|m| (0..m.positions.len()).filter(|&i| m.joints[i][0] == joint).map(|i| m.positions[i]).collect::<Vec<_>>()).collect();
    assert!(!pts.is_empty(), "the hand bone got vertices");
    let c = pts.iter().fold([0.0; 3], |a, p| add(a, *p));
    let c = scale(c, 1.0 / pts.len() as f64);
    assert!(dist(c, hand_l) < 0.12, "hand box centre {c:?} vs game hand {hand_l:?}");
    // hair (no equivalent) follows the head
    let kao = rf.index("j_kao").unwrap() as u16;
    let hair = out.report["unmatched_source"].as_array().unwrap().iter().find(|u| u["source"] == "髪" || u["source"] == "J_006").expect("hair reported");
    assert_eq!(hair["attached_to"], "j_kao");
    let on_head: usize = out.meshes.iter().map(|m| (0..m.positions.len()).filter(|&i| m.joints[i][0] == kao).count()).sum();
    assert!(on_head >= 16, "head + hair vertices bound to j_kao: {on_head}");
}

#[test]
fn mmd_names_facing_backwards() {
    let rf = ref_skel();
    let m = model_direct(true);
    let out = fit(&m, &rf, &to_race()).unwrap();
    check(&out, &rf);
    assert!((out.report["normalisation"]["facing_deg"].as_f64().unwrap().abs() - 180.0).abs() < 1.0, "{}", out.report["normalisation"]);
    assert_eq!(out.report["unweighted_vertices"], 0);
}

#[test]
fn mmd_names_already_facing_forward() {
    let rf = ref_skel();
    let out = fit(&model_direct(false), &rf, &to_race()).unwrap();
    check(&out, &rf);
    assert!(out.report["normalisation"]["facing_deg"].as_f64().unwrap().abs() < 1.0);
}

#[test]
fn pmx_file_round_trip() {
    let rf = ref_skel();
    let bytes = pmx_bytes(&spec());
    let m = xivsim_skinfit::pmx::from_bytes(&bytes, std::path::Path::new("."), "boxman").unwrap();
    assert_eq!(m.bones.len(), spec().len());
    assert_eq!(m.bones[1].name, "下半身");
    assert_eq!(m.bones[1].alt.as_deref(), Some("lower body"));
    assert!(!m.meshes.is_empty());
    // the Z flip makes the model right-handed with its left on +X: the left upper arm is on +X
    let la = m.bone_index("左腕").unwrap();
    assert!(m.bones[la].head[0] > 0.0);
    let out = fit(&m, &rf, &to_race()).unwrap();
    check(&out, &rf);
}

#[test]
fn vrm_humanoid_names_are_used() {
    let rf = ref_skel();
    let g = vrm_gltf();
    let m = from_gltf(&g, "vrmman").unwrap();
    assert_eq!(m.kind, "VRM");
    assert!(m.bones.iter().any(|b| b.humanoid.as_deref() == Some("l_upper_arm")));
    let out = fit(&m, &rf, &to_race()).unwrap();
    check(&out, &rf);
    let matched = out.report["matched"].as_array().unwrap();
    assert!(matched.iter().any(|x| x["how"] == "humanoid" && x["game"] == "j_ude_a_l"));
    assert!((out.report["normalisation"]["facing_deg"].as_f64().unwrap().abs() - 180.0).abs() < 1.0);
}

#[test]
fn overrides_force_a_match_and_exclude_meshes() {
    let rf = ref_skel();
    let m = model_direct(true);
    let ov = Overrides::parse(r#"{"map":{"髪":"j_kami_a"},"length_scale":{"j_ude_a_l":1.2}}"#).unwrap();
    let out = fit(&m, &rf, &ov).unwrap();
    let kami = rf.index("j_kami_a").unwrap() as u16;
    assert!(out.meshes[0].joints.iter().any(|j| j[0] == kami), "the forced bone receives the hair vertices");
    let ov = Overrides::parse(r#"{"exclude_meshes":["body"]}"#).unwrap();
    assert!(fit(&m, &rf, &ov).is_err());
    let bad = Overrides::parse(r#"{"map":{"nope":"j_kao"}}"#).unwrap();
    let out = fit(&m, &rf, &bad).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("nope")));
}

#[test]
fn exported_glb_has_the_exact_game_skeleton() {
    let rf = ref_skel();
    let m = model_direct(true);
    let out = fit(&m, &rf, &Overrides { fit_to_race: true, ..Default::default() }).unwrap();
    let w = xivsim_skinfit::export::build("BoxMan", &rf, &out.meshes, &m, None, None).unwrap();
    let g = Gltf::parse(&w.glb, None).unwrap();
    let back = RefSkel::from_gltf(&g).unwrap();
    assert_eq!(back.bones.len(), rf.bones.len());
    for (a, b) in back.bones.iter().zip(&rf.bones) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.parent, b.parent, "{}", a.name);
        assert!(dist(translation(&a.world), translation(&b.world)) < 1e-5, "{}", a.name);
    }
    // the inverse bind matrices are the inverse of the rest world matrices, and the joint indices are in range
    let skin = &g.skins()[0];
    let (ibm, n) = g.accessor(skin["inverseBindMatrices"].as_u64().unwrap() as usize).unwrap();
    assert_eq!(n, 16);
    let root_inv = inv_affine(&back.bones[3].world);
    let k = 3;
    for c in 0..4 {
        for r in 0..4 {
            assert!((ibm[k * 16 + c * 4 + r] - root_inv[r][c]).abs() < 1e-4);
        }
    }
    assert!(g.nodes().iter().any(|n| n["mesh"].is_u64() && n["skin"] == 0));
    assert!(w.glb.len() % 4 == 0);
    let mats = g.json["materials"].as_array().unwrap();
    assert_eq!(mats[0]["extras"]["ShaderPackage"], "xivsim_generic");
}

#[test]
fn default_mode_keeps_the_model_size_and_adapts_the_skeleton() {
    let rf = ref_skel();
    let m = model_direct(true);
    let out = fit(&m, &rf, &Overrides::default()).unwrap();
    assert_eq!(out.report["mode"], "keep_proportions");
    // height of the result = height of the source times one documented uniform scale (1: not a PMX)
    let scale = out.report["normalisation"]["scale"].as_f64().unwrap();
    assert!((scale - 1.0).abs() < 1e-9, "{scale}");
    let (lo, hi) = out.source_positions.iter().flatten().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
    let (rlo, rhi) = out.meshes.iter().flat_map(|m| m.positions.iter()).fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
    assert!((hi - lo - (rhi - rlo)).abs() < 1e-9 && (rhi - rlo - out.report["normalisation"]["source_height_m"].as_f64().unwrap()).abs() < 2e-3);
    // vertices are exactly the source's (no deformation)
    for (m, s) in out.meshes.iter().zip(&out.source_positions) {
        assert_eq!(&m.positions, s);
    }
    // the skeleton keeps the race's names / hierarchy / rotations, only translations change
    let sk = out.skeleton.as_ref().expect("a skeleton in the default mode");
    assert_eq!(sk.local.len(), rf.bones.len());
    for (i, b) in rf.bones.iter().enumerate() {
        assert_eq!(sk.local[i].1, b.q, "{}", b.name);
        assert_eq!(sk.local[i].2, b.s, "{}", b.name);
    }
    // written: the marker joint is in the skin
    let w = xivsim_skinfit::export::build("BoxMan", &rf, &out.meshes, &m, None, Some(sk)).unwrap();
    let g = Gltf::parse(&w.glb, None).unwrap();
    assert!(g.nodes().iter().any(|n| n["name"] == xivsim_skinfit::export::KEEP_MARKER));
    assert_eq!(g.skins()[0]["joints"].as_array().unwrap().len(), rf.bones.len() + 1);
}

#[test]
fn only_the_arms_are_turned_and_feet_keep_the_models_orientation() {
    use xivsim_skinfit::fit::pose_corrected;
    for s in ["l_upper_arm", "r_hand", "l_shoulder", "l_index1"] {
        assert!(pose_corrected(s), "{s}");
    }
    for s in ["hips", "chest", "neck", "head", "l_upper_leg", "r_lower_leg", "l_foot", "r_toe"] {
        assert!(!pose_corrected(s), "{s}");
    }
    let rf = ref_skel();
    let out = fit(&model_direct(true), &rf, &Overrides::default()).unwrap();
    let feet = &out.report["feet"];
    for side in ["l", "r"] {
        let f = &feet[side];
        if f.is_null() {
            continue;
        }
        assert_eq!(f["angle_change_deg"].as_f64().unwrap(), 0.0, "{side}: foot angle");
        // the sole stays on the ground (source: lowest point at 0) and the rig's ankle is the model's
        assert!(f["sole_height_converted_m"].as_f64().unwrap().abs() < 1e-3, "{side}: sole");
        assert!((f["rig_ankle_height_m"].as_f64().unwrap() - f["source_ankle_height_m"].as_f64().unwrap()).abs() < 5e-3, "{side}: ankle height");
    }
    if !feet["ankle_gap_source_m"].is_null() {
        let (a, b) = (feet["ankle_gap_source_m"].as_f64().unwrap(), feet["ankle_gap_rig_m"].as_f64().unwrap());
        assert!((a - b).abs() < 5e-3, "ankle gap {a} / {b}");
    }
}

#[test]
fn weapon_joins_the_skin_as_a_weapon_skin_of_its_own() {
    use xivsim_skinfit::model::{AlphaMode, SrcMat, SrcMesh, SrcModel};
    use xivsim_skinfit::weapon::{prepare, WeaponOpts};
    let rf = ref_skel();
    let mut m = model_direct(true);
    let out = fit(&m, &rf, &Overrides::default()).unwrap();
    // a 1 x 6 x 1 bar with no skeleton: a weapon-mode input
    let mut bar = SrcMesh { name: "bar".into(), ..Default::default() };
    for &(x, y, z) in &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 6.0, 0.0), (0.0, 6.0, 1.0)] {
        bar.positions.push([x, y, z]);
        bar.normals.push([0.0, 0.0, 1.0]);
        bar.uvs.push([0.0, 0.0]);
        bar.joints.push([0; 4]);
        bar.weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    bar.indices = vec![0, 1, 2, 0, 2, 3];
    let w = SrcModel {
        meshes: vec![bar],
        materials: vec![SrcMat { name: "w".into(), base_color: [1.0; 4], base_image: None, normal_image: None, alpha: AlphaMode::Opaque, cutoff: 0.5, double_sided: false }],
        ..Default::default()
    };
    let part = prepare(&mut m, w, &WeaponOpts::new("bow.pmx".into()), 601, 1.6, 0.5).unwrap();
    let wr = xivsim_skinfit::export::build("BoxMan", &rf, &out.meshes, &m, Some(&part), None).unwrap();
    let g = Gltf::parse(&wr.glb, None).unwrap();
    assert_eq!(g.skins().len(), 2, "the weapon has a skin of its own");
    assert_eq!(g.skins()[1]["joints"].as_array().unwrap().len(), 1);
    let node = &g.nodes()[g.skins()[1]["joints"][0].as_u64().unwrap() as usize];
    assert_eq!(node["name"], "n_root_1");
    let weapon_node = g.nodes().iter().find(|n| n["skin"] == 1).expect("a mesh node on skin 1");
    assert_eq!(g.json["meshes"][weapon_node["mesh"].as_u64().unwrap() as usize]["name"], "w0601b0001_0");
    // the character is untouched: its bones are still the race's
    assert_eq!(RefSkel::from_gltf(&g).unwrap().bones.len(), rf.bones.len());
}

/// Optional: `SKINFIT_TEST_SKELETON=<player export .gltf>` fits the box-man onto a real race skeleton and writes the
/// control renders under the target directory. Skipped when the variable is not set.
#[test]
fn real_race_skeleton_smoke() {
    let Ok(p) = std::env::var("SKINFIT_TEST_SKELETON") else { return };
    let rf = RefSkel::load(std::path::Path::new(&p)).unwrap();
    let m = model_direct(true);
    let out = fit(&m, &rf, &Overrides::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&out.report["matched"]).unwrap());
    println!("{}", out.report["warnings"]);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("skinfit-real");
    std::fs::create_dir_all(&dir).unwrap();
    use xivsim_skinfit::render::*;
    let rest = vec![IDENT; rf.bones.len()];
    let pos: Vec<Vec<V3>> = out.meshes.iter().map(|m| m.positions.clone()).collect();
    render(&dir.join("front.png"), View::Front, &out.meshes, &pos, &m, &rf, &rest, &out.matched_ref, (420, 720)).unwrap();
    let pose = pose_matrices(&rf, POSE_ARMS_UP);
    let posed: Vec<Vec<V3>> = out.meshes.iter().map(|m| skinned(m, &pose)).collect();
    render(&dir.join("pose.png"), View::Front, &out.meshes, &posed, &m, &rf, &pose, &out.matched_ref, (420, 720)).unwrap();
}

/// `skinfit demo` writes a GLB, a VRM and a PMX that the readers accept and the fitter takes onto the skeleton.
#[test]
fn demo_character_reads_back_in_every_format() {
    let rf = ref_skel();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("skinfit-demo");
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["boxman.glb", "boxman.vrm", "boxman.pmx"] {
        let p = dir.join(f);
        xivsim_skinfit::demo::write(&p).unwrap();
        let m = xivsim_skinfit::load_model(&p).unwrap();
        assert_eq!(m.images.len(), 1, "{f}: the palette texture is read");
        let out = fit(&m, &rf, &Overrides::default()).unwrap();
        assert_eq!(out.report["unweighted_vertices"], 0, "{f}");
        assert!(out.meshes[0].positions.len() > 100, "{f}");
        let facing = out.report["normalisation"]["facing_deg"].as_f64().unwrap();
        assert!(facing.abs() < 1.0 || (facing.abs() - 180.0).abs() < 1.0, "{f}: {facing}");
    }
}

#[test]
fn renders_are_written() {
    use xivsim_skinfit::render::*;
    let rf = ref_skel();
    let m = model_direct(true);
    let out = fit(&m, &rf, &Overrides::default()).unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("skinfit-render");
    std::fs::create_dir_all(&dir).unwrap();
    let rest = vec![IDENT; rf.bones.len()];
    let pos: Vec<Vec<V3>> = out.meshes.iter().map(|m| m.positions.clone()).collect();
    let f = dir.join("front.png");
    render(&f, View::Front, &out.meshes, &pos, &m, &rf, &rest, &out.matched_ref, (210, 360)).unwrap();
    let img = image::open(&f).unwrap().to_rgba8();
    // some pixel differs from the background: the figure is drawn
    let bg = *img.get_pixel(1, 1);
    assert!(img.pixels().filter(|p| **p != bg).count() > 500);
    // a pose moves the hand
    let pose = pose_matrices(&rf, POSE_ARMS_UP);
    let posed = skinned(&out.meshes[0], &pose);
    assert!(dist(posed[0], out.meshes[0].positions[0]) >= 0.0);
    let moved = (0..posed.len()).filter(|&i| dist(posed[i], out.meshes[0].positions[i]) > 0.05).count();
    assert!(moved > 8, "the arm vertices move in the pose: {moved}");
}
