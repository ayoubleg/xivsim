//! Dev probe (native only): `cargo run -p xivsim-anim --example anim_probe -- <cmd> ...`
//!   tmb <file.tmb>...         items of action timelines (C009 animation keys, C012 effects) with their frame
//!   pap <file.pap>...         animations of a pap: name, face flag, additive, duration, tracks
//!   sklb <file.sklb>          bone list
//!   gltf <file.glb>           node tree of a glTF / glb (Meddle export), skins and their joint counts
//!   glbcmp <file.glb> <part.sklb>...   glTF node world matrices against the rig's reference model space, by bone
//!                             name (is the Meddle glTF frame the rig's model frame?)
//!   sample <pap> <anim> <base.sklb> [part.sklb...]   xivsim_anim (rig merged by name, `Clip::sample_into`) against
//!                             `xivsim_xivformats::anim::Clip::sample_local` on the base skeleton, model space, 0..duration
//!   bones <pap> <anim> <base.sklb> <bone>...   model-space positions and scale at the timeline's 30 Hz
//! Paths are file paths (not game paths).

use xivsim_xivformats::gltf::Gltf;
use xivsim_xivformats::havok::Animation;
use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::sklb::SklbFile;
use xivsim_xivformats::tmb::{TmbData, TmbFile};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("usage: anim_probe tmb|pap|sklb|gltf <files>");
        return;
    };
    if cmd == "glbcmp" {
        glbcmp(&args[1..]);
        return;
    }
    if cmd == "sample" {
        sample(&args[1..]);
        return;
    }
    if cmd == "bones" {
        bones(&args[1..]);
        return;
    }
    if cmd == "weapons" {
        weapons(&args[1..]);
        return;
    }
    for f in &args[1..] {
        let bytes = match std::fs::read(f) {
            Ok(b) => b,
            Err(e) => {
                println!("{f}: {e}");
                continue;
            }
        };
        match cmd.as_str() {
            "tmb" => match TmbFile::parse(&bytes) {
                Ok(t) => {
                    println!("{f}: length {} frames", t.length);
                    for it in &t.items {
                        match &it.data {
                            TmbData::Animation { duration, unk1, path } => println!("  {} id {} t {} C009 dur {duration} unk {unk1} '{path}'", it.magic, it.id, it.time),
                            TmbData::Vfx(v) => println!("  {} id {} t {} C012 '{}'", it.magic, it.id, it.time, v.path),
                            TmbData::Raw if it.magic == "C010" => {
                                // dump the i32 fields after the common header, and the string an offset field points to
                                let r = &it.raw;
                                let ints: Vec<i32> = (12..r.len()).step_by(4).filter(|o| o + 4 <= r.len()).map(|o| i32::from_le_bytes(r[o..o + 4].try_into().unwrap())).collect();
                                let floats: Vec<f32> = ints.iter().map(|i| f32::from_bits(*i as u32)).collect();
                                let mut strs = Vec::new();
                                for (k, v) in ints.iter().enumerate() {
                                    let at = it.offset as i64 + 8 + *v as i64;
                                    if *v > 0 && (at as usize) < t.raw.len() {
                                        let s = &t.raw[at as usize..];
                                        let end = s.iter().position(|&b| b == 0).unwrap_or(0).min(80);
                                        let txt = String::from_utf8_lossy(&s[..end]).to_string();
                                        if txt.len() > 2 && txt.chars().all(|c| c.is_ascii_graphic()) {
                                            strs.push(format!("field +{} -> '{txt}'", 12 + 4 * k));
                                        }
                                    }
                                }
                                println!("  {} id {} t {} ints {ints:?} floats {floats:?} {strs:?}", it.magic, it.id, it.time)
                            }
                            TmbData::Raw if it.magic.starts_with('C') => println!("  {} id {} t {}", it.magic, it.id, it.time),
                            _ => {}
                        }
                    }
                }
                Err(e) => println!("{f}: {e}"),
            },
            "pap" => match PapFile::parse(&bytes) {
                Ok(p) => {
                    println!("{f}: model type {} id {} variant {}", p.model_type, p.model_id, p.variant);
                    for a in &p.animations {
                        let b = p.binding(a);
                        let tracks = match &b.animation {
                            Animation::SplineCompressed(s) => s.number_of_transform_tracks,
                            _ => 0,
                        };
                        println!(
                            "  {:<28} kind {} face {} additive {} dur {:.3} tracks {tracks} skel {:?} class {}",
                            a.name,
                            a.kind,
                            a.face,
                            b.additive,
                            b.animation.duration(),
                            b.original_skeleton_name,
                            b.animation.class_name()
                        );
                    }
                }
                Err(e) => println!("{f}: {e}"),
            },
            "sklb" => match SklbFile::parse(&bytes) {
                Ok(s) => {
                    let k = s.skeleton();
                    println!("{f}: {} bones, name {:?}", k.bone_names.len(), k.name);
                    for (i, n) in k.bone_names.iter().enumerate() {
                        println!("  {i} {n} parent {} t {:?}", k.parents[i], k.reference_pose[i].translation);
                    }
                }
                Err(e) => println!("{f}: {e}"),
            },
            "gltf" => match Gltf::from_glb(&bytes, &|u: &str| Err(xivsim_xivformats::FormatError::NotFound(u.to_string()))) {
                Ok(g) => {
                    let nodes = g.nodes();
                    let mut parent = vec![usize::MAX; nodes.len()];
                    for (i, n) in nodes.iter().enumerate() {
                        for c in n.get("children").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_u64()) {
                            parent[c as usize] = i;
                        }
                    }
                    for (i, n) in nodes.iter().enumerate() {
                        let name = n.get("name").and_then(|v| v.as_str()).unwrap_or("?");
                        let depth = {
                            let mut d = 0;
                            let mut p = parent[i];
                            while p != usize::MAX && d < 100 {
                                d += 1;
                                p = parent[p];
                            }
                            d
                        };
                        let extra = if n.get("mesh").is_some() { format!(" mesh {} skin {:?}", n["mesh"], n.get("skin")) } else { String::new() };
                        let has_xf = ["matrix", "translation", "rotation", "scale"].iter().filter(|k| n.get(**k).is_some()).map(|k| *k).collect::<Vec<_>>().join(",");
                        println!("{i:4} {}{name} [{has_xf}]{extra}", "  ".repeat(depth));
                    }
                    for (si, s) in g.skins().iter().enumerate() {
                        let j = s.get("joints").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                        println!("skin {si}: {j} joints, skeleton {:?}", s.get("skeleton"));
                    }
                }
                Err(e) => println!("{f}: {e}"),
            },
            _ => eprintln!("unknown command {cmd}"),
        }
    }
}

