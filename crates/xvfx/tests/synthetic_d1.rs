//! The D1 spawn driver end to end on a synthetic AVFX built here (no game data), with the numbers of the Godot sim's own
//! hand test (`xvfx_engine_test.gd:747-762`: CrC 2, CrI 5, one ItPr item with CrPr 100 and BIA (1, 0, 0)) carried through
//! the whole runtime: scheduler -> timeline item -> emitter setup (ctor rolls, EMIT(1), EMIT(0)) -> per-frame
//! `emit_step` -> particle creation -> particle end of life -> emitter end -> effect end.
//!
//! Expected by hand from the GDScript:
//! - the effect is processed from the frame after its creation; t = 1 at its first step, so the item (StTm 0, EdTm 20)
//!   starts there and its emitter gets stop_at = 20 (instance.gd:613-614);
//! - setup: `_eng_update`, `emitter_ctor_rolls` (Point: 5 colour + 9 transform + CrC + CrI + 3 = 19 draws), EMIT(1)
//!   (no item), EMIT(0) (2 attempts: 2 CrPr draws, 2 particles), f24c = CrI 5 + f250 0;
//! - each particle: D3 life preamble (ValR 0: no draw), base ctor 16 draws (17 rolls, ARsR not drawn: no ARs);
//! - the emitter steps from the next frame: age 1..4 f24c 4..1, age 5 f24c 0 -> EMIT(0) again, ... ages 5, 10, 15;
//!   age 20 = stop_at -> stopped (EMIT(2): no item);
//! - so 4 passes x 2 = 8 particles and 19 + 8 x (1 + 16) = 155 draws; BIA x counter gives rot.x 0..7.

use xivsim_xivformats::avfx::chunk::Tag;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::instance::{Node, SpawnParams};
use xivsim_xvfx::rng::Rng;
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
/// A constant curve node (one key).
fn curve(name: &str, v: f32) -> Vec<u8> {
    let mut k = Vec::new();
    k.extend_from_slice(&0i16.to_le_bytes());
    k.extend_from_slice(&1i16.to_le_bytes());
    for f in [0.0f32, 0.0, v] {
        k.extend_from_slice(&f.to_le_bytes());
    }
    node(name, &[chunk("Keys", &k)])
}

fn synthetic() -> Vec<u8> {
    let sched = node("Schd", &[node("Item", &[i32c("bEna", 1), i32c("StTm", 0), i32c("TlNo", 0)])]);
    let tl = node("TmLn", &[node("Item", &[i32c("bEna", 1), i32c("StTm", 0), i32c("EdTm", 20), i32c("EmNo", 0), i32c("BdNo", -1)])]);
    // one ItPr item = 23 leaves of 12 bytes (276 bytes, AvfxModel.cs:236 valid sizes)
    let mut item = vec![
        i32c("bEnb", 1),
        i32c("TgtB", 0),
        i32c("LoDr", 0),
        i32c("CrTm", 0),
        i32c("PICd", 1),
        i32c("GenD", 0),
        i32c("CrCn", 1),
        i32c("CrPr", 100),
        i32c("ICbS", 0),
        i32c("ICbR", 0),
        i32c("ICbP", 1),
        f32c("BIAX", 1.0),
        f32c("BIAY", 0.0),
        f32c("BIAZ", 0.0),
    ];
    let mut k = 0;
    while item.len() < 23 {
        k += 1;
        item.push(i32c(&format!("Dm{k:02}"), 0));
    }
    let emit = node("Emit", &[i32c("EVT", 0), node("Life", &[f32c("Val", 30.0)]), curve("CrC", 2.0), curve("CrI", 5.0), node("ItPr", &item)]);
    let ptcl = node("Ptcl", &[i32c("PrVT", 8), node("Life", &[f32c("Val", 3.0)])]);
    node("AVFX", &[i32c("Ver", 0x2014_0408), sched, tl, emit, ptcl])
}

#[test]
fn d1_driver_end_to_end() {
    let f = AvfxFile::parse(&synthetic()).expect("synthetic avfx");
    assert_eq!(f.emitters.len(), 1);
    assert_eq!(f.emitters[0].particles.len(), 1, "one ItPr item");
    let def = EffectDef::new(f);
    assert_eq!(def.emitters[0].items[0].pr, 100);
    // the core alone: with the particle types registered, this untextured Quad would be hidden right after its ctor
    // (mesh_particle.gd:576), so no birth would be observable after the frame (the draw count stays the same)
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(def, SpawnParams::default());
    let mut births = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut ended_at = 0;
    for frame in 1..=60u64 {
        rt.step(1.0 / 30.0);
        let Some(e) = rt.effect(id) else {
            ended_at = frame;
            break;
        };
        for (i, s) in e.slots.iter().enumerate() {
            if let Some(s) = s {
                if let Node::Particle(p) = &s.node {
                    if seen.insert(i) {
                        births.push((frame, p.eng.bia_e.x));
                    }
                }
            }
        }
    }
    eprintln!("particle births (frame, bia.x): {births:?}; effect ended at frame {ended_at}");
    // emitter created at the first step (t = 1: the effect is ticked by the step that follows its spawn, like the
    // game's manager Update) with 2 particles, then emitter ages 5, 10, 15 at frames 6, 11, 16
    let frames: Vec<u64> = births.iter().map(|b| b.0).collect();
    assert_eq!(frames, vec![1, 1, 6, 6, 11, 11, 16, 16]);
    let bias: Vec<f32> = births.iter().map(|b| b.1).collect();
    assert_eq!(bias, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], "BIA x per-item counter");
    // 155 draws
    let mut want = Rng::new();
    for _ in 0..155 {
        want.next();
    }
    assert_eq!(rt.rng, want, "19 emitter ctor draws + 8 x (1 CrPr + 16 base rolls)");
    assert!(ended_at > 0, "the effect ends by itself");
}
