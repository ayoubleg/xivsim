//! Report (not a check): what each layer of the DSR territory (968, r1fz) holds, to tie the layers to the phases
//! (docs/tech/dsr-assets.md). Run: `cargo test --target-dir target-spl -p xivsim-xivformats --test dsr_survey -- --ignored --nocapture`.

use std::path::PathBuf;
use xivsim_xivformats::layer::{mat_mul, mat_point, Instance, InstanceKind, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::{DirSource, GameSource};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn walk(src: &DirSource, objs: &[Instance], parent: &Mat4, depth: usize, out: &mut Vec<String>) {
    for o in objs {
        let w = mat_mul(parent, &o.transform.matrix());
        let p = mat_point(&w, [0.0; 3]);
        match &o.kind {
            InstanceKind::SharedGroup(s) => {
                out.push(format!("{}SG {} id={} at ({:.1},{:.1},{:.1})", "  ".repeat(depth), s.asset_path, o.instance_id, p[0], p[1], p[2]));
                if depth < 1 {
                    if let Ok(b) = src.read(&s.asset_path) {
                        if let Ok(sgb) = xivsim_xivformats::sgb::SgbFile::parse(&b) {
                            for l in sgb.layers() {
                                walk(src, &l.instances, &w, depth + 1, out);
                            }
                        }
                    }
                }
            }
            InstanceKind::Bg(b) if depth == 0 => out.push(format!("BG {} id={} at ({:.1},{:.1},{:.1})", b.asset_path, o.instance_id, p[0], p[1], p[2])),
            _ => {}
        }
    }
}

fn models(src: &DirSource, objs: &[Instance], parent: &Mat4, depth: usize, out: &mut Vec<(String, [f32; 3])>) {
    for o in objs {
        let w = mat_mul(parent, &o.transform.matrix());
        let p = mat_point(&w, [0.0; 3]);
        match &o.kind {
            InstanceKind::SharedGroup(s) if depth < 3 => {
                if let Ok(b) = src.read(&s.asset_path) {
                    if let Ok(sgb) = xivsim_xivformats::sgb::SgbFile::parse(&b) {
                        for l in sgb.layers() {
                            models(src, &l.instances, &w, depth + 1, out);
                        }
                    }
                }
            }
            InstanceKind::Bg(b) => out.push((b.asset_path.clone(), p)),
            _ => {}
        }
    }
}

/// Models of the layers whose name contains `DSR_LAYER` (substring): position, local box size, textures of the materials.
/// Run: `DSR_LAYER=stage03c cargo test --target-dir target-spl -p xivsim-xivformats --test dsr_survey dsr_models -- --ignored --nocapture`.
#[test]
#[ignore]
fn dsr_models() {
    let src = DirSource::new(repo().join("packs/dsr/game"));
    let filter = std::env::var("DSR_LAYER").unwrap_or_default();
    let lgb = LgbFile::parse(&src.read("bg/ffxiv/roc_r1/fld/r1fz/level/bg.lgb").unwrap()).unwrap();
    for l in lgb.layers.iter().filter(|l| l.name.contains(&filter)) {
        println!("LAYER {}", l.name);
        let mut ms = vec![];
        models(&src, &l.instances, &IDENTITY, 0, &mut ms);
        let mut seen = std::collections::BTreeSet::new();
        for (path, p) in &ms {
            let name = path.rsplit('/').next().unwrap();
            let Ok(m) = xivsim_xivformats::mdl::MdlFile::read(&src, path) else {
                println!("  {name} at ({:.1},{:.1},{:.1}) UNREADABLE", p[0], p[1], p[2]);
                continue;
            };
            let b = m.bounding_boxes;
            println!("  {name} at ({:.1},{:.1},{:.1}) size ({:.1},{:.1},{:.1})", p[0], p[1], p[2], b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]);
            if seen.insert(path.clone()) {
                for mat in m.material_names() {
                    let tex: Vec<String> = match xivsim_xivformats::mtrl::MtrlFile::read(&src, &mat) {
                        Ok(t) => t.textures.iter().map(|x| x.path.rsplit('/').next().unwrap().to_string()).collect(),
                        Err(_) => vec!["?".into()],
                    };
                    println!("      mat {} : {}", mat.rsplit('/').next().unwrap(), tex.join(" "));
                }
            }
        }
    }
}

