//! Player actions and visual timing during DSR training, including direct mechanic starts.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{CommandKind, EntityRef, Pilot, PlayerCommand, RunConfig, RunMode, Sim, SimEvent, Slot};
use xivsim_sim_script::ScriptHost;

fn training(phase: &str, start: &str, humans: &[Slot]) -> (Sim, ScriptHost) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut scripts = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut config = RunConfig::new(RunMode::Phase { phase: phase.into(), start: start.into() }, "lpdu");
    config.seed = 42;
    for &slot in humans {
        config.pilots[slot.index()] = Pilot::Human;
    }
    let mut sim = Sim::start(defs, config, &mut scripts).unwrap();
    sim.drain_events();
    (sim, scripts)
}

#[test]
fn shining_blade_actions_require_a_button_press_from_each_human() {
    let seats = [Slot::T1, Slot::H1];
    let (mut sim, mut scripts) = training("p1", "shining", &seats);
    let advance = |sim: &mut Sim, scripts: &mut ScriptHost, until: f64| {
        while sim.phase_time() < until {
            let step = sim.step(&[], scripts);
            assert!(!step.ended && step.script_error.is_none(), "{:?}", step.script_error);
        }
    };
    for (time, kind, actions) in [
        (53.0, CommandKind::ArmsLength, ["arms_length", "surecast"]),
        (59.6, CommandKind::Sprint, ["sprint", "sprint"]),
    ] {
        advance(&mut sim, &mut scripts, time);
        for ((slot, bot), key) in seats.into_iter().zip([Slot::T2, Slot::H2]).zip(actions) {
            assert!(sim.world.action_ready(&sim.defs, slot, key), "{slot:?} had already used {key}");
            assert!(!sim.world.action_ready(&sim.defs, bot, key), "{bot:?} should have used {key}");
        }
        let commands = seats.map(|slot| PlayerCommand { slot, kind: kind.clone() });
        sim.step(&commands, &mut scripts);
        for (slot, key) in seats.into_iter().zip(actions) {
            assert!(!sim.world.action_ready(&sim.defs, slot, key), "{slot:?} could not use {key}");
        }
    }
}

#[test]
fn comets_keep_the_drop_position_and_appear_with_the_falling_clip() {
    let (mut sim, mut scripts) = training("p2", "meteors", &[]);
    let mut dropped = BTreeMap::new();
    let mut hit = BTreeMap::new();
    while sim.phase_time() < 144.9 {
        let step = sim.step(&[], &mut scripts);
        assert!(!step.ended && step.script_error.is_none(), "{:?}", step.script_error);
        for event in sim.drain_events() {
            if let SimEvent::ActionEffect { src: EntityRef::Npc(id), aid: 25577, .. } = event.ev {
                assert!(hit.insert(id, sim.phase_time()).is_none());
            }
        }
        for i in 0..14 {
            let name = format!("comet{}_{}", i / 2, i % 2);
            let Some(id) = sim.world.npc_id(&name) else { continue };
            let npc = sim.world.npc(id).unwrap();
            let (pos, at) = dropped.entry(id).or_insert((npc.pos, sim.phase_time()));
            assert_eq!(npc.pos, *pos, "{name} followed its player");
            assert_eq!(npc.visible, hit.contains_key(&id), "{name} at {}", sim.phase_time());
            if let Some(time) = hit.get(&id) {
                assert!((*time - *at - 1.04).abs() <= 0.02);
            }
        }
    }
    assert_eq!((dropped.len(), hit.len()), (14, 14));
}

#[test]
fn two_close_comets_explode_together_before_the_critical_party_wipe() {
    let (mut sim, mut scripts) = training("p2", "meteors", &[]);
    let mut explosions = Vec::new();
    let mut wiped = false;
    while sim.phase_time() < 139.0 {
        // Make both Preys take the first drop together, regardless of the seed's assignments.
        if (134.4..134.55).contains(&sim.phase_time()) {
            let point = sim.world.player(Slot::T1).pos;
            for p in &mut sim.world.players {
                p.pos = point;
            }
        }
        let step = sim.step(&[], &mut scripts);
        assert!(!step.ended && step.script_error.is_none(), "{:?}", step.script_error);
        for event in sim.drain_events() {
            if let SimEvent::ActionEffect { src: EntityRef::Npc(id), aid: 25578, .. } = event.ev {
                // step() has already advanced the clock. Compare the time
                // stamped on the actual explosion with the DAT.
                explosions.push((id, event.t()));
            }
        }
        if sim.world.players.iter().any(|p| p.dead) {
            assert!(sim.world.players.iter().all(|p| p.dead));
            assert_eq!(explosions.len(), 2);
            assert_ne!(explosions[0].0, explosions[1].0);
            assert_eq!(explosions[0].1, explosions[1].1);
            assert!((explosions[0].1 - (134.48 + 3.14)).abs() < 0.03, "{explosions:?}");
            assert!((sim.phase_time() - explosions[0].1 - 20.0 / 30.0).abs() < 0.02);
            wiped = true;
            break;
        }
    }
    assert!(wiped);
}
