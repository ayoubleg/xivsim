//! The door knights traverse the arena on pull under their assigned tanks' aggro.

use std::{path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    CommandKind, Pilot, PlayerCommand, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

#[test]
fn p1_knights_walk_from_the_north_to_the_centre_on_pull() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let cfg = RunConfig::new(
        RunMode::Phase {
            phase: "p1".into(),
            start: "pull".into(),
        },
        "lpdu",
    );
    let mut sim = Sim::start(defs.clone(), cfg.clone(), &mut host).unwrap();

    let mut knights = [
        ("adelphel", Slot::T2, Vec2::new(92.0, 83.0)),
        ("grinnaux", Slot::T1, Vec2::new(108.0, 83.0)),
    ]
    .map(|(key, tank, start)| {
        let id = sim.world.npc_id(key).unwrap();
        let npc = sim.world.npc(id).unwrap();
        assert!(npc.visible && npc.targetable, "{key} on pull");
        assert_eq!(npc.pos, start, "{key} spawn");
        assert_eq!(npc.face, 180.0, "{key} faces south on pull");
        assert_eq!(npc.aggro, Some(tank), "{key} aggro on pull");
        (key, id, tank, start)
    });
    let charibert = sim.world.npc_id("charibert").unwrap();
    let charibert_start = Vec2::new(100.0, 70.0);
    let npc = sim.world.npc(charibert).unwrap();
    assert_eq!(npc.pos, charibert_start);
    assert_eq!(npc.face, 180.0);
    assert!(npc.visible && !npc.targetable);
    let start_t1 = sim.world.player(Slot::T1).pos;
    let start_t2 = sim.world.player(Slot::T2).pos;
    assert!(start_t2.x < 100.0 && start_t1.x > 100.0);

    let centre = Vec2::new(100.0, 100.0);
    let max_npc_step = defs.aggro.speed / f64::from(TICK_HZ) + 0.001;
    for frame in 1..=2 * TICK_HZ {
        let before_tanks = [Slot::T1, Slot::T2].map(|slot| sim.world.player(slot).pos);
        let report = sim.step(&[], &mut host);
        assert!(report.script_error.is_none(), "{:?}", report.script_error);
        for slot in [Slot::T1, Slot::T2] {
            let distance = sim
                .world
                .player(slot)
                .pos
                .distance(before_tanks[slot.index()]);
            let max_tank_step = sim.world.move_speed(slot) / f64::from(TICK_HZ) + 0.001;
            assert!(
                distance <= max_tank_step,
                "{slot:?} jumped at frame {frame}"
            );
        }

        for (key, id, tank, before) in &mut knights {
            let npc = sim.world.npc(*id).unwrap();
            let advance = npc.pos - *before;
            let distance = advance.length();
            assert_eq!(npc.aggro, Some(*tank), "{key} aggro at frame {frame}");
            assert!(distance <= max_npc_step, "{key} jumped at frame {frame}");
            if distance > 0.001 {
                let toward_tank = sim.world.player(*tank).pos - *before;
                assert!(
                    advance.dot(toward_tank) > 0.999 * distance * toward_tank.length(),
                    "{key} moved away from {tank:?} at frame {frame}"
                );
            }
            if frame == TICK_HZ / 2 || frame == TICK_HZ {
                assert!(npc.pos.z > 83.0 + f64::from(frame) * 0.1);
                assert!(npc.pos.z < 98.0, "{key} must still be on its way");
            }
            *before = npc.pos;
        }

        let npc = sim.world.npc(charibert).unwrap();
        assert_eq!(npc.pos, charibert_start);
        assert!(npc.aggro.is_none() && !npc.targetable);
        for event in sim.drain_events() {
            if let SimEvent::NpcTeleported { id, .. } = event.ev {
                assert!(
                    id != charibert && knights.iter().all(|(_, knight, _, _)| id != *knight),
                    "knight teleported at frame {frame}"
                );
            }
        }
    }

    for (key, _, tank, pos) in knights {
        assert!(pos.distance(centre) < 3.0, "{key} ended at {pos:?}");
        assert!(
            sim.world.player(tank).pos.z > 106.0,
            "{tank:?} leads the pull south"
        );
    }

    // Replay the same opening with a player steering T2 southwest of the bot's route.
    let bot_adelphel = sim.world.npc_by_key("adelphel").unwrap().pos;
    let bot_grinnaux = sim.world.npc_by_key("grinnaux").unwrap().pos;
    let mut cfg = cfg;
    cfg.pilots[Slot::T2.index()] = Pilot::Human;
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let human_start = sim.world.player(Slot::T2).pos;
    let movement = [PlayerCommand {
        slot: Slot::T2,
        kind: CommandKind::Move {
            dir: Vec2::new(-1.0, 1.0).normalized(),
        },
    }];
    assert_eq!(
        sim.world.npc_by_key("adelphel").unwrap().aggro,
        Some(Slot::T2)
    );
    assert_eq!(
        sim.world.npc_by_key("grinnaux").unwrap().aggro,
        Some(Slot::T1)
    );
    for frame in 0..2 * TICK_HZ {
        let before = sim.world.npc_by_key("adelphel").unwrap().pos;
        let input = if frame == 0 { movement.as_slice() } else { &[] };
        let report = sim.step(input, &mut host);
        assert!(report.script_error.is_none(), "{:?}", report.script_error);

        let adelphel = sim.world.npc_by_key("adelphel").unwrap();
        let grinnaux = sim.world.npc_by_key("grinnaux").unwrap();
        assert_eq!(adelphel.aggro, Some(Slot::T2), "Adelphel at frame {frame}");
        assert_eq!(grinnaux.aggro, Some(Slot::T1), "Grinnaux at frame {frame}");
        let advance = adelphel.pos - before;
        let toward_player = sim.world.player(Slot::T2).pos - before;
        if advance.length() > 0.001 {
            assert!(
                advance.normalized().dot(toward_player.normalized()) > 0.999,
                "Adelphel did not head toward the player at frame {frame}"
            );
        }
    }

    let human_end = sim.world.player(Slot::T2).pos;
    assert!(human_end.x < human_start.x - 4.0, "T2 did not run west");
    let adelphel = sim.world.npc_by_key("adelphel").unwrap().pos;
    assert!(
        adelphel.x < bot_adelphel.x - 3.0,
        "Adelphel stayed on the bot route"
    );
    let grinnaux = sim.world.npc_by_key("grinnaux").unwrap().pos;
    assert!(
        grinnaux.distance(bot_grinnaux) < 0.1,
        "Grinnaux changed routes"
    );
}
