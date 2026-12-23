//! Players: the Meddle exports as they are (`packs/common/players/<role>/`): geometry from the glTF (bind pose, model
//! space, bones kept for skinning), material parameters from the glTF material `extras` (shader package, keys,
//! constants by name, customize colours, texture cache paths) and the colour tables from the blob (the game's live,
//! already dyed tables, model_port/20 §1), textures from `cache/*.png` (raw texel values).
//!
//! Which pixel formula: `ref/model_port/20_player_skin_hair_iris.md` §2-§6 and the choices `build_player.py` made when
//! it baked them (here they run in `xiv_model.wesl` instead): skin (body / face / fur by `GetMaterialValue`), hair
//! (`GetSubColor` Hair = PS 1, Face = PS 7), iris, tattoo (blended layer, hidden when empty), occlusion (not drawn),
//! character / characterlegacy (set A / B by the presence of a diffuse texture; character.shpk = Dawntrail shader not
//! read: OPEN), charactertransparency / characterglass (set A + alpha = normal.b; glass: OPEN).

use std::collections::BTreeMap;

use bevy::math::{Mat4, Quat, Vec3, Vec4};
use serde_json::Value;
use xivsim_xivformats::gltf::Gltf;
use xivsim_xivformats::meddle::{floats, BlobCharacter, BlobMaterial};

use super::cpu::{CpuJoint, CpuMaterial, CpuMesh, CpuModel, CpuTexture};
use super::load::{FileReader, PlayerSpec};
use super::material::{AlphaKind, ShaderKind, XivMaterialUniform};

/// Decodes a PNG of the Meddle cache to RGBA8 (8-bit; 16-bit channels stripped, grey / RGB expanded).
pub fn decode_png(path: &str, bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().map_err(|e| format!("{path}: {e}"))?;
    let size = r.output_buffer_size().ok_or_else(|| format!("{path}: image too large"))?;
    let mut buf = vec![0u8; size];
    let info = r.next_frame(&mut buf).map_err(|e| format!("{path}: {e}"))?;
    let (w, h) = (info.width, info.height);
    let n = (w * h) as usize;
    let out = match info.color_type {
        png::ColorType::Rgba => {
            buf.truncate(n * 4);
            buf
        }
        png::ColorType::Rgb => buf[..n * 3].chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..n * 2].chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => buf[..n].iter().flat_map(|&c| [c, c, c, 255]).collect(),
        png::ColorType::Indexed => return Err(format!("{path}: indexed PNG after EXPAND")),
    };
    Ok((w, h, out))
}

/// Same texels as [`decode_png`], decoded a few rows at a time with the thread given back between slices (web build,
/// `slicer` on): one 2048 x 2048 PNG is 60-100 ms of wasm, which the page cannot spare in one piece. The buffer has the
/// capacity of the whole mip chain (`CpuTexture::into_image` then moves nothing). Interlaced files and the native build
/// go through [`decode_png`].
pub async fn decode_png_sliced(path: &str, bytes: &[u8], slicer: &mut super::load::Slicer) -> Result<(u32, u32, Vec<u8>), String> {
    if !slicer.on() {
        return decode_png(path, bytes);
    }
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().map_err(|e| format!("{path}: {e}"))?;
    if r.info().interlaced {
        return decode_png(path, bytes);
    }
    let (w, h) = (r.info().width, r.info().height);
    let n = w as usize;
    let (ct, _) = r.output_color_type();
    let mut out: Vec<u8> = Vec::with_capacity(n * h as usize * 16 / 3 + 64);
    let mut rows = 0u32;
    while let Some(row) = r.next_row().map_err(|e| format!("{path}: {e}"))? {
        let d = row.data();
        let bad = || format!("{path}: short PNG row");
        match ct {
            png::ColorType::Rgba => out.extend_from_slice(d.get(..n * 4).ok_or_else(bad)?),
            png::ColorType::Rgb => out.extend(d.get(..n * 3).ok_or_else(bad)?.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255])),
            png::ColorType::GrayscaleAlpha => out.extend(d.get(..n * 2).ok_or_else(bad)?.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]])),
            png::ColorType::Grayscale => out.extend(d.get(..n).ok_or_else(bad)?.iter().flat_map(|&c| [c, c, c, 255])),
            png::ColorType::Indexed => return Err(format!("{path}: indexed PNG after EXPAND")),
        }
        rows += 1;
        if rows % 16 == 0 {
            slicer.tick().await;
        }
    }
    if out.len() != n * h as usize * 4 {
        return Err(format!("{path}: {} rows of {h}", out.len() / (n * 4).max(1)));
    }
    Ok((w, h, out))
}

