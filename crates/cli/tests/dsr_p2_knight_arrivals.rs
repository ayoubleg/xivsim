//! P2 KnightAppear is emitted once for each knight as its ring spawns.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    defs::fire_tick, NpcId, RunConfig, RunMode, Sim, SimEvent, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const KNIGHT_APPEAR: &str = "vfx/monster/d1054/eff/d1054_show_sp02c0x.avfx";
const WAVES: [(f64, &[u32]); 3] = [
    (
        24.96,
        &[12601, 12602, 12632, 12633, 12634, 12635, 12636, 12637],
    ),
    (
        92.94,
        &[12592, 12601, 12602, 12603, 12632, 12636, 12638, 12639],
    ),
    (
        157.0,
        &[
            12592, 12601, 12602, 12603, 12632, 12633, 12634, 12635, 12636, 12637, 12638, 12639,
        ],
    ),
];

#[test]
fn p2_knight_arrivals_match_the_replay_without_duplicates_or_leftovers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for (start, first_wave) in [("pull", 0), ("strength", 0), ("meteors", 2), ("broad", 3)] {
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: "p2".into(),
                start: start.into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let checkpoint = (start == "meteors").then(|| sim.snapshot());
        assert_arrivals(&mut sim, &mut host, start, first_wave);
        if let Some(checkpoint) = checkpoint {
            sim.restore(checkpoint);
            assert_arrivals(&mut sim, &mut host, "restored meteors", first_wave);
        }
    }
}

fn assert_arrivals(sim: &mut Sim, host: &mut ScriptHost, start: &str, first_wave: usize) {
    let wave_ticks = WAVES.map(|(at, _)| fire_tick(at) + sim.world.clock.entry_lag);
    let mut clean_spawns = BTreeMap::<NpcId, (u32, u64)>::new();
    let mut actual: [Vec<u32>; 3] = std::array::from_fn(|_| Vec::new());
    let mut ended = false;
    // P2 ends at 205.64 s, including the courtyard after Thordan dies.
    for _ in 0..TICK_HZ * 206 {
        let step = sim.step(&[], host);
        assert!(
            step.script_error.is_none(),
            "{start}: {:?}",
            step.script_error
        );
        for event in sim.drain_events() {
            let tick = event.phase_tick;
            match event.ev {
                SimEvent::NpcSpawned { id, oid, .. } => {
                    clean_spawns.insert(id, (oid, tick));
                }
                SimEvent::NpcRemoved { id } => {
                    clean_spawns.remove(&id);
                }
                SimEvent::VfxSpawned { path, .. } if path == KNIGHT_APPEAR => {
                    panic!("{start}: manual KnightAppear duplicates timeline 4562");
                }
                SimEvent::NpcFx { id, fx, step: 4562 } if fx == "timeline" => {
                    let (oid, spawned_at) = clean_spawns.remove(&id).unwrap_or_else(|| {
                        panic!(
                            "{start}: duplicate or leftover KnightAppear on {id:?} at tick {tick}"
                        )
                    });
                    let wave = wave_ticks.iter().position(|&at| at == spawned_at).unwrap_or_else(|| {
                        panic!("{start}: unexpected KnightAppear on NPC {oid} spawned at tick {spawned_at}")
                    });
                    // The TMB carries the frame-1 delay for both sound and VFX.
                    assert_eq!(
                        tick,
                        spawned_at,
                        "{start}: wrong KnightAppear delay for {oid}"
                    );
                    actual[wave].push(oid);
                }
                _ => {}
            }
        }
        if step.ended {
            ended = true;
            break;
        }
    }
    assert!(ended, "{start}: P2 did not finish");
    for (wave, mut oids) in actual.into_iter().enumerate() {
        oids.sort_unstable();
        let expected = if wave < first_wave {
            &[][..]
        } else {
            WAVES[wave].1
        };
        assert_eq!(
            oids.as_slice(),
            expected,
            "{start}: wrong KnightAppear targets in wave {}",
            wave + 1
        );
    }
}
