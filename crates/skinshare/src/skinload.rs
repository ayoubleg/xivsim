//! What a converted skin costs to DRAW, and the one table of it the engine reads (docs/tech/skin-share.md section 11.7).
//!
//! `skinprofile` bounds every file on its own (bytes, dimensions of one image, counts of the glTF arrays). A skin whose files are each valid can
//! still be too heavy to draw next to seven other players: this module adds the caps on the LOAD of the whole skin (vertices, triangles,
//! materials, joints, decoded texture bytes) and on its height (a giant skin must not hide the arena, a speck must not vanish). It runs on the
//! files of the manifest once they are all here, before the loader sees any of them; nothing is decoded (the glTF JSON chunk and the PNG
//! headers only). The same function runs on the local skin before it is announced, so a skin that others would refuse is not sent.
//!
//! The index snippet of the skin (`index-snippet.toml`) is reduced to a short list of keys of known types; every game path in it is a
//! normalised `chara/` path (the engine reads them through its pack reader, so nothing else may get through).

use serde_json::Value;

use crate::guard::{Reason, Verdict, Violation};
use crate::manifest::Manifest;
use crate::skinprofile::MAX_RAW_IMAGE;

/// Caps on the load of a skin. Defaults: about four times the two real skins measured (59 581 and about 65 000 vertices, 97 806 and about
/// 90 000 triangles, 45 materials, 207 joints, 34 and 53 MiB of decoded textures, heights 1,49 m and 1,62 m): TO BE VALIDATED by the owner.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadLimits {
    pub max_vertices: u64,
    pub max_triangles: u64,
    pub max_materials: u64,
    pub max_joints: u64,
    /// the images of the skin, decoded to RGBA8, all together
    pub max_texture_bytes: u64,
    /// metres, after the scale of the skin's manifest
    pub min_height: f64,
    pub max_height: f64,
}

impl Default for LoadLimits {
    fn default() -> Self {
        LoadLimits { max_vertices: 250_000, max_triangles: 400_000, max_materials: 128, max_joints: 512, max_texture_bytes: 256 << 20, min_height: 0.5, max_height: 3.5 }
    }
}

/// What was measured (for the log and the tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadReport {
    pub vertices: u64,
    pub triangles: u64,
    pub materials: u64,
    pub joints: u64,
    pub texture_bytes: u64,
    pub height: f64,
}

fn refuse(detail: impl Into<String>) -> Violation {
    // a skin that is valid but heavy is not an attack: a plain refusal, counted as a simple fault
    Violation { reason: Reason::ParseFailed, detail: format!("load: {}", detail.into()) }
}

