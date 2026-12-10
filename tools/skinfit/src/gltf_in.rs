//! glTF 2.0 / GLB / VRM reader: JSON + binary chunk, accessors, skins, materials, embedded or sibling images.

use crate::math::*;
use crate::model::*;
use serde_json::Value;
use std::path::Path;

pub struct Gltf {
    pub json: Value,
    pub bin: Vec<Vec<u8>>,
    pub dir: Option<std::path::PathBuf>,
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

impl Gltf {
    pub fn open(path: &Path) -> Result<Gltf, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut g = Gltf::parse(&bytes, path.parent())?;
        g.dir = path.parent().map(|p| p.to_path_buf());
        g.load_external()?;
        Ok(g)
    }

    pub fn parse(bytes: &[u8], dir: Option<&Path>) -> Result<Gltf, String> {
        let (json_bytes, glb_bin): (&[u8], Option<&[u8]>) = if bytes.starts_with(b"glTF") {
            let total = rd_u32(bytes, 8).ok_or("short glb")? as usize;
            let mut o = 12;
            let (mut j, mut b) = (None, None);
            while o + 8 <= total.min(bytes.len()) {
                let l = rd_u32(bytes, o).ok_or("bad chunk")? as usize;
                let t = rd_u32(bytes, o + 4).ok_or("bad chunk")?;
                let body = bytes.get(o + 8..o + 8 + l).ok_or("chunk past end")?;
                match t {
                    0x4E4F534A => j = Some(body),
                    0x004E4942 => b = b.or(Some(body)),
                    _ => {}
                }
                o += 8 + ((l + 3) & !3);
            }
            (j.ok_or("glb without JSON chunk")?, b)
        } else {
            (bytes, None)
        };
        let json: Value = serde_json::from_slice(json_bytes).map_err(|e| format!("glTF JSON: {e}"))?;
        let mut g = Gltf { json, bin: Vec::new(), dir: dir.map(|d| d.to_path_buf()) };
        if let Some(b) = glb_bin {
            g.bin.push(b.to_vec());
        }
        Ok(g)
    }

    pub fn load_external(&mut self) -> Result<(), String> {
        let bufs = self.json.get("buffers").and_then(Value::as_array).cloned().unwrap_or_default();
        for (i, b) in bufs.iter().enumerate() {
            if i == 0 && !self.bin.is_empty() {
                continue;
            }
            let uri = b.get("uri").and_then(Value::as_str).ok_or("buffer without uri and no GLB chunk")?;
            let data = self.read_uri(uri)?;
            while self.bin.len() < i {
                self.bin.push(Vec::new());
            }
            self.bin.push(data);
        }
        Ok(())
    }

    fn read_uri(&self, uri: &str) -> Result<Vec<u8>, String> {
        if let Some(rest) = uri.strip_prefix("data:") {
            let (_, data) = rest.split_once(',').ok_or("bad data uri")?;
            return b64(data).ok_or_else(|| "bad base64".to_string());
        }
        let raw = uri.as_bytes();
        let mut bytes = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = |k: usize| raw.get(k).and_then(|c| (*c as char).to_digit(16));
            if raw[i] == b'%' {
                if let (Some(a), Some(b)) = (hex(i + 1), hex(i + 2)) {
                    bytes.push((a * 16 + b) as u8);
                    i += 3;
                    continue;
                }
            }
            bytes.push(raw[i]);
            i += 1;
        }
        let dec = String::from_utf8_lossy(&bytes).into_owned();
        let p = self.dir.clone().unwrap_or_default().join(dec);
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    fn arr(&self, k: &str) -> &[Value] {
        self.json.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }

    fn view(&self, i: usize) -> Result<(&[u8], usize), String> {
        let v = self.arr("bufferViews").get(i).ok_or("bad bufferView")?;
        let buf = v.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
        let off = v.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let len = v.get("byteLength").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = v.get("byteStride").and_then(Value::as_u64).unwrap_or(0) as usize;
        let b = self.bin.get(buf).ok_or("missing buffer")?;
        Ok((b.get(off..off + len).ok_or("bufferView past buffer end")?, stride))
    }

