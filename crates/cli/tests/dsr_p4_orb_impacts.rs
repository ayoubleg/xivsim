//! Both colors of P4 orb resolve at the live source's position.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    EntityRef, NpcId, Pilot, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const GILDED: u32 = 0x3140;
const AZURE: u32 = 0x313f;
const NOVA: u32 = 26817;
const NOVA_FAIL: u32 = 26818;
const STAR: u32 = 26815;
const STAR_FAIL: u32 = 26816;

#[test]
fn p4_orb_pops_and_timeout_bursts_use_the_live_orb_origin() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for timeout in [false, true] {
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: "p4".into(),
                start: "pull".into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        if timeout {
            // Idle human seats stay outside the touch radius until the orbs burst.
            cfg.pilots = [Pilot::Human; 8];
        }
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut impacts = BTreeMap::<NpcId, u64>::new();
        let mut destinations = [Vec::new(), Vec::new()];
        let mut failures = 0;

        for _ in 0..TICK_HZ * 36 {
            let mut sources: BTreeMap<_, _> = sim
                .world
                .live_npcs()
                .filter(|(_, npc)| matches!(npc.oid, GILDED | AZURE))
                .map(|(id, npc)| (id, (npc.oid, npc.pos)))
                .collect();
            let step = sim.step(&[], &mut host);
            assert!(
                step.script_error.is_none(),
                "timeout={timeout}: {:?}",
                step.script_error
            );
            for event in sim.drain_events() {
                match event.ev {
                    SimEvent::NpcSpawned { id, oid, pos, .. } if matches!(oid, GILDED | AZURE) => {
                        // Growth may replace an orb before it pops on the same tick.
                        sources.insert(id, (oid, pos));
                    }
                    SimEvent::NpcRemoved { id } => {
                        sources.remove(&id);
                        if let Some(tick) = impacts.remove(&id) {
                            assert_eq!(
                                event.phase_tick, tick,
                                "orb {id:?} retired after its impact tick"
                            );
                        }
                    }
                    SimEvent::ActionEffect {
                        src,
                        aid,
                        targets,
                        pos,
                    } if matches!(aid, NOVA | NOVA_FAIL | STAR | STAR_FAIL) => {
                        let EntityRef::Npc(id) = src else {
                            panic!("orb action {aid} has a player source")
                        };
                        let &(oid, origin) =
                            sources.get(&id).expect("the orb must be live at impact");
                        let (color, expected_aid) = match (oid, timeout) {
                            (GILDED, false) => (0, NOVA),
                            (GILDED, true) => (0, NOVA_FAIL),
                            (AZURE, false) => (1, STAR),
                            (AZURE, true) => (1, STAR_FAIL),
                            _ => unreachable!("only orb OIDs are tracked"),
                        };
                        assert_eq!(
                            aid, expected_aid,
                            "wrong orb action for source {id:?}, timeout={timeout}"
                        );
                        assert_ne!(origin, Vec2::new(100.0, 100.0));
                        assert_eq!(
                            pos,
                            Some(origin),
                            "action {aid} lost the position of orb {id:?}"
                        );
                        assert!(
                            impacts.insert(id, event.phase_tick).is_none(),
                            "orb {id:?} impacted twice"
                        );
                        assert!(
                            !destinations[color].contains(&origin),
                            "orb at {origin:?} impacted twice"
                        );
                        destinations[color].push(origin);
                        if timeout {
                            assert_eq!(
                                targets,
                                Slot::ALL.map(EntityRef::Player),
                                "a timeout hits the party"
                            );
                        } else {
                            assert!(
                                !targets.is_empty(),
                                "a touched orb must hit at least its toucher"
                            );
                        }
                    }
                    SimEvent::Fail { text } if text.key == "dsr-p4-fail-orb-burst" => failures += 1,
                    _ => {}
                }
            }
            if sim.world.now() >= 35.0 || step.ended {
                break;
            }
        }

        assert!(
            impacts.is_empty(),
            "every orb source must retire after its impact"
        );
        assert_eq!(
            destinations.map(|positions| positions.len()),
            [2, 4],
            "timeout={timeout}"
        );
        assert_eq!(failures, if timeout { 6 } else { 0 });
    }
}
