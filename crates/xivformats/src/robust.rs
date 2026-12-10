//! Hostile-input harness for the readers a shared appearance can reach (docs/tech/skin-share.md, section "Audit of the readers").
//!
//! A file received from another player is only checked by size and hash (both announced by that player), so every reader must give
//! an error, never a panic, a hang or an unbounded allocation, whatever the bytes. This module is test support: [`exercise`] runs the
//! readers of one file type the way the loaders use them (parse, then walk what the parse returns), and [`sweep`] feeds it variants
//! of a real file (cut at every useful boundary, size / count / offset fields set to 0, 0xFFFFFFFF and neighbours of the bounds,
//! seeded random bytes). It is used by `tests/robust.rs` and by the app's tests on the installed game's files. Nothing here is on the
//! path of the engine.

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;
use std::time::{Duration, Instant};

use crate::anim::{Clip, RootMotion};
use crate::havok::{Animation, QsTransform, Skeleton};

/// Small deterministic generator (splitmix64): the same seed gives the same variants on every machine.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number in `0..n` (`n` > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

thread_local! {
    static LAST_PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                s.to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                String::new()
            };
            let mine = LAST_PANIC.try_with(|l| *l.borrow_mut() = format!("{place}: {msg}")).is_ok();
            if !mine {
                old(info);
            }
        }));
    });
}

/// A synthetic skeleton with `n` bones in a chain (animations are sampled against it).
pub fn synthetic_skeleton(n: usize) -> Skeleton {
    Skeleton {
        name: None,
        bone_names: (0..n).map(|i| format!("b{i}")).collect(),
        parents: (0..n).map(|i| i as i32 - 1).collect(),
        reference_pose: vec![QsTransform::IDENTITY; n],
    }
}

fn exercise_container(c: &crate::havok::AnimationContainer) {
    for s in &c.skeletons {
        let _ = s.bone_index("j_kao");
        let _ = crate::anim::model_space(s, &s.reference_pose);
    }
    let skel = synthetic_skeleton(64);
    let big = synthetic_skeleton(600);
    for b in &c.bindings {
        let _ = (b.animation.duration(), b.animation.class_name());
        for n in [0usize, 1, 64, 600] {
            let _ = b.bone_of_track(0, n);
            let _ = b.bone_of_track(usize::MAX, n);
        }
        if let Ok(clip) = Clip::new(b) {
            let d = clip.duration();
            for (i, t) in [0.0, d * 0.5, d + 1.0, -1.0, f32::NAN, f32::INFINITY].into_iter().enumerate() {
                let _ = clip.sample_local(&skel, t, RootMotion::RemoveHorizontal);
                if i % 3 == 0 {
                    let _ = clip.sample_local_unclamped(&big, t, RootMotion::Keep);
                }
            }
            let _ = clip.driven_bones(&skel);
            if let Animation::SplineCompressed(a) = &b.animation {
                let _ = a.sample(0.0);
            }
        }
    }
}

