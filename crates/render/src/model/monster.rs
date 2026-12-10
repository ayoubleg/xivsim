//! Monsters and demihumans: `.mdl` (LOD 0, submeshes filtered by the IMC attribute mask) + `.mtrl` + `.tex`, read raw.
//!
//! Material rules (characterlegacy.shpk, the package of every TEA boss material): `ref/model_port/01_variants_used.md`
//! (key sets A / B / C from the material keys, samplers by id), `02_pixel_shaders.md` (formulas, colour table layout),
//! `04_transparency_ice_carrier.md` (opaque unless shader flags & 0x30). The pixel formulas themselves are in
//! `xiv_model.wesl`. A dyed part of a dressed human gets its own copy of the material with the dye written into the colour
//! table first (`xivsim_xivformats::dye`, docs/tech/chara-import.md section 9).

use std::collections::BTreeMap;

use bevy::math::{Mat3, Mat4, Quat, Vec3, Vec4};
use xivsim_xivformats::cmp::CmpFile;
use xivsim_xivformats::eqp::{hair_rule, EqpFile, HairRule, Worn};
use xivsim_xivformats::imc::submesh_filter_slot;
use xivsim_xivformats::mdl::{usage, vertex_type, MdlFile};
use xivsim_xivformats::mtrl::{ColorTable, MtrlFile};
use xivsim_xivformats::pbd::PbdFile;
use xivsim_xivformats::stm::StmFile;
use xivsim_xivformats::tex::TexFile;

use super::cpu::{CpuJoint, CpuMaterial, CpuMesh, CpuModel, CpuTexture};
use super::load::{FileReader, HeldSpec, MonsterSpec};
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
/// `cb0[16].y` of character.shpk: floor of the mask.b diffuse factor (0 in every file read)
const C_MASK_FLOOR: u32 = 0xB61D_7498;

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
        // detail tiles: a Dawntrail table that has one (an alpha above 0 on some row; the TEA and DSR tables have none) turns them on
        if let Some(tl) = t.tile(s) {
            u.row_tile[r] = Vec4::new(tl.layer, tl.alpha, 0.0, 0.0);
            u.row_tmat[r] = Vec4::from_array(tl.matrix);
            if tl.alpha > 0.001 {
                u.tile.x = 1.0;
            }
        }
    }
    true
}