/// The eight `a2_gimk2` groups that MapEffect index 0..7 drives (P2 eye of Sanctity of the Ward, docs/tech/decor-re/dsr-eye-orders.md):
/// where each is placed (bearing from the centre, compass degrees clockwise from north, +z = south), then the group's slot table
/// (bit -> timeline), its timelines and what they target. Run with `dsr_eye_groups`.
#[test]
#[ignore]
fn dsr_eye_groups() {
    let src = DirSource::new(repo().join("packs/dsr/game"));
    let lgb = LgbFile::parse(&src.read("bg/ffxiv/roc_r1/fld/r1fz/level/bg.lgb").unwrap()).unwrap();
    let mut asset = String::new();
    for l in &lgb.layers {
        for o in &l.instances {
            if (8600159..=8600166).contains(&o.instance_id) {
                let p = mat_point(&o.transform.matrix(), [0.0; 3]);
                let (dx, dz) = (f64::from(p[0]) - 100.0, f64::from(p[2]) - 100.0);
                let bearing = dx.atan2(-dz).to_degrees().rem_euclid(360.0);
                println!("index {} id {} at ({:.2}, {:.2}, {:.2}) bearing {:.1} radius {:.1}", o.instance_id - 8600159, o.instance_id, p[0], p[1], p[2], bearing, dx.hypot(dz));
                if let InstanceKind::SharedGroup(s) = &o.kind {
                    asset = s.asset_path.clone();
                }
            }
        }
    }
    let sgb = xivsim_xivformats::sgb::SgbFile::parse(&src.read(&asset).unwrap()).unwrap();
    println!("== {asset}");
    println!("slots (bit -> timeline): {:?}; default timeline {:?}", sgb.slots(), sgb.default_timeline());
    for l in sgb.layers() {
        for i in &l.instances {
            match &i.kind {
                InstanceKind::Vfx(v) => println!(" vfx {} {:?} auto {}", i.instance_id, v.asset_path, v.is_auto_play),
                InstanceKind::Bg(b) => println!(" bg {} {:?}", i.instance_id, b.asset_path),
                InstanceKind::SharedGroup(g) => println!(" sg {} {:?}", i.instance_id, g.asset_path),
                _ => println!(" other {} type {}", i.instance_id, i.asset_type),
            }
        }
    }
    for (k, c) in sgb.clips().iter().enumerate() {
        println!(" tl {k} {:?} len {}", c.name, c.length);
        for a in &c.actors {
            let items: Vec<_> = a.items.iter().map(|t| format!("{}:{:?}", t.time, t.item)).collect();
            println!("   target {:?} curves {} items {items:?}", a.target, a.curves.len());
        }
    }
}

/// Looks up the LayoutIds of ContentDirectorManagedSG row 76 (collect sheet-dump) among the instance ids of every LGB of r1fz.
/// Also lists every top-level SharedGroup of bg.lgb whose id is not in the table. Run with `dsr_managed_sg`.
#[test]
#[ignore]
fn dsr_managed_sg() {
    let src = DirSource::new(repo().join("packs/dsr/game"));
    let base = "bg/ffxiv/roc_r1/fld/r1fz/level/";
    let ids: [(u32, u32); 9] = [(0, 8600159), (1, 8600160), (2, 8600161), (3, 8600162), (4, 8600163), (5, 8600164), (6, 8600165), (7, 8600166), (8, 8601603)];
    for f in ["bg.lgb", "planmap.lgb", "planevent.lgb", "planlive.lgb", "planner.lgb", "vfx.lgb", "sound.lgb", "lvb"] {
        if f == "lvb" {
            continue;
        }
        let lgb = LgbFile::parse(&src.read(&format!("{base}{f}")).unwrap()).unwrap();
        for l in &lgb.layers {
            for o in &l.instances {
                if let Some((sub, id)) = ids.iter().find(|(_, id)| *id == o.instance_id) {
                    let what = match &o.kind {
                        InstanceKind::SharedGroup(s) => format!("SG {}", s.asset_path),
                        InstanceKind::Bg(b) => format!("BG {}", b.asset_path),
                        _ => "other".to_string(),
                    };
                    println!("sub {sub} id {id} -> {f} layer {} (id {}) lsets {:?} : {what}", l.name, l.layer_id, l.layer_set_referenced_list.layer_set_ids);
                }
            }
        }
    }
}