/// Runs the readers of the file type `ext` (the extensions of `skinshare::FileKind`) over `bytes`, the way the loaders use them.
/// Errors are the expected outcome and are dropped; a panic is the defect.
pub fn exercise(ext: &str, bytes: &[u8]) {
    match ext {
        "tex" => {
            if let Ok(t) = crate::tex::TexFile::parse(bytes) {
                let _ = (t.gpu_format(), t.layers(), t.is_volume(), t.width(), t.height(), t.depth());
                for level in 0..t.mips.len() + 1 {
                    let _ = t.decode_rgba8(level);
                    let _ = t.mip(level);
                    let _ = t.texel4(level, 0, 0, 0);
                    let _ = t.texel4(level, u32::MAX, u32::MAX, u32::MAX);
                }
                let _ = t.complete_mips().count();
                for (level, layer) in [(0, 0), (0, 1), (1, 0), (1, 63), (2, 255), (20, 0)] {
                    let _ = t.decode_array_rgba8(level, layer);
                }
            }
        }
        "mdl" => {
            if let Ok(m) = crate::mdl::MdlFile::parse(bytes) {
                let _ = (m.material_names(), m.bone_names(), m.attribute_names());
                for lod in 0..m.lod_count() {
                    let _ = m.vertical_fog_meshes(lod);
                    for mesh in m.lod_meshes(lod) {
                        let _ = m.mesh_geometry(lod, mesh);
                        let _ = m.mesh_attributes(lod, mesh);
                        let _ = m.mesh_indices_filtered(lod, mesh, Some(&|mask| mask & 1 == 0));
                        let _ = m.mesh_indices_filtered(lod, mesh, None);
                    }
                    for mesh in m.vertical_fog_meshes(lod) {
                        let _ = m.mesh_geometry(lod, mesh);
                    }
                }
                let _ = m.mesh_geometry(0, m.meshes.len());
                let _ = m.mesh_indices_filtered(0, m.meshes.len(), Some(&|_| true));
            }
        }
        "mtrl" => {
            if let Ok(m) = crate::mtrl::MtrlFile::parse(bytes) {
                let _ = (m.table_flags(), m.hide_backfaces(), m.enable_transparency(), m.key(0), m.constant(0), m.sampler_texture(0));
                for c in &m.constants {
                    let _ = m.constant_values(c);
                }
                if let Some(t) = &m.color_table {
                    for row in [0usize, 15, 16, 31, 32, usize::MAX] {
                        let _ = (t.diffuse(row), t.tile(row), t.get(row, 31), t.get(row, usize::MAX));
                    }
                }
                for s in &m.samplers {
                    let _ = m.sampler_texture(s.id);
                }
                if let Some(crate::mtrl::DyeTable::Dawntrail(v)) = &m.dye_table {
                    for x in v {
                        let _ = crate::mtrl::DyeTable::dawntrail_row(*x);
                    }
                }
            }
        }
        "sklb" => {
            if let Ok(s) = crate::sklb::SklbFile::parse(bytes) {
                exercise_container(&s.container);
                let sk = s.skeleton();
                let _ = (sk.bone_index("n_root"), crate::anim::model_space(sk, &sk.reference_pose));
            }
        }
        "pap" => {
            if let Ok(p) = crate::pap::PapFile::parse(bytes) {
                exercise_container(&p.container);
                for a in &p.animations {
                    let _ = p.animation(&a.name);
                    if a.havok_index >= 0 && (a.havok_index as usize) < p.container.bindings.len() {
                        let _ = p.binding(a);
                    }
                }
            }
            let _ = crate::pap::PapFile::parse_header(bytes);
        }
        "imc" => {
            if let Ok(f) = crate::imc::ImcFile::parse(bytes) {
                for part in 0..6 {
                    for variant in [0usize, 1, 7, 255, usize::MAX] {
                        let _ = f.variant(part, variant);
                    }
                }
            }
        }
        "eid" => {
            if let Ok(f) = crate::eid::EidFile::parse(bytes) {
                for id in [0, 1, -1, i32::MAX, i32::MIN] {
                    if let Some(r) = f.get(id) {
                        let _ = r.rotation_radians();
                    }
                }
                for r in &f.records {
                    let _ = r.rotation_radians();
                }
            }
        }
        "eqp" => {
            if let Ok(f) = crate::eqp::EqpFile::parse(bytes) {
                for id in [0u32, 1, 100, 10_000, u32::MAX] {
                    let s = f.set(id);
                    let _ = (s.body_enabled(), s.legs_enabled(), s.head_enabled(), s.hide_hair());
                    for race in 0..16u8 {
                        let _ = crate::eqp::hair_rule(s, race);
                    }
                }
                let w = crate::eqp::Worn::from_sets(&f, 1, u32::MAX, 0, 100, 7);
                for race in 0..16u8 {
                    let _ = w.covered(race);
                }
            }
        }
        "est" => {
            if let Ok(f) = crate::est::EstFile::parse(bytes) {
                for (race, set) in [(0u16, 0u16), (1, 1), (101, 1), (u16::MAX, u16::MAX)] {
                    let _ = f.skeleton(race, set);
                }
            }
        }
        "cmp" => {
            if let Ok(f) = crate::cmp::CmpFile::parse(bytes) {
                for clan in [0usize, 1, 15, 16, usize::MAX] {
                    for i in [0u8, 1, 127, 255] {
                        let _ = (f.skin(clan, i), f.hair(clan, i));
                    }
                }
                for tribe in [0u8, 1, 9, 255] {
                    for gender in [0u8, 1, 2, 255] {
                        let _ = (crate::cmp::CmpFile::clan(tribe, gender), f.stature_range(tribe, gender));
                    }
                    let _ = f.bust_range(tribe);
                }
                for i in [0u8, 1, 255] {
                    let _ = f.shared(crate::cmp::Shared::Lips, i);
                }
            }
        }
        "stm" => {
            if let Ok(f) = crate::stm::StmFile::parse(bytes) {
                let keys: Vec<u32> = f.keys().take(4).collect();
                for k in keys.into_iter().chain([0, 1, u32::MAX]) {
                    for stain in [0u8, 1, 127, 255] {
                        let _ = (f.has(k), f.pack(k, stain));
                    }
                }
            }
        }
        "pbd" => {
            if let Ok(f) = crate::pbd::PbdFile::parse(bytes) {
                for id in [0u16, 1, 101, 1301, u16::MAX] {
                    let _ = (f.deformer(id), f.lineage(id));
                    for to in [0u16, 101, 1301, u16::MAX] {
                        let _ = f.between(id, to);
                    }
                }
            }
        }
        "atch" => {
            if let Ok(f) = crate::weapon::AttachTable::parse(bytes) {
                for code in f.codes().into_iter().take(8).chain([[0u8; 3], [255; 3]]) {
                    for state in [0usize, 1, 5, usize::MAX] {
                        let _ = (f.state(code, state), f.placed(code, state, true), f.mirror_bit(code));
                    }
                }
            }
        }
        "wtd" => {
            if let Ok(f) = crate::weapon::WeaponTypes::parse(bytes) {
                for id in [0u32, 1, 100, 1000, u32::MAX] {
                    let _ = (f.stored_code(id), f.folder_code(id), f.drawn_folders(id, Some(id)));
                }
            }
        }
        "glb" => {
            let none = |u: &str| Err(crate::FormatError::NotFound(u.to_string()));
            if let Ok(g) = crate::gltf::Gltf::from_glb(bytes, &none) {
                exercise_gltf(&g);
            }
        }
        _ => {}
    }
}

