//! Monsters and demihumans: `.mdl` (LOD 0, submeshes filtered by the IMC attribute mask) + `.mtrl` + `.tex`, read raw.
//!
//! Material rules (characterlegacy.shpk, the package of every TEA boss material): `ref/model_port/01_variants_used.md`
//! (key sets A / B / C from the material keys, samplers by id), `02_pixel_shaders.md` (formulas, colour table layout),
//! `04_transparency_ice_carrier.md` (opaque unless shader flags & 0x30). The pixel formulas themselves are in
//! `xiv_model.wesl`.

use std::collections::BTreeMap;

use bevy::math::{Mat4, Vec4};
use xivsim_xivformats::imc::submesh_filter;
use xivsim_xivformats::mdl::{usage, vertex_type, MdlFile};
use xivsim_xivformats::mtrl::{ColorTable, MtrlFile};
use xivsim_xivformats::tex::TexFile;

use super::cpu::{CpuJoint, CpuMaterial, CpuMesh, CpuModel, CpuTexture};
use super::load::{FileReader, MonsterSpec};
use super::material::{AlphaKind, ShaderKind, XivMaterialUniform};

/// Sampler ids (CRC of the names; 01 §0, Penumbra ids).
pub const SAMPLER_DIFFUSE: u32 = 0x1153_06BE;
pub const SAMPLER_NORMAL: u32 = 0x0C5E_C1F1;
pub const SAMPLER_MASK: u32 = 0x8A4E_82B6;
pub const SAMPLER_INDEX: u32 = 0x565F_8FD8;
/// Material keys (01 §1).
const KEY_DIFFUSE: u32 = 0xB616_DC5A;
const KEY_DIFFUSE_ON: u32 = 0x600E_F9DF;
const KEY_MASK_FULL: u32 = 0xC8BD_1DEF;
const KEY_MASK_FULL_ON: u32 = 0xA02F_4828;
/// Material constants (02 §0): g_AlphaThreshold cb0[0].w, cb0[15].x (vertex alpha mix), cb0[11].x (set C lobe switch).
const C_ALPHA_THRESHOLD: u32 = 0x29AC_0223;
const C_VERTEX_ALPHA_MIX: u32 = 0xAD94_E254;
const C_LOBE_SWITCH: u32 = 0x15B7_0E35;

fn file_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Pack-relative paths of game paths, for [`super::load::read_many`].
pub(super) fn game_paths(paths: &[String]) -> Vec<String> {
    paths.iter().map(|p| format!("game/{}", p.trim_start_matches('/'))).collect()
}


/// Colour table rows into the uniform. Dawntrail layout (32 rows x 32 halves; the 2048-byte tables of every TEA
/// material, 01 §0): T0 = halves 0-3 (diffuse rgb, P), T1 = 4-7 (specular rgb, S7), T2 = 8-11 (emissive) (02 §1).
/// Legacy layout (16 x 16, Penumbra `LegacyColorTableRow`): diffuse 0-2, specular strength 3, specular 4-6, gloss 7,
/// emissive 8-10: the same fields at other places (no TEA monster file has it; OPEN for its row selection).
pub fn table_into(t: &ColorTable, u: &mut XivMaterialUniform) -> bool {
    let Some((rows, _)) = t.shape() else { return false };
    let g = |r: usize, i: usize| t.get(r, i).unwrap_or(0.0);
    for r in 0..32 {
        let s = r.min(rows - 1);
        let (p, s7) = if t.is_dawntrail() { (g(s, 3), g(s, 7)) } else { (g(s, 7), g(s, 3)) };
        u.row_diffuse[r] = Vec4::new(g(s, 0), g(s, 1), g(s, 2), p);
        u.row_specular[r] = Vec4::new(g(s, 4), g(s, 5), g(s, 6), s7);
        u.row_emissive[r] = Vec4::new(g(s, 8), g(s, 9), g(s, 10), rows as f32);
    }
    true
}

