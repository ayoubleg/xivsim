//! Geirskogul resolves the line shown at cast start against positions at impact.

use std::{path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::in_shape, world::Shape, EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const GEIRSKOGUL: u32 = 26378;
const BAIT: Slot = Slot::R1;

#[test]
fn geirskogul_kills_the_bait_only_if_still_in_the_line_at_impact() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut cfg = RunConfig::new(
        RunMode::Mechanic {
            phase: "p3".into(),
            mechanic: "towers4".into(),
        },
        "lpdu",
    );
    // Seed 0 sends R1 to bait the northeast dragon's Geirskogul.
    cfg.seed = 0;

    for stay in [true, false] {
        let mut sim = Sim::start(defs.clone(), cfg.clone(), &mut host).unwrap();
        let dragon = (0..10 * TICK_HZ)
            .find_map(|_| {
                let step = sim.step(&[], &mut host);
                assert!(step.script_error.is_none(), "{:?}", step.script_error);
                let dragon = sim.world.npc_id("tk0").map(EntityRef::Npc);
                sim.drain_events()
                    .into_iter()
                    .find_map(|event| match event.ev {
                        SimEvent::CastStarted {
                            src,
                            aid: GEIRSKOGUL,
                            ..
                        } if Some(src) == dragon => Some(src),
                        _ => None,
                    })
            })
            .expect("northeast dragon starts Geirskogul");
        let origin = sim.world.npc_by_key("tk0").unwrap().pos;
        let line = sim
            .world
            .telegraphs
            .iter()
            .find(|line| {
                line.origin.distance(origin) < 0.01 && matches!(line.shape, Shape::Rect { .. })
            })
            .expect("Geirskogul shows a line at cast start")
            .clone();
        let in_line = |pos| in_shape(pos, &line.shape, line.origin, line.bearing, 0.0);
        let bait_pos = sim.world.player(BAIT).pos;
        let bait_goal = sim.world.walk_goal(BAIT);
        assert!(in_line(bait_pos), "R1 is the bait at cast start");

        let mut held = false;
        let hit_bait = (0..5 * TICK_HZ)
            .find_map(|_| {
                let player = sim.world.player(BAIT);
                assert!(!player.dead, "R1 died before Geirskogul resolved");
                if stay {
                    assert!(in_line(player.pos), "R1 left the line in the hold case");
                    if !held && sim.world.walk_goal(BAIT) != bait_goal {
                        // Override the usual LPDU dodge with an ordinary move back to the bait spot.
                        sim.world.move_to(BAIT, bait_pos);
                        held = true;
                    }
                }
                let step = sim.step(&[], &mut host);
                assert!(step.script_error.is_none(), "{:?}", step.script_error);
                sim.drain_events()
                    .into_iter()
                    .find_map(|event| match event.ev {
                        SimEvent::ActionEffect {
                            src,
                            aid: GEIRSKOGUL,
                            targets,
                            ..
                        } if src == dragon => Some(targets.contains(&EntityRef::Player(BAIT))),
                        _ => None,
                    })
            })
            .expect("northeast dragon resolves Geirskogul");

        let bait = sim.world.player(BAIT);
        assert_eq!(held, stay, "hold case must override a real dodge order");
        assert_eq!(in_line(bait.pos), stay, "R1's position at impact");
        assert_eq!(hit_bait, stay, "R1 targeted by Geirskogul at impact");
        assert_eq!(bait.dead, stay, "R1 killed by Geirskogul at impact");
    }
}
