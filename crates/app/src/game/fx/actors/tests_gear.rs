//! Data-backed regression for held weapon AVFX bind points (H2 sage nouliths).
//! Skips when the optional local common-game pack is not installed.

use super::{engine_point, ActorModel, ActorPose};
use crate::game::actors::pose::BoneNames;
use bevy::math::{Mat4, Quat, Vec3};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use xivsim_xivformats::{anim::model_space, avfx::AvfxFile, mdl::MdlFile, sklb::SklbFile, DirSource};
use xivsim_xvfx::{def::EffectDef, draw::Geometry, instance::SpawnParams, kinds::Camera, math::Vec3 as EVec3, Runtime};

#[test]
fn h2_sage_weapon_avfx_heads_follow_real_mesh_at_custom_stature() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
    let needed = [
        "chara/weapon/w2701/obj/body/b0036/model/w2701b0036.mdl",
        "chara/weapon/w2701/skeleton/base/b0001/skl_w2701b0001.sklb",
        "chara/weapon/w2701/obj/body/b0036/vfx/eff/vw0001.avfx",
    ];
    if needed.iter().any(|p| !root.join(p).is_file()) {
        eprintln!("SKIPPED: local pack is missing one or more H2 sage regression assets");
        return;
    }
    let disk = DirSource::new(root);
    let mdl = MdlFile::read(&disk, needed[0]).expect("H2 weapon mdl");
    let sklb = SklbFile::read(&disk, needed[1]).expect("H2 weapon skeleton");
    let sk = sklb.skeleton();
    let rest = model_space(sk, &sk.reference_pose);
    let mut elements = Vec::new();
    let mut required = BTreeMap::new();
    for e in &mdl.element_ids {
        let bone = mdl.string(e.parent_bone_name);
        let [rx, ry, rz] = e.rotate.map(f32::to_radians);
        let local = Mat4::from_rotation_translation(Quat::from_euler(bevy::math::EulerRot::ZYX, rz, ry, rx), Vec3::from(e.translate));
        elements.push(xivsim_render::model::WeaponElement { id: e.element_id as i32, bone: bone.clone(), local });
        if [3, 108, 110, 112].contains(&(e.element_id as i32)) { required.insert(e.element_id as i32, bone); }
    }
    assert_eq!(required.len(), 4, "all four head element IDs must exist");
    for (id, bone) in [(108, "n_hara"), (110, "n_haraB"), (112, "n_haraC"), (3, "n_haraD")] {
        assert_eq!(required.get(&id).map(String::as_str), Some(bone));
    }

    let weapon_points: Vec<_> = sk.bone_names.iter().enumerate().filter_map(|(i,n)| {
        rest.get(i).map(|m| (n.clone(), Mat4::from_cols_array(m)))
    }).collect();
    let hand = Mat4::from_rotation_translation(Quat::from_rotation_y(0.73), Vec3::new(1.7, 0.4, -2.1));
    let pose = ActorPose {
        model_to_world: Mat4::from_scale_rotation_translation(Vec3::splat(1.056), Quat::from_rotation_y(1.13), Vec3::new(7.0, 0.8, -4.0)),
        scale: 1.056,
        names: Arc::new(BoneNames::new(vec!["hand_r".into()])),
        bones: vec![hand], attach: Arc::default(), gear: Arc::default(), held: Arc::default(), drawn: true,
        clips: (None, None),
    };
    let held = xivsim_render::model::HeldFrame {
        set: 2701, off_hand: false, bone: "hand_r".into(), local: Mat4::from_translation(Vec3::new(0.12, -0.07, 0.18)),
        hidden: false, joint: "held:1".into(), states: Arc::default(), points: Arc::new(weapon_points),
        elements: Arc::new(elements), play: None, bone_joints: Arc::default(),
    };
    let actor = ActorModel { records: None, skeleton: None, scale: 1.0 };
    let frame = actor.held_frame(&pose, &held, &[3, 108, 110, 112]).expect("held weapon frame");
    assert_eq!(frame.points.len(), 4);
    let avfx = AvfxFile::load(&disk, needed[2]).expect("H2 weapon AVFX");
    let models = avfx.models.clone();
    let mut rt = Runtime::new();
    let cam = Camera::look_at(EVec3::new(7.0, 3.0, -10.0), EVec3::new(7.0, 1.0, -4.0));
    rt.camera = Some(cam);
    rt.spawn(EffectDef::new(avfx), SpawnParams { host: frame.root, caster: Some(frame), ..Default::default() });
    for _ in 0..45 {
        rt.step(1.0 / 30.0);
    }

    // Compute the mesh side independently of the effect's root and mirror.
    // These are reference-pose mesh vertices. Each piece is rigid.
    let m = pose.model_to_world * hand * held.local;
    let names = mdl.bone_names();
    let mut mesh = BTreeMap::new();
    for mi in mdl.lod_meshes(0) {
        let g = mdl.mesh_geometry(0, mi).unwrap();
        for (v, joints) in g.positions.iter().zip(&g.joints) {
            let bone = &names[joints[0] as usize];
            mesh.entry(bone).or_insert_with(Vec::new).push(engine_point(m.transform_point3(Vec3::from(*v))));
        }
    }

    // Two instances of p25 cover different pieces. Check all four separately
    // so two shells landing on the same piece cannot satisfy the regression.
    let mut covered = Vec::new();
    for it in &rt.draw_list_cam(&cam).items {
        let Geometry::Model { index, .. } = it.geometry else { continue };
        if !matches!((it.particle, index), (23 | 24, 5) | (25, 7)) { continue }
        let cloud: Vec<_> = models[index].vertices.iter().step_by(13).map(|v| {
            it.world.xform(EVec3::new(v.position[0], v.position[1], v.position[2]))
        }).collect();
        let (near, bone) = mesh.iter().map(|(name, vertices)| {
            let n = cloud.iter().filter(|p| vertices.iter().any(|q| (**p - *q).length() < 0.003)).count();
            (n, name.as_str())
        }).max().unwrap();
        // p23/p24 also contain a decorative extension away from the surface.
        let min = if it.particle == 25 { 0.95 } else { 0.72 };
        let ratio = near as f32 / cloud.len() as f32;
        assert!(ratio >= min, "particle {} on {bone}: {near}/{} within 3 mm", it.particle, cloud.len());
        covered.push((it.particle, bone));
    }
    covered.sort_unstable();
    assert_eq!(covered, [(23, "n_haraB"), (24, "n_hara"), (25, "n_haraC"), (25, "n_haraD")]);
}
