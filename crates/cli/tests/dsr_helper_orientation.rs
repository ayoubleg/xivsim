//! Each Brightwing and Ascalon's Mercy ray has its own facing and helper.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::bearing_of, EntityRef, NpcId, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const HELPER: u32 = 9020;
const THORDAN: u32 = 12604;
const BRIGHTWING: u32 = 25369;
const MERCY_SNAPSHOT: u32 = 25544;
const MERCY_RAY: u32 = 25545;

struct Helper {
    pos: Vec2,
    face: f64,
    spawn_tick: u64,
    cast_tick: Option<u64>,
    hit_tick: Option<u64>,
}

fn angle_distance(a: f64, b: f64) -> f64 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

#[test]
fn dsr_rays_keep_independent_helper_facings_until_their_hit() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for (phase, action, until, waves, width) in [
        ("p1", BRIGHTWING, 159.0, 4, 2),
        ("intermission", BRIGHTWING, 50.0, 4, 2),
        ("p2", MERCY_RAY, 51.0, 2, 8),
    ] {
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: phase.into(),
                start: "pull".into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut live = BTreeMap::<NpcId, Helper>::new();
        let mut hits = BTreeSet::new();
        let mut removed = BTreeSet::new();
        let mut salvos = BTreeMap::<u64, usize>::new();
        let mut mercy_snapshots = Vec::new();
        let mut brightwing_baits = BTreeSet::new();

        for _ in 0..(until * f64::from(TICK_HZ)) as usize + 1 {
            let before = sim.world.positions();
            let thordan_before = sim
                .world
                .npc_id("thordan")
                .and_then(|id| sim.world.npc(id).map(|npc| (id, npc.oid, npc.pos)));
            let step = sim.step(&[], &mut host);
            assert!(
                step.script_error.is_none(),
                "{phase}: {:?}",
                step.script_error
            );
            for event in sim.drain_events() {
                let tick = event.phase_tick;
                match event.ev {
                    SimEvent::NpcSpawned {
                        id,
                        oid: HELPER,
                        pos,
                        face,
                        ..
                    } => {
                        assert!(
                            live.insert(
                                id,
                                Helper {
                                    pos,
                                    face,
                                    spawn_tick: tick,
                                    cast_tick: None,
                                    hit_tick: None,
                                }
                            )
                            .is_none(),
                            "{phase}: helper {id:?} spawned twice without removal"
                        );
                    }
                    SimEvent::ActionEffect {
                        src,
                        aid: MERCY_SNAPSHOT,
                        targets,
                        pos,
                    } if action == MERCY_RAY => {
                        let (id, oid, origin) =
                            thordan_before.expect("Thordan must exist before the Mercy snapshot");
                        let thordan = EntityRef::Npc(id);
                        assert_eq!(oid, THORDAN);
                        assert_eq!(src, thordan, "Mercy snapshot should come from Thordan");
                        assert_eq!(targets, [thordan], "Mercy snapshot should target Thordan");
                        if let Some(at) = pos {
                            assert_eq!(
                                at, origin,
                                "Mercy event origin differs from Thordan's position"
                            );
                        }
                        mercy_snapshots.push((tick, origin, before));
                    }
                    SimEvent::CastStarted { src, aid, .. } if aid == action => {
                        let EntityRef::Npc(id) = src else {
                            panic!("{phase}: a player cast ray {aid}")
                        };
                        let helper = live
                            .get_mut(&id)
                            .expect("ray cast should have a live helper");
                        assert_eq!(
                            action, MERCY_RAY,
                            "Brightwing should resolve without a helper cast"
                        );
                        assert_eq!(
                            helper.spawn_tick, tick,
                            "{phase}: Mercy helper cast after its spawn tick"
                        );
                        assert!(
                            helper.cast_tick.replace(tick).is_none(),
                            "{phase}: duplicate Mercy cast on {id:?}"
                        );
                    }
                    SimEvent::ActionEffect {
                        src,
                        aid,
                        targets,
                        pos,
                    } if aid == action => {
                        let EntityRef::Npc(id) = src else {
                            panic!("{phase}: a player resolved ray {aid}")
                        };
                        let helper = live
                            .get_mut(&id)
                            .expect("ray hit should have a live helper");
                        assert!(
                            hits.insert(id),
                            "{phase}: helper {id:?} resolved more than one ray"
                        );
                        assert_eq!(
                            pos,
                            Some(helper.pos),
                            "{phase}: wrong snapshot origin for {id:?}"
                        );
                        helper.hit_tick = Some(tick);

                        let salvo_index = salvos.range(..tick).count();
                        let rays = salvos.entry(tick).or_default();
                        let aim = if action == BRIGHTWING {
                            assert_eq!(
                                helper.spawn_tick, tick,
                                "{phase}: Brightwing should resolve on its spawn tick"
                            );
                            let Some(EntityRef::Player(seat)) = targets.first() else {
                                panic!("{phase}: Brightwing has no bait target");
                            };
                            assert!(
                                brightwing_baits.insert(*seat),
                                "{phase}: {seat:?} baited twice"
                            );
                            before[seat.index()]
                        } else {
                            let (snapshot_tick, origin, spots) = mercy_snapshots[salvo_index];
                            assert_eq!(
                                helper.pos, origin,
                                "{phase}: Mercy ray moved after its snapshot"
                            );
                            let cast_tick = helper
                                .cast_tick
                                .expect("Mercy ray should cast before the hit");
                            assert!(
                                snapshot_tick < cast_tick && cast_tick < tick,
                                "{phase}: Mercy snapshot, cast and hit are out of order"
                            );
                            spots[*rays]
                        };
                        // Stacked players can legitimately produce the same bearing.
                        // Compare each helper to its own bait, even for near-parallel rays.
                        let expected = bearing_of(aim - helper.pos);
                        assert!(
                            angle_distance(helper.face, expected) < 1e-6,
                            "{phase}: helper {id:?} faced {:.3}°, its bait was at {expected:.3}°",
                            helper.face
                        );
                        *rays += 1;
                    }
                    SimEvent::NpcRemoved { id } => {
                        if let Some(helper) = live.remove(&id) {
                            if let Some(impact) = helper.hit_tick {
                                assert_eq!(
                                    tick, impact,
                                    "{phase}: helper {id:?} was not removed at resolution"
                                );
                                assert!(removed.insert(id));
                            } else {
                                assert!(
                                    helper.cast_tick.is_none(),
                                    "{phase}: Mercy helper {id:?} was removed before its hit"
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            if sim.world.now() >= until || step.ended {
                break;
            }
        }

        assert_eq!(
            salvos.values().copied().collect::<Vec<_>>(),
            vec![width; waves],
            "{phase}: wrong ray count per salvo"
        );
        assert_eq!(
            hits, removed,
            "{phase}: helpers should be removed after resolving their single ray"
        );
        if action == BRIGHTWING {
            assert_eq!(
                brightwing_baits,
                BTreeSet::from(Slot::ALL),
                "{phase}: all eight seats should bait"
            );
        } else {
            assert_eq!(
                mercy_snapshots.len(),
                waves,
                "{phase}: wrong number of Mercy snapshots"
            );
        }
    }
}