    /// Accessor as `count` rows of `ncomp` f64 (normalized integers are mapped to 0..1 / -1..1).
    pub fn accessor(&self, i: usize) -> Result<(Vec<f64>, usize), String> {
        let a = self.arr("accessors").get(i).ok_or("bad accessor")?;
        let count = a.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let ct = a.get("componentType").and_then(Value::as_u64).unwrap_or(5126);
        let norm = a.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let ncomp = match a.get("type").and_then(Value::as_str).unwrap_or("SCALAR") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" | "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            t => return Err(format!("accessor type {t}")),
        };
        let csize = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let mut out = vec![0.0; count * ncomp];
        let Some(bv) = a.get("bufferView").and_then(Value::as_u64) else { return Ok((out, ncomp)) };
        if a.get("sparse").is_some() {
            return Err("sparse accessors are not supported".into());
        }
        let (data, stride) = self.view(bv as usize)?;
        let base = a.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = if stride == 0 { csize * ncomp } else { stride };
        for e in 0..count {
            for c in 0..ncomp {
                let o = base + e * stride + c * csize;
                let s = data.get(o..o + csize).ok_or("accessor past bufferView end")?;
                let v = match ct {
                    5120 => {
                        let x = s[0] as i8 as f64;
                        if norm { (x / 127.0).max(-1.0) } else { x }
                    }
                    5121 => {
                        let x = s[0] as f64;
                        if norm { x / 255.0 } else { x }
                    }
                    5122 => {
                        let x = i16::from_le_bytes([s[0], s[1]]) as f64;
                        if norm { (x / 32767.0).max(-1.0) } else { x }
                    }
                    5123 => {
                        let x = u16::from_le_bytes([s[0], s[1]]) as f64;
                        if norm { x / 65535.0 } else { x }
                    }
                    5125 => u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
                    _ => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
                };
                out[e * ncomp + c] = v;
            }
        }
        Ok((out, ncomp))
    }

    fn node_local(n: &Value) -> M4 {
        if let Some(m) = n.get("matrix").and_then(Value::as_array).filter(|m| m.len() == 16) {
            let f: Vec<f64> = m.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            let mut r = IDENT;
            for c in 0..4 {
                for rr in 0..4 {
                    r[rr][c] = f[c * 4 + rr];
                }
            }
            return r;
        }
        let v = |k: &str, d: &[f64]| -> Vec<f64> {
            n.get(k).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).filter(|a: &Vec<f64>| a.len() == d.len()).unwrap_or_else(|| d.to_vec())
        };
        let t = v("translation", &[0.0, 0.0, 0.0]);
        let q = v("rotation", &[0.0, 0.0, 0.0, 1.0]);
        let s = v("scale", &[1.0, 1.0, 1.0]);
        trs([t[0], t[1], t[2]], [q[0], q[1], q[2], q[3]], [s[0], s[1], s[2]])
    }

    /// World matrix and parent of every node.
    pub fn node_worlds(&self) -> (Vec<M4>, Vec<Option<usize>>) {
        let nodes = self.arr("nodes");
        let mut parent = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for c in n.get("children").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
                if let Some(p) = parent.get_mut(c as usize) {
                    *p = Some(i);
                }
            }
        }
        let mut world: Vec<Option<M4>> = vec![None; nodes.len()];
        fn go(i: usize, nodes: &[Value], parent: &[Option<usize>], world: &mut Vec<Option<M4>>, depth: usize) -> M4 {
            if let Some(w) = world[i] {
                return w;
            }
            let local = Gltf::node_local(&nodes[i]);
            let w = match parent[i] {
                Some(p) if depth < 512 => mul(&go(p, nodes, parent, world, depth + 1), &local),
                _ => local,
            };
            world[i] = Some(w);
            w
        }
        let out: Vec<M4> = (0..nodes.len()).map(|i| go(i, nodes, &parent, &mut world, 0)).collect();
        (out, parent)
    }

    pub fn node_name(&self, i: usize) -> String {
        self.arr("nodes").get(i).and_then(|n| n.get("name")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("node{i}"))
    }

    pub fn skins(&self) -> &[Value] {
        self.arr("skins")
    }
    pub fn nodes(&self) -> &[Value] {
        self.arr("nodes")
    }

    fn image(&self, i: usize) -> Result<image::RgbaImage, String> {
        let im = self.arr("images").get(i).ok_or("bad image index")?;
        let bytes = if let Some(bv) = im.get("bufferView").and_then(Value::as_u64) {
            self.view(bv as usize)?.0.to_vec()
        } else {
            self.read_uri(im.get("uri").and_then(Value::as_str).ok_or("image without source")?)?
        };
        Ok(image::load_from_memory(&bytes).map_err(|e| format!("image {i}: {e}"))?.to_rgba8())
    }

    /// VRM humanoid: node index -> slot id (VRM 0.x and 1.0 layouts).
    fn humanoid(&self) -> std::collections::HashMap<usize, String> {
        let mut m = std::collections::HashMap::new();
        let ext = self.json.get("extensions");
        if let Some(hb) = ext.and_then(|e| e.get("VRM")).and_then(|v| v.get("humanoid")).and_then(|h| h.get("humanBones")).and_then(Value::as_array) {
            for b in hb {
                if let (Some(n), Some(node)) = (b.get("bone").and_then(Value::as_str), b.get("node").and_then(Value::as_u64)) {
                    if let Some(s) = crate::names::vrm_slot(n) {
                        m.insert(node as usize, s);
                    }
                }
            }
        }
        if let Some(hb) = ext.and_then(|e| e.get("VRMC_vrm")).and_then(|v| v.get("humanoid")).and_then(|h| h.get("humanBones")).and_then(Value::as_object) {
            for (n, b) in hb {
                if let (Some(node), Some(s)) = (b.get("node").and_then(Value::as_u64), crate::names::vrm_slot(n)) {
                    m.insert(node as usize, s);
                }
            }
        }
        m
    }
}