#[test]
#[ignore]
fn dsr_survey() {
    let src = DirSource::new(repo().join("packs/dsr/game"));
    let base = "bg/ffxiv/roc_r1/fld/r1fz/level/";
    let detail = std::env::var("DSR_DETAIL").unwrap_or_default();
    for f in ["bg.lgb", "planmap.lgb", "planevent.lgb", "planlive.lgb", "planner.lgb", "vfx.lgb", "sound.lgb"] {
        let lgb = LgbFile::parse(&src.read(&format!("{base}{f}")).unwrap()).unwrap();
        for l in &lgb.layers {
            let mut bg = 0;
            let mut sg = 0;
            let mut li = 0;
            let mut ot = 0;
            for o in &l.instances {
                match o.kind {
                    InstanceKind::Bg(_) => bg += 1,
                    InstanceKind::SharedGroup(_) => sg += 1,
                    InstanceKind::Light(_) => li += 1,
                    _ => ot += 1,
                }
            }
            println!(
                "{f}:{} id={} festival={}/{} lsref_type={} lsets={:?} vis={} ps3={} temp={} vmask={:#x} bg {bg} sg {sg} light {li} other {ot}",
                l.name, l.layer_id, l.festival_id, l.festival_phase_id, l.layer_set_referenced_list.referenced_type, l.layer_set_referenced_list.layer_set_ids, l.tool_mode_visible, l.ps3_visible, l.is_temporary, l.version_mask
            );
            if detail == "sum" && f == "bg.lgb" {
                let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                let mut names = std::collections::BTreeMap::<String, usize>::new();
                for o in &l.instances {
                    let p = o.transform.translation;
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                    let n = match &o.kind {
                        InstanceKind::Bg(b) => b.asset_path.rsplit('/').next().unwrap().to_string(),
                        InstanceKind::SharedGroup(s) => s.asset_path.rsplit('/').next().unwrap().to_string(),
                        _ => continue,
                    };
                    *names.entry(n).or_default() += 1;
                }
                let first: Vec<String> = names.iter().take(6).map(|(k, v)| format!("{k}x{v}")).collect();
                println!("    bbox x {:.0}..{:.0} y {:.0}..{:.0} z {:.0}..{:.0} | {}", lo[0], hi[0], lo[1], hi[1], lo[2], hi[2], first.join(" "));
            } else if !detail.is_empty() && l.name.contains(&detail) {
                let mut out = vec![];
                walk(&src, &l.instances, &IDENTITY, 0, &mut out);
                for s in out {
                    println!("    {s}");
                }
            }
        }
    }
}

/// Every layer of every LGB of the territory with its instance types (asset type name x count), the default-state fields of its header
/// (festival, layer sets, OB sets) and where the BG / SharedGroup instances stand (ground-floor test of coplanar models).
/// `cargo test -p xivsim-xivformats --test dsr_survey dsr_inventory --target-dir target-t1 -- --ignored --nocapture`.
#[test]
#[ignore]
fn dsr_inventory() {
    use std::collections::BTreeMap;
    use xivsim_xivformats::layer::asset_type;
    let src = DirSource::new(repo().join("packs/dsr/game"));
    let base = "bg/ffxiv/roc_r1/fld/r1fz/level/";
    for f in ["bg.lgb", "planmap.lgb", "planevent.lgb", "planlive.lgb", "planner.lgb", "vfx.lgb", "sound.lgb"] {
        let lgb = LgbFile::parse(&src.read(&format!("{base}{f}")).unwrap()).unwrap();
        for l in &lgb.layers {
            let mut kinds = BTreeMap::<&str, usize>::new();
            for o in &l.instances {
                *kinds.entry(asset_type::name(o.asset_type)).or_default() += 1;
            }
            let en: Vec<String> = l.ob_set_enable_referenced.iter().map(|e| format!("{}:{}/{}", e.instance_id, e.ob_set_enable, e.ob_set_emissive_enable)).collect();
            println!(
                "{f}:{} festival={}/{} lsets={:?} ob_set={} ob_enable={:?} kinds={:?}",
                l.name, l.festival_id, l.festival_phase_id, l.layer_set_referenced_list.layer_set_ids, l.ob_set_referenced.len(), en, kinds
            );
        }
    }
}
