//! `skinfit demo`: a procedural box-man (MMD-style bone names, A-pose, one coloured palette texture) written as GLB, VRM or
//! PMX. It is the stand-in input when no real third-party model is at hand: the whole chain (read, fit, export, load in
//! the simulator) can be run and looked at with it. Nothing here comes from a game or from a third party.

use crate::math::V3;
use crate::model::*;
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use std::path::Path;

struct B {
    jp: &'static str,
    en: String,
    vrm: Option<&'static str>,
    parent: Option<usize>,
    pos: V3,
}

/// Bones in A-pose, canonical frame (faces +Z, the model's left on +X), a little smaller than the game's races.
fn spec() -> Vec<B> {
    let mut v: Vec<B> = Vec::new();
    let add = |jp: &'static str, en: &str, vrm: Option<&'static str>, parent: Option<&str>, pos: V3, v: &mut Vec<B>| {
        let pi = parent.map(|x| v.iter().position(|y| y.jp == x).unwrap());
        v.push(B { jp, en: en.into(), vrm, parent: pi, pos });
    };
    add("センター", "center", None, None, [0.0, 0.75, 0.0], &mut v);
    add("下半身", "lower body", Some("hips"), Some("センター"), [0.0, 0.75, 0.0], &mut v);
    add("上半身", "upper body", Some("spine"), Some("センター"), [0.0, 0.75, 0.0], &mut v);
    add("上半身2", "upper body2", Some("chest"), Some("上半身"), [0.0, 0.92, 0.0], &mut v);
    add("首", "neck", Some("neck"), Some("上半身2"), [0.0, 1.12, 0.0], &mut v);
    add("頭", "head", Some("head"), Some("首"), [0.0, 1.22, 0.0], &mut v);
    add("髪", "hair", None, Some("頭"), [0.0, 1.36, -0.02], &mut v);
    for (right, sd) in [(false, "左"), (true, "右")] {
        let x = if right { -1.0 } else { 1.0 };
        let s = if right { "r" } else { "l" };
        let k = |a: &'static str, b: &'static str| -> &'static str { if right { b } else { a } };
        let (dx, dy) = (0.8, -0.6);
        let sh = [0.05 * x, 1.07, 0.0];
        let ua = [0.15 * x, 1.07, 0.0];
        let el = [ua[0] + dx * 0.27 * x, ua[1] + dy * 0.27, 0.0];
        let wr = [el[0] + dx * 0.25 * x, el[1] + dy * 0.25, 0.0];
        let fi = [wr[0] + dx * 0.07 * x, wr[1] + dy * 0.07, 0.0];
        let (shoulder, arm, elbow, wrist, finger, leg, knee, ankle, toe) = if right {
            ("右肩", "右腕", "右ひじ", "右手首", "右中指１", "右足", "右ひざ", "右足首", "右足先EX")
        } else {
            ("左肩", "左腕", "左ひじ", "左手首", "左中指１", "左足", "左ひざ", "左足首", "左足先EX")
        };
        let _ = sd;
        add(shoulder, &format!("shoulder_{s}"), Some(k("leftShoulder", "rightShoulder")), Some("上半身2"), sh, &mut v);
        add(arm, &format!("arm_{s}"), Some(k("leftUpperArm", "rightUpperArm")), Some(shoulder), ua, &mut v);
        add(elbow, &format!("elbow_{s}"), Some(k("leftLowerArm", "rightLowerArm")), Some(arm), el, &mut v);
        add(wrist, &format!("wrist_{s}"), Some(k("leftHand", "rightHand")), Some(elbow), wr, &mut v);
        add(finger, &format!("middle1_{s}"), Some(k("leftMiddleProximal", "rightMiddleProximal")), Some(wrist), fi, &mut v);
        add(leg, &format!("leg_{s}"), Some(k("leftUpperLeg", "rightUpperLeg")), Some("下半身"), [0.08 * x, 0.75, 0.0], &mut v);
        add(knee, &format!("knee_{s}"), Some(k("leftLowerLeg", "rightLowerLeg")), Some(leg), [0.08 * x, 0.42, 0.0], &mut v);
        add(ankle, &format!("ankle_{s}"), Some(k("leftFoot", "rightFoot")), Some(knee), [0.08 * x, 0.07, 0.0], &mut v);
        add(toe, &format!("toe_{s}"), Some(k("leftToes", "rightToes")), Some(ankle), [0.08 * x, 0.02, 0.1], &mut v);
    }
    v
}

