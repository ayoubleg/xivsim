//! Static-model formats on the TEA pack: every `.mdl`, `.mtrl`, `.eid` and `.imc` under `packs/*/game` is parsed, and
//! compared with the trusted C# reader (`Waju-Sims/tools/XivExport`, dumps made by `tools/xivexport_ref.ps1`) and with
//! the `.glb` files it exported (`Waju-Sims/waju-sim/assets/tea/anim`). Every test is skipped when its inputs are absent.
//!
//! `cargo test -p xivsim-xivformats --test models -- --nocapture --test-threads 1` prints the reports.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use xivsim_xivformats::eid::EidFile;
use xivsim_xivformats::gltf::Gltf;
use xivsim_xivformats::imc::{submesh_filter, ImcFile};
use xivsim_xivformats::mdl::{usage, vertex_type, MdlFile};
use xivsim_xivformats::mtrl::{ColorTable, DyeTable, MtrlFile};
use xivsim_xivformats::{meddle, DirSource};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `(game dir, game path)` of every file with this extension under `packs/*/game`.
fn game_files(ext: &str) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(packs) = std::fs::read_dir(repo().join("packs")) else { return out };
    // the overlay of the 8.0 benchmark (the `chara_8.0` pack, or a folder of `XIVSIM_GAME_OVERLAY`) holds files of another game
    // version than the XivExport reference dumps: it is not what these tests compare
    let overlays: Vec<PathBuf> = std::env::var_os("XIVSIM_GAME_OVERLAY").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    for p in packs.flatten() {
        let g = p.path().join("game");
        let is_overlay = p.file_name() == "chara_8.0" || overlays.iter().any(|o| o == &p.path() || o == &g);
        if g.is_dir() && !is_overlay {
            walk(&g, &g, ext, &mut out);
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn walk(root: &Path, dir: &Path, ext: &str, out: &mut Vec<(PathBuf, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push((root.to_path_buf(), rel));
        }
    }
}

fn ref_dir() -> Option<PathBuf> {
    let d = std::env::var_os("XIVSIM_XIVEXPORT_REF").map(PathBuf::from).unwrap_or_else(|| repo().join("target-fmt/xivexport-ref"));
    d.join("mtrl.json").is_file().then_some(d)
}

fn read_mdl(root: &Path, p: &str) -> MdlFile {
    MdlFile::read(&DirSource::new(root), p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

#[test]
fn every_mdl_parses_and_decodes() {
    let files = game_files("mdl");
    if files.is_empty() {
        eprintln!("SKIPPED: no .mdl under packs/*/game");
        return;
    }
    let mut versions: BTreeMap<u32, usize> = BTreeMap::new();
    let mut formats: BTreeMap<(String, String), usize> = BTreeMap::new();
    let (mut meshes, mut vertices, mut indices, mut shapes, mut extra, mut skinned) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut lod_hist: BTreeMap<usize, usize> = BTreeMap::new();
    let mut special = BTreeMap::<&str, usize>::new();
    let mut warnings = 0usize;
    let mut tails: BTreeMap<String, usize> = BTreeMap::new();
    for (root, p) in &files {
        let f = read_mdl(root, p);
        *versions.entry(f.header.version).or_default() += 1;
        // Observed (not from a cited source): the bytes left after the bone bounding boxes are always
        // 32 x ModelHeader.culling_grid_count (Lumina's Unknown4). Kept raw; this check makes a change visible.
        assert_eq!(f.runtime_tail.len(), 32 * f.model_header.culling_grid_count as usize, "{p}: runtime tail");
        // Face models (bytes of c0501f0002 / f0208 / c0504f0201): records and neck morph table between the bone map and the padding.
        if f.model_header.extra_vertex_record_count > 0 {
            let all: usize = f.meshes.iter().map(|m| m.vertex_count as usize).sum();
            assert_eq!(f.model_header.extra_vertex_record_count as usize, all, "{p}: extra vertex records vs vertices");
        }
        assert_eq!(f.neck_morph.len(), f.model_header.neck_morph_table_size as usize);
        // the table read as (position, unit normal) pairs (c0801f0101: 10 entries, normals of length 1 to 3 decimals)
        let ring = f.neck_ring();
        assert_eq!(ring.len(), f.neck_morph.len());
        for (pos, n) in &ring {
            assert!(pos.iter().all(|v| v.abs() < 3.0), "{p}: neck ring position {pos:?}");
            assert!(((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 2e-3, "{p}: neck ring normal {n:?} is not a unit vector");
        }
        assert!(f.padding.iter().all(|&b| b == 0) && f.padding.len() < 16, "{p}: padding block looks misread ({} bytes)", f.padding.len());
        if !f.runtime_tail.is_empty() {
            let mh = &f.model_header;
            *tails
                .entry(format!(
                    "{} bytes (v{:x}, flags1 {:02x} flags2 {:02x} flags3 {:02x}, bones {}, culling grid {})",
                    f.runtime_tail.len(),
                    f.header.version & 0xff,
                    mh.flags1,
                    mh.flags2,
                    mh.flags3,
                    mh.bone_count,
                    mh.culling_grid_count
                ))
                .or_default() += 1;
        }
        assert_eq!(f.vertex_declarations.len() * 136, f.header.stack_size as usize, "{p}: stack size");
        *lod_hist.entry(f.lod_count()).or_default() += 1;
        if !f.shapes.is_empty() {
            shapes += 1;
        }
        if f.extra_lods.is_some() {
            extra += 1;
        }
        for (k, n) in [
            ("terrain shadow meshes", f.terrain_shadow_meshes.len()),
            ("element ids", f.element_ids.len()),
            ("shape values", f.shape_values.len()),
        ] {
            *special.entry(k).or_default() += n;
        }
        for lod in 0..f.lod_count() {
            for m in f.lod_meshes(lod) {
                let mesh = &f.meshes[m];
                for el in &f.vertex_declarations[m].elements {
                    *formats.entry((usage::name(el.usage).to_string(), vertex_type::name(el.ty).to_string())).or_default() += 1;
                    assert!(vertex_type::size(el.ty).is_some(), "{p}: unknown vertex type {}", el.ty);
                }
                let g = f.mesh_geometry(lod, m).unwrap_or_else(|e| panic!("{p} lod {lod} mesh {m}: {e}"));
                warnings += g.warnings.len();
                assert_eq!(g.indices.len(), mesh.index_count as usize);
                assert!(g.indices.iter().all(|&i| (i as usize) < mesh.vertex_count as usize), "{p} lod {lod} mesh {m}: index past the vertices");
                assert!(g.positions.iter().flatten().all(|x| x.is_finite()), "{p}: non-finite position");
                if lod == 0 {
                    meshes += 1;
                    vertices += mesh.vertex_count as usize;
                    indices += mesh.index_count as usize;
                    skinned += g.skinned as usize;
                }
            }
            // water / shadow / terrain shadow / fog meshes of this LOD are listed by index; check they exist
            let l = &f.lods[lod];
            for (i, n) in [(l.water_mesh_index, l.water_mesh_count), (l.shadow_mesh_index, l.shadow_mesh_count), (l.vertical_fog_mesh_index, l.vertical_fog_mesh_count)] {
                if n > 0 {
                    assert!((i as usize + n as usize) <= f.meshes.len(), "{p}: extra meshes out of range");
                    *special.entry("water/shadow/fog meshes").or_default() += n as usize;
                }
            }
        }
        for s in &f.submeshes {
            assert!(s.bone_start_index as usize + s.bone_count as usize <= f.submesh_bone_map.len() || s.bone_count == 0, "{p}: submesh bones");
        }
        for sm in &f.shape_meshes {
            assert!(f.meshes.iter().any(|m| m.start_index == sm.mesh_index_offset), "{p}: shape mesh offset {} matches no mesh start", sm.mesh_index_offset);
            assert!((sm.shape_value_offset + sm.shape_value_count) as usize <= f.shape_values.len());
        }
    }
    let versions: Vec<String> = versions.iter().map(|(v, n)| format!("0x{v:08X}: {n}")).collect();
    eprintln!("{} .mdl parsed: versions {versions:?}, LOD counts {lod_hist:?}", files.len());
    eprintln!("LOD0: {meshes} meshes ({skinned} skinned), {vertices} vertices, {indices} indices; {shapes} files with shapes, {extra} with extra LODs; {special:?}; {warnings} blend-index warnings");
    eprintln!("runtime tails (bytes after the bone bounding boxes): {tails:?}");
    eprintln!("vertex formats (usage, type) -> element count over all LODs:");
    for ((u, t), n) in &formats {
        eprintln!("  {u:<13} {t:<8} {n}");
    }
}

/// `XivExport mdl-submeshes` (LOD0 meshes: vertices, index count, material, submesh ranges and masks; attribute names)
/// and `mdl-bbox` (BoundingBoxes / ModelBoundingBoxes, 3 decimals).
#[test]
fn mdl_matches_xivexport() {
    let (Some(rd), files) = (ref_dir(), game_files("mdl")) else {
        eprintln!("SKIPPED: no XivExport reference dumps (run tools/xivexport_ref.ps1)");
        return;
    };
    let bbox_text = std::fs::read_to_string(rd.join("mdl_bbox.txt")).unwrap_or_default();
    let (mut compared, mut missing, mut boxes) = (0, Vec::new(), 0);
    for (root, p) in &files {
        match check_mdl(root, p, &rd, &bbox_text) {
            None => missing.push(p.clone()),
            Some(b) => {
                compared += 1;
                boxes += b;
            }
        }
    }
    eprintln!("mdl vs XivExport: {compared} files equal (meshes, vertices, indices, materials, submeshes, attributes), {boxes} bounding boxes equal to 3 decimals; no dump: {missing:?}");
    assert!(compared > 0);
}

/// One `.mdl` against its XivExport dumps; panics on a difference. `None` when there is no dump; else the number of
/// bounding boxes compared.
fn check_mdl(root: &Path, p: &str, rd: &Path, bbox_text: &str) -> Option<usize> {
    let mut boxes = 0;
    {
        let jp = rd.join("mdl").join(format!("{}.json", p.replace('/', "__")));
        let text = std::fs::read_to_string(&jp).ok()?;
        let j: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
        let f = read_mdl(root, p);
        let attrs: Vec<String> = j["attributes"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        assert_eq!(f.attribute_names(), attrs, "{p}: attributes");
        let names = f.material_names();
        let ms = j["meshes"].as_array().unwrap();
        assert_eq!(ms.len(), f.lod_meshes(0).len(), "{p}: LOD0 mesh count");
        for (jm, m) in ms.iter().zip(f.lod_meshes(0)) {
            let mesh = &f.meshes[m];
            assert_eq!(jm["index"].as_u64().unwrap() as usize, m);
            assert_eq!(jm["vertices"].as_u64().unwrap(), mesh.vertex_count as u64, "{p} mesh {m}: vertices");
            assert_eq!(jm["indexCount"].as_u64().unwrap(), mesh.index_count as u64, "{p} mesh {m}: indices");
            assert_eq!(jm["material"].as_str().unwrap(), names[mesh.material_index as usize], "{p} mesh {m}: material");
            let subs = jm["submeshes"].as_array().unwrap();
            assert_eq!(subs.len(), mesh.submesh_count as usize);
            for (js, s) in subs.iter().zip(&f.submeshes[mesh.submesh_index as usize..]) {
                assert_eq!(js["offset"].as_i64().unwrap(), s.index_offset as i64 - mesh.start_index as i64);
                assert_eq!(js["count"].as_u64().unwrap(), s.index_count as u64);
                assert_eq!(js["mask"].as_u64().unwrap(), s.attribute_index_mask as u64);
            }
        }
        // bounding boxes: "  <path> BoundingBoxes: min (x,y,z) max (x,y,z) size (...)"
        for (label, b) in [("BoundingBoxes", f.bounding_boxes), ("ModelBoundingBoxes", f.model_bounding_boxes)] {
            let key = format!("{p} {label}: ");
            if let Some(line) = bbox_text.lines().find(|l| l.trim_start_matches('\u{feff}').trim_start().starts_with(&key)) {
                let nums: Vec<f32> = line[line.find(": ").unwrap() + 2..]
                    .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'E' || c == 'e'))
                    .filter_map(|t| t.parse().ok())
                    .collect();
                for k in 0..3 {
                    assert!((nums[k] - b.min[k]).abs() <= 0.0006, "{p} {label} min[{k}] {} vs {}", b.min[k], nums[k]);
                    assert!((nums[3 + k] - b.max[k]).abs() <= 0.0006, "{p} {label} max[{k}] {} vs {}", b.max[k], nums[3 + k]);
                }
                boxes += 1;
            }
        }
    }
    Some(boxes)
}

fn hex(v: u32) -> String {
    format!("0x{v:08X}")
}

/// `XivExport mtrl-json` (MtrlRaw + LoadColorTable + AddDye): shader package, flags, keys, samplers -> texture,
/// constants, table presence / layout / dye bytes, dye rows, diffuse of every row.
#[test]
fn mtrl_matches_xivexport() {
    let files = game_files("mtrl");
    if files.is_empty() {
        eprintln!("SKIPPED: no .mtrl under packs/*/game");
        return;
    }
    let reference: Option<Value> = ref_dir().map(|d| {
        let t = std::fs::read_to_string(d.join("mtrl.json")).unwrap();
        serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap()
    });
    let mut shpk: BTreeMap<String, usize> = BTreeMap::new();
    let (mut tables, mut dt, mut dyes, mut compared, mut nulls) = (0, 0, 0, 0, Vec::new());
    for (root, p) in &files {
        let (m, status) = check_mtrl(root, p, reference.as_ref());
        match status {
            MtrlStatus::Equal => compared += 1,
            MtrlStatus::Null => nulls.push(p.clone()),
            MtrlStatus::NoReference => {}
        }
        *shpk.entry(m.shader_package_name.clone()).or_default() += 1;
        if let Some(t) = &m.color_table {
            tables += 1;
            dt += t.is_dawntrail() as usize;
        }
        dyes += m.dye_table.is_some() as usize;
    }
    eprintln!("{} .mtrl parsed; shader packages {shpk:?}; {tables} colour tables ({dt} Dawntrail), {dyes} dye tables", files.len());
    if reference.is_some() {
        eprintln!("mtrl vs XivExport: {compared} files equal; XivExport could not read (null): {nulls:?}");
        assert!(compared > 0);
    } else {
        eprintln!("(no XivExport reference: comparison skipped)");
    }
}

#[derive(Debug, PartialEq)]
enum MtrlStatus {
    Equal,
    /// XivExport's MtrlRaw returned null for this file.
    Null,
    NoReference,
}

/// One `.mtrl`: structural checks, then the XivExport `mtrl-json` entry when there is one; panics on a difference.
fn check_mtrl(root: &Path, p: &str, reference: Option<&Value>) -> (MtrlFile, MtrlStatus) {
    {
        let m = MtrlFile::read(&DirSource::new(root), p).unwrap_or_else(|e| panic!("{p}: {e}"));
        assert!(m.tail.is_empty(), "{p}: {} bytes after the values", m.tail.len());
        for c in &m.constants {
            assert!(m.constant_values(c).is_some(), "{p}: constant {:08X} outside the values", c.id);
        }
        for s in &m.samplers {
            assert!((s.texture_index as usize) < m.textures.len() || s.texture_index == 255, "{p}: sampler texture index {}", s.texture_index);
            assert_eq!(s.padding, [0, 0, 0], "{p}: sampler padding");
        }
        if let Some(t) = &m.color_table {
            assert!(!matches!(t, ColorTable::Opaque { .. }), "{p}: colour table of an unknown size");
        }
        let Some(r) = reference else { return (m, MtrlStatus::NoReference) };
        let Some(o) = r.get(p) else { return (m, MtrlStatus::NoReference) };
        if o.is_null() {
            return (m, MtrlStatus::Null);
        }
        assert_eq!(o["shpk"].as_str().unwrap(), m.shader_package_name, "{p}");
        assert_eq!(o["flags"].as_u64().unwrap(), m.shader_flags as u64, "{p}: flags");
        let keys: BTreeMap<String, String> = m.shader_keys.iter().map(|k| (hex(k.key), hex(k.value))).collect();
        let jkeys: BTreeMap<String, String> = o["keys"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
        assert_eq!(keys, jkeys, "{p}: keys");
        let smp: BTreeMap<String, Value> = m
            .samplers
            .iter()
            .map(|s| (hex(s.id), m.textures.get(s.texture_index as usize).map(|t| Value::String(t.path.clone())).unwrap_or(Value::Null)))
            .collect();
        let jsmp: BTreeMap<String, Value> = o["samplers"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(smp, jsmp, "{p}: samplers");
        let jc = o["constants"].as_object().unwrap();
        assert_eq!(jc.len(), m.constants.iter().map(|c| c.id).collect::<BTreeSet<_>>().len(), "{p}: constant count");
        for c in &m.constants {
            let v = m.constant_values(c).unwrap();
            let jv: Vec<f32> = jc[&hex(c.id)].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
            if m.constants.iter().filter(|x| x.id == c.id).count() == 1 {
                assert_eq!(v.len(), jv.len(), "{p}: constant {} length", hex(c.id));
                for (a, b) in v.iter().zip(&jv) {
                    assert!(a == b || (a.is_nan() && b.is_nan()), "{p}: constant {} {a} vs {b}", hex(c.id));
                }
            }
        }
        assert_eq!(o["hasTable"].as_bool().unwrap(), !m.color_sets.is_empty(), "{p}: hasTable (XivExport: colour sets present)");
        // XivExport `AddDye` reports a 512-byte legacy table for every material with a colour set, even when the data
        // set is empty (`dyeBytes` = 0 - 512): that "table" is the bytes that follow (shader header...). Known artefact
        // of the reference; the file has no table (data set size 0), which is what we must report.
        let phantom = o.get("table").is_some_and(|t| t["dyeBytes"].as_i64().unwrap_or(0) < 0);
        if phantom {
            assert!(m.data_set.is_empty() && m.color_table.is_none(), "{p}: XivExport phantom table but our data set is not empty");
        }
        if let Some(t) = o.get("table").filter(|_| !phantom) {
            let ct = m.color_table.as_ref().unwrap_or_else(|| panic!("{p}: XivExport sees a table, we do not"));
            assert_eq!(t["dawntrail"].as_bool().unwrap(), ct.is_dawntrail(), "{p}: dawntrail");
            let table_bytes = t["bytes"].as_u64().unwrap() as usize;
            assert_eq!(t["dyeBytes"].as_i64().unwrap(), m.data_set.len() as i64 - table_bytes as i64, "{p}: dye bytes");
            for (r, d) in o["fileDiffuse"].as_array().unwrap().iter().enumerate() {
                let ours = ct.diffuse(r).unwrap();
                for k in 0..3 {
                    assert_eq!(d[k].as_f64().unwrap() as f32, ours[k], "{p}: row {r} diffuse");
                }
            }
            if let Some(rows) = o.get("dye").and_then(Value::as_array) {
                let ours: Vec<u64> = match m.dye_table.as_ref().unwrap_or_else(|| panic!("{p}: no dye table")) {
                    DyeTable::Dawntrail(v) => v.iter().map(|&x| x as u64).collect(),
                    DyeTable::Legacy(v) => v.iter().map(|&x| x as u64).collect(),
                    DyeTable::Opaque(_) => panic!("{p}: opaque dye table"),
                };
                let theirs: Vec<u64> = rows.iter().map(|x| x.as_u64().unwrap()).collect();
                assert_eq!(ours, theirs, "{p}: dye rows");
            }
        }
        (m, MtrlStatus::Equal)
    }
}

/// `XivExport eid-export`: id, bone, position, rotation in radians.
#[test]
fn eid_matches_xivexport() {
    let files = game_files("eid");
    if files.is_empty() {
        eprintln!("SKIPPED: no .eid under packs/*/game");
        return;
    }
    let rd = ref_dir();
    let (mut recs, mut compared) = (0, 0);
    let mut versions = BTreeMap::<String, usize>::new();
    for (root, p) in &files {
        let (e, equal) = check_eid(root, p, rd.as_deref());
        *versions.entry(e.version.clone()).or_default() += 1;
        recs += e.records.len();
        compared += equal as usize;
    }
    eprintln!("{} .eid parsed ({recs} records, versions {versions:?}); {compared} equal to XivExport eid-export", files.len());
}

/// One `.eid`, compared with its `eid-export` dump when there is one (returns whether it was compared).
fn check_eid(root: &Path, p: &str, rd: Option<&Path>) -> (EidFile, bool) {
    let e = EidFile::read(&DirSource::new(root), p).unwrap_or_else(|e| panic!("{p}: {e}"));
    assert!(e.tail.is_empty(), "{p}: {} bytes after the records", e.tail.len());
    {
        let Some(rd) = rd else { return (e, false) };
        let Ok(t) = std::fs::read_to_string(rd.join("eid").join(format!("{}.json", p.replace('/', "__")))) else { return (e, false) };
        let j: Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap();
        assert_eq!(j["version"].as_str().unwrap(), e.version);
        let jr = j["records"].as_array().unwrap();
        assert_eq!(jr.len(), e.records.len(), "{p}");
        for (a, b) in e.records.iter().zip(jr) {
            assert_eq!(a.id as i64, b["id"].as_i64().unwrap(), "{p}");
            assert_eq!(a.bone, b["bone"].as_str().unwrap(), "{p}");
            let rr = a.rotation_radians();
            for k in 0..3 {
                assert_eq!(a.position[k], b["pos"][k].as_f64().unwrap() as f32, "{p}: {} pos", a.bone);
                assert_eq!(rr[k], b["rot"][k].as_f64().unwrap() as f32, "{p}: {} rot", a.bone);
            }
        }
    }
    (e, true)
}

#[test]
fn every_imc_parses() {
    let files = game_files("imc");
    if files.is_empty() {
        eprintln!("SKIPPED: no .imc under packs/*/game");
        return;
    }
    for (root, p) in &files {
        let f = ImcFile::read(&DirSource::new(root), p).unwrap_or_else(|e| panic!("{p}: {e}"));
        assert!(!f.parts.is_empty(), "{p}");
    }
    eprintln!("{} .imc parsed (file length = layout for every one)", files.len());
}

/// The TEA boss models exported by `Anim/export_tea_anims.ps1` (name, mdl game paths, variant, hidden attributes).
const ANIM_GLBS: &[(&str, &str, &str, usize, &str)] = &[
    ("living_liquid", "monster", "m0260/b0001", 1, ""),
    ("liquid_hand", "monster", "m0261/b0002", 1, ""),
    ("liquid_rage", "monster", "m0287/b0001", 1, ""),
    ("jagd_doll", "demihuman", "d1007/e0006", 1, ""),
    ("brute_justice", "monster", "m0300/b0001", 1, "atr_parts_a,atr_bv_a"),
    ("steam_chakram", "monster", "m0315/b0001", 1, ""),
    ("cruise_chaser", "monster", "m0361/b0001", 1, ""),
    ("shanoa", "monster", "m0331/b0001", 1, ""),
    ("true_heart", "monster", "m0321/b0001", 1, ""),
    ("alexander_prime", "monster", "m0354/b0001", 1, ""),
    ("judgment_crystal", "monster", "m0368/b0001", 1, ""),
    ("perfect_alexander", "monster", "m0598/b0001", 2, ""),
    ("gelid_gaol", "monster", "m0072/b0001", 2, ""),
    ("embolus", "monster", "m0271/b0001", 1, ""),
    ("plasmasphere", "monster", "m0156/b0001", 1, ""),
];

fn anim_dir() -> Option<PathBuf> {
    let d = std::env::var_os("XIVSIM_ANIM_GLB_DIR").map(PathBuf::from).or_else(|| std::env::var_os("WAJU_DIR").map(|w| PathBuf::from(w).join("waju-sim/assets/tea/anim")))?;
    d.join("brute_justice.glb").is_file().then_some(d)
}

/// The model paths and the submesh filter of one exported boss (Program.cs:500-523, MatFacts.cs:27-28).
fn boss_models(src: &DirSource, kind: &str, id: &str, variant: usize, hide: &str) -> Vec<(String, MdlFile, Box<dyn Fn(u32) -> bool>)> {
    let (m, b) = id.split_once('/').unwrap();
    let paths: Vec<String> = if kind == "monster" {
        vec![format!("chara/monster/{m}/obj/body/{b}/model/{m}{b}.mdl")]
    } else {
        ["met", "top", "glv", "dwn", "sho"].iter().map(|s| format!("chara/demihuman/{m}/obj/equipment/{b}/model/{m}{b}_{s}.mdl")).collect()
    };
    let dir = if kind == "monster" { format!("chara/monster/{m}/obj/body/{b}") } else { format!("chara/demihuman/{m}/obj/equipment/{b}") };
    let imc = ImcFile::read(src, &format!("{dir}/{b}.imc")).ok();
    let hidden: Vec<String> = hide.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
    let mut out = Vec::new();
    for p in paths {
        let Ok(f) = MdlFile::read(src, &p) else { continue };
        let keep: Box<dyn Fn(u32) -> bool> = match &imc {
            Some(i) => {
                let mask = i.variant(0, variant).unwrap().attribute_mask();
                let h: Vec<&str> = hidden.iter().map(String::as_str).collect();
                Box::new(submesh_filter(&f.attribute_names(), mask, &h))
            }
            None => Box::new(|_| true),
        };
        out.push((p, f, keep));
    }
    out
}

fn q(x: f32) -> i64 {
    (x * 1000.0).round() as i64
}

/// Geometry against the C#-exported `.glb` (SkinnedMdlReader -> SharpGLTF, which welds equal vertices and drops
/// degenerate triangles): every glb triangle must be a triangle of the kept submeshes, with the same position, normal
/// (normalised, zero -> +Y), UV0 / UV1, weights and joint bone names, within 1e-5.
#[test]
fn geometry_matches_exported_glb() {
    let Some(ad) = anim_dir() else {
        eprintln!("SKIPPED: no Waju-Sims anim glb");
        return;
    };
    let game = repo().join("packs/tea/game");
    if !game.join("chara/monster/m0300").is_dir() {
        eprintln!("SKIPPED: packs/tea/game absent");
        return;
    }
    let src = DirSource::new(&game);
    for entry in ANIM_GLBS {
        let (_, summary) = check_boss_glb(&ad, &src, entry);
        eprintln!("{summary}");
    }
}

/// One exported boss `.glb` against our geometry of its models; panics on a difference. Returns the model game paths
/// and a one-line summary.
fn check_boss_glb(ad: &Path, src: &DirSource, entry: &(&str, &str, &str, usize, &str)) -> (Vec<String>, String) {
    let &(name, kind, id, variant, hide) = entry;
    {
        let bytes = std::fs::read(ad.join(format!("{name}.glb"))).unwrap();
        let g = Gltf::from_glb(&bytes, &|u| Err(xivsim_xivformats::FormatError::NotFound(u.into()))).unwrap();
        let models = boss_models(src, kind, id, variant, hide);
        assert!(!models.is_empty(), "{name}: no model in the pack");
        // our triangles: key (quantised position triple) -> vertex attributes
        struct V {
            p: [f32; 3],
            n: [f32; 3],
            uv: [f32; 4],
            w: [f32; 4],
            j: [String; 4],
        }
        let mut ours: BTreeMap<[i64; 9], Vec<[usize; 3]>> = BTreeMap::new();
        let mut verts: Vec<V> = Vec::new();
        let mut our_tris = 0usize;
        for (_, f, keep) in &models {
            let bones = f.bone_names();
            for m in f.lod_meshes(0) {
                let geo = f.mesh_geometry(0, m).unwrap();
                let idx = f.mesh_indices_filtered(0, m, Some(keep.as_ref())).unwrap();
                let base = verts.len();
                for v in 0..geo.positions.len() {
                    let n = geo.normals[v];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    let n = if l * l < 1e-6 { [0.0, 1.0, 0.0] } else { n.map(|x| x / l) };
                    verts.push(V {
                        p: geo.positions[v],
                        n,
                        uv: geo.uvs[v],
                        w: geo.weights[v],
                        j: geo.joints[v].map(|b| bones.get(b as usize).cloned().unwrap_or_default()),
                    });
                }
                for t in idx.chunks_exact(3) {
                    let tri = [base + t[0] as usize, base + t[1] as usize, base + t[2] as usize];
                    let p = |i: usize| verts[tri[i]].p.map(q);
                    let key = [p(0)[0], p(0)[1], p(0)[2], p(1)[0], p(1)[1], p(1)[2], p(2)[0], p(2)[1], p(2)[2]];
                    ours.entry(key).or_default().push(tri);
                    our_tris += 1;
                }
            }
        }
        // glb joints -> node names
        let skin = &g.skins()[0];
        let joint_names: Vec<String> = skin["joints"].as_array().unwrap().iter().map(|j| g.nodes()[j.as_u64().unwrap() as usize]["name"].as_str().unwrap_or("").to_string()).collect();
        let (mut glb_tris, mut matched, mut worst) = (0usize, 0usize, [0f32; 5]);
        let mut joint_mismatch = 0usize;
        for mi in 0..g.meshes().len() {
            for prim in g.primitives(mi).unwrap() {
                let pos = g.accessor(prim.attribute("POSITION").unwrap()).unwrap().vec3();
                let nor = g.accessor(prim.attribute("NORMAL").unwrap()).unwrap().vec3();
                let uv0 = g.accessor(prim.attribute("TEXCOORD_0").unwrap()).unwrap().vec2();
                let uv1 = prim.attribute("TEXCOORD_1").map(|a| g.accessor(a).unwrap().vec2());
                let w = g.accessor(prim.attribute("WEIGHTS_0").unwrap()).unwrap().vec4();
                let j = g.accessor(prim.attribute("JOINTS_0").unwrap()).unwrap().vec4();
                let idx = g.indices(&prim).unwrap();
                // differences of one triangle: [position, normal, uv0, uv1, weights], and whether the joint sets differ
                let diff = |t: &[u32], tri: &[usize; 3]| -> ([f32; 5], bool) {
                    let mut d = [0f32; 5];
                    let mut joints_differ = false;
                    for k in 0..3 {
                        let gv = t[k] as usize;
                        let o = &verts[tri[k]];
                        for c in 0..3 {
                            d[0] = d[0].max((o.p[c] - pos[gv][c]).abs());
                            d[1] = d[1].max((o.n[c] - nor[gv][c]).abs());
                        }
                        d[2] = d[2].max((o.uv[0] - uv0[gv][0]).abs()).max((o.uv[1] - uv0[gv][1]).abs());
                        if let Some(uv1) = &uv1 {
                            d[3] = d[3].max((o.uv[2] - uv1[gv][0]).abs()).max((o.uv[3] - uv1[gv][1]).abs());
                        }
                        // weights: compare per bone name (SharpGLTF reorders / merges influences)
                        let mut ow: BTreeMap<&str, f32> = BTreeMap::new();
                        let mut gw: BTreeMap<&str, f32> = BTreeMap::new();
                        for c in 0..4 {
                            if o.w[c] > 0.0 {
                                *ow.entry(o.j[c].as_str()).or_default() += o.w[c];
                            }
                            if w[gv][c] > 0.0 {
                                *gw.entry(joint_names[j[gv][c] as usize].as_str()).or_default() += w[gv][c];
                            }
                        }
                        if ow.keys().collect::<Vec<_>>() != gw.keys().collect::<Vec<_>>() {
                            joints_differ = true;
                        } else {
                            for (k2, v) in &ow {
                                d[4] = d[4].max((v - gw[k2]).abs());
                            }
                        }
                    }
                    (d, joints_differ)
                };
                for t in idx.chunks_exact(3) {
                    glb_tris += 1;
                    let p = |i: usize| pos[t[i] as usize].map(q);
                    let key = [p(0)[0], p(0)[1], p(0)[2], p(1)[0], p(1)[1], p(1)[2], p(2)[0], p(2)[1], p(2)[2]];
                    let Some(cands) = ours.get(&key) else { continue };
                    matched += 1;
                    // several of our triangles can share the positions (double-sided or overlapping parts): best one
                    let best = cands
                        .iter()
                        .map(|tri| diff(t, tri))
                        .min_by(|a, b| (a.1, a.0.iter().cloned().fold(0f32, f32::max)).partial_cmp(&(b.1, b.0.iter().cloned().fold(0f32, f32::max))).unwrap())
                        .unwrap();
                    joint_mismatch += best.1 as usize;
                    for k in 0..5 {
                        worst[k] = worst[k].max(best.0[k]);
                    }
                }
            }
        }
        let summary = format!(
            "{name:<18} ours {our_tris:>6} tris, glb {glb_tris:>6}, found {matched:>6}; max |diff| pos {:.1e} nrm {:.1e} uv0 {:.1e} uv1 {:.1e} w {:.1e}; triangles with other joint sets {joint_mismatch}",
            worst[0], worst[1], worst[2], worst[3], worst[4]
        );
        assert_eq!(matched, glb_tris, "{name}: glb triangles not found in our geometry");
        assert!(worst.iter().all(|&d| d <= 1e-5), "{name}: max difference {worst:?}");
        assert_eq!(joint_mismatch, 0, "{name}: joint sets differ");
        (models.iter().map(|m| m.0.clone()).collect(), summary)
    }
}

/// Folder of the Meddle exports the test reads. The packs no longer ship them (the default players are assembled from the game's
/// files): `XIVSIM_REF_DIR/players` when that variable is set (set but without the folder: the tests are skipped), else the old
/// place `packs/common/players` when a checkout still has it.
fn players_dir() -> Option<PathBuf> {
    let d = match std::env::var_os("XIVSIM_REF_DIR") {
        Some(r) => PathBuf::from(r).join("players"),
        None => repo().join("packs/common/players"),
    };
    d.is_dir().then_some(d)
}

#[test]
fn meddle_exports_load() {
    let Some(pd) = players_dir() else {
        eprintln!("SKIPPED: packs/common/players absent");
        return;
    };
    let mut roles: Vec<PathBuf> = std::fs::read_dir(&pd).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    roles.sort();
    let mut shpk_params = BTreeSet::new();
    for r in &roles {
        let e = meddle::load_dir(r).unwrap_or_else(|e| panic!("{}: {e}", r.display()));
        let c = &e.character;
        let (mut tri, mut verts, mut skinned) = (0usize, 0usize, 0usize);
        for mi in 0..e.gltf.meshes().len() {
            for p in e.gltf.primitives(mi).unwrap() {
                let n = e.gltf.accessor(p.attribute("POSITION").unwrap()).unwrap().count;
                verts += n;
                tri += e.gltf.indices(&p).unwrap().len() / 3;
                if let Some(j) = p.attribute("JOINTS_0") {
                    let jd = e.gltf.accessor(j).unwrap();
                    assert_eq!(jd.count, n);
                    skinned += 1;
                }
                for (k, _) in &p.attributes {
                    e.gltf.accessor(p.attribute(k).unwrap()).unwrap();
                }
            }
        }
        // the glTF from the separate .gltf + .bin must hold the same data as the .glb
        let base = r.join(&e.name);
        if base.with_extension("gltf").is_file() {
            let dir = r.clone();
            let g2 = Gltf::from_json(&std::fs::read(base.with_extension("gltf")).unwrap(), &|u| Ok(std::fs::read(dir.join(u)).unwrap())).unwrap();
            assert_eq!(g2.accessors().len(), e.gltf.accessors().len());
            for i in (0..g2.accessors().len()).step_by(7) {
                assert_eq!(g2.accessor(i).unwrap(), e.gltf.accessor(i).unwrap(), "{}: accessor {i} glb vs gltf", e.name);
            }
        }
        let mats = c.all_materials();
        let tex = e.texture_paths();
        let present = tex.iter().filter(|t| r.join(meddle::MeddleExport::texture_cache_path(t)).is_file()).count();
        let absent: Vec<&String> = tex.iter().filter(|t| !r.join(meddle::MeddleExport::texture_cache_path(t)).is_file()).collect();
        if !absent.is_empty() {
            eprintln!("    textures referenced by the blob but not in cache/: {absent:?}");
        }
        let tables = mats.iter().filter(|m| m.color_table.is_some()).count();
        for i in 0..e.gltf.materials().len() {
            for (k, _) in meddle::material_params(&e.gltf, i) {
                shpk_params.insert(k);
            }
        }
        let sk = c.skeleton.as_ref().expect("skeleton");
        let bones: usize = sk.partial_skeletons.iter().map(|p| p.bone_names.len()).sum();
        let mut pose_lengths = Vec::new();
        for ps in &sk.partial_skeletons {
            assert_eq!(ps.bone_names.len(), ps.bone_parents.len());
            pose_lengths.push((ps.bone_names.len(), ps.poses.iter().map(Vec::len).collect::<Vec<_>>()));
        }
        eprintln!("    partial skeletons (bones, pose lengths): {pose_lengths:?}");
        eprintln!(
            "{:<3} {:<18} race {:?}: {} models ({} attaches), {} materials ({} with colour table), {} textures ({} in cache/), glTF {} meshes {} vertices {} triangles ({} skinned primitives), {} partial skeletons / {} bones, scale {:?}",
            r.file_name().unwrap().to_string_lossy(),
            e.name,
            c.gender_race,
            c.models.len(),
            c.attaches.len(),
            mats.len(),
            tables,
            tex.len(),
            present,
            e.gltf.meshes().len(),
            verts,
            tri,
            skinned,
            sk.partial_skeletons.len(),
            bones,
            sk.transform.as_ref().map(|t| t.scale.clone())
        );
        assert!(!c.models.is_empty() && verts > 0);
    }
    eprintln!("{} exports loaded; {} distinct glTF material extras keys", roles.len(), shpk_params.len());
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default().replace('|', "/").replace('\n', " ")
}

/// Per-file coverage table (markdown) of every `.mdl`, `.mtrl` and `.eid` under `packs/*/game`: parse facts, result of
/// the XivExport comparison, and the exported glb that covers the model. Written to `target-fmt/xivformats-coverage.md`
/// (`XIVSIM_COVERAGE_OUT` overrides); never fails on a difference (the other tests do), it reports it.
#[test]
fn coverage_report() {
    use std::fmt::Write;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let mdls = game_files("mdl");
    if mdls.is_empty() {
        eprintln!("SKIPPED: no game files");
        return;
    }
    let rd = ref_dir();
    let bbox_text = rd.as_ref().and_then(|d| std::fs::read_to_string(d.join("mdl_bbox.txt")).ok()).unwrap_or_default();
    let mtrl_ref: Option<Value> =
        rd.as_ref().and_then(|d| std::fs::read_to_string(d.join("mtrl.json")).ok()).map(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap());
    let mut glb_of: BTreeMap<String, String> = BTreeMap::new();
    if let Some(ad) = anim_dir() {
        let src = DirSource::new(repo().join("packs/tea/game"));
        for e in ANIM_GLBS {
            match catch_unwind(AssertUnwindSafe(|| check_boss_glb(&ad, &src, e))) {
                Ok((paths, _)) => paths.into_iter().for_each(|p| {
                    glb_of.insert(p, format!("equal (`{}.glb`)", e.0));
                }),
                Err(x) => eprintln!("{}: {}", e.0, panic_text(x)),
            }
        }
    }
    let mut out = String::new();
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    writeln!(out, "| format | game path | lecture | XivExport | glb exporté |\n|---|---|---|---|---|").unwrap();
    for (root, p) in &mdls {
        let facts = match catch_unwind(AssertUnwindSafe(|| read_mdl(root, p))) {
            Ok(f) => {
                let lod0 = f.lod_meshes(0);
                let verts: usize = lod0.clone().map(|m| f.meshes[m].vertex_count as usize).sum();
                let ok = (0..f.lod_count()).all(|l| f.lod_meshes(l).all(|m| f.mesh_geometry(l, m).is_ok()));
                format!(
                    "v{} · {} LOD · LOD0 {} maillages / {} sommets{}{}",
                    f.header.version & 0xff,
                    f.lod_count(),
                    lod0.len(),
                    verts,
                    if f.bone_tables.is_empty() { "" } else { " · os" },
                    if ok { "" } else { " · **DÉCODAGE KO**" }
                )
            }
            Err(e) => format!("**KO** {}", panic_text(e)),
        };
        let x = match &rd {
            None => "pas de dump".to_string(),
            Some(d) => match catch_unwind(AssertUnwindSafe(|| check_mdl(root, p, d, &bbox_text))) {
                Ok(Some(b)) => format!("égal (+{b} boîtes)"),
                Ok(None) => "pas de dump".into(),
                Err(e) => format!("**DIFF** {}", panic_text(e)),
            },
        };
        *tally.entry(format!("mdl / {x}")).or_default() += 1;
        writeln!(out, "| mdl | `{p}` | {facts} | {x} | {} |", glb_of.get(p).map(String::as_str).unwrap_or("—")).unwrap();
    }
    for (root, p) in &game_files("mtrl") {
        let (facts, x) = match catch_unwind(AssertUnwindSafe(|| check_mtrl(root, p, mtrl_ref.as_ref()))) {
            Ok((m, s)) => (
                format!(
                    "`{}` · {} tex · {} clés · {} constantes{}",
                    m.shader_package_name,
                    m.textures.len(),
                    m.shader_keys.len(),
                    m.constants.len(),
                    match &m.color_table {
                        Some(t) if t.is_dawntrail() => " · table DT",
                        Some(_) => " · table legacy",
                        None => "",
                    }
                ),
                match s {
                    MtrlStatus::Equal => "égal".to_string(),
                    MtrlStatus::Null => "illisible par MtrlRaw".into(),
                    MtrlStatus::NoReference => "pas de dump".into(),
                },
            ),
            Err(e) => ("?".into(), format!("**DIFF/KO** {}", panic_text(e))),
        };
        *tally.entry(format!("mtrl / {x}")).or_default() += 1;
        writeln!(out, "| mtrl | `{p}` | {facts} | {x} | — |").unwrap();
    }
    for (root, p) in &game_files("eid") {
        let (facts, x) = match catch_unwind(AssertUnwindSafe(|| check_eid(root, p, rd.as_deref()))) {
            Ok((e, c)) => (format!("version {} · {} points", e.version, e.records.len()), if c { "égal" } else { "pas de dump" }.to_string()),
            Err(e) => ("?".into(), format!("**DIFF/KO** {}", panic_text(e))),
        };
        *tally.entry(format!("eid / {x}")).or_default() += 1;
        writeln!(out, "| eid | `{p}` | {facts} | {x} | — |").unwrap();
    }
    let path = std::env::var_os("XIVSIM_COVERAGE_OUT").map(PathBuf::from).unwrap_or_else(|| repo().join("target-fmt/xivformats-coverage.md"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &out).unwrap();
    eprintln!("coverage table -> {} ; tally {tally:?}", path.display());
}

/// DSR `r1fz_t1_vfog1.mdl` (packs/dsr/game): the model has only the "vertical fog" mesh range of the MDL header.
/// Skipped when the pack is absent. `--nocapture` prints the extent (the arena is at y ~ 0).
#[test]
fn dsr_vfog1_has_only_a_vertical_fog_range() {
    let root = repo().join("packs/dsr/game");
    let p = "bg/ffxiv/roc_r1/fld/r1fz/bgparts/r1fz_t1_vfog1.mdl";
    if !root.join(p).is_file() {
        eprintln!("SKIPPED: {p} absent");
        return;
    }
    let m = read_mdl(&root, p);
    let l = &m.lods[0];
    assert_eq!(l.mesh_count, 0, "no ordinary mesh in LOD 0");
    let r = m.vertical_fog_meshes(0);
    assert!(!r.is_empty(), "a vertical fog range");
    let (mut nv, mut nt) = (0, 0);
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for i in r.clone() {
        let g = m.mesh_geometry(0, i).unwrap();
        assert!(g.indices.iter().all(|&x| (x as usize) < g.positions.len()));
        nv += g.positions.len();
        nt += g.indices.len() / 3;
        for q in &g.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(q[a]);
                hi[a] = hi[a].max(q[a]);
            }
        }
        eprintln!("vfog mesh {i}: material {} verts {} tris {}", g.material, g.positions.len(), g.indices.len() / 3);
    }
    {
        let g = m.mesh_geometry(0, r.start).unwrap();
        let mut ys: Vec<(i32, i32)> = g.positions.iter().map(|q| ((q[0].hypot(q[2])).round() as i32, q[1].round() as i32)).collect();
        ys.sort();
        ys.dedup();
        eprintln!("vfog1 (radius, y) pairs: {ys:?}");
    }
    eprintln!("vfog1: range {r:?} verts {nv} tris {nt} min {lo:?} max {hi:?} header bbox {:?} fog bbox {:?}", m.bounding_boxes, m.vertical_fog_bounding_boxes);
    assert!(nv > 0 && nt > 0);
}

/// Report: DSR `r1fz_u0_nat01.mdl` (terrain with one `verticalfog.shpk` material): ranges, per mesh material and extent.
#[test]
fn dsr_nat01_report() {
    let root = repo().join("packs/dsr/game");
    let p = "bg/ffxiv/roc_r1/fld/r1fz/bgparts/r1fz_u0_nat01.mdl";
    if !root.join(p).is_file() {
        eprintln!("SKIPPED: {p} absent");
        return;
    }
    let m = read_mdl(&root, p);
    let l = &m.lods[0];
    eprintln!("nat01: lod0 mesh_index {} count {} ; vfog range {:?}", l.mesh_index, l.mesh_count, m.vertical_fog_meshes(0));
    for i in 0..m.meshes.len() {
        let g = m.mesh_geometry(0, i).unwrap();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for q in &g.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(q[a]);
                hi[a] = hi[a].max(q[a]);
            }
        }
        let (mut cl, mut ch) = ([f32::MAX; 4], [f32::MIN; 4]);
        for c in &g.colors {
            for a in 0..4 {
                cl[a] = cl[a].min(c[a]);
                ch[a] = ch[a].max(c[a]);
            }
        }
        eprintln!("mesh {i}: material {} verts {} tris {} min {lo:?} max {hi:?} colors {} lo {cl:?} hi {ch:?}", g.material, g.positions.len(), g.indices.len() / 3, g.colors.len());
    }
    eprintln!("bbox {:?} vfog bbox {:?}", m.bounding_boxes, m.vertical_fog_bounding_boxes);
}

/// Report: the `verticalfog.shpk` materials of the DSR pack (package, flags, keys, constants, samplers).
#[test]
fn dsr_vfog_materials_report() {
    let root = repo().join("packs/dsr/game");
    for n in ["_r1fz_t1_vfog1a.mtrl", "_r1fz_t1_vfog2a.mtrl", "_r1fz_u0_g2001a.mtrl"] {
        let p = format!("bg/ffxiv/roc_r1/fld/r1fz/material/{n}");
        let Ok(f) = MtrlFile::read(&DirSource::new(&root), &p) else {
            eprintln!("SKIPPED: {p}");
            continue;
        };
        let consts: Vec<String> = f.constants.iter().map(|c| format!("{:08x}@{}+{}={:?}", c.id, c.byte_offset, c.byte_size, f.constant_values(c).unwrap_or_default())).collect();
        let samplers: Vec<String> = f.samplers.iter().map(|s| format!("{:08x} flags {:08x} -> {}", s.id, s.flags, f.textures.get(s.texture_index as usize).map(|t| t.path.as_str()).unwrap_or("?"))).collect();
        eprintln!(
            "{n}: shpk {} flags {:#x} keys {:?} backfaces_hidden {} transparency {}\n  consts {consts:?}\n  samplers {samplers:?}\n  textures {:?}",
            f.shader_package_name,
            f.shader_flags,
            f.shader_keys.iter().map(|k| format!("{:08x}={:08x}", k.key, k.value)).collect::<Vec<_>>(),
            f.hide_backfaces(),
            f.enable_transparency(),
            f.textures.iter().map(|t| format!("{} fl {:#x}", t.path, t.flags)).collect::<Vec<_>>()
        );
    }
}

/// `equipmentparameter.eqp` (collected with the human NPCs): layout of the control word and the packed blocks, checked
/// against sets whose entries were read by hand from the bytes (set 15: block 0; sets 9084 / 9115: blocks 56 and 56).
#[test]
fn eqp_layout_on_the_game_file() {
    let p = repo().join("packs/common/game/chara/xls/equipmentparameter/equipmentparameter.eqp");
    let Ok(bytes) = std::fs::read(&p) else {
        eprintln!("SKIPPED: no equipmentparameter.eqp");
        return;
    };
    let f = xivsim_xivformats::eqp::EqpFile::parse(&bytes).unwrap();
    assert_eq!(f.set(15).0, 0x00f0150f0d65e78b);
    assert_eq!(f.set(9115).0, 0x003fe0080f607783);
    assert_eq!(f.set(9103).0, 0x003fe10303416503);
    // the stored block count is the number of set bits of the control word, nothing more
    assert_eq!(bytes.len() % 1280, 0);
    assert!(f.set(15).body_enabled() && f.set(15).legs_enabled());
}

/// `human.cmp` layout and colour space, decided by the players' export blobs: each blob carries the colours the game gave the
/// shaders (`CustomizeParameter`); every one must be `(byte / 255)^2` of an entry of the palette it comes from (skin and hair main
/// in a clan block of the player's gender, eyes, highlights, lips, facial features in the shared palettes). The indices are not in
/// the blob (`CustomizeData` holds two flags), so the test is membership, not an index lookup.
#[test]
fn cmp_reproduces_the_player_blobs() {
    use xivsim_xivformats::cmp::{CmpFile, Rgba, Shared};
    let Ok(bytes) = std::fs::read(repo().join("packs/common/game/chara/xls/charamake/human.cmp")) else {
        eprintln!("SKIPPED: no human.cmp");
        return;
    };
    let cmp = CmpFile::parse(&bytes).unwrap();
    let Ok(dirs) = std::fs::read_dir(repo().join("../ref/exports_meddle")) else {
        eprintln!("SKIPPED: no players' blobs");
        return;
    };
    let near = |a: [f32; 4], b: &[f32]| (0..3).all(|k| (a[k] - b[k]).abs() < 2e-6);
    let mut checked = 0;
    for d in dirs.flatten() {
        let name = d.file_name().to_string_lossy().to_string();
        if name.starts_with("Character-") {
            continue;
        }
        let Some(blob_path) = std::fs::read_dir(d.path()).ok().and_then(|r| r.flatten().map(|e| e.path()).find(|p| p.to_string_lossy().ends_with("_blob.json"))) else { continue };
        let json: Value = serde_json::from_slice(&std::fs::read(&blob_path).unwrap()).unwrap();
        let ch = meddle::BlobCharacter::from_json(&json);
        let Some(gr) = ch.gender_race.filter(|g| *g > 0) else { continue };
        // GenderRace 101 = Hyur Midlander male, 201 female, ...: odd hundreds are male
        let female = (gr / 100) % 2 == 0;
        let c = |k: &str| ch.customize(k).unwrap_or_else(|| panic!("{name}: no {k}")).to_vec();
        let in_shared = |p: Shared, v: &[f32]| (0..=255u8).any(|i| near(cmp.shared(p, i).shaded(), v));
        let in_clans = |v: &[f32], hair: bool| {
            (0..32usize).filter(|r| r % 2 == female as usize).any(|r| {
                (0..=255u8).any(|i| near(if hair { cmp.hair(r, i).unwrap().0 } else { cmp.skin(r, i).unwrap() }.shaded(), v))
            })
        };
        assert!(in_clans(&c("SkinColor"), false), "{name}: SkinColor is no skin entry of a clan of its gender");
        assert!(in_clans(&c("MainColor"), true), "{name}: MainColor is no hair entry of a clan of its gender");
        assert!(in_shared(Shared::Eyes, &c("LeftColor")) && in_shared(Shared::Eyes, &c("RightColor")), "{name}: eye colours");
        assert!(in_shared(Shared::FacialFeatures, &c("OptionColor")), "{name}: OptionColor");
        let highlights = ch.customize_data.get("Highlights").and_then(Value::as_bool).unwrap_or(false);
        if highlights {
            assert!(in_shared(Shared::HairHighlights, &c("MeshColor")), "{name}: MeshColor is no highlight entry");
        } else {
            assert_eq!(c("MeshColor"), c("MainColor"), "{name}: without highlights the second hair colour is the main one");
        }
        if ch.customize_data.get("LipStick").and_then(Value::as_bool).unwrap_or(false) {
            let lip = c("LipColor");
            let hit = (0..=255u8).map(|i| cmp.shared(Shared::Lips, i)).find(|e: &Rgba| near(e.shaded(), &lip) && (e.shaded()[3] - lip[3]).abs() < 2e-3);
            assert!(hit.is_some(), "{name}: LipColor (rgb squared, alpha as stored) is no lips entry");
        }
        checked += 1;
    }
    eprintln!("cmp_reproduces_the_player_blobs: {checked} players");
    assert!(checked >= 8, "only {checked} players checked");
}

/// Entries read by hand from the bytes of `human.cmp` (Haurchefant's clan, tribe 3 male = clan 4; lips; highlights).
#[test]
fn cmp_entries_on_the_game_file() {
    use xivsim_xivformats::cmp::{CmpFile, Rgba, Shared};
    let Ok(bytes) = std::fs::read(repo().join("packs/common/game/chara/xls/charamake/human.cmp")) else {
        eprintln!("SKIPPED: no human.cmp");
        return;
    };
    let f = CmpFile::parse(&bytes).unwrap();
    let clan = CmpFile::clan(3, 0).unwrap();
    assert_eq!(clan, 4);
    assert_eq!(f.hair(clan, 154).unwrap().0, Rgba([0x96, 0xB0, 0xB9, 0xFF]));
    assert_eq!(f.shared(Shared::HairHighlights, 25), Rgba([0xFF, 0xE3, 0x9D, 0xFF]));
    assert_eq!(f.shared(Shared::Lips, 0), Rgba([0xAD, 0xAD, 0xAD, 0x99]));
    assert_eq!(f.shared(Shared::Lips, 128), Rgba([0xAD, 0xAD, 0xAD, 0x40]));
}

/// The player race table (`c0101.atch`): 143 types x 6 states, the 21 mirror bits, the example of the note
/// (`xa2` sheathed on the back), and the shape of the scales (0 or at least 0.5: a scale of 0 hides the weapon).
#[test]
fn player_attach_table_on_the_game_file() {
    use xivsim_xivformats::weapon::{AttachTable, ATTACH_STATES, HIDDEN_BELOW};
    let Ok(bytes) = std::fs::read(repo().join("packs/common/game/chara/xls/attachoffset/c0101.atch")) else {
        eprintln!("SKIPPED: no c0101.atch");
        return;
    };
    let t = AttachTable::parse(&bytes).unwrap();
    assert_eq!((t.len(), t.states), (143, ATTACH_STATES));
    let s = t.state(*b"xa2", 1).unwrap();
    assert_eq!((s.bone.as_str(), s.scale), ("j_buki_sebo_r", 0.9));
    assert!((s.position[0] - 0.15).abs() < 1e-6 && (s.position[2] - 0.03).abs() < 1e-6, "{:?}", s.position);
    assert!((s.euler[0] - 3.1415927).abs() < 1e-3 && (s.euler[2] + 1.5707964).abs() < 1e-3, "{:?}", s.euler);
    let mirrored = ["gab", "2lb", "llb", "loc", "drc", "lsc", "ahf", "bdg", "udg", "hsk", "ldn", "hpn", "bro", "tlp", "frp", "rvq", "cis", "dls", "nat", "ngt", "kty"];
    for code in mirrored {
        assert_eq!(t.mirror_bit(*<&[u8; 3]>::try_from(code.as_bytes()).unwrap()), Some(true), "{code}");
    }
    assert_eq!(t.mirror_bit(*b"xa2"), Some(false));
    let mut hidden = 0;
    for state in 0..ATTACH_STATES {
        for code in &t.codes() {
            let e = t.state(*code, state).unwrap();
            assert!(e.scale == 0.0 || e.scale >= 0.5, "{code:?} state {state}: scale {}", e.scale);
            assert_eq!(e.hidden(), e.scale < HIDDEN_BELOW);
            hidden += usize::from(e.hidden());
        }
    }
    assert_eq!(hidden, 16, "16 entries of c0101 have a scale of 0 (all sheathed)");
}

/// The race attach tables of the human NPCs (`.atch` of c0501 / c0504 / c0601 + `attach.wtd`): the weapons they hold.
#[test]
fn npc_attach_tables_on_the_game_files() {
    use xivsim_xivformats::weapon::{AttachTable, WeaponTypes};
    let base = repo().join("packs/common/game/chara/xls");
    let Ok(wtd) = std::fs::read(base.join("weapontype/attach.wtd")) else {
        eprintln!("SKIPPED: no attach.wtd");
        return;
    };
    let types = WeaponTypes::parse(&wtd).unwrap();
    // (race, weapon set, type folder code, mirror bit, drawn bone and scale, sheathed bone), read from the files
    for (race, set, kind, mirror, drawn, drawn_scale, sheathed) in [
        ("c0501", 202u32, "swd", false, "n_buki_r", 1.1f32, "j_buki_kosi_l"),
        ("c0501", 101, "sld", true, "n_buki_tate_l", 1.1, "j_buki_sebo_l"),
        ("c0501", 8009, "2sp", false, "n_buki_l", 1.1, "j_buki_sebo_r"),
        ("c0601", 901, "stf", false, "n_buki_r", 1.0, "j_buki_kosi_l"),
        ("c0504", 1703, "2bs", false, "n_buki_r", 1.0, "j_kosi"),
    ] {
        let t = AttachTable::parse(&std::fs::read(base.join(format!("attachoffset/{race}.atch"))).unwrap()).unwrap();
        let code = types.stored_code(set);
        assert_eq!(types.folder_code(set), kind, "{race} w{set}");
        assert_eq!(t.mirror_bit(code), Some(mirror), "{race} w{set} mirror bit");
        let d = t.state(code, 0).unwrap();
        assert_eq!((d.bone.as_str(), d.scale, d.position, d.euler), (drawn, drawn_scale, [0.0; 3], [0.0; 3]), "{race} w{set} drawn");
        assert_eq!(t.state(code, 1).unwrap().bone, sheathed, "{race} w{set} sheathed");
    }
    // the mirror image of a state flips the side of its bone, z and the x / y angles
    let m = AttachTable::parse(&std::fs::read(base.join("attachoffset/c0501.atch")).unwrap()).unwrap();
    let s = m.state(types.stored_code(101), 1).unwrap();
    let r = s.mirrored();
    assert_eq!((r.bone.as_str(), r.position[2], r.euler[0], r.euler[2]), ("j_buki_sebo_r", -s.position[2], -s.euler[0], s.euler[2]));
}