/// The JSON chunk of a glb (already shape-checked by `check_glb`, but read defensively again: no index without a bound).
fn glb_json(b: &[u8]) -> Option<Value> {
    let len = u32::from_le_bytes(b.get(12..16)?.try_into().ok()?) as usize;
    if b.get(16..20)? != b"JSON" || len > crate::skinprofile::GLB_JSON_MAX {
        return None;
    }
    serde_json::from_slice(b.get(20..20usize.checked_add(len)?)?).ok()
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

/// The load of a skin: `read` gives the bytes of a file of the skin by manifest path. `Ok` = the skin may be drawn.
pub fn check_load(m: &Manifest, read: &dyn Fn(&str) -> Option<Vec<u8>>, lim: &LoadLimits) -> Result<LoadReport, Violation> {
    let mut rep = LoadReport::default();
    // textures: the PNG headers (the dimensions were bounded per file by `check_png`)
    for f in m.files.iter().filter(|f| f.path.ends_with(".png")) {
        let b = read(&f.path).ok_or_else(|| refuse(format!("{} is not readable", f.path)))?;
        let (w, h) = match (b.get(16..20), b.get(20..24)) {
            (Some(w), Some(h)) => (u32::from_be_bytes(w.try_into().unwrap_or([0; 4])) as u64, u32::from_be_bytes(h.try_into().unwrap_or([0; 4])) as u64),
            _ => return Err(refuse(format!("{} has no header", f.path))),
        };
        let bytes = w.saturating_mul(h).saturating_mul(4).min(MAX_RAW_IMAGE);
        rep.texture_bytes = rep.texture_bytes.saturating_add(bytes);
    }
    if rep.texture_bytes > lim.max_texture_bytes {
        return Err(refuse(format!("textures decode to {} MiB (at most {})", rep.texture_bytes >> 20, lim.max_texture_bytes >> 20)));
    }
    // the glTF: counts and the box
    let glb = m.files.iter().find(|f| f.path.ends_with(".glb")).ok_or_else(|| refuse("no glb"))?;
    let bytes = read(&glb.path).ok_or_else(|| refuse("the glb is not readable"))?;
    let doc = glb_json(&bytes).ok_or_else(|| refuse("the glb has no JSON chunk"))?;
    let arr = |k: &str| doc.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let accessors = arr("accessors");
    rep.materials = arr("materials").len() as u64;
    rep.joints = arr("skins").iter().map(|s| s.get("joints").and_then(Value::as_array).map_or(0, Vec::len) as u64).sum();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    // vertices and triangles of each mesh, to count them again by the nodes that use the mesh (the loader builds one copy per node)
    let mut per_mesh: Vec<(u64, u64)> = Vec::new();
    for mesh in arr("meshes") {
        let before = (rep.vertices, rep.triangles);
        for p in mesh.get("primitives").and_then(Value::as_array).into_iter().flatten() {
            let acc = |v: Option<&Value>| v.and_then(Value::as_u64).and_then(|i| accessors.get(i as usize));
            let pos = acc(p.get("attributes").and_then(|a| a.get("POSITION"))).ok_or_else(|| refuse("a primitive without positions"))?;
            let count = pos.get("count").and_then(Value::as_u64).unwrap_or(0);
            rep.vertices = rep.vertices.saturating_add(count);
            let indices = acc(p.get("indices")).and_then(|a| a.get("count")).and_then(Value::as_u64).unwrap_or(count);
            rep.triangles = rep.triangles.saturating_add(indices / 3);
            // the bounds of the positions are mandatory in glTF; a skin without them cannot be measured, so it is refused
            let (min, max) = (pos.get("min").and_then(Value::as_array), pos.get("max").and_then(Value::as_array));
            let (Some(y0), Some(y1)) = (min.and_then(|a| a.get(1)).and_then(num), max.and_then(|a| a.get(1)).and_then(num)) else {
                return Err(refuse("positions without min / max: the height cannot be measured"));
            };
            lo = lo.min(y0);
            hi = hi.max(y1);
        }
        per_mesh.push((rep.vertices - before.0, rep.triangles - before.1));
    }
    // a mesh used by many nodes is built many times: the cost is the sum over the nodes, not over the meshes
    let (mut inst_v, mut inst_t) = (0u64, 0u64);
    for node in arr("nodes") {
        if let Some(&(v, t)) = node.get("mesh").and_then(Value::as_u64).and_then(|i| per_mesh.get(i as usize)) {
            inst_v = inst_v.saturating_add(v);
            inst_t = inst_t.saturating_add(t);
        }
    }
    rep.vertices = rep.vertices.max(inst_v);
    rep.triangles = rep.triangles.max(inst_t);
    for (what, got, cap) in [
        ("vertices", rep.vertices, lim.max_vertices),
        ("triangles", rep.triangles, lim.max_triangles),
        ("materials", rep.materials, lim.max_materials),
        ("joints", rep.joints, lim.max_joints),
    ] {
        if got > cap {
            return Err(refuse(format!("{got} {what} (at most {cap})")));
        }
    }
    if rep.vertices == 0 || !lo.is_finite() || !hi.is_finite() {
        return Err(refuse("no geometry"));
    }
    // the scale the loader applies is the first number of `Skeleton.Transform.Scale` of the skin's manifest (1 without it)
    let scale = m
        .files
        .iter()
        .find(|f| f.path.ends_with("_blob.json"))
        .and_then(|f| read(&f.path))
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.pointer("/Skeleton/Transform/Scale/0").and_then(num))
        .unwrap_or(1.0);
    rep.height = (hi - lo) * scale.abs();
    if !(lim.min_height..=lim.max_height).contains(&rep.height) {
        return Err(refuse(format!("height {:.2} m (between {} and {} m)", rep.height, lim.min_height, lim.max_height)));
    }
    Ok(rep)
}