/// Palette cell (0..8) of a bone: skin, shirt, trousers, hair, boots, sleeve, glove, belt.
fn cell(jp: &str) -> usize {
    match jp {
        "頭" | "首" => 0,
        "髪" => 3,
        "上半身" | "上半身2" => 1,
        "下半身" | "左足" | "右足" | "左ひざ" | "右ひざ" => 2,
        "左足首" | "右足首" | "左足先EX" | "右足先EX" => 4,
        "左肩" | "右肩" | "左腕" | "右腕" | "左ひじ" | "右ひじ" => 5,
        "左手首" | "右手首" | "左中指１" | "右中指１" => 6,
        _ => 7,
    }
}

/// Half size of the box of a bone around its head-to-child segment.
fn margin(jp: &str) -> V3 {
    match jp {
        "頭" => [0.085, 0.0, 0.085],
        "髪" => [0.09, 0.03, 0.09],
        "首" => [0.035, 0.0, 0.035],
        "上半身" | "上半身2" => [0.14, 0.0, 0.08],
        "下半身" => [0.13, 0.0, 0.08],
        "左足先EX" | "右足先EX" => [0.045, 0.03, 0.0],
        "左中指１" | "右中指１" => [0.03, 0.03, 0.03],
        _ => [0.045, 0.045, 0.045],
    }
}

struct Verts {
    pos: Vec<V3>,
    nor: Vec<V3>,
    uv: Vec<[f64; 2]>,
    bone: Vec<usize>,
    idx: Vec<u32>,
}

/// One box per bone, towards its first child (or a short stub), 24 vertices each (flat normals), outward counter-clockwise.
fn boxes(s: &[B]) -> Verts {
    let mut o = Verts { pos: vec![], nor: vec![], uv: vec![], bone: vec![], idx: vec![] };
    for (i, b) in s.iter().enumerate() {
        if b.jp == "センター" {
            continue;
        }
        let tail = s.iter().find(|c| c.parent == Some(i)).map(|c| c.pos).unwrap_or([b.pos[0], b.pos[1] + 0.06, b.pos[2]]);
        let m = margin(b.jp);
        let lo: V3 = std::array::from_fn(|k| b.pos[k].min(tail[k]) - m[k]);
        let hi: V3 = std::array::from_fn(|k| b.pos[k].max(tail[k]) + m[k]);
        let u = [(cell(b.jp) as f64 + 0.5) / 8.0, 0.5];
        for a in 0..3 {
            for sign in [1.0f64, -1.0] {
                let (ua, va) = ((a + 1) % 3, (a + 2) % 3);
                let at = if sign > 0.0 { hi[a] } else { lo[a] };
                let corner = |cu: f64, cv: f64| -> V3 {
                    let mut p = [0.0; 3];
                    p[a] = at;
                    p[ua] = if cu > 0.0 { hi[ua] } else { lo[ua] };
                    p[va] = if cv > 0.0 { hi[va] } else { lo[va] };
                    p
                };
                let mut c = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
                if sign < 0.0 {
                    c.reverse();
                }
                let base = o.pos.len() as u32;
                let mut n = [0.0; 3];
                n[a] = sign;
                for p in c {
                    o.pos.push(p);
                    o.nor.push(n);
                    o.uv.push(u);
                    o.bone.push(i);
                }
                o.idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
    }
    o
}

fn palette() -> RgbaImage {
    // skin, shirt, trousers, hair, boots, sleeve, glove, belt (sRGB)
    let c: [[u8; 3]; 8] = [[236, 188, 150], [40, 90, 200], [60, 60, 70], [120, 60, 30], [30, 30, 30], [220, 190, 40], [240, 240, 240], [180, 40, 40]];
    RgbaImage::from_fn(64, 8, |x, _| {
        let k = c[(x / 8) as usize];
        Rgba([k[0], k[1], k[2], 255])
    })
}

/// The source model as the readers would give it (also what `skinfit demo` writes to disk).
pub fn model() -> SrcModel {
    let s = spec();
    let v = boxes(&s);
    let mut m = SrcModel { name: "boxman".into(), kind: "demo".into(), ..Default::default() };
    m.bones = s.iter().map(|b| SrcBone { name: b.jp.into(), alt: Some(b.en.clone()), parent: b.parent, head: b.pos, humanoid: None }).collect();
    m.images.push(palette());
    m.materials.push(SrcMat { name: "palette".into(), base_color: [1.0; 4], base_image: Some(0), normal_image: None, alpha: AlphaMode::Opaque, cutoff: 0.5, double_sided: false });
    let n = v.pos.len();
    m.meshes.push(SrcMesh { name: "body".into(), uvs: v.uv, joints: v.bone.iter().map(|b| [*b, 0, 0, 0]).collect(), weights: vec![[1.0, 0.0, 0.0, 0.0]; n], positions: v.pos, normals: v.nor, indices: v.idx, material: 0 });
    m
}

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).expect("png encoding in memory");
    out
}

