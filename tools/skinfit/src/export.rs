//! Output folder: `<Name>.glb` (the race's exact skeleton + the fitted meshes), `<Name>_blob.json` (minimal player blob),
//! `cache/skinfit/<Name>/*.png` (textures), `index-snippet.toml`. Materials carry the generic-material `extras`
//! described in docs/tech/skinfit.md.

use crate::fit::{FitMesh, Skel};
use crate::math::*;
use crate::model::*;
use crate::refskel::RefSkel;
use crate::weapon::WeaponPart;
use serde_json::{json, Value};
use std::path::Path;

/// Name of the extra joint that marks a skin made in proportion-preserving mode (read by the simulator's animator).
pub const KEEP_MARKER: &str = "xivsim_keep_proportions";

pub fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    if t.is_empty() { "x".into() } else { t }
}

struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Glb {
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let mut v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend_from_slice(data);
        self.views.push(v);
        self.views.len() - 1
    }
    fn accessor(&mut self, data: &[u8], target: Option<u32>, ct: u32, count: usize, ty: &str, minmax: Option<(Vec<f64>, Vec<f64>)>) -> usize {
        let bv = self.view(data, target);
        let mut a = json!({"bufferView": bv, "componentType": ct, "count": count, "type": ty});
        if let Some((lo, hi)) = minmax {
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }
}

fn f32s(v: impl Iterator<Item = f32>) -> Vec<u8> {
    v.flat_map(|x| x.to_le_bytes()).collect()
}

pub struct Written {
    pub glb: Vec<u8>,
    pub textures: Vec<(String, image::RgbaImage)>,
}

