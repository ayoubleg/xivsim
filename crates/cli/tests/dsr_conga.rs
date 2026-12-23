//! Death of the Heavens uses the observed horizontal line, including player-controlled seats.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::{bearing_dir, CENTER},
    world::arrived_at_target,
    ChoiceSetting, EntityRef, Pilot, RunConfig, RunMode, Sim, Slot, Vec2,
};
use xivsim_sim_script::ScriptHost;

fn advance(sim: &mut Sim, host: &mut ScriptHost, time: f64) {
    while sim.phase_time() < time {
        let report = sim.step(&[], host);
        assert!(report.script_error.is_none(), "{:?}", report.script_error);
        assert!(!report.ended, "ended at {}", sim.phase_time());
        sim.drain_events();
    }
}

fn left_to_right(sim: &Sim, right: Vec2) -> [Slot; 8] {
    let mut line = Slot::ALL;
    let x = |slot| (sim.world.player(slot).pos - CENTER).dot(right);
    line.sort_by(|&a, &b| x(a).total_cmp(&x(b)));
    line
}

#[test]
fn death_reads_the_party_facing_guerrique_and_keeps_each_groups_ranks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();

    for warrior in 0..4 {
        let mut config = RunConfig::new(
            RunMode::Mechanic {
                phase: "p5".into(),
                mechanic: "death".into(),
            },
            "lpdu",
        );
        config.seed = 21 + warrior as u64;
        config
            .choices
            .insert("p5_warrior".into(), ChoiceSetting::Fixed(warrior));
        config.choices.insert(
            "p5_doom".into(),
            ChoiceSetting::Fixed([0, 35, 69, 17][warrior as usize]),
        );
        let mut sim = Sim::start(defs.clone(), config, &mut host).unwrap();
        advance(&mut sim, &mut host, 94.0);
        let north = bearing_dir(warrior as f64 * 90.0);
        let right = Vec2::new(-north.z, north.x);
        let at = |x: f64, n: f64| CENTER + right * x + north * n;

        // Move the MT across the whole line, off the nominal grid. The bots should make room.
        sim.world.set_pilot(Slot::T1, Pilot::Human);
        sim.world.player_mut(Slot::T1).pos = at(-4.05, 0.0);
        advance(&mut sim, &mut host, 95.7);
        assert_eq!(left_to_right(&sim, right)[0], Slot::T1);
        sim.world.player_mut(Slot::T1).pos = at(4.05, 0.0);
        advance(&mut sim, &mut host, 97.15);
        let mut line = left_to_right(&sim, right);
        assert_eq!(line[7], Slot::T1);
        for (i, &slot) in line.iter().enumerate() {
            let x = if i == 7 { 4.05 } else { (i as f64 - 3.5) * 1.2 };
            let p = sim.world.player(slot);
            assert!(
                arrived_at_target(p.pos, p.y, at(x, 0.0)),
                "WAR {warrior}, {slot:?} at {:?}, expected x={x}",
                p.pos
            );
        }

        // The entire party can reorder after the bots' approach. Include an off-grid MT
        // between two neighbours and force an order unrelated to jobs or the party list.
        if warrior % 2 == 1 {
            sim.world.stop_all_bots();
            line.rotate_left(4);
            line.swap(0, 6);
            for (i, &slot) in line.iter().enumerate() {
                let x = if slot == Slot::T1 {
                    -0.25
                } else {
                    i as f64 - 3.5
                };
                let p = at(x, 0.0);
                sim.world.player_mut(slot).pos = p;
                sim.world.move_to(slot, p);
            }
        }
        advance(&mut sim, &mut host, 97.8);
        let mut groups = [Vec::new(), Vec::new()];
        for slot in line {
            let doom = sim.world.has_status(EntityRef::Player(slot), "doom");
            let group = &mut groups[doom as usize];
            let rank = group.len();
            group.push(slot);
            let outer = rank == 0 || rank == 3;
            let (x, n) = match (doom, outer) {
                (true, true) => (12.9, 0.0),
                (true, false) => (12.7, 15.8),
                (false, true) => (20.3, 0.0),
                (false, false) => (12.5, -15.8),
            };
            let expected = at(if rank < 2 { -x } else { x }, n);
            let dest = if slot == Slot::T1 {
                sim.world.player(slot).nav.ghost
            } else {
                sim.world.bot_destination(slot)
            };
            assert!(
                dest.unwrap().distance(expected) < 0.01,
                "WAR {warrior}, {slot:?}, rank {rank}: {dest:?} vs {expected:?}"
            );
        }
        let [clean, dooms] = groups;
        assert_eq!((clean.len(), dooms.len()), (4, 4));

        // After the spread, lateral order alone can no longer identify the original ranks.
        // Hand the MT back to the bot and check the wait spots and circle baits.
        sim.world.set_pilot(Slot::T1, Pilot::Bot);
        advance(&mut sim, &mut host, 112.5);
        let wait = [(-1., 2.5), (1., 2.5), (-1., 4.5), (1., 4.5)];
        for (&slot, (x, n)) in clean.iter().zip(wait) {
            let dest = sim.world.bot_destination(slot).unwrap();
            assert!(dest.distance(at(x, n)) < 0.01, "wait {slot:?}: {dest:?}");
        }
        advance(&mut sim, &mut host, 116.0);
        for (slot, x) in [(dooms[0], -2.6), (dooms[3], 2.6)] {
            let p = sim.world.player(slot);
            assert!(
                arrived_at_target(p.pos, p.y, at(x, 0.0)),
                "circle {slot:?}: {:?}",
                p.pos
            );
        }
    }
}