/// [`check_load`] as the verdict the guard speaks.
pub fn verdict_of_load(m: &Manifest, read: &dyn Fn(&str) -> Option<Vec<u8>>, lim: &LoadLimits) -> Verdict {
    match check_load(m, read, lim) {
        Ok(_) => Verdict::Ok,
        Err(v) => Verdict::Violation(v),
    }
}

/// Keys of the skin's `[player."<id>"]` table the engine takes, with the type each must have.
const STR_KEYS: [&str; 5] = ["race", "gender_race", "job", "anim_folder", "source"];
const PATH_LISTS: [&str; 2] = ["pap_battle_fallback", "pap_battle"];

fn game_path_ok(p: &str) -> bool {
    crate::kind::valid_path(p) && p.ends_with(".pap")
}

/// The player table of a skin's index snippet, reduced to what the engine reads: `race` (`cNNNN`), `job`, `gender_race`, `anim_folder`,
/// `source`, `weapon_sets` (integers) and the lists of battle clips (normalised `chara/` paths of `.pap` files). Anything else is dropped;
/// a value of the wrong type, a path that is not a game path or a snippet without exactly one player is refused. The folder is the
/// receiver's own decision, never the snippet's.
pub fn player_table_of(snippet: &[u8]) -> Result<toml::Table, String> {
    let text = std::str::from_utf8(snippet).map_err(|_| "snippet is not UTF-8".to_string())?;
    let root: toml::Table = toml::from_str(text).map_err(|e| format!("snippet: {e}"))?;
    let players = root.get("player").and_then(toml::Value::as_table).ok_or("snippet: no [player] table")?;
    let mut it = players.values();
    let (Some(toml::Value::Table(src)), None) = (it.next(), it.next()) else { return Err("snippet: exactly one player expected".into()) };
    let mut out = toml::Table::new();
    for k in STR_KEYS {
        if let Some(v) = src.get(k) {
            let s = v.as_str().ok_or_else(|| format!("snippet: {k} is not text"))?;
            if s.len() > 64 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')) {
                return Err(format!("snippet: {k} has odd characters"));
            }
            out.insert(k.to_string(), toml::Value::String(s.to_string()));
        }
    }
    let race = out.get("race").and_then(toml::Value::as_str).ok_or("snippet: no race")?;
    if !(race.len() == 5 && race.starts_with('c') && race[1..].bytes().all(|b| b.is_ascii_digit())) {
        return Err(format!("snippet: race {race:?} is not a race code"));
    }
    for k in PATH_LISTS {
        if let Some(v) = src.get(k) {
            let list = v.as_array().ok_or_else(|| format!("snippet: {k} is not a list"))?;
            if list.len() > 32 {
                return Err(format!("snippet: {k} is too long"));
            }
            let mut paths = Vec::new();
            for p in list {
                let p = p.as_str().filter(|p| game_path_ok(p)).ok_or_else(|| format!("snippet: {k} holds something that is not a game clip path"))?;
                paths.push(toml::Value::String(p.to_string()));
            }
            out.insert(k.to_string(), toml::Value::Array(paths));
        }
    }
    if let Some(v) = src.get("weapon_sets") {
        let list = v.as_array().ok_or("snippet: weapon_sets is not a list")?;
        if list.len() > 8 || !list.iter().all(|x| x.as_integer().is_some_and(|n| (0..=100_000).contains(&n))) {
            return Err("snippet: weapon_sets is not a short list of numbers".into());
        }
        out.insert("weapon_sets".to_string(), v.clone());
    }
    Ok(out)
}