/// Build the GLB bytes and the list of texture files (path relative to `cache/`).
pub fn build(name: &str, rf: &RefSkel, meshes: &[FitMesh], model: &SrcModel, weapon: Option<&WeaponPart>, skel: Option<&Skel>) -> Result<Written, String> {
    let nb = rf.bones.len();
    let wmeshes: &[FitMesh] = weapon.map_or(&[], |w| &w.meshes);
    let mut g = Glb { bin: Vec::new(), views: Vec::new(), accessors: Vec::new() };
    let mut textures: Vec<(String, image::RgbaImage)> = Vec::new();

    // materials actually used
    let mut mat_slot: Vec<Option<usize>> = vec![None; model.materials.len() + 1];
    let mut mats: Vec<Value> = Vec::new();
    let mut tex_done: std::collections::HashMap<usize, String> = Default::default();
    let mut tex_path = |img: usize, tex: &mut Vec<(String, image::RgbaImage)>| -> String {
        tex_done
            .entry(img)
            .or_insert_with(|| {
                let p = format!("skinfit/{}/tex{img:02}.png", sanitize(name));
                tex.push((p.clone(), model.images[img].clone()));
                p
            })
            .clone()
    };
    for m in meshes.iter().chain(wmeshes) {
        let key = m.material.min(model.materials.len());
        if mat_slot[key].is_some() {
            continue;
        }
        let (mname, base, bi, ni, alpha, cutoff, ds) = match model.materials.get(m.material) {
            Some(x) => (x.name.clone(), x.base_color, x.base_image, x.normal_image, x.alpha, x.cutoff, x.double_sided),
            None => ("default".to_string(), [0.7, 0.7, 0.7, 1.0], None, None, AlphaMode::Opaque, 0.5, true),
        };
        let uniq = format!("{}_{}", mats.len(), sanitize(&mname));
        let mut ex = json!({
            "ShaderPackage": "xivsim_generic",
            "Material": format!("skinfit/{}/{uniq}", sanitize(name)),
            "BaseColorFactor": base,
            "AlphaMode": alpha.gltf(),
            "AlphaCutoff": cutoff,
            "g_AlphaThreshold": [cutoff],
            "RenderBackfaces": ds,
            "IsTransparent": alpha == AlphaMode::Blend,
        });
        if let Some(b) = bi {
            ex["g_SamplerDiffuse_PngCachePath"] = json!(tex_path(b, &mut textures));
        }
        if let Some(n) = ni {
            ex["g_SamplerNormal_PngCachePath"] = json!(tex_path(n, &mut textures));
        }
        mats.push(json!({
            "name": uniq,
            "pbrMetallicRoughness": {"baseColorFactor": base, "metallicFactor": 0.0, "roughnessFactor": 1.0},
            "alphaMode": alpha.gltf(),
            "alphaCutoff": cutoff,
            "doubleSided": ds,
            "extras": ex,
        }));
        mat_slot[key] = Some(mats.len() - 1);
    }

    // nodes: [0] character root, [1..=nb] race bones in reference order, then one node per mesh
    let mut nodes: Vec<Value> = Vec::new();
    let roots: Vec<usize> = (0..nb).filter(|&i| rf.bones[i].parent.is_none()).map(|i| i + 1).collect();
    nodes.push(json!({"name": format!("Character-{name}"), "children": roots}));
    for (i, b) in rf.bones.iter().enumerate() {
        let kids: Vec<usize> = (0..nb).filter(|&k| rf.bones[k].parent == Some(i)).map(|k| k + 1).collect();
        let (t, q, s) = skel.map_or((b.t, b.q, b.s), |k| k.local[i]);
        let mut n = json!({"name": b.name, "translation": t, "rotation": q, "scale": s});
        if !kids.is_empty() {
            n["children"] = json!(kids);
        }
        nodes.push(n);
    }
    // inverse bind matrices = inverse of the race's rest world matrices (proportion-preserving mode: the bind matrices of the
    // model's own pose, see `fit.rs`)
    let mut ibm: Vec<f32> = match skel {
        Some(k) => k.ibm.iter().flat_map(|m| to_gltf(m)).collect(),
        None => rf.bones.iter().flat_map(|b| to_gltf(&inv_affine(&b.world))).collect(),
    };
    // marker joint of the proportion-preserving mode: tells the simulator to keep the skin's bone lengths under the game's clips
    let marker = skel.map(|_| {
        nodes.push(json!({"name": KEEP_MARKER}));
        nodes.len() - 1
    });
    if let Some(m) = marker {
        nodes[0]["children"].as_array_mut().map(|c| c.push(json!(m)));
        ibm.extend(to_gltf(&IDENT));
    }
    let ibm_acc = g.accessor(&f32s(ibm.into_iter()), None, 5126, nb + usize::from(marker.is_some()), "MAT4", None);

    // weapon joint: `n_root_1` under the sheath bone, with its own skin (a skin of its own marks the joint as a weapon's)
    let mut weapon_skin: Option<(usize, usize)> = None;
    if weapon.is_some() && !wmeshes.is_empty() {
        let parent = ["j_buki_sebo_r", "n_buki_r", "j_kosi"].iter().find_map(|n| rf.index(n)).unwrap_or(0);
        let ni = nodes.len();
        nodes.push(json!({"name": "n_root_1"}));
        let kids = nodes[parent + 1].get("children").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut kids = kids;
        kids.push(json!(ni));
        nodes[parent + 1]["children"] = json!(kids);
        // identity inverse bind matrix: the vertices are in the weapon-local frame, and the simulator places the weapon joint
        // as (attach bone x attach offset), so joint x identity x vertex puts the vertex where the game puts the weapon's own
        // vertices. (The game's exports store the vertices in model space and the inverse of the joint's rest instead; the
        // result is the same.)
        let wibm = g.accessor(&f32s(to_gltf(&IDENT).into_iter()), None, 5126, 1, "MAT4", None);
        weapon_skin = Some((ni, wibm));
    }
    let mut gmeshes = Vec::new();
    let mut mesh_nodes = Vec::new();
    for (mi, m) in meshes.iter().chain(wmeshes).enumerate() {
        let is_weapon = mi >= meshes.len();
        let n = m.positions.len();
        if n == 0 || m.indices.is_empty() {
            continue;
        }
        let (mut lo, mut hi) = (vec![f64::MAX; 3], vec![f64::MIN; 3]);
        for p in &m.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] as f32 as f64);
                hi[k] = hi[k].max(p[k] as f32 as f64);
            }
        }
        let pos = g.accessor(&f32s(m.positions.iter().flat_map(|p| p.iter().map(|x| *x as f32))), Some(34962), 5126, n, "VEC3", Some((lo, hi)));
        let nor = g.accessor(&f32s(m.normals.iter().flat_map(|p| p.iter().map(|x| *x as f32))), Some(34962), 5126, n, "VEC3", None);
        let uv = g.accessor(&f32s(m.uvs.iter().flat_map(|p| p.iter().map(|x| *x as f32))), Some(34962), 5126, n, "VEC2", None);
        let jb: Vec<u8> = m.joints.iter().flat_map(|j| j.iter().flat_map(|x| x.to_le_bytes())).collect();
        let jnt = g.accessor(&jb, Some(34962), 5123, n, "VEC4", None);
        let wgt = g.accessor(&f32s(m.weights.iter().flat_map(|w| w.iter().copied())), Some(34962), 5126, n, "VEC4", None);
        let ib: Vec<u8> = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx = g.accessor(&ib, Some(34963), 5125, m.indices.len(), "SCALAR", None);
        let mat = mat_slot[m.material.min(model.materials.len())].unwrap_or(0);
        gmeshes.push(json!({"name": sanitize(&m.name), "primitives": [{"attributes": {"POSITION": pos, "NORMAL": nor, "TEXCOORD_0": uv, "JOINTS_0": jnt, "WEIGHTS_0": wgt}, "indices": idx, "material": mat, "mode": 4}]}));
        nodes.push(json!({"name": sanitize(&m.name), "mesh": gmeshes.len() - 1, "skin": usize::from(is_weapon)}));
        mesh_nodes.push(nodes.len() - 1);
    }
    if gmeshes.is_empty() {
        return Err("nothing to write: no mesh survived the fit".into());
    }
    let mut joints: Vec<usize> = (1..=nb).collect();
    joints.extend(marker);
    let mut scene_nodes = vec![0usize];
    scene_nodes.extend(&mesh_nodes);
    while g.bin.len() % 4 != 0 {
        g.bin.push(0);
    }
    let mut skins = vec![json!({"joints": joints, "inverseBindMatrices": ibm_acc, "skeleton": roots_first(&rf.bones)})];
    if let Some((ni, wibm)) = weapon_skin {
        skins.push(json!({"joints": [ni], "inverseBindMatrices": wibm, "skeleton": roots_first(&rf.bones)}));
    }
    let root = json!({
        "asset": {"version": "2.0", "generator": "xivsim-skinfit"},
        "scene": 0,
        "scenes": [{"nodes": scene_nodes}],
        "nodes": nodes,
        "skins": skins,
        "meshes": gmeshes,
        "materials": mats,
        "accessors": g.accessors,
        "bufferViews": g.views,
        "buffers": [{"byteLength": g.bin.len()}],
    });
    let mut js = serde_json::to_vec(&root).map_err(|e| e.to_string())?;
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + g.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(js.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&js);
    out.extend_from_slice(&(g.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&g.bin);
    Ok(Written { glb: out, textures })
}

