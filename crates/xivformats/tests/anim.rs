//! Animation formats on the TEA pack: every `.sklb`, `.pap` and `.tmb` under `packs/*/game` is parsed; PAP clips are
//! sampled and compared with the clips the trusted C# exporter baked into the `.glb` files
//! (`Waju-Sims/waju-sim/assets/tea/anim/*.glb` + `.anim.json`, `XIVSIM_ANIM_GLB_DIR` overrides, else under `WAJU_DIR`); TMB contents are
//! compared with XivExport's `tmb-dump` output (made by `tools/xivexport_tmb_ref.ps1`, `XIVSIM_XIVEXPORT_REF`
//! overrides). Every test is skipped when its inputs are absent.
//!
//! `cargo test -p xivsim-xivformats --test anim -- --nocapture --test-threads 1` prints the reports; the clip report is
//! also written to `target-fmt/xivformats-anim-report.md` (`XIVSIM_ANIM_REPORT` overrides).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use xivsim_xivformats::anim::{model_space, Clip, RootMotion};
use xivsim_xivformats::gltf::Gltf;
use xivsim_xivformats::havok::{Animation, QsTransform};
use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::sklb::SklbFile;
use xivsim_xivformats::tmb::TmbFile;
use xivsim_xivformats::{DirSource, FormatError, GameSource};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn game_dirs() -> Vec<PathBuf> {
    let Ok(packs) = std::fs::read_dir(repo().join("packs")) else { return Vec::new() };
    let mut v: Vec<_> = packs.flatten().map(|p| p.path().join("game")).filter(|g| g.is_dir()).collect();
    v.sort();
    v
}