/// The player table of a whole skin: its snippet reduced ([`player_table_of`]), with `source` = the glb's own name (the loader looks for
/// `<source>_blob.json` and `<source>.glb`, which must both be in the manifest).
pub fn skin_player_table(m: &Manifest, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<toml::Table, String> {
    let stem = m.files.iter().find_map(|f| f.path.strip_suffix(".glb")).ok_or("no glb")?;
    if !m.files.iter().any(|f| f.path.strip_suffix("_blob.json") == Some(stem)) {
        return Err(format!("no {stem}_blob.json next to {stem}.glb"));
    }
    let snippet = m.files.iter().find(|f| f.path == "index-snippet.toml").and_then(|f| read(&f.path)).ok_or("no index-snippet.toml (the class and the race of the skin)")?;
    let mut table = player_table_of(&snippet)?;
    table.insert("source".into(), toml::Value::String(stem.to_string()));
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::Hash;
    use crate::manifest::{ManifestFile, MANIFEST_VERSION};

    fn glb(json: &str) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut b = b"glTF".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend((20 + j.len() as u32).to_le_bytes());
        b.extend((j.len() as u32).to_le_bytes());
        b.extend(b"JSON");
        b.extend(j);
        b
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        b.extend(b"IHDR");
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    fn doc(verts: u64, tris: u64, materials: usize, y0: f64, y1: f64) -> String {
        let mats = vec!["{}"; materials].join(",");
        format!(
            r#"{{"accessors":[{{"count":{verts},"min":[0,{y0},0],"max":[1,{y1},1]}},{{"count":{}}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"materials":[{mats}],"skins":[{{"joints":[0,1]}}]}}"#,
            tris * 3
        )
    }

    fn skin(glb_bytes: Vec<u8>, pngs: &[(u32, u32)], blob: &str) -> (Manifest, impl Fn(&str) -> Option<Vec<u8>>) {
        let mut files = vec![("A.glb".to_string(), glb_bytes), ("A_blob.json".to_string(), blob.as_bytes().to_vec())];
        for (i, (w, h)) in pngs.iter().enumerate() {
            files.push((format!("cache/t{i}.png"), png(*w, *h)));
        }
        let m = Manifest {
            version: MANIFEST_VERSION,
            description: String::new(),
            files: files.iter().map(|(p, b)| ManifestFile { path: p.clone(), size: b.len() as u32, sha256: Hash::of(b) }).collect(),
        };
        (m, move |p: &str| files.iter().find(|(q, _)| q == p).map(|(_, b)| b.clone()))
    }

    #[test]
    fn a_skin_of_the_measured_size_passes_and_the_report_says_what_it_is() {
        let (m, r) = skin(glb(&doc(60_000, 98_000, 45, 0.0, 1.49)), &[(2048, 2048); 6], "{}");
        let rep = check_load(&m, &r, &LoadLimits::default()).unwrap();
        assert_eq!((rep.vertices, rep.triangles, rep.materials, rep.joints), (60_000, 98_000, 45, 2));
        assert_eq!(rep.texture_bytes, 6 * 2048 * 2048 * 4);
        assert!((rep.height - 1.49).abs() < 1e-9);
    }

    #[test]
    fn a_valid_but_heavy_skin_is_refused_on_each_cap() {
        let lim = LoadLimits::default();
        let heavy = |g: String, p: &[(u32, u32)]| {
            let (m, r) = skin(glb(&g), p, "{}");
            check_load(&m, &r, &lim).unwrap_err().detail
        };
        assert!(heavy(doc(300_000, 1000, 5, 0.0, 1.5), &[]).contains("vertices"));
        assert!(heavy(doc(1000, 500_000, 5, 0.0, 1.5), &[]).contains("triangles"));
        assert!(heavy(doc(1000, 1000, 400, 0.0, 1.5), &[]).contains("materials"));
        assert!(heavy(doc(1000, 1000, 5, 0.0, 1.5), &[(4096, 4096); 20]).contains("textures"));
    }

    #[test]
    fn a_mesh_used_by_many_nodes_counts_once_per_node() {
        // the loader builds one copy of the mesh per node that names it: 60 000 vertices on 20 nodes are 1.2 million
        let with_nodes = |n: usize| {
            let d = doc(60_000, 98_000, 5, 0.0, 1.5);
            let nodes = vec![r#"{"mesh":0}"#; n].join(",");
            d.replacen("\"meshes\"", &format!("\"nodes\":[{nodes}],\"meshes\""), 1)
        };
        let lim = LoadLimits::default();
        let (m, r) = skin(glb(&with_nodes(1)), &[], "{}");
        assert_eq!(check_load(&m, &r, &lim).unwrap().vertices, 60_000, "one node, one copy: as before");
        let (m, r) = skin(glb(&with_nodes(20)), &[], "{}");
        assert!(check_load(&m, &r, &lim).unwrap_err().detail.contains("vertices"));
        let (m, r) = skin(glb(&with_nodes(5)), &[], "{}");
        assert!(check_load(&m, &r, &lim).unwrap_err().detail.contains("vertices"), "5 x 60 000 is over 250 000");
        let (m, r) = skin(glb(&with_nodes(3)), &[], "{}");
        assert!(check_load(&m, &r, &lim).is_ok(), "3 copies: 180 000 vertices and 294 000 triangles are under the caps");
    }

    #[test]
    fn the_height_is_bounded_after_the_scale_of_the_manifest() {
        let lim = LoadLimits::default();
        let run = |y1: f64, blob: &str| {
            let (m, r) = skin(glb(&doc(1000, 1000, 5, 0.0, y1)), &[], blob);
            check_load(&m, &r, &lim)
        };
        assert!(run(1.6, "{}").is_ok());
        assert!(run(40.0, "{}").unwrap_err().detail.contains("height"));
        assert!(run(0.05, "{}").unwrap_err().detail.contains("height"));
        // the loader multiplies by the scale of the skeleton: a unit-sized model scaled to a giant is a giant
        assert!(run(1.6, r#"{"Skeleton":{"Transform":{"Scale":[10,10,10]}}}"#).unwrap_err().detail.contains("height"));
        assert!(run(160.0, r#"{"Skeleton":{"Transform":{"Scale":[0.01,0.01,0.01]}}}"#).is_ok());
    }

    #[test]
    fn positions_without_bounds_cannot_be_measured() {
        let g = r#"{"accessors":[{"count":10},{"count":30}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}]}"#;
        let (m, r) = skin(glb(g), &[], "{}");
        assert!(check_load(&m, &r, &LoadLimits::default()).unwrap_err().detail.contains("min / max"));
    }

    #[test]
    fn the_snippet_is_reduced_to_known_keys_and_game_paths() {
        let ok = "[player.\"x\"]\nfolder = \"../../etc\"\nrace = \"c0201\"\njob = \"BRD\"\nweapon_sets = [601]\nanim_folder = \"bt_2bw_emp\"\nsource = \"S\"\nevil = 1\npap_battle_fallback = [\"chara/human/c0101/animation/a0001/bt_2bw_emp/resident/idle.pap\"]\n";
        let t = player_table_of(ok.as_bytes()).unwrap();
        assert!(t.get("folder").is_none() && t.get("evil").is_none(), "the folder is never the snippet's");
        assert_eq!(t["race"].as_str(), Some("c0201"));
        assert_eq!(t["weapon_sets"].as_array().map(Vec::len), Some(1));
        let bad_path = ok.replace("chara/human", "../chara/human");
        assert!(player_table_of(bad_path.as_bytes()).is_err());
        assert!(player_table_of(ok.replace("c0201", "x").as_bytes()).is_err());
        assert!(player_table_of(b"[player.a]\nrace=\"c0101\"\n[player.b]\nrace=\"c0101\"\n").is_err(), "one player only");
        assert!(player_table_of(ok.replace("[601]", "\"x\"").as_bytes()).is_err());
    }
}