/// Decodes every complete mip of a TEX to RGBA8 (CPU: the same path natively and on the web, render-vfx.md §3).
pub fn decode_tex(path: &str, bytes: &[u8], nearest: bool) -> Result<CpuTexture, String> {
    let t = TexFile::parse(bytes).map_err(|e| format!("{path}: {e}"))?;
    let mut mips = Vec::new();
    for (i, _) in t.complete_mips().enumerate() {
        match t.decode_rgba8(i) {
            Ok(d) => mips.push(d),
            Err(e) if i == 0 => return Err(format!("{path}: {e}")),
            Err(_) => break,
        }
    }
    Ok(CpuTexture { path: path.to_string(), width: t.width(), height: t.height(), mips, nearest })
}

pub async fn load(reader: &dyn FileReader, spec: MonsterSpec) -> Result<CpuModel, String> {
    let mut model = CpuModel { name: spec.name.clone(), scale: spec.scale, hide_body: spec.hide_body, ..Default::default() };
    if spec.hide_body {
        model.notes.push("body mesh not drawn (models.toml draw = false: its look is its model effect); joints kept for bone-bound effects".into());
    }

    // materials of the variant, by file name
    let mut mtrls: BTreeMap<String, (String, MtrlFile)> = BTreeMap::new();
    let mtrl_bytes = super::load::read_many(reader, &game_paths(&spec.materials)).await;
    for (p, bytes) in spec.materials.iter().zip(mtrl_bytes) {
        match bytes.and_then(|b| MtrlFile::parse(&b).map_err(|e| format!("{p}: {e}"))) {
            Ok(m) => {
                mtrls.insert(file_name(p).to_string(), (p.clone(), m));
            }
            Err(e) => model.notes.push(format!("material {p} not loaded ({e}): flat grey")),
        }
    }

    // textures used by those materials (each read once)
    let mut tex_index: BTreeMap<String, Option<usize>> = BTreeMap::new();
    let mut tex_need: Vec<(&str, bool)> = Vec::new();
    for (_, m) in mtrls.values() {
        for sampler in [SAMPLER_DIFFUSE, SAMPLER_NORMAL, SAMPLER_MASK, SAMPLER_INDEX] {
            let Some(path) = m.sampler_texture(sampler) else { continue };
            if !tex_need.iter().any(|(q, _)| *q == path) {
                tex_need.push((path, sampler == SAMPLER_INDEX));
            }
        }
    }
    let tex_paths: Vec<String> = tex_need.iter().map(|(p, _)| p.to_string()).collect();
    let tex_bytes = super::load::read_many(reader, &game_paths(&tex_paths)).await;
    super::load::probe(&format!("monster {}: {} tex read ({:.1} MB raw)", model.name, tex_bytes.len(), tex_bytes.iter().map(|b| b.as_ref().map_or(0, |b| b.len())).sum::<usize>() as f64 / 1048576.0));
    for ((path, index), bytes) in tex_need.into_iter().zip(tex_bytes) {
        let idx = match bytes.and_then(|b| decode_tex(path, &b, index)) {
            Ok(t) => {
                model.textures.push(t);
                Some(model.textures.len() - 1)
            }
            Err(e) => {
                model.notes.push(format!("texture {path} not loaded: {e}"));
                None
            }
        };
        tex_index.insert(path.to_string(), idx);
    }

    // one CpuMaterial per mtrl file name, plus a flat one for unknown names
    let mut mat_of: BTreeMap<String, usize> = BTreeMap::new();
    for (name, (path, m)) in &mtrls {
        let mat = material(path, m, &tex_index, &model.textures, spec.emissive_color.unwrap_or(1.0), &mut model.notes);
        model.materials.push(mat);
        mat_of.insert(name.clone(), model.materials.len() - 1);
    }
    let flat = {
        model.materials.push(CpuMaterial {
            name: "flat".into(),
            kind: ShaderKind::Flat,
            params: XivMaterialUniform::default(),
            textures: [None; 5],
            cull_back: false,
            alpha: AlphaKind::Opaque,
            hidden: false,
        });
        model.materials.len() - 1
    };

    super::load::probe(&format!("monster {}: textures decoded ({:.1} MB)", model.name, model.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0));
    let mdl_bytes = super::load::read_many(reader, &game_paths(&spec.mdl)).await;
    for (mdl_path, bytes) in spec.mdl.iter().zip(mdl_bytes) {
        let bytes = bytes?;
        let mdl = MdlFile::parse(&bytes).map_err(|e| format!("{mdl_path}: {e}"))?;
        let attrs = mdl.attribute_names();
        let hidden: Vec<&str> = spec.hide_attributes.iter().map(String::as_str).collect();
        let keep = spec.attribute_mask.map(|m| submesh_filter(&attrs, m, &hidden));
        if model.bones.is_empty() {
            model.bones = mdl.bone_names();
        }
        for mi in mdl.lod_meshes(0) {
            let g = match mdl.mesh_geometry(0, mi) {
                Ok(g) => g,
                Err(e) => {
                    model.notes.push(format!("{mdl_path} mesh {mi}: {e}"));
                    continue;
                }
            };
            let idx = match mdl.mesh_indices_filtered(0, mi, keep.as_ref().map(|k| k as &dyn Fn(u32) -> bool)) {
                Ok(i) => i,
                Err(e) => {
                    model.notes.push(format!("{mdl_path} mesh {mi}: {e}"));
                    continue;
                }
            };
            if idx.is_empty() {
                continue;
            }
            // Tangent1 stored as unsigned bytes: (t * 2 - 1); w = binormal sign (20 §7: B = w cross(T, N))
            let decl = &mdl.vertex_declarations[mi];
            let tan_unorm = decl
                .elements
                .iter()
                .find(|e| e.usage == usage::TANGENT1)
                .is_some_and(|e| matches!(e.ty, vertex_type::NBYTE4 | vertex_type::UBYTE4));
            let tan_bytes = decl.elements.iter().find(|e| e.usage == usage::TANGENT1).is_some_and(|e| e.ty == vertex_type::UBYTE4);
            let n = g.positions.len();
            let tangents: Vec<[f32; 4]> = match &g.tangents {
                Some(t) => t
                    .iter()
                    .map(|v| {
                        let v = if tan_bytes { v.map(|x| x / 255.0) } else { *v };
                        if tan_unorm {
                            [v[0] * 2.0 - 1.0, v[1] * 2.0 - 1.0, v[2] * 2.0 - 1.0, if v[3] > 0.5 { 1.0 } else { -1.0 }]
                        } else {
                            [v[0], v[1], v[2], if v[3] < 0.0 { -1.0 } else { 1.0 }]
                        }
                    })
                    .collect(),
                None => {
                    model.notes.push(format!("{mdl_path} mesh {mi}: no tangent: normal map not applied"));
                    vec![[0.0; 4]; n]
                }
            };
            let mname = file_name(&g.material).to_string();
            let material = match mat_of.get(&mname) {
                Some(&m) => m,
                None => {
                    model.notes.push(format!("{mdl_path} mesh {mi}: material {} not in the index for this variant: flat", g.material));
                    flat
                }
            };
            // skin: the model bones this mesh uses, as model joints (by name, shared across meshes and .mdl files);
            // rest and inverse bind are set from the skeleton once every mesh is read (below)
            let mut skin: Vec<(usize, Mat4)> = Vec::new();
            let mut joints = Vec::new();
            if g.skinned {
                let names = mdl.bone_names();
                let mut local: BTreeMap<u16, u16> = BTreeMap::new();
                for j in &g.joints {
                    let mut out = [0u16; 4];
                    for k in 0..4 {
                        let b = j[k];
                        out[k] = *local.entry(b).or_insert_with(|| {
                            let name = names.get(b as usize).cloned().unwrap_or_else(|| format!("#{b}"));
                            let slot = match model.joints.iter().position(|x| x.name == name) {
                                Some(s) => s,
                                None => {
                                    model.joints.push(CpuJoint { name, rest: Mat4::IDENTITY, ancestors: Vec::new(), weapon: None });
                                    model.joints.len() - 1
                                }
                            };
                            skin.push((slot, Mat4::IDENTITY));
                            (skin.len() - 1) as u16
                        });
                    }
                    joints.push(out);
                }
            }
            model.meshes.push(CpuMesh {
                name: format!("{} mesh {mi}", file_name(mdl_path)),
                normals: g.normals.iter().map(|v| {
                    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    if l > 1e-6 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] }
                }).collect(),
                positions: g.positions,
                uv0: g.uvs.iter().map(|u| [u[0], u[1]]).collect(),
                uv1: g.uvs.iter().map(|u| [u[2], u[3]]).collect(),
                tangents,
                colors: g.colors,
                joints,
                weights: g.weights,
                indices: idx.into_iter().map(u32::from).collect(),
                material,
                skin,
            });
        }
    }
    if model.meshes.is_empty() {
        return Err(format!("{}: no mesh left after the attribute filter", spec.name));
    }
    bind_to_skeleton(reader, &spec, &mut model).await;
    model.note_joint_fidelity();
    Ok(model)
}

