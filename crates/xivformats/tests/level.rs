//! Level files on the TEA pack: every `.lgb`, `.sgb` and `.amb` under `packs/*/game` is parsed, and the layouts of
//! territory 887 (`bg/ex1/02_dra_d2/alx/d2az`) are compared with the trusted C# reader (Lumina through
//! `Waju-Sims/tools/XivExport`, dumps made by `tools/xivexport_level_ref.ps1`): layer ids, names and instance counts by
//! type (`bglayers`), and every non-BG instance plus every shared-group child with its world position, its own
//! rotation / scale and its asset path (`bg-vfx`). Skipped when the pack or the dumps are absent.
//!
//! `cargo test -p xivsim-xivformats --test level -- --nocapture` prints the reports.

use std::path::PathBuf;
use xivsim_xivformats::layer::{asset_type, mat_mul, mat_point, Instance, InstanceKind, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::sgb::SgbFile;
use xivsim_xivformats::{amb::AmbFile, DirSource, FormatError, GameSource};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The fight layer first, then the base (03 §4).
struct Packs(Vec<DirSource>);

impl GameSource for Packs {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        for s in &self.0 {
            match s.read(p) {
                Err(FormatError::NotFound(_)) => continue,
                r => return r,
            }
        }
        Err(FormatError::NotFound(p.to_string()))
    }
}

fn packs() -> Option<Packs> {
    let tea = repo().join("packs/tea/game");
    let common = repo().join("packs/common/game");
    tea.join("bg").is_dir().then(|| Packs(vec![DirSource::new(tea), DirSource::new(common)]))
}

/// Real duty scenes exercise both empty leading slots and a non-sorted table.
/// The public packs do not contain raw level files.
#[test]
fn ambient_weather_tracks_match_the_scene() {
    for (dir, stem, location, time, count, samples) in [
        ("packs/tea/game/bg/ex1/02_dra_d2/alx/d2az/level", "d2az", 8097323, 43_200.0, 6, [(105, 2, 0.0590546), (71, 7, 0.0590962)]),
        ("packs/dsr/game/bg/ffxiv/roc_r1/fld/r1fz/level", "r1fz", 8572616, 57_600.0, 44, [(66, 6, 0.0327615), (3, 2, 0.0347991)]),
    ] {
        let path = repo().join(dir);
        let lvb = path.join(format!("{stem}.lvb"));
        let amb = path.join(format!("envl/evl{location}.amb"));
        if !lvb.exists() || !amb.exists() {
            continue;
        }
        let w = xivsim_xivformats::amb::WeatherSlots::from_lvb(&std::fs::read(lvb).unwrap()).unwrap();
        let a = AmbFile::parse(&std::fs::read(amb).unwrap()).unwrap();
        assert_eq!(a.keys.len(), count);
        assert_eq!(w.time, time);
        for (i, &id) in w.ids.iter().enumerate() {
            assert_eq!(id != 0, a.slot(i).is_some(), "{stem} weather {id}, slot {i}");
        }
        for (id, slot, red) in samples {
            assert_eq!(w.ids[slot], id);
            let sh = a.sample(slot, w.time).unwrap();
            assert!((sh[0][0] - red).abs() < 1e-6);
        }
    }
}

fn ref_dir() -> PathBuf {
    std::env::var_os("XIVSIM_XIVEXPORT_REF").map(PathBuf::from).unwrap_or_else(|| repo().join("target-fmt/xivexport-ref")).join("level")
}

fn files(ext: &str) -> Vec<(PathBuf, String)> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, ext: &str, out: &mut Vec<(PathBuf, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, ext, out);
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push((p.clone(), p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")));
            }
        }
    }
    let mut out = Vec::new();
    for pack in ["tea", "common"] {
        let g = repo().join("packs").join(pack).join("game");
        if g.is_dir() {
            walk(&g, &g, ext, &mut out);
        }
    }
    out
}