/// `weapons <file.glb> <attach.wtd> <c.atch>`: for each weapon skin of a Meddle export (mesh `wNNNN...`), the root joint's
/// local transform in the export (its parent bone, T, R, S) against the `.atch` entry of the weapon's type in the sheathed
/// state (1) and the drawn state (0), without and with the mirror (reverse-32 §3). Checks that the table's convention is
/// the export's node convention.
fn weapons(args: &[String]) {
    use xivsim_xivformats::meddle::floats;
    use xivsim_xivformats::weapon::{AttachTable, WeaponTypes};
    let [glb, wtd, atch] = args else {
        eprintln!("usage: weapons <file.glb> <attach.wtd> <c.atch>");
        return;
    };
    let g = Gltf::from_glb(&std::fs::read(glb).expect("glb"), &|u: &str| Err(xivsim_xivformats::FormatError::NotFound(u.to_string()))).expect("glb");
    let types = WeaponTypes::parse(&std::fs::read(wtd).expect("wtd")).expect("wtd");
    let table = AttachTable::parse(&std::fs::read(atch).expect("atch")).expect("atch");
    let nodes = g.nodes();
    let mut parent = vec![usize::MAX; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n.get("children").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_u64()) {
            parent[c as usize] = i;
        }
    }
    let name = |i: usize| nodes[i].get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut seen = std::collections::BTreeSet::new();
    for n in nodes {
        let (Some(mi), Some(si)) = (n.get("mesh").and_then(|v| v.as_u64()), n.get("skin").and_then(|v| v.as_u64())) else { continue };
        let mname = g.meshes()[mi as usize].get("name").and_then(|v| v.as_str()).unwrap_or("");
        let Some(set) = mname.strip_prefix('w').and_then(|s| s.get(..4)).and_then(|s| s.parse::<u32>().ok()) else { continue };
        let joints: Vec<usize> = g.skins()[si as usize]["joints"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
        let Some(&root) = joints.iter().find(|&&j| !joints.contains(&parent[j])) else { continue };
        if !seen.insert((set, root)) {
            continue;
        }
        let nd = &nodes[root];
        let f = |k: &str| nd.get(k).and_then(floats).unwrap_or_default();
        let code = types.stored_code(set);
        println!(
            "set {set} type {} root {} under {}: T {:?} R {:?} S {:?}",
            types.folder_code(set),
            name(root),
            name(parent[root]),
            f("translation"),
            f("rotation"),
            f("scale")
        );
        for state in [1usize, 0] {
            match table.state(code, state) {
                Some(s) => {
                    let q = s.quat_xyzw();
                    println!("    state {state}: bone {} S {} T {:?} euler {:?} Q {:?} (mirror bit {:?})", s.bone, s.scale, s.position, s.euler, q, table.mirror_bit(code));
                }
                None => println!("    state {state}: no entry"),
            }
        }
    }
}