/// Skinning convention (docs/tech/animation.md, [`super::anim::reference_rest`]): each joint rests at its bone's
/// reference model-space matrix of the `.sklb` and its inverse bind is the inverse of that matrix, so rest x inverse
/// bind = identity and the LOD 0 vertices (stored in the skeleton's reference pose) draw as they are. A joint whose bone
/// the skeleton lacks, or a model without a skeleton in the index, keeps identity rest and bind (drawn as stored; an
/// animation cannot move it) and gets a note.
async fn bind_to_skeleton(reader: &dyn FileReader, spec: &MonsterSpec, model: &mut CpuModel) {
    if model.joints.is_empty() {
        return;
    }
    let Some(a) = &spec.anim else {
        model.notes.push("no skeleton in the index: joints keep identity rest / bind (static)".into());
        return;
    };
    let mut notes = Vec::new();
    let rig = match super::anim::load_rig(reader, &a.skeletons, &mut notes).await {
        Ok((rig, _)) => rig,
        Err(e) => {
            model.notes.push(format!("skeleton not loaded ({e}): joints keep identity rest / bind (static)"));
            return;
        }
    };
    model.notes.extend(notes);
    let reference = rig.reference_model_space();
    let mut missing = Vec::new();
    for j in &mut model.joints {
        match super::anim::reference_rest(&rig, &reference, &j.name) {
            Some((rest, _)) if !(rest.determinant().abs() > 1e-12) => missing.push(format!("{} (singular)", j.name)),
            Some((rest, ancestors)) => {
                j.rest = rest;
                j.ancestors = ancestors;
            }
            None => missing.push(j.name.clone()),
        }
    }
    if !missing.is_empty() {
        model.notes.push(format!("model bones not in the skeleton (identity rest / bind): {}", missing.join(", ")));
    }
    let rests: Vec<Mat4> = model.joints.iter().map(|j| j.rest).collect();
    for m in &mut model.meshes {
        for (slot, ibm) in &mut m.skin {
            *ibm = rests.get(*slot).map(|r| r.inverse()).unwrap_or(Mat4::IDENTITY);
        }
    }
}