/// The glTF accessors the player loader reads (positions, normals, uvs, joints, weights, indices, inverse bind matrices).
pub fn exercise_gltf(g: &crate::gltf::Gltf) {
    let _ = (g.materials().len(), g.nodes().len(), g.skins().len(), g.images().len());
    for mesh in 0..g.meshes().len().min(64) {
        if let Ok(prims) = g.primitives(mesh) {
            for p in prims.iter().take(64) {
                for (_, a) in p.attributes.iter().take(16) {
                    if let Ok(d) = g.accessor(*a) {
                        let _ = (d.vec2(), d.vec3(), d.vec4());
                        if d.count > 0 {
                            let _ = d.get(0);
                        }
                    }
                }
                let _ = g.indices(p);
            }
        }
    }
    for i in 0..g.accessors().len().min(64) {
        let _ = g.accessor(i);
    }
    let _ = g.primitives(usize::MAX);
    let _ = g.accessor(usize::MAX);
}

/// What a sweep found: a description of the variant and where the reader panicked.
#[derive(Debug, Clone)]
pub struct Finding {
    pub what: String,
    pub panic: String,
}

/// Result of a sweep.
#[derive(Debug, Default)]
pub struct Report {
    pub variants: usize,
    pub findings: Vec<Finding>,
    /// the slowest variant and how long it took
    pub slowest: (String, Duration),
}