fn read_skel(p: &str) -> SklbFile {
    SklbFile::parse(&std::fs::read(p).unwrap_or_else(|e| panic!("{p}: {e}"))).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn max_abs(a: &[f32; 16], b: &[f32; 16]) -> f32 {
    a.iter().zip(b).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
}

/// glTF world matrix of every node (matrix or T R S, parents from `children`).
fn glb_world(g: &Gltf) -> Vec<(String, [f32; 16])> {
    use xivsim_xivformats::anim::{mat4_mul, trs_matrix};
    use xivsim_xivformats::havok::QsTransform;
    use xivsim_xivformats::meddle::floats;
    let nodes = g.nodes();
    let mut parent = vec![usize::MAX; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in n.get("children").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_u64()) {
            parent[c as usize] = i;
        }
    }
    let local: Vec<[f32; 16]> = nodes
        .iter()
        .map(|n| {
            if let Some(m) = n.get("matrix").and_then(floats).filter(|m| m.len() == 16) {
                let mut a = [0f32; 16];
                a.copy_from_slice(&m);
                return a;
            }
            let t = n.get("translation").and_then(floats).filter(|v| v.len() == 3).map(|v| [v[0], v[1], v[2]]).unwrap_or([0.0; 3]);
            let r = n.get("rotation").and_then(floats).filter(|v| v.len() == 4).map(|v| [v[0], v[1], v[2], v[3]]).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let s = n.get("scale").and_then(floats).filter(|v| v.len() == 3).map(|v| [v[0], v[1], v[2]]).unwrap_or([1.0; 3]);
            trs_matrix(&QsTransform { translation: t, rotation: r, scale: s })
        })
        .collect();
    let mut world: Vec<Option<[f32; 16]>> = vec![None; nodes.len()];
    fn resolve(i: usize, local: &[[f32; 16]], parent: &[usize], world: &mut [Option<[f32; 16]>]) -> [f32; 16] {
        if let Some(m) = world[i] {
            return m;
        }
        let m = if parent[i] == usize::MAX { local[i] } else { mat4_mul(&resolve(parent[i], local, parent, world), &local[i]) };
        world[i] = Some(m);
        m
    }
    (0..nodes.len())
        .map(|i| (nodes[i].get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(), resolve(i, &local, &parent, &mut world)))
        .collect()
}

fn glbcmp(args: &[String]) {
    let [glb, parts @ ..] = args else {
        eprintln!("usage: glbcmp <file.glb> <part.sklb>...");
        return;
    };
    let g = Gltf::from_glb(&std::fs::read(glb).expect("glb"), &|u: &str| Err(xivsim_xivformats::FormatError::NotFound(u.to_string()))).expect("glb");
    let skels: Vec<SklbFile> = parts.iter().map(|p| read_skel(p)).collect();
    let refs: Vec<&xivsim_xivformats::havok::Skeleton> = skels.iter().map(|s| s.skeleton()).collect();
    let (rig, notes) = xivsim_anim::Rig::from_parts(&refs);
    for n in notes {
        println!("note: {n}");
    }
    let ms = rig.reference_model_space();
    let world = glb_world(&g);
    let (mut worst, mut worst_name, mut matched, mut over) = (0.0f32, String::new(), 0, Vec::new());
    for (name, w) in &world {
        let Some(b) = rig.bone(name) else { continue };
        matched += 1;
        let e = max_abs(w, &ms[b]);
        if e > worst {
            worst = e;
            worst_name = name.clone();
        }
        if e > 1e-3 {
            over.push(format!("{name} {e:.4}"));
        }
    }
    println!("{matched} glTF nodes matched rig bones ({} rig bones); worst max-abs {worst:.6} at {worst_name}", rig.len());
    println!("over 1e-3: {} {:?}", over.len(), over.iter().take(20).collect::<Vec<_>>());
    if let Some((_, w)) = world.iter().find(|(n, _)| n == "n_root") {
        println!("glTF n_root world {w:?}");
    }
}

