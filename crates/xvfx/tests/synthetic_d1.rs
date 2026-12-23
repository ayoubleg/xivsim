//! The D1 spawn driver end to end on a synthetic AVFX built here (no game data), with the numbers of the Godot sim's own
//! hand test (`xvfx_engine_test.gd:747-762`: CrC 2, CrI 5, one ItPr item with CrPr 100 and BIA (1, 0, 0)) carried through
//! the whole runtime: scheduler -> timeline item -> emitter setup (ctor rolls, EMIT(1), EMIT(0)) -> per-frame
//! `emit_step` -> particle creation -> particle end of life -> emitter end -> effect end.
//!
//! Expected from the D1 driver and the 1403cb860 call order:
//! - the effect is processed from the frame after its creation; t = 1 at its first step, so the item (StTm 0, EdTm 20)
//!   starts there and its emitter gets stop_at = 20 (instance.gd:613-614);
//! - setup: Point emitter ctor (1403cb860: 5 colour + 9 transform + 2 motion + CrC + CrI + 6 motion = 24 draws), EMIT(1)
//!   (no item), EMIT(0) (2 attempts: 2 CrPr draws, 2 particles), f24c = CrI 5 + f250 0;
//! - each particle: D3 life preamble (ValR 0: no draw), base ctor 16 draws (17 rolls, ARsR not drawn: no ARs);
//! - the emitter steps from the next frame: age 1..4 f24c 4..1, age 5 f24c 0 -> EMIT(0) again, ... ages 5, 10, 15;
//!   age 20 = stop_at -> stopped (EMIT(2): no item);
//! - so 4 passes x 2 = 8 particles and 24 + 8 x (1 + 16) = 160 draws; BIA x counter gives rot.x 0..7.

use xivsim_xivformats::avfx::chunk::Tag;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::RenderState;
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
    curve_with_mode(name, v, 0)
}

fn curve_with_mode(name: &str, v: f32, mode: i32) -> Vec<u8> {
    let mut k = Vec::new();
    k.extend_from_slice(&0i16.to_le_bytes());
    k.extend_from_slice(&1i16.to_le_bytes());
    for f in [0.0f32, 0.0, v] {
        k.extend_from_slice(&f.to_le_bytes());
    }
    node(name, &[chunk("Keys", &k), i32c("RanT", mode)])
}

fn synthetic() -> Vec<u8> {
    synthetic_with(&[], &[])
}

fn synthetic_with(particle_fields: &[Vec<u8>], effect_fields: &[Vec<u8>]) -> Vec<u8> {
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
    let mut ptcl = vec![i32c("PrVT", 8), node("Life", &[f32c("Val", 3.0)])];
    ptcl.extend_from_slice(particle_fields);
    let mut effect = vec![i32c("Ver", 0x2014_0408), sched, tl, emit, node("Ptcl", &ptcl)];
    effect.extend_from_slice(effect_fields);
    node("AVFX", &effect)
}

#[test]
fn line_sparks_use_emitter_vertices_and_normals_without_a_render_mesh() {
    use xivsim_xvfx::kinds::powder::{LineKind, LineState};
    use xivsim_xvfx::particle::ParticleKind;

    let sm = node("Smpl", &[
        i32c("SIPT", 1), i32c("SIDT", 5), i32c("IJMN", 0), i32c("VBMN", -1),
        i32c("CCnt", 2), f32c("VMin", 0.5), f32c("VMax", 0.5),
    ]);
    let mut vertex = vec![0u8; 28];
    vertex[0..4].copy_from_slice(&2f32.to_le_bytes()); // x = 2
    vertex[16..20].copy_from_slice(&1f32.to_le_bytes()); // normal +Y
    for (index, valid) in [(0i16, true), (1, false), (-1, false)] {
        let model = node("Modl", &[chunk("VEmt", &vertex), chunk("VNum", &index.to_le_bytes())]);
        let bytes = synthetic_with(std::slice::from_ref(&sm), &[model]);
        let mut file = AvfxFile::parse(&bytes).unwrap();
        file.particles[0].kind = xivsim_xvfx::kinds::prvt::LINE;
        let def = EffectDef::new(file);
        let state = LineKind.construct(&def, &def.particles[0], &mut Rng::new());
        assert_eq!(state.hidden_at_setup(), !valid);
        if valid {
            let line = state.as_any().downcast_ref::<LineState>().unwrap();
            assert_eq!(line.items.len(), 2);
            for item in &line.items {
                assert_eq!((item.pos, item.pos_len), ([32000, 0, 0], 2.0));
                assert_eq!((item.dir, item.dir_len), ([0, 100, 0], 0.5));
            }
        }
    }
}

