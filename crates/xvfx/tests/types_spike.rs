//! Particle types on the four spike effects (game files; skipped when packs/tea/game is absent).
//!
//! 1. Ctor draw counts: every particle definition is constructed on a fresh stream and the number of draws is compared
//!    with a count derived independently from the GDScript ctors (engine.gd: `ptcl_base_legacy` :3356, `model_ctor_legacy`
//!    :3506, `lightmodel_ctor_legacy` :3962, `quad_ctor_legacy` :3981, `laser_ctor` :3992, `windmill_ctor` :4002,
//!    `decalring_ctor` :4059, `disc_ctor` :4077, `powder_new` :4748, `powder_items` :2832) and the strict `setup` hide rules
//!    (mesh_particle.gd:310-578).
//! 2. Geometry shapes with a camera: vertex / index counts per type, finite values.

use std::path::Path;
use std::sync::Arc;
use xivsim_xivformats::avfx::chunk::ChunkList;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::{raw_int, EffectDef, ParticleDef};
use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::instance::{KindRegistry, SpawnParams};
use xivsim_xvfx::kinds::{self, Camera};
use xivsim_xvfx::math::Vec3;
use xivsim_xvfx::rng::Rng;
use xivsim_xvfx::Runtime;

const SPIKE: [&str; 4] = [
    "vfx/monster/gimmick2/eff/d2ac2_b4_g12c0c.avfx",
    "vfx/monster/m0354/eff/m0354sp01c0c.avfx",
    "vfx/monster/m0361/eff/m0361sp_16c0t.avfx",
    "vfx/monster/gimmick3/eff/d2az_b0_g03t0c.avfx",
];

fn load(path: &str) -> Option<Arc<EffectDef>> {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game");
    if !game.join(path).exists() {
        eprintln!("skip: {path} absent");
        return None;
    }
    Some(EffectDef::new(AvfxFile::load(&DirSource::new(game), path).expect("parse")))
}

/// Number of xorshift steps between two states (bounded).
fn steps(from: Rng, to: Rng) -> usize {
    let mut r = from;
    for n in 0..200_000 {
        if r == to {
            return n;
        }
        r.next();
    }
    panic!("stream did not reach the end state");
}

/// Draws of one `ptcl_curve_eval` at (0, 0): one per PRESENT random record of mode 3..5 (curve_rv, engine.gd:2964).
fn eval_draws(p: &ParticleDef) -> usize {
    let mut n = 0;
    for g in [&p.scale, &p.rot, &p.pos] {
        if g.r.iter().any(|r| r.present()) {
            n += g.r.iter().filter(|r| r.present() && (3..=5).contains(&r.mode)).count();
        }
    }
    let c = &p.color;
    if c.present {
        n += c.ran.iter().filter(|r| r.present() && (3..=5).contains(&r.mode)).count();
        if c.rbri.present() && (3..=5).contains(&c.rbri.mode) {
            n += 1;
        }
    }
    n
}

/// `ptcl_base`: 17 rolls (ARsR only when ARs / ARsR is present), each a draw unless its mode is above 2, then one eval.
fn base_draws(p: &ParticleDef) -> usize {
    p.base_modes.iter().filter(|m| (0..=2).contains(*m)).count() + eval_draws(p)
}

/// Draws of `powder_items` for a Smpl block (engine.gd:2777-2937), counted from the data.
fn items_draws(eff: &EffectDef, p: &ParticleDef) -> usize {
    let sm = p.src.raw.child("Smpl");
    let i = |t: &str, d: i64| sm.and_then(|s| raw_int(s, t)).unwrap_or(d);
    let n = i("CCnt", 0).max(0) as usize;
    let g = ((i("BlkN", 1) & 0xff) as u8 as i8 as i64).max(1) as usize;
    let (dirmode, posmode) = (i("SIDT", 0), i("SIPT", 0));
    let heads = (0..n).filter(|k| k % g == 0).count();
    let mut d = 0;
    // fill_models (posmode != 2): the emitter-vertex model when posmode 1 / dirmode 5, 3 draws per head when posmode 1
    let pm = i("IJMN", 0);
    if posmode != 2 && (posmode == 1 || dirmode == 5) && pm >= 0 && (pm as usize) < eff.file.models.len() && !eff.file.models[pm as usize].emit_order.is_empty() {
        let need = [(i("IJMN", -1) & 0xff) as u8 as i8 as i64, (i("VBMN", -1) & 0xff) as u8 as i8 as i64];
        if need.contains(&pm) && posmode == 1 {
            d += 3 * heads;
        }
    }
    for k in 0..n {
        if dirmode == 1 {
            d += 2;
        }
        if posmode == 0 && k % g == 0 {
            d += 3;
        }
        if dirmode == 0 {
            d += 2;
        }
        if i("UvNR", 0) != 0 {
            d += 1;
        }
        // sprite size rolls: two lerps, one when bSRL ("indep") is set
        d += if i("bSRL", 0) != 0 { 1 } else { 2 };
        if k % g == 0 {
            d += 7;
            if (i("CrIR", 0) & 0xff) as u8 as i8 != 0 {
                d += 1;
            }
            if i("bRUV", 0) != 0 {
                d += 1;
            }
        }
    }
    d
}

