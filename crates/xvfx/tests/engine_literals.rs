//! Hand-computed vectors derived from the Waju-Sims engine test:
//! Waju-Sims `waju-sim/scenes/tea/visuals/xiv_vfx/tests/xvfx_engine_test.gd` lines 68-74 (binder effect scale),
//! 254-324 (stage H9: D2 shapes, D3 life, emitter ctor rolls) and 419-425 (curve_rv). The emitter ctor follows
//! 1403cb860 including the five previously omitted motion rolls. Godot's `is_equal_approx` tolerance (1e-5 relative / absolute, float32) is used where the GDScript uses it.

use xivsim_xvfx::curve::{curve_rv, KeyCurve};
use xivsim_xvfx::def::ShapeDef;
use xivsim_xvfx::emitter::{child_life, spawn_shape, EmitState, EmitterInst, ShapeSample};
use xivsim_xvfx::instance::binder_effect_scale;
use xivsim_xvfx::math::{Basis, Vec3, Xform};
use xivsim_xvfx::rng::{spawn_idx, Rng, SEED};

fn approx(a: f32, b: f32) -> bool {
    // Godot Math::is_equal_approx(float): tolerance = max(1e-5 * |a|, 1e-5)
    (a - b).abs() < (1e-5 * a.abs()).max(1e-5)
}
fn v_approx(a: Vec3, b: Vec3) -> bool {
    approx(a.x, b.x) && approx(a.y, b.y) && approx(a.z, b.z)
}
/// `_kc(v)`: a constant curve (one key).
fn kc(v: f32) -> KeyCurve {
    KeyCurve { t: vec![0], m: vec![0], a: vec![0], b: vec![0], v: vec![f64::from(v)], ..KeyCurve::default() }
}
fn st() -> EmitState {
    EmitState { age: 0.0, life: 60.0, dt: 1.0, f24c: 0.0, f250: 0.0, roll_crc: 0, roll_cri: 0, counters: vec![0], cursor: 0 }
}
fn m() -> Xform {
    Xform::new(Basis::IDENTITY, Vec3::new(1.0, 2.0, 3.0))
}

#[test]
fn binder_effect_scale_hand_cases() {
    let a3 = Vec3::new(3.0, 3.0, 3.0);
    assert!(v_approx(binder_effect_scale(a3, true, false, false, 0.5, false, 1.0), Vec3::new(2.0, 2.0, 2.0)), "binder bTSc lerp");
    assert!(v_approx(binder_effect_scale(a3, false, false, false, 0.5, false, 1.0), Vec3::ONE), "binder no flags");
    assert!(v_approx(binder_effect_scale(a3, false, true, false, 1.0, false, 1.5), Vec3::new(1.5, 1.5, 1.5)), "binder bVSc factor");
    assert!(v_approx(binder_effect_scale(a3, true, false, false, 0.0, false, 1.0), Vec3::ONE), "binder bVSb 0 = 1");
    assert!(v_approx(binder_effect_scale(a3, true, true, false, 0.5, true, 2.0), Vec3::new(4.5, 4.5, 4.5)), "flag 0x40");
}

#[test]
fn stage_h9_idx_and_life() {
    assert!(spawn_idx(0xffff, 100) == 99 && spawn_idx(0x8000, 10) == 5 && spawn_idx(0xffff, 40000) == -25536, "D2 IDX");
    let item = xivsim_xvfx::def::ItemDef {
        is_emitter: false,
        active: true,
        target: 0,
        kind: 0,
        cnt: 1,
        pr: 100,
        gend: 0,
        pic: 1,
        bia: [0.0; 3],
        inf_pos: true,
        inf_rot: false,
        inf_scale: false,
        bgd: 0,
        link: -1,
        ipbv: 0,
        ipbl: 0,
        bovr: 0,
        ovrv: 0,
        ovrr: 0,
    };
    let mut rng = Rng::new();
    let l0 = child_life(&xivsim_xvfx::def::LifeRec { val: 60.0, val_r: 0.0, kind: 0 }, &item, 0.0, &mut rng);
    assert!(l0 == (60.0, 1.0) && rng.s == SEED, "D3 life: range 0 = base, ratio 1, no stream draw");
    let mut a = Rng::new();
    let u = f64::from(a.next() & 0xffff);
    let mut rng = Rng::new();
    let l1 = child_life(&xivsim_xvfx::def::LifeRec { val: 30.0, val_r: 10.0, kind: 0 }, &item, 0.0, &mut rng);
    let lw = ((10.0 - (-10.0)) * u) / 65535.0 + (-10.0) + 30.0;
    assert!((l1.0 - lw).abs() < 1e-9 && (l1.1 - 30.0 / lw).abs() < 1e-9, "D3 life mode 0");
}

