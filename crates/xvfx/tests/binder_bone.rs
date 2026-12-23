//! A Caster ByName Point binder on a turned bone (the weapon effects' bind points, docs/tech/chara-import.md section 32): the
//! emitter's node takes the bone's POSITION, and its ORIENTATION only with bFTO (instance.gd `_apply_bind_point_n`). Synthetic AVFX
//! built here (no game data).

use xivsim_xivformats::avfx::chunk::Tag;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::instance::{ActorFrame, Node, SpawnParams};
use xivsim_xvfx::math::{Basis, Vec3, Xform};
use xivsim_xvfx::Runtime;

fn chunk(name: &str, content: &[u8]) -> Vec<u8> {
    let mut v = Tag::from_name(name).0.to_vec();
    v.extend_from_slice(&(content.len() as u32).to_le_bytes());
    v.extend_from_slice(content);
    while v.len() % 4 != 0 {
        v.push(0);
    }
    v
}
fn i32c(name: &str, v: i32) -> Vec<u8> {
    chunk(name, &v.to_le_bytes())
}
fn f32c(name: &str, v: f32) -> Vec<u8> {
    chunk(name, &v.to_le_bytes())
}
fn node(name: &str, kids: &[Vec<u8>]) -> Vec<u8> {
    chunk(name, &kids.concat())
}

/// One emitter on binder 0 (Point, Caster, ByName id 7, `fto` = bFTO).
fn synthetic(fto: bool) -> Vec<u8> {
    let sched = node("Schd", &[node("Item", &[i32c("bEna", 1), i32c("StTm", 0), i32c("TlNo", 0)])]);
    let tl = node("TmLn", &[node("Item", &[i32c("bEna", 1), i32c("StTm", 0), i32c("EdTm", 60), i32c("EmNo", 0), i32c("BdNo", 0)])]);
    let emit = node("Emit", &[i32c("EVT", 0), node("Life", &[f32c("Val", 60.0)])]);
    let bind = node("Bind", &[i32c("BnVr", 0), node("PrpS", &[i32c("BPT", 0), i32c("BPTP", 3), i32c("BPID", 7)]), i32c("bFTO", i32::from(fto))]);
    node("AVFX", &[i32c("Ver", 0x2014_0408), sched, tl, emit, bind])
}

/// The bone: turned a quarter turn about X (its +Y now points along +Z), at (1, 2, 3).
fn bone() -> Xform {
    Xform::new(Basis::from_axis_angle(Vec3::RIGHT, std::f64::consts::FRAC_PI_2), Vec3::new(1.0, 2.0, 3.0))
}

fn emitter_node(fto: bool) -> Xform {
    let def = EffectDef::new(AvfxFile::parse(&synthetic(fto)).expect("synthetic avfx"));
    assert_eq!(def.binders.len(), 1);
    assert_eq!((def.binders[0].target_point, def.binders[0].bind_id, def.binders[0].b_fto), (3, 7, fto));
    let caster = ActorFrame { root: Xform::IDENTITY, points: vec![(7, bone())] };
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(def, SpawnParams { caster: Some(caster), ..SpawnParams::default() });
    for _ in 0..3 {
        rt.step(1.0 / 30.0);
    }
    let e = rt.effect(id).expect("alive");
    e.slots.iter().flatten().find_map(|s| if let Node::Emitter(em) = &s.node { Some(em.node) } else { None }).expect("an emitter")
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

#[test]
fn a_bound_emitter_takes_the_bones_position_and_orientation_with_bfto() {
    let n = emitter_node(true);
    assert!(close(n.origin, Vec3::new(1.0, 2.0, 3.0)), "position of the bone");
    // the bone's own axes: X unchanged, Y -> +Z, Z -> -Y
    assert!(close(n.basis.column(0), Vec3::new(1.0, 0.0, 0.0)));
    assert!(close(n.basis.column(1), Vec3::new(0.0, 0.0, 1.0)), "an element's +Y runs along the bone's +Y");
    assert!(close(n.basis.column(2), Vec3::new(0.0, -1.0, 0.0)));
    // a point of the element 1 m up its own Y lands 1 m from the bone along the bone's Y
    assert!(close(n.xform(Vec3::new(0.0, 1.0, 0.0)), Vec3::new(1.0, 2.0, 4.0)));
}

#[test]
fn without_bfto_only_the_position_follows() {
    let n = emitter_node(false);
    assert!(close(n.origin, Vec3::new(1.0, 2.0, 3.0)));
    assert!(close(n.basis.column(1), Vec3::new(0.0, 1.0, 0.0)), "orientation not inherited");
}