fn roots_first(b: &[crate::refskel::RefBone]) -> usize {
    b.iter().position(|x| x.parent.is_none()).map(|i| i + 1).unwrap_or(1)
}

/// `c0801` -> 801 (the numeric GenderRace of the blob).
pub fn gender_race(race: &str) -> i64 {
    race.trim_start_matches('c').parse::<i64>().unwrap_or(0)
}

/// `index_extra`: more lines of the `[player."<id>"]` table (class, weapon set, drawn-weapon clips; see `lib.rs`), `notes`: comment
/// lines for the snippet (party seat, files to collect).
pub fn write_folder(out: &Path, name: &str, race: &str, w: &Written, source: &Value, index_extra: &str, notes: &str, allow_sharing: bool) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    let put = |p: &Path, data: &[u8], files: &mut Vec<String>| -> Result<(), String> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        files.push(p.strip_prefix(out).unwrap_or(p).to_string_lossy().replace('\\', "/"));
        Ok(())
    };
    put(&out.join(format!("{name}.glb")), &w.glb, &mut files)?;
    let blob = json!({
        "GenderRace": gender_race(race),
        "Skeleton": {"Transform": {"Translation": [0, 0, 0], "Rotation": [0, 0, 0, 1], "Scale": [1, 1, 1]}},
        "Models": [],
        "Attaches": [],
        "SharingAllowed": allow_sharing,
        "SkinFit": source,
    });
    put(&out.join(format!("{name}_blob.json")), serde_json::to_string_pretty(&blob).map_err(|e| e.to_string())?.as_bytes(), &mut files)?;
    for (p, img) in &w.textures {
        let path = out.join("cache").join(p);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        img.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        files.push(format!("cache/{p}"));
    }
    let id = sanitize(name).to_lowercase();
    let snippet = format!(
        "# Paste into the pack's game/index.toml (or the layer that carries your players), copy this folder to players/{id}\n# then name it in party.toml: [role.<seat>] player = \"{id}\"\n{notes}[player.\"{id}\"]\nfolder = \"players/{id}\"\nrace = \"{race}\"\ngender_race = \"{}\"\nsource = \"{name}\"\n{index_extra}",
        gender_race(race)
    );
    put(&out.join("index-snippet.toml"), snippet.as_bytes(), &mut files)?;
    Ok(files)
}