/// `(game dir, game path)` of every file with this extension under `packs/*/game`.
fn game_files(ext: &str) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for g in game_dirs() {
        walk(&g, &g, ext, &mut out);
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

/// Reads a game path from the first pack that has it.
fn read_game(path: &str) -> Option<Vec<u8>> {
    game_dirs().into_iter().find_map(|g| DirSource::new(g).read(path).ok())
}

#[test]
fn every_sklb_parses() {
    let files = game_files("sklb");
    if files.is_empty() {
        eprintln!("(no .sklb under packs/*/game: skipped)");
        return;
    }
    let mut failed = Vec::new();
    for (root, p) in &files {
        match SklbFile::read(&DirSource::new(root), p) {
            Ok(s) => {
                let sk = s.skeleton();
                for (i, t) in sk.reference_pose.iter().enumerate() {
                    let n: f32 = t.rotation.iter().map(|v| v * v).sum::<f32>().sqrt();
                    assert!((n - 1.0).abs() < 1e-3, "{p}: bone {} |q| = {n}", sk.bone_names[i]);
                }
                println!("{p}: version {:08X}, {} skeleton(s), {} bones", s.version, s.container.skeletons.len(), sk.bone_names.len());
            }
            Err(e) => failed.push(format!("{p}: {e}")),
        }
    }
    println!("sklb: {} files, {} failed", files.len(), failed.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn every_pap_parses_and_samples() {
    let files = game_files("pap");
    if files.is_empty() {
        eprintln!("(no .pap under packs/*/game: skipped)");
        return;
    }
    let mut failed = Vec::new();
    let mut unsupported = Vec::new();
    let mut codecs: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    let (mut anims, mut samples, mut worst_norm, mut worst_at) = (0usize, 0usize, 0f32, String::new());
    let (mut tracks_sampled, mut off_unit) = (0usize, 0usize);
    for (root, p) in &files {
        let pap = match PapFile::read(&DirSource::new(root), p) {
            Ok(x) => x,
            Err(e) => {
                failed.push(format!("{p}: {e}"));
                continue;
            }
        };
        for a in &pap.animations {
            anims += 1;
            let b = pap.binding(a);
            *classes.entry(b.animation.class_name().to_owned()).or_default() += 1;
            let Animation::SplineCompressed(s) = &b.animation else { continue };
            match s.rotation_quantizations() {
                Ok(q) => q.iter().for_each(|q| *codecs.entry(q.name()).or_default() += 1),
                Err(e) => failed.push(format!("{p} {}: {e}", a.name)),
            }
            for k in 0..=4 {
                let t = s.duration * k as f32 / 4.0;
                match s.sample(t) {
                    Ok(tr) => {
                        samples += 1;
                        for (ti, x) in tr.iter().enumerate() {
                            let n: f32 = x.rotation.iter().map(|v| v * v).sum::<f32>().sqrt();
                            assert!(x.translation.iter().chain(&x.scale).chain(&x.rotation).all(|v| v.is_finite()), "{p} {} t={t}: {x:?}", a.name);
                            tracks_sampled += 1;
                            if (n - 1.0).abs() > 0.01 {
                                off_unit += 1;
                            }
                            if (n - 1.0).abs() > worst_norm {
                                worst_norm = (n - 1.0).abs();
                                let m = s.block_masks(s.block_of(t)).unwrap()[ti];
                                let q = xivsim_xivformats::havok::RotationQuantization::from_raw((m[0] >> 2) & 15).unwrap();
                                worst_at = format!("{p} {} t={t:.3} track {ti}, {} rotation mask {:#04x}", a.name, q.name(), m[2]);
                            }
                        }
                    }
                    Err(e @ FormatError::Unsupported { .. }) => {
                        unsupported.push(format!("{p} {}: {e}", a.name));
                        break;
                    }
                    Err(e) => {
                        failed.push(format!("{p} {} t={t}: {e}", a.name));
                        break;
                    }
                }
            }
        }
    }
    println!("pap: {} files, {anims} animations, {samples} poses sampled, max ||q|-1| before normalisation {worst_norm:.2e} ({worst_at})", files.len());
    assert!(unsupported.is_empty() || std::env::var_os("XIVSIM_ALLOW_UNSUPPORTED").is_some(), "{unsupported:#?}");
    println!("track samples with ||q|-1| > 0.01: {off_unit}/{tracks_sampled}");
    println!("animation classes: {classes:?}");
    println!("rotation codecs (animations using each): {codecs:?}");
    for u in &unsupported {
        println!("UNSUPPORTED {u}");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

fn ref_dir() -> PathBuf {
    std::env::var_os("XIVSIM_XIVEXPORT_REF").map(PathBuf::from).unwrap_or_else(|| repo().join("target-fmt/xivexport-ref"))
}

#[test]
fn every_tmb_parses_and_matches_xivexport() {
    let files = game_files("tmb");
    if files.is_empty() {
        eprintln!("(no .tmb under packs/*/game: skipped)");
        return;
    }
    let rd = ref_dir().join("tmb");
    let mut failed = Vec::new();
    let (mut compared, mut missing_ref) = (0, 0);
    let mut magics: BTreeMap<String, usize> = BTreeMap::new();
    for (root, p) in &files {
        let t = match TmbFile::read(&DirSource::new(root), p) {
            Ok(t) => t,
            Err(e) => {
                failed.push(format!("{p}: {e}"));
                continue;
            }
        };
        for i in &t.items {
            *magics.entry(i.magic.clone()).or_default() += 1;
            assert_eq!(&t.raw[i.offset..i.offset + i.size], &i.raw[..]);
        }
        let rf = rd.join(format!("{}.txt", p.replace('/', "__")));
        let Ok(reference) = std::fs::read_to_string(&rf) else {
            missing_ref += 1;
            continue;
        };
        compared += 1;
        let ours = t.xivexport_dump(p);
        let reference = reference.replace("\r\n", "\n");
        if ours.trim_end() != reference.trim_end() {
            let diff = ours.lines().zip(reference.lines()).find(|(a, b)| a != b).map(|(a, b)| format!("ours: {a}\nref:  {b}")).unwrap_or_else(|| "line count differs".into());
            failed.push(format!("{p}: differs from tmb-dump\n{diff}"));
        }
    }
    println!("tmb: {} files, {compared} compared with tmb-dump, {missing_ref} without reference; items by magic: {magics:?}", files.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Truncated and corrupted copies of every animation file give an error or a value, never a panic.
#[test]
fn damaged_files_do_not_panic() {
    let mut files = game_files("sklb");
    files.extend(game_files("pap"));
    files.extend(game_files("tmb"));
    if files.is_empty() {
        eprintln!("(no animation files under packs/*/game: skipped)");
        return;
    }
    let parse = |p: &str, d: &[u8]| {
        if p.ends_with(".tmb") {
            let _ = TmbFile::parse(d);
        } else if p.ends_with(".sklb") {
            let _ = SklbFile::parse(d);
        } else if let Ok(pap) = PapFile::parse(d) {
            for b in &pap.container.bindings {
                if let Animation::SplineCompressed(s) = &b.animation {
                    let _ = s.sample(s.duration * 0.5);
                }
            }
        }
    };
    let mut panics = Vec::new();
    let mut variants = 0;
    // deterministic positions: a simple LCG
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    for (root, p) in &files {
        let d = std::fs::read(root.join(p)).unwrap();
        let mut cases: Vec<Vec<u8>> = (1..8).map(|k| d[..d.len() * k / 8].to_vec()).collect();
        for _ in 0..12 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let mut c = d.clone();
            let i = (seed >> 33) as usize % c.len();
            c[i] ^= 1 << ((seed >> 20) % 8);
            if (seed >> 40) % 3 == 0 && i + 4 <= c.len() {
                c[i..i + 4].copy_from_slice(&[0xff, 0xff, 0xff, 0x7f]);
            }
            cases.push(c);
        }
        for c in cases {
            variants += 1;
            if let Err(e) = std::panic::catch_unwind(|| parse(p, &c)) {
                let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                panics.push(format!("{p} ({} bytes): {msg}", c.len()));
            }
        }
    }
    println!("{variants} damaged variants of {} files, {} panics", files.len(), panics.len());
    assert!(panics.is_empty(), "{panics:#?}");
}

// ---------------------------------------------------------------------------------------------------------------
// Clips against the exported glb files

fn anim_dir() -> Option<PathBuf> {
    let d = std::env::var_os("XIVSIM_ANIM_GLB_DIR").map(PathBuf::from).or_else(|| std::env::var_os("WAJU_DIR").map(|w| PathBuf::from(w).join("waju-sim/assets/tea/anim")))?;
    d.is_dir().then_some(d)
}

/// Clip name of the C# exporter (`AnimExport.ClipName`).
fn clip_name(pap: &str, anim: &str, count: usize) -> String {
    if pap.contains("/bt_common/resident/") {
        return anim.to_owned();
    }
    let rel = match pap.find("/bt_common/") {
        Some(i) => &pap[i + "/bt_common/".len()..],
        None => pap.rsplit('/').next().unwrap(),
    };
    let rel = rel.strip_suffix(".pap").unwrap_or(rel).replace('/', "_");
    if count > 1 {
        format!("{rel}_{anim}")
    } else {
        rel
    }
}

/// Skeleton path of the model a pap belongs to (`chara/<kind>/<id>/...`), as the C# exporter derives it.
fn skeleton_path(pap: &str) -> Option<String> {
    let mut it = pap.split('/');
    (it.next()? == "chara").then_some(())?;
    let kind = it.next()?;
    let id = it.next()?;
    Some(format!("chara/{kind}/{id}/skeleton/base/b0001/skl_{id}b0001.sklb"))
}

struct Channel {
    times: Vec<f32>,
    values: Vec<Vec<f32>>,
}

/// Largest component difference of two quaternions, up to sign (q and -q are the same rotation; the exporter flips
/// signs to keep consecutive keys in one hemisphere). An angle from acos(dot) would bottom out at ~1e-3 rad in f32.
fn quat_diff(a: [f32; 4], b: [f32; 4]) -> f32 {
    let d = |s: f32| (0..4).map(|i| (a[i] - s * b[i]).abs()).fold(0f32, f32::max);
    d(1.0).min(d(-1.0))
}

#[derive(Default)]
struct ClipErr {
    t: f32,
    r: f32,
    s: f32,
    model: f32,
    keys: usize,
}

const TOL_T: f32 = 1e-4; // relative to max(1, |t|)
const TOL_R: f32 = 1e-5; // quaternion component, up to sign
const TOL_S: f32 = 1e-4;
const TOL_MODEL: f32 = 1e-3; // relative to max(1, |p|)

#[test]
fn clips_match_exported_glb() {
    let Some(ad) = anim_dir() else {
        eprintln!("(no exported glb folder: skipped)");
        return;
    };
    if game_dirs().is_empty() {
        eprintln!("(no packs/*/game: skipped)");
        return;
    }
    let mut jsons: Vec<_> = std::fs::read_dir(&ad).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".anim.json")).collect();
    jsons.sort();
    let mut report = String::from("# Clips vs exported glb\n\n| model | clip | keys | max dT | max dQ | max dS | max model dP | result |\n|---|---|---|---|---|---|---|---|\n");
    let mut failures = Vec::new();
    let (mut ok, mut total) = (0, 0);
    for j in &jsons {
        let model = j.file_name().unwrap().to_string_lossy().trim_end_matches(".anim.json").to_owned();
        let meta: Value = serde_json::from_slice(&std::fs::read(j).unwrap()).unwrap();
        let glb_path = ad.join(meta["glb"].as_str().unwrap());
        let glb = Gltf::from_glb(&std::fs::read(&glb_path).unwrap(), &|u| Err(FormatError::NotFound(u.into()))).unwrap();
        let clips = meta["clips"].as_object().unwrap();
        let first_pap = clips.values().next().and_then(|c| c["pap"].as_str()).unwrap_or("");
        let Some(skel_path) = skeleton_path(first_pap) else { continue };
        let Some(skel_bytes) = read_game(&skel_path) else {
            for c in clips.keys() {
                total += 1;
                failures.push(format!("{model} {c}: skeleton {skel_path} not in the pack"));
            }
            continue;
        };
        let sklb = SklbFile::parse(&skel_bytes).unwrap();
        let skel = sklb.skeleton();

        // glb joints = skeleton bones in order
        let joints: Vec<usize> = glb.json["skins"][0]["joints"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
        let nodes = glb.nodes();
        assert_eq!(joints.len(), skel.bone_names.len(), "{model}: joint count");
        let mut bone_of_node = BTreeMap::new();
        for (b, &n) in joints.iter().enumerate() {
            assert_eq!(nodes[n]["name"].as_str(), Some(skel.bone_names[b].as_str()), "{model}: joint {b} name");
            bone_of_node.insert(n, b);
        }
        // hierarchy and rest pose
        for (b, &n) in joints.iter().enumerate() {
            for c in nodes[n]["children"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                if let Some(&cb) = bone_of_node.get(&(c.as_u64().unwrap() as usize)) {
                    assert_eq!(skel.parents[cb], b as i32, "{model}: parent of {}", skel.bone_names[cb]);
                }
            }
        }

        let animations = glb.json["animations"].as_array().cloned().unwrap_or_default();
        let mut pap_cache: BTreeMap<String, Option<PapFile>> = BTreeMap::new();
        for (clip, info) in clips {
            total += 1;
            let pap_path = info["pap"].as_str().unwrap().to_owned();
            let pap = pap_cache.entry(pap_path.clone()).or_insert_with(|| read_game(&pap_path).map(|b| PapFile::parse(&b).unwrap()));
            let Some(pap) = pap.as_ref() else {
                failures.push(format!("{model} {clip}: pap {pap_path} not in the pack"));
                report += &format!("| {model} | {clip} | | | | | | pap not in pack |\n");
                continue;
            };
            let count = pap.animations.len();
            let Some(entry) = pap.animations.iter().find(|a| clip_name(&pap_path, &a.name, count) == *clip) else {
                failures.push(format!("{model} {clip}: no animation of {pap_path} has this clip name"));
                continue;
            };
            let clip_obj = match Clip::new(pap.binding(entry)) {
                Ok(c) => c,
                Err(e) => {
                    failures.push(format!("{model} {clip}: {e}"));
                    continue;
                }
            };
            let Some(ga) = animations.iter().find(|a| a["name"].as_str() == Some(clip.as_str())) else {
                failures.push(format!("{model} {clip}: not in the glb"));
                continue;
            };
            // channels: bone -> path -> keys
            let mut chans: BTreeMap<(usize, String), Channel> = BTreeMap::new();
            for ch in ga["channels"].as_array().unwrap() {
                let node = ch["target"]["node"].as_u64().unwrap() as usize;
                let Some(&bone) = bone_of_node.get(&node) else { continue };
                let path = ch["target"]["path"].as_str().unwrap().to_owned();
                let sampler = &ga["samplers"][ch["sampler"].as_u64().unwrap() as usize];
                let input = glb.accessor(sampler["input"].as_u64().unwrap() as usize).unwrap();
                let output = glb.accessor(sampler["output"].as_u64().unwrap() as usize).unwrap();
                let values = (0..output.count).map(|i| output.get(i).to_vec()).collect();
                chans.insert((bone, path), Channel { times: input.data.clone(), values });
            }
            let driven = clip_obj.driven_bones(skel);
            let mut err = ClipErr::default();
            let mut problems = BTreeSet::new();
            // every key time of the clip (the union over channels: 30 fps frames)
            let mut times: Vec<f32> = chans.values().flat_map(|c| c.times.iter().copied()).collect();
            times.sort_by(f32::total_cmp);
            times.dedup();
            for &t in &times {
                // C# samples at timeMs = f * 1000 / 30, then divides by 1000
                let f = (t * 30.0).round();
                let ts = (f * 1000.0 / 30.0) / 1000.0;
                let ours = match clip_obj.sample_local_unclamped(skel, ts, RootMotion::RemoveHorizontal) {
                    Ok(p) => p,
                    Err(e) => {
                        problems.insert(e.to_string());
                        break;
                    }
                };
                // glb local pose at t (keys are at these times, or a single key for undriven bones)
                let mut theirs: Vec<QsTransform> = skel.reference_pose.clone();
                for b in 0..skel.bone_names.len() {
                    for (path, n) in [("translation", 3usize), ("rotation", 4), ("scale", 3)] {
                        let Some(c) = chans.get(&(b, path.to_owned())) else { continue };
                        let k = c.times.iter().position(|&x| (x - t).abs() < 1e-4).or_else(|| (c.times.len() == 1).then_some(0));
                        let Some(k) = k else {
                            problems.insert(format!("bone {} {path}: no key at {t}", skel.bone_names[b]));
                            continue;
                        };
                        let v = &c.values[k];
                        assert_eq!(v.len(), n);
                        match path {
                            "translation" => theirs[b].translation = [v[0], v[1], v[2]],
                            "rotation" => theirs[b].rotation = [v[0], v[1], v[2], v[3]],
                            _ => theirs[b].scale = [v[0], v[1], v[2]],
                        }
                    }
                    if !driven[b] && chans.contains_key(&(b, "translation".into())) && chans[&(b, "translation".into())].times.len() > 1 {
                        problems.insert(format!("bone {} animated in the glb but not driven by the clip", skel.bone_names[b]));
                    }
                }
                for b in 0..skel.bone_names.len() {
                    let (o, g) = (&ours[b], &theirs[b]);
                    for i in 0..3 {
                        err.t = err.t.max((o.translation[i] - g.translation[i]).abs() / g.translation[i].abs().max(1.0));
                        err.s = err.s.max((o.scale[i] - g.scale[i]).abs());
                    }
                    err.r = err.r.max(quat_diff(o.rotation, g.rotation));
                }
                let (mo, mg) = (model_space(skel, &ours), model_space(skel, &theirs));
                for b in 0..skel.bone_names.len() {
                    for i in 12..15 {
                        err.model = err.model.max((mo[b][i] - mg[b][i]).abs() / mg[b][i].abs().max(1.0));
                    }
                }
                err.keys += 1;
            }
            let pass = problems.is_empty() && err.t <= TOL_T && err.r <= TOL_R && err.s <= TOL_S && err.model <= TOL_MODEL && err.keys > 0;
            report += &format!(
                "| {model} | {clip} | {} | {:.1e} | {:.1e} | {:.1e} | {:.1e} | {} |\n",
                err.keys,
                err.t,
                err.r,
                err.s,
                err.model,
                if pass { "ok".to_owned() } else { format!("FAIL {}", problems.iter().cloned().collect::<Vec<_>>().join("; ")) }
            );
            if pass {
                ok += 1;
            } else {
                failures.push(format!(
                    "{model} {clip}: keys {} dT {:.2e} dQ {:.2e} dS {:.2e} dP {:.2e} {:?}",
                    err.keys, err.t, err.r, err.s, err.model, problems
                ));
            }
        }
    }
    report += &format!("\n{ok}/{total} clips within tolerance (dT {TOL_T:e} rel, dQ {TOL_R:e} per quaternion component up to sign, dS {TOL_S:e}, model dP {TOL_MODEL:e} rel).\n");
    if !failures.is_empty() {
        report += "\n## Failures\n\n";
        for f in &failures {
            report += &format!("- {f}\n");
        }
    }
    let out = std::env::var_os("XIVSIM_ANIM_REPORT").map(PathBuf::from).unwrap_or_else(|| repo().join("target-fmt/xivformats-anim-report.md"));
    if let Some(p) = out.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let _ = std::fs::write(&out, &report);
    println!("{ok}/{total} clips match the exported glb (report: {})", out.display());
    for f in &failures {
        println!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} clip(s) differ, see {}", failures.len(), out.display());
}