#[test]
fn draw_items_share_prepared_particle_metadata() {
    let bytes = synthetic_with(
        &[
            node("TP", &[i32c("bEna", 1), i32c("TxNo", 1), chunk("TFT", &[4]), chunk("TBT", &3i16.to_le_bytes())]),
            node("TD", &[i32c("bEna", 1), i32c("TxNo", 255), chunk("TFT", &(-2i16).to_le_bytes())]),
            node("TC1", &[i32c("bEna", 1), i32c("TxNo", 0), i32c("UvSN", 2), i32c("TBUT", 1), i32c("TBVT", 2)]),
            node("TC2", &[i32c("TxNo", 1)]),
            chunk("DsSp", &[1]),
            i32c("DsDt", 1),
            i32c("DwPr", 25),
            i32c("RMT", 2),
        ],
        &[
            chunk("Tex", b"vfx/base.tex\0"),
            chunk("Tex", b"vfx/palette.tex\0"),
            f32c("SPFR", 2.5),
            i32c("DwLy", 6),
            i32c("DwOT", 1),
            f32c("ZBMs", 0.25),
        ],
    );
    let def = EffectDef::new(AvfxFile::parse(&bytes).unwrap());
    let mut rt = Runtime::new_base_only();
    rt.spawn(def.clone(), SpawnParams::default());
    rt.step(1.0 / 30.0);
    let first = rt.draw_list();
    assert_eq!(first.items.len(), 2);
    rt.step(1.0 / 30.0);
    let second = rt.draw_list();
    assert_eq!(second.items.len(), 2);
    let state = RenderState {
        blend: 2,
        depth_test: true,
        depth_write: false,
        culling: 0,
        soft: true,
        soft_range: 2.5,
        priority: 15,
        depth_offset: 0.0,
        apply_tone_map: false,
        billboard: 0,
        draw_layer: 6,
        draw_order_type: 1,
        zbias_scale: 0.25,
        zbias_distance: 0.0,
    };
    for it in first.items.iter().chain(&second.items) {
        assert_eq!(it.state, state);
        assert!(std::sync::Arc::ptr_eq(&it.textures, &def.particles[0].textures));
    }

    let slots = &first.items[0].textures;
    let samplers: Vec<_> = slots
        .iter()
        .map(|t| (t.slot.as_str(), t.enabled, t.path.as_deref(), t.filter, t.palette_border))
        .collect();
    assert_eq!(
        samplers,
        [
            ("TC1", true, Some("vfx/base.tex"), -1, 0),
            ("TC2", false, Some("vfx/palette.tex"), -1, 0),
            ("TD", true, None, -2, 0),
            ("TP", true, Some("vfx/palette.tex"), 4, 3),
        ]
    );
    assert_eq!((slots[0].uv_set, slots[0].border_u, slots[0].border_v), (2, 1, 2));
}

#[test]
fn emitter_random_records_follow_their_own_roll_modes() {
    let emit = node("Emit", &[
        i32c("EVT", 0),
        curve_with_mode("GraR", 1.0, 3),
        curve_with_mode("CrCR", 2.0, 1),
        curve_with_mode("CrIR", 4.0, 2),
        curve_with_mode("VRYR", 1.0, 4),
    ]);
    let bytes = node("AVFX", &[i32c("Ver", 0x2014_0408), emit]);
    let def = EffectDef::new(AvfxFile::parse(&bytes).unwrap());
    let ed = &def.emitters[0];
    let mut emitter = xivsim_xvfx::emitter::EmitterInst::new(ed, None, Default::default());
    let mut rng = Rng::new();
    emitter.ctor_rolls(ed, &mut rng);
    let mut expected = Rng::new();
    expected.burn0(15); // GraR mode 3 skips its constructor draw
    assert_eq!(emitter.st.roll_crc, expected.roll_of(1));
    assert_eq!(emitter.st.roll_cri, expected.roll_of(2));
    expected.burn0(5); // VRYR mode 4 skips one more
    assert_eq!(rng, expected);
}

#[test]
fn repeated_target_keeps_one_angle_counter_per_item() {
    let mut f = AvfxFile::parse(&synthetic()).unwrap();
    let items = &mut f.emitters[0].particles;
    items.push(items[0].clone());
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(EffectDef::new(f), SpawnParams::default());
    rt.step(1.0 / 30.0);
    let angles: Vec<_> = rt.effect(id).unwrap().slots.iter().flatten().filter_map(|s| match &s.node {
        Node::Particle(p) => Some(p.eng.bia_e.x),
        _ => None,
    }).collect();
    assert_eq!(angles, [0.0, 1.0, 0.0, 1.0]);
}