fn expected(eff: &EffectDef, p: &ParticleDef) -> usize {
    let raw = &p.src.raw;
    let data = raw.child("Data");
    let di = |t: &str| data.and_then(|d| raw_int(d, t)).unwrap_or(0);
    let uv = raw_int(raw, "UvSN").unwrap_or(0).max(0) as usize * 5;
    let b = base_draws(p);
    let e = eval_draws(p);
    // `rand_roll` draws only for record modes 0..2 (unit math/1403970e0)
    let roll = |tag: &str| usize::from(kinds::rec_mode(data, tag) <= 2);
    let col = |tag: &str| data.map(|d| xivsim_xvfx::def::raw_color_modes(d, tag)).unwrap_or([0; 5]).iter().filter(|m| **m <= 2).count();
    match p.kind {
        5 => {
            if di("bLgt") != 0 {
                0
            } else {
                b + uv + roll("FrCR") + col("ColB") + col("ColE") + 3 + usize::from(di("MNRv") > 0) + e
            }
        }
        13 | 8 | 10 => b + uv + e,
        11 => b + roll("WIDR") + uv + e,
        12 => {
            let nine: usize = ["AngR", "HBIR", "HEIR", "HBOR", "HEOR", "WBR", "WER", "RBR", "RER"].iter().map(|t| roll(t)).sum();
            b + nine + uv + col("CEI") + col("CEO") + e
        }
        4 => {
            if p.src.billboard > 2 {
                0
            } else {
                b + roll("WdtR") + roll("LenR") + e
            }
        }
        2 => b + e,
        1 => {
            if kinds::powder::powder_blockers(eff, p).is_empty() {
                let n = raw.child("Smpl").and_then(|s| raw_int(s, "CCnt")).unwrap_or(0).max(0) as usize;
                b + items_draws(eff, p) + e + n
            } else {
                0
            }
        }
        3 => items_draws(eff, p),
        _ => 0,
    }
}

#[test]
fn ctor_draw_counts() {
    let rt = Runtime::new();
    let mut checked = 0;
    for path in SPIKE {
        let Some(def) = load(path) else { continue };
        for p in &def.particles {
            let mut rng = Rng::new();
            let st = rt.kinds.kind(p.kind).construct(&def, p, &mut rng);
            let got = steps(Rng::new(), rng);
            let want = expected(&def, p);
            eprintln!("{path} p{} type {} -> {got} draws (expected {want}), hidden {}", p.index, p.kind, st.hidden_at_setup());
            if got != want {
                let sm = p.src.raw.child("Smpl");
                for t in ["CCnt", "BlkN", "SIDT", "SIPT", "UvNR", "CrIR", "bRUV", "CrIC", "CrI", "bSRL", "IJMN", "VBMN"] {
                    eprintln!("  Smpl {t} = {:?}", sm.and_then(|s| raw_int(s, t)));
                }
            }
            assert_eq!(got, want, "{path} p{} type {}", p.index, p.kind);
            checked += 1;
        }
    }
    eprintln!("{checked} particle ctors checked");
}

/// The setup hide rules on the spike set: the two untextured Quads of d2ac2 (p31, p36: TC1 off) are hidden AFTER their
/// ctor draws (the strict untextured rule, mesh_particle.gd:575-578); nothing else is hidden.
#[test]
fn setup_hides() {
    let rt = Runtime::new();
    for path in SPIKE {
        let Some(def) = load(path) else { continue };
        for p in &def.particles {
            let mut rng = Rng::new();
            let st = rt.kinds.kind(p.kind).construct(&def, p, &mut rng);
            let want = path.contains("d2ac2") && (p.index == 31 || p.index == 36);
            assert_eq!(st.hidden_at_setup(), want, "{path} p{}", p.index);
        }
    }
}