fn bones(args: &[String]) {
    use xivsim_xivformats::anim::RootMotion;
    let [pap, anim, base, names @ ..] = args else {
        eprintln!("usage: bones <pap> <anim> <base.sklb> <bone>...");
        return;
    };
    let p = PapFile::parse(&std::fs::read(pap).expect("pap")).expect("pap");
    let a = p.animations.iter().find(|a| &a.name == anim).unwrap_or_else(|| panic!("no animation {anim}"));
    let base = read_skel(base);
    let (rig, _) = xivsim_anim::Rig::from_parts(&[base.skeleton()]);
    let clip = xivsim_anim::Clip::new(anim, pap, std::sync::Arc::new(p.binding(a).clone()), &base.skeleton().bone_names, &rig).expect("clip");
    let bones: Vec<_> = names.iter().map(|n| rig.bone(n).unwrap_or_else(|| panic!("no bone {n}"))).collect();
    let mut pose = rig.reference.clone();
    let mut ms = Vec::new();
    println!("frame bone x y z sx sy sz");
    for frame in 0..=(clip.duration * 30.0).round() as u32 {
        pose.clone_from(&rig.reference);
        clip.sample_into(frame as f32 / 30.0, &rig, RootMotion::RemoveHorizontal, &mut pose).expect("sample");
        rig.model_space(&pose, &mut ms);
        for (&idx, name) in bones.iter().zip(names) {
            let m = &ms[idx];
            let scale = |i: usize| m[i..i+3].iter().map(|x| x*x).sum::<f32>().sqrt();
            println!("{frame} {name} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4}", m[12], m[13], m[14], scale(0), scale(4), scale(8));
        }
    }
}

fn sample(args: &[String]) {
    use xivsim_xivformats::anim::{model_space, Clip as FClip, RootMotion};
    let [pap, anim, base, parts @ ..] = args else {
        eprintln!("usage: sample <pap> <anim> <base.sklb> [part.sklb...]");
        return;
    };
    let p = PapFile::parse(&std::fs::read(pap).expect("pap")).expect("pap");
    let a = p.animations.iter().find(|a| &a.name == anim).unwrap_or_else(|| panic!("no animation {anim}"));
    let binding = p.binding(a).clone();
    let base_s = read_skel(base);
    let extra: Vec<SklbFile> = parts.iter().map(|x| read_skel(x)).collect();
    let mut refs = vec![base_s.skeleton()];
    refs.extend(extra.iter().map(|s| s.skeleton()));
    let (rig, _) = xivsim_anim::Rig::from_parts(&refs);
    let names = base_s.skeleton().bone_names.clone();
    let clip = xivsim_anim::Clip::new(anim, pap, std::sync::Arc::new(binding.clone()), &names, &rig).expect("clip");
    let fclip = FClip::new(&binding).expect("fclip");
    let mut pose = Vec::new();
    let mut ms = Vec::new();
    let mut worst = 0.0f32;
    let steps = 30;
    for k in 0..=steps {
        let t = clip.duration * k as f32 / steps as f32;
        pose.clear();
        pose.extend_from_slice(&rig.reference);
        clip.sample_into(t, &rig, RootMotion::RemoveHorizontal, &mut pose).expect("sample");
        rig.model_space(&pose, &mut ms);
        let reference = fclip.sample_local(base_s.skeleton(), t, RootMotion::RemoveHorizontal).expect("fsample");
        let fms = model_space(base_s.skeleton(), &reference);
        for (i, n) in names.iter().enumerate() {
            let b = rig.bone(n).expect("base bone in rig");
            worst = worst.max(max_abs(&ms[b], &fms[i]));
        }
    }
    println!("{anim}: {} s, {} tracks mapped, {} base bones; worst model-space max-abs over {} samples: {worst:.3e}", clip.duration, clip.mapped_tracks, names.len(), steps + 1);
}