#[test]
fn every_level_file_parses() {
    let (lgb, sgb, amb) = (files("lgb"), files("sgb"), files("amb"));
    if lgb.is_empty() {
        return;
    }
    let mut instances = 0;
    for (p, g) in &lgb {
        let f = LgbFile::parse(&std::fs::read(p).unwrap()).unwrap_or_else(|e| panic!("{g}: {e}"));
        instances += f.layers.iter().map(|l| l.instances.len()).sum::<usize>();
    }
    let mut multi = 0;
    for (p, g) in &sgb {
        let f = SgbFile::parse(&std::fs::read(p).unwrap()).unwrap_or_else(|e| panic!("{g}: {e}"));
        instances += f.layers().map(|l| l.instances.len()).sum::<usize>();
        if f.layer_groups.len() != 1 {
            multi += 1;
            println!("{g}: {} layer groups", f.layer_groups.len());
        }
    }
    for (p, g) in &amb {
        let bytes = std::fs::read(p).unwrap();
        // `bgcommon/nature/sky/ambient/skylight.amb` (806544 bytes) is not the EnvLocation layout: magic, version, u16 entry
        // count 0x250 at +10, u32 total units 7424 at +12, then 592 entries `{u16 id, u16 units (1, 2 or 24), u32 first
        // unit}` (units add up to 7424 with no gap) and 7424 units of 108 bytes (27 floats, no "time" float).
        // The global reader samples equal intervals. Only the EnvLocation reader should reject it.
        if g.ends_with("nature/sky/ambient/skylight.amb") {
            let sky = xivsim_xivformats::amb::SkyLights::parse(&bytes).unwrap();
            assert!(sky.sample(130, 57_600.0).unwrap()[2][0] > 0.3);
            assert!(sky.sample(131, 57_600.0).unwrap()[0][0] > 0.14);
            assert!(matches!(AmbFile::parse(&bytes), Err(FormatError::Unsupported { .. })), "{g}: the reader should refuse this layout");
            continue;
        }
        let a = AmbFile::parse(&bytes).unwrap_or_else(|e| panic!("{g}: {e}"));
        println!("{g}: version {} keys {} R L0 {:?}", a.version, a.keys.len(), a.keys.iter().map(|k| k.sh[0][0]).collect::<Vec<_>>());
    }
    println!("lgb {} sgb {} (with more than one layer group: {multi}) amb {} ; {instances} instances", lgb.len(), sgb.len(), amb.len());
    // The SGB layer groups are read like Lumina (group i at +4 i): only meaningful when there is one group.
    assert_eq!(multi, 0, "an SGB with several layer groups: check the group stride against the game");
}

const LGB_NAMES: [&str; 7] = ["bg", "planmap", "planevent", "planlive", "planner", "sound", "vfx"];

/// .NET custom format "0.##" / "0.###" of a float (shortest repr, rounded half away from zero, "-0" kept).
fn net(v: f32, digits: i32) -> String {
    let x: f64 = format!("{v}").parse().unwrap();
    let k = 10f64.powi(digits);
    let r = (x * k).round() / k;
    let mut s = format!("{:.*}", digits as usize, r.abs());
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if x.is_sign_negative() {
        format!("-{s}")
    } else {
        s
    }
}

fn asset(i: &Instance) -> &str {
    match &i.kind {
        InstanceKind::Bg(b) => &b.asset_path,
        InstanceKind::SharedGroup(s) => &s.asset_path,
        InstanceKind::Vfx(v) => &v.asset_path,
        _ => "",
    }
}

/// `BgVfxDump.DumpInstances` (Vfx/BgVfxDump.cs:36-66).
fn dump(src: &Packs, objects: &[Instance], parent: &Mat4, depth: usize, out: &mut Vec<String>) {
    for o in objects {
        let world = mat_mul(parent, &o.transform.matrix());
        let p = mat_point(&world, [0.0; 3]);
        let (r, s) = (o.transform.rotation, o.transform.scale);
        if !matches!(o.kind, InstanceKind::Bg(_)) || depth > 0 {
            out.push(format!(
                "{}{} id={} '{}' pos=({},{},{}) rot=({},{},{}) scale=({},{},{}) {}",
                " ".repeat(2 + depth * 2),
                asset_type::name(o.asset_type),
                o.instance_id,
                o.name,
                net(p[0], 2),
                net(p[1], 2),
                net(p[2], 2),
                net(r[0], 3),
                net(r[1], 3),
                net(r[2], 3),
                net(s[0], 2),
                net(s[1], 2),
                net(s[2], 2),
                asset(o)
            ));
        }
        if let InstanceKind::SharedGroup(g) = &o.kind {
            if !g.asset_path.is_empty() && depth < 8 {
                let Ok(bytes) = src.read(&g.asset_path) else { continue };
                let sgb = SgbFile::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", g.asset_path));
                for l in sgb.layers() {
                    dump(src, &l.instances, &world, depth + 1, out);
                }
            }
        }
    }
}