/// Whether the normal map's blue channel (the coverage input of PS 131 / 136 / 141) has a texel whose coverage
/// `sat(b / threshold)` (`b` alone when the threshold is 0) is below 1/255. Level 0, vertex alpha 1 (02 §3).
fn cut_out(normal: Option<&CpuTexture>, threshold: f32) -> bool {
    let Some(t) = normal else { return false };
    let Some(l0) = t.mips.first() else { return false };
    let min_b = l0.chunks_exact(4).map(|p| p[2]).min().unwrap_or(255) as f32 / 255.0;
    let coverage = if threshold > 0.0 { (min_b / threshold).clamp(0.0, 1.0) } else { min_b };
    coverage < 1.0 / 255.0
}

/// A characterlegacy material: key set, textures, constants, colour table (01, 02, 04).
fn material(
    path: &str,
    m: &MtrlFile,
    tex: &BTreeMap<String, Option<usize>>,
    texs: &[CpuTexture],
    emissive: f32,
    notes: &mut Vec<String>,
) -> CpuMaterial {
    let mut u = XivMaterialUniform::default();
    let t = |s: u32| m.sampler_texture(s).and_then(|p| tex.get(p).copied().flatten());
    let textures = [t(SAMPLER_DIFFUSE), t(SAMPLER_NORMAL), t(SAMPLER_MASK), t(SAMPLER_INDEX), None];
    let set_b = m.key(KEY_DIFFUSE) == Some(KEY_DIFFUSE_ON);
    let set_c = set_b && m.key(KEY_MASK_FULL) == Some(KEY_MASK_FULL_ON);
    let mut kind = if set_c {
        ShaderKind::LegacyC
    } else if set_b {
        ShaderKind::LegacyB
    } else {
        ShaderKind::LegacyA
    };
    if m.shader_package_name != "characterlegacy.shpk" {
        notes.push(format!(
            "{}: shader package {} not documented: characterlegacy key-set formulas applied (OPEN)",
            file_name(path),
            m.shader_package_name
        ));
    }
    let has_table = match &m.color_table {
        Some(ct) => table_into(ct, &mut u),
        None => false,
    };
    if !has_table || textures[3].is_none() {
        notes.push(format!("{}: no colour table or index texture: table row 0 = white", file_name(path)));
    }
    if textures[1].is_none() && textures[0].is_none() && textures[2].is_none() {
        kind = ShaderKind::Flat;
    }
    let c = |id: u32| m.constant(id).and_then(|v| v.first().copied()).unwrap_or(0.0);
    let threshold = c(C_ALPHA_THRESHOLD);
    // flags & 0x30 decide the translucent path (04 §1); 0x0D on every TEA material -> opaque
    let mut alpha = if m.shader_flags & 0x30 != 0 { AlphaKind::Blend } else { AlphaKind::Opaque };
    // The alpha-bearing G-buffer pass (PS 131 / 136 / 141, 02 §3) writes the coverage a = sat(N.b (k (1 - vc.w) + vc.w) /
    // g_AlphaThreshold) and nothing else reads N.b as a cut-out (m0354's feathers: N.b = 0 outside the plumes). A material
    // whose N.b reaches 0 somewhere is drawn with that coverage, texels below 1/255 dropped (the floor of an 8-bit alpha,
    // as in charactertransparency PS 25, 20 §6). Partial coverage stays drawn opaque (OPEN: blending the whole model
    // would sort its body; which pass the game picks per material is not read, 10_alpha_threshold_passes).
    if alpha == AlphaKind::Opaque && cut_out(textures[1].and_then(|i| texs.get(i)), threshold) {
        alpha = AlphaKind::Test;
        notes.push(format!("{}: normal.b cut-out (coverage < 1/255 texels dropped, threshold {threshold})", file_name(path)));
    }
    u.mode = Vec4::new(kind as u32 as f32, alpha as u32 as f32, threshold, c(C_VERTEX_ALPHA_MIX));
    u.has = Vec4::new(
        textures[0].is_some() as u32 as f32,
        textures[1].is_some() as u32 as f32,
        textures[2].is_some() as u32 as f32,
        (textures[3].is_some() && has_table) as u32 as f32,
    );
    u.misc = Vec4::new(0.0, emissive, c(C_LOBE_SWITCH), 1.0);
    CpuMaterial {
        name: file_name(path).to_string(),
        kind,
        params: u,
        textures,
        cull_back: m.hide_backfaces(),
        alpha,
        hidden: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(b: &[u8]) -> CpuTexture {
        let px: Vec<u8> = b.iter().flat_map(|&b| [128, 128, b, 255]).collect();
        CpuTexture { path: "n".into(), width: b.len() as u32, height: 1, mips: vec![px], nearest: false }
    }

    #[test]
    fn cut_out_only_when_normal_b_reaches_zero() {
        assert!(cut_out(Some(&normal(&[255, 0, 255])), 0.5));
        assert!(!cut_out(Some(&normal(&[255, 40, 255])), 0.5)); // 40/255 / 0.5 > 1/255: partial coverage, not dropped
        assert!(!cut_out(Some(&normal(&[255, 255])), 0.5));
        assert!(!cut_out(None, 0.5));
    }
}