#[test]
fn stage_h9_shapes() {
    let mut rng = Rng::new();
    let sphere = |gemt: i64, ijs: f32| ShapeDef { cls: 3, order: 0, gemt, divx: 4, divy: 2, rads: kc(2.0), ijs: kc(ijs), ..ShapeDef::default() };
    // SphereModel GeMT 3 (ordered, On): n 0 = pole, then n 4
    let s = sphere(3, 1.0);
    let mut e = st();
    let r1 = spawn_shape(&s, &mut e, &m(), 1, &[], &mut rng);
    assert!(v_approx(r1.pos, Vec3::new(1.0, 4.0, 3.0)) && v_approx(r1.dir, Vec3::UP) && v_approx(r1.vel, Vec3::UP) && r1.vtx == 0 && e.cursor == 4, "sphere n0 {r1:?}");
    let r2 = spawn_shape(&s, &mut e, &m(), 1, &[], &mut rng);
    assert!(v_approx(r2.pos, Vec3::new(1.0, 2.0, 5.0)) && v_approx(r2.dir, Vec3::BACK) && r2.vtx == 4 && e.cursor == 5, "sphere n4 {r2:?}");
    // To mode (GeMT 1)
    let r3 = spawn_shape(&sphere(1, 0.5), &mut st(), &m(), 1, &[], &mut rng);
    assert!(r3.pos == Vec3::new(1.0, 2.0, 3.0) && r3.vtx == -1 && v_approx(r3.vel, Vec3::new(0.0, 0.5, 0.0)), "sphere To {r3:?}");
    // FIN (PICd 2)
    let r4 = spawn_shape(&s, &mut st(), &m(), 2, &[], &mut rng);
    assert!(v_approx(r4.pos, Vec3::new(0.0, 2.0, 0.0)) && v_approx(r4.dir, Vec3::UP), "FIN {r4:?}");
    // DivX < 1
    let s5 = ShapeDef { cls: 3, order: 0, gemt: 3, divx: 0, ..ShapeDef::default() };
    let r5 = spawn_shape(&s5, &mut st(), &m(), 1, &[], &mut rng);
    assert!(r5.pos == Vec3::new(1.0, 2.0, 3.0) && r5.vel == Vec3::ZERO, "sphere DivX 0 {r5:?}");
    // CylinderModel GeMT 3, DivX 4, DivY 0, Rad 2
    let sc = ShapeDef { cls: 4, order: 0, gemt: 3, divx: 4, divy: 0, rad: kc(2.0), len: kc(5.0), ijs: kc(0.0), ..ShapeDef::default() };
    let mut ec = st();
    let c1 = spawn_shape(&sc, &mut ec, &m(), 1, &[], &mut rng);
    let c2 = spawn_shape(&sc, &mut ec, &m(), 1, &[], &mut rng);
    assert!(
        v_approx(c1.pos, Vec3::new(1.0, 2.0, 5.0)) && v_approx(c1.dir, Vec3::BACK) && c1.vtx == 0 && v_approx(c2.pos, Vec3::new(3.0, 2.0, 3.0)) && v_approx(c2.dir, Vec3::RIGHT) && ec.cursor == 2,
        "cylinder {c1:?} {c2:?}"
    );
    // ConeModel GeMT 3, DivX 4, DivY 2, IjA pi, Rad 3
    let sm = ShapeDef { cls: 2, order: 0, gemt: 3, divx: 4, divy: 2, ija: kc(std::f32::consts::PI), rad: kc(3.0), ijs: kc(0.0), ..ShapeDef::default() };
    let mut em = st();
    let m1 = spawn_shape(&sm, &mut em, &m(), 1, &[], &mut rng);
    assert!(v_approx(m1.pos, Vec3::new(1.0, 2.0, 6.0)) && m1.vtx == 3 && em.cursor == 4, "cone model {m1:?}");
    // Model GeMT 3, two emitter vertices
    let model = xivsim_xivformats::avfx::Model {
        emit_vertices: vec![
            xivsim_xivformats::avfx::EmitVertex { position: [1.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], color: [0; 4] },
            xivsim_xivformats::avfx::EmitVertex { position: [0.0, 1.0, 0.0], normal: [1.0, 0.0, 0.0], color: [0; 4] },
        ],
        ..Default::default()
    };
    let sd = ShapeDef { cls: 5, order: 0, gemt: 3, mdno: 0, ijs: kc(2.0), ..ShapeDef::default() };
    let mut ed = st();
    let d1 = spawn_shape(&sd, &mut ed, &m(), 1, std::slice::from_ref(&model), &mut rng);
    let d2 = spawn_shape(&sd, &mut ed, &m(), 1, std::slice::from_ref(&model), &mut rng);
    assert!(
        v_approx(d1.pos, Vec3::new(2.0, 2.0, 3.0)) && v_approx(d1.dir, Vec3::BACK) && v_approx(d1.vel, Vec3::new(0.0, 0.0, 2.0)) && v_approx(d2.pos, Vec3::new(1.0, 3.0, 3.0)) && v_approx(d2.dir, Vec3::RIGHT) && ed.cursor == 0,
        "model {d1:?} {d2:?}"
    );
    assert_eq!(rng.s, SEED, "the ordered generators draw nothing");
    let _ = ShapeSample::default();
}

