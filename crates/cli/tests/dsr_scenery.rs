//! DAT milestones that cannot be checked by comparing combat actions alone.
use std::{path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{RunConfig, RunMode, Sim, SimEvent, Vec2};
use xivsim_sim_script::ScriptHost;
use xivsim_xivformats::tmb::{TmbData, TmbFile};

fn packs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn practice(phase: &str, start: &str) -> (Sim, ScriptHost) {
    let pack = PackLoc::new(packs().join("dsr"), Some(packs().join("common"))).load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut cfg = RunConfig::new(RunMode::Phase { phase: phase.into(), start: start.into() }, "lpdu");
    cfg.seed = 42;
    (Sim::start(defs, cfg, &mut host).unwrap(), host)
}

fn until(sim: &mut Sim, host: &mut ScriptHost, at: f64) -> Vec<u32> {
    let mut actions = Vec::new();
    while sim.phase_time() < at {
        let step = sim.step(&[], host);
        assert!(step.script_error.is_none(), "t={at}: {:?}", step.script_error);
        assert!(!step.ended, "ended at {} before {at}", sim.phase_time());
        for event in sim.drain_events() {
            if let SimEvent::ActionEffect { aid, .. } = event.ev {
                actions.push(aid);
            }
        }
    }
    actions
}

fn weather(sim: &Sim, expected: u32, from: u32, transition: f64) {
    let w = sim.view().weather.unwrap();
    assert_eq!((w.id, w.from, w.transition_s), (expected, Some(from), transition));
}

fn sword_alone(sim: &Sim) {
    let sword = sim.world.npc_by_key("ascalon").unwrap();
    assert_eq!(sword.oid, 0x3316);
    assert!(sword.visible && !sword.targetable);
    assert!(sword.pos.distance(Vec2::new(100., 81.)) < 0.001);
    assert!(!sim.world.npc_by_key("thordan").unwrap().visible);
    assert_eq!(sim.world.live_npcs().filter(|(_, n)| n.visible && n.oid == sword.oid).count(), 1);
}

fn ultimate(sim: &mut Sim, host: &mut ScriptHost) {
    until(sim, host, 151.7);
    sword_alone(sim);
    assert_eq!(sim.view().weather.unwrap().id, 45);
    assert!(sim.world.live_npcs().any(|(_, n)| n.oid == 12591));
    until(sim, host, 151.82);
    assert!(!sim.world.live_npcs().any(|(_, n)| n.oid == 12591));
    assert_eq!(sim.view().weather.unwrap().id, 45);
    until(sim, host, 151.93);
    sword_alone(sim);
    weather(sim, 44, 45, 1.);
    assert!(sim.world.npc_by_key("thordan").unwrap().targetable);
    assert!(until(sim, host, 152.1).contains(&25532));
    for key in ["thordan", "ascalon"] {
        let n = sim.world.npc_by_key(key).unwrap();
        assert!(n.visible && n.pos.distance(Vec2::new(100., 81.)) < 0.001);
    }
    until(sim, host, 156.4);
    assert!(sim.world.npc_by_key("ascalon").unwrap().visible);
    until(sim, host, 156.65);
    assert!(!sim.world.npc_by_key("ascalon").unwrap().visible);
    assert!(until(sim, host, 157.2).contains(&25533));
    assert!(sim.world.npc_by_key("ascalon").is_none());
    until(sim, host, 162.3);
    assert_eq!(sim.view().recent_actions.iter().filter(|e| matches!(e.ev.npc_timeline(), Some((_, 3216)))).count(), 12);
    assert!(until(sim, host, 166.35).contains(&25534));
    weather(sim, 44, 45, 1.);
    until(sim, host, 166.6);
    weather(sim, 45, 44, 0.);
    until(sim, host, 167.);
    assert!(!sim.world.live_npcs().any(|(_, n)| n.key.starts_with("uk")));
}

#[test]
fn p2_handoff_is_identical_on_pull_practice_and_restore() {
    for start in ["pull", "meteors", "ultimate", "broad"] {
        let (mut sim, mut host) = practice("p2", start);
        if matches!(start, "pull" | "meteors") {
            until(&mut sim, &mut host, 121.3);
            assert!(sim.world.npc_by_key("ascalon").is_none());
            assert!(sim.view().recent_actions.iter().any(|e| matches!(e.ev.npc_timeline(), Some((_, 4575)))));
            until(&mut sim, &mut host, 121.6);
            assert!(sim.world.npc_by_key("ascalon").unwrap().visible);
            until(&mut sim, &mut host, 127.5);
            sword_alone(&sim);
        }
        if start != "broad" {
            until(&mut sim, &mut host, 149.8);
            let checkpoint = sim.snapshot();
            ultimate(&mut sim, &mut host);
            if start == "ultimate" {
                sim.restore(checkpoint);
                ultimate(&mut sim, &mut host);
            }
        }
        assert!(until(&mut sim, &mut host, 171.4).contains(&25535));
        assert!(sim.world.npc_by_key("ascalon").is_none());
        assert_eq!(sim.view().weather.unwrap().id, 45);
        until(&mut sim, &mut host, 172.4);
        assert!((85.0..87.0).contains(&sim.world.npc_by_key("thordan").unwrap().pos.z));
        until(&mut sim, &mut host, 173.5);
        assert!(sim.world.npc_by_key("thordan").unwrap().pos.distance(Vec2::new(100., 91.)) < 0.001);
    }
}

#[test]
fn p5_formations_are_visual_only_and_retire_before_the_trios() {
    for (start, at, gone, back, first) in [
        ("wrath", 25., 32.2, 41., "vellguine"),
        ("death", 85.2, 92.5, 94., "guerrique"),
    ] {
        let (mut sim, mut host) = practice("p5", start);
        until(&mut sim, &mut host, at);
        assert_eq!(sim.view().weather.unwrap().id, 46);
        assert_eq!(sim.world.npc_by_key("formation3").unwrap().def, first);
        for i in 0..8 {
            let npc = sim.world.npc_by_key(&format!("formation{i}")).unwrap();
            assert!(npc.visible && !npc.targetable && npc.aggro.is_none());
            let radius = if matches!(i, 0 | 2 | 6) { 15. } else { 12. };
            assert!((npc.pos.distance(Vec2::new(100., 100.)) - radius).abs() < 0.001);
            assert_eq!(npc.face, ((i * 45 + 180) % 360) as f64);
        }
        assert_eq!(sim.view().recent_actions.iter().filter(|e| matches!(e.ev.npc_timeline(), Some((_, 4562)))).count(), 5);
        until(&mut sim, &mut host, gone);
        assert!(!sim.world.live_npcs().any(|(_, n)| n.key.starts_with("formation")));
        assert!(!sim.world.npc_by_key("thordan").unwrap().visible);
        until(&mut sim, &mut host, back);
        assert!(sim.world.npc_by_key("thordan").unwrap().visible);
    }
}

#[test]
fn p6_last_map_is_empty_before_the_final_boss_appears() {
    let (mut sim, mut host) = practice("p6", "alternative");
    until(&mut sim, &mut host, 165.);
    assert_eq!(sim.view().weather.unwrap().id, 3);
    assert!(sim.world.npc_by_key("nidhogg_exit").unwrap().visible);
    assert!(sim.world.npc_by_key("eye_e").is_none());
    until(&mut sim, &mut host, 169.);
    assert!(sim.world.npc_by_key("nidhogg_exit").is_none());
    assert!(sim.world.npc_by_key("alphinaud").is_none());
    let actions = until(&mut sim, &mut host, 191.5);
    for id in [29050, 26810, 25584] { assert!(actions.contains(&id)); }
    for (eye, x) in [("eye_w", 90.), ("eye_e", 110.)] {
        let n = sim.world.npc_by_key(eye).unwrap();
        assert!(n.visible && !n.targetable && (n.pos.x - x).abs() < 0.001);
    }
    assert!(!sim.world.npc_by_key("absorb").unwrap().visible);
    let checkpoint = sim.snapshot();
    for pass in 0..2 {
        if pass == 1 { sim.restore(checkpoint.clone()); }
        let actions = until(&mut sim, &mut host, 208.3);
        assert_eq!(actions, [29156, 25587, 29365, 25587, 25588, 29752]);
        weather(&sim, 170, 3, 3.);
        until(&mut sim, &mut host, 208.6);
        weather(&sim, 47, 170, 0.);
        until(&mut sim, &mut host, 216.3);
        assert!(!sim.world.live_npcs().any(|(_, n)| n.visible || n.targetable));
    }
    let (mut sim, mut host) = practice("p7", "pull");
    assert_eq!(sim.view().weather.unwrap().id, 47);
    let boss = sim.world.npc_by_key("thordan").unwrap();
    assert!(boss.visible && boss.targetable && boss.pos == Vec2::new(100., 100.));
    until(&mut sim, &mut host, 1.);
    let boss = sim.world.npc_by_key("thordan").unwrap();
    assert!(boss.facing_locked && boss.face == 180.);
    until(&mut sim, &mut host, 1.5);
    assert!(!sim.world.npc_by_key("thordan").unwrap().facing_locked);
    until(&mut sim, &mut host, 4.3);
    let boss = sim.world.npc_by_key("thordan").unwrap();
    assert!(boss.facing_locked && boss.face.min(360. - boss.face) < 10., "{}", boss.face);
}

#[test]
fn knight_entrance_uses_the_same_frame_for_the_effect_and_sound() {
    let root = packs().join("dsr/game");
    let index: toml::Table = std::fs::read_to_string(root.join("index.toml")).unwrap().parse().unwrap();
    let path = "chara/action/mon_sp/d1054/show/mon_sp002.tmb";
    for oid in [12592, 12601, 12602, 12603, 12632, 12633, 12634, 12635, 12636, 12637, 12638, 12639] {
        assert_eq!(index["npc"][&oid.to_string()]["timeline"]["4562"].as_str(), Some(path));
    }
    let Ok(data) = std::fs::read(root.join(path)) else { return };
    let file = TmbFile::parse(&data).unwrap();
    let effect = file.entries().find_map(|i| match &i.data {
        TmbData::Vfx(v) if v.path.ends_with("d1054_show_sp02c0x.avfx") => Some(i.time),
        _ => None,
    });
    assert_eq!(effect, Some(1));
    assert!(file.entries().any(|i| i.magic == "C063" && i.time == 1));
}