/// GLB (`vrm == false`: opaque joint names, no extension) or VRM 1.0 (`J_nnn` names + the humanoid map). Bind pose = A-pose.
pub fn glb(vrm: bool) -> Vec<u8> {
    let s = spec();
    let v = boxes(&s);
    let n = v.pos.len();
    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut push = |data: Vec<u8>, bin: &mut Vec<u8>| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": data.len()}));
        bin.extend(data);
        views.len() - 1
    };
    let f = |it: &mut dyn Iterator<Item = f64>| -> Vec<u8> { it.flat_map(|x| (x as f32).to_le_bytes()).collect() };
    let pos_v = push(f(&mut v.pos.iter().flat_map(|p| p.iter().copied())), &mut bin);
    let nor_v = push(f(&mut v.nor.iter().flat_map(|p| p.iter().copied())), &mut bin);
    let uv_v = push(f(&mut v.uv.iter().flat_map(|p| p.iter().copied())), &mut bin);
    let j_v = push(v.bone.iter().flat_map(|b| [*b as u16, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes)).collect(), &mut bin);
    let w_v = push((0..n).flat_map(|_| [1.0f32, 0.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes)).collect(), &mut bin);
    let i_v = push(v.idx.iter().flat_map(|i| i.to_le_bytes()).collect(), &mut bin);
    let ibm: Vec<f32> = s.iter().flat_map(|b| [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -b.pos[0] as f32, -b.pos[1] as f32, -b.pos[2] as f32, 1.0]).collect();
    let ibm_v = push(ibm.iter().flat_map(|x| x.to_le_bytes()).collect(), &mut bin);
    let img_v = push(png_bytes(&palette()), &mut bin);
    let mut nodes: Vec<Value> = s
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let pw = b.parent.map(|p| s[p].pos).unwrap_or([0.0; 3]);
            let kids: Vec<usize> = s.iter().enumerate().filter(|(_, c)| c.parent == Some(i)).map(|(k, _)| k).collect();
            let name = if vrm { format!("J_{i:03}") } else { b.jp.to_string() };
            let mut o = json!({"name": name, "translation": [b.pos[0] - pw[0], b.pos[1] - pw[1], b.pos[2] - pw[2]]});
            if !kids.is_empty() {
                o["children"] = json!(kids);
            }
            o
        })
        .collect();
    nodes.push(json!({"name": "Body", "mesh": 0, "skin": 0}));
    let lo: Vec<f32> = (0..3).map(|k| v.pos.iter().map(|p| p[k] as f32).fold(f32::MAX, f32::min)).collect();
    let hi: Vec<f32> = (0..3).map(|k| v.pos.iter().map(|p| p[k] as f32).fold(f32::MIN, f32::max)).collect();
    let mut root = json!({
        "asset": {"version": "2.0", "generator": "xivsim-skinfit demo"},
        "scene": 0, "scenes": [{"nodes": [0, s.len()]}],
        "nodes": nodes,
        "skins": [{"joints": (0..s.len()).collect::<Vec<_>>(), "inverseBindMatrices": 6, "skeleton": 0}],
        "meshes": [{"name": "body", "primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 3, "WEIGHTS_0": 4}, "indices": 5, "material": 0}]}],
        "materials": [{"name": "palette", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 1.0}}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": img_v, "mimeType": "image/png"}],
        "accessors": [
            {"bufferView": pos_v, "componentType": 5126, "count": n, "type": "VEC3", "min": lo, "max": hi},
            {"bufferView": nor_v, "componentType": 5126, "count": n, "type": "VEC3"},
            {"bufferView": uv_v, "componentType": 5126, "count": n, "type": "VEC2"},
            {"bufferView": j_v, "componentType": 5123, "count": n, "type": "VEC4"},
            {"bufferView": w_v, "componentType": 5126, "count": n, "type": "VEC4"},
            {"bufferView": i_v, "componentType": 5125, "count": v.idx.len(), "type": "SCALAR"},
            {"bufferView": ibm_v, "componentType": 5126, "count": s.len(), "type": "MAT4"}],
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len() + (4 - bin.len() % 4) % 4}],
    });
    if vrm {
        let human: serde_json::Map<String, Value> = s.iter().enumerate().filter_map(|(i, b)| b.vrm.map(|n| (n.to_string(), json!({"node": i})))).collect();
        root["extensionsUsed"] = json!(["VRMC_vrm"]);
        root["extensions"] = json!({"VRMC_vrm": {"specVersion": "1.0", "humanoid": {"humanBones": human}}});
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let mut js = serde_json::to_vec(&root).expect("json");
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&js);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

