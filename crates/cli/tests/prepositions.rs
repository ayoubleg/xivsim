//! Free prepositions must not reveal a future debuff.
use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::CENTER, ChoiceSetting, EntityRef, Pilot, RunConfig, RunMode, Sim, Slot, Vec2,
};
use xivsim_sim_script::ScriptHost;

fn until(sim: &mut Sim, host: &mut ScriptHost, time: f64) {
    while sim.phase_time() < time {
        let report = sim.step(&[], host);
        assert!(report.script_error.is_none(), "{:?}", report.script_error);
        assert!(!report.ended, "ended at {}", sim.phase_time());
        sim.drain_events();
    }
}

fn plans(sim: &Sim) -> [Vec2; 8] {
    Slot::ALL.map(|s| {
        let p = sim.world.player(s);
        if p.pilot == Pilot::Human {
            p.nav.ghost
        } else {
            sim.world.bot_destination(s)
        }
        .unwrap_or(p.pos)
    })
}

#[test]
fn dive_claims_are_independent_of_future_arrows_and_follow_the_player() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut start = |seed, arrows| {
        let mut cfg = RunConfig::new(
            RunMode::Mechanic {
                phase: "p3".into(),
                mechanic: "dive".into(),
            },
            "lpdu",
        );
        cfg.seed = seed;
        // The two tanks and H1 have number 1. Only the future arrow groups change.
        for (key, value) in [
            ("p3_line1", 0),
            ("p3_line3", 0),
            ("p3_arrow_lines", arrows),
            ("p3_arrows_1", 0),
        ] {
            cfg.choices.insert(key.into(), ChoiceSetting::Fixed(value));
        }
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        until(&mut sim, &mut host, 19.9);
        sim
    };
    let mut free = start(1, 0);
    let mut forced = start(1, 1);
    let before = plans(&free);
    assert_eq!(before, plans(&forced));
    assert_ne!(before, plans(&start(2, 0)));
    let (mt, ot) = (Slot::T1.index(), Slot::T2.index());
    assert_ne!(before[mt], before[ot]);
    for sim in [&mut free, &mut forced] {
        sim.world.set_pilot(Slot::T1, Pilot::Human);
        sim.world.player_mut(Slot::T1).pos = before[ot];
        until(sim, &mut host, 21.25);
        let mut expected = before;
        expected.swap(mt, ot);
        assert_eq!(plans(sim), expected, "only the displaced bot should move");
    }
    // At 21.33 the markers become visible. An all-circle group keeps the swap.
    until(&mut free, &mut host, 24.0);
    assert_eq!(plans(&free)[mt], before[ot]);
    assert_eq!(plans(&free)[ot], before[mt]);
    until(&mut forced, &mut host, 24.0);
    for s in [Slot::T1, Slot::T2, Slot::H1] {
        let has = |name| forced.world.has_status(EntityRef::Player(s), name);
        let p = plans(&forced)[s.index()] - CENTER;
        if has("jump_forward") {
            assert!(p.x < -6.0);
        } else if has("jump_backward") {
            assert!(p.x > 6.0);
        } else {
            assert!(has("jump_center") && p.z > 6.0);
        }
    }
}

#[test]
fn threes_keep_their_first_tower_side_until_their_jump() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let cfg = RunConfig::new(
        RunMode::Mechanic { phase: "p3".into(), mechanic: "dive".into() },
        "lpdu",
    );
    let mut sim = Sim::start(Arc::new(pack.run_defs("lpdu").unwrap()), cfg, &mut host).unwrap();
    until(&mut sim, &mut host, 39.5);
    let threes: Vec<_> = Slot::ALL.into_iter()
        .filter(|&s| sim.world.has_status(EntityRef::Player(s), "jump3"))
        .map(|s| (s, (sim.world.player(s).pos - CENTER).normalized()))
        .collect();
    assert_eq!(threes.len(), 3);
    while sim.phase_time() < 51.3 {
        let next = sim.phase_time() + 0.1;
        until(&mut sim, &mut host, next);
        for &(seat, axis) in &threes {
            let p = sim.world.player(seat).pos - CENTER;
            assert!(p.dot(axis) > 5.0, "{seat:?} left its side at {}s", sim.phase_time());
            if sim.phase_time() > 46.0 {
                assert!(p.distance(axis * 6.7) < 0.25, "{seat:?} at {p:?}");
            }
        }
    }
    assert_eq!(sim.world.fail_count, 0, "{:?}", sim.world.fails);
}