#[test]
fn lifetime_override_slows_the_clock_and_delays_expiry() {
    let mut def = EffectDef::new(AvfxFile::parse(&synthetic()).unwrap());
    let item = &mut std::sync::Arc::make_mut(&mut def).emitters[0].items[0];
    item.kind = 1; // one burst at startup
    item.bovr = 1;
    item.ovrv = 6; // nominal life 3, speed 0.5
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(def, SpawnParams::default());
    for frame in 0..=6 {
        rt.step(1.0 / 30.0);
        let age = rt.effect(id).unwrap().slots.iter().flatten().find_map(|s| match &s.node {
            Node::Particle(p) => Some(p.t),
            _ => None,
        });
        assert_eq!(age, (frame < 6).then_some(f64::from(frame) * 0.5));
    }
}

#[test]
fn looping_particles_reuse_storage_without_changing_draw_or_tree_order() {
    let def = EffectDef::new(AvfxFile::parse(&synthetic()).unwrap());
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(def, SpawnParams { looping: true, ..Default::default() });
    let mut serials = std::collections::BTreeSet::new();
    for _ in 0..1800 {
        rt.step(1.0 / 30.0);
        let e = rt.effect(id).expect("loop still running");
        assert!(e.slots.len() <= 6, "expired particles must not grow the pool: {}", e.slots.len());
        let mut particles = 0;
        let mut emitters = 0;
        for (i, slot) in e.slots.iter().enumerate() {
            let Some(s) = slot else { continue };
            assert!(!s.queued);
            assert!(e.roots.contains(&s.top));
            if let Some(parent) = s.parent {
                let p = e.slots[parent].as_ref().unwrap();
                assert!(p.children.contains(&i));
                assert!(p.serial < s.serial);
            }
            match s.node {
                Node::Particle(_) => {
                    particles += 1;
                    serials.insert(s.serial);
                }
                Node::Emitter(_) => emitters += 1,
            }
        }
        assert_eq!((particles, emitters), (e.stats.particles, e.stats.emitters));
        for root in e.spawns.iter().flat_map(|x| &x.ems) {
            assert!(e.roots.contains(root), "no stale timeline references");
        }
        let dl = rt.draw_list();
        assert!(dl.items.windows(2).all(|p| p[0].serial < p[1].serial));
        assert_eq!(dl.items.len(), particles);
    }
    assert!(serials.len() > 200, "several generations must have occupied each slot");
}

#[test]
fn timeline_span_controls_root_lifetime_but_does_not_override_a_host_timeout() {
    // The emitter's own nominal Life is 30. A timeline may keep it running far longer.
    let mut f = AvfxFile::parse(&synthetic()).unwrap();
    f.timelines[0].items[0].end = -1;
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(EffectDef::new(f), SpawnParams { duration: 5.0, ..Default::default() });
    for _ in 0..120 {
        rt.step(1.0 / 30.0);
        let e = rt.effect(id).unwrap();
        assert_eq!(e.stats.emitters, 1);
        assert!(e.slots.len() <= 6);
    }
    assert_eq!(rt.effect(id).unwrap().created[0].0, 48);
    for _ in 0..32 {
        rt.step(1.0 / 30.0);
    }
    assert!(rt.effect(id).is_none());
}

#[test]
fn delayed_timeline_item_ends_at_edtm_and_keeps_emitting_past_nominal_life() {
    let mut f = AvfxFile::parse(&synthetic()).unwrap();
    f.timelines[0].items[0].start = 15;
    f.timelines[0].items[0].end = 75;
    let mut disabled = f.timelines[0].items[0].clone();
    disabled.enabled = false;
    disabled.end = -1;
    f.timelines[0].items.push(disabled);
    let mut rt = Runtime::new_base_only();
    let id = rt.spawn(EffectDef::new(f), SpawnParams::default());
    assert_eq!(rt.effect(id).unwrap().run_length, 75.0);
    for _ in 0..74 {
        rt.step(1.0 / 30.0);
    }
    assert_eq!(rt.effect(id).unwrap().created[0].0, 24);
    for _ in 0..5 {
        rt.step(1.0 / 30.0);
    }
    assert!(rt.effect(id).is_none());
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
        let mut registered: Vec<_> = e.slots.iter().flatten().collect();
        registered.sort_unstable_by_key(|s| s.serial);
        for s in registered {
            if let Node::Particle(p) = &s.node {
                if seen.insert(s.serial) {
                    births.push((frame, p.eng.bia_e.x));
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
    // 160 draws
    let mut want = Rng::new();
    for _ in 0..160 {
        want.next();
    }
    assert_eq!(rt.rng, want, "24 emitter ctor draws + 8 x (1 CrPr + 16 base rolls)");
    assert!(ended_at > 0, "the effect ends by itself");
}