#[test]
fn stage_h9_stream_consumption() {
    // Cone: exactly 3 draws
    let mut rng = Rng::new();
    let cone = ShapeDef { cls: 1, order: 0, ija: kc(0.5), ins: kc(1.0), ous: kc(2.0), ijs: kc(1.0), ..ShapeDef::default() };
    spawn_shape(&cone, &mut st(), &m(), 1, &[], &mut rng);
    let mut want = Rng::new();
    for _ in 0..3 {
        want.next();
    }
    assert_eq!(rng, want, "cone: 3 draws");
    // sphere GeMT 6: one draw
    let mut rng = Rng::new();
    let sp = ShapeDef { cls: 3, order: 2, gemt: 6, divx: 8, divy: 20, rads: kc(0.8), ..ShapeDef::default() };
    spawn_shape(&sp, &mut st(), &m(), 1, &[], &mut rng);
    let mut want = Rng::new();
    want.next();
    assert_eq!(rng, want, "sphere GeMT 6: 1 draw");
    // the first output of the seed is 3701687786 (u16 17898) -> IDX(17898, 153) + 8 = 49
    assert_eq!(Rng::new().next(), 3_701_687_786);
    assert_eq!(spawn_idx(17898, 153) + 8, 49);
    // 1403cb860: CrC and CrI occupy slots 17 and 18 of 24. SphereModel adds 5.
    let mut rng = Rng::new();
    let def = sphere_emitter_def();
    let mut e = EmitterInst::new(&def, None, Default::default());
    e.ctor_rolls(&def, &mut rng);
    let mut want = Rng::new();
    for _ in 0..16 {
        want.next();
    }
    assert_eq!(e.st.roll_crc, want.roll_of(0));
    assert_eq!(e.st.roll_cri, want.roll_of(0));
    for _ in 18..29 {
        want.next();
    }
    assert_eq!(rng, want, "emitter ctor: 24 base draws + 5 sphere draws");
}

fn sphere_emitter_def() -> xivsim_xvfx::def::EmitterDef {
    xivsim_xvfx::def::EmitterDef {
        index: 0,
        kind: 3,
        billboard: 0,
        coord_order: 0,
        rot_order: 0,
        loop_start: 0.0,
        loop_end: 0.0,
        life: -1.0,
        life_rec: Default::default(),
        child_limit: 0,
        scale: Default::default(),
        rot: Default::default(),
        pos: Default::default(),
        color: Default::default(),
        color_modes: [0; 5],
        motion_modes: [0; 8],
        crc: Default::default(),
        cri: Default::default(),
        items: Vec::new(),
        n_pr: 0,
        shape: ShapeDef { cls: 3, ..ShapeDef::default() },
    }
}

#[test]
fn curve_rv_literals() {
    // xvfx_engine_test.gd:419-425
    let mut rng = Rng::new();
    assert!((curve_rv(2.0, 50, 0, &mut rng) - 1.0).abs() < 1e-12 && rng.next() == 3_701_687_786, "mode 0: no draw");
    let mut rng = Rng::new();
    assert!((curve_rv(2.0, 0, 3, &mut rng) - (4.0 * 17898.0 / 65535.0 - 2.0)).abs() < 1e-12, "mode 3");
    let mut rng = Rng::new();
    assert!((curve_rv(2.0, 0, 4, &mut rng) - 2.0 * 17898.0 / 65535.0).abs() < 1e-12, "mode 4");
}