/// Numbers of a dump line, for the tolerance check of the world positions (C# float matrices vs ours).
fn split_numbers(s: &str) -> (String, Vec<f64>) {
    let mut text = String::new();
    let mut nums = Vec::new();
    let mut cur = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    let in_paren = |s: &str, i: usize| s[..i].rfind('(').is_some_and(|o| s[..i].rfind(')').map_or(true, |c| c < o));
    while i < b.len() {
        let c = b[i] as char;
        if in_paren(s, i) && (c.is_ascii_digit() || c == '-' || c == '.') {
            cur.push(c);
        } else {
            if !cur.is_empty() {
                nums.push(cur.parse().unwrap_or(f64::NAN));
                cur.clear();
                text.push('#');
            }
            text.push(c);
        }
        i += 1;
    }
    (text, nums)
}

/// Report (not a check): per `bg.lgb` layer of d2az, the BG instances after shared-group expansion, the materials
/// (shader package, keys, samplers -> texture, constants, flags) and texture formats. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn d2az_material_survey() {
    use std::collections::BTreeMap;
    use xivsim_xivformats::mdl::MdlFile;
    use xivsim_xivformats::mtrl::MtrlFile;
    use xivsim_xivformats::tex::TexFile;
    let Some(src) = packs() else { return };
    let lgb = LgbFile::parse(&src.read("bg/ex1/02_dra_d2/alx/d2az/level/bg.lgb").unwrap()).unwrap();
    fn collect(src: &Packs, objs: &[Instance], depth: usize, out: &mut Vec<String>, lights: &mut usize) {
        for o in objs {
            match &o.kind {
                InstanceKind::Bg(b) => out.push(b.asset_path.clone()),
                InstanceKind::Light(_) => *lights += 1,
                InstanceKind::SharedGroup(g) if depth < 8 => {
                    if let Ok(b) = src.read(&g.asset_path) {
                        for l in SgbFile::parse(&b).unwrap().layers() {
                            collect(src, &l.instances, depth + 1, out, lights);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut mats: BTreeMap<String, usize> = BTreeMap::new();
    for l in &lgb.layers {
        let mut models = Vec::new();
        let mut lights = 0;
        collect(&src, &l.instances, 0, &mut models, &mut lights);
        let uniq: std::collections::BTreeSet<_> = models.iter().collect();
        let missing = uniq.iter().filter(|m| src.read(m).is_err()).count();
        println!("layer {} : {} BG instances, {} models ({} missing), {lights} lights", l.name, models.len(), uniq.len(), missing);
        for m in uniq {
            let Ok(b) = src.read(m) else { continue };
            let mdl = MdlFile::parse(&b).unwrap();
            for n in mdl.material_names() {
                *mats.entry(n).or_default() += 1;
            }
        }
    }
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    for (m, n) in &mats {
        let Ok(b) = src.read(m) else {
            println!("MTRL {m} MISSING");
            continue;
        };
        let f = MtrlFile::parse(&b).unwrap();
        let samplers: Vec<String> = f
            .samplers
            .iter()
            .map(|s| format!("{:08x}:{}", s.id, f.textures.get(s.texture_index as usize).map(|t| t.path.rsplit('/').next().unwrap_or("")).unwrap_or("?")))
            .collect();
        let consts: Vec<String> = f.constants.iter().map(|c| format!("{:08x}={:?}", c.id, f.constant_values(c).unwrap_or_default())).collect();
        println!(
            "MTRL {m} (x{n}) shpk={} flags={:#x} keys={:?} samplers={samplers:?} consts={consts:?}",
            f.shader_package_name,
            f.shader_flags,
            f.shader_keys.iter().map(|k| format!("{:08x}={:08x}", k.key, k.value)).collect::<Vec<_>>()
        );
        for t in &f.textures {
            match src.read(&t.path) {
                Ok(tb) => {
                    let tex = TexFile::parse(&tb).unwrap();
                    *formats.entry(format!("{:?}", tex.header.format)).or_default() += 1;
                }
                Err(_) => *formats.entry("MISSING".into()).or_default() += 1,
            }
        }
    }
    println!("texture references by format: {formats:?}");
}

/// Report (not a check): radial profile of the level geometry of each phase layer around the sim's arena centre
/// (100, 0, 100): per 0.25 y ring, the highest vertex with |y| < 2 (where the walkable floor ends and its rim starts).
/// Used to check that the sim's arena radius (20 y) meets the visible floor edge (docs/tech/arena.md).
#[test]
#[ignore]
fn d2az_floor_profile() {
    use xivsim_xivformats::mdl::MdlFile;
    let Some(src) = packs() else { return };
    let lgb = LgbFile::parse(&src.read("bg/ex1/02_dra_d2/alx/d2az/level/bg.lgb").unwrap()).unwrap();
    fn collect(src: &Packs, objs: &[Instance], parent: &Mat4, depth: usize, out: &mut Vec<(String, Mat4)>) {
        for o in objs {
            let w = mat_mul(parent, &o.transform.matrix());
            match &o.kind {
                InstanceKind::Bg(b) => out.push((b.asset_path.clone(), w)),
                InstanceKind::SharedGroup(g) if depth < 8 => {
                    if let Ok(b) = src.read(&g.asset_path) {
                        for l in SgbFile::parse(&b).unwrap().layers() {
                            collect(src, &l.instances, &w, depth + 1, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for name in ["boss1", "boss2", "boss3", "boss4"] {
        let l = lgb.layer(name).unwrap();
        let mut inst = Vec::new();
        collect(&src, &l.instances, &IDENTITY, 0, &mut inst);
        let mut top = vec![f32::NEG_INFINITY; 120];
        for (p, w) in &inst {
            let Ok(b) = src.read(&p.to_ascii_lowercase()) else { continue };
            let m = MdlFile::parse(&b).unwrap();
            if m.lod_count() == 0 {
                continue;
            }
            for i in m.lod_meshes(0) {
                let Ok(g) = m.mesh_geometry(0, i) else { continue };
                for v in &g.positions {
                    let q = mat_point(w, *v);
                    let r = ((q[0] - 100.0).powi(2) + (q[2] - 100.0).powi(2)).sqrt();
                    let k = (r / 0.25) as usize;
                    if k < top.len() && q[1].abs() < 2.0 && q[1] > top[k] {
                        top[k] = q[1];
                    }
                }
            }
        }
        let row: Vec<String> = (64..100).map(|k| format!("{:.2}:{}", k as f32 * 0.25, if top[k].is_finite() { format!("{:.2}", top[k]) } else { "-".into() })).collect();
        println!("{name} r:top_y {}", row.join(" "));
    }
}

/// Report (not a check): LOD / mesh layout of the level models the arena draws nothing of (light shafts, water).
#[test]
#[ignore]
fn d2az_empty_models() {
    use xivsim_xivformats::mdl::MdlFile;
    let Some(src) = packs() else { return };
    for p in ["bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_shaf1.mdl", "bg/ex1/02_dra_d2/alx/common/bgparts/d2a0_a3_wat02.mdl"] {
        let m = MdlFile::parse(&src.read(p).unwrap()).unwrap();
        println!("{p}: lods {} materials {:?}", m.lod_count(), m.material_names());
        for lod in 0..m.lod_count() {
            for i in m.lod_meshes(lod) {
                match m.mesh_geometry(lod, i) {
                    Ok(g) => println!("  lod {lod} mesh {i}: {} vertices {} indices {}", g.material, g.positions.len(), g.indices.len()),
                    Err(e) => println!("  lod {lod} mesh {i}: {e}"),
                }
            }
        }
    }
}

#[test]
fn d2az_matches_xivexport() {
    let Some(src) = packs() else { return };
    let dir = ref_dir();
    let (Ok(ref_layers), Ok(ref_vfx)) =
        (std::fs::read_to_string(dir.join("bglayers_d2az.txt")), std::fs::read_to_string(dir.join("bgvfx_d2az.txt")))
    else {
        println!("no reference dumps in {} (tools/xivexport_level_ref.ps1)", dir.display());
        return;
    };
    let bg = "bg/ex1/02_dra_d2/alx/d2az/level";
    let mut layers_out = Vec::new();
    let mut vfx_out = Vec::new();
    for n in LGB_NAMES {
        let path = format!("{bg}/{n}.lgb");
        let Ok(bytes) = src.read(&path) else { continue };
        let lgb = LgbFile::parse(&bytes).unwrap();
        layers_out.push(path.clone());
        for l in &lgb.layers {
            let mut counts: Vec<(u32, usize)> = Vec::new();
            for i in &l.instances {
                match counts.iter_mut().find(|(t, _)| *t == i.asset_type) {
                    Some(c) => c.1 += 1,
                    None => counts.push((i.asset_type, 1)),
                }
            }
            let c: Vec<String> = counts.iter().map(|(t, n)| format!("{}x{n}", asset_type::name(*t))).collect();
            layers_out.push(format!("  [{}] {}  festival={}  {}", l.layer_id, l.name, l.festival_id, c.join(" ")));
            vfx_out.push(format!("## {n}.lgb [{}] {}", l.layer_id, l.name));
            dump(&src, &l.instances, &IDENTITY, 0, &mut vfx_out);
        }
    }
    // bglayers: exact
    let want: Vec<&str> = ref_layers.lines().map(|l| l.trim_start_matches('\u{feff}').trim_end()).filter(|l| !l.is_empty()).collect();
    let got: Vec<&str> = layers_out.iter().map(|s| s.trim_end()).collect();
    assert_eq!(got, want, "bglayers differs");
    // bg-vfx: same lines in the same order, world positions within 0.011 (2-decimal print of float32 maths)
    let want: Vec<&str> = ref_vfx
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim_end())
        .filter(|l| !l.is_empty() && !l.starts_with("==") && !l.starts_with("   ref ") && !l.contains(" = "))
        .collect();
    assert_eq!(vfx_out.len(), want.len(), "bg-vfx line count");
    let (mut exact, mut close) = (0, 0);
    for (g, w) in vfx_out.iter().zip(&want) {
        let g = g.trim_end();
        if g == *w {
            exact += 1;
            continue;
        }
        let (gt, gn) = split_numbers(g);
        let (wt, wn) = split_numbers(w);
        assert_eq!(gt, wt, "\n got: {g}\nwant: {w}");
        assert_eq!(gn.len(), wn.len());
        for (a, b) in gn.iter().zip(&wn) {
            assert!((a - b).abs() <= 0.011, "\n got: {g}\nwant: {w}");
        }
        close += 1;
    }
    let lights = vfx_out.iter().filter(|l| l.contains("LayLight")).count();
    println!("bglayers: {} lines identical; bg-vfx: {} lines, {exact} identical, {close} within 0.011 ({lights} lights)", got.len(), want.len());
}

/// Report (not a check): what each layer of the d2az layouts holds, to decide what is "the platform" and what is the
/// rest of the room (docs/tech/decor.md): per layer and kind, counts; for the phase layers, the top-level BG models
/// and shared groups with their distance to the arena centre (100, 100), and the light / VFX counts by nesting.
#[test]
#[ignore]
fn d2az_decor_survey() {
    let Some(src) = packs() else { return };
    let base = "bg/ex1/02_dra_d2/alx/d2az/level/";
    for f in ["bg.lgb", "planmap.lgb", "vfx.lgb"] {
        let lgb = LgbFile::parse(&src.read(&format!("{base}{f}")).unwrap()).unwrap();
        for l in &lgb.layers {
            let (mut bg, mut sg, mut li, mut vf, mut ot) = (0, 0, 0, 0, 0);
            for o in &l.instances {
                match o.kind {
                    InstanceKind::Bg(_) => bg += 1,
                    InstanceKind::SharedGroup(_) => sg += 1,
                    InstanceKind::Light(_) => li += 1,
                    InstanceKind::Vfx(_) => vf += 1,
                    _ => ot += 1,
                }
            }
            println!("{f}:{} (ps3_visible {}, festival {}/{}) bg {bg} sg {sg} light {li} vfx {vf} other {ot}", l.name, l.ps3_visible, l.festival_id, l.festival_phase_id);
        }
    }
    let lgb = LgbFile::parse(&src.read(&format!("{base}bg.lgb")).unwrap()).unwrap();
    // per model of every phase layer (nested groups included): count, radius range around (100, 100), height range
    for name in ["boss1", "boss2", "boss3", "boss4", "env_location", "shadow"] {
        let l = lgb.layer(name).unwrap();
        let mut acc: std::collections::BTreeMap<String, (usize, f32, f32, f32, f32)> = Default::default();
        fn walk(src: &Packs, objs: &[Instance], parent: &Mat4, depth: usize, acc: &mut std::collections::BTreeMap<String, (usize, f32, f32, f32, f32)>) {
            for o in objs {
                let w = mat_mul(parent, &o.transform.matrix());
                match &o.kind {
                    InstanceKind::Bg(b) => {
                        let p = mat_point(&w, [0.0; 3]);
                        let r = ((p[0] - 100.0).powi(2) + (p[2] - 100.0).powi(2)).sqrt();
                        let e = acc.entry(b.asset_path.rsplit('/').next().unwrap().to_string()).or_insert((0, f32::MAX, 0.0, f32::MAX, f32::MIN));
                        e.0 += 1;
                        e.1 = e.1.min(r);
                        e.2 = e.2.max(r);
                        e.3 = e.3.min(p[1]);
                        e.4 = e.4.max(p[1]);
                    }
                    InstanceKind::SharedGroup(g) if depth < 8 => {
                        if let Ok(b) = src.read(&g.asset_path.to_ascii_lowercase()) {
                            for l in SgbFile::parse(&b).unwrap().layers() {
                                walk(src, &l.instances, &w, depth + 1, acc);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(&src, &l.instances, &IDENTITY, 0, &mut acc);
        println!("== {name}: {} models", acc.len());
        for (m, (n, r0, r1, y0, y1)) in &acc {
            println!("  {m} x{n} r {r0:.0}-{r1:.0} y {y0:.0}..{y1:.0}");
        }
    }
    // everything nested in the boss layers: VFX and light counts
    for name in ["boss1", "boss2", "boss3", "boss4"] {
        let l = lgb.layer(name).unwrap();
        let mut vfx: std::collections::BTreeMap<String, usize> = Default::default();
        let (mut lights, mut types) = (0, std::collections::BTreeMap::<i32, usize>::new());
        fn walk(src: &Packs, objs: &[Instance], depth: usize, vfx: &mut std::collections::BTreeMap<String, usize>, lights: &mut usize, types: &mut std::collections::BTreeMap<i32, usize>) {
            for o in objs {
                match &o.kind {
                    InstanceKind::Vfx(v) => *vfx.entry(v.asset_path.clone()).or_default() += 1,
                    InstanceKind::Light(l) => {
                        *lights += 1;
                        *types.entry(l.light_type).or_default() += 1;
                    }
                    InstanceKind::SharedGroup(g) if depth < 8 => {
                        if let Ok(b) = src.read(&g.asset_path.to_ascii_lowercase()) {
                            for l in SgbFile::parse(&b).unwrap().layers() {
                                walk(src, &l.instances, depth + 1, vfx, lights, types);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(&src, &l.instances, 0, &mut vfx, &mut lights, &mut types);
        println!("{name}: lights {lights} by type {types:?}; vfx {vfx:?}");
    }
}
