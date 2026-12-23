//! Player-centred impacts in the two DAT recordings carry a primary target
//! and one victim list. A stack must not turn into a separate world effect
//! for every player, and simultaneous spreads still need distinct sources.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot};
use xivsim_sim_script::ScriptHost;

#[test]
fn dsr_primary_players_and_spread_sources() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    // (action, occurrences, players per impact) for a clean LPDU seed 42.
    let phases: &[(&str, &[(u32, usize, usize)])] = &[
        ("p1", &[(25309, 1, 7)]),
        ("p2", &[(25549, 8, 1), (25551, 1, 5), (25571, 4, 4)]),
        ("p3", &[(26388, 2, 5)]),
        ("p4", &[(26820, 8, 1)]),
        ("p5", &[(29346, 1, 1), (25549, 8, 1)]),
        ("p6", &[(27945, 4, 1), (27970, 2, 4), (27972, 2, 4), (27974, 1, 8), (27975, 3, 8)]),
    ];
    for &(phase, expected) in phases {
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
        let mut cfg = RunConfig::new(RunMode::Phase { phase: phase.into(), start: "pull".into() }, "lpdu");
        cfg.seed = 42;
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut seen = BTreeMap::<u32, usize>::new();
        let mut wheels = [0; 2];
        for _ in 0..15_000 {
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{phase} {:?}", step.script_error);
            let mut helpers = Vec::new();
            for event in sim.drain_events() {
                let SimEvent::ActionEffect { src, aid, targets, pos } = event.ev else { continue };
                // The windup acts on Nidhogg. On a clean pull the four
                // following circle/donut events have no player victims.
                if phase == "p3" {
                    match aid {
                        26386 | 26387 => {
                            assert_eq!(targets, [src]);
                            wheels[0] += 1;
                        }
                        26389 | 26390 => {
                            assert!(targets.is_empty());
                            wheels[1] += 1;
                        }
                        _ => {}
                    }
                }
                let Some(&(_, _, players)) = expected.iter().find(|e| e.0 == aid) else { continue };
                *seen.entry(aid).or_default() += 1;
                assert_eq!(targets.len(), players, "{phase} {aid}");
                let EntityRef::Player(marked) = targets[0] else { panic!("{phase} {aid} has no main player") };
                let at = pos.unwrap_or_else(|| panic!("{phase} {aid} has no impact centre"));
                // Movement can advance by one tick after the hit is emitted.
                assert!(sim.world.player(marked).pos.distance(at) < 0.2, "{phase} {aid}: {marked:?}");
                match aid {
                    25549 | 25551 | 27945 => {
                        let EntityRef::Npc(id) = src else { panic!("{phase} {aid} has no helper") };
                        assert_eq!(sim.world.npc(id).unwrap().oid, 0x233c);
                        assert!(!helpers.contains(&id), "shared helper for simultaneous {aid} impacts");
                        helpers.push(id);
                    }
                    27970 => assert_eq!(marked, Slot::H2),
                    27972 => assert_eq!(marked, Slot::H1),
                    _ => {}
                }
            }
            if step.ended {
                break;
            }
        }
        if phase == "p3" {
            assert_eq!(wheels, [2, 4]);
        }
        for &(aid, n, _) in expected {
            assert_eq!(seen.get(&aid), Some(&n), "{phase} {aid}");
        }
    }
}

/// The two replays have fourteen volleys of six emitters. For this clean
/// opening three pairs overlap, then each holder takes one cone on its own.
#[test]
fn wyrmsbreath_emitters_and_stretch() {
    use xivsim_sim_core::{geom::bearing_dir, Vec2};

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut cfg = RunConfig::new(RunMode::Phase { phase: "p6".into(), start: "pull".into() }, "lpdu");
    cfg.seed = 42;
    let mut sim = Sim::start(Arc::new(pack.run_defs("lpdu").unwrap()), cfg, &mut host).unwrap();
    let mut waves = 0;
    let mut blizzards = 0;
    let mut links = [0; 3];
    for _ in 0..15_000 {
        let step = sim.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        let mut sources = Vec::new();
        let mut hits = [0; 2];
        for event in sim.drain_events() {
            match event.ev {
                SimEvent::TetherCreated { src: EntityRef::Player(slot), tgt: EntityRef::Npc(dragon), tether: link @ 194..=196 } => {
                    let dist = sim.world.player(slot).pos.distance(sim.world.npc(dragon).unwrap().pos);
                    // The actor can move by one tick before we read the state.
                    assert!(if link == 196 { dist < 23.14 } else { dist > 22.86 }, "{link} @ {dist}");
                    links[(link - 194) as usize] += 1;
                }
                SimEvent::ActionEffect { src, aid: 27960, targets, pos } => {
                    blizzards += 1;
                    assert!(targets.is_empty());
                    assert_eq!(pos, Some(Vec2::new(100., 100.)));
                    let EntityRef::Npc(id) = src else { panic!("no blizzard source") };
                    assert_eq!(sim.world.npc(id).unwrap().oid, 0x233c);
                }
                SimEvent::ActionEffect { src, aid: aid @ 27958..=27959, targets, pos } => {
                    let EntityRef::Npc(id) = src else { panic!("no breath source") };
                    let caster = sim.world.npc(id).unwrap();
                    assert_eq!(caster.oid, 0x233c);
                    assert_eq!(pos, Some(caster.pos));
                    assert_eq!(caster.pos, Vec2::new(if aid == 27958 { 78. } else { 122. }, 100.));
                    assert!(!sources.contains(&id));
                    sources.push(id);
                    hits[(aid - 27958) as usize] += 1;
                    assert_eq!(targets.len(), if waves == 0 { 2 } else { 1 });
                    let axis = bearing_dir(caster.face);
                    assert!(targets.iter().any(|t| {
                        let EntityRef::Player(slot) = t else { return false };
                        axis.dot((sim.world.player(*slot).pos - caster.pos).normalized()) > 0.99995
                    }), "{aid} off axis at {} degrees", caster.face);
                }
                _ => {}
            }
        }
        if !sources.is_empty() {
            assert_eq!(hits, [3, 3]);
            waves += 1;
        }
        if step.ended {
            break;
        }
    }
    assert_eq!((waves, blizzards), (2, 2));
    assert!(links[0] >= 6 && links[1] >= 6 && links[2] > 0, "missing tether transitions: {links:?}");
}