fn ex_text<'a>(ex: &'a Value, k: &str) -> &'a str {
    ex.get(k).and_then(Value::as_str).unwrap_or("")
}

fn ex_nums(ex: &Value, k: &str) -> Option<Vec<f32>> {
    ex.get(k).and_then(floats)
}

fn ex_num(ex: &Value, k: &str, i: usize, default: f32) -> f32 {
    ex_nums(ex, k).and_then(|v| v.get(i).copied()).unwrap_or(default)
}

fn v4(v: Option<Vec<f32>>, default: Vec4) -> Vec4 {
    match v {
        Some(v) if v.len() >= 3 => Vec4::new(v[0], v[1], v[2], v.get(3).copied().unwrap_or(default.w)),
        _ => default,
    }
}

pub(super) async fn load(
    reader: &dyn FileReader,
    spec: PlayerSpec,
    progress: Option<&crate::progress::LoadProgress>,
) -> Result<CpuModel, String> {
    use crate::progress::LoadStep;
    use super::load::{begin_batch, LoadUnit};

    let folder = spec.folder.trim_end_matches('/').to_string();
    // the export's file stem: the first name whose blob exists
    let mut found = None;
    let mut tried = Vec::new();
    for n in &spec.names {
        match reader.read(&format!("{folder}/{n}_blob.json")).await {
            Ok(b) => {
                found = Some((n.clone(), b));
                break;
            }
            Err(e) => tried.push(e),
        }
    }
    let (name, blob_bytes) = found.ok_or_else(|| format!("{folder}: no export blob ({})", tried.join("; ")))?;
    let blob_v: Value = serde_json::from_slice(blob_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&blob_bytes))
        .map_err(|e| format!("{folder}/{name}_blob.json: {e}"))?;
    let blob = BlobCharacter::from_json(&blob_v);
    let glb = reader.read(&format!("{folder}/{name}.glb")).await?;
    let gltf = Gltf::from_glb(&glb, &|u: &str| Err(xivsim_xivformats::FormatError::NotFound(u.to_string())))
        .map_err(|e| format!("{folder}/{name}.glb: {e}"))?;

    let scale = blob
        .skeleton
        .as_ref()
        .and_then(|s| s.transform.as_ref())
        .and_then(|t| t.scale.first().copied())
        .unwrap_or(1.0);
    let mut model = CpuModel { name: format!("{folder} ({name})"), scale, ..Default::default() };
    let blob_mats: Vec<&BlobMaterial> = blob.all_materials();
    let custom = |k: &str| blob.customize(k).map(|v| v.to_vec());

    // textures, read once each (cache path of the extras, backslashes in the export)
    let mut tex_of: BTreeMap<String, Option<usize>> = BTreeMap::new();
    let mut tex_need: Vec<(String, bool)> = Vec::new();
    begin_batch(progress, LoadStep::Materials, gltf.materials().len());
    for m in gltf.materials() {
        let _unit = LoadUnit(progress);
        let Some(ex) = m.get("extras") else { continue };
        for (k, nearest) in [
            ("g_SamplerDiffuse_PngCachePath", false),
            ("g_SamplerNormal_PngCachePath", false),
            ("g_SamplerMask_PngCachePath", false),
            ("g_SamplerIndex_PngCachePath", true),
            ("Decal_PngCachePath", false),
        ] {
            let p = ex_text(ex, k).replace('\\', "/");
            if !p.is_empty() && !tex_need.iter().any(|(q, _)| *q == p) {
                tex_need.push((p, nearest));
            }
        }
    }
    begin_batch(progress, LoadStep::Textures, tex_need.len());
    let tex_paths: Vec<String> = tex_need.iter().map(|(p, _)| format!("{folder}/cache/{p}")).collect();
    let tex_bytes = super::load::read_many(reader, &tex_paths).await;
    super::load::probe(&format!("player {name}: {} PNG read ({:.1} MB raw)", tex_bytes.len(), tex_bytes.iter().map(|b| b.as_ref().map_or(0, |b| b.len())).sum::<usize>() as f64 / 1048576.0));
    let mut slicer = super::load::Slicer::new();
    for ((p, nearest), bytes) in tex_need.into_iter().zip(tex_bytes) {
        let _unit = LoadUnit(progress);
        let r = match bytes {
            Ok(b) => decode_png_sliced(&p, &b, &mut slicer).await,
            Err(e) => Err(e),
        };
        match r {
            Ok((w, h, px)) => {
                model.textures.push(CpuTexture::with_box_mips_sliced(p.clone(), w, h, px, nearest, &mut slicer).await);
                tex_of.insert(p, Some(model.textures.len() - 1));
            }
            Err(e) => {
                model.notes.push(format!("texture {p}: {e}"));
                tex_of.insert(p, None);
            }
        }
    }

    super::load::probe(&format!("player {name}: textures decoded ({:.1} MB)", model.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0));
    // vertex alpha range of each material (tattoo layer visibility)
    let mut min_valpha: BTreeMap<usize, f32> = BTreeMap::new();

    // skins: each glTF joint node becomes a model joint whose rest transform is the node's world matrix (the export's
    // node transforms = the skeleton's reference pose, ref/players_meddle_facts.md); joint matrix = world(joint) x
    // inverseBindMatrix (glTF 2.0 spec, "Skins"), done on the GPU by Bevy's skinning (joint entities).
    let nodes = gltf.nodes().to_vec();
    let mesh_count = nodes.iter().filter(|n| n.get("mesh").and_then(Value::as_u64).is_some()).count();
    // Exported skins are already in the GLB and supply the joint indices used by mesh construction.
    begin_batch(progress, LoadStep::Geometry, mesh_count + gltf.skins().len());
    let world = node_world_matrices(&nodes);
    let mut parent = vec![usize::MAX; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n.get("children").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
            if let Some(p) = parent.get_mut(c as usize) {
                *p = i;
            }
        }
    }
    let node_name = |i: usize| nodes.get(i).and_then(|n| n.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
    let mut slot_of_node: BTreeMap<usize, usize> = BTreeMap::new();
    let mut skin_lists: Vec<Vec<(usize, Mat4)>> = Vec::new();
    for (si, skin) in gltf.skins().iter().enumerate() {
        let _unit = LoadUnit(progress);
        let joints: Vec<usize> = skin.get("joints").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect()).unwrap_or_default();
        let ibm: Vec<Mat4> = match skin.get("inverseBindMatrices").and_then(Value::as_u64) {
            Some(a) => match gltf.accessor(a as usize) {
                Ok(acc) => (0..acc.count).map(|i| Mat4::from_cols_slice(acc.get(i))).collect(),
                Err(e) => {
                    model.notes.push(format!("skin {si}: inverse bind matrices unreadable ({e}): identity"));
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let mut list = Vec::with_capacity(joints.len());
        for (k, &j) in joints.iter().enumerate() {
            let slot = *slot_of_node.entry(j).or_insert_with(|| {
                let mut ancestors = Vec::new();
                let mut p = parent.get(j).copied().unwrap_or(usize::MAX);
                while p != usize::MAX && ancestors.len() < 256 {
                    ancestors.push(node_name(p));
                    p = parent[p];
                }
                model.joints.push(CpuJoint { name: node_name(j), rest: world.get(j).copied().unwrap_or(Mat4::IDENTITY), ancestors, weapon: None });
                model.joints.len() - 1
            });
            list.push((slot, ibm.get(k).copied().unwrap_or(Mat4::IDENTITY)));
        }
        skin_lists.push(list);
    }
    // weapon skins: a mesh named `w<set 4 digits>b<variant>_<n>` (the game model path of the weapon) tags the joints of
    // its skin with the set id (the animator re-parents them between the sheathed capture and the drawn hand)
    for node in &nodes {
        let (Some(mesh_i), Some(skin_i)) = (node.get("mesh").and_then(Value::as_u64), node.get("skin").and_then(Value::as_u64)) else { continue };
        let mesh_name = gltf.meshes().get(mesh_i as usize).and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or("");
        let Some(set) = mesh_name.strip_prefix('w').and_then(|s| s.get(..4)).filter(|s| s.bytes().all(|b| b.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok()) else { continue };
        for &(slot, _) in skin_lists.get(skin_i as usize).into_iter().flatten() {
            model.joints[slot].weapon = Some(set);
        }
    }

    // meshes: every node with a mesh (bind pose, model space; the skin's joints are kept for the animation step)
    for node in &nodes {
        let Some(mesh_i) = node.get("mesh").and_then(Value::as_u64).map(|x| x as usize) else { continue };
        let _unit = LoadUnit(progress);
        let skin = node.get("skin").and_then(Value::as_u64).and_then(|s| skin_lists.get(s as usize).cloned()).unwrap_or_default();
        let prims = gltf.primitives(mesh_i).map_err(|e| e.to_string())?;
        for (pi, p) in prims.iter().enumerate() {
            if p.mode != 4 {
                continue;
            }
            let acc = |name: &str| p.attribute(name).and_then(|a| gltf.accessor(a).ok());
            let Some(pos) = acc("POSITION") else { continue };
            let n = pos.count;
            let normals = acc("NORMAL").map(|a| a.vec3()).unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; n]);
            let tangents = acc("TANGENT").map(|a| a.vec4()).unwrap_or_else(|| vec![[0.0; 4]; n]);
            let colors = acc("COLOR_0")
                .map(|a| if a.components == 4 { a.vec4() } else { a.vec3().into_iter().map(|c| [c[0], c[1], c[2], 1.0]).collect() })
                .unwrap_or_else(|| vec![[1.0; 4]; n]);
            let uv0 = acc("TEXCOORD_0").map(|a| a.vec2()).unwrap_or_else(|| vec![[0.0; 2]; n]);
            let uv1 = acc("TEXCOORD_1").map(|a| a.vec2()).unwrap_or_else(|| uv0.clone());
            let joints: Vec<[u16; 4]> = acc("JOINTS_0").map(|a| a.vec4().into_iter().map(|j| j.map(|x| x as u16)).collect()).unwrap_or_default();
            let weights: Vec<[f32; 4]> = acc("WEIGHTS_0").map(|a| a.vec4()).unwrap_or_default();
            let joints_ok = !skin.is_empty() && joints.len() == n && weights.len() == n && joints.iter().all(|j| j.iter().all(|&x| (x as usize) < skin.len()));
            if !skin.is_empty() && !joints_ok {
                model.notes.push(format!("mesh {mesh_i} prim {pi}: joints / weights unusable: drawn unskinned at bind"));
            }
            let indices = gltf.indices(p).map_err(|e| e.to_string())?;
            let material = p.material.unwrap_or(usize::MAX);
            let va = colors.iter().map(|c| c[3]).fold(1.0f32, f32::min);
            min_valpha.entry(material).and_modify(|x| *x = x.min(va)).or_insert(va);
            model.meshes.push(CpuMesh {
                name: format!("mesh {mesh_i} prim {pi}"),
                positions: pos.vec3(),
                normals,
                uv0,
                uv1,
                tangents,
                colors,
                joints,
                weights,
                indices,
                material,
                skin: if joints_ok { skin.clone() } else { Vec::new() },
            });
        }
    }

    // materials, in glTF order (mesh.material is the glTF index)
    let n_mats = gltf.materials().len();
    for mi in 0..n_mats {
        let m = &gltf.materials()[mi];
        let ex = m.get("extras").cloned().unwrap_or(Value::Null);
        let full = ex_text(&ex, "Material").to_string();
        let blob_mat = blob_mats.iter().find(|b| b.path.full_path == full).or_else(|| {
            let r = full.rsplit('|').next().unwrap_or(&full);
            blob_mats.iter().find(|b| b.path.resolved() == r)
        });
        let mat = material(&ex, m, blob_mat.copied(), &tex_of, &model.textures, min_valpha.get(&mi).copied().unwrap_or(1.0), &custom, &mut model.notes);
        model.materials.push(mat);
    }
    // primitives without a material
    let flat = model.materials.len();
    model.materials.push(CpuMaterial {
        name: "flat".into(),
        kind: ShaderKind::Flat,
        params: XivMaterialUniform::default(),
        textures: [None; 7],
        cull_back: false,
        alpha: AlphaKind::Opaque,
        hidden: false,
    });
    for m in &mut model.meshes {
        if m.material >= n_mats {
            m.material = flat;
        }
    }
    model.notes.push("rest pose = the glTF node transforms (GPU skinning through joint entities, not animated yet); morph targets (face shapes) not applied (OPEN)".into());
    model.note_joint_fidelity();
    super::monster::load_sphere(reader, &mut model).await;
    Ok(model)
}

/// World matrix of every glTF node (`matrix`, or T * R * S; parents from `children`).
fn node_world_matrices(nodes: &[Value]) -> Vec<Mat4> {
    let local: Vec<Mat4> = nodes
        .iter()
        .map(|n| {
            if let Some(m) = n.get("matrix").and_then(floats).filter(|m| m.len() == 16) {
                return Mat4::from_cols_slice(&m);
            }
            let t = n.get("translation").and_then(floats).filter(|v| v.len() == 3).map(|v| Vec3::new(v[0], v[1], v[2])).unwrap_or(Vec3::ZERO);
            let r = n.get("rotation").and_then(floats).filter(|v| v.len() == 4).map(|v| Quat::from_xyzw(v[0], v[1], v[2], v[3])).unwrap_or(Quat::IDENTITY);
            let s = n.get("scale").and_then(floats).filter(|v| v.len() == 3).map(|v| Vec3::new(v[0], v[1], v[2])).unwrap_or(Vec3::ONE);
            Mat4::from_scale_rotation_translation(s, r, t)
        })
        .collect();
    let mut parent = vec![usize::MAX; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n.get("children").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
            if let Some(p) = parent.get_mut(c as usize) {
                *p = i;
            }
        }
    }
    let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
    fn resolve(i: usize, local: &[Mat4], parent: &[usize], world: &mut [Option<Mat4>], depth: u32) -> Mat4 {
        if let Some(m) = world[i] {
            return m;
        }
        let p = parent[i];
        let m = if p == usize::MAX || depth > 512 { local[i] } else { resolve(p, local, parent, world, depth + 1) * local[i] };
        world[i] = Some(m);
        m
    }
    (0..nodes.len()).map(|i| resolve(i, &local, &parent, &mut world, 0)).collect()
}