fn run_one(ext: &str, bytes: &[u8], what: &str, rep: &mut Report, trace: bool) {
    if trace {
        eprintln!("ROBUST {ext} {what}");
    }
    rep.variants += 1;
    let t0 = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(|| exercise(ext, bytes)));
    let dt = t0.elapsed();
    if dt > rep.slowest.1 {
        rep.slowest = (what.to_string(), dt);
    }
    if r.is_err() {
        let panic = LAST_PANIC.with(|l| l.borrow().clone());
        if !rep.findings.iter().any(|f| f.panic == panic) {
            rep.findings.push(Finding { what: what.to_string(), panic });
        }
    }
}

/// Values a size / count / offset field is set to: the extremes and the neighbours of the usual bounds.
fn interesting(len: usize) -> Vec<u32> {
    let l = len as u32;
    vec![0, 1, 2, 3, 0xFF, 0x100, 0x7FFF, 0x8000, 0xFFFF, 0x1_0000, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFE, 0xFFFF_FFFF, l, l.wrapping_add(1), l.wrapping_sub(1), l / 2, l.wrapping_mul(2)]
}

/// Feeds `base` and variants of it to [`exercise`]: cuts (at every byte of the first 192, then at 96 steps across the file and at the
/// last bytes), every aligned 4-byte and 2-byte field of the first `header_zone` bytes set to the values of [`interesting`], and
/// `random` seeded variants (a few bytes or words changed, biased to the head). `ROBUST_TRACE=1` prints each variant before it runs (the
/// last line names the one that aborted the process, which no panic hook can catch: an allocation that fails).
pub fn sweep(ext: &str, base: &[u8], seed: u64, header_zone: usize, random: usize) -> Report {
    install_hook();
    let trace = std::env::var_os("ROBUST_TRACE").is_some();
    let mut rep = Report::default();
    run_one(ext, base, "the file itself", &mut rep, trace);
    let len = base.len();
    // cuts
    let mut cuts: Vec<usize> = (0..len.min(192)).collect();
    cuts.extend((0..96).map(|k| len * k / 96));
    cuts.extend(len.saturating_sub(8)..len);
    cuts.sort_unstable();
    cuts.dedup();
    for c in cuts {
        run_one(ext, &base[..c], &format!("cut at {c}"), &mut rep, trace);
    }
    // fields
    let mut buf = base.to_vec();
    let zone = header_zone.min(len);
    for o in (0..zone.saturating_sub(3)).step_by(4) {
        for v in interesting(len) {
            buf[o..o + 4].copy_from_slice(&v.to_le_bytes());
            run_one(ext, &buf, &format!("u32 at {o} = {v:#x}"), &mut rep, trace);
        }
        buf[o..o + 4].copy_from_slice(&base[o..o + 4]);
    }
    for o in (0..zone.saturating_sub(1)).step_by(2) {
        for v in [0u16, 1, 0x7FFF, 0x8000, 0xFFFF] {
            buf[o..o + 2].copy_from_slice(&v.to_le_bytes());
            run_one(ext, &buf, &format!("u16 at {o} = {v:#x}"), &mut rep, trace);
        }
        buf[o..o + 2].copy_from_slice(&base[o..o + 2]);
    }
    // random
    let mut rng = Rng(seed);
    for i in 0..random {
        let mut b = base.to_vec();
        if b.is_empty() {
            break;
        }
        let n = 1 + rng.below(6);
        let mut desc = format!("random #{i}:");
        for _ in 0..n {
            let at = if rng.below(10) < 6 { rng.below(b.len().min(2048)) } else { rng.below(b.len()) };
            if rng.below(2) == 0 {
                let v = rng.next_u64() as u8;
                b[at] = v;
                desc += &format!(" [{at}]={v:#x}");
            } else {
                let vals = interesting(len);
                let v = vals[rng.below(vals.len())];
                let end = (at + 4).min(b.len());
                b[at..end].copy_from_slice(&v.to_le_bytes()[..end - at]);
                desc += &format!(" u32[{at}]={v:#x}");
            }
        }
        run_one(ext, &b, &desc, &mut rep, trace);
    }
    rep
}