/// PMX 2.0 bytes (UTF-16 names, left-handed, the palette as `boxman_palette.png` next to the file).
pub fn pmx() -> Vec<u8> {
    pmx_with_alpha(1.0)
}

/// Same bytes with the diffuse alpha of the one material set (0 = a material MMD only shows through a morph).
pub fn pmx_with_alpha(alpha: f32) -> Vec<u8> {
    let s = spec();
    let v = boxes(&s);
    let mut o: Vec<u8> = b"PMX ".to_vec();
    o.extend(2.0f32.to_le_bytes());
    o.push(8);
    o.extend([0u8, 0, 4, 1, 1, 2, 1, 1]); // UTF-16, no extra UV, vertex index 4, texture 1, material 1, bone 2, morph 1, rigid 1
    let text = |o: &mut Vec<u8>, t: &str| {
        let u: Vec<u8> = t.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        o.extend((u.len() as i32).to_le_bytes());
        o.extend(u);
    };
    for t in ["ボックスマン", "boxman", "", ""] {
        text(&mut o, t);
    }
    o.extend((v.pos.len() as i32).to_le_bytes());
    for i in 0..v.pos.len() {
        for x in [v.pos[i][0], v.pos[i][1], -v.pos[i][2], v.nor[i][0], v.nor[i][1], -v.nor[i][2], v.uv[i][0], v.uv[i][1]] {
            o.extend((x as f32).to_le_bytes());
        }
        o.push(0); // BDEF1
        o.extend((v.bone[i] as i16).to_le_bytes());
        o.extend(1.0f32.to_le_bytes()); // edge scale
    }
    o.extend((v.idx.len() as i32).to_le_bytes());
    for t in v.idx.chunks(3) {
        for k in [t[0], t[2], t[1]] {
            o.extend(k.to_le_bytes());
        }
    }
    o.extend(1i32.to_le_bytes());
    text(&mut o, "boxman_palette.png");
    o.extend(1i32.to_le_bytes()); // one material
    text(&mut o, "palette");
    text(&mut o, "palette");
    for x in [1.0f32, 1.0, 1.0, alpha, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5] {
        o.extend(x.to_le_bytes());
    }
    o.push(0); // flags: single sided
    o.extend([0u8; 20]); // edge colour and size
    o.push(0); // texture 0
    o.push(0xFF); // sphere -1
    o.push(0); // sphere mode
    o.push(1); // shared toon
    o.push(0); // toon index
    text(&mut o, "");
    o.extend((v.idx.len() as i32).to_le_bytes());
    o.extend((s.len() as i32).to_le_bytes());
    for b in &s {
        text(&mut o, b.jp);
        text(&mut o, &b.en);
        for x in [b.pos[0], b.pos[1], -b.pos[2]] {
            o.extend((x as f32).to_le_bytes());
        }
        o.extend((b.parent.map(|p| p as i16).unwrap_or(-1)).to_le_bytes());
        o.extend(0i32.to_le_bytes());
        o.extend(0x0001u16.to_le_bytes());
        o.extend(0xFFFFu16.to_le_bytes()); // tail bone -1
    }
    o
}

/// Writes the demo character; the format follows the extension (`.glb`, `.vrm`, `.pmx`; PMX also writes its palette PNG).
pub fn write(path: &Path) -> Result<(), String> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let bytes = match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("glb") => glb(false),
        Some("vrm") => glb(true),
        Some("pmx") => {
            let png = path.with_file_name("boxman_palette.png");
            std::fs::write(&png, png_bytes(&palette())).map_err(|e| format!("{}: {e}", png.display()))?;
            pmx()
        }
        other => return Err(format!("demo: unsupported output {other:?}: use .glb, .vrm or .pmx")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}