/// Runs each spike effect with a camera and checks the geometry each type returns.
#[test]
fn geometry_shapes() {
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    let mut seen = std::collections::BTreeMap::<i32, usize>::new();
    for path in SPIKE {
        let Some(def) = load(path) else { continue };
        let mut rt = Runtime::new();
        rt.spawn(def.clone(), SpawnParams::default());
        for _ in 0..400 {
            rt.step(1.0 / 30.0);
            let dl = rt.draw_list_cam(&cam);
            for it in &dl.items {
                for f in it.world.to_engine() {
                    assert!(f.is_finite(), "{path} p{} world {:?}", it.particle, it.world);
                }
                match &it.geometry {
                    Geometry::Default => {}
                    Geometry::Model { index, .. } => {
                        assert!(matches!(it.kind, 5 | 13));
                        assert!(*index < def.file.models.len());
                    }
                    Geometry::Mesh { pos, uv, col, idx } => {
                        assert_eq!(pos.len(), uv.len());
                        assert_eq!(pos.len(), col.len());
                        assert!(idx.iter().all(|i| (*i as usize) < pos.len()));
                        assert_eq!(idx.len() % 3, 0);
                        assert!(pos.iter().flatten().all(|f| f.is_finite()), "{path} p{} type {}", it.particle, it.kind);
                        match it.kind {
                            4 => assert_eq!((pos.len(), idx.len()), (8, 18)),
                            2 => assert_eq!((pos.len(), idx.len()), (16, 24)),
                            8 => assert_eq!((pos.len(), idx.len()), (4, 6)),
                            1 => assert_eq!((pos.len() % 4, idx.len(), pos.len() / 4 * 6), (0, idx.len(), idx.len())),
                            12 => {
                                let p = &def.particles[it.particle].src;
                                let n = |t: &str| p.data_int.get(t).copied().unwrap_or(0).max(0) as usize;
                                assert_eq!(pos.len(), n("PrtC") * n("PCnV") * n("PCnU"));
                            }
                            k => panic!("unexpected mesh for type {k}"),
                        }
                    }
                    Geometry::Lines { pos, col } => {
                        assert_eq!(it.kind, 3);
                        assert_eq!(pos.len() % 2, 0);
                        assert_eq!(pos.len(), col.len());
                    }
                    Geometry::DecalBox { ring } => {
                        assert!(matches!(it.kind, 10 | 11));
                        if let Some(r) = ring {
                            assert!(r.box_scale.is_finite() && r.wid_eff.is_finite() && (0..=2).contains(&r.mode));
                        }
                    }
                }
                if !matches!(it.geometry, Geometry::Default) {
                    *seen.entry(it.kind).or_default() += 1;
                }
            }
        }
    }
    eprintln!("drawn items with geometry per type: {seen:?}");
    if !seen.is_empty() {
        // the ten spike types all produced geometry
        for t in [1, 2, 3, 4, 5, 8, 10, 11, 12, 13] {
            assert!(seen.contains_key(&t), "type {t} never drew");
        }
    }
}

/// TD distortion reaches the draw list: m0354 p0 / p1 (Disc, raw `TD` = {bEna 1, bT1 1, bT2 1, DPow one key 0.1}),
/// d2az p0 (Model with an enabled TD), and nothing on a particle without TD (m0354 p2, Laser).
#[test]
fn td_distortion_in_draw_items() {
    let Some(m0354) = load(SPIKE[1]) else { return };
    let p0 = &m0354.particles[0];
    assert!(p0.dpow.is_some(), "m0354 p0 has an enabled TD with DPow");
    assert_eq!(p0.td_uv_sets, 0b0011, "bT1 + bT2 = UV sets 0 and 1");
    assert!(m0354.particles[2].dpow.is_none());
    let mut rt = Runtime::new();
    rt.spawn(m0354, SpawnParams::default());
    rt.step(1.0 / 30.0);
    let list = rt.draw_list();
    let discs: Vec<_> = list.items.iter().filter(|i| i.particle <= 1).collect();
    assert!(!discs.is_empty(), "the Disc fan draws on the first frame");
    for d in discs {
        assert!((d.distortion - 0.1).abs() < 1e-6, "DPow = 0.1 (one key), got {}", d.distortion);
        assert_eq!(d.distortion_uv_sets, 0b0011);
    }
    assert!(list.items.iter().filter(|i| i.particle == 2).all(|i| i.distortion == 0.0));
    if let Some(d2az) = load(SPIKE[3]) {
        assert!(d2az.particles[0].dpow.is_some(), "d2az p0 (Model) has an enabled TD");
    }
}