fn alpha_of(s: &str) -> AlphaMode {
    match s {
        "MASK" => AlphaMode::Mask,
        "BLEND" => AlphaMode::Blend,
        _ => AlphaMode::Opaque,
    }
}

pub fn load(path: &Path) -> Result<SrcModel, String> {
    let g = Gltf::open(path)?;
    from_gltf(&g, path.file_stem().and_then(|s| s.to_str()).unwrap_or("model"))
}

pub fn from_gltf(g: &Gltf, name: &str) -> Result<SrcModel, String> {
    let mut model = SrcModel { name: name.to_string(), kind: "glTF".into(), ..Default::default() };
    let (world, parent) = g.node_worlds();
    let hum = g.humanoid();
    if !hum.is_empty() {
        model.kind = "VRM".into();
    }
    // bones: every joint of every skin, plus the nodes the VRM humanoid names
    let mut is_bone = vec![false; world.len()];
    let mut ibm_of: std::collections::HashMap<usize, M4> = Default::default();
    for s in g.skins() {
        let joints: Vec<usize> = s.get("joints").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect()).unwrap_or_default();
        let ibm = s.get("inverseBindMatrices").and_then(Value::as_u64).and_then(|a| g.accessor(a as usize).ok());
        for (k, &j) in joints.iter().enumerate() {
            if j >= is_bone.len() {
                continue;
            }
            is_bone[j] = true;
            if let Some((f, 16)) = &ibm {
                if let Some(c) = f.get(k * 16..k * 16 + 16) {
                    let mut m = IDENT;
                    for col in 0..4 {
                        for r in 0..4 {
                            m[r][col] = c[col * 4 + r];
                        }
                    }
                    ibm_of.entry(j).or_insert(inv_affine(&m));
                }
            }
        }
    }
    for &n in hum.keys() {
        if n < is_bone.len() {
            is_bone[n] = true;
        }
    }
    let mut bone_of_node: std::collections::HashMap<usize, usize> = Default::default();
    for n in 0..world.len() {
        if is_bone[n] {
            bone_of_node.insert(n, model.bones.len());
            model.bones.push(SrcBone { name: g.node_name(n), alt: None, parent: None, head: ibm_of.get(&n).map(translation).unwrap_or_else(|| translation(&world[n])), humanoid: hum.get(&n).cloned() });
        }
    }
    for n in 0..world.len() {
        if !is_bone[n] {
            continue;
        }
        let mut p = parent[n];
        while let Some(pi) = p {
            if let Some(&b) = bone_of_node.get(&pi) {
                let me = bone_of_node[&n];
                model.bones[me].parent = Some(b);
                break;
            }
            p = parent[pi];
        }
    }
    // materials
    let tex_image = |t: &Value| -> Option<usize> {
        let ti = t.get("index").and_then(Value::as_u64)? as usize;
        g.arr("textures").get(ti).and_then(|x| x.get("source")).and_then(Value::as_u64).map(|x| x as usize)
    };
    let mut img_slot: std::collections::HashMap<usize, usize> = Default::default();
    let mut take_image = |model: &mut SrcModel, src: usize| -> Option<usize> {
        if let Some(&s) = img_slot.get(&src) {
            return Some(s);
        }
        match g.image(src) {
            Ok(im) => {
                model.images.push(im);
                img_slot.insert(src, model.images.len() - 1);
                Some(model.images.len() - 1)
            }
            Err(e) => {
                model.warnings.push(e);
                None
            }
        }
    };
    for (i, m) in g.arr("materials").iter().enumerate() {
        let pbr = m.get("pbrMetallicRoughness");
        let bc: Vec<f64> = pbr.and_then(|p| p.get("baseColorFactor")).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(1.0)).collect()).unwrap_or_default();
        let base = pbr.and_then(|p| p.get("baseColorTexture")).and_then(tex_image).and_then(|s| take_image(&mut model, s));
        let normal = m.get("normalTexture").and_then(tex_image).and_then(|s| take_image(&mut model, s));
        let mut alpha = alpha_of(m.get("alphaMode").and_then(Value::as_str).unwrap_or("OPAQUE"));
        if alpha == AlphaMode::Blend {
            // VRM exports mark many opaque layers BLEND; a fully opaque texture and factor is drawn opaque
            let opaque_tex = base.map(|b| !image_has_alpha(&model.images[b])).unwrap_or(true);
            if opaque_tex && bc.get(3).copied().unwrap_or(1.0) > 0.99 {
                alpha = AlphaMode::Opaque;
            }
        }
        model.materials.push(SrcMat {
            name: m.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("material{i}")),
            base_color: [bc.first().copied().unwrap_or(1.0), bc.get(1).copied().unwrap_or(1.0), bc.get(2).copied().unwrap_or(1.0), bc.get(3).copied().unwrap_or(1.0)],
            base_image: base,
            normal_image: normal,
            alpha,
            cutoff: m.get("alphaCutoff").and_then(Value::as_f64).unwrap_or(0.5),
            double_sided: m.get("doubleSided").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    // meshes
    let skin_joints = |s: usize| -> Vec<usize> { g.skins().get(s).and_then(|s| s.get("joints")).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect()).unwrap_or_default() };
    for (ni, node) in g.nodes().iter().enumerate() {
        let Some(mi) = node.get("mesh").and_then(Value::as_u64) else { continue };
        let skin = node.get("skin").and_then(Value::as_u64).map(|s| skin_joints(s as usize));
        let mesh = g.arr("meshes").get(mi as usize).ok_or("bad mesh index")?;
        let mname = mesh.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| g.node_name(ni));
        // an unskinned mesh follows the nearest bone ancestor of its node, else the first bone
        let mut rigid_bone = None;
        let mut p = Some(ni);
        while let Some(x) = p {
            if let Some(&b) = bone_of_node.get(&x) {
                rigid_bone = Some(b);
                break;
            }
            p = parent[x];
        }
        for (pi, prim) in mesh.get("primitives").and_then(Value::as_array).into_iter().flatten().enumerate() {
            if prim.get("mode").and_then(Value::as_u64).unwrap_or(4) != 4 {
                continue;
            }
            let at = |k: &str| prim.get("attributes").and_then(|a| a.get(k)).and_then(Value::as_u64).map(|x| x as usize);
            let Some(pa) = at("POSITION") else { continue };
            let (pos, _) = g.accessor(pa)?;
            let n = pos.len() / 3;
            let skinned = skin.is_some() && at("JOINTS_0").is_some() && at("WEIGHTS_0").is_some();
            let to_model = if skinned { IDENT } else { world[ni] };
            let mut sm = SrcMesh { name: if mesh.get("primitives").and_then(Value::as_array).map_or(1, Vec::len) > 1 { format!("{mname}_{pi}") } else { mname.clone() }, ..Default::default() };
            sm.positions = (0..n).map(|i| point(&to_model, [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]])).collect();
            sm.normals = match at("NORMAL").map(|a| g.accessor(a)) {
                Some(Ok((f, 3))) if f.len() == n * 3 => (0..n).map(|i| norm(dir(&to_model, [f[i * 3], f[i * 3 + 1], f[i * 3 + 2]]))).collect(),
                _ => Vec::new(),
            };
            sm.uvs = match at("TEXCOORD_0").map(|a| g.accessor(a)) {
                Some(Ok((f, 2))) if f.len() == n * 2 => (0..n).map(|i| [f[i * 2], f[i * 2 + 1]]).collect(),
                _ => vec![[0.0, 0.0]; n],
            };
            sm.joints = vec![[0; 4]; n];
            sm.weights = vec![[0.0; 4]; n];
            if skinned {
                let sj = skin.clone().unwrap_or_default();
                let (j, _) = g.accessor(at("JOINTS_0").unwrap_or(0))?;
                let (w, _) = g.accessor(at("WEIGHTS_0").unwrap_or(0))?;
                for i in 0..n {
                    for k in 0..4 {
                        let node_idx = sj.get(j[i * 4 + k] as usize).copied().unwrap_or(usize::MAX);
                        if let Some(&b) = bone_of_node.get(&node_idx) {
                            sm.joints[i][k] = b;
                            sm.weights[i][k] = w[i * 4 + k];
                        }
                    }
                }
            } else if let Some(b) = rigid_bone.or(if model.bones.is_empty() { None } else { Some(0) }) {
                for i in 0..n {
                    sm.joints[i][0] = b;
                    sm.weights[i][0] = 1.0;
                }
                model.warnings.push(format!("mesh {}: not skinned, attached rigidly to bone {}", sm.name, model.bones[b].name));
            }
            sm.indices = match prim.get("indices").and_then(Value::as_u64) {
                Some(a) => g.accessor(a as usize)?.0.into_iter().map(|x| x as u32).collect(),
                None => (0..n as u32).collect(),
            };
            sm.material = prim.get("material").and_then(Value::as_u64).map(|x| x as usize).unwrap_or(usize::MAX);
            model.meshes.push(sm);
        }
    }
    if model.bones.is_empty() {
        return Err("the file has no skin / joints: nothing to fit a skeleton onto".into());
    }
    Ok(model)
}