/// The blob's table is a Dawntrail one (some row has a non-zero `Scalar11`, the exposure of the lit pass).
fn has_dawntrail_rows(blob: Option<&BlobMaterial>) -> bool {
    blob.and_then(|b| b.color_table.as_ref()).is_some_and(|rows| rows.iter().any(|r| r.get("Scalar11").and_then(|v| v.first()).is_some_and(|&e| e > 0.0)))
}

#[allow(clippy::too_many_arguments)]
fn material(
    ex: &Value,
    gm: &Value,
    blob: Option<&BlobMaterial>,
    tex_of: &BTreeMap<String, Option<usize>>,
    textures: &[CpuTexture],
    min_vertex_alpha: f32,
    custom: &dyn Fn(&str) -> Option<Vec<f32>>,
    notes: &mut Vec<String>,
) -> CpuMaterial {
    let name = gm.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
    let shpk = ex_text(ex, "ShaderPackage");
    let t = |k: &str| {
        let p = ex_text(ex, k).replace('\\', "/");
        if p.is_empty() { None } else { tex_of.get(&p).copied().flatten() }
    };
    let decal_path = ex_text(ex, "DecalPath");
    let decal = if decal_path.is_empty() || decal_path.contains("transparent") { None } else { t("Decal_PngCachePath") };
    let textures_i = [t("g_SamplerDiffuse_PngCachePath"), t("g_SamplerNormal_PngCachePath"), t("g_SamplerMask_PngCachePath"), t("g_SamplerIndex_PngCachePath"), decal, None, None];
    let mut u = XivMaterialUniform::default();
    let mut hidden = false;
    let mut alpha = AlphaKind::Opaque;
    let mut thr = ex_num(ex, "g_AlphaThreshold", 0, 0.0);
    let normal_alpha = |f: fn(&[u8]) -> f32| textures_i[1].and_then(|i| textures.get(i)).map(|t| f(&t.mips[0]));
    let max_a = |px: &[u8]| px.chunks_exact(4).map(|c| c[3]).max().unwrap_or(0) as f32 / 255.0;
    let min_b = |px: &[u8]| px.chunks_exact(4).map(|c| c[2]).min().unwrap_or(255) as f32 / 255.0;

    let mut generic_cutoff = None;
    let kind = match shpk {
        "xivsim_generic" => {
            // a model that does not come from the game (tools/skinfit, docs/tech/skinfit.md section 2)
            match ex_text(ex, "AlphaMode") {
                "MASK" => {
                    alpha = AlphaKind::Test;
                    generic_cutoff = Some(ex_num(ex, "AlphaCutoff", 0, ex_num(ex, "g_AlphaThreshold", 0, 0.5)));
                }
                "BLEND" => alpha = AlphaKind::Blend,
                _ => {
                    if ex.get("IsTransparent").and_then(Value::as_bool).unwrap_or(false) {
                        alpha = AlphaKind::Blend;
                    }
                }
            }
            let f = ex_nums(ex, "BaseColorFactor")
                .or_else(|| gm.get("pbrMetallicRoughness").and_then(|p| p.get("baseColorFactor")).and_then(floats));
            u.generic_color = v4(f, Vec4::ONE);
            ShaderKind::Generic
        }
        "skin.shpk" => match ex_text(ex, "GetMaterialValue") {
            "GetMaterialValueFace" => ShaderKind::SkinFace,
            "GetMaterialValueBodyJJM" => ShaderKind::SkinFur,
            _ => ShaderKind::SkinBody,
        },
        "hair.shpk" => {
            // PS 1 (hair) / PS 7 (face hair): alpha test at g_AlphaThreshold; a layer whose normal.a never reaches it
            // only exists in the translucent pass: blended with alpha = sat(normal.a / threshold) (20 §3, §8)
            alpha = if normal_alpha(max_a).is_some_and(|a| a < thr - 1e-4) { AlphaKind::Blend } else { AlphaKind::Test };
            if ex_text(ex, "GetSubColor") == "GetSubColorFace" { ShaderKind::HairFace } else { ShaderKind::Hair }
        }
        "iris.shpk" => ShaderKind::Iris,
        "charactertattoo.shpk" => {
            alpha = AlphaKind::Blend;
            let amax = normal_alpha(max_a).unwrap_or(0.0) * min_vertex_alpha;
            if amax < 0.004 {
                hidden = true;
                notes.push(format!("{name}: tattoo layer empty (normal.a x vertex alpha max {amax:.3}): not drawn"));
            }
            ShaderKind::Tattoo
        }
        "characterocclusion.shpk" => {
            // PS 0: the eyelid shadow, a multiplier of the albedo under it, drawn as `dst * src`
            alpha = AlphaKind::Multiply;
            ShaderKind::Occlusion
        }
        "character.shpk" | "characterglass.shpk" if has_dawntrail_rows(blob) => {
            // Dawntrail rows (Meddle's live table: Roughness, Metalness, Sheen*, Scalar11 present): the character lit pass
            if shpk == "characterglass.shpk" {
                alpha = AlphaKind::Premultiplied;
            }
            u.extra = Vec4::new((shpk == "characterglass.shpk") as u32 as f32, ex_num(ex, "0xB61D7498", 0, 0.0), 0.0, 0.0);
            ShaderKind::Character
        }
        "charactertransparency.shpk" | "characterglass.shpk" => {
            if normal_alpha(min_b).is_some_and(|b| b < 0.999) {
                alpha = AlphaKind::Blend;
            }
            if shpk == "characterglass.shpk" {
                notes.push(format!("{name}: characterglass refraction not resolved: alpha = normal.b stand-in (20 §6, OPEN)"));
            }
            ShaderKind::Transparency
        }
        "characterlegacy.shpk" | "character.shpk" => {
            if shpk == "character.shpk" {
                notes.push(format!("{name}: character.shpk (Dawntrail) not read: characterlegacy set {} formulas (OPEN)", if textures_i[0].is_some() { "B" } else { "A" }));
            }
            if textures_i[0].is_some() { ShaderKind::LegacyB } else { ShaderKind::LegacyA }
        }
        other => {
            notes.push(format!("{name}: shader package {other:?} not handled: flat grey"));
            ShaderKind::Flat
        }
    };

    // colour table (the blob's live table)
    if let Some(rows) = blob.and_then(|b| b.color_table.as_ref()) {
        let n = rows.len().clamp(1, 32);
        for r in 0..32 {
            let row = &rows[r.min(n - 1)];
            let g3 = |k: &str| row.get(k).map(|v| [v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(0.0)]).unwrap_or([0.0; 3]);
            let g1 = |k: &str| row.get(k).and_then(|v| v.first().copied()).unwrap_or(0.0);
            let (d, s, e) = (g3("Diffuse"), g3("Specular"), g3("Emissive"));
            u.row_diffuse[r] = Vec4::new(d[0], d[1], d[2], g1("GlossStrength"));
            u.row_specular[r] = Vec4::new(s[0], s[1], s[2], g1("SpecularStrength"));
            u.row_emissive[r] = Vec4::new(e[0], e[1], e[2], n as f32);
            u.row_extra[r] = Vec4::new(g1("Scalar11"), g1("Roughness"), g1("Metalness"), g1("Anisotropy"));
            u.row_sheen[r] = Vec4::new(g1("SheenRate"), g1("SheenTint"), g1("SheenAptitude"), 0.0);
            // sphere map (half 21 strength; half 27 index, stored by the export as the raw bits of the half)
            if kind == ShaderKind::Character {
                let (f, i) = (g1("SphereMask"), xivsim_xivformats::bytes::f16_to_f32(g1("SphereIndex") as u16));
                u.row_tile[r].z = f;
                u.row_tile[r].w = i;
                if f != 0.0 {
                    u.tile.y = 1.0;
                }
            }
        }
    } else if matches!(kind, ShaderKind::LegacyA | ShaderKind::LegacyB | ShaderKind::Transparency) {
        notes.push(format!("{name}: no colour table in the blob: white rows"));
    }

    let dm = ex_nums(ex, "g_DiffuseColor").unwrap_or_else(|| vec![1.0, 1.0, 1.0]);
    let sq = |x: f32| x * x;
    let muscle = custom("MuscleTone").and_then(|v| v.first().copied()).unwrap_or(1.0);
    u.diffuse_mul = Vec4::new(sq(dm[0]), sq(*dm.get(1).unwrap_or(&dm[0])), sq(*dm.get(2).unwrap_or(&dm[0])), muscle);
    u.skin = v4(ex_nums(ex, "SkinColor").or_else(|| custom("SkinColor")), Vec4::ONE);
    u.lip = v4(ex_nums(ex, "LipColor").or_else(|| custom("LipColor")), Vec4::ZERO);
    u.main_color = v4(ex_nums(ex, "MainColor").or_else(|| custom("MainColor")), Vec4::ONE);
    u.mesh_color = v4(ex_nums(ex, "MeshColor").or_else(|| custom("MeshColor")), Vec4::ONE);
    u.option_color = v4(ex_nums(ex, "OptionColor").or_else(|| custom("OptionColor")), Vec4::ONE);
    u.left_color = v4(ex_nums(ex, "LeftIrisColor").or_else(|| custom("LeftColor")), Vec4::ONE);
    u.right_color = v4(ex_nums(ex, "RightIrisColor").or_else(|| custom("RightColor")), Vec4::ONE);
    u.decal = v4(ex_nums(ex, "DecalColor").or_else(|| custom("DecalColor")), Vec4::ZERO);
    u.decal_uv = Vec4::new(
        custom("FacePaintUvMultiplier").and_then(|v| v.first().copied()).unwrap_or(1.0),
        custom("FacePaintUvOffset").and_then(|v| v.first().copied()).unwrap_or(0.0),
        0.0,
        0.0,
    );
    let white = ex_nums(ex, "g_WhiteEyeColor").unwrap_or_else(|| vec![1.0; 3]);
    let specmask = ex_nums(ex, "g_SpecularColorMask").unwrap_or_else(|| vec![1.0; 3]);
    let lum = 0.29891 * specmask[0] + 0.58661 * specmask.get(1).copied().unwrap_or(0.0) + 0.11448 * specmask.get(2).copied().unwrap_or(0.0);
    u.sclera = Vec4::new(sq(white[0]), sq(*white.get(1).unwrap_or(&1.0)), sq(*white.get(2).unwrap_or(&1.0)), lum);
    // cb0[8].zw = constant 0x1A60F60E, cb0[13].w = g_IrisOptionColorRate, cb0[13].z = g_IrisThickness (cb0 order of
    // the extras, checked against the h2 iris / hair .mtrl dumps of ref/players_meddle)
    u.iris = Vec4::new(
        ex_num(ex, "0x1A60F60E", 0, 0.0),
        ex_num(ex, "0x1A60F60E", 1, 0.0),
        ex_num(ex, "g_IrisOptionColorRate", 0, 0.0),
        ex_num(ex, "g_IrisThickness", 0, 0.0),
    );
    let mut alpha_param = ex_num(ex, "0xAD94E254", 0, 0.0);
    if kind == ShaderKind::SkinFace {
        thr = ex_num(ex, "g_AlphaThreshold", 0, super::human::FACE_ALPHA_THRESHOLD);
        alpha_param = ex_num(ex, "g_ShadowAlphaThreshold", 0, super::human::FACE_ALPHA_THRESHOLD);
        alpha = super::human::face_alpha_kind(textures_i[0].and_then(|i| textures.get(i)), thr.max(alpha_param));
    }
    let has_table = blob.and_then(|b| b.color_table.as_ref()).is_some();
    u.mode = Vec4::new(kind as u32 as f32, alpha as u32 as f32, generic_cutoff.unwrap_or(thr), alpha_param);
    u.has = Vec4::new(
        textures_i[0].is_some() as u32 as f32,
        textures_i[1].is_some() as u32 as f32,
        textures_i[2].is_some() as u32 as f32,
        (textures_i[3].is_some() && has_table) as u32 as f32,
    );
    u.misc = Vec4::new(textures_i[4].is_some() as u32 as f32, 1.0, ex_num(ex, "0x15B70E35", 0, 0.0), ex_num(ex, "g_NormalScale", 0, 1.0));
    if kind == ShaderKind::SkinFace {
        u.misc.z = ex_num(ex, "g_TextureMipBias", 0, 0.0);
    }
    let render_backfaces = ex.get("RenderBackfaces").and_then(Value::as_bool).unwrap_or(false);
    CpuMaterial { name, kind, params: u, textures: textures_i, cull_back: !render_backfaces, alpha, hidden }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{LoadProgress, LoadStep};

    fn encode(w: u32, h: u32, ct: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(ct);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn exported_texture_progress_counts_each_unique_attempt() {
        #[derive(Default)]
        struct Export(LoadProgress);

        impl FileReader for Export {
            fn read(&self, path: &str) -> bevy::tasks::BoxedFuture<'static, Result<Vec<u8>, String>> {
                let result = match path {
                    "test/look_blob.json" => Ok(b"{}".to_vec()),
                    "test/look.glb" => {
                        // A material-only export isolates texture decoding from geometry and skinning.
                        let mut json = br#"{
                            "asset": {"version": "2.0"},
                            "materials": [
                                {"extras": {"g_SamplerDiffuse_PngCachePath": "color.png",
                                            "g_SamplerNormal_PngCachePath": "missing.png"}},
                                {"extras": {"g_SamplerDiffuse_PngCachePath": "color.png"}}
                            ]
                        }"#.to_vec();
                        while json.len() % 4 != 0 {
                            json.push(b' ');
                        }
                        let mut glb = b"glTF".to_vec();
                        glb.extend(2u32.to_le_bytes());
                        glb.extend(((20 + json.len()) as u32).to_le_bytes());
                        glb.extend((json.len() as u32).to_le_bytes());
                        glb.extend(b"JSON");
                        glb.extend(json);
                        Ok(glb)
                    }
                    "test/cache/color.png" | "test/cache/missing.png" => {
                        let state = self.0.snapshot();
                        assert_eq!(
                            (state.step, state.done, state.total),
                            (LoadStep::Textures, 0, 2)
                        );
                        if path.ends_with("color.png") {
                            Ok(encode(2, 2, png::ColorType::Rgba, &[255; 16]))
                        } else {
                            Err("missing texture".into())
                        }
                    }
                    _ => panic!("unexpected read of {path}"),
                };
                Box::pin(async move { result })
            }
        }

        let files = Export::default();
        let spec = PlayerSpec {
            folder: "test".into(),
            names: vec!["look".into()],
            anim: None,
        };
        let model = bevy::tasks::block_on(load(&files, spec, Some(&files.0))).unwrap();
        assert_eq!(model.textures.len(), 1);
        assert_eq!(model.textures[0].path, "color.png");
        assert_eq!(model.textures[0].mips.len(), 2);
        assert!(model.notes.iter().any(|note| note.contains("missing texture")));
        let state = files.0.snapshot();
        assert_eq!((state.step, state.done, state.total), (LoadStep::Textures, 2, 2));
    }

    /// The sliced decoder (hook set: slices on, yielding at once) returns the very texels of [`decode_png`], for each colour type.
    #[test]
    fn sliced_png_decode_matches_the_whole_one() {
        let _ = super::super::load::YIELD.set(|| Box::pin(async {}));
        for (ct, n) in [(png::ColorType::Rgba, 4), (png::ColorType::Rgb, 3), (png::ColorType::Grayscale, 1), (png::ColorType::GrayscaleAlpha, 2)] {
            let (w, h) = (37u32, 53u32);
            let data: Vec<u8> = (0..w * h * n).map(|i: u32| (i.wrapping_mul(2246822519) >> 9) as u8).collect();
            let file = encode(w, h, ct, &data);
            let whole = decode_png("t", &file).unwrap();
            let mut slicer = super::super::load::Slicer::new();
            let sliced = bevy::tasks::block_on(decode_png_sliced("t", &file, &mut slicer)).unwrap();
            assert_eq!(whole, sliced, "{ct:?}");
        }
    }
}