/// Dawntrail rows for the `Character` kind (model_port/30 section 2): everything the lit pass reads from a row, on top of
/// [`table_into`]'s fields: half 11 exposure, 16 roughness, 18 metalness, 19 row-blend exponent, 12 to 14 sheen.
pub fn character_table_into(t: &ColorTable, u: &mut XivMaterialUniform) -> bool {
    if !table_into(t, u) || !t.is_dawntrail() {
        return false;
    }
    for r in 0..32 {
        let g = |i: usize| t.get(r, i).unwrap_or(0.0);
        u.row_extra[r] = Vec4::new(g(11), g(16), g(18), g(19));
        u.row_sheen[r] = Vec4::new(g(12), g(13), g(14), 0.0);
        if let Some(tl) = t.tile(r) {
            u.row_tile[r] = Vec4::new(tl.layer, tl.alpha, 0.0, 0.0);
            u.row_tmat[r] = Vec4::from_array(tl.matrix);
        }
        // sphere map (`g_SamplerSphereMap`, characterglass PS 1 l.723-740): half 21 strength, half 27 index of the map
        u.row_tile[r].z = g(21);
        u.row_tile[r].w = g(27);
        if g(21) != 0.0 {
            u.tile.y = 1.0;
        }
    }
    u.tile.x = 1.0;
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
    // the maps of the level lights hold the dressed humans (the party's figures) and no monster `[choisi]`: docs/tech/render-models.md 12 quater
    let casts_light_shadow = !spec.part_slots.is_empty();
    let mut model = CpuModel { name: spec.name.clone(), scale: spec.scale, hide_body: spec.hide_body, casts_light_shadow, ..Default::default() };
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
    let mut slicer = super::load::Slicer::new();
    for ((path, index), bytes) in tex_need.into_iter().zip(tex_bytes) {
        slicer.tick().await;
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

    // dye templates (only a figure with a dyed part reads them): `.stm` files, older then newer (docs/tech/chara-import.md section 9)
    let mut stm: [Option<StmFile>; 2] = [None, None];
    if spec.part_dyes.iter().any(|d| *d != [0, 0]) {
        let read = super::load::read_many(reader, &game_paths(&spec.dye_templates)).await;
        for (i, (p, bytes)) in spec.dye_templates.iter().zip(read).take(2).enumerate() {
            match bytes.and_then(|b| StmFile::parse(&b).map_err(|e| format!("{p}: {e}"))) {
                Ok(f) => stm[i] = Some(f),
                Err(e) => model.notes.push(format!("dye templates {p} not loaded ({e}): the pieces that use them stay undyed")),
            }
        }
        if spec.dye_templates.is_empty() {
            model.notes.push("a part is dyed but the index names no dye template file: nothing is dyed".into());
        }
    }

    // customise colours of a dressed human: `human.cmp` + the BNpcCustomize indices (docs/tech/render-models.md "Humains")
    let mut colors = None;
    if let Some(c) = &spec.colors {
        let read = super::load::read_many(reader, &game_paths(std::slice::from_ref(&c.cmp))).await.pop();
        match read.unwrap_or_else(|| Err("not read".into())).and_then(|b| CmpFile::parse(&b).map_err(|e| format!("{}: {e}", c.cmp))) {
            Ok(f) => {
                colors = super::human::HumanColors::from_cmp(&f, c);
                if colors.is_none() {
                    model.notes.push(format!("customise colours: tribe {} / gender {} or an index is outside {}: neutral white", c.tribe, c.gender, c.cmp));
                }
            }
            Err(e) => model.notes.push(format!("customise colours not loaded ({e}): neutral white")),
        }
    }
    // face paint: the decal of the chosen paint, layered by the face skin material (`human::material`)
    if let (Some(c), Some(h)) = (&spec.colors, colors.as_mut()) {
        // 8.0 extended branch: the mirror bit is drawn (u = 1 - uv1.x, chara-8.0-shaders.md 2.3) and layers 2 and 3 are loaded
        if let Some(e) = h.ext {
            for (k, slot) in (0..3).zip(std::iter::once(&mut h.decal_tex).chain(h.decal_ext_tex.iter_mut())) {
                let n = e.pattern[k];
                if n == 0 {
                    continue;
                }
                let path = format!("chara/common/texture/decal_face/_decal_{n}.tex");
                let read = super::load::read_many(reader, &game_paths(std::slice::from_ref(&path))).await.pop().unwrap_or_else(|| Err("not read".into()));
                match read.and_then(|b| decode_tex(&path, &b, false)) {
                    Ok(t) => {
                        model.textures.push(t);
                        *slot = Some(model.textures.len() - 1);
                        model.notes.push(format!("face paint layer {} pattern {n}: {path}", k + 1));
                    }
                    Err(err) => model.notes.push(format!("face paint layer {} pattern {n} not drawn ({err})", k + 1)),
                }
            }
        } else if c.paint != 0 && !c.paint_decal.is_empty() {
            let read = super::load::read_many(reader, &game_paths(std::slice::from_ref(&c.paint_decal))).await.pop().unwrap_or_else(|| Err("not read".into()));
            match read.and_then(|b| decode_tex(&c.paint_decal, &b, false)) {
                Ok(t) => {
                    model.textures.push(t);
                    h.decal_tex = Some(model.textures.len() - 1);
                    model.notes.push(format!("face paint {} colour {}: {}{}", c.paint, c.paint_color, c.paint_decal, if c.paint_reversed { " (mirrored)" } else { "" }));
                }
                Err(e) => model.notes.push(format!("face paint {} not drawn ({e})", c.paint)),
            }
        }
    }

    // one CpuMaterial per mtrl file name, plus a flat one for unknown names
    let mut mat_of: BTreeMap<String, usize> = BTreeMap::new();
    for (name, (path, m)) in &mtrls {
        let mat = material(path, m, &tex_index, &model.textures, spec.emissive_color.unwrap_or(1.0), colors.as_ref(), spec.colors.is_some(), &mut model.notes);
        model.materials.push(mat);
        mat_of.insert(name.clone(), model.materials.len() - 1);
    }
    let flat = {
        model.materials.push(CpuMaterial {
            name: "flat".into(),
            kind: ShaderKind::Flat,
            params: XivMaterialUniform::default(),
            textures: [None; 7],
            cull_back: false,
            alpha: AlphaKind::Opaque,
            hidden: false,
        });
        model.materials.len() - 1
    };

    super::load::probe(&format!("monster {}: textures decoded ({:.1} MB)", model.name, model.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0));
    // body deformers of a dressed human (docs/tech/render-models.md "Humains")
    let pbd = match &spec.deform {
        Some(d) => {
            let b = super::load::read_many(reader, &game_paths(std::slice::from_ref(&d.pbd))).await.pop();
            match b.unwrap_or_else(|| Err("not read".into())).and_then(|b| PbdFile::parse(&b).map_err(|e| format!("{}: {e}", d.pbd))) {
                Ok(p) => Some(p),
                Err(e) => {
                    model.notes.push(format!("body deformers not loaded ({e}): parts drawn as their files are, on the wearer's skeleton"));
                    None
                }
            }
        }
        None => None,
    };
    // seams the worn pieces cover, and whether a hat hides the hair (docs/tech/render-models.md "Humains")
    let mut seams: Vec<String> = spec.hide_attributes.clone();
    let mut hair_hidden = false;
    if let Some(w) = &spec.worn {
        let read = super::load::read_many(reader, &game_paths(std::slice::from_ref(&w.eqp))).await.pop();
        match read.unwrap_or_else(|| Err("not read".into())).and_then(|b| EqpFile::parse(&b).map_err(|e| format!("{}: {e}", w.eqp))) {
            Ok(eqp) => {
                let worn = Worn::from_sets(&eqp, w.body, w.legs, w.hands, w.feet, w.head);
                seams.extend(worn.covered(w.race).into_iter().map(String::from));
                hair_hidden = worn.head.is_some_and(|h| hair_rule(h, w.race) == HairRule::Hidden);
                model.notes.push(format!("worn sets cover seams {:?}{}", seams, if hair_hidden { ", hair hidden by the head piece" } else { "" }));
            }
            Err(e) => model.notes.push(format!("equipment parameters not loaded ({e}): no seam hidden")),
        }
    }
    // weapons held: bone and offset of the weapon type's attach state in the race's `.atch` (docs/tech/render-models.md "Humains")
    let held = match &spec.held {
        Some(h) => held_placements(reader, h, &mut model.notes).await,
        None => BTreeMap::new(),
    };
    if let Some(h) = &spec.held {
        for &(part, set, off_hand) in &h.parts {
            if let Some(p) = held.get(&part) {
                model.held.push(super::cpu::HeldFrame {
                    set,
                    off_hand,
                    bone: p.bone.clone(),
                    local: p.local,
                    hidden: false,
                    joint: held_joint(part),
                    states: std::sync::Arc::new(p.states.clone()),
                });
            }
        }
    }
    let mut held_meshes: Vec<(usize, usize)> = Vec::new();
    // weapons dressed by their own skeleton: the rest pose of each (floating weapons are not drawn in their reference pose)
    let mut rests: BTreeMap<u32, super::anim::WeaponRest> = BTreeMap::new();
    if let Some(h) = &spec.held {
        for r in &h.rigs {
            if let Some(w) = super::anim::load_weapon_rest(reader, r, &mut model.notes).await {
                rests.insert(r.set, w);
            }
        }
    }
    let mut dyed: BTreeMap<(usize, [u8; 2]), usize> = BTreeMap::new();
    let mut deformed = 0usize;
    let mdl_bytes = super::load::read_many(reader, &game_paths(&spec.mdl)).await;
    for (part, (mdl_path, bytes)) in spec.mdl.iter().zip(mdl_bytes).enumerate() {
        slicer.tick().await;
        if hair_hidden && spec.part_slots.get(part).is_some_and(|s| s == "hair") {
            continue;
        }
        // a held weapon the tables do not place is left out (the note says why)
        if spec.held.as_ref().is_some_and(|h| h.parts.iter().any(|p| p.0 == part)) && !held.contains_key(&part) {
            continue;
        }
        // a dressed human is many files: one that fails to read or parse is left out with a note (a monster has one, whose
        // failure stays fatal)
        let parsed = bytes.and_then(|b| MdlFile::parse(&b).map_err(|e| format!("{mdl_path}: {e}")));
        let mdl = match parsed {
            Ok(m) => m,
            Err(e) if spec.part_attribute_masks.is_empty() => return Err(e),
            Err(e) => {
                model.notes.push(format!("part {mdl_path} not loaded ({e})"));
                continue;
            }
        };
        let attrs = mdl.attribute_names();
        let hidden: Vec<&str> = seams.iter().map(String::as_str).collect();
        let mask = spec.part_attribute_masks.get(part).copied().unwrap_or(spec.attribute_mask);
        // no IMC mask (body, face, hair) = every lettered attribute shown, but the covered seams still go
        let head = spec.part_slots.get(part).is_some_and(|s| s == "head");
        let keep = match (mask, hidden.is_empty()) {
            (Some(m), _) => Some(submesh_filter_slot(&attrs, m, &hidden, head)),
            (None, false) if spec.worn.is_some() => Some(submesh_filter_slot(&attrs, 0xFFFF, &hidden, head)),
            _ => None,
        };
        let part_moved = match (&pbd, spec.deform.as_ref().and_then(|d| d.from.get(part).copied().flatten().map(|f| (f, d.to)))) {
            (Some(p), Some((from, to))) => p.between(from, to),
            _ => None,
        };
        if model.bones.is_empty() {
            model.bones = mdl.bone_names();
        }
        for mi in mdl.lod_meshes(0) {
            let mut g = match mdl.mesh_geometry(0, mi) {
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
                if std::env::var_os("XIVSIM_MESH_TRACE").is_some() {
                    eprintln!("MESH_TRACE {} mesh {mi}: material {} -> no index left after the attribute filter (mask {mask:?}, hidden {hidden:?}): not drawn", file_name(mdl_path), g.material);
                }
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
            let mut tangents: Vec<[f32; 4]> = match &g.tangents {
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
            if let (Some(moved), true) = (&part_moved, g.skinned) {
                let names = mdl.bone_names();
                if super::deform::deform_mesh(moved, &names, &mut g.positions, &mut g.normals, &mut tangents, &g.joints, &g.weights) > 0 {
                    deformed += 1;
                }
            }
            let mname = file_name(&g.material).to_string();
            // a garment made for another race names that race's skin (`mt_c0101b0001_a`); the index lists the skin of the first
            // race of the wearer's lineage that has one (docs/tech/collect.md): same slot, whatever the code
            let skin_of_lineage = skin_slot(&mname).and_then(|slot| mat_of.iter().find(|(k, _)| skin_slot(k) == Some(slot)).map(|(_, &m)| m));
            let mut material = match mat_of.get(&mname).copied().or(skin_of_lineage) {
                Some(m) => m,
                None => {
                    model.notes.push(format!("{mdl_path} mesh {mi}: material {} not in the index for this variant: flat", g.material));
                    flat
                }
            };
            // a dyed part draws its own copy of the material, with the dye applied to the colour table
            let stains = spec.part_dyes.get(part).copied().unwrap_or([0, 0]);
            if stains != [0, 0] && material != flat {
                let key = (material, stains);
                material = match dyed.get(&key) {
                    Some(&m) => m,
                    None => {
                        let variant = mat_of.iter().find(|(_, &i)| i == material).and_then(|(n, _)| mtrls.get(n)).map(|(p, m)| {
                            let mut m = m.clone();
                            let r = xivsim_xivformats::dye::apply(&mut m, stains, xivsim_xivformats::dye::Templates { old: stm[0].as_ref(), new: stm[1].as_ref() });
                            (p.clone(), m, r)
                        });
                        let made = match variant {
                            Some((p, m, r)) if r.rows_dyed > 0 => {
                                model.notes.push(format!("{}: dyed {} / {} ({} rows)", file_name(&p), stains[0], stains[1], r.rows_dyed));
                                if !r.missing_templates.is_empty() {
                                    model.notes.push(format!("{}: dye templates {:?} are in neither template file: those rows stay undyed", file_name(&p), r.missing_templates));
                                }
                                let mat = self::material(&p, &m, &tex_index, &model.textures, spec.emissive_color.unwrap_or(1.0), colors.as_ref(), spec.colors.is_some(), &mut model.notes);
                                model.materials.push(mat);
                                model.materials.len() - 1
                            }
                            Some((p, m, r)) => {
                                if m.color_table.is_some() && (m.dye_table.is_none() || !r.missing_templates.is_empty()) {
                                    model.notes.push(format!(
                                        "{}: asked for dye {} / {} but {}: left undyed",
                                        file_name(&p),
                                        stains[0],
                                        stains[1],
                                        if r.missing_templates.is_empty() { "the material has no dye table".to_string() } else { format!("templates {:?} are in neither template file", r.missing_templates) }
                                    ));
                                }
                                material
                            }
                            None => material,
                        };
                        dyed.insert(key, made);
                        made
                    }
                };
            }
            if std::env::var_os("XIVSIM_MESH_TRACE").is_some() {
                let m = &model.materials[material];
                let (vmin, vmax) = g.colors.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c[3]), hi.max(c[3])));
                eprintln!("MESH_TRACE   vertex colour alpha {vmin:.3}..{vmax:.3}");
                eprintln!(
                    "MESH_TRACE {} mesh {mi}: material {} -> {} ({:?}, alpha {:?}, hidden {}), {} vertices, {} indices, attributes {:?}",
                    file_name(mdl_path),
                    g.material,
                    m.name,
                    m.kind,
                    m.alpha,
                    m.hidden,
                    n,
                    idx.len(),
                    attrs
                );
            }
            // skin: the model bones this mesh uses, as model joints (by name, shared across meshes and .mdl files);
            // rest and inverse bind are set from the skeleton once every mesh is read (below)
            let mut skin: Vec<(usize, Mat4)> = Vec::new();
            let mut joints = Vec::new();
            if held.contains_key(&part) {
                let set = spec.held.as_ref().and_then(|h| h.parts.iter().find(|p| p.0 == part)).map(|p| p.1);
                if let (Some(rest), true) = (set.and_then(|s| rests.get(&s)), g.skinned) {
                    let names = mdl.bone_names();
                    skin_to_rest(rest, &names, &mut g.positions, &mut g.normals, &mut tangents, &g.joints, &g.weights);
                }
                // a held weapon rides rigidly on its attach bone: one influence of weight 1 (placed once the skeleton is read)
                let jname = held_joint(part);
                let slot = match model.joints.iter().position(|x| x.name == jname) {
                    Some(s) => s,
                    None => {
                        model.joints.push(CpuJoint { name: jname, rest: Mat4::IDENTITY, ancestors: Vec::new(), weapon: None });
                        model.joints.len() - 1
                    }
                };
                skin.push((slot, Mat4::IDENTITY));
                joints = vec![[0u16; 4]; n];
                g.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
                held_meshes.push((model.meshes.len(), part));
            } else if g.skinned {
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
            let normals: Vec<[f32; 3]> = g.normals.iter().map(|v| {
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                if l > 1e-6 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] }
            }).collect();
            let mut uv1: Vec<[f32; 2]> = g.uvs.iter().map(|u| [u[2], u[3]]).collect();
            // hair of lighting type HAIR: the strand direction (`Tangent2`) rides in the tangent slot so the skinning and the world transform
            // of the vertex stage carry it; the normal-map tangent becomes an angle about the normal in `uv1` (nothing else reads uv1 of hair)
            if model.materials[material].params.hair.x > 0.5 {
                if let Some(flows) = &g.flows {
                    let flows: Vec<[f32; 4]> = flows.iter().map(|v| if tan_unorm { [v[0] * 2.0 - 1.0, v[1] * 2.0 - 1.0, v[2] * 2.0 - 1.0, 1.0] } else { *v }).collect();
                    bake_flow(&normals, &mut tangents, &mut uv1, &flows);
                } else {
                    // no flow in the file: the normal-map tangent stands for it, angle 0
                    for (t, u) in tangents.iter().zip(uv1.iter_mut()) {
                        *u = [0.0, t[3]];
                    }
                }
            }
            model.meshes.push(CpuMesh {
                name: format!("{} mesh {mi}", file_name(mdl_path)),
                normals,
                positions: g.positions,
                uv0: g.uvs.iter().map(|u| [u[0], u[1]]).collect(),
                uv1,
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
    // 8.0 hair shaders (chara-8.0-shaders.md 2.7): the game draws a hair mesh twice, the opaque pass keeps alpha >= g_AlphaThreshold and the
    // lit pass blends the rest with sat(alpha / threshold). The second draw is a copy of the mesh with a blended twin of its material.
    let mut twins: BTreeMap<usize, usize> = BTreeMap::new();
    let mut extra = Vec::new();
    for i in 0..model.meshes.len() {
        let mi = model.meshes[i].material;
        let mat = &model.materials[mi];
        let hair = matches!(mat.kind, ShaderKind::Hair | ShaderKind::HairFace | ShaderKind::HairLash);
        if !hair || mat.params.ext.x < 0.5 || mat.alpha != AlphaKind::Test || mat.params.mode.z <= 0.0 {
            continue;
        }
        let twin = match twins.get(&mi) {
            Some(&t) => t,
            None => {
                let mut t = model.materials[mi].clone();
                t.alpha = AlphaKind::Blend;
                t.params.has.w = 1.0;
                t.name = format!("{} (translucent pass)", t.name);
                model.materials.push(t);
                twins.insert(mi, model.materials.len() - 1);
                model.materials.len() - 1
            }
        };
        let mut c = model.meshes[i].clone();
        c.name = format!("{} (translucent pass)", c.name);
        c.material = twin;
        extra.push(c);
    }
    if !extra.is_empty() {
        model.notes.push(format!("{} hair meshes drawn a second time for the translucent pass (8.0)", extra.len()));
        model.meshes.extend(extra);
    }
    if deformed > 0 {
        model.notes.push(format!("{deformed} meshes moved onto the wearer's body by human.pbd"));
    }
    if model.meshes.is_empty() {
        return Err(format!("{}: no mesh left after the attribute filter", spec.name));
    }
    bind_to_skeleton(reader, &spec, &mut model, &held, &held_meshes).await;
    resolve_tweaks(&spec, &mut model);
    model.note_joint_fidelity();
    load_tiles(reader, &mut model).await;
    load_sphere(reader, &mut model).await;
    Ok(model)
}

/// The sphere map array (`chara/common/texture/sphere_d_array.tex`), read once for a model when one of its materials has a sphere
/// strength. A pack without it leaves the materials as they were: no reflection, no error (the flag goes back to 0, one note).
pub(super) async fn load_sphere(reader: &dyn FileReader, model: &mut CpuModel) {
    if !model.materials.iter().any(|m| m.params.tile.y > 0.5) {
        return;
    }
    let read = super::load::read_many(reader, &game_paths(&[SPHERE_ARRAY.to_string()])).await.pop().unwrap_or_else(|| Err("not read".into()));
    match read.and_then(|b| decode_array(SPHERE_ARRAY, &b)) {
        Ok(mut a) => {
            a.clamp = true;
            model.sphere = Some(a);
        }
        Err(e) => {
            model.notes.push(format!("sphere map not drawn ({e})"));
            for m in &mut model.materials {
                m.params.tile.y = 0.0;
            }
        }
    }
}

/// `g_SamplerSphereMap`: 32 layers of 256 x 256.
pub const SPHERE_ARRAY: &str = "chara/common/texture/sphere_d_array.tex";

/// The two tile arrays of the colour tables (`chara/common/texture/tile_orb_array.tex`, `tile_norm_array.tex`), read once for a
/// model when one of its materials takes tiles. A pack without them (an older pack, a game without the files) leaves every material
/// as it was before the tiles: the flag goes back to 0 and a note says so.
async fn load_tiles(reader: &dyn FileReader, model: &mut CpuModel) {
    if !model.materials.iter().any(|m| m.params.tile.x > 0.5) {
        return;
    }
    let mut arrays = Vec::new();
    for name in TILE_ARRAYS {
        let read = super::load::read_many(reader, &game_paths(&[name.to_string()])).await.pop().unwrap_or_else(|| Err("not read".into()));
        match read.and_then(|b| decode_array(name, &b)) {
            Ok(a) => arrays.push(a),
            Err(e) => {
                model.notes.push(format!("detail tiles not drawn ({e})"));
                for m in &mut model.materials {
                    m.params.tile.x = 0.0;
                }
                return;
            }
        }
    }
    let norm = arrays.pop().unwrap_or_default();
    let orb = arrays.pop().unwrap_or_default();
    model.tiles = Some((orb, norm));
}

/// `tile_orb_array.tex`, then `tile_norm_array.tex`.
pub const TILE_ARRAYS: [&str; 2] = ["chara/common/texture/tile_orb_array.tex", "chara/common/texture/tile_norm_array.tex"];

/// Every layer of every complete mip level of an array texture, to RGBA8.
pub fn decode_array(path: &str, bytes: &[u8]) -> Result<super::cpu::CpuTexArray, String> {
    let t = TexFile::parse(bytes).map_err(|e| format!("{path}: {e}"))?;
    let layers = t.layers();
    let mut mips = Vec::new();
    for level in 0..t.header.mip_count as usize {
        let mut level_data = Vec::new();
        for layer in 0..layers {
            match t.decode_array_rgba8(level, layer) {
                Ok(d) => level_data.extend_from_slice(&d),
                Err(e) if level == 0 => return Err(format!("{path}: {e}")),
                Err(_) => break,
            }
        }
        let (w, h) = ((t.width() >> level).max(1) as usize, (t.height() >> level).max(1) as usize);
        if level_data.len() != w * h * 4 * layers as usize {
            break;
        }
        mips.push(level_data);
    }
    if mips.is_empty() || layers < 2 {
        return Err(format!("{path}: not an array texture"));
    }
    Ok(super::cpu::CpuTexArray { width: t.width(), height: t.height(), layers, mips, clamp: false })
}

/// Binds the figure's bone tweaks to the model's joints. A bone no mesh is skinned to has no joint: the tweak has nothing to move
/// (the game moves the bone anyway, but no vertex follows it), and a note says so.
fn resolve_tweaks(spec: &MonsterSpec, model: &mut CpuModel) {
    for t in &spec.joint_tweaks {
        let Some(joint) = model.joints.iter().position(|j| j.name == t.bone) else {
            model.notes.push(format!("bone tweak {:?} on {}: no part is skinned to that bone, nothing moves", t.kind, t.bone));
            continue;
        };
        let below = model.joints.iter().enumerate().filter(|(_, j)| j.ancestors.iter().any(|a| *a == t.bone)).map(|(i, _)| i).collect();
        model.tweaks.push(super::cpu::ResolvedTweak { joint, kind: t.kind, below });
        model.notes.push(format!("bone tweak {:?} on {}", t.kind, t.bone));
    }
}

/// The skin slot of a body-skin material file name: `mt_c0101b0001_a.mtrl` -> `b0001_a.mtrl` (any race code).
fn skin_slot(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("mt_c")?.get(4..)?;
    rest.starts_with("b0001_").then_some(rest)
}

/// Puts the hair strand direction (`flows`, `Tangent2`) in the tangent slot and the normal-map tangent as an angle in `uv1`:
/// with `f` the flow made perpendicular to the unit normal `n`, `g = n x f` and `t` the normal-map tangent likewise,
/// `uv1 = (atan2(t.g, t.f), binormal sign)`. The fragment shader rebuilds `t = cos(a) f + sin(a) g` from the transformed `n` and `f`
/// (a rotation about the normal: it survives any rigid transform or skinning of the vertex stage).
fn bake_flow(normals: &[[f32; 3]], tangents: &mut [[f32; 4]], uv1: &mut [[f32; 2]], flows: &[[f32; 4]]) {
    for i in 0..tangents.len().min(flows.len()).min(normals.len()) {
        let n = Vec3::from(normals[i]);
        let perp = |v: [f32; 4]| {
            let v = Vec3::new(v[0], v[1], v[2]);
            (v - n * n.dot(v)).normalize_or_zero()
        };
        let (f, t) = (perp(flows[i]), perp(tangents[i]));
        let g = n.cross(f);
        let a = if f == Vec3::ZERO || t == Vec3::ZERO { 0.0 } else { t.dot(g).atan2(t.dot(f)) };
        uv1[i] = [a, if tangents[i][3] < 0.0 { -1.0 } else { 1.0 }];
        let fl = if f == Vec3::ZERO { Vec3::from([tangents[i][0], tangents[i][1], tangents[i][2]]) } else { f };
        tangents[i] = [fl.x, fl.y, fl.z, 1.0];
    }
}

/// Skins a weapon's vertices (its model's reference pose) to the rest pose of its own rig: `p' = sum w_b S_b p`,
/// `S_b = ref_root x pose_root^-1 x pose_b x ref_b^-1` (identity for a bone the pose leaves where the reference has it). A bone
/// the rig lacks counts as the identity.
fn skin_to_rest(rest: &super::anim::WeaponRest, names: &[String], positions: &mut [[f32; 3]], normals: &mut [[f32; 3]], tangents: &mut [[f32; 4]], joints: &[[u16; 4]], weights: &[[f32; 4]]) {
    let m = |a: &[f32; 16]| Mat4::from_cols_array(a);
    let root = m(&rest.reference[rest.root]) * m(&rest.pose[rest.root]).inverse();
    let skin: Vec<Option<Mat4>> = names
        .iter()
        .map(|n| rest.names.iter().position(|r| r == n).map(|b| root * m(&rest.pose[b]) * m(&rest.reference[b]).inverse()))
        .collect();
    for i in 0..positions.len() {
        let (mut p, mut nrm, mut tan, mut total) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, 0.0f32);
        let (p0, n0) = (Vec3::from(positions[i]), Vec3::from(normals[i]));
        let t0 = tangents.get(i).map(|t| Vec3::new(t[0], t[1], t[2])).unwrap_or(Vec3::ZERO);
        for k in 0..4 {
            let w = weights[i][k];
            if w <= 0.0 {
                continue;
            }
            let s = skin.get(joints[i][k] as usize).copied().flatten().unwrap_or(Mat4::IDENTITY);
            p += w * s.transform_point3(p0);
            nrm += w * s.transform_vector3(n0);
            tan += w * s.transform_vector3(t0);
            total += w;
        }
        if total > 0.0 {
            positions[i] = (p / total).to_array();
            normals[i] = nrm.normalize_or_zero().to_array();
            if let Some(t) = tangents.get_mut(i) {
                let v = tan.normalize_or_zero();
                *t = [v.x, v.y, v.z, t[3]];
            }
        }
    }
}

/// Where each held weapon sits: part index -> (bone of the body, offset in the bone's frame), from the weapon type of its model set
/// (`attach.wtd`) and the race's `.atch` state `h.state`. The type's mirror bit XOR "off hand" decides the mirror image (rule of
/// `animate.rs` for the players, reverse-32 §3). A weapon the tables do not place is absent from the map, with a note.
async fn held_placements(reader: &dyn FileReader, h: &HeldSpec, notes: &mut Vec<String>) -> BTreeMap<usize, Placed> {
    use xivsim_xivformats::weapon::{AttachTable, WeaponTypes, ATTACH_STATES};
    let mut out = BTreeMap::new();
    if h.atch.is_empty() {
        notes.push("held weapons: the race has no attach table in the index: not drawn".into());
        return out;
    }
    let mut read = super::load::read_many(reader, &game_paths(&[h.attach_types.clone(), h.atch.clone()])).await;
    let atch = read.pop().unwrap_or_else(|| Err("not read".into())).and_then(|b| AttachTable::parse(&b).map_err(|e| format!("{}: {e}", h.atch)));
    let types = read.pop().unwrap_or_else(|| Err("not read".into())).and_then(|b| WeaponTypes::parse(&b).map_err(|e| format!("{}: {e}", h.attach_types)));
    let (atch, types) = match (atch, types) {
        (Ok(a), Ok(t)) => (a, t),
        (a, t) => {
            notes.push(format!("held weapons not placed ({}): not drawn", [a.err(), t.err()].into_iter().flatten().collect::<Vec<_>>().join("; ")));
            return out;
        }
    };
    for &(part, set, off_hand) in &h.parts {
        let code = types.stored_code(set);
        let kind = types.folder_code(set);
        // the type key: the weapon set's record of `attach.wtd`, the 3 letters that name a row of the race's table
        // (docs/tech/chara-import.md section 33)
        let mirror = atch.mirror_bit(code).unwrap_or(false) ^ off_hand;
        let pose = |state: usize| {
            let s = atch.placed(code, state, off_hand)?;
            let local = Mat4::from_scale_rotation_translation(Vec3::splat(s.scale.max(1e-4)), Quat::from_array(s.quat_xyzw()), Vec3::from(s.position));
            Some(super::cpu::HeldPose { hidden: s.hidden(), bone: s.bone, local })
        };
        let states: Vec<Option<super::cpu::HeldPose>> = (0..ATTACH_STATES).map(pose).collect();
        // the mesh is drawn in the pose of the requested state (or the first one that shows the weapon): its joint's rest
        let Some(base) = states.get(h.state).and_then(|s| s.as_ref()).filter(|s| !s.hidden).or_else(|| states.iter().flatten().find(|s| !s.hidden)).cloned() else {
            notes.push(format!("weapon set {set} (type {kind}): no entry in {} that shows it: not drawn", h.atch));
            continue;
        };
        notes.push(format!("weapon set {set} (type {kind}): attach state {} on {}{}; states on {}", h.state, base.bone, if mirror { " (mirrored)" } else { "" }, states.iter().map(|s| s.as_ref().map_or("-".to_string(), |s| if s.hidden { format!("{} hidden", s.bone) } else { s.bone.clone() })).collect::<Vec<_>>().join(" / ")));
        out.insert(part, Placed { bone: base.bone, local: base.local, states });
    }
    out
}

/// A held weapon as the loader places it: the bone and offset its mesh is drawn at, and the pose of each attach state.
struct Placed {
    bone: String,
    local: Mat4,
    states: Vec<Option<super::cpu::HeldPose>>,
}

/// The name of the joint a held weapon's mesh rides on (one per weapon: its state moves it alone).
fn held_joint(part: usize) -> String {
    format!("held:{part}")
}

/// Skinning convention (docs/tech/animation.md, [`super::anim::reference_rest`]): each joint rests at its bone's
/// reference model-space matrix of the `.sklb` and its inverse bind is the inverse of that matrix, so rest x inverse
/// bind = identity and the LOD 0 vertices (stored in the skeleton's reference pose) draw as they are. A joint whose bone
/// the skeleton lacks, or a model without a skeleton in the index, keeps identity rest and bind (drawn as stored; an
/// animation cannot move it) and gets a note.
async fn bind_to_skeleton(reader: &dyn FileReader, spec: &MonsterSpec, model: &mut CpuModel, held: &BTreeMap<usize, Placed>, held_meshes: &[(usize, usize)]) {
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
    // held weapons: the weapon's own vertices (weapon frame) go to the attach bone's reference frame, then the offset of the state
    for &(mi, part) in held_meshes {
        let Some(Placed { bone, local, .. }) = held.get(&part) else { continue };
        let Some(b) = rig.bone(bone) else {
            model.notes.push(format!("held weapon: attach bone {bone} is not in the skeleton: drawn at the origin"));
            continue;
        };
        let m = Mat4::from_cols_array(&reference[b]) * *local;
        // the weapon's own joint rests where its mesh now is (bone x offset of the loaded state): the animation moves it from there
        let jname = held_joint(part);
        if let Some(j) = model.joints.iter_mut().find(|j| j.name == jname) {
            j.rest = m;
            j.ancestors = vec![bone.clone()];
        }
        let lin = Mat3::from_mat4(m);
        let normal = lin.inverse().transpose();
        let mesh = &mut model.meshes[mi];
        for p in &mut mesh.positions {
            *p = m.transform_point3(Vec3::from(*p)).to_array();
        }
        for n in &mut mesh.normals {
            *n = (normal * Vec3::from(*n)).normalize_or_zero().to_array();
        }
        for t in &mut mesh.tangents {
            let v = (lin * Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
            *t = [v.x, v.y, v.z, t[3]];
        }
    }
    let mut missing = Vec::new();
    for j in &mut model.joints {
        if j.name.starts_with("held:") {
            continue;
        }
        match super::anim::reference_rest(&rig, &reference, &j.name) {
            Some((rest, _)) if !(rest.determinant().abs() > 1e-12) => missing.push(format!("{} (singular)", j.name)),
            Some((rest, ancestors)) => {
                j.rest = rest;
                j.ancestors = ancestors;
            }
            None => missing.push(j.name.clone()),
        }
    }
    if !missing.is_empty() && spec.deform.is_some() {
        // a dressed human whose face skeleton part is not in the index: the face bones are children of the head bone, so
        // they ride on it (rest = the head's) instead of staying at the origin (OPEN: the face's own bones do not move)
        if let Some((head, head_anc)) = super::anim::reference_rest(&rig, &reference, "j_kao") {
            for j in &mut model.joints {
                if missing.iter().any(|m| *m == j.name) {
                    j.rest = head;
                    j.ancestors = std::iter::once("j_kao".to_string()).chain(head_anc.iter().cloned()).collect();
                }
            }
            model.notes.push(format!("{} bones of the parts are not in the skeleton list of the index: they follow j_kao rigidly (their own motion is OPEN)", missing.len()));
            missing.clear();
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

/// Smallest blue channel (0 to 1) of the normal map's level 0: below 1 the material has translucent texels.
fn normal_blue_min(t: &CpuTexture) -> f32 {
    t.mips.first().map_or(1.0, |l0| l0.chunks_exact(4).map(|p| p[2]).min().unwrap_or(255) as f32 / 255.0)
}

/// A characterlegacy material: key set, textures, constants, colour table (01, 02, 04).
fn material(
    path: &str,
    m: &MtrlFile,
    tex: &BTreeMap<String, Option<usize>>,
    texs: &[CpuTexture],
    emissive: f32,
    colors: Option<&super::human::HumanColors>,
    human: bool,
    notes: &mut Vec<String>,
) -> CpuMaterial {
    if super::human::handles(&m.shader_package_name, human) {
        return super::human::material(path, m, tex, texs, colors, notes);
    }
    let mut u = XivMaterialUniform::default();
    let t = |s: u32| m.sampler_texture(s).and_then(|p| tex.get(p).copied().flatten());
    let textures = [t(SAMPLER_DIFFUSE), t(SAMPLER_NORMAL), t(SAMPLER_MASK), t(SAMPLER_INDEX), None, None, None];
    let set_b = m.key(KEY_DIFFUSE) == Some(KEY_DIFFUSE_ON);
    let set_c = set_b && m.key(KEY_MASK_FULL) == Some(KEY_MASK_FULL_ON);
    let mut kind = if set_c {
        ShaderKind::LegacyC
    } else if set_b {
        ShaderKind::LegacyB
    } else {
        ShaderKind::LegacyA
    };
    let glass = m.shader_package_name == "characterglass.shpk";
    let mut translucent = false;
    let character = (glass || m.shader_package_name == "character.shpk") && m.color_table.as_ref().is_some_and(|t| t.is_dawntrail());
    if character {
        kind = ShaderKind::Character;
        u.extra = Vec4::new(glass as u32 as f32, m.constant(C_MASK_FLOOR).and_then(|v| v.first().copied()).unwrap_or(0.0), 0.0, 0.0);
    } else if m.shader_package_name == "charactertransparency.shpk" {
        // PS 25 (20 section 6): the set-A albedo with alpha = normal.b, blended (a sheer veil, not an opaque cloth)
        kind = ShaderKind::Transparency;
        translucent = true;
    } else if m.shader_package_name != "characterlegacy.shpk" {
        notes.push(format!(
            "{}: shader package {} not documented: characterlegacy key-set formulas applied (OPEN)",
            file_name(path),
            m.shader_package_name
        ));
    }
    let has_table = match &m.color_table {
        Some(ct) if character => character_table_into(ct, &mut u),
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
    if glass && character {
        alpha = AlphaKind::Premultiplied;
    }
    if translucent && textures[1].and_then(|i| texs.get(i)).is_some_and(|t| normal_blue_min(t) < 0.999) {
        alpha = AlphaKind::Blend;
    }
    if !character && alpha == AlphaKind::Opaque && cut_out(textures[1].and_then(|i| texs.get(i)), threshold) {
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

    /// A pack without the tile arrays (or with unreadable ones) leaves every material as before the tiles: no error, the flag back to 0, one
    /// note, no arrays bound. A model whose materials take no tile never reads the files.
    #[test]
    fn a_pack_without_the_tile_arrays_falls_back_to_the_state_before_the_tiles() {
        struct Files(Option<Vec<u8>>);
        impl FileReader for Files {
            fn read(&self, path: &str) -> bevy::tasks::BoxedFuture<'static, Result<Vec<u8>, String>> {
                let r = self.0.clone().ok_or_else(|| format!("{path}: not in the pack"));
                Box::pin(async move { r })
            }
        }
        let model = |tile: f32| {
            let mut params = XivMaterialUniform::default();
            params.tile.x = tile;
            CpuModel {
                materials: vec![CpuMaterial { name: "m".into(), kind: ShaderKind::Character, params, textures: [None; 7], cull_back: true, alpha: AlphaKind::Opaque, hidden: false }],
                ..Default::default()
            }
        };
        for files in [Files(None), Files(Some(vec![1, 2, 3]))] {
            let mut m = model(1.0);
            bevy::tasks::block_on(load_tiles(&files, &mut m));
            assert!(m.tiles.is_none(), "no array is bound");
            assert_eq!(m.materials[0].params.tile.x, 0.0, "the material is back to the state before the tiles");
            assert!(m.notes.iter().any(|n| n.starts_with("detail tiles not drawn")), "{:?}", m.notes);
        }
        let mut plain = model(0.0);
        bevy::tasks::block_on(load_tiles(&Files(None), &mut plain));
        assert!(plain.tiles.is_none() && plain.notes.is_empty(), "no tile on any material: nothing is read, nothing is said");
    }

    /// A pack without the sphere map array (or with an unreadable one) draws the glass as before: no error, the flag back to 0, one note,
    /// nothing bound. A model whose materials have no sphere strength never reads the file.
    #[test]
    fn a_pack_without_the_sphere_map_draws_without_the_reflection() {
        struct Files(Option<Vec<u8>>);
        impl FileReader for Files {
            fn read(&self, path: &str) -> bevy::tasks::BoxedFuture<'static, Result<Vec<u8>, String>> {
                let r = self.0.clone().ok_or_else(|| format!("{path}: not in the pack"));
                Box::pin(async move { r })
            }
        }
        let model = |flag: f32| {
            let mut params = XivMaterialUniform::default();
            params.tile.y = flag;
            CpuModel {
                materials: vec![CpuMaterial { name: "m".into(), kind: ShaderKind::Character, params, textures: [None; 7], cull_back: true, alpha: AlphaKind::Premultiplied, hidden: false }],
                ..Default::default()
            }
        };
        for files in [Files(None), Files(Some(vec![1, 2, 3]))] {
            let mut m = model(1.0);
            bevy::tasks::block_on(load_sphere(&files, &mut m));
            assert!(m.sphere.is_none(), "no array is bound");
            assert_eq!(m.materials[0].params.tile.y, 0.0, "the material is back to the state before the sphere map");
            assert!(m.notes.iter().any(|n| n.starts_with("sphere map not drawn")), "{:?}", m.notes);
        }
        let mut plain = model(0.0);
        bevy::tasks::block_on(load_sphere(&Files(None), &mut plain));
        assert!(plain.sphere.is_none() && plain.notes.is_empty(), "no sphere strength on any material: nothing is read, nothing is said");
    }

    /// A floating weapon is skinned to the pose of its rest clip: a bone left where the reference has it stays put, a bone the
    /// clip moves carries its vertices, a bone the rig lacks counts as the identity.
    #[test]
    fn weapon_vertices_follow_the_rest_pose_of_their_bones() {
        let id = Mat4::IDENTITY.to_cols_array();
        let moved = Mat4::from_translation(Vec3::new(0.5, 1.0, 0.0)).to_cols_array();
        let rest = super::super::anim::WeaponRest {
            names: vec!["n_root".into(), "n_a".into(), "n_b".into()],
            pose: vec![id, moved, id],
            reference: vec![id, id, id],
            root: 0,
        };
        let names = ["n_a".to_string(), "n_b".to_string(), "n_other".to_string()];
        let mut pos = vec![[1.0, 0.0, 0.0]; 3];
        let mut nrm = vec![[0.0, 1.0, 0.0]; 3];
        let mut tan = vec![[1.0, 0.0, 0.0, 1.0]; 3];
        let joints = [[0u16, 0, 0, 0], [1, 0, 0, 0], [2, 0, 0, 0]];
        let weights = vec![[1.0, 0.0, 0.0, 0.0]; 3];
        skin_to_rest(&rest, &names, &mut pos, &mut nrm, &mut tan, &joints, &weights);
        assert_eq!(pos[0], [1.5, 1.0, 0.0], "the bone the clip moves carries its vertices");
        assert_eq!(pos[1], [1.0, 0.0, 0.0], "a bone at its reference stays");
        assert_eq!(pos[2], [1.0, 0.0, 0.0], "a bone the rig lacks stays");
        assert_eq!(nrm[0], [0.0, 1.0, 0.0], "a translation does not turn the normals");
    }

    #[test]
    fn cut_out_only_when_normal_b_reaches_zero() {
        assert!(cut_out(Some(&normal(&[255, 0, 255])), 0.5));
        assert!(!cut_out(Some(&normal(&[255, 40, 255])), 0.5)); // 40/255 / 0.5 > 1/255: partial coverage, not dropped
        assert!(!cut_out(Some(&normal(&[255, 255])), 0.5));
        assert!(!cut_out(None, 0.5));
    }

    #[test]
    fn transparency_material_is_blended_only_with_translucent_texels() {
        // charactertransparency (a sheer veil): alpha = normal.b, so a map that is not all 1 makes the material translucent
        assert!(normal_blue_min(&normal(&[255, 30, 255])) < 0.999);
        assert!((normal_blue_min(&normal(&[255, 255])) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn skin_slot_ignores_the_race_code() {
        assert_eq!(skin_slot("mt_c0101b0001_a.mtrl"), Some("b0001_a.mtrl"));
        assert_eq!(skin_slot("mt_c0201b0001_a.mtrl"), skin_slot("mt_c0101b0001_a.mtrl"));
        assert_eq!(skin_slot("mt_c0101b0001_b.mtrl"), Some("b0001_b.mtrl"));
        assert_eq!(skin_slot("mt_c0501e9115_top_a.mtrl"), None);
        assert_eq!(skin_slot("mt_w0202b0001_a.mtrl"), None);
        assert_eq!(skin_slot("mt_c01"), None);
    }
}
